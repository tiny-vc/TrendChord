use std::{
    collections::VecDeque,
    time::{Duration, Instant as ObservedAt},
};

use async_channel::Sender;
use futures_util::future::{join, select};
use gpui::{Context, Task};
use serde_json::Value;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use zed_reqwest::Client;

use super::{
    binance_net::{PublicSocket, RequestError, request, request_url, retry_delay},
    instruments::{MarketKind, Pair, encode_symbol},
};

const INTEREST_POLL: Duration = Duration::from_secs(15);
const MARK_DEADLINE: Duration = Duration::from_secs(10);
const INTEREST_HISTORY_URL: &str = "https://fapi.binance.com/futures/data/openInterestHist";
pub const LIQUIDATION_WINDOW_MS: u64 = 5 * 60_000;
pub const LIQUIDATION_CAPACITY: usize = 48;
pub const IMPACT_LIFETIME: Duration = Duration::from_millis(880);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Connecting,
    Live,
    Retrying,
    Restricted,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub time: u64,
    pub value: f64,
    pub starts_segment: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub time: u64,
    pub price: f64,
    pub index: f64,
    pub funding: f64,
    pub next_funding: Option<u64>,
}

impl Mark {
    pub fn premium_bps(self) -> f64 {
        (self.price / self.index - 1.) * 10_000.
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Liquidation {
    pub time: u64,
    pub long: bool,
    pub average: f64,
    pub filled: f64,
}

impl Liquidation {
    pub fn notional(self) -> f64 {
        self.average * self.filled
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ObservedLiquidation {
    pub order: Liquidation,
    pub(super) received: ObservedAt,
    impact: bool,
}

impl ObservedLiquidation {
    pub fn phase(self, now: ObservedAt) -> Option<f32> {
        let elapsed = now.checked_duration_since(self.received)?;
        (self.impact && elapsed < IMPACT_LIFETIME)
            .then_some(elapsed.as_secs_f32() / IMPACT_LIFETIME.as_secs_f32())
    }
}

enum Update {
    Mark(Mark),
    Liquidation(Liquidation),
    Interest(Sample),
    InterestHistory(Vec<Sample>),
    StreamStatus(Status),
    InterestStatus(Status),
}

#[derive(Default)]
pub struct Data {
    pub stream_status: Status,
    pub interest_status: Status,
    pub mark: Option<Mark>,
    pub stream_since: Option<u64>,
    pub premium: VecDeque<Sample>,
    pub interest: VecDeque<Sample>,
    pub interest_history: Vec<Sample>,
    pub liquidations: VecDeque<ObservedLiquidation>,
}

impl Data {
    fn receive(&mut self, update: Update) {
        self.receive_at(update, ObservedAt::now());
    }

    fn receive_at(&mut self, update: Update, now: ObservedAt) {
        match update {
            Update::Mark(mark) => {
                if self.mark.is_some_and(|prior| mark.time <= prior.time) {
                    return;
                }
                let new_segment = self.stream_since.is_none();
                self.stream_since.get_or_insert(mark.time);
                self.stream_status = Status::Live;
                self.mark = Some(mark);
                push_bounded(
                    &mut self.premium,
                    Sample {
                        time: mark.time,
                        value: mark.premium_bps(),
                        starts_segment: new_segment,
                    },
                    300,
                );
            }
            Update::Interest(mut sample) => {
                if let Some(previous) = self.interest.back() {
                    if sample.time <= previous.time {
                        return;
                    }
                    sample.starts_segment = self.interest_status != Status::Live
                        || sample.time - previous.time > 2 * INTEREST_POLL.as_millis() as u64;
                }
                self.interest_status = Status::Live;
                push_bounded(&mut self.interest, sample, 240);
            }
            Update::InterestHistory(mut history) => {
                history.sort_by_key(|point| point.time);
                history.dedup_by_key(|point| point.time);
                for i in 1..history.len() {
                    history[i].starts_segment = history[i].time - history[i - 1].time != 300_000;
                }
                self.interest_history = history;
            }
            Update::Liquidation(order) => {
                if self.liquidations.iter().any(|prior| prior.order == order) {
                    return;
                }
                let recent = self
                    .liquidations
                    .iter()
                    .rev()
                    .filter(|prior| {
                        now.saturating_duration_since(prior.received).as_millis()
                            < u128::from(LIQUIDATION_WINDOW_MS)
                    })
                    .take(24)
                    .map(|prior| prior.order.notional())
                    .collect::<Vec<_>>();
                let impact = order.notional() >= impact_threshold(recent);
                push_bounded(
                    &mut self.liquidations,
                    ObservedLiquidation {
                        order,
                        received: now,
                        impact,
                    },
                    LIQUIDATION_CAPACITY,
                );
            }
            Update::StreamStatus(status) => {
                self.stream_status = status;
                self.stream_since = None;
            }
            Update::InterestStatus(status) => self.interest_status = status,
        }
    }

    pub fn impacts(&self, now: ObservedAt) -> impl Iterator<Item = (Liquidation, f32)> + '_ {
        self.liquidations
            .iter()
            .rev()
            .filter_map(move |record| {
                (self.stream_status == Status::Live)
                    .then(|| record.phase(now))
                    .flatten()
                    .map(|phase| (record.order, phase))
            })
            .take(3)
    }
}

fn impact_threshold(mut recent: Vec<f64>) -> f64 {
    if recent.len() < 8 {
        return 25_000.;
    }
    recent.sort_by(f64::total_cmp);
    let rank = (recent.len() * 9).div_ceil(10) - 1;
    recent[rank].max(10_000.)
}

pub const DEMO_START: u64 = 43_200_000;
pub const DEMO_WINDOW_MS: u64 = 10_000;
pub const DEMO_HITS: [u8; 3] = [1, 4, 7];

impl Data {
    pub(super) fn from_replay(
        market_start: u64,
        started: ObservedAt,
        time: u64,
        price: f64,
        orders: impl IntoIterator<Item = Liquidation>,
    ) -> Self {
        let mut data = Self {
            stream_since: Some(market_start),
            ..Self::default()
        };
        for order in orders {
            let received = started + Duration::from_millis(order.time - market_start);
            data.receive_at(Update::Liquidation(order), received);
        }
        data.receive_at(
            Update::Mark(Mark {
                time,
                price,
                index: price,
                funding: 0.,
                next_funding: None,
            }),
            started + Duration::from_millis(time - market_start),
        );
        data
    }
}

pub fn demo(elapsed: u64, started: ObservedAt) -> Data {
    let mut data = Data::default();
    let baseline = DEMO_START.saturating_sub(1_000);
    let mark = |time, price| {
        Update::Mark(Mark {
            time,
            price,
            index: 67_200.,
            funding: 0.000072,
            next_funding: Some(DEMO_START + 3_600_000),
        })
    };
    data.receive_at(mark(baseline, 67_196.), started);
    for (offset, long, average, filled) in [
        (0, true, 67_186., 0.08),
        (u64::from(DEMO_HITS[0]) * 1_000, true, 67_083., 0.74),
        (2_965, true, 67_110., 0.11),
        (3_035, true, 67_101., 0.21),
        (u64::from(DEMO_HITS[1]) * 1_000, false, 67_281., 1.61),
        (5_000, false, 67_300., 0.15),
        (u64::from(DEMO_HITS[2]) * 1_000, true, 67_055., 2.56),
        (8_000, true, 67_098., 0.06),
    ] {
        if offset <= elapsed {
            data.receive_at(
                Update::Liquidation(Liquidation {
                    time: DEMO_START + offset,
                    long,
                    average,
                    filled,
                }),
                started + Duration::from_millis(offset),
            );
        }
    }
    for offset in (0..=elapsed.min(DEMO_WINDOW_MS)).step_by(250) {
        let value = (offset as f64 / 580.).sin() * 28. - 8.;
        data.receive_at(
            mark(DEMO_START + offset, 67_200. + value),
            started + Duration::from_millis(offset),
        );
    }
    data.receive_at(
        Update::InterestHistory(
            [
                87_940., 88_050., 87_680., 88_420., 88_900., 88_350., 89_100., 90_060., 90_240.,
                89_970., 90_850., 91_210.,
            ]
            .into_iter()
            .enumerate()
            .map(|(i, value)| Sample {
                time: DEMO_START - (12 - i as u64) * 300_000,
                value,
                starts_segment: true,
            })
            .collect(),
        ),
        started,
    );
    data.receive_at(
        Update::Interest(Sample {
            time: DEMO_START + elapsed,
            value: 91_230. + elapsed as f64 / 220.,
            starts_segment: true,
        }),
        started,
    );
    data
}

fn push_bounded<T>(queue: &mut VecDeque<T>, item: T, capacity: usize) {
    if queue.len() == capacity {
        queue.pop_front();
    }
    queue.push_back(item);
}

pub struct Feed {
    pub pair: Pair,
    pub data: Data,
    _listener: Task<()>,
}

impl Feed {
    pub fn new(pair: Pair, cx: &mut Context<Self>) -> Self {
        let (sender, feed) = async_channel::bounded(32);
        std::thread::spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                let client = Client::new();
                let jobs = join(
                    stream(&sender, pair),
                    join(
                        poll_interest(&sender, &client, pair),
                        load_history(&sender, &client, pair),
                    ),
                );
                runtime.block_on(select(Box::pin(sender.closed()), Box::pin(jobs)));
            }
        });
        let listener = cx.spawn(async move |weak, cx| {
            while let Ok(update) = feed.recv().await {
                if weak
                    .update(cx, |entity: &mut Self, cx| {
                        entity.data.receive(update);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            pair,
            data: Data::default(),
            _listener: listener,
        }
    }
}

fn number(value: &Value) -> Option<f64> {
    let number: f64 = value.as_str()?.parse().ok()?;
    number.is_finite().then_some(number)
}

fn positive(value: &Value) -> Option<f64> {
    number(value).filter(|value| *value > 0.)
}

fn timestamp(value: &Value) -> Option<u64> {
    value.as_u64().filter(|&time| time != 0)
}

fn sample(payload: &Value, time: &str, quantity: &str) -> Option<Sample> {
    Some(Sample {
        time: timestamp(&payload[time])?,
        value: number(&payload[quantity]).filter(|value| *value >= 0.)?,
        starts_segment: true,
    })
}

fn decode_stream(value: &Value, pair: Pair) -> Option<Update> {
    let data = value.get("data").unwrap_or(value);
    if data
        .get("st")
        .and_then(Value::as_u64)
        .is_some_and(|kind| kind != 1)
    {
        return None;
    }
    match data["e"].as_str()? {
        "markPriceUpdate" if data["s"].as_str()? == pair.symbol() => Some(Update::Mark(Mark {
            time: timestamp(&data["E"])?,
            price: positive(&data["p"])?,
            index: positive(&data["i"])?,
            funding: number(&data["r"])?,
            next_funding: timestamp(&data["T"]),
        })),
        "forceOrder" => {
            let order = &data["o"];
            if order["s"].as_str()? != pair.symbol() {
                return None;
            }
            let long = match order["S"].as_str()? {
                "SELL" => true,
                "BUY" => false,
                _ => return None,
            };
            let order = Liquidation {
                time: timestamp(&order["T"])?,
                long,
                average: positive(&order["ap"])?,
                filled: positive(&order["z"])?,
            };
            order
                .notional()
                .is_finite()
                .then_some(Update::Liquidation(order))
        }
        _ => None,
    }
}

async fn stream(sender: &Sender<Update>, pair: Pair) {
    let lower = encode_symbol(&pair.symbol().to_ascii_lowercase());
    let url = MarketKind::Perpetual.combined(&format!("{lower}@markPrice@1s/{lower}@forceOrder"));
    let mut failures = 0_u32;
    loop {
        match PublicSocket::connect_checked(&url).await {
            Ok(mut socket) => {
                let mut last_mark = 0;
                let mut deadline = Instant::now() + MARK_DEADLINE;
                while let Ok(Some(text)) = timeout_at(deadline, socket.next_text()).await {
                    let update = serde_json::from_str(&text)
                        .ok()
                        .and_then(|data| decode_stream(&data, pair));
                    if let Some(update) = update {
                        if let Update::Mark(mark) = update {
                            if mark.time <= last_mark {
                                continue;
                            }
                            last_mark = mark.time;
                            failures = 0;
                            deadline = Instant::now() + MARK_DEADLINE;
                        }
                        if sender.send(update).await.is_err() {
                            return;
                        }
                    }
                }
            }
            Err(RequestError::Restricted) => {
                let _ = sender.send(Update::StreamStatus(Status::Restricted)).await;
                return;
            }
            Err(RequestError::Unavailable) => {}
        }
        if sender
            .send(Update::StreamStatus(Status::Retrying))
            .await
            .is_err()
        {
            return;
        }
        sleep(retry_delay(failures)).await;
        failures = failures.saturating_add(1);
    }
}

async fn poll_interest(sender: &Sender<Update>, client: &Client, pair: Pair) {
    let path = format!("openInterest?symbol={}", encode_symbol(pair.symbol()));
    loop {
        let response = timeout(
            Duration::from_secs(45),
            request(client, MarketKind::Perpetual, &path),
        )
        .await;
        let update = match response {
            Ok(Err(RequestError::Restricted)) => {
                let _ = sender
                    .send(Update::InterestStatus(Status::Restricted))
                    .await;
                return;
            }
            Ok(Ok(payload)) if payload["symbol"].as_str() == Some(pair.symbol()) => {
                sample(&payload, "time", "openInterest")
                    .map_or(Update::InterestStatus(Status::Retrying), Update::Interest)
            }
            _ => Update::InterestStatus(Status::Retrying),
        };
        if sender.send(update).await.is_err() {
            return;
        }
        sleep(INTEREST_POLL).await;
    }
}

async fn load_history(sender: &Sender<Update>, client: &Client, pair: Pair) {
    let url = format!(
        "{INTEREST_HISTORY_URL}?symbol={}&period=5m&limit=12",
        encode_symbol(pair.symbol())
    );
    if let Ok(Ok(payload)) = timeout(
        Duration::from_secs(45),
        request_url(client, MarketKind::Perpetual, &url),
    )
    .await
        && let Some(rows) = payload.as_array()
    {
        let history = rows
            .iter()
            .filter(|row| row["symbol"].as_str() == Some(pair.symbol()))
            .filter_map(|row| sample(row, "timestamp", "sumOpenInterest"))
            .collect();
        let _ = sender.send(Update::InterestHistory(history)).await;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn mark(time: u64) -> Value {
        json!({"stream":"btcusdt@markPrice@1s","data":{
            "e":"markPriceUpdate","E":time,"s":"BTCUSDT","p":"101","i":"100","r":"-0.0001","T":120000,
            "st":1
        }})
    }

    fn liquidation(side: &str, filled: &str) -> Value {
        json!({"e":"forceOrder","E":99001,"o":{
            "s":"BTCUSDT","S":side,"q":"2","p":"160","ap":"100","z":filled,"l":"0.1","T":99000
        }})
    }

    #[test]
    fn funding_premium_and_coverage_keep_their_exchange_semantics() {
        let mut data = Data::default();
        let update = decode_stream(&mark(100_000), Pair::BTC).unwrap();
        data.receive(update);
        let value = data.mark.unwrap();
        assert!((value.premium_bps() - 100.).abs() < 1e-9);
        assert_eq!(value.funding, -0.0001);
        assert_eq!(value.next_funding, Some(120_000));
        assert_eq!(data.stream_since, Some(100_000));
        assert_eq!(data.stream_status, Status::Live);
        data.receive(Update::StreamStatus(Status::Retrying));
        assert_eq!(data.stream_since, None);
        data.receive(decode_stream(&mark(99_999), Pair::BTC).unwrap());
        assert_eq!(data.stream_status, Status::Retrying);
        data.receive(decode_stream(&mark(105_000), Pair::BTC).unwrap());
        assert_eq!(data.stream_since, Some(105_000));
        assert!(data.premium[1].starts_segment);
        let mut wrong_kind = mark(110_000);
        wrong_kind["data"]["st"] = 2.into();
        assert!(decode_stream(&wrong_kind, Pair::BTC).is_none());
        assert!(decode_stream(&mark(110_000), Pair::ETH).is_none());
    }

    #[test]
    fn liquidation_uses_filled_amount_and_average_and_ignores_duplicate_snapshots() {
        let mut data = Data::default();
        let sell = liquidation("SELL", "0.75");
        for _ in 0..2 {
            data.receive(decode_stream(&sell, Pair::BTC).unwrap());
        }
        data.receive(decode_stream(&liquidation("BUY", "0.25"), Pair::BTC).unwrap());
        assert_eq!(data.liquidations.len(), 2);
        assert!(data.liquidations[0].order.long);
        assert!(!data.liquidations[1].order.long);
        assert_eq!(data.liquidations[0].order.time, 99_000);
        assert_eq!(data.liquidations[0].order.notional(), 75.);
        assert!(decode_stream(&liquidation("SELL", "0"), Pair::BTC).is_none());
    }

    #[test]
    fn liquidation_demo_plays_three_directional_impacts_once() {
        let start = ObservedAt::now();
        for (i, second) in DEMO_HITS.into_iter().enumerate() {
            let offset = u64::from(second) * 1_000;
            let now = start + Duration::from_millis(offset);
            let before = demo(offset - 1, start);
            assert!(before.impacts(now).next().is_none());
            let data = demo(offset, start);
            let mut impacts = data.impacts(now);
            let (order, phase) = impacts.next().unwrap();
            assert_eq!(order.time, DEMO_START + offset);
            assert_eq!(order.long, i != 1);
            assert_eq!(phase, 0.);
            assert!(impacts.next().is_none());
            assert!(data.impacts(now + IMPACT_LIFETIME).next().is_none());
        }
    }

    #[test]
    fn impact_threshold_uses_prior_snapshots_and_disconnect_suppresses_pulse() {
        let now = ObservedAt::now();
        assert_eq!(impact_threshold(vec![900.; 8]), 10_000.);
        assert_eq!(impact_threshold(vec![80_000.; 8]), 80_000.);
        assert_eq!(impact_threshold(vec![90_000.; 7]), 25_000.);
        let mut data = demo(0, now);
        let order = Liquidation {
            time: DEMO_START + 1,
            long: false,
            average: 100.,
            filled: 1_000.,
        };
        data.receive_at(Update::Liquidation(order), now);
        data.receive_at(Update::Liquidation(order), now + Duration::from_millis(100));
        let impacts = data
            .impacts(now + Duration::from_millis(200))
            .collect::<Vec<_>>();
        assert_eq!(impacts.len(), 1);
        assert!((impacts[0].1 - 200. / 880.).abs() < 1e-5);
        data.receive_at(Update::StreamStatus(Status::Retrying), now);
        assert!(data.impacts(now).next().is_none());
    }

    #[test]
    fn interest_preserves_last_sample_but_starts_a_new_line_after_disconnect() {
        let mut data = Data::default();
        let point = |time, size| {
            sample(
                &json!({"time":time,"openInterest":size}),
                "time",
                "openInterest",
            )
            .unwrap()
        };
        data.receive(Update::Interest(point(100_000, "11")));
        data.receive(Update::Interest(point(115_000, "12")));
        assert!(!data.interest.back().unwrap().starts_segment);
        data.receive(Update::InterestStatus(Status::Retrying));
        data.receive(Update::Interest(point(115_000, "18")));
        assert_eq!(data.interest.back().unwrap().value, 12.);
        assert_eq!(data.interest_status, Status::Retrying);
        data.receive(Update::Interest(point(155_000, "14")));
        assert!(data.interest.back().unwrap().starts_segment);
        assert_eq!(data.interest_status, Status::Live);
    }
}
