use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

use async_channel::{Receiver, Sender};
use futures_util::{
    StreamExt,
    future::{Either, select},
    stream::FuturesUnordered,
};
use price_action::indicators::Candle;
use serde_json::Value;
use tokio::time::{Instant as TokioInstant, MissedTickBehavior, interval, sleep};
use tokio_tungstenite::tungstenite::Utf8Bytes;
use zed_reqwest::Client;

use super::binance_net::{PublicSocket, RequestError, request, retry_delay, wait_for_rest};
use super::instruments::{DAY_MS, Instrument, MarketKind, Pair, Quote, encode_symbol};

pub const RECENT_BARS: usize = 180;
pub const HISTORY_PAGE: usize = 180;
pub const RETAINED_BARS: usize = 2_000;
const KLINE_STALE_AFTER: Duration = Duration::from_secs(10);
const KLINE_RECONNECT_MULTIPLIER: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interval {
    M1,
    M5,
    M15,
    H1,
    H4,
    D1,
}

impl Interval {
    pub const ALL: [Self; 6] = [Self::M1, Self::M5, Self::M15, Self::H1, Self::H4, Self::D1];

    pub fn index(self) -> usize {
        self as usize
    }

    pub const fn priority_bit(self) -> u8 {
        1 << (self as u8)
    }

    pub fn name(self) -> &'static str {
        ["1m", "5m", "15m", "1h", "4h", "1d"][self.index()]
    }

    pub fn higher(self) -> Option<Self> {
        match self {
            Self::M1 => Some(Self::M5),
            Self::M5 | Self::M15 => Some(Self::H1),
            Self::H1 => Some(Self::H4),
            Self::H4 => Some(Self::D1),
            Self::D1 => None,
        }
    }

    pub fn duration(self) -> u64 {
        [60_000, 300_000, 900_000, 3_600_000, 14_400_000, DAY_MS][self.index()]
    }
}

pub type History = [Arc<[Bar]>; Interval::ALL.len()];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub time: u64,
    pub candle: Candle,
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    Connecting,
    Live,
    Restricted,
    Resyncing,
    Retrying,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Loading => tr!("加载 K 线", "Loading candles"),
            Self::Connecting => tr!("等待实时更新", "Waiting for live updates"),
            Self::Live => tr!("实时", "Live"),
            Self::Restricted => tr!(
                "币安限制当前地区访问",
                "Binance access is region-restricted"
            ),
            Self::Resyncing => tr!("当前周期同步中", "Syncing this interval"),
            Self::Retrying => tr!("断线 · 重试中", "Disconnected · retrying"),
        }
    }
}

pub enum Update {
    Snapshot {
        interval: Interval,
        bars: Arc<[Bar]>,
        observed_at: u64,
    },
    Frame {
        series: usize,
        bars: Arc<[Bar]>,
        event_time: u64,
    },
    DailyOpen(u64, f64),
    Quote(Quote),
    Restricted,
    Retrying(Option<Interval>),
}

pub fn subscribe(instrument: Instrument, priority: Arc<AtomicU8>) -> Receiver<Update> {
    let (sender, receiver) = async_channel::bounded(48);
    std::thread::spawn(move || {
        if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            runtime.block_on(async {
                let stop = sender.clone();
                futures_util::future::select(
                    Box::pin(stop.closed()),
                    Box::pin(run(sender, instrument, priority)),
                )
                .await;
            });
        }
    });
    receiver
}

async fn run(sender: Sender<Update>, instrument: Instrument, priority: Arc<AtomicU8>) {
    let Ok(client) = Client::builder().timeout(Duration::from_secs(9)).build() else {
        return;
    };
    let mut failures = 0_u32;
    while !sender.is_closed() {
        match request(&client, instrument.kind, "time").await {
            Ok(value) => {
                if let Some(server_time) = value.get("serverTime").and_then(Value::as_u64) {
                    stream(
                        &client,
                        &sender,
                        &mut failures,
                        instrument,
                        server_time,
                        priority.as_ref(),
                    )
                    .await;
                }
            }
            Err(RequestError::Restricted) => {
                let _ = sender.send(Update::Restricted).await;
                break;
            }
            Err(RequestError::Unavailable) => {}
        }
        if sender.send(Update::Retrying(None)).await.is_err() {
            break;
        }
        let delay = retry_delay(failures);
        failures = failures.saturating_add(1);
        sleep(delay).await;
    }
}

async fn snapshot_job(
    client: &Client,
    instrument: Instrument,
    interval: Interval,
    clock: (u64, Instant),
    delay: Duration,
) -> (Interval, Option<Vec<Bar>>, u64) {
    if !delay.is_zero() {
        sleep(delay).await;
    }
    wait_for_rest(instrument.kind).await;
    let observed_at = clock.0.saturating_add(clock.1.elapsed().as_millis() as u64);
    let bars = history(client, instrument, interval.name(), observed_at).await;
    (interval, bars, observed_at)
}

async fn read_socket(instrument: Instrument, sender: Sender<Utf8Bytes>) -> Option<()> {
    let symbol = encode_symbol(&instrument.pair.symbol().to_ascii_lowercase());
    let streams = Interval::ALL
        .map(Interval::name)
        .into_iter()
        .map(|period| format!("{symbol}@kline_{period}"))
        .chain(std::iter::once(format!("{symbol}@miniTicker")))
        .collect::<Vec<_>>()
        .join("/");
    let mut socket = PublicSocket::connect(&instrument.kind.combined(&streams)).await?;
    while !sender.is_closed() {
        sender.send(socket.next_text().await?).await.ok()?;
    }
    Some(())
}

