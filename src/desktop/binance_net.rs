use std::{
    hash::{BuildHasher, RandomState},
    sync::Mutex,
    time::{Duration, Instant},
};

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::{
    net::TcpStream,
    time::{Instant as TokioInstant, sleep, timeout, timeout_at},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, Utf8Bytes},
};
use zed_reqwest::Client;

use super::instruments::MarketKind;

#[derive(Debug)]
pub(super) enum RequestError {
    Restricted,
    Unavailable,
}

#[derive(Default)]
struct Cooldowns(Mutex<[Option<Instant>; MarketKind::ALL.len()]>);

impl Cooldowns {
    fn extend(&self, kind: MarketKind, now: Instant, delay: Duration) {
        if let Some(deadline) = now.checked_add(delay) {
            let mut limits = self.0.lock().expect("Binance request cooldown");
            let slot = &mut limits[kind as usize];
            *slot = Some(slot.map_or(deadline, |prior| prior.max(deadline)));
        }
    }

    fn remaining(&self, kind: MarketKind, now: Instant) -> Option<Duration> {
        let limits = self.0.lock().expect("Binance request cooldown");
        limits[kind as usize]?
            .checked_duration_since(now)
            .filter(|delay| !delay.is_zero())
    }
}

static COOLDOWNS: Cooldowns = Cooldowns(Mutex::new([None; MarketKind::ALL.len()]));

fn rate_limit_delay(status: u16, retry_after: Option<&str>) -> Option<Duration> {
    let default = match status {
        429 => 30,
        418 => 120,
        _ => return None,
    };
    Some(Duration::from_secs(
        retry_after
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(default)
            .max(1),
    ))
}

pub(super) async fn wait_for_rest(kind: MarketKind) {
    while let Some(delay) = COOLDOWNS.remaining(kind, Instant::now()) {
        sleep(delay + Duration::from_millis(jitter(150))).await;
    }
}

pub(super) async fn request(
    client: &Client,
    kind: MarketKind,
    path: &str,
) -> Result<Value, RequestError> {
    request_url(client, kind, &kind.rest(path)).await
}

pub(super) async fn request_url(
    client: &Client,
    kind: MarketKind,
    url: &str,
) -> Result<Value, RequestError> {
    // A 429 or 418 applies to all of this process's requests for the market,
    // including depth snapshots, symbol discovery and history pagination.
    wait_for_rest(kind).await;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|_| RequestError::Unavailable)?;
    let status = response.status().as_u16();
    if status == 451 {
        return Err(RequestError::Restricted);
    }
    if let Some(delay) = rate_limit_delay(
        status,
        response
            .headers()
            .get("Retry-After")
            .and_then(|value| value.to_str().ok()),
    ) {
        COOLDOWNS.extend(kind, Instant::now(), delay);
        return Err(RequestError::Unavailable);
    }
    let response = response
        .error_for_status()
        .map_err(|_| RequestError::Unavailable)?;
    let bytes = response
        .bytes()
        .await
        .map_err(|_| RequestError::Unavailable)?;
    serde_json::from_slice(&bytes).map_err(|_| RequestError::Unavailable)
}

fn jitter(bound: u64) -> u64 {
    RandomState::new().hash_one(bound) % bound
}

