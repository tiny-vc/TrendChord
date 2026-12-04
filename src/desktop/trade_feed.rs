use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    num::NonZeroU64,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use super::binance_net::{PublicSocket, request, retry_delay};
use super::instruments::{DAY_MS, Instrument, PRICE_SCALE, Pair, encode_symbol};
use super::market_cache;
use super::market_data::{Bar, Interval};

use async_channel::{Receiver, Sender};
use price_action::order_flow::{Aggressor, ExecutedVolume, Footprint, Trade};
use serde_json::Value;
use tokio::time::{sleep, timeout};
use zed_reqwest::Client;

const BAR_MS: u64 = 300_000;
const MINUTE_MS: u64 = 60_000;

const RETAINED_BARS: usize = 180;
const RETAINED_BUBBLES: usize = 2048;
pub const BUBBLE_RETENTION_MS: u64 = 300_000;
pub const BUBBLE_MIN_NOTIONAL: u32 = 100;
const MIN_CAPTURE_SIZE: f64 = 0.01;
const IMPACT_SAMPLE: usize = 96;
const IMPACT_WARMUP: usize = 24;
const IMPACT_SPACING: Duration = Duration::from_millis(280);
pub const IMPACT_LIFETIME: Duration = Duration::from_millis(860);
const FRAME_INTERVAL: Duration = Duration::from_millis(250);
const RECOVERY_TIMEOUT: Duration = Duration::from_secs(6);
const RECOVERY_RETRY_INTERVAL: Duration = Duration::from_secs(5);
const HISTORY_PAGE: usize = 1_000;
const MAX_RECOVERY_TRADES: u64 = 3 * HISTORY_PAGE as u64;
const MAX_RECOVERY_PAGES: usize = 4;
const CACHE_INTERVAL: Duration = Duration::from_secs(10);
const CACHE_MAX_AGE_MS: u64 = 20 * 60_000;
const CACHE_PRICE_LEVELS: usize = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Print {
    pub time: u64,
    id: u64,
    pub price: f64,
    pub quantity: f64,
    pub side: Aggressor,
}

impl Print {
    pub(super) fn fixture(id: u64, time: u64, price: f64, quantity: f64, side: Aggressor) -> Self {
        Self {
            id,
            time,
            price,
            quantity,
            side,
        }
    }

    pub fn bar_time(self, interval: Interval) -> u64 {
        let period = interval.duration();
        self.time / period * period
    }

    pub fn footprint_bucket(self, size: u64) -> u64 {
        self.price_ticks() / size * size
    }

    fn price_ticks(self) -> u64 {
        price_ticks(self.price)
    }

    pub fn notional(self) -> f64 {
        self.price * self.quantity
    }
}

pub(super) fn price_ticks(price: f64) -> u64 {
    (price * PRICE_SCALE as f64).round() as u64
}

pub(super) const DEMO_SECOND_TRADE: u8 = 5;

#[derive(Clone, Copy)]
pub struct TradeImpact {
    pub print: Print,
    pub started: Instant,
}

impl TradeImpact {
    pub fn phase(self, now: Instant) -> Option<f32> {
        let age = now.checked_duration_since(self.started)?;
        (age < IMPACT_LIFETIME).then(|| age.as_secs_f32() / IMPACT_LIFETIME.as_secs_f32())
    }
}

#[derive(Clone, Default)]
struct ImpactTracker {
    sizes: VecDeque<f64>,
    threshold: Option<f64>,
    samples_since_refresh: usize,
    hits: VecDeque<TradeImpact>,
}

