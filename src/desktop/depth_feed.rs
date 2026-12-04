use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

use super::binance_net::{PublicSocket, request, retry_delay, wait_for_rest};
use super::instruments::{Instrument, MarketKind, PRICE_SCALE, Pair, encode_symbol};
use super::market_cache;

use async_channel::{Receiver, Sender};
use price_action::order_flow::Level;
use serde_json::Value;
use tokio::time::sleep;
use zed_reqwest::Client;

pub const DISPLAY_LEVELS: usize = 24;
const HEAT_LEVELS: usize = 80;
const SNAPSHOT_LEVELS: usize = 500;
pub const HISTORY_MS: u64 = 90_000;
const PUBLISH_RATE: Duration = Duration::from_millis(500);
const CACHE_INTERVAL: Duration = Duration::from_secs(5);
const CHANGE_GAP_MS: u64 = 1_500;
const CHANGE_INTERVAL: Duration = Duration::from_millis(650);
pub(super) const CHANGE_LIFETIME: Duration = Duration::from_millis(920);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookSide {
    Bid,
    Ask,
}

impl BookSide {
    pub const ALL: [Self; 2] = [Self::Bid, Self::Ask];
}

#[derive(Clone, Copy, Debug)]
pub struct DepthChange {
    pub side: BookSide,
    pub price_ticks: u64,
    pub quantity: f64,
    pub time: u64,
    pub started: Instant,
}