async fn stream(
    client: &Client,
    sender: &Sender<Update>,
    failures: &mut u32,
    instrument: Instrument,
    server_time: u64,
    priority: &AtomicU8,
) -> Option<()> {
    let (wire, messages) = async_channel::bounded(96);
    let socket = tokio::spawn(read_socket(instrument, wire));
    let daily_client = client.clone();
    let daily_sender = sender.clone();
    let daily = tokio::spawn(async move {
        if let Some((time, open)) = daily_open(&daily_client, instrument).await {
            let _ = daily_sender.send(Update::DailyOpen(time, open)).await;
        }
    });
    let quote_client = client.clone();
    let quote_sender = sender.clone();
    let quote = tokio::spawn(async move {
        if let Some(quote) = quote_snapshot(&quote_client, instrument).await {
            let _ = quote_sender.send(Update::Quote(quote)).await;
        }
    });
    let clock = (server_time, Instant::now());
    let result = drive_stream(
        sender,
        failures,
        instrument,
        priority,
        messages,
        KLINE_STALE_AFTER,
        async |interval, delay| snapshot_job(client, instrument, interval, clock, delay).await,
    )
    .await;
    socket.abort();
    daily.abort();
    quote.abort();
    result
}

async fn drive_stream(
    sender: &Sender<Update>,
    failures: &mut u32,
    instrument: Instrument,
    priority: &AtomicU8,
    messages: Receiver<Utf8Bytes>,
    stale_after: Duration,
    snapshot: impl AsyncFn(Interval, Duration) -> (Interval, Option<Vec<Bar>>, u64),
) -> Option<()> {
    let selected = priority.load(Ordering::Relaxed);
    let mut pending = FuturesUnordered::new();
    let mut bars: [Option<Vec<Bar>>; Interval::ALL.len()] = Default::default();
    let mut retries = [0_u32; Interval::ALL.len()];
    let mut buffered: [BTreeMap<u64, (u64, Bar)>; Interval::ALL.len()] = Default::default();
    let mut latest_event = [0; Interval::ALL.len()];
    let mut last_kline = [None::<(u64, TokioInstant)>; Interval::ALL.len()];
    let mut waiting_for_push = [None::<TokioInstant>; Interval::ALL.len()];
    let mut watchdog = interval(stale_after.min(Duration::from_secs(1)));
    watchdog.set_missed_tick_behavior(MissedTickBehavior::Skip);
    for interval in Interval::ALL {
        let delay = if selected & interval.priority_bit() != 0 {
            Duration::ZERO
        } else {
            Duration::from_millis(180)
        };
        pending.push(snapshot(interval, delay));
    }

    let mut wire_open = true;
    let mut initial = (1_u8 << Interval::ALL.len()) - 1;

    let mut live = [false; Interval::ALL.len()];

    while !sender.is_closed() && (wire_open || initial > 0) {
        let input = async {
            match (wire_open, pending.is_empty()) {
                (true, false) => {
                    match select(Box::pin(pending.next()), Box::pin(messages.recv())).await {
                        Either::Left((snapshot, _)) => Either::Left(snapshot),
                        Either::Right((message, _)) => Either::Right(message),
                    }
                }
                (true, true) => Either::Right(messages.recv().await),
                (false, _) => Either::Left(pending.next().await),
            }
        };
        let step = if wire_open {
            match select(Box::pin(watchdog.tick()), Box::pin(input)).await {
                Either::Left((now, _)) => Err(now),
                Either::Right((input, _)) => Ok(input),
            }
        } else {
            Ok(input.await)
        };
        let next = match step {
            Ok(next) => next,
            Err(now) => {
                let active = priority.load(Ordering::Relaxed);
                for interval in Interval::ALL {
                    let i = interval.index();
                    if active & interval.priority_bit() != 0
                        && waiting_for_push[i].is_some_and(|since| {
                            now.saturating_duration_since(since)
                                >= stale_after * KLINE_RECONNECT_MULTIPLIER
                        })
                    {
                        // Reopen the combined stream if the REST repair never gets a live frame.
                        return None;
                    }
                    if live[i]
                        && last_kline[i]
                            .is_some_and(|(_, at)| now.saturating_duration_since(at) >= stale_after)
                    {
                        live[i] = false;
                        bars[i] = None;
                        sender.send(Update::Retrying(Some(interval))).await.ok()?;
                        pending.push(snapshot(interval, Duration::ZERO));
                    }
                }
                continue;
            }
        };
        let message = match next {
            Either::Left(Some((interval, result, observed_at))) => {
                let i = interval.index();
                initial &= !interval.priority_bit();
                if let Some(result) = result
                    && let Some((history, event_time)) =
                        reconcile_snapshot(result, &buffered[i], interval, observed_at)
                {
                    let observed_at = observed_at.max(history.last()?.time);
                    let event_time = event_time.filter(|_| {
                        wire_open && last_kline[i].is_some_and(|(_, at)| at.elapsed() < stale_after)
                    });
                    let published: Arc<[Bar]> = history.clone().into();
                    // Establish the merged history silently before marking the stream live.
                    sender
                        .send(Update::Snapshot {
                            interval,
                            bars: published.clone(),
                            observed_at,
                        })
                        .await
                        .ok()?;
                    buffered[i].clear();
                    retries[i] = 0;
                    bars[i] = Some(history);
                    latest_event[i] = event_time.map_or(observed_at, |time| time.max(observed_at));
                    if let Some(event_time) = event_time {
                        live[i] = true;
                        waiting_for_push[i] = None;
                        *failures = 0;
                        sender
                            .send(Update::Frame {
                                series: i,
                                bars: published,
                                event_time,
                            })
                            .await
                            .ok()?;
                    } else if wire_open {
                        waiting_for_push[i].get_or_insert_with(TokioInstant::now);
                    }
                } else if wire_open {
                    sender.send(Update::Retrying(Some(interval))).await.ok()?;
                    let wait = retry_delay(retries[i]);
                    retries[i] = retries[i].saturating_add(1);
                    pending.push(snapshot(interval, wait));
                }
                continue;
            }
            Either::Left(None) => break,
            Either::Right(Ok(message)) => message,
            Either::Right(Err(_)) => {
                wire_open = false;
                if initial > 0 {
                    sender.send(Update::Retrying(None)).await.ok()?;
                }
                continue;
            }
        };
        let Ok(value) = serde_json::from_str::<Value>(message.as_str()) else {
            continue;
        };
        let Some(data) = value
            .get("data")
            .filter(|data| data.get("s").and_then(Value::as_str) == Some(instrument.pair.symbol()))
        else {
            continue;
        };
        if let Some(quote) = decode_quote(data) {
            sender.send(Update::Quote(quote)).await.ok()?;
            continue;
        }
        let Some((series, event_time, bar)) = decode_stream(data) else {
            continue;
        };
        if last_kline[series].is_none_or(|(time, _)| event_time > time)
            && bars[series]
                .as_ref()
                .and_then(|history| history.last())
                .is_none_or(|last| bar.time >= last.time)
        {
            last_kline[series] = Some((event_time, TokioInstant::now()));
        }
        if series == Interval::D1.index() {
            sender
                .send(Update::DailyOpen(bar.time, bar.candle.open))
                .await
                .ok()?;
        }
        let Some(history) = &mut bars[series] else {
            buffer_kline(&mut buffered[series], event_time, bar);
            continue;
        };
        if !live[series] && last_kline[series].is_none_or(|(_, at)| at.elapsed() >= stale_after) {
            continue;
        }
        let interval = Interval::ALL[series];
        let last = history.last()?;
        if bar.time == last.time
            && event_time < latest_event[series]
            && (!bar.closed || last.closed)
        {
            continue;
        }
        if missing_candle(last, bar, interval) {
            buffer_kline(&mut buffered[series], event_time, bar);
            bars[series] = None;
            live[series] = false;
            sender.send(Update::Retrying(Some(interval))).await.ok()?;
            pending.push(snapshot(interval, Duration::ZERO));
        } else {
            let changed = merge(history, bar);
            if changed || (!live[series] && bar.time == history.last()?.time) {
                live[series] = true;
                waiting_for_push[series] = None;
                *failures = 0;
                latest_event[series] = latest_event[series].max(event_time);
                sender
                    .send(Update::Frame {
                        series,
                        bars: history.clone().into(),
                        event_time: latest_event[series],
                    })
                    .await
                    .ok()?;
            }
        }
    }

    Some(())
}