impl ImpactTracker {
    fn observe(&mut self, print: Print, now: Instant, live: bool) -> bool {
        let notional = print.notional();
        let qualifies = live
            && self
                .threshold
                .is_some_and(|threshold| notional >= threshold)
            && self
                .hits
                .back()
                .is_none_or(|hit| now.duration_since(hit.started) >= IMPACT_SPACING);
        if qualifies {
            self.hits.push_back(TradeImpact {
                print,
                started: now,
            });
            if self.hits.len() > 4 {
                self.hits.pop_front();
            }
        }
        self.sizes.push_back(notional);
        if self.sizes.len() > IMPACT_SAMPLE {
            self.sizes.pop_front();
        }
        self.samples_since_refresh += 1;
        if self.sizes.len() >= IMPACT_WARMUP && self.samples_since_refresh >= 8 {
            let mut sample = [0.; IMPACT_SAMPLE];
            let sample = &mut sample[..self.sizes.len()];
            for (slot, value) in sample.iter_mut().zip(&self.sizes) {
                *slot = *value;
            }
            sample.sort_unstable_by(f64::total_cmp);
            let median = sample[sample.len() / 2];
            let p95 = sample[(sample.len() - 1) * 95 / 100];
            self.threshold = Some((median * 3.).max(p95 * 1.2));
            self.samples_since_refresh = 0;
        }
        qualifies
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct TradeBar {
    time: u64,
    levels: BTreeMap<u64, ExecutedVolume>,
    delta: TradeDelta,
    execution: Execution,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TradeDelta {
    pub quantity: f64,
    pub notional: f64,
}

impl std::ops::AddAssign for TradeDelta {
    fn add_assign(&mut self, other: Self) {
        self.quantity += other.quantity;
        self.notional += other.notional;
    }
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct DeltaOffsets {
    pub observation: TradeDelta,
    pub day: u64,
    pub daily: TradeDelta,
}

impl DeltaOffsets {
    fn include(&mut self, bar: &TradeBar) {
        self.observation += bar.delta;
        let day = bar.time / DAY_MS * DAY_MS;
        if day != self.day {
            self.day = day;
            self.daily = TradeDelta::default();
        }
        self.daily += bar.delta;
    }
}

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
struct Execution {
    quantity: f64,
    notional: f64,
}

impl Execution {
    fn record(&mut self, print: Print) {
        self.quantity += print.quantity;
        self.notional += print.notional();
    }

    fn vwap(self) -> Option<f64> {
        (self.quantity > 0.).then(|| self.notional / self.quantity)
    }
}

impl TradeBar {
    fn merge_levels(&self, footprint: &mut Footprint) {
        for (&price_ticks, volume) in &self.levels {
            for (aggressor, quantity) in
                [(Aggressor::Buy, volume.buy), (Aggressor::Sell, volume.sell)]
            {
                footprint.apply(Trade {
                    price_ticks,
                    aggressor,
                    quantity,
                });
            }
        }
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct DayVwap {
    since: u64,
    execution: Execution,
    minutes: Vec<(u64, f64)>,
}

impl DayVwap {
    fn record(&mut self, print: Print) {
        if self.minutes.is_empty() || self.since / DAY_MS != print.time / DAY_MS {
            self.since = print.time;
            self.execution = Execution::default();
            self.minutes.clear();
        }
        self.execution.record(print);
        let price = self.execution.vwap().expect("observed trade");
        let minute = print.time / MINUTE_MS * MINUTE_MS;
        if let Some(last) = self.minutes.last_mut().filter(|last| last.0 >= minute) {
            last.1 = price;
        } else {
            self.minutes.push((minute, price));
        }
    }
}

pub struct ProfileSnapshot {
    pub distribution: Footprint,
    pub vwap: Option<f64>,
    pub from: u64,
    pub through: u64,
    pub partial: bool,
}

#[derive(Clone, Copy)]
pub struct ProfileLevels {
    /// The center of the volume-maximizing price bucket, in exchange ticks.
    pub poc: f64,
    pub vah: u64,
    pub val: u64,
    pub share: f64,
    pub partial: bool,
}

impl ProfileSnapshot {
    pub fn levels(&self, bucket: u64, value_area: u8) -> Option<ProfileLevels> {
        let poc = self.distribution.point_of_control()? as f64 + bucket as f64 * 0.5;
        let area = self.distribution.value_area(f64::from(value_area) / 100.)?;
        Some(ProfileLevels {
            poc,
            vah: area.high_bucket.checked_add(bucket)?,
            val: area.low_bucket,
            share: area.share,
            partial: self.partial,
        })
    }
}

pub struct FootprintSeries {
    pub bars: Arc<[Footprint]>,
    pub deltas: Arc<[TradeDelta]>,
    pub times: Vec<u64>,
    pub delta_offsets: DeltaOffsets,
}

#[derive(Default)]
struct FootprintCache(Mutex<HashMap<(u64, Interval), Arc<FootprintSeries>>>);

impl Clone for FootprintCache {
    fn clone(&self) -> Self {
        // A newly published tape snapshot has its own lazy aggregation cache.
        Self::default()
    }
}

#[derive(Clone, Default)]
pub struct Tape {
    pub since: u64,
    pub newest: u64,
    pub last_price: Option<f64>,
    pub reset_after_gap: bool,
    pub restored_through: Option<u64>,
    pub quiet_through: u64,
    received_at: Option<Instant>,
    pub(super) latest_id: Option<u64>,
    bars: VecDeque<Arc<TradeBar>>,
    bubble_evicted_through: u64,
    pub bubbles: VecDeque<Print>,
    delta_offsets: DeltaOffsets,
    footprints: FootprintCache,
    impact: ImpactTracker,
    day_vwap: DayVwap,
}

#[derive(serde::Deserialize)]
struct SavedTape {
    since: u64,
    newest: u64,
    latest_id: u64,
    last_price: f64,
    bars: Vec<TradeBar>,
    bubbles: VecDeque<Print>,
    bubble_evicted_through: u64,
    delta_offsets: DeltaOffsets,
    day_vwap: DayVwap,
}

#[derive(serde::Serialize)]
struct TapeSnapshot<'a> {
    since: u64,
    newest: u64,
    latest_id: u64,
    last_price: f64,
    bars: Vec<&'a TradeBar>,
    bubbles: &'a VecDeque<Print>,
    bubble_evicted_through: u64,
    delta_offsets: DeltaOffsets,
    day_vwap: &'a DayVwap,
}

impl SavedTape {
    fn restore(self, now_ms: u64) -> Option<Tape> {
        if now_ms.checked_sub(self.newest)? > CACHE_MAX_AGE_MS
            || self.since > self.newest
            || self.last_price <= 0.
            || self.bars.is_empty()
            || self.bars.len() > RETAINED_BARS
            || self.bubbles.len() > RETAINED_BUBBLES
            || self
                .bars
                .windows(2)
                .any(|bars| bars[0].time >= bars[1].time)
            || self.bars.last()?.time != self.newest / MINUTE_MS * MINUTE_MS
        {
            return None;
        }
        Some(Tape {
            since: self.since,
            newest: self.newest,
            latest_id: Some(self.latest_id),
            last_price: Some(self.last_price),
            restored_through: Some(self.newest),
            quiet_through: self.newest,
            bars: self.bars.into_iter().map(Arc::new).collect(),
            bubbles: self.bubbles,
            bubble_evicted_through: self.bubble_evicted_through,
            delta_offsets: self.delta_offsets,
            day_vwap: self.day_vwap,
            ..Tape::default()
        })
    }
}

impl Tape {
    fn snapshot(&self) -> Option<TapeSnapshot<'_>> {
        let mut levels = 0_usize;
        let count = self
            .bars
            .iter()
            .rev()
            .take_while(|bar| {
                levels += bar.levels.len();
                levels <= CACHE_PRICE_LEVELS
            })
            .count();
        if count == 0 {
            return None;
        }
        let skip = self.bars.len() - count;
        let mut delta_offsets = self.delta_offsets;
        for bar in self.bars.iter().take(skip) {
            delta_offsets.include(bar);
        }
        Some(TapeSnapshot {
            since: self.since,
            newest: self.newest,
            latest_id: self.latest_id?,
            last_price: self.last_price?,
            bars: self.bars.iter().skip(skip).map(Arc::as_ref).collect(),
            bubbles: &self.bubbles,
            bubble_evicted_through: self.bubble_evicted_through,
            delta_offsets,
            day_vwap: &self.day_vwap,
        })
    }
    pub(super) fn from_preview_trades(
        trades: impl IntoIterator<Item = (u64, f64, f64, Aggressor)>,
        now: Instant,
    ) -> Self {
        let mut tape = Self::default();
        for (id, (time, price, quantity, side)) in trades.into_iter().enumerate() {
            tape.record(
                Print {
                    id: id as u64,
                    time,
                    price,
                    quantity,
                    side,
                },
                now,
                false,
            );
        }
        tape
    }

    pub fn is_empty(&self) -> bool {
        self.bars.is_empty()
    }

    pub(super) fn from_replay_trades(
        trades: impl IntoIterator<Item = (Print, Instant, bool)>,
    ) -> Self {
        let mut tape = Self::default();
        for (print, received, play_impact) in trades {
            tape.record(print, received, play_impact);
        }
        tape
    }

    #[cfg(test)]
    pub(super) fn apply(&mut self, print: Print, now: Instant) -> bool {
        self.record(print, now, true)
    }

    fn record(&mut self, print: Print, now: Instant, live: bool) -> bool {
        if self.latest_id.is_some_and(|id| print.id <= id) {
            return false;
        }
        if self.latest_id.is_some_and(|id| print.id - id > 1) {
            *self = Self {
                reset_after_gap: true,
                ..Self::default()
            };
        }
        self.footprints
            .0
            .get_mut()
            .expect("footprint cache")
            .clear();
        self.latest_id = Some(print.id);
        if self.bars.is_empty() {
            self.since = print.time;
        }
        let start = print.bar_time(Interval::M1);
        if self.bars.back().is_some_and(|bar| bar.time > start) {
            // An older time bucket cannot change the displayed cumulative baseline.
            *self = Self {
                reset_after_gap: true,
                ..Self::default()
            };
            self.since = print.time;
            self.latest_id = Some(print.id);
        }
        if self.bars.back().is_none_or(|bar| start != bar.time) {
            self.bars.push_back(Arc::new(TradeBar {
                time: start,
                ..TradeBar::default()
            }));
        }
        let bar = Arc::make_mut(self.bars.back_mut().expect("trade bar exists"));
        bar.execution.record(print);
        self.day_vwap.record(print);
        self.last_price = Some(print.price);
        let bucket = print.price_ticks();
        let level = bar.levels.entry(bucket).or_default();
        let sign = match print.side {
            Aggressor::Buy => {
                level.buy += print.quantity;
                1.
            }
            Aggressor::Sell => {
                level.sell += print.quantity;
                -1.
            }
        };
        bar.delta += TradeDelta {
            quantity: sign * print.quantity,
            notional: sign * print.notional(),
        };
        if print.time >= self.newest {
            self.newest = print.time;
            self.received_at = Some(now);
        }
        if print.quantity >= MIN_CAPTURE_SIZE || print.notional() >= f64::from(BUBBLE_MIN_NOTIONAL)
        {
            self.bubbles.push_back(print);
        }
        while self.bubbles.len() > RETAINED_BUBBLES {
            if let Some(evicted) = self.bubbles.pop_front() {
                self.bubble_evicted_through = evicted.time;
            }
        }
        while self
            .bubbles
            .front()
            .is_some_and(|print| self.newest.saturating_sub(print.time) > BUBBLE_RETENTION_MS)
        {
            self.bubbles.pop_front();
        }
        if self.bars.len() > RETAINED_BARS
            && let Some(bar) = self.bars.pop_front()
        {
            self.delta_offsets.include(&bar);
        }
        self.impact.observe(print, now, live)
    }

    pub fn impacts(
        &self,
        minimum: f64,
        now: Instant,
    ) -> impl Iterator<Item = (TradeImpact, f32)> + '_ {
        self.impact.hits.iter().rev().filter_map(move |&hit| {
            (hit.print.quantity >= minimum)
                .then(|| hit.phase(now))
                .flatten()
                .map(|phase| (hit, phase))
        })
    }

    pub fn retained_from(&self) -> u64 {
        self.bars
            .front()
            .map_or(self.since, |bar| bar.time.max(self.since))
    }

    pub fn forming_bucket(&self, interval: Interval, now: Instant) -> Option<u64> {
        let period = interval.duration();
        let open = self.newest / period * period;
        let elapsed = now.checked_duration_since(self.received_at?)?.as_millis() as u64;
        (self.newest.saturating_add(elapsed) < open.saturating_add(period)).then_some(open)
    }

    pub fn bubble_start(&self, seconds: u64) -> u64 {
        self.newest
            .saturating_sub(seconds * 1000)
            .max(self.since)
            .max(self.bubble_evicted_through)
    }

    pub fn highlighted(&self, print: Print) -> bool {
        self.impact.hits.iter().any(|hit| hit.print.id == print.id)
    }

    pub fn vwap_summary(&self) -> Option<(u64, f64)> {
        self.day_vwap
            .minutes
            .last()
            .map(|&(_, price)| (self.day_vwap.since, price))
    }

    pub fn vwap_line(&self, bars: &[Bar], interval: Interval) -> Vec<Option<f64>> {
        let Some((since, _)) = self.vwap_summary() else {
            return vec![None; bars.len()];
        };
        let minutes = &self.day_vwap.minutes;
        bars.iter()
            .map(|bar| {
                let end = bar.time.saturating_add(interval.duration());
                if end <= since || bar.time > self.newest {
                    return None;
                }
                let i = minutes
                    .partition_point(|&(time, _)| time < end)
                    .checked_sub(1)?;
                Some(minutes[i].1)
            })
            .collect()
    }

    pub fn profile(&self, bucket: u64, count: usize) -> Option<ProfileSnapshot> {
        let newest = self.bars.back()?;
        let requested_start =
            (newest.time / BAR_MS * BAR_MS).saturating_sub(count.saturating_sub(1) as u64 * BAR_MS);
        let available_from = self.bars.front()?.time.max(self.since);
        let mut distribution = Footprint::new(NonZeroU64::new(bucket)?);
        let mut execution = Execution::default();
        for bar in self.bars.iter().filter(|bar| bar.time >= requested_start) {
            bar.merge_levels(&mut distribution);
            execution.quantity += bar.execution.quantity;
            execution.notional += bar.execution.notional;
        }
        Some(ProfileSnapshot {
            distribution,
            vwap: execution.vwap(),
            from: requested_start.max(available_from),
            through: self.newest,
            partial: available_from > requested_start,
        })
    }

    #[cfg(test)]
    pub fn demo(step: usize, moment: super::PreviewStep, beat: Instant) -> Self {
        Self::demo_frame(step, moment, beat, 0)
    }

    pub fn demo_frame(step: usize, moment: super::PreviewStep, beat: Instant, sub_ms: u64) -> Self {
        use super::PreviewStep;

        let mut tape = Self::default();
        let time = 43_200_000;
        let history_started = beat - IMPACT_LIFETIME;
        let second_quantity = match step {
            0 => 2.5,
            2 => 24.,
            3 => 5.4,
            _ => 2.4,
        };
        let (price, quantity) = match step {
            0 => (67_090., 1.15),
            2 => (67_125., 13.6),
            3 => (66_985., 3.4),
            _ => (67_090., 2.8),
        };
        let price_path = [-104., -81., -89., -42., -24., -58., -32., -18.];
        for group in 0..=6 {
            for i in 0..42 {
                let segment = (i / 6).min(6) as usize;
                let progress = (i % 6) as f64 / 6.;
                let path = price_path[segment]
                    + progress * (price_path[segment + 1] - price_path[segment]);
                let offset = ((i * 19 % 37) as f64 - 18.) * 0.48;
                tape.record(
                    Print {
                        time: time - (6 - group) * BAR_MS + i * 1250 + i * 271 % 720,
                        id: group * 42 + i,
                        price: price + path + offset + (group as f64 - 6.) * 31.,
                        quantity: (3 + i * 17 % 33) as f64 / 100.,
                        side: if (i + group * 3) % 9 < [7, 4, 2, 6, 7, 3, 5][group as usize] {
                            Aggressor::Buy
                        } else {
                            Aggressor::Sell
                        },
                    },
                    history_started,
                    false,
                );
            }
        }
        let tick = match moment {
            PreviewStep::Before(_) => return tape,
            PreviewStep::Trigger => 0,
            PreviewStep::After(tick) => tick,
        };
        let receipt_at = |event_tick| {
            beat.checked_sub(Duration::from_secs(u64::from(
                tick.saturating_sub(event_tick),
            )))
            .unwrap_or(history_started)
        };
        let side = if step == 3 {
            Aggressor::Sell
        } else {
            Aggressor::Buy
        };
        tape.record(
            Print {
                time: time + 54_000,
                id: 7 * 42,
                price,
                quantity,
                side,
            },
            receipt_at(0),
            true,
        );
        let limit = u64::from(tick) * 1000 + sub_ms;
        let opposite = if side == Aggressor::Buy {
            Aggressor::Sell
        } else {
            Aggressor::Buy
        };
        let direction = if side == Aggressor::Buy { 1. } else { -1. };
        let path = [14., 31., 22., 5., -18., -7., 19., 13.];
        for (second, shift) in path.into_iter().enumerate() {
            for (index, offset) in [170, 410, 680, 1000].into_iter().enumerate() {
                let time_offset = second as u64 * 1000 + offset;
                if time_offset > limit {
                    break;
                }
                let reversal = second + 1 == usize::from(DEMO_SECOND_TRADE) && index == 3;
                let receipt = if reversal {
                    receipt_at(DEMO_SECOND_TRADE)
                } else {
                    history_started
                };
                tape.record(
                    Print {
                        time: time + 54_000 + time_offset,
                        id: 7 * 42 + (second * 4 + index) as u64 + 1,
                        price: if reversal && step == 2 {
                            price - 65.
                        } else {
                            price + direction * (shift + [0., -7., 6., 1.][index])
                        },
                        quantity: if reversal {
                            second_quantity
                        } else {
                            [0.21, 0.13, 0.31, 0.34][index]
                        },
                        side: if reversal || index == 1 {
                            opposite
                        } else {
                            side
                        },
                    },
                    receipt,
                    reversal && step != 2,
                );
            }
        }
        tape
    }

    /// Compatible display buckets are multiples of the base bucket.
    pub fn footprints(&self, bucket: u64, interval: Interval) -> Arc<FootprintSeries> {
        let mut cache = self.footprints.0.lock().expect("footprint cache");
        cache
            .entry((bucket, interval))
            .or_insert_with(|| {
                let bucket = NonZeroU64::new(bucket).expect("positive price step");
                let period = interval.duration();
                let last_open = self.newest / period * period;
                let first_open = last_open.saturating_sub(89 * period);
                let mut frames = Vec::<Footprint>::new();
                let mut deltas = Vec::new();
                let mut times = Vec::new();
                let mut delta_offsets = self.delta_offsets;
                for bar in &self.bars {
                    let open = bar.time / period * period;
                    if open < first_open {
                        delta_offsets.include(bar);
                        continue;
                    }
                    if times.last() != Some(&open) {
                        times.push(open);
                        frames.push(Footprint::new(bucket));
                        deltas.push(TradeDelta::default());
                    }
                    bar.merge_levels(frames.last_mut().expect("current footprint"));
                    *deltas.last_mut().expect("current delta") += bar.delta;
                }
                Arc::new(FootprintSeries {
                    bars: frames.into(),
                    deltas: deltas.into(),
                    times,
                    delta_offsets,
                })
            })
            .clone()
    }
}

pub enum Update {
    Connected,
    Recovering,
    Frame(Arc<Tape>),
    Cached(Arc<Tape>),
    Offline,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TradeState {
    #[default]
    Connecting,
    Waiting,
    Recovering,
    Live,
    Retrying,
}

impl TradeState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Connecting => tr!("连接成交行情", "Connecting to trades"),
            Self::Waiting => tr!("已连接 · 等待成交", "Connected · waiting for trades"),
            Self::Recovering => tr!("正在补齐成交缺口", "Backfilling missing trades"),
            Self::Live => tr!("成交实时", "Live trades"),
            Self::Retrying => tr!("成交断线 · 重试中", "Trades disconnected · retrying"),
        }
    }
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
    let client = Client::new();
    let url = instrument.stream("aggTrade");
    run_sessions(
        sender,
        instrument.pair,
        Some(instrument),
        async || PublicSocket::connect(&url).await,
        async |from, limit| fetch_trade_page(&client, instrument, from, limit).await,
    )
    .await;
}

async fn run_sessions(
    sender: Sender<Update>,
    pair: Pair,
    store: Option<Instrument>,
    mut connect: impl AsyncFnMut() -> Option<PublicSocket>,
    mut fetch: impl AsyncFnMut(u64, usize) -> Option<Vec<Print>>,
) {
    let mut tape = store
        .and_then(|instrument| market_cache::load::<SavedTape>("trade", instrument))
        .and_then(|tape| tape.restore(market_cache::now_ms()))
        .unwrap_or_default();
    if tape.restored_through.is_some()
        && sender
            .send(Update::Cached(Arc::new(tape.clone())))
            .await
            .is_err()
    {
        return;
    }
    let mut last_saved = None;
    let mut last_recovery_failure = None;
    let mut failures = 0_u32;
    while !sender.is_closed() {
        let observed = if let Some(socket) = connect().await {
            receive(
                &sender,
                pair,
                socket,
                &mut tape,
                &mut last_recovery_failure,
                &mut fetch,
                store.map(|instrument| (instrument, &mut last_saved)),
            )
            .await
        } else {
            false
        };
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

async fn receive(
    sender: &Sender<Update>,
    pair: Pair,
    mut socket: PublicSocket,
    tape: &mut Tape,
    last_recovery_failure: &mut Option<Instant>,
    fetch: &mut impl AsyncFnMut(u64, usize) -> Option<Vec<Print>>,
    mut store: Option<(Instrument, &mut Option<Instant>)>,
) -> bool {
    if sender.send(Update::Connected).await.is_err() {
        return false;
    }
    let mut observed = false;
    let mut dirty = false;
    let mut next_update = Instant::now();
    while !sender.is_closed() {
        let payload = if dirty {
            match timeout(
                next_update.saturating_duration_since(Instant::now()),
                socket.next_text(),
            )
            .await
            {
                Ok(message) => message,
                Err(_) => {
                    if sender
                        .send(Update::Frame(Arc::new(tape.clone())))
                        .await
                        .is_err()
                    {
                        break;
                    }
                    dirty = false;
                    next_update = Instant::now() + FRAME_INTERVAL;
                    continue;
                }
            }
        } else {
            socket.next_text().await
        };
        let Some(payload) = payload else {
            break;
        };
        let Some(print) = decode(payload.as_str(), pair) else {
            continue;
        };
        if tape.latest_id.is_some_and(|id| print.id <= id) {
            continue;
        }
        let gap = tape.latest_id.is_some_and(|id| print.id - id > 1);
        if let Some(first) = tape
            .latest_id
            .and_then(|id| id.checked_add(1))
            .filter(|&first| {
                (1..=MAX_RECOVERY_TRADES).contains(&print.id.saturating_sub(first))
                    && print.time >= tape.newest
                    && last_recovery_failure
                        .is_none_or(|failed| failed.elapsed() >= RECOVERY_RETRY_INTERVAL)
            })
        {
            if sender.send(Update::Recovering).await.is_err() {
                break;
            }
            let result = timeout(
                RECOVERY_TIMEOUT,
                recover_missing(first, tape.newest, print, &mut *fetch),
            )
            .await
            .ok()
            .flatten();
            if let Some(prints) = result {
                tape.impact.hits.clear();
                for recovered in prints {
                    tape.record(recovered, Instant::now(), false);
                }
            } else {
                *last_recovery_failure = Some(Instant::now());
            }
        }
        let now = Instant::now();
        let impact = tape.record(print, now, observed && !gap);
        if !observed || gap || tape.reset_after_gap && tape.since == print.time {
            tape.quiet_through = tape.quiet_through.max(print.time);
        }
        if let Some((instrument, last)) = store.as_mut()
            && last.is_none_or(|time| now.duration_since(time) >= CACHE_INTERVAL)
            && let Some(snapshot) = tape.snapshot()
        {
            market_cache::save("trade", *instrument, &snapshot);
            **last = Some(now);
        }
        dirty = true;
        if gap || !observed || impact || now >= next_update {
            if sender
                .send(Update::Frame(Arc::new(tape.clone())))
                .await
                .is_err()
            {
                break;
            }
            dirty = false;
            next_update = Instant::now() + FRAME_INTERVAL;
        }
        observed = true;
    }
    if dirty {
        let _ = sender.send(Update::Frame(Arc::new(tape.clone()))).await;
    }
    observed
}

async fn fetch_trade_page(
    client: &Client,
    instrument: Instrument,
    from: u64,
    limit: usize,
) -> Option<Vec<Print>> {
    let symbol = encode_symbol(instrument.pair.symbol());
    let path = format!("aggTrades?symbol={symbol}&fromId={from}&limit={limit}");
    let response = request(client, instrument.kind, &path).await.ok()?;
    response.as_array()?.iter().map(decode_print).collect()
}

async fn recover_missing(
    mut from: u64,
    mut previous_time: u64,
    next: Print,
    mut fetch: impl AsyncFnMut(u64, usize) -> Option<Vec<Print>>,
) -> Option<Vec<Print>> {
    let remaining = next.id.checked_sub(from)?;
    if remaining > MAX_RECOVERY_TRADES || previous_time > next.time {
        return None;
    }
    let mut prints = Vec::with_capacity(remaining as usize);
    for _ in 0..MAX_RECOVERY_PAGES {
        if from == next.id {
            break;
        }
        let limit = ((next.id - from) as usize).min(HISTORY_PAGE);
        let mut page = fetch(from, limit).await?;
        if page.is_empty() {
            // REST can lag the first live print briefly.
            sleep(Duration::from_millis(200)).await;
            page = fetch(from, limit).await?;
        }
        if page.is_empty() || page.len() > limit {
            return None;
        }
        for print in page {
            if print.id != from || !(previous_time..=next.time).contains(&print.time) {
                return None;
            }
            from += 1;
            previous_time = print.time;
            prints.push(print);
        }
    }
    (from == next.id).then_some(prints)
}

fn decode(payload: &str, pair: Pair) -> Option<Print> {
    let value: Value = serde_json::from_str(payload).ok()?;
    if value.get("e")?.as_str()? != "aggTrade" || value.get("s")?.as_str()? != pair.symbol() {
        return None;
    }
    decode_print(&value)
}

fn decode_print(value: &Value) -> Option<Print> {
    let read = |key| {
        value
            .get(key)?
            .as_str()?
            .parse::<f64>()
            .ok()
            .filter(|number| number.is_finite() && *number > 0.)
    };
    Some(Print {
        time: value.get("T")?.as_u64()?,
        id: value.get("a")?.as_u64()?,
        price: read("p")?,
        quantity: read("q")?,
        side: if value.get("m")?.as_bool()? {
            Aggressor::Sell
        } else {
            Aggressor::Buy
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::timeout;

    fn print(id: u64, time: u64, price: f64, quantity: f64) -> Print {
        Print {
            id,
            time,
            price,
            quantity,
            side: Aggressor::Buy,
        }
    }

    #[test]
    fn checkpoint_restores_volume_silently_and_rejects_missing_trade_ids() {
        let now = Instant::now();
        let mut tape = Tape::default();
        tape.record(print(11, 60_500, 100., 2.), now, false);
        tape.record(print(12, 120_010, 110., 1.), now, false);
        let bytes = serde_json::to_vec(&tape.snapshot().unwrap()).unwrap();
        let decode = || serde_json::from_slice::<SavedTape>(&bytes).unwrap();
        assert!(decode().restore(120_011 + CACHE_MAX_AGE_MS).is_none());
        let mut restored = decode().restore(120_250).unwrap();
        assert_eq!(restored.restored_through, Some(120_010));
        assert_eq!(restored.latest_id, Some(12));
        assert_eq!(
            &*restored.footprints(1, Interval::M1).deltas,
            &*tape.footprints(1, Interval::M1).deltas
        );
        assert!(restored.impacts(0., now).next().is_none());
        restored.record(print(13, 120_251, 110., 8.), now, false);
        assert_eq!(restored.since, tape.since);
        restored.record(print(15, 121_000, 110., 1.), now, false);
        assert!(restored.reset_after_gap);
        assert_eq!(restored.since, 121_000);
        assert!(restored.restored_through.is_none());
    }

    #[test]
    fn forming_bucket_expires_even_without_another_print() {
        let now = Instant::now();
        let mut tape = Tape::default();
        tape.apply(
            Print {
                time: 59_750,
                id: 1,
                price: 60_000.,
                quantity: 1.,
                side: Aggressor::Buy,
            },
            now,
        );
        assert_eq!(tape.forming_bucket(Interval::M1, now), Some(0));
        assert_eq!(
            tape.forming_bucket(Interval::M1, now + Duration::from_millis(250)),
            None
        );
    }

    #[test]
    fn quote_delta_uses_execution_prices_and_survives_bucket_eviction() {
        let now = Instant::now();
        let mut tape = Tape::default();
        tape.apply(print(1, 1_000, 100., 1.), now);
        tape.apply(
            Print {
                side: Aggressor::Sell,
                ..print(2, 2_000, 200., 1.)
            },
            now,
        );
        let initial = tape.footprints(1_000 * PRICE_SCALE, Interval::M1);
        assert_eq!(
            initial.deltas[0],
            TradeDelta {
                quantity: 0.,
                notional: -100.
            }
        );
        for minute in 1..=RETAINED_BARS as u64 {
            tape.apply(print(minute + 2, minute * MINUTE_MS, 10., 1.), now);
        }
        assert_eq!(tape.delta_offsets.observation, initial.deltas[0]);
        let retained = tape.footprints(1_000 * PRICE_SCALE, Interval::M1);
        assert_eq!(retained.deltas.len(), 90);
        assert_eq!(
            retained.delta_offsets.observation,
            TradeDelta {
                quantity: 90.,
                notional: 800.
            }
        );
        assert_eq!(
            retained.deltas[0],
            TradeDelta {
                quantity: 1.,
                notional: 10.
            }
        );
    }

    #[test]
    fn daily_offset_counts_only_the_current_utc_day_after_eviction() {
        let now = Instant::now();
        let mut tape = Tape::default();
        tape.apply(print(1, DAY_MS - MINUTE_MS, 100., 1.), now);
        for minute in 0..=RETAINED_BARS as u64 {
            tape.apply(print(minute + 2, DAY_MS + minute * MINUTE_MS, 10., 1.), now);
        }
        let saved = tape
            .footprints(1_000 * PRICE_SCALE, Interval::M1)
            .delta_offsets;
        assert_eq!(saved.day, DAY_MS);
        assert_eq!(
            saved.daily,
            TradeDelta {
                quantity: 91.,
                notional: 910.
            }
        );
        assert_eq!(
            saved.observation,
            TradeDelta {
                quantity: 92.,
                notional: 1_010.
            }
        );
    }

    #[test]
    fn rebucketing_reuses_observations_and_keeps_snapshots_immutable() {
        let now = Instant::now();
        let mut tape = Tape::default();
        for i in 0..6 {
            tape.apply(
                Print {
                    time: i * MINUTE_MS,
                    id: i,
                    price: 60_000.,
                    quantity: 1.,
                    side: Aggressor::Buy,
                },
                now,
            );
        }
        let snapshot = tape.clone();
        let minute = snapshot.footprints(100, Interval::M1);
        assert_eq!(minute.times.len(), 6);
        assert!(Arc::ptr_eq(
            &minute,
            &snapshot.footprints(100, Interval::M1)
        ));
        let five = snapshot.footprints(100, Interval::M5);
        assert_eq!(five.times, [0, 300_000]);
        assert_eq!(five.bars[0].totals().delta(), 5.);
        let fifteen = snapshot.footprints(100, Interval::M15);
        assert_eq!(fifteen.bars[0].totals().delta(), 6.);
        tape.apply(
            Print {
                time: 6 * MINUTE_MS,
                id: 6,
                price: 60_000.,
                quantity: 1.,
                side: Aggressor::Sell,
            },
            now,
        );
        assert_eq!(
            tape.footprints(100, Interval::M15).bars[0].totals().delta(),
            5.
        );
        assert_eq!(fifteen.bars[0].totals().delta(), 6.);
    }

    #[test]
    fn profile_uses_executed_prices_and_excludes_trades_before_the_selected_window() {
        let mut tape = Tape::default();
        let now = Instant::now();
        tape.apply(print(1, 1_000, 20., 10.), now);
        tape.apply(print(2, 610_000, 80.099, 3.), now);
        tape.apply(print(3, 920_000, 80.22, 2.), now);
        let latest = tape.profile(PRICE_SCALE / 10, 3).unwrap();
        assert_eq!(latest.from, 300_000);
        assert_eq!(latest.through, 920_000);
        assert!(!latest.partial);
        assert_eq!(latest.distribution.totals().total(), 5.);
        assert_eq!(
            latest.distribution.point_of_control(),
            Some(80 * PRICE_SCALE)
        );
        let levels = latest.levels(PRICE_SCALE / 10, 70).unwrap();
        assert_eq!(
            (levels.poc, levels.val, levels.vah),
            (80.05 * PRICE_SCALE as f64, 80 * PRICE_SCALE, 8_030_000_000)
        );
        let narrower = latest.levels(PRICE_SCALE / 10, 60).unwrap();
        assert_eq!(narrower.poc, levels.poc);
        assert_eq!(narrower.vah, 8_010_000_000);
        assert_eq!(narrower.share, 0.6);
        assert!((latest.vwap.unwrap() - (80.099 * 3. + 80.22 * 2.) / 5.).abs() < 1e-9);
        assert!(tape.profile(PRICE_SCALE / 10, 6).unwrap().partial);
    }

    #[test]
    fn observed_day_vwap_matches_candle_time_and_resets_on_rollover_and_gap() {
        use price_action::indicators::Candle;

        let mut tape = Tape::default();
        let now = Instant::now();
        let bar = |time| Bar {
            time,
            closed: true,
            candle: Candle {
                open: 1.,
                high: 1.,
                low: 1.,
                close: 1.,
                volume: 1.,
            },
        };
        tape.apply(print(1, MINUTE_MS + 1, 10., 1.), now);
        tape.apply(print(2, MINUTE_MS + 2, 20., 3.), now);
        tape.apply(print(3, 2 * MINUTE_MS + 3, 30., 4.), now);
        assert_eq!(
            tape.vwap_line(
                &[
                    bar(0),
                    bar(MINUTE_MS),
                    bar(2 * MINUTE_MS),
                    bar(3 * MINUTE_MS)
                ],
                Interval::M1
            ),
            [None, Some(17.5), Some(23.75), None]
        );

        tape.apply(print(4, DAY_MS + 2, 40., 2.), now);
        assert_eq!(tape.vwap_summary(), Some((DAY_MS + 2, 40.)));
        assert_eq!(
            tape.vwap_line(&[bar(2 * MINUTE_MS), bar(DAY_MS)], Interval::M1),
            [None, Some(40.)]
        );
        tape.apply(print(6, DAY_MS + 4, 70., 2.), now);
        assert_eq!(tape.vwap_summary(), Some((DAY_MS + 4, 70.)));
    }

    #[test]
    fn impact_follows_each_tapes_notional_distribution_and_expires_without_new_trades() {
        let start = Instant::now();
        for price in [75., 65_000.] {
            let mut tape = Tape::default();
            let trade = |id, notional| Print {
                time: 60_000 + id,
                id,
                price,
                quantity: notional / price,
                side: Aggressor::Buy,
            };
            for id in 0..24 {
                assert!(!tape.apply(trade(id, 4_000.), start));
            }
            assert!(!tape.apply(trade(24, 9_000.), start));
            assert!(tape.apply(trade(25, 20_000.), start));
            assert!(tape.highlighted(trade(25, 20_000.)));
            assert!(!tape.apply(trade(26, 25_000.), start + Duration::from_millis(100)));
            assert_eq!(
                tape.impacts(0.01, start + Duration::from_millis(430))
                    .count(),
                1
            );
            assert_eq!(tape.impacts(0.01, start + IMPACT_LIFETIME).count(), 0);
            assert!(!tape.apply(trade(28, 25_000.), start + IMPACT_LIFETIME));
            assert!(!tape.highlighted(trade(25, 20_000.)));
        }
    }

    #[test]
    fn rehearsal_produces_a_visible_hit_in_both_directions() {
        let start = Instant::now();
        let buy = Tape::demo(1, super::super::PreviewStep::Trigger, start);
        let sell = Tape::demo(3, super::super::PreviewStep::Trigger, start);
        assert_eq!(
            buy.impacts(0.5, start).next().unwrap().0.print.side,
            Aggressor::Buy
        );
        assert_eq!(
            sell.impacts(0.5, start).next().unwrap().0.print.side,
            Aggressor::Sell
        );
    }

    #[test]
    fn rehearsal_keeps_both_marked_trades_after_the_effects_expire() {
        use super::super::PreviewStep;

        let trigger = Instant::now();
        let reversal = trigger + Duration::from_secs(u64::from(DEMO_SECOND_TRADE));
        let after = reversal + Duration::from_secs(1);
        let first = Tape::demo(1, PreviewStep::Trigger, trigger)
            .impacts(0., trigger)
            .next()
            .unwrap()
            .0
            .print;
        let second = Tape::demo(1, PreviewStep::After(DEMO_SECOND_TRADE), reversal)
            .impacts(0., reversal)
            .next()
            .unwrap()
            .0
            .print;
        assert_ne!(first.side, second.side);
        let later = Tape::demo(1, PreviewStep::After(DEMO_SECOND_TRADE + 1), after);
        assert!(later.highlighted(first));
        assert!(later.highlighted(second));
        assert_eq!(later.impacts(0., after).count(), 0);
    }

    #[test]
    fn sub_cent_trade_levels_remain_distinct() {
        let first = print(1, 1_000, 0.00000611, 50.);
        let second = print(2, 1_100, 0.00000612, 100.);
        assert_eq!(first.footprint_bucket(1), 611);
        assert_eq!(second.footprint_bucket(1), 612);
        let mut tape = Tape::default();
        tape.apply(first, Instant::now());
        tape.apply(second, Instant::now());
        assert_eq!(tape.footprints(1, Interval::M1).bars[0].levels().len(), 2);
    }

    #[test]
    fn a_closed_socket_reconnects_and_restores_trade_totals_silently() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(tokio::task::LocalSet::new().run_until(async {
                let wire = |id, time, price, quantity, maker| {
                    serde_json::json!({
                        "e": "aggTrade", "s": "BTCUSDT", "a": id, "T": time, "p": price,
                        "q": quantity, "m": maker
                    })
                    .to_string()
                };
                let (url, peer) = super::super::binance_net::loopback_sessions(vec![
                    vec![wire(10, 60_000, "100", "1", false)],
                    vec![wire(13, 60_003, "110", "1", true)],
                ])
                .await;
                let (sender, updates) = async_channel::bounded(16);
                let feed = tokio::task::spawn_local(async move {
                    run_sessions(
                        sender,
                        Pair::BTC,
                        None,
                        async || PublicSocket::connect(&url).await,
                        async |from, limit| {
                            assert_eq!((from, limit), (11, 2));
                            Some(vec![
                                print(11, 60_001, 101., 3.),
                                print(12, 60_002, 105., 1.),
                            ])
                        },
                    )
                    .await;
                });
                let restored = timeout(Duration::from_secs(5), async {
                    assert!(matches!(updates.recv().await.unwrap(), Update::Connected));
                    assert!(matches!(updates.recv().await.unwrap(), Update::Frame(_)));
                    assert!(matches!(updates.recv().await.unwrap(), Update::Offline));
                    assert!(matches!(updates.recv().await.unwrap(), Update::Connected));
                    assert!(matches!(updates.recv().await.unwrap(), Update::Recovering));
                    let Update::Frame(tape) = updates.recv().await.unwrap() else {
                        panic!("expected recovered frame")
                    };
                    tape
                })
                .await
                .unwrap();
                assert_eq!(restored.since, 60_000);
                assert!(!restored.reset_after_gap);
                assert_eq!(restored.impacts(0., Instant::now()).count(), 0);
                let bars = restored.footprints(PRICE_SCALE, Interval::M1);
                assert_eq!(
                    bars.deltas[0],
                    TradeDelta {
                        quantity: 4.,
                        notional: 398.
                    }
                );
                assert_eq!(restored.vwap_summary(), Some((60_000, 103.)));
                assert_eq!(restored.profile(PRICE_SCALE, 1).unwrap().vwap, Some(103.));
                peer.await.unwrap();
                feed.abort();
            }));
    }

    #[test]
    fn recovered_pages_preserve_the_tape_and_do_not_create_trade_impacts() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let now = Instant::now();
            let mut tape = Tape::default();
            tape.apply(print(10, 60_000, 67_100., 1.), now);
            let next = print(1_012, 60_002, 67_100., 2.);
            let mut requests = Vec::new();
            let recovered = recover_missing(11, tape.newest, next, async |from, limit| {
                requests.push((from, limit));
                Some(
                    (from..from + limit as u64)
                        .map(|id| print(id, 60_001, 67_100., if id == 95 { 25. } else { 5. }))
                        .collect(),
                )
            })
            .await
            .unwrap();

            assert_eq!(requests, [(11, 1_000), (1_011, 1)]);
            for trade in recovered {
                tape.record(trade, now, false);
            }
            tape.record(next, now, false);
            assert_eq!(tape.latest_id, Some(next.id));
            assert_eq!(tape.since, 60_000);
            assert!(!tape.reset_after_gap);
            assert_eq!(tape.impacts(0., now).count(), 0);
            assert_eq!(tape.vwap_summary(), Some((60_000, 67_100.)));
            let series = tape.footprints(25 * PRICE_SCALE, Interval::M1);
            assert_eq!(series.bars[0].totals().delta(), 5_028.);
        });
    }

    #[test]
    fn incomplete_recovery_starts_a_new_observation_at_the_live_print() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let now = Instant::now();
            let mut tape = Tape::default();
            tape.apply(print(10, 60_000, 67_100., 1.), now);
            let next = print(14, 61_000, 67_125., 2.);
            let result = recover_missing(11, tape.newest, next, async |from, _| {
                Some(match from {
                    11 => vec![print(11, 60_100, 67_110., 4.)],
                    _ => vec![print(13, 60_300, 67_120., 8.)],
                })
            })
            .await;
            assert!(result.is_none());
            assert!(
                recover_missing(11, tape.newest, next, async |from, _| {
                    Some(vec![print(from, 59_999, 67_100., 4.)])
                })
                .await
                .is_none()
            );
            tape.record(next, now, false);
            assert!(tape.reset_after_gap);
            assert_eq!(tape.since, next.time);
            assert_eq!(
                tape.footprints(25 * PRICE_SCALE, Interval::M1).bars[0]
                    .totals()
                    .delta(),
                2.
            );
        });
    }

    #[test]
    fn maker_side_and_duplicate_aggregate_ids_are_handled() {
        let seller = decode(
            r#"{"e":"aggTrade","s":"BTCUSDT","T":302000,"a":10,"p":"67124.05","q":"1.2","m":true}"#,
            Pair::BTC,
        )
        .unwrap();
        let buyer = Print {
            id: 11,
            side: Aggressor::Buy,
            quantity: 3.,
            ..seller
        };
        let mut tape = Tape::default();
        tape.apply(seller, Instant::now());
        tape.apply(seller, Instant::now());
        tape.apply(buyer, Instant::now());
        let aggregate = tape.footprints(25 * PRICE_SCALE, Interval::M5);
        let (bars, times) = (&aggregate.bars, &aggregate.times);
        assert_eq!(times.as_slice(), [300_000]);
        assert_eq!(bars[0].levels()[&(67_100 * PRICE_SCALE)].buy, 3.);
        assert_eq!(bars[0].levels()[&(67_100 * PRICE_SCALE)].sell, 1.2);
        assert_eq!(tape.bubbles.len(), 2);
        tape.apply(
            Print {
                id: 13,
                time: 305000,
                ..buyer
            },
            Instant::now(),
        );
        assert_eq!(tape.since, 305000);
        assert_eq!(
            tape.footprints(25 * PRICE_SCALE, Interval::M5).bars[0]
                .totals()
                .buy,
            3.
        );
    }

    #[test]
    #[ignore = "makes requests to Binance's public market data service"]
    fn binance_trade_smoke() {
        let channel = subscribe(Instrument {
            kind: super::super::MarketKind::Spot,
            pair: Pair::ETH,
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let received = timeout(Duration::from_secs(30), async {
                while let Ok(update) = channel.recv().await {
                    if let Update::Frame(tape) = update {
                        return Some(tape);
                    }
                }
                None
            })
            .await
            .unwrap()
            .unwrap();
            assert!(received.newest >= received.since);
            assert!(
                received.footprints(50, Interval::M5).bars[0]
                    .totals()
                    .total()
                    > 0.
            );
        });
    }
}