pub(super) fn retry_delay(failures: u32) -> Duration {
    let base_ms = 1_000_u64 << failures.min(4);
    Duration::from_millis(base_ms + jitter(base_ms / 4))
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub(super) struct PublicSocket {
    socket: Socket,
    deadline: TokioInstant,
    ping_pending: bool,
    idle: Duration,
    ping_timeout: Duration,
}

impl PublicSocket {
    pub(super) async fn connect(url: &str) -> Option<Self> {
        Self::connect_checked(url).await.ok()
    }

    pub(super) async fn connect_checked(url: &str) -> Result<Self, RequestError> {
        use tokio_tungstenite::tungstenite::Error;
        let (socket, _) = timeout(Duration::from_secs(12), connect_async(url))
            .await
            .map_err(|_| RequestError::Unavailable)?
            .map_err(|error| match error {
                Error::Http(response) if response.status().as_u16() == 451 => {
                    RequestError::Restricted
                }
                _ => RequestError::Unavailable,
            })?;
        Ok(Self::new(
            socket,
            Duration::from_secs(30),
            Duration::from_secs(12),
        ))
    }

    fn new(socket: Socket, idle: Duration, ping_timeout: Duration) -> Self {
        Self {
            socket,
            deadline: TokioInstant::now() + idle,
            ping_pending: false,
            idle,
            ping_timeout,
        }
    }

    pub(super) async fn next_text(&mut self) -> Option<Utf8Bytes> {
        loop {
            match timeout_at(self.deadline, self.socket.next()).await {
                Ok(Some(Ok(Message::Text(text)))) => {
                    self.activity();
                    return Some(text);
                }
                Ok(Some(Ok(Message::Ping(_)))) => {
                    // Tungstenite queues the pong using the peer's payload.
                    timeout(self.ping_timeout, self.socket.flush())
                        .await
                        .ok()?
                        .ok()?;
                    self.activity();
                }
                Ok(Some(Ok(Message::Pong(_) | Message::Binary(_)))) => self.activity(),
                Err(_) if !self.ping_pending => {
                    timeout(
                        self.ping_timeout,
                        self.socket.send(Message::Ping(Vec::new().into())),
                    )
                    .await
                    .ok()?
                    .ok()?;
                    self.ping_pending = true;
                    self.deadline = TokioInstant::now() + self.ping_timeout;
                }
                _ => return None,
            }
        }
    }

    fn activity(&mut self) {
        self.ping_pending = false;
        self.deadline = TokioInstant::now() + self.idle;
    }
}

#[cfg(test)]
pub(super) async fn loopback_sessions(
    scripts: Vec<Vec<String>>,
) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let peer = tokio::spawn(async move {
        for messages in scripts {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(tcp).await.unwrap();
            for payload in messages {
                socket.send(Message::Text(payload.into())).await.unwrap();
            }
            // Dropping the socket reproduces an unexpected transport loss.
        }
    });
    (url, peer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_deadline_is_market_scoped_and_can_only_extend() {
        let gate = Cooldowns::default();
        let start = Instant::now();
        let spot = MarketKind::Spot;
        gate.extend(spot, start, rate_limit_delay(429, Some("60")).unwrap());
        gate.extend(spot, start, rate_limit_delay(418, Some("3")).unwrap());
        assert_eq!(
            gate.remaining(spot, start + Duration::from_secs(5)),
            Some(Duration::from_secs(55))
        );
        assert_eq!(gate.remaining(MarketKind::Perpetual, start), None);
        assert_eq!(gate.remaining(spot, start + Duration::from_secs(60)), None);
        assert_eq!(rate_limit_delay(418, None), Some(Duration::from_secs(120)));
    }

    #[test]
    fn retry_stays_bounded_after_many_failures() {
        for _ in 0..64 {
            assert!(
                (Duration::from_secs(1)..Duration::from_millis(1250)).contains(&retry_delay(0))
            );
            assert!(
                (Duration::from_secs(16)..Duration::from_secs(20)).contains(&retry_delay(u32::MAX))
            );
        }
    }

    #[test]
    fn a_quiet_live_peer_stays_connected_and_a_silent_peer_times_out() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                for responds in [true, false] {
                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let url = format!("ws://{}", listener.local_addr().unwrap());
                    let peer = tokio::spawn(async move {
                        let (tcp, _) = listener.accept().await.unwrap();
                        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
                        if responds {
                            for _ in 0..3 {
                                assert!(matches!(ws.next().await, Some(Ok(Message::Ping(_)))));
                                ws.flush().await.unwrap();
                            }
                            ws.send(Message::Text("first trade".into())).await.unwrap();
                        } else {
                            sleep(Duration::from_secs(2)).await;
                        }
                    });
                    let (ws, _) = connect_async(url).await.unwrap();
                    let mut connection = PublicSocket::new(
                        ws,
                        Duration::from_millis(40),
                        Duration::from_millis(180),
                    );
                    let received = timeout(Duration::from_secs(1), connection.next_text())
                        .await
                        .unwrap();
                    assert_eq!(received.as_deref(), responds.then_some("first trade"));
                    peer.abort();
                }
            });
    }
}