fn missing_candle(newest: &Bar, bar: Bar, interval: Interval) -> bool {
    bar.time > newest.time && (!newest.closed || bar.time - newest.time != interval.duration())
}

fn buffer_kline(buffer: &mut BTreeMap<u64, (u64, Bar)>, event_time: u64, bar: Bar) {
    if buffer
        .get(&bar.time)
        .is_some_and(|(previous_time, previous)| {
            (previous.closed && !bar.closed)
                || bar.candle.volume < previous.candle.volume
                || (previous.closed == bar.closed && event_time < *previous_time)
        })
    {
        return;
    }
    buffer.insert(bar.time, (event_time, bar));
    if buffer.len() > RECENT_BARS {
        buffer.pop_first();
    }
}

fn reconcile_snapshot(
    mut snapshot: Vec<Bar>,
    buffered: &BTreeMap<u64, (u64, Bar)>,
    interval: Interval,
    observed_at: u64,
) -> Option<(Vec<Bar>, Option<u64>)> {
    let mut newest_event = None;
    for &(event_time, bar) in buffered.values() {
        let tail = snapshot.last()?;
        if bar.time < tail.time
            || (bar.time == tail.time && event_time < observed_at && !bar.closed)
        {
            continue;
        }
        if missing_candle(tail, bar, interval) {
            return None;
        }
        if merge(&mut snapshot, bar) || bar.time == snapshot.last()?.time {
            newest_event =
                Some(newest_event.map_or(event_time, |current: u64| current.max(event_time)));
        }
    }
    Some((snapshot, newest_event))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SymbolMetadata {
    pub price_decimals: usize,
    pub quantity_decimals: usize,
    pub trading: bool,
}

pub type SymbolCatalog = BTreeMap<Pair, SymbolMetadata>;

pub enum CatalogUpdate {
    Ready(SymbolCatalog),
    Restricted,
    Unavailable,
}

pub fn subscribe_symbol_metadata(kind: MarketKind) -> Receiver<CatalogUpdate> {
    let (sender, receiver) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(async {
            let stop = sender.clone();
            let work = async {
                let Ok(client) = Client::builder().timeout(Duration::from_secs(20)).build() else {
                    return;
                };
                let path = match kind {
                    MarketKind::Spot => "exchangeInfo?symbolStatus=TRADING&permissions=SPOT&showPermissionSets=false",
                    MarketKind::Perpetual => "exchangeInfo",
                };
                let mut failures = 0_u32;
                loop {
                    let (update, wait) = match request(&client, kind, path).await {
                        Ok(value) if value["symbols"].is_array() => {
                            failures = 0;
                            (
                                CatalogUpdate::Ready(decode_symbol_catalog(&value, kind)),
                                Duration::from_secs(15 * 60),
                            )
                        }
                        Err(RequestError::Restricted) => (
                            CatalogUpdate::Restricted,
                            Duration::from_secs(5 * 60),
                        ),
                        _ => {
                            let wait = retry_delay(failures);
                            failures = failures.saturating_add(1);
                            (CatalogUpdate::Unavailable, wait)
                        }
                    };
                    if sender.send(update).await.is_err() {
                        break;
                    }
                    sleep(wait).await;
                }
            };
            select(Box::pin(stop.closed()), Box::pin(work)).await;
        });
    });
    receiver
}

