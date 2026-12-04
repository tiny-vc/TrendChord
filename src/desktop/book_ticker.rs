use std::time::Duration;

use async_channel::{Receiver, Sender};
use futures_util::future::{Either, select};
use serde_json::Value;
use tokio::time::{Instant, sleep, sleep_until};

use super::binance_net::{PublicSocket, retry_delay};
use super::instruments::{Instrument, MarketKind};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quote {
    pub bid: f64,
    pub ask: f64,
}

impl Quote {
    pub fn new(bid: f64, ask: f64) -> Option<Self> {
        (bid.is_finite() && ask.is_finite() && bid > 0. && ask > bid).then_some(Self { bid, ask })
    }
}

pub enum Update {
    Quote(Quote),
    Offline,
}

pub fn subscribe(instrument: Instrument) -> Receiver<Update> {
    let (sender, receiver) = async_channel::bounded(8);
    std::thread::spawn(move || {
        if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            runtime.block_on(async {
                select(
                    Box::pin(sender.closed()),
                    Box::pin(run(instrument, &sender)),
                )
                .await;
            });
        }
    });
    receiver
}

async fn run(instrument: Instrument, sender: &Sender<Update>) {
    let mut failures = 0_u32;
    while !sender.is_closed() {
        let mut observed = false;
        stream(instrument, sender, &mut observed).await;
        if sender.send(Update::Offline).await.is_err() {
            break;
        }
        if observed {
            failures = 0;
        }
        sleep(retry_delay(failures)).await;
        failures = failures.saturating_add(1);
    }
}

async fn stream(
    instrument: Instrument,
    sender: &Sender<Update>,
    observed: &mut bool,
) -> Option<()> {
    let mut socket = PublicSocket::connect(&instrument.stream("bookTicker")).await?;
    let mut last = None;
    let mut pending = None;
    let mut next_publish = Instant::now();
    loop {
        let message = if let Some(quote) = pending {
            match select(
                Box::pin(sleep_until(next_publish)),
                Box::pin(socket.next_text()),
            )
            .await
            {
                Either::Left(_) => {
                    sender.send(Update::Quote(quote)).await.ok()?;
                    last = Some(quote);
                    pending = None;
                    *observed = true;
                    next_publish = Instant::now() + Duration::from_millis(250);
                    continue;
                }
                Either::Right((message, _)) => message,
            }
        } else {
            socket.next_text().await
        };
        if let Some(quote) = decode(&message?, instrument) {
            pending = (last != Some(quote)).then_some(quote);
        }
    }
}

fn decode(text: &str, instrument: Instrument) -> Option<Quote> {
    let value: Value = serde_json::from_str(text).ok()?;
    if value.get("s")?.as_str()? != instrument.pair.symbol()
        || (instrument.kind == MarketKind::Perpetual
            && value.get("st").is_some_and(|kind| kind.as_u64() != Some(1)))
    {
        return None;
    }
    let price = |name| value.get(name)?.as_str()?.parse().ok();
    Quote::new(price("b")?, price("a")?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments::Pair;
    use tokio::time::timeout;

    #[test]
    fn accepts_same_symbol_and_rejects_invalid_or_wrong_market_quotes() {
        let spot = Instrument {
            kind: MarketKind::Spot,
            pair: Pair::BTC,
        };
        let futures = Instrument {
            kind: MarketKind::Perpetual,
            ..spot
        };
        let raw = r#"{"s":"BTCUSDT","b":"100.01","a":"100.02"}"#;
        assert_eq!(decode(raw, spot), Quote::new(100.01, 100.02));
        assert!(
            decode(
                raw,
                Instrument {
                    pair: Pair::ETH,
                    ..spot
                }
            )
            .is_none()
        );
        assert!(decode(r#"{"s":"BTCUSDT","b":"101","a":"100"}"#, spot).is_none());
        assert!(decode(r#"{"s":"BTCUSDT","st":2,"b":"100","a":"101"}"#, futures).is_none());
    }

    #[test]
    #[ignore = "connects to Binance's public spot WebSocket"]
    fn binance_spot_book_ticker_delivers_top_of_book() {
        let feed = subscribe(Instrument {
            kind: MarketKind::Spot,
            pair: Pair::BTC,
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let quote = timeout(Duration::from_secs(20), async {
                while let Ok(update) = feed.recv().await {
                    if let Update::Quote(quote) = update {
                        return Some(quote);
                    }
                }
                None
            })
            .await
            .expect("Binance quote timed out")
            .expect("feed stopped");
            assert!(quote.ask > quote.bid);
        });
    }
}