impl DepthChange {
    pub fn phase(self, now: Instant) -> Option<f32> {
        let age = now.checked_duration_since(self.started)?;
        (age < CHANGE_LIFETIME).then(|| age.as_secs_f32() / CHANGE_LIFETIME.as_secs_f32())
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct HeatLevel {
    pub price_ticks: u64,
    pub bid: f64,
    pub ask: f64,
}

#[derive(Debug)]
pub struct HeatSample {
    step: u64,
    pub time: u64,
    pub midpoint_ticks: f64,
    pub levels: Vec<HeatLevel>,
    pub change: Option<DepthChange>,
    pub restored: bool,
    pub starts_segment: bool,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct SavedHeatSample {
    step: u64,
    time: u64,
    midpoint_ticks: f64,
    levels: Vec<HeatLevel>,
    #[serde(default)]
    starts_segment: bool,
}

impl SavedHeatSample {
    fn recent(samples: Vec<Self>, before: u64) -> VecDeque<Arc<HeatSample>> {
        let mut kept = VecDeque::<Arc<HeatSample>>::new();
        for sample in samples.into_iter().filter(|sample| {
            before
                .checked_sub(sample.time)
                .is_some_and(|age| age > 0 && age <= HISTORY_MS)
                && sample.step > 0
                && sample.midpoint_ticks > 0.
                && sample.levels.len() <= HEAT_LEVELS * 2
                && sample
                    .levels
                    .windows(2)
                    .all(|pair| pair[0].price_ticks < pair[1].price_ticks)
        }) {
            if kept.back().is_some_and(|last| sample.time <= last.time) {
                continue;
            }
            kept.push_back(Arc::new(HeatSample {
                step: sample.step,
                time: sample.time,
                midpoint_ticks: sample.midpoint_ticks,
                levels: sample.levels,
                change: None,
                restored: true,
                starts_segment: sample.starts_segment,
            }));
            if kept.len() > 184 {
                kept.pop_front();
            }
        }
        kept
    }

    fn save(instrument: Instrument, history: &VecDeque<Arc<HeatSample>>) {
        let samples: Vec<_> = history
            .iter()
            .map(|sample| Self {
                step: sample.step,
                time: sample.time,
                midpoint_ticks: sample.midpoint_ticks,
                levels: sample.levels.clone(),
                starts_segment: sample.starts_segment,
            })
            .collect();
        market_cache::save("heat", instrument, &samples);
    }
}

#[derive(Debug)]
pub struct Frame {
    pub heat_step: u64,
    pub time: u64,
    pub pair: Pair,
    pub bids: Vec<Level>,
    pub asks: Vec<Level>,
    pub history: Vec<Arc<HeatSample>>,
    pub last_change: Option<DepthChange>,
}

pub(super) const DEMO_SECOND_CHANGE: u8 = 3;
pub(super) const DEMO_THIRD_CHANGE: u8 = 6;
const HEAT_WALLS: [(BookSide, u64, i16, i16, f64); 10] = [
    (BookSide::Bid, 67_080, -24, -6, 5.),
    (BookSide::Bid, 67_095, -24, 3, 9.),
    (BookSide::Ask, 67_125, -24, -10, 13.),
    (BookSide::Ask, 67_145, -16, 4, 17.),
    (BookSide::Bid, 67_115, -7, 16, 11.),
    (BookSide::Ask, 67_175, 2, 25, 18.),
    (BookSide::Bid, 67_130, 7, 21, 8.),
    (BookSide::Ask, 67_190, 16, 43, 20.),
    (BookSide::Bid, 67_155, 28, 43, 17.),
    (BookSide::Ask, 67_205, 31, 43, 10.),
];

impl Frame {
    pub(super) fn demo_heat(started: Instant, through: u8, window_seconds: u64) -> Self {
        let mut final_frame = None;
        Self::heat_replay(
            started,
            super::perpetual_feed::DEMO_START,
            through,
            window_seconds,
            false,
            |frame| {
                final_frame = Some(frame);
            },
        );
        final_frame.expect("demo has a bid and an ask")
    }

    pub(super) fn dense_heat_replay(
        started: Instant,
        market_start: u64,
        through: u8,
        window_seconds: u64,
    ) -> Vec<Arc<Self>> {
        let mut frames = Vec::with_capacity(usize::from(through) + 1);
        Self::heat_replay(
            started,
            market_start,
            through,
            window_seconds,
            true,
            |frame| {
                frames.push(Arc::new(frame));
            },
        );
        frames
    }

    fn heat_replay(
        started: Instant,
        market_start: u64,
        through: u8,
        window_seconds: u64,
        dense: bool,
        mut record: impl FnMut(Frame),
    ) {
        use super::preview::FRAME_MS;
        let mut history = VecDeque::new();
        let mut book = Book {
            last: 0,
            aligned: true,
            bid_floor: 0,
            ask_ceiling: u64::MAX,
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            pending: Default::default(),
            previous_top: Default::default(),
            last_change: None,
        };
        let mids = [
            67_102, 67_109, 67_125, 67_132, 67_137, 67_151, 67_161, 67_142, 67_166, 67_174, 67_181,
            67_171,
        ];
        let history_period = PUBLISH_RATE.as_millis() as i64;
        let warmup = (window_seconds.min(HISTORY_MS / 1000) as i64 * 700 / history_period).max(1);
        let historical = (1..=warmup).rev().map(|index| {
            (
                -index * history_period,
                (-24 * index).div_euclid(warmup) as i16,
            )
        });
        let playback = (0..=i16::from(through)).map(|n| (i64::from(n) * FRAME_MS as i64, n));
        for (market_ms, n) in historical.chain(playback) {
            let phase = ((n + 24) / 6) as usize;
            let progress = i64::from((n + 24) % 6);
            let from = mids[phase];
            let to = mids[(phase + 1).min(mids.len() - 1)];
            let mid = ((from * (6 - progress) + to * progress) * PRICE_SCALE as i64 / 6) as u64;
            for side in BookSide::ALL {
                let levels = if side == BookSide::Bid {
                    &mut book.bids
                } else {
                    &mut book.asks
                };
                let old = std::mem::take(levels);
                for distance in [1, 9, 19] {
                    let step = distance * PRICE_SCALE / 4;
                    let price = if side == BookSide::Bid {
                        mid - step
                    } else {
                        mid + step
                    };
                    levels.insert(
                        price,
                        0.15 + ((n + 24 + distance as i16 * 3) % 9) as f64 * 0.08,
                    );
                }
                if dense {
                    for distance in 1..=HEAT_LEVELS as u64 {
                        let step = distance * PRICE_SCALE;
                        let price = match side {
                            BookSide::Bid => mid - step,
                            BookSide::Ask => mid + step,
                        };
                        levels.insert(price, 0.1 + (distance % 13) as f64 * 0.065);
                    }
                }
                for &(wall_side, price, begin, end, quantity) in
                    HEAT_WALLS.iter().filter(|wall| wall.0 == side)
                {
                    let price = price * PRICE_SCALE;
                    let rests = if wall_side == BookSide::Bid {
                        price < mid
                    } else {
                        price > mid
                    };
                    let next = if rests && (begin..end).contains(&n) {
                        quantity * (0.81 + ((n + 26) % 7) as f64 * 0.045)
                    } else {
                        0.
                    };
                    let before = old.get(&price).copied().unwrap_or_default();
                    if (n == begin || n == end) && (before - next).abs() > 2. {
                        if before > 0. {
                            levels.insert(price, before);
                        }
                        apply_observed(levels, &mut book.pending[side as usize], price, next);
                    } else if next > 0. {
                        levels.insert(price, next);
                    }
                }
            }
            let now = if market_ms >= 0 {
                started + Duration::from_millis(market_ms as u64)
            } else {
                started
                    .checked_sub(Duration::from_millis(market_ms.unsigned_abs()))
                    .unwrap_or(started)
            };
            let frame = book.observed_frame(
                market_start.saturating_add_signed(market_ms),
                &mut history,
                Pair::BTC,
                now,
            );
            if market_ms >= 0 {
                record(frame.expect("demo has a bid and an ask"));
            }
        }
    }

    #[cfg(test)]
    pub fn demo(index: usize, moment: super::PreviewStep, beat: Instant) -> Frame {
        Self::demo_frame(index, moment, beat, 0)
    }

    pub fn demo_frame(
        index: usize,
        moment: super::PreviewStep,
        beat: Instant,
        sub_ms: u64,
    ) -> Frame {
        let mid = 67_150 * PRICE_SCALE;
        let tick = PRICE_SCALE / 4;
        let fixture = |side: BookSide| {
            (1..=120)
                .map(|level| {
                    let displacement = level * tick;
                    let price = if side == BookSide::Bid {
                        mid - displacement
                    } else {
                        mid + displacement
                    };
                    (
                        price,
                        if index % 4 >= 2 {
                            0.04 + ((level * 13 + side as u64 * 7) % 11) as f64 * 0.016
                        } else {
                            0.08 + ((level * 13 + side as u64 * 7) % 11) as f64 * 0.11
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>()
        };
        let mut book = Book {
            last: 0,
            aligned: true,
            bid_floor: mid - 120 * tick,
            ask_ceiling: mid + 120 * tick,
            bids: fixture(BookSide::Bid),
            asks: fixture(BookSide::Ask),
            pending: Default::default(),
            previous_top: Default::default(),
            last_change: None,
        };
        let side = BookSide::ALL[index % 2];
        let increase = index % 4 < 2;
        let price = if side == BookSide::Bid {
            mid - 9 * tick
        } else {
            mid + 9 * tick
        };
        if !increase {
            let levels = if side == BookSide::Bid {
                &mut book.bids
            } else {
                &mut book.asks
            };
            levels.insert(price, 12.4);
        }
        let pulse = match moment {
            super::PreviewStep::After(round) => beat - Duration::from_secs(u64::from(round)),
            _ => beat,
        };
        let start = 43_200_000;
        let mut history = VecDeque::new();
        let samples = HISTORY_MS / 500;
        for sample in 0..samples {
            let bid = mid - (26 + sample / 10 % 8) * tick;
            let ask = mid + (36 + sample / 8 % 11) * tick;
            book.bids.insert(bid, 0.4 + (sample % 15) as f64 * 0.19);
            book.asks.insert(ask, 0.6 + (sample % 13) as f64 * 0.23);
            if !increase {
                for (offset, from, until) in [(24, 0, 102), (48, 56, 145), (72, 119, samples)] {
                    let quantity = if (from..until).contains(&sample) {
                        3.4
                    } else {
                        0.35
                    };
                    for level in offset..offset + 5 {
                        book.asks.insert(mid + level * tick, quantity);
                    }
                }
                for (offset, from, until) in [(27, 0, 90), (47, 83, samples), (66, 41, 135)] {
                    let quantity = if (from..until).contains(&sample) {
                        2.4
                    } else {
                        0.12
                    };
                    for level in offset..offset + 4 {
                        book.bids.insert(mid - level * tick, quantity);
                    }
                }
            }
            if sample == 22 || sample == 51 {
                let quantity = if sample == 22 { 8.3 } else { 0. };
                apply_observed(
                    &mut book.asks,
                    &mut book.pending[BookSide::Ask as usize],
                    mid + 17 * tick,
                    quantity,
                );
            }
            let now = pulse
                .checked_sub(Duration::from_millis((samples - sample) * 500))
                .unwrap_or(pulse);
            book.frame(start + sample * 500, &mut history, Pair::BTC, now)
                .expect("valid simulated book");
        }
        if !matches!(moment, super::PreviewStep::Before(_)) {
            let levels = if side == BookSide::Bid {
                &mut book.bids
            } else {
                &mut book.asks
            };
            apply_observed(
                levels,
                &mut book.pending[side as usize],
                price,
                if increase { 12.4 } else { 0. },
            );
        }
        let event_time = start + samples * 500;
        let mut frame = book
            .frame(event_time, &mut history, Pair::BTC, pulse)
            .expect("valid simulated book");
        if !matches!(moment, super::PreviewStep::Before(_)) {
            let round = match moment {
                super::PreviewStep::After(round) => round,
                _ => 0,
            };
            let period = super::preview::FRAME_MS;
            let per_second = 1000 / period;
            for n in 1..=(u64::from(round) * 1000 + sub_ms) / period {
                book.asks
                    .insert(mid + (14 + n % 3) * tick, 0.4 + (n % 5) as f64 * 0.3);
                if n == per_second * u64::from(DEMO_SECOND_CHANGE) {
                    if increase {
                        apply_observed(
                            &mut book.bids,
                            &mut book.pending[BookSide::Bid as usize],
                            mid - 9 * tick,
                            0.45,
                        );
                    } else {
                        apply_observed(
                            &mut book.asks,
                            &mut book.pending[BookSide::Ask as usize],
                            mid + 23 * tick,
                            19.5,
                        );
                    }
                }
                if n == per_second * u64::from(DEMO_THIRD_CHANGE) {
                    if increase {
                        apply_observed(
                            &mut book.asks,
                            &mut book.pending[BookSide::Ask as usize],
                            mid + 7 * tick,
                            11.2,
                        );
                    } else {
                        apply_observed(
                            &mut book.bids,
                            &mut book.pending[BookSide::Bid as usize],
                            mid - 18 * tick,
                            17.1,
                        );
                    }
                }
                frame = book
                    .frame(
                        event_time + n * period,
                        &mut history,
                        Pair::BTC,
                        pulse + Duration::from_millis(n * period),
                    )
                    .expect("valid simulated follow-through");
            }
        }
        frame
    }
}

pub enum Update {
    Syncing,
    Frame(Arc<Frame>),
    Retrying,
}

struct Book {
    last: u64,
    aligned: bool,
    bid_floor: u64,
    ask_ceiling: u64,
    bids: BTreeMap<u64, f64>,
    asks: BTreeMap<u64, f64>,
    pending: [BTreeMap<u64, f64>; 2],
    previous_top: [Vec<Level>; 2],
    last_change: Option<DepthChange>,
}

struct Diff {
    time: u64,
    first: u64,
    last: u64,
    previous: Option<u64>,
    bids: Vec<(u64, f64)>,
    asks: Vec<(u64, f64)>,
}

impl Book {
    fn snapshot(value: &Value) -> Option<Self> {
        let bids = levels(value.get("bids")?)?;
        let asks = levels(value.get("asks")?)?;
        let bid_floor = if bids.len() >= SNAPSHOT_LEVELS {
            bids.iter().map(|(price, _)| *price).min()?
        } else {
            0
        };
        let ask_ceiling = if asks.len() >= SNAPSHOT_LEVELS {
            asks.iter().map(|(price, _)| *price).max()?
        } else {
            u64::MAX
        };
        let bids: BTreeMap<_, _> = bids
            .into_iter()
            .filter(|(_, quantity)| *quantity > 0.)
            .collect();
        let asks: BTreeMap<_, _> = asks
            .into_iter()
            .filter(|(_, quantity)| *quantity > 0.)
            .collect();
        Some(Self {
            last: value.get("lastUpdateId")?.as_u64()?,
            aligned: false,
            bid_floor,
            ask_ceiling,
            bids,
            asks,
            pending: Default::default(),
            previous_top: Default::default(),
            last_change: None,
        })
    }

    fn update(&mut self, diff: Diff, kind: MarketKind) -> Result<bool, ()> {
        let futures = kind == MarketKind::Perpetual;
        if diff.last < self.last || (diff.last == self.last && (!futures || self.aligned)) {
            return Ok(false);
        }
        let contiguous = match (kind, self.aligned) {
            (MarketKind::Spot, _) => diff.first <= self.last.saturating_add(1),
            (MarketKind::Perpetual, false) => diff.first <= self.last,
            (MarketKind::Perpetual, true) => diff.previous == Some(self.last),
        };
        if !contiguous {
            return Err(());
        }
        for (price, quantity) in diff.bids {
            if price >= self.bid_floor {
                apply_observed(
                    &mut self.bids,
                    &mut self.pending[BookSide::Bid as usize],
                    price,
                    quantity,
                );
            }
        }
        for (price, quantity) in diff.asks {
            if price <= self.ask_ceiling {
                apply_observed(
                    &mut self.asks,
                    &mut self.pending[BookSide::Ask as usize],
                    price,
                    quantity,
                );
            }
        }
        self.last = diff.last;
        self.aligned = true;
        Ok(true)
    }

    fn frame(
        &mut self,
        time: u64,
        history: &mut VecDeque<Arc<HeatSample>>,
        pair: Pair,
        now: Instant,
    ) -> Option<Frame> {
        // If price moves beyond the original snapshot's coverage, resynchronize
        // before displaying levels whose intervening orders may be unknown.
        if (self.bid_floor > 0 && self.bids.len() < HEAT_LEVELS)
            || (self.ask_ceiling < u64::MAX && self.asks.len() < HEAT_LEVELS)
        {
            return None;
        }
        self.observed_frame(time, history, pair, now)
    }

    fn observed_frame(
        &mut self,
        time: u64,
        history: &mut VecDeque<Arc<HeatSample>>,
        pair: Pair,
        now: Instant,
    ) -> Option<Frame> {
        let (&best_bid, _) = self.bids.last_key_value()?;
        let (&best_ask, _) = self.asks.first_key_value()?;
        if best_bid >= best_ask {
            return None;
        }
        let level = |(&price_ticks, &quantity): (&u64, &f64)| Level {
            price_ticks,
            quantity,
        };
        let bids: Vec<_> = self
            .bids
            .iter()
            .rev()
            .take(DISPLAY_LEVELS)
            .map(level)
            .collect();
        let asks: Vec<_> = self.asks.iter().take(DISPLAY_LEVELS).map(level).collect();
        let first_frame = self.previous_top[0].is_empty();
        let change = self.detect_change(
            [&bids, &asks],
            history.back().map(|sample| sample.time),
            time,
            now,
        );
        self.previous_top = [bids.clone(), asks.clone()];
        self.pending.iter_mut().for_each(BTreeMap::clear);
        if let Some(change) = change {
            self.last_change = Some(change);
        }
        let step = heat_step(pair, Some(quote_price(best_bid as f64)));
        if history.back().is_some_and(|sample| sample.step != step) {
            history.clear();
        }
        let mut profile: BTreeMap<u64, (f64, f64)> = BTreeMap::new();
        for (&price, &qty) in self.bids.iter().rev().take(HEAT_LEVELS) {
            profile.entry(price / step * step).or_default().0 += qty;
        }
        for (&price, &qty) in self.asks.iter().take(HEAT_LEVELS) {
            profile.entry(price / step * step).or_default().1 += qty;
        }
        let starts_segment = first_frame || history.is_empty();
        history.push_back(Arc::new(HeatSample {
            step,
            time,
            midpoint_ticks: (best_bid as f64 + best_ask as f64) / 2.,
            levels: profile
                .into_iter()
                .map(|(price_ticks, (bid, ask))| HeatLevel {
                    price_ticks,
                    bid,
                    ask,
                })
                .collect(),
            change,
            restored: false,
            starts_segment,
        }));
        while history
            .front()
            .is_some_and(|sample| time.saturating_sub(sample.time) > HISTORY_MS)
            || history.len() > 184
        {
            history.pop_front();
        }

        Some(Frame {
            heat_step: step,
            time,
            pair,
            bids,
            asks,
            history: history.iter().cloned().collect(),
            last_change: self.last_change,
        })
    }

    fn detect_change(
        &self,
        top: [&[Level]; 2],
        last_time: Option<u64>,
        time: u64,
        now: Instant,
    ) -> Option<DepthChange> {
        if last_time.is_none_or(|previous| time.saturating_sub(previous) > CHANGE_GAP_MS)
            || self.last_change.is_some_and(|change| {
                now.saturating_duration_since(change.started) < CHANGE_INTERVAL
            })
        {
            return None;
        }
        let mut strongest = None;
        let mut strength = 0.;
        for side in BookSide::ALL {
            let index = side as usize;
            let previous = &self.previous_top[index];
            let mut sizes: Vec<_> = previous.iter().map(|level| level.quantity).collect();
            sizes.sort_unstable_by(f64::total_cmp);
            let Some(&median) = sizes.get(sizes.len() / 2) else {
                continue;
            };
            let threshold = (median * 2.5).max(sizes[(sizes.len() - 1) * 9 / 10] * 0.55);
            let book = match side {
                BookSide::Bid => &self.bids,
                BookSide::Ask => &self.asks,
            };
            for (&price_ticks, &before) in &self.pending[index] {
                if !previous
                    .iter()
                    .chain(top[index])
                    .any(|level| level.price_ticks == price_ticks)
                {
                    continue;
                }
                let after = book.get(&price_ticks).copied().unwrap_or(0.);
                let quantity = after - before;
                let magnitude = quantity.abs();
                let score = magnitude / threshold;
                if magnitude >= threshold
                    && magnitude >= before.max(after) * 0.35
                    && score > strength
                {
                    strength = score;
                    strongest = Some(DepthChange {
                        side,
                        price_ticks,
                        quantity,
                        time,
                        started: now,
                    });
                }
            }
        }
        strongest
    }
}

fn apply_observed(
    side: &mut BTreeMap<u64, f64>,
    pending: &mut BTreeMap<u64, f64>,
    price: u64,
    quantity: f64,
) {
    let previous = side.get(&price).copied().unwrap_or(0.);
    if previous != quantity {
        pending.entry(price).or_insert(previous);
        apply(side, price, quantity);
    }
}

fn apply(side: &mut BTreeMap<u64, f64>, price: u64, quantity: f64) {
    if quantity == 0. {
        side.remove(&price);
    } else {
        side.insert(price, quantity);
    }
}

fn levels(values: &Value) -> Option<Vec<(u64, f64)>> {
    values
        .as_array()?
        .iter()
        .map(|value| {
            let price = price_ticks(value.get(0)?.as_str()?)?;
            let quantity: f64 = value.get(1)?.as_str()?.parse().ok()?;
            (price > 0 && quantity.is_finite() && quantity >= 0.).then_some((price, quantity))
        })
        .collect()
}

pub fn heat_step(pair: Pair, price: Option<f64>) -> u64 {
    pair.footprint_ticks(5, price)
}

pub fn price_label(ticks: u64) -> String {
    let fraction = format!("{:08}", ticks % PRICE_SCALE);
    let significant = fraction.trim_end_matches('0');
    let digits = &fraction[..significant.len().max(2)];
    format!("{}.{digits}", ticks / PRICE_SCALE)
}

pub fn quote_price(ticks: f64) -> f64 {
    ticks / PRICE_SCALE as f64
}

fn price_ticks(price: &str) -> Option<u64> {
    let (whole, fraction) = price.split_once('.').unwrap_or((price, ""));
    let whole = whole.parse::<u64>().ok()?;
    let bytes = fraction.as_bytes();
    if bytes.iter().any(|digit| !digit.is_ascii_digit())
        || bytes.iter().skip(8).any(|digit| *digit != b'0')
    {
        return None;
    }
    let scaled = (0..8).fold(0, |value, i| {
        value * 10 + u64::from(bytes.get(i).copied().unwrap_or(b'0') - b'0')
    });
    whole.checked_mul(PRICE_SCALE)?.checked_add(scaled)
}

fn decode(text: &str, instrument: Instrument) -> Option<Diff> {
    let value: Value = serde_json::from_str(text).ok()?;
    if value.get("e")?.as_str()? != "depthUpdate"
        || value.get("s")?.as_str()? != instrument.pair.symbol()
    {
        return None;
    }
    let first = value.get("U")?.as_u64()?;
    let last = value.get("u")?.as_u64()?;
    if first > last {
        return None;
    }
    Some(Diff {
        time: value.get("E")?.as_u64()?,
        first,
        last,
        previous: match instrument.kind {
            MarketKind::Spot => None,
            MarketKind::Perpetual => Some(value.get("pu")?.as_u64()?),
        },
        bids: levels(value.get("b")?)?,
        asks: levels(value.get("a")?)?,
    })
}

pub fn subscribe(instrument: Instrument) -> Receiver<Update> {
    let (sender, receiver) = async_channel::bounded(12);
    std::thread::spawn(move || {
        if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            runtime.block_on(async {
                let stop = sender.clone();
                futures_util::future::select(
                    Box::pin(stop.closed()),
                    Box::pin(run(sender, instrument)),
                )
                .await;
            });
        }
    });
    receiver
}

async fn run(sender: Sender<Update>, instrument: Instrument) {
    let Ok(client) = Client::builder().timeout(Duration::from_secs(7)).build() else {
        return;
    };
    let path = format!(
        "depth?symbol={}&limit={SNAPSHOT_LEVELS}",
        encode_symbol(instrument.pair.symbol())
    );
    let url = instrument.stream("depth@100ms");
    run_sessions(sender, instrument, true, async || {
        wait_for_rest(instrument.kind).await;
        let socket = PublicSocket::connect(&url).await?;
        // Diffs are queued on the socket while the REST snapshot is fetched.
        let snapshot = request(&client, instrument.kind, &path).await.ok()?;
        Some((socket, Book::snapshot(&snapshot)?))
    })
    .await;
}

async fn run_sessions(
    sender: Sender<Update>,
    instrument: Instrument,
    use_cache: bool,
    mut connect: impl AsyncFnMut() -> Option<(PublicSocket, Book)>,
) {
    let mut cached = use_cache
        .then(|| market_cache::load::<Vec<SavedHeatSample>>("heat", instrument))
        .flatten();
    let mut history = VecDeque::new();
    let mut failures = 0_u32;
    while !sender.is_closed() {
        if sender.send(Update::Syncing).await.is_err() {
            break;
        }
        if let Some((socket, book)) = connect().await {
            stream(
                &sender,
                &mut failures,
                instrument,
                socket,
                book,
                &mut cached,
                &mut history,
                use_cache,
            )
            .await;
        }
        if sender.send(Update::Retrying).await.is_err() {
            break;
        }
        sleep(retry_delay(failures)).await;
        failures = failures.saturating_add(1);
    }
}

async fn stream(
    sender: &Sender<Update>,
    failures: &mut u32,
    instrument: Instrument,
    mut socket: PublicSocket,
    mut book: Book,
    cached: &mut Option<Vec<SavedHeatSample>>,
    history: &mut VecDeque<Arc<HeatSample>>,
    use_cache: bool,
) -> Option<()> {
    let mut next_update = Instant::now();
    let mut time = 0;
    let mut next_save = Instant::now();
    while !sender.is_closed() {
        let text = socket.next_text().await?;
        let Some(diff) = decode(text.as_str(), instrument) else {
            continue;
        };
        let event_time = diff.time;
        if book.update(diff, instrument.kind).ok()? && Instant::now() >= next_update {
            time = time.max(event_time);
            if let Some(samples) = cached.take() {
                *history = SavedHeatSample::recent(samples, time);
            }
            if history.back().is_some_and(|last| last.time >= time) {
                continue;
            }
            let now = Instant::now();
            let frame = book.frame(time, history, instrument.pair, now)?;
            sender.send(Update::Frame(Arc::new(frame))).await.ok()?;
            if use_cache && now >= next_save {
                SavedHeatSample::save(instrument, history);
                next_save = now + CACHE_INTERVAL;
            }
            *failures = 0;
            next_update = Instant::now() + PUBLISH_RATE;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::time::timeout;

    fn steady_book() -> Book {
        let bids: Vec<_> = (1..=100)
            .map(|i| [format!("{}.00", 1001 - i), "1.0".into()])
            .collect();
        let asks: Vec<_> = (1..=100)
            .map(|i| [format!("{}.00", 1001 + i), "1.0".into()])
            .collect();
        Book::snapshot(&json!({"lastUpdateId": 30, "bids": bids, "asks": asks})).unwrap()
    }

    #[test]
    fn a_complete_thin_book_keeps_updates_outside_its_initial_prices() {
        let mut book = Book::snapshot(&json!({
            "lastUpdateId": 30,
            "bids": [["99", "2"]],
            "asks": [["101", "3"]]
        }))
        .unwrap();
        let mut history = VecDeque::new();
        let now = Instant::now();
        let first = book.frame(1_000, &mut history, Pair::BTC, now).unwrap();
        assert_eq!(first.bids.len(), 1);
        assert_eq!(first.asks.len(), 1);
        assert!(
            book.update(
                Diff {
                    first: 31,
                    last: 31,
                    previous: None,
                    time: 1_500,
                    bids: vec![(98 * PRICE_SCALE, 3.)],
                    asks: vec![(102 * PRICE_SCALE, 2.)],
                },
                MarketKind::Spot
            )
            .unwrap()
        );
        let next = book.frame(1_500, &mut history, Pair::BTC, now).unwrap();
        assert_eq!(next.bids.len(), 2);
        assert_eq!(next.asks.len(), 2);
        assert_eq!(next.history.len(), 2);
    }

    #[test]
    fn exhausting_the_known_range_on_either_truncated_side_still_requires_resync() {
        let bids: Vec<_> = (1..=SNAPSHOT_LEVELS)
            .rev()
            .map(|price| [price.to_string(), "1".into()])
            .collect();
        let mut book = Book::snapshot(&json!({
            "lastUpdateId": 30,
            "bids": bids,
            "asks": [["501", "1"]]
        }))
        .unwrap();
        let mut history = VecDeque::new();
        let now = Instant::now();
        assert!(book.frame(1_000, &mut history, Pair::BTC, now).is_some());
        let bids = ((HEAT_LEVELS as u64)..=SNAPSHOT_LEVELS as u64)
            .map(|price| (price * PRICE_SCALE, 0.))
            .collect();
        assert!(
            book.update(
                Diff {
                    first: 31,
                    last: 31,
                    previous: None,
                    time: 1_500,
                    bids,
                    asks: Vec::new(),
                },
                MarketKind::Spot
            )
            .unwrap()
        );
        assert!(book.frame(1_500, &mut history, Pair::BTC, now).is_none());
    }

    fn change_bid(book: &mut Book, price: u64, quantity: f64, time: u64) {
        let seq = book.last + 1;
        assert!(
            book.update(
                Diff {
                    time,
                    first: seq,
                    last: seq,
                    previous: None,
                    bids: vec![(price, quantity)],
                    asks: Vec::new(),
                },
                MarketKind::Spot
            )
            .unwrap()
        );
    }

    #[test]
    fn cached_heat_rejoins_at_a_new_segment_without_emitting_a_change() {
        let t = HISTORY_MS + 10_000;
        let sample = |time| SavedHeatSample {
            step: heat_step(Pair::BTC, Some(1_000.)),
            time,
            midpoint_ticks: 1_000. * PRICE_SCALE as f64,
            levels: Vec::new(),
            starts_segment: false,
        };
        let samples = vec![sample(t - HISTORY_MS - 1), sample(t - 500), sample(t + 1)];
        let mut history = SavedHeatSample::recent(samples, t);
        let mut book = steady_book();
        let frame = book
            .frame(t, &mut history, Pair::BTC, Instant::now())
            .unwrap();
        assert_eq!(frame.history.len(), 2);
        assert!(frame.history[0].restored);
        assert!(frame.history[1].starts_segment);
        assert!(frame.last_change.is_none());
    }

    #[test]
    fn depth_reconnect_uses_a_fresh_book_and_leaves_a_gap_in_heat_history() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(tokio::task::LocalSet::new().run_until(async {
                let wire = |seq, time, quantity| {
                    json!({
                        "e": "depthUpdate", "s": "BTCUSDT", "E": time, "U": seq,
                        "u": seq, "b": [["1000.00", quantity]], "a": []
                    })
                    .to_string()
                };
                let (url, peer) = super::super::binance_net::loopback_sessions(vec![
                    vec![wire(31, 10_000, "2")],
                    vec![wire(81, 20_000, "20")],
                ])
                .await;
                let instrument = Instrument {
                    kind: MarketKind::Spot,
                    pair: Pair::BTC,
                };
                let (sender, updates) = async_channel::bounded(16);
                let feed = tokio::task::spawn_local(async move {
                    let mut snapshots = [30, 80].into_iter();
                    run_sessions(sender, instrument, false, async || {
                        let mut book = steady_book();
                        book.last = snapshots.next()?;
                        Some((PublicSocket::connect(&url).await?, book))
                    })
                    .await;
                });
                let (prior, restored) = timeout(Duration::from_secs(5), async {
                    assert!(matches!(updates.recv().await.unwrap(), Update::Syncing));
                    let Update::Frame(prior) = updates.recv().await.unwrap() else {
                        panic!("expected initial frame")
                    };
                    assert!(matches!(updates.recv().await.unwrap(), Update::Retrying));
                    assert!(matches!(updates.recv().await.unwrap(), Update::Syncing));
                    let Update::Frame(restored) = updates.recv().await.unwrap() else {
                        panic!("expected resynchronized frame")
                    };
                    (prior, restored)
                })
                .await
                .unwrap();
                assert_eq!(prior.bids[0].quantity, 2.);
                assert_eq!(restored.bids[0].quantity, 20.);
                assert_eq!(restored.history.len(), 2);
                assert_eq!(restored.history[0].time, 10_000);
                assert_eq!(restored.history[1].time, 20_000);
                assert!(restored.history[1].starts_segment);
                assert!(restored.last_change.is_none());
                peer.await.unwrap();
                feed.abort();
            }));
    }

    #[test]
    fn pulses_measure_observed_net_change_at_an_exact_price() {
        let mut book = steady_book();
        let mut history = VecDeque::new();
        let clock = Instant::now();
        let price = 1000 * PRICE_SCALE;
        book.frame(1_000, &mut history, Pair::BTC, clock).unwrap();

        change_bid(&mut book, price, 12., 1_200);
        change_bid(&mut book, price, 1., 1_400);
        assert!(
            book.frame(
                1_500,
                &mut history,
                Pair::BTC,
                clock + Duration::from_millis(500)
            )
            .unwrap()
            .last_change
            .is_none()
        );

        change_bid(&mut book, price, 10., 1_800);
        let started = clock + Duration::from_secs(1);
        let frame = book.frame(2_000, &mut history, Pair::BTC, started).unwrap();
        let added = frame.last_change.unwrap();
        assert_eq!(
            (added.side, added.price_ticks, added.quantity),
            (BookSide::Bid, price, 9.)
        );
        assert_eq!(frame.history.last().unwrap().change.unwrap().time, 2_000);
        assert_eq!(added.phase(started + CHANGE_LIFETIME), None);

        change_bid(&mut book, price, 0., 2_800);
        let frame = book
            .frame(
                3_000,
                &mut history,
                Pair::BTC,
                started + Duration::from_secs(1),
            )
            .unwrap();
        assert_eq!(frame.last_change.unwrap().quantity, -10.);
        assert!(!frame.bids.iter().any(|level| level.price_ticks == price));
    }

    #[test]
    fn initial_sync_rank_changes_and_sample_gaps_do_not_create_pulses() {
        let mut book = steady_book();
        let mut history = VecDeque::new();
        let clock = Instant::now();
        let price = 999 * PRICE_SCALE;
        change_bid(&mut book, price, 10., 800);
        assert!(
            book.frame(1_000, &mut history, Pair::BTC, clock)
                .unwrap()
                .last_change
                .is_none()
        );

        change_bid(&mut book, 1000 * PRICE_SCALE, 0., 1_200);
        assert!(
            book.frame(
                1_500,
                &mut history,
                Pair::BTC,
                clock + Duration::from_millis(500)
            )
            .unwrap()
            .last_change
            .is_none()
        );

        change_bid(&mut book, price, 0., 3_200);
        assert!(
            book.frame(
                3_500,
                &mut history,
                Pair::BTC,
                clock + Duration::from_millis(2_500)
            )
            .unwrap()
            .last_change
            .is_none()
        );
    }

    #[test]
    fn heat_demo_moves_the_midpoint_and_records_distinct_wall_changes() {
        let started = Instant::now();
        let frame = Frame::demo_heat(started, 39, 90);
        let changes: Vec<_> = frame
            .history
            .iter()
            .filter_map(|sample| sample.change)
            .collect();
        assert!(changes.iter().any(|change| change.quantity < 0.));
        assert!(
            changes
                .iter()
                .any(|change| change.side == BookSide::Bid && change.quantity > 0.)
        );
        assert!(
            changes
                .iter()
                .any(|change| change.side == BookSide::Ask && change.quantity > 0.)
        );
        assert!(
            frame
                .history
                .windows(2)
                .all(|pair| pair[1].time - pair[0].time
                    == if pair[0].time < 43_200_000 {
                        500
                    } else {
                        super::super::preview::FRAME_MS
                    })
        );
        let first = frame.history.first().unwrap().midpoint_ticks;
        assert!(frame.history.last().unwrap().midpoint_ticks - first > (40 * PRICE_SCALE) as f64);
        for seconds in [30, 60, 90] {
            let frame = Frame::demo_heat(started, 39, seconds);
            let covered = frame.time - frame.history.first().unwrap().time;
            assert!(covered >= seconds * 700);
            assert!(covered <= seconds * 1100);
        }
    }

    #[test]
    fn demo_covers_increases_and_decreases_on_both_sides() {
        let now = Instant::now();
        for (step, expected_side, increasing) in [
            (0, BookSide::Bid, true),
            (1, BookSide::Ask, true),
            (2, BookSide::Bid, false),
            (3, BookSide::Ask, false),
        ] {
            let frame = Frame::demo(step, super::super::PreviewStep::Trigger, now);
            let change = frame.last_change.unwrap();
            assert_eq!(change.side, expected_side);
            assert_eq!(change.quantity.is_sign_positive(), increasing);
            assert_eq!(change.phase(now), Some(0.));
            assert_eq!(change.time, frame.time);
        }
    }

    #[test]
    fn applies_only_contiguous_diffs_and_removes_zero_quantity() {
        let mut book = Book::snapshot(&json!({
            "lastUpdateId": 20, "bids":[["100.01000000","2"],["100.00","1"]],
            "asks":[["100.02","3"],["100.03","4"]]
        }))
        .unwrap();
        let diff = |first, last| {
            decode(
                &json!({
                    "e":"depthUpdate","s":"BTCUSDT","E":1,"U":first,"u":last,
                    "b":[["100.01","0"],["100.00","1.5"]],"a":[["100.02","2"]]
                })
                .to_string(),
                Instrument {
                    kind: MarketKind::Spot,
                    pair: Pair::BTC,
                },
            )
            .unwrap()
        };
        assert!(!book.update(diff(18, 20), MarketKind::Spot).unwrap());
        assert!(book.update(diff(20, 22), MarketKind::Spot).unwrap());
        assert!(!book.bids.contains_key(&price_ticks("100.01").unwrap()));
        assert_eq!(book.bids[&price_ticks("100.00").unwrap()], 1.5);
        assert_eq!(book.asks[&price_ticks("100.02").unwrap()], 2.);
        assert!(book.update(diff(24, 25), MarketKind::Spot).is_err());
        assert_eq!(book.last, 22);
        assert_eq!(price_ticks("50000.12000000"), Some(5_000_012_000_000));
        assert_eq!(price_ticks("12.001"), Some(1_200_100_000));
    }

    #[test]
    fn perpetual_depth_aligns_with_snapshot_then_uses_previous_update() {
        let mut book = Book::snapshot(&json!({
            "lastUpdateId": 20, "bids":[["100.001","2"]],
            "asks":[["100.002","3"]]
        }))
        .unwrap();
        let packet = |first, last, previous| {
            decode(
                &json!({"e":"depthUpdate","s":"SOLUSDT","E":1,
                    "U":first,"u":last,"pu":previous,"b":[["100.001","5"]],"a":[]
                })
                .to_string(),
                Instrument {
                    kind: MarketKind::Perpetual,
                    pair: Pair::SOL,
                },
            )
            .unwrap()
        };
        assert!(
            !book
                .update(packet(15, 19, 14), MarketKind::Perpetual)
                .unwrap()
        );
        assert!(
            book.update(packet(18, 20, 17), MarketKind::Perpetual)
                .unwrap()
        );
        assert!(
            book.update(packet(24, 27, 20), MarketKind::Perpetual)
                .unwrap()
        );
        assert!(
            book.update(packet(28, 30, 26), MarketKind::Perpetual)
                .is_err()
        );
        assert_eq!(book.last, 27);
        assert_eq!(price_label(price_ticks("100.001").unwrap()), "100.001");
    }

    #[test]
    #[ignore = "makes requests to Binance's public depth feed"]
    fn binance_depth_smoke() {
        let feed = subscribe(Instrument {
            kind: MarketKind::Spot,
            pair: Pair::SOL,
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            timeout(Duration::from_secs(36), async {
                while let Ok(update) = feed.recv().await {
                    if let Update::Frame(frame) = update
                        && frame.history.len() > 1
                    {
                        assert!(frame.bids[0].price_ticks < frame.asks[0].price_ticks);
                        assert!(!frame.history[0].levels.is_empty());
                        assert!(frame.time >= frame.history[0].time);
                        return;
                    }
                }
                panic!("feed closed before producing depth history");
            })
            .await
            .expect("depth did not synchronize");
        });
    }
}