fn step_decimals(raw: &str) -> Option<usize> {
    let (whole, fraction) = raw.split_once('.').unwrap_or((raw, ""));
    if whole.is_empty()
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|byte| byte.is_ascii_digit())
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .any(|byte| byte != b'0')
    {
        return None;
    }
    let decimals = fraction.trim_end_matches('0').len();
    (decimals <= 12).then_some(decimals)
}

fn decode_symbol_catalog(value: &Value, kind: MarketKind) -> SymbolCatalog {
    let mut catalog = BTreeMap::new();
    for row in value
        .get("symbols")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if row["quoteAsset"].as_str() != Some("USDT")
            || (kind == MarketKind::Perpetual && row["contractType"].as_str() != Some("PERPETUAL"))
        {
            continue;
        }
        let Some(pair) = row["symbol"].as_str().and_then(Pair::from_symbol) else {
            continue;
        };
        let Some(filters) = row["filters"].as_array() else {
            continue;
        };
        let decimals = |rule, key| {
            let row = filters
                .iter()
                .find(|row| row["filterType"].as_str() == Some(rule))?;
            step_decimals(row.get(key)?.as_str()?)
        };
        let Some(price_decimals) = decimals("PRICE_FILTER", "tickSize") else {
            continue;
        };
        let Some(quantity_decimals) = decimals("LOT_SIZE", "stepSize") else {
            continue;
        };
        catalog.insert(
            pair,
            SymbolMetadata {
                price_decimals,
                quantity_decimals,
                trading: row["status"].as_str() == Some("TRADING")
                    && (kind != MarketKind::Spot
                        || row["isSpotTradingAllowed"].as_bool() == Some(true)),
            },
        );
    }
    catalog
}

async fn daily_open(client: &Client, instrument: Instrument) -> Option<(u64, f64)> {
    let path = format!(
        "klines?symbol={}&interval=1d&limit=1",
        encode_symbol(instrument.pair.symbol())
    );
    let body = request(client, instrument.kind, &path).await.ok()?;
    let row = body.get(0)?;
    let time = row.get(0)?.as_u64()?;
    (time % DAY_MS == 0).then_some((time, positive_price(row.get(1)?)?))
}

fn positive_price(value: &Value) -> Option<f64> {
    value
        .as_str()?
        .parse::<f64>()
        .ok()
        .filter(|price| price.is_finite() && *price > 0.)
}

async fn quote_snapshot(client: &Client, instrument: Instrument) -> Option<Quote> {
    let path = format!(
        "ticker/24hr?symbol={}",
        encode_symbol(instrument.pair.symbol())
    );
    let row = request(client, instrument.kind, &path).await.ok()?;
    Some(Quote {
        last: positive_price(row.get("lastPrice")?)?,
        rolling_open: positive_price(row.get("openPrice")?)?,
        time: row.get("closeTime")?.as_u64()?,
    })
}

fn decode_quote(data: &Value) -> Option<Quote> {
    if data.get("e")?.as_str()? != "24hrMiniTicker" {
        return None;
    }
    Some(Quote {
        last: positive_price(data.get("c")?)?,
        rolling_open: positive_price(data.get("o")?)?,
        time: data.get("E")?.as_u64()?,
    })
}

pub fn older_page(
    instrument: Instrument,
    interval: Interval,
    before: u64,
) -> Receiver<Option<Vec<Bar>>> {
    let (sender, receiver) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(async move {
            let page = fetch_older(instrument, interval, before).await;
            let _ = sender.send(page).await;
        });
    });
    receiver
}

async fn fetch_older(instrument: Instrument, interval: Interval, before: u64) -> Option<Vec<Bar>> {
    if before == 0 {
        return Some(Vec::new());
    }
    let client = Client::builder()
        .timeout(Duration::from_secs(9))
        .build()
        .ok()?;
    let start = before.saturating_sub(interval.duration() * HISTORY_PAGE as u64);
    let path = format!(
        "klines?symbol={}&interval={}&limit={HISTORY_PAGE}&startTime={start}&endTime={}",
        encode_symbol(instrument.pair.symbol()),
        interval.name(),
        before - 1,
    );
    let response = request(&client, instrument.kind, &path).await.ok()?;
    if response.as_array()?.is_empty() {
        return Some(Vec::new());
    }
    let page = decode_history(&response, before)?;
    (page.iter().all(|bar| bar.time < before && bar.closed)
        && page
            .windows(2)
            .all(|pair| pair[1].time - pair[0].time == interval.duration())
        && page.last()?.time.checked_add(interval.duration()) == Some(before))
    .then_some(page)
}

pub fn extend_recent(existing: &[Bar], update: Arc<[Bar]>, interval: Interval) -> Arc<[Bar]> {
    let Some(first) = update.first() else {
        return update;
    };
    let older = existing.partition_point(|bar| bar.time < first.time);
    if older == 0 || first.time - existing[older - 1].time != interval.duration() {
        return update;
    }
    let start = (older + update.len()).saturating_sub(RETAINED_BARS);
    existing[start..older]
        .iter()
        .chain(update.iter())
        .copied()
        .collect()
}

pub fn prepend_older(page: &[Bar], live: &[Bar]) -> Arc<[Bar]> {
    let available = RETAINED_BARS.saturating_sub(live.len());
    page[page.len().saturating_sub(available)..]
        .iter()
        .chain(live.iter())
        .copied()
        .collect()
}

async fn history(
    client: &Client,
    instrument: Instrument,
    interval: &str,
    server_time: u64,
) -> Option<Vec<Bar>> {
    let response = request(
        client,
        instrument.kind,
        &format!(
            "klines?symbol={}&interval={interval}&limit={RECENT_BARS}",
            encode_symbol(instrument.pair.symbol())
        ),
    )
    .await
    .ok()?;
    decode_history(&response, server_time)
}

