use std::collections::HashSet;
use std::time::{Duration, Instant};

use price_action::market_structure::{
    Config, Event, EventKind, MarketStructure, SetupFailure, SetupKind, SetupStage,
};
use price_action::structure::Side;
use serde::{Deserialize, Serialize};

use super::{
    Localized,
    market_data::{Bar, Interval},
};

pub const EVENT_TYPES: [Localized; 6] = [
    Localized::new("盘中越界", "Intrabar breach"),
    Localized::new("收盘突破", "Confirmed breakout"),
    Localized::new("回测", "Retest"),
    Localized::new("失效", "Failure"),
    Localized::new("回调延续", "Pullback continuation"),
    Localized::new("结构反转", "Structure reversal"),
];
pub type EventFilter = [bool; EVENT_TYPES.len()];
pub const ALL_EVENTS: EventFilter = [true; EVENT_TYPES.len()];
pub const BREAKOUTS: EventFilter = [false, true, false, false, false, false];
pub type VisualCues = [Option<(LiveEvent, Instant)>; 3];

pub fn deserialize_filters<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<EventFilter, D::Error> {
    let saved = Vec::<bool>::deserialize(decoder)?;
    let mut filter = ALL_EVENTS;
    for (slot, value) in filter.iter_mut().zip(saved) {
        *slot = value;
    }
    Ok(filter)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    Sensitive,
    #[default]
    Standard,
    Steady,
    Custom(StructureParameters),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StructureParameters {
    pub swing_bars: u8,
    pub zone_bps: u8,
    pub breakout_bps: u8,
}

impl StructureParameters {
    pub const SWING_BARS: [u8; 4] = [1, 2, 3, 4];
    pub const ZONE_BPS: [u8; 5] = [10, 15, 25, 35, 50];
    pub const BREAKOUT_BPS: [u8; 5] = [0, 2, 5, 10, 20];

    fn normalized(self) -> Self {
        let standard = Sensitivity::Standard.parameters();
        Self {
            swing_bars: Self::SWING_BARS
                .contains(&self.swing_bars)
                .then_some(self.swing_bars)
                .unwrap_or(standard.swing_bars),
            zone_bps: Self::ZONE_BPS
                .contains(&self.zone_bps)
                .then_some(self.zone_bps)
                .unwrap_or(standard.zone_bps),
            breakout_bps: Self::BREAKOUT_BPS
                .contains(&self.breakout_bps)
                .then_some(self.breakout_bps)
                .unwrap_or(standard.breakout_bps),
        }
    }

    pub fn sensitivity(self) -> Sensitivity {
        let valid = self.normalized();
        Sensitivity::ALL
            .into_iter()
            .find(|preset| preset.parameters() == valid)
            .unwrap_or(Sensitivity::Custom(valid))
    }
}

impl Sensitivity {
    pub const ALL: [Self; 3] = [Self::Sensitive, Self::Standard, Self::Steady];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sensitive => tr!("灵敏", "Sensitive"),
            Self::Standard => tr!("标准", "Standard"),
            Self::Steady => tr!("稳健", "Conservative"),
            Self::Custom(_) => tr!("自定义", "Custom"),
        }
    }

    pub fn parameters(self) -> StructureParameters {
        match self {
            Self::Sensitive => StructureParameters {
                swing_bars: 1,
                zone_bps: 15,
                breakout_bps: 2,
            },
            Self::Standard => StructureParameters {
                swing_bars: 2,
                zone_bps: 25,
                breakout_bps: 5,
            },
            Self::Steady => StructureParameters {
                swing_bars: 3,
                zone_bps: 35,
                breakout_bps: 10,
            },
            Self::Custom(parameters) => parameters.normalized(),
        }
    }

    pub fn config(self) -> Config {
        let p = self.parameters();
        Config {
            swing_left: p.swing_bars.into(),
            swing_right: p.swing_bars.into(),
            zone_tolerance: f64::from(p.zone_bps) / 10_000.,
            breakout_buffer: f64::from(p.breakout_bps) / 10_000.,
            ..Config::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EventKey {
    pub time: u64,
    pub preset: Sensitivity,
    kind: u8,
    stage: u8,
    upward: bool,
    boundary: u64,
    breakout: Option<u64>,
}

impl EventKey {
    pub fn category(self) -> usize {
        self.kind as usize
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LiveEvent {
    pub key: EventKey,
    pub kind: EventKind,
    pub side: Side,
    pub price: f64,
    pub boundary: f64,
    pub related_time: Option<u64>,
    pub setup: Option<SetupContext>,
}

#[derive(Clone, Copy, Debug)]
pub struct SetupContext {
    pub trigger_time: u64,
    pub pullback: Option<(u64, f64)>,
    pub failure: Option<SetupFailure>,
}

impl LiveEvent {
    fn new(event: Event, bars: &[Bar], preset: Sensitivity) -> Self {
        let bar = bars[event.bar];
        let breakout = event.breakout_bar.map(|i| bars[i].time);
        let kind = event.kind;
        let setup = event.setup.map(|setup| SetupContext {
            trigger_time: bars[setup.trigger.bar].time,
            pullback: setup
                .pullback
                .map(|pivot| (bars[pivot.bar].time, pivot.price)),
            failure: setup.failure,
        });
        let side = event.side;
        let price = match (effect(kind), side) {
            (0, Side::High) | (2, Side::Low) => bar.candle.high,
            (0, Side::Low) | (2, Side::High) => bar.candle.low,
            _ => bar.candle.close,
        };
        Self {
            key: EventKey {
                time: bar.time,
                preset,
                kind: category(kind) as u8,
                stage: effect(kind) as u8,
                upward: side == Side::High,
                boundary: event.boundary.to_bits(),
                breakout,
            },
            kind,
            side,
            price,
            boundary: event.boundary,
            related_time: breakout
                .filter(|time| *time != bar.time)
                .or(setup.map(|setup| setup.trigger_time)),
            setup,
        }
    }

    pub fn name(self) -> &'static str {
        self.localized_label().text()
    }

    pub fn localized_label(self) -> super::Localized {
        match (self.kind, self.side) {
            (EventKind::IntrabarCandidate, Side::High) => {
                super::Localized::new("盘中向上越界", "Intrabar upside breach")
            }
            (EventKind::IntrabarCandidate, Side::Low) => {
                super::Localized::new("盘中向下越界", "Intrabar downside breach")
            }
            (EventKind::Breakout, Side::High) => {
                super::Localized::new("向上收盘突破", "Upside breakout confirmed")
            }
            (EventKind::Breakout, Side::Low) => {
                super::Localized::new("向下收盘突破", "Downside breakout confirmed")
            }
            (EventKind::Retest, _) => super::Localized::new("突破回测", "Breakout retest"),
            (EventKind::Failed, _) => super::Localized::new("突破失效", "Failed breakout"),
            (EventKind::TrendSetup(SetupKind::Continuation, SetupStage::Candidate), Side::High) => {
                super::Localized::new("上行延续候选", "Bullish continuation candidate")
            }
            (EventKind::TrendSetup(SetupKind::Continuation, SetupStage::Candidate), Side::Low) => {
                super::Localized::new("下行延续候选", "Bearish continuation candidate")
            }
            (EventKind::TrendSetup(SetupKind::Continuation, SetupStage::Confirmed), Side::High) => {
                super::Localized::new("上行延续确认", "Bullish continuation confirmed")
            }
            (EventKind::TrendSetup(SetupKind::Continuation, SetupStage::Confirmed), Side::Low) => {
                super::Localized::new("下行延续确认", "Bearish continuation confirmed")
            }
            (EventKind::TrendSetup(SetupKind::Continuation, SetupStage::Failed), _) => {
                super::Localized::new("趋势延续失效", "Failed continuation")
            }
            (EventKind::TrendSetup(SetupKind::Reversal, SetupStage::Candidate), Side::High) => {
                super::Localized::new("向上反转候选", "Bullish reversal candidate")
            }
            (EventKind::TrendSetup(SetupKind::Reversal, SetupStage::Candidate), Side::Low) => {
                super::Localized::new("向下反转候选", "Bearish reversal candidate")
            }
            (EventKind::TrendSetup(SetupKind::Reversal, SetupStage::Confirmed), Side::High) => {
                super::Localized::new("向上结构反转", "Bullish structure reversal")
            }
            (EventKind::TrendSetup(SetupKind::Reversal, SetupStage::Confirmed), Side::Low) => {
                super::Localized::new("向下结构反转", "Bearish structure reversal")
            }
            (EventKind::TrendSetup(SetupKind::Reversal, SetupStage::Failed), _) => {
                super::Localized::new("结构反转失效", "Failed structure reversal")
            }
        }
    }

    pub fn price_label(self) -> &'static str {
        match effect(self.kind) {
            0 | 2 => tr!("触及价", "Touch price"),
            _ => tr!("收盘价", "Close price"),
        }
    }
}

fn category(kind: EventKind) -> usize {
    match kind {
        EventKind::TrendSetup(SetupKind::Continuation, _) => 4,
        EventKind::TrendSetup(SetupKind::Reversal, _) => 5,
        _ => effect(kind),
    }
}

pub fn effect(kind: EventKind) -> usize {
    match kind {
        EventKind::IntrabarCandidate => 0,
        EventKind::Breakout => 1,
        EventKind::Retest => 2,
        EventKind::Failed => 3,
        EventKind::TrendSetup(_, SetupStage::Candidate) => 0,
        EventKind::TrendSetup(_, SetupStage::Confirmed) => 1,
        EventKind::TrendSetup(_, SetupStage::Failed) => 3,
    }
}

#[derive(Default)]
struct Ledger {
    events: Vec<LiveEvent>,
    seen: HashSet<EventKey>,
    engine: Option<MarketStructure>,
    closed: Vec<Bar>,
    closed_events: usize,
    segment_start: usize,
}

impl Ledger {
    /// Rebuild from the current rolling window. History and reconnect snapshots
    /// establish a baseline without emitting feedback.
    fn update(
        &mut self,
        bars: &[Bar],
        live: bool,
        preset: Sensitivity,
        interval: Interval,
    ) -> [Option<LiveEvent>; EVENT_TYPES.len()] {
        let mut alerts = [None; EVENT_TYPES.len()];
        let Some((first, last)) = bars.first().zip(bars.last()) else {
            *self = Self::default();
            return alerts;
        };
        self.seen.retain(|key| key.time >= first.time);
        if self.engine.is_none() || !bars.starts_with(&self.closed) {
            self.engine = MarketStructure::new(preset.config());
            self.closed.clear();
            self.closed_events = 0;
            self.segment_start = 0;
        }
        self.events.truncate(self.closed_events);
        for (index, bar) in bars.iter().enumerate().skip(self.closed.len()) {
            if index > 0 && bar.time.checked_sub(bars[index - 1].time) != Some(interval.duration())
            {
                if !bar.closed {
                    break;
                }
                self.engine = MarketStructure::new(preset.config());
                self.segment_start = index;
            }
            let engine = self.engine.as_mut().expect("valid structure preset");
            let emitted = if bar.closed {
                engine.push_closed(bar.candle).events
            } else {
                engine.preview(bar.candle)
            };
            for raw in emitted {
                let event = LiveEvent::new(raw, &bars[self.segment_start..], preset);
                if self.seen.insert(event.key) && live && event.key.time == last.time {
                    alerts[event.key.category()] = Some(event);
                }
                self.events.push(event);
            }
            if !bar.closed {
                break;
            }
            self.closed.push(*bar);
            self.closed_events = self.events.len();
        }
        alerts
    }
}

pub struct Series {
    pub preset: Sensitivity,
    interval: Interval,
    ledger: Ledger,
    alerts: [Option<(LiveEvent, Instant)>; EVENT_TYPES.len()],
}

impl Default for Series {
    fn default() -> Self {
        Self::new(Sensitivity::default(), Interval::M5)
    }
}

impl Series {
    pub fn new(preset: Sensitivity, interval: Interval) -> Self {
        Self {
            preset,
            interval,
            ledger: Ledger::default(),
            alerts: [None; EVENT_TYPES.len()],
        }
    }

    pub fn apply_preset(&mut self, preset: Sensitivity, bars: &[Bar]) {
        if self.preset != preset {
            *self = Self::new(preset, self.interval);
            self.update(bars, None);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new(self.preset, self.interval);
    }

    pub fn update(&mut self, bars: &[Bar], received: Option<Instant>) {
        let alerts = self
            .ledger
            .update(bars, received.is_some(), self.preset, self.interval);
        if let Some(received) = received {
            for (slot, event) in self.alerts.iter_mut().zip(alerts) {
                if let Some(event) = event {
                    *slot = Some((event, received));
                } else if slot.is_some_and(|(event, _)| {
                    matches!(event.kind, EventKind::TrendSetup(_, SetupStage::Candidate))
                        && bars
                            .last()
                            .is_none_or(|bar| bar.closed || event.key.time != bar.time)
                }) {
                    *slot = None;
                }
            }
        } else {
            self.clear_alerts();
        }
    }

    pub fn clear_alerts(&mut self) {
        self.alerts.fill(None);
    }

    pub fn latest(&self, enabled: EventFilter) -> Option<(LiveEvent, Instant)> {
        self.alerts
            .into_iter()
            .zip(enabled)
            .filter_map(|(alert, enabled)| enabled.then_some(alert).flatten())
            .max_by_key(|(event, at)| (*at, event.key.category()))
    }

    pub fn visual_cues(
        &self,
        enabled: EventFilter,
        now: Instant,
        lifetime: Duration,
    ) -> VisualCues {
        let mut active = self.alerts;
        for (cue, visible) in active.iter_mut().zip(enabled) {
            if !visible || cue.is_some_and(|(_, at)| now.saturating_duration_since(at) >= lifetime)
            {
                *cue = None;
            }
        }
        active.sort_unstable_by_key(|cue| {
            std::cmp::Reverse(cue.map(|(event, at)| {
                (
                    super::structure_fx::Effect::structure(effect(event.kind)).priority(),
                    at,
                    event.key.category(),
                )
            }))
        });
        active[..3].try_into().expect("three structure cues")
    }

    pub fn history(&self, enabled: EventFilter) -> impl Iterator<Item = LiveEvent> + '_ {
        self.ledger
            .events
            .iter()
            .rev()
            .copied()
            .filter(move |event| enabled[event.key.category()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use price_action::indicators::Candle;

    fn bar(i: u64, high: f64, low: f64, close: f64, closed: bool) -> Bar {
        Bar {
            time: i * 300_000,
            candle: Candle {
                open: close,
                high,
                low,
                close,
                volume: 1.,
            },
            closed,
        }
    }

    #[test]
    fn snapshot_is_silent_and_stream_candidate_and_confirmation_alert_once() {
        let mut bars = vec![
            bar(0, 101., 98., 100., true),
            bar(1, 102., 99., 101., true),
            bar(2, 105., 100., 103., true),
            bar(3, 104., 100., 102., true),
            bar(4, 103., 100., 102., true),
        ];
        let mut series = Series::default();
        let started = Instant::now();
        series.update(&bars, None);
        assert!(series.latest(ALL_EVENTS).is_none());
        bars.push(bar(5, 106., 101., 104., false));
        series.update(&bars, Some(started));
        let (candidate, first_at) = series.latest(ALL_EVENTS).unwrap();
        assert_eq!(candidate.kind, EventKind::IntrabarCandidate);
        assert_eq!(candidate.price, 106.);
        let later = started + std::time::Duration::from_millis(10);
        series.update(&bars, Some(later));
        assert_eq!(series.latest(ALL_EVENTS).unwrap().1, first_at);
        bars[5] = bar(5, 108., 101., 107., true);
        series.update(&bars, Some(later));
        assert_eq!(
            series.latest(ALL_EVENTS).unwrap().0.kind,
            EventKind::Breakout
        );
        assert_eq!(
            series
                .latest([true, false, false, false, false, false])
                .unwrap()
                .1,
            first_at
        );
        series.update(&bars, None);
        assert!(series.latest(ALL_EVENTS).is_none());
        assert_eq!(
            series.history(ALL_EVENTS).next().unwrap().kind,
            EventKind::Breakout
        );
    }

    #[test]
    fn selecting_and_resynchronizing_one_period_does_not_touch_the_other_ledgers() {
        use super::super::market_data::Interval;

        let mut series: [Series; Interval::ALL.len()] =
            std::array::from_fn(|i| Series::new(Sensitivity::Standard, Interval::ALL[i]));
        let now = Instant::now();
        for interval in Interval::ALL {
            let at = |i, high, low, close, closed| Bar {
                time: i * interval.duration(),
                ..bar(i, high, low, close, closed)
            };
            let mut history = [
                at(0, 101., 98., 100., true),
                at(1, 102., 99., 101., true),
                at(2, 105., 100., 103., true),
                at(3, 104., 100., 102., true),
                at(4, 103., 100., 102., true),
                at(5, 104., 101., 104., false),
            ];
            let series = &mut series[interval.index()];
            series.update(&history, None);
            assert!(series.latest(ALL_EVENTS).is_none());
            history[5] = at(5, 108., 101., 107., true);
            series.update(&history, Some(now));
            let alert = series.latest(BREAKOUTS).unwrap().0;
            assert_eq!(alert.key.time, 5 * interval.duration());
        }
        series[Interval::M15.index()].clear_alerts();
        for interval in Interval::ALL {
            let track = &series[interval.index()];
            assert_eq!(
                track.latest(ALL_EVENTS).is_none(),
                interval == Interval::M15
            );
            assert_eq!(
                track.history(ALL_EVENTS).next().unwrap().kind,
                EventKind::Breakout
            );
        }
    }

    #[test]
    fn five_minute_continuation_does_not_change_the_hourly_range_and_resync_is_silent() {
        let mut fast = Series::new(Sensitivity::Sensitive, Interval::M5);
        let mut background = Series::new(Sensitivity::Sensitive, Interval::H1);
        let fast_filter = [false, false, false, false, true, false];
        let mut fast_bars = vec![
            bar(0, 105., 96., 102., true),
            bar(1, 110., 97., 108., true),
            bar(2, 104., 90., 98., true),
            bar(3, 113., 98., 111., true),
            bar(4, 108., 94., 100., true),
            bar(5, 111., 97., 107., true),
        ];
        let hourly = [
            (105., 96.),
            (110., 97.),
            (104., 90.),
            (110., 97.),
            (104., 90.),
            (105., 96.),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (high, low))| Bar {
            time: i as u64 * Interval::H1.duration(),
            ..bar(i as u64, high, low, 100., true)
        })
        .collect::<Vec<_>>();
        background.update(&hourly, None);
        fast.update(&fast_bars, None);
        let touched = bar(6, 114., 102., 112., false);
        fast_bars.push(touched);
        let now = Instant::now();
        fast.update(&fast_bars, Some(now));
        assert_eq!(
            fast.latest(fast_filter).unwrap().0.kind,
            EventKind::TrendSetup(SetupKind::Continuation, SetupStage::Candidate)
        );
        fast_bars[6] = bar(6, 115., 102., 114., true);
        fast.update(&fast_bars, Some(now));
        let confirmed = fast.latest(fast_filter).unwrap().0;
        assert_eq!(
            confirmed.kind,
            EventKind::TrendSetup(SetupKind::Continuation, SetupStage::Confirmed)
        );
        assert_eq!(confirmed.related_time, Some(fast_bars[3].time));
        assert_eq!(
            confirmed.setup.unwrap().pullback,
            Some((fast_bars[4].time, 94.))
        );
        assert!(background.history(fast_filter).next().is_none());
        let mut hourly_engine = MarketStructure::new(Sensitivity::Sensitive.config()).unwrap();
        assert_eq!(
            hourly
                .iter()
                .map(|bar| hourly_engine.push_closed(bar.candle).regime)
                .last(),
            Some(price_action::market_structure::Regime::Range)
        );
        fast.update(&fast_bars, None);
        fast.update(&fast_bars, Some(now));
        assert!(fast.latest(fast_filter).is_none());
        assert_eq!(fast.history(fast_filter).next().unwrap().key, confirmed.key);

        fast_bars[6].time += Interval::M5.duration();
        fast.update(&fast_bars, None);
        assert!(fast.history(fast_filter).next().is_none());
    }

    #[test]
    fn sensitivity_switch_rebuilds_the_baseline_without_replaying_alerts() {
        let mut bars = vec![
            bar(0, 101., 98., 100., true),
            bar(1, 102., 99., 101., true),
            bar(2, 105., 100., 103., true),
            bar(3, 104., 100., 102., true),
            bar(4, 103., 100., 102., true),
            bar(5, 106., 101., 104., false),
        ];
        let now = Instant::now();
        let mut series = Series::default();
        series.update(&bars[..5], None);
        series.update(&bars, Some(now));
        let old = series.latest(ALL_EVENTS).unwrap().0;

        series.apply_preset(Sensitivity::Steady, &bars);
        assert!(series.latest(ALL_EVENTS).is_none());
        assert_eq!(series.history(ALL_EVENTS).count(), 0);

        series.apply_preset(Sensitivity::Sensitive, &bars);
        let new = series.history(ALL_EVENTS).next().unwrap();
        assert_ne!(new.key, old.key);
        assert_eq!(new.key.preset, Sensitivity::Sensitive);
        series.update(&bars, Some(now));
        assert!(series.latest(ALL_EVENTS).is_none());

        bars[5] = bar(5, 108., 101., 107., true);
        series.update(&bars, Some(now));
        let event = series.latest(ALL_EVENTS).unwrap().0;
        assert_eq!(event.kind, EventKind::Breakout);
        assert_eq!(event.key.preset, Sensitivity::Sensitive);
    }

    #[test]
    fn custom_breakout_buffer_rebuilds_history_without_replaying_alerts() {
        let bars = [
            bar(0, 101., 98., 100., true),
            bar(1, 102., 99., 101., true),
            bar(2, 105., 100., 103., true),
            bar(3, 104., 100., 102., true),
            bar(4, 103., 100., 102., true),
            bar(5, 106., 101., 105.1, true),
        ];
        let mut series = Series::default();
        series.update(&bars[..5], None);
        series.update(&bars, Some(Instant::now()));
        assert!(series.latest(BREAKOUTS).is_some());

        let strict = StructureParameters {
            breakout_bps: 20,
            ..Sensitivity::Standard.parameters()
        }
        .sensitivity();
        series.apply_preset(strict, &bars);
        assert!(series.history(BREAKOUTS).next().is_none());
        assert!(series.latest(ALL_EVENTS).is_none());

        let loose = StructureParameters {
            breakout_bps: 0,
            ..Sensitivity::Standard.parameters()
        }
        .sensitivity();
        series.apply_preset(loose, &bars);
        assert_eq!(series.history(BREAKOUTS).next().unwrap().key.preset, loose);
        assert!(series.latest(ALL_EVENTS).is_none());
    }

    #[test]
    fn visual_cues_keep_failure_and_breakout_above_a_newer_retest() {
        let bars = [
            bar(0, 101., 98., 100., true),
            bar(1, 102., 99., 101., true),
            bar(2, 105., 100., 103., true),
            bar(3, 104., 100., 102., true),
            bar(4, 103., 100., 102., true),
            bar(5, 106., 101., 105.2, true),
        ];
        let start = Instant::now();
        let mut series = Series::default();
        series.update(&bars[..5], None);
        series.update(&bars, Some(start));
        let breakout = series.latest(BREAKOUTS).unwrap().0;
        let setup = |kind, index| LiveEvent {
            kind,
            key: EventKey {
                kind: index,
                ..breakout.key
            },
            ..breakout
        };
        let failed = setup(EventKind::Failed, 3);
        let retest = setup(EventKind::Retest, 2);
        series.alerts[3] = Some((failed, start));
        series.alerts[2] = Some((retest, start + Duration::from_millis(150)));
        let kinds = |enabled, time| {
            series
                .visual_cues(enabled, time, Duration::from_millis(950))
                .map(|cue| cue.map(|(event, _)| event.kind))
        };
        assert_eq!(
            kinds(ALL_EVENTS, start + Duration::from_millis(200)),
            [
                Some(EventKind::Failed),
                Some(EventKind::Breakout),
                Some(EventKind::Retest)
            ]
        );
        assert_eq!(
            kinds(
                [true, true, true, false, true, true],
                start + Duration::from_millis(200)
            )[0],
            Some(EventKind::Breakout)
        );
        assert_eq!(
            kinds(ALL_EVENTS, start + Duration::from_millis(1_000)),
            [Some(EventKind::Retest), None, None]
        );
    }
}