fn decode_history(response: &Value, server_time: u64) -> Option<Vec<Bar>> {
    let rows = response.as_array()?;
    let mut bars: Vec<Bar> = Vec::with_capacity(rows.len());
    for row in rows {
        let time = row.get(0)?.as_u64()?;
        let closed = row.get(6)?.as_u64()? < server_time;
        let candle = candle([
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
        ])?;
        if bars.last().is_some_and(|bar| bar.time >= time) {
            return None;
        }
        bars.push(Bar {
            time,
            candle,
            closed,
        });
    }
    (!bars.is_empty()).then_some(bars)
}

fn decode_stream(data: &Value) -> Option<(usize, u64, Bar)> {
    let k = data.get("k")?;
    let interval = k.get("i")?.as_str()?;
    let series = Interval::ALL
        .iter()
        .position(|value| value.name() == interval)?;
    let bar = Bar {
        time: k.get("t")?.as_u64()?,
        closed: k.get("x")?.as_bool()?,
        candle: candle([
            k.get("o")?,
            k.get("h")?,
            k.get("l")?,
            k.get("c")?,
            k.get("v")?,
        ])?,
    };
    Some((series, data.get("E")?.as_u64()?, bar))
}

fn candle(values: [&Value; 5]) -> Option<Candle> {
    let parsed = values.map(|value| {
        value
            .as_str()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|x| x.is_finite())
    });
    let [Some(open), Some(high), Some(low), Some(close), Some(volume)] = parsed else {
        return None;
    };
    (low > 0. && low <= open.min(close) && high >= open.max(close) && volume >= 0.).then_some(
        Candle {
            open,
            high,
            low,
            close,
            volume,
        },
    )
}

fn merge(bars: &mut Vec<Bar>, update: Bar) -> bool {
    let Some(newest) = bars.last_mut() else {
        bars.push(update);
        return true;
    };
    if update.time < newest.time
        || (update.time == newest.time
            && (newest.closed || update.candle.volume < newest.candle.volume))
    {
        return false;
    }
    if update.time == newest.time {
        *newest = update;
    } else {
        bars.push(update);
        if bars.len() > RECENT_BARS {
            bars.remove(0);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::time::timeout;

    fn test_bar(time: u64, volume: f64, closed: bool) -> Bar {
        Bar {
            time,
            candle: Candle {
                open: 10.,
                close: 10.,
                high: 10.,
                low: 10.,
                volume,
            },
            closed,
        }
    }

    #[test]
    fn buffers_revisions_then_replays_closes_before_opening_the_next_bucket() {
        let snapshot = vec![test_bar(0, 4., false)];
        let mut buffered = BTreeMap::new();
        buffer_kline(&mut buffered, 62_000, test_bar(60_000, 2., false));
        buffer_kline(&mut buffered, 59_000, test_bar(0, 6., true));
        buffer_kline(&mut buffered, 63_000, test_bar(0, 5., false));
        buffer_kline(&mut buffered, 61_000, test_bar(60_000, 1., false));
        let (bars, time) = reconcile_snapshot(snapshot, &buffered, Interval::M1, 59_500).unwrap();
        assert!(bars[0].closed);
        assert_eq!(bars[0].candle.volume, 6.);
        assert_eq!(bars[1].time, 60_000);
        assert_eq!(bars[1].candle.volume, 2.);
        assert_eq!(time, Some(62_000));
    }

    #[test]
    fn a_live_kline_hole_publishes_repaired_history_before_resuming_frames() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio::task::LocalSet::new().block_on(&runtime, async {
            let instrument = Instrument { kind: MarketKind::Spot, pair: Pair::BTC };
            let (wire, messages) = async_channel::bounded(8);
            let (sender, updates) = async_channel::bounded(32);
            let worker = tokio::task::spawn_local(async move {
                let priority = AtomicU8::new(Interval::M1.priority_bit());
                let requests = std::cell::Cell::new(0);
                drive_stream(&sender, &mut 0, instrument, &priority, messages, KLINE_STALE_AFTER, async |interval, _| {
                    let mut history = vec![test_bar(0, 2., true)];
                    if interval == Interval::M1 {
                        let request = requests.get();
                        requests.set(request + 1);
                        if request > 0 {
                            history.push(test_bar(60_000, 8., true));
                        }
                    }
                    (interval, Some(history), 120_000)
                }).await;
            });
            timeout(Duration::from_secs(3), async {
                while !matches!(updates.recv().await.unwrap(), Update::Snapshot { interval: Interval::M1, .. }) {}
                wire.send(json!({ "data": {"s": "BTCUSDT", "E": 125_000,
                    "k": {"i":"1m","t":120_000,"x":false,"o":"101","h":"102","l":"99","c":"100","v":"3"}}
                }).to_string().into()).await.unwrap();
                while !matches!(updates.recv().await.unwrap(), Update::Retrying(Some(Interval::M1))) {}
                let repaired = loop {
                    match updates.recv().await.unwrap() {
                        Update::Snapshot { interval: Interval::M1, bars, .. } => break bars,
                        Update::Frame { series, .. } if series == Interval::M1.index() => panic!("frame published before snapshot"),
                        _ => {}
                    }
                };
                let resumed = loop {
                    if let Update::Frame { series, bars, .. } = updates.recv().await.unwrap()
                        && series == Interval::M1.index()
                    {
                        break bars;
                    }
                };
                assert_eq!(repaired.as_ref(), resumed.as_ref());
                assert_eq!(resumed.iter().map(|bar| bar.time).collect::<Vec<_>>(), [0, 60_000, 120_000]);
                assert!(resumed[1].closed);
                assert!(!resumed[2].closed);
                assert_eq!(resumed[1].candle.volume, 8.);
            }).await.unwrap();
            worker.abort();
        });
    }

    #[test]
    fn a_stalled_period_resyncs_while_other_periods_and_quotes_keep_arriving() {
        check_stalled_period(true);
    }

    #[test]
    fn a_repaired_period_without_pushes_restarts_the_connection() {
        check_stalled_period(false);
    }

    fn check_stalled_period(resumes: bool) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio::task::LocalSet::new().block_on(&runtime, async {
            let instrument = Instrument {
                kind: MarketKind::Spot,
                pair: Pair::BTC,
            };
            let (wire, messages) = async_channel::bounded(16);
            let (sender, updates) = async_channel::bounded(32);
            let worker = tokio::task::spawn_local(async move {
                drive_stream(
                    &sender,
                    &mut 0,
                    instrument,
                    &AtomicU8::new(Interval::M1.priority_bit() | Interval::M5.priority_bit()),
                    messages,
                    Duration::from_millis(100),
                    async |period, _| (period, Some(vec![test_bar(0, 2., false)]), 0),
                )
                .await
            });
            let kline = |period: &str, time| -> Utf8Bytes {
                json!({"data":{"s":"BTCUSDT","E":time,
                    "k":{"i":period,"t":0,"x":false,"o":"10","h":"10","l":"10","c":"10","v":"3"}
                }})
                .to_string()
                .into()
            };
            timeout(Duration::from_secs(3), async {
                wire.send(kline("1m", 1_000)).await.unwrap();
                wire.send(kline("5m", 1_000)).await.unwrap();
                let mut live = 0;
                while live & 3 != 3 {
                    if let Update::Frame { series, .. } = updates.recv().await.unwrap() {
                        live |= 1 << series;
                    }
                }

                let traffic = wire.clone();
                let active = tokio::spawn(async move {
                    for time in 1_001..1_100 {
                        if traffic.send(kline("5m", time)).await.is_err()
                            || traffic
                                .send(
                                    json!({"data":{"s":"BTCUSDT","e":"24hrMiniTicker",
                            "E":time,"o":"9","c":"10"}})
                                    .to_string()
                                    .into(),
                                )
                                .await
                                .is_err()
                        {
                            break;
                        }
                        sleep(Duration::from_millis(10)).await;
                    }
                });
                let mut resyncing = false;
                let mut quotes = 0;
                loop {
                    match updates.recv().await.unwrap() {
                        Update::Quote(_) => quotes += 1,
                        Update::Retrying(Some(Interval::M1)) => resyncing = true,
                        Update::Retrying(_) => panic!("another stream was interrupted"),
                        Update::Snapshot {
                            interval: Interval::M1,
                            ..
                        } if resyncing => break,
                        Update::Frame { series, .. }
                            if resyncing && series == Interval::M1.index() =>
                        {
                            panic!("snapshot restored the live status without a WebSocket frame")
                        }
                        _ => {}
                    }
                }
                assert!(quotes > 0);
                if !resumes {
                    while let Ok(update) = updates.recv().await {
                        assert!(!matches!(
                            update,
                            Update::Frame { series, .. } if series == Interval::M1.index()
                        ));
                    }
                    active.abort();
                    return;
                }
                wire.send(kline("1m", 1_000)).await.unwrap();
                wire.send(kline("1m", 2_000)).await.unwrap();
                loop {
                    if let Update::Frame {
                        series, event_time, ..
                    } = updates.recv().await.unwrap()
                        && series == Interval::M1.index()
                    {
                        assert_eq!(event_time, 2_000);
                        break;
                    }
                }
                active.abort();
            })
            .await
            .unwrap();
            if resumes {
                worker.abort();
            } else {
                assert_eq!(worker.await.unwrap(), None);
            }
        });
    }

    #[test]
    fn recovery_rejects_a_hole_and_retains_buffer_until_a_newer_snapshot() {
        let mut buffered = BTreeMap::new();
        buffer_kline(&mut buffered, 125_000, test_bar(120_000, 3., false));
        let before_gap = vec![test_bar(0, 2., true)];
        assert!(reconcile_snapshot(before_gap, &buffered, Interval::M1, 60_000).is_none());

        let repaired = vec![test_bar(0, 2., true), test_bar(60_000, 8., true)];
        let (bars, time) = reconcile_snapshot(repaired, &buffered, Interval::M1, 123_000).unwrap();
        assert_eq!(bars.len(), 3);
        assert_eq!(time, Some(125_000));
        assert_eq!(buffered.len(), 1);
    }

    #[test]
    fn older_open_events_cannot_replace_the_snapshot() {
        let mut buffered = BTreeMap::new();
        buffer_kline(&mut buffered, 9_999, test_bar(0, 6., false));
        let snapshot = vec![test_bar(0, 7., false)];
        let (bars, time) = reconcile_snapshot(snapshot, &buffered, Interval::M1, 10_000).unwrap();
        assert_eq!(bars[0].candle.volume, 7.);
        assert_eq!(time, None);
    }

    #[test]
    fn exchange_info_uses_filters_and_preserves_market_status() {
        let data = json!({ "symbols": [{
            "symbol": "BTCUSDT", "quoteAsset": "USDT", "contractType": "PERPETUAL", "status": "HALT",
            "pricePrecision": 7, "quantityPrecision": 1,
            "filters": [{"filterType": "PRICE_FILTER", "tickSize": "0.050000"},
                        {"filterType": "LOT_SIZE", "stepSize": "0.001000"}]
        }]});
        let catalog = decode_symbol_catalog(&data, MarketKind::Perpetual);
        assert_eq!(
            catalog.get(&Pair::BTC).copied(),
            Some(SymbolMetadata {
                price_decimals: 2,
                quantity_decimals: 3,
                trading: false,
            })
        );
        assert!(!catalog.contains_key(&Pair::ETH));
        assert_eq!(step_decimals("1.000"), Some(0));
        assert_eq!(step_decimals("0.000"), None);
    }

    #[test]
    fn catalog_includes_unicode_symbols_and_filters_market_type_and_status() {
        let row = |symbol: &str, quote: &str, contract: &str, status: &str, spot: bool| {
            json!({
                "symbol": symbol, "quoteAsset": quote, "contractType": contract,
                "status": status, "isSpotTradingAllowed": spot,
                "filters": [{"filterType": "PRICE_FILTER", "tickSize": "0.00000001"},
                            {"filterType": "LOT_SIZE", "stepSize": "1.000"}]
            })
        };
        let spot = json!({"symbols": [
            row("币安人生USDT", "USDT", "", "TRADING", true),
            row("SHIBUSDT", "USDT", "", "TRADING", false),
            row("DOGEUSDC", "USDC", "", "TRADING", true),
        ]});
        let spot = decode_symbol_catalog(&spot, MarketKind::Spot);
        let unicode = Pair::from_symbol("币安人生USDT").unwrap();
        assert_eq!(spot[&unicode].price_decimals, 8);
        assert!(spot[&unicode].trading);
        assert!(!spot[&Pair::from_symbol("SHIBUSDT").unwrap()].trading);
        assert_eq!(spot.len(), 2);

        let futures = json!({"symbols": [
            row("DOGEUSDT", "USDT", "PERPETUAL", "TRADING", false),
            row("ETHUSDT", "USDT", "CURRENT_QUARTER", "TRADING", false),
            row("BTCUSDT", "USDT", "PERPETUAL", "HALT", false),
            row("SOLUSDC", "USDC", "PERPETUAL", "TRADING", false),
        ]});
        let futures = decode_symbol_catalog(&futures, MarketKind::Perpetual);
        assert_eq!(futures.len(), 2);
        assert!(futures[&Pair::from_symbol("DOGEUSDT").unwrap()].trading);
        assert!(!futures[&Pair::BTC].trading);
    }

    #[test]
    #[ignore = "queries Binance's public spot exchange information"]
    fn binance_spot_exchange_info_smoke() {
        let receiver = subscribe_symbol_metadata(MarketKind::Spot);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let catalog = timeout(Duration::from_secs(15), receiver.recv())
                .await
                .unwrap()
                .unwrap();
            let CatalogUpdate::Ready(catalog) = catalog else {
                panic!("spot catalog did not load");
            };
            assert!(catalog.values().filter(|metadata| metadata.trading).count() > 100);
            assert!(Pair::DEFAULTS.iter().all(|pair| catalog[pair].trading));
            assert_eq!(
                catalog[&Pair::from_symbol("SHIBUSDT").unwrap()].price_decimals,
                8
            );
        });
    }

    #[test]
    fn recent_updates_keep_paged_bars_and_replace_overlapping_candles() {
        let bar = |number, closed| Bar {
            time: number * Interval::M1.duration(),
            candle: Candle {
                open: 1.,
                high: 1.,
                low: 1.,
                close: 1.,
                volume: 1.,
            },
            closed,
        };
        let loaded = prepend_older(
            &[bar(7, true), bar(8, true)],
            &[bar(9, true), bar(10, false)],
        );
        let revised = extend_recent(
            &loaded,
            [bar(10, true), bar(11, false)].into(),
            Interval::M1,
        );
        assert_eq!(
            revised
                .iter()
                .map(|bar| bar.time / 60_000)
                .collect::<Vec<_>>(),
            [7, 8, 9, 10, 11]
        );
        assert!(revised[3].closed);
        let disconnected = extend_recent(&revised, [bar(13, true)].into(), Interval::M1);
        assert_eq!(disconnected.len(), 1);
    }

    #[test]
    #[ignore = "makes requests to Binance's public spot historical endpoint"]
    fn binance_history_page_smoke() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let instrument = Instrument {
                kind: MarketKind::Spot,
                pair: Pair::BTC,
            };
            let interval = Interval::M5;
            let before = 1_767_225_600_000;
            let page = fetch_older(instrument, interval, before)
                .await
                .expect("older bars retrieved");
            assert_eq!(page.len(), HISTORY_PAGE);
            assert_eq!(page.last().unwrap().time + interval.duration(), before);
        });
    }

    #[test]
    #[ignore = "makes requests to Binance's public REST API"]
    fn binance_snapshots_can_finish_without_a_socket() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let client = Client::builder()
                .timeout(Duration::from_secs(9))
                .build()
                .unwrap();
            let instrument = Instrument {
                kind: MarketKind::Spot,
                pair: Pair::BNB,
            };
            let server_time = request(&client, instrument.kind, "time")
                .await
                .ok()
                .and_then(|value| value["serverTime"].as_u64())
                .expect("exchange clock");
            let (wire, messages) = async_channel::bounded(1);
            drop(wire);
            let (sender, updates) = async_channel::bounded(12);
            let priority = AtomicU8::new(Interval::M5.priority_bit());
            let clock = (server_time, Instant::now());

            drive_stream(
                &sender,
                &mut 0,
                instrument,
                &priority,
                messages,
                KLINE_STALE_AFTER,
                async |interval, delay| {
                    snapshot_job(&client, instrument, interval, clock, delay).await
                },
            )
            .await;

            let mut ready = 0;
            while let Ok(update) = updates.try_recv() {
                if let Update::Snapshot { interval, bars, .. } = update {
                    assert_eq!(bars.len(), RECENT_BARS);
                    ready |= interval.priority_bit();
                }
            }
            assert_eq!(ready.count_ones() as usize, Interval::ALL.len());
        });
    }

    #[test]
    #[ignore = "makes requests to Binance's public market data service"]
    fn binance_public_smoke() {
        let feed = subscribe(
            Instrument {
                kind: MarketKind::Spot,
                pair: Pair::BNB,
            },
            Arc::new(AtomicU8::new(Interval::M5.priority_bit())),
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut snapshots = [false; Interval::ALL.len()];
            let mut streams = [false; Interval::ALL.len()];
            let receive = async {
                while let Ok(update) = feed.recv().await {
                    match update {
                        Update::Snapshot {
                            interval,
                            bars,
                            observed_at,
                        } => {
                            assert!(observed_at >= bars.last().unwrap().time);
                            snapshots[interval.index()] = bars.len() == RECENT_BARS;
                        }
                        Update::Frame {
                            series,
                            bars,
                            event_time,
                        } => {
                            assert!(!bars.is_empty());
                            assert!(event_time >= bars.last().unwrap().time);
                            assert!(
                                snapshots[series],
                                "stream delivered before its REST snapshot"
                            );
                            streams[series] = true;
                            if streams.iter().all(|value| *value) {
                                break;
                            }
                        }
                        Update::DailyOpen(_, _) | Update::Quote(_) => {}
                        Update::Restricted => panic!("spot market restricted"),
                        Update::Retrying(_) => eprintln!("feed is retrying"),
                    }
                }
            };
            let _ = timeout(Duration::from_secs(35), receive).await;
            assert_eq!(
                snapshots,
                [true; Interval::ALL.len()],
                "REST snapshots were not loaded"
            );
            assert_eq!(
                streams,
                [true; Interval::ALL.len()],
                "each WebSocket interval must deliver a frame"
            );
        });
    }

    #[test]
    #[ignore = "makes requests to Binance's public ticker endpoint"]
    fn binance_rolling_quotes_smoke() {
        let pair = Pair::from_symbol("DOGEUSDT").unwrap();
        let feed = subscribe(
            Instrument {
                kind: MarketKind::Spot,
                pair,
            },
            Arc::new(AtomicU8::new(Interval::M5.priority_bit())),
        );
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(async {
                timeout(Duration::from_secs(20), async {
                    let mut first_quote = None;
                    let mut candle_seen = false;
                    let mut live_quote = false;
                    while let Ok(update) = feed.recv().await {
                        match update {
                            Update::Quote(quote) => {
                                let first = first_quote.get_or_insert(quote.time);
                                live_quote |= quote.time > *first;
                            }
                            Update::Frame { bars, .. } => {
                                assert!(bars.last().unwrap().candle.close > 0.);
                                candle_seen = true;
                            }
                            _ => {}
                        }
                        if candle_seen && live_quote {
                            return;
                        }
                    }
                    panic!("dynamic spot feed closed unexpectedly");
                })
                .await
                .expect("no K-line and rolling quotes for DOGE");
            });
    }

    #[test]
    #[ignore = "loads a Unicode spot symbol from Binance REST and WebSocket"]
    fn binance_unicode_symbol_delivers_a_live_candle() {
        let instrument = Instrument {
            kind: MarketKind::Spot,
            pair: Pair::from_symbol("币安人生USDT").unwrap(),
        };
        let feed = subscribe(
            instrument,
            Arc::new(AtomicU8::new(Interval::M1.priority_bit())),
        );
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(async {
                timeout(Duration::from_secs(22), async {
                    while let Ok(update) = feed.recv().await {
                        if let Update::Frame { bars, .. } = update {
                            assert!(bars.last().unwrap().candle.close > 0.);
                            return;
                        }
                    }
                    panic!("Unicode spot feed closed");
                })
                .await
                .expect("no live candle for Unicode spot symbol")
            });
    }

    #[test]
    #[ignore = "makes requests to Binance's public USDⓈ-M futures feed"]
    fn binance_perpetual_access_smoke() {
        let feed = subscribe(
            Instrument {
                kind: MarketKind::Perpetual,
                pair: Pair::BTC,
            },
            Arc::new(AtomicU8::new(Interval::M5.priority_bit())),
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            timeout(Duration::from_secs(30), async {
                let mut snapshots = [false; Interval::ALL.len()];
                while let Ok(update) = feed.recv().await {
                    match update {
                        Update::Restricted => {
                            eprintln!("Binance USDⓈ-M REST returned HTTP 451; regional restriction surfaced");
                            return;
                        }
                        Update::Snapshot { interval, bars, .. } => {
                            snapshots[interval.index()] = bars.len() == RECENT_BARS;
                        }
                        Update::Frame { series, .. } => {
                            assert!(snapshots[series]);
                            return;
                        }
                        _ => {}
                    }
                }
                panic!("USDⓈ-M feed closed without a frame or regional restriction");
            }).await.expect("USDⓈ-M feed did not report a result");
        });
    }

    #[test]
    fn merges_revisions_and_rejects_packets_that_would_undo_close() {
        let rows = json!([
            [0, "100", "104", "98", "101", "2", 299999],
            [300000, "101", "106", "100", "104", "3", 599999]
        ]);
        let mut bars = decode_history(&rows, 510000).unwrap();
        assert!(bars[0].closed);
        assert!(!bars[1].closed);

        let update = |closed: bool, volume: u32| {
            let frame = json!({"data":{"s":"BTCUSDT","E":590000,"k":{
                "i":"5m","t":300000,"x":closed,"o":"101","h":"106","l":"100","c":"105","v":volume.to_string()
            }}});
            decode_stream(&frame["data"]).unwrap().2
        };
        assert!(!merge(&mut bars, update(false, 2)));
        assert!(merge(&mut bars, update(false, 4)));
        assert!(merge(&mut bars, update(true, 4)));
        assert!(!merge(&mut bars, update(false, 5)));
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[1].candle.close, 105.);
        assert!(bars[1].closed);
    }
}
