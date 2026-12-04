use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use price_action::{
    order_flow::Footprint,
    structure::{Side, Swing, swings},
};

use super::{
    anchored_vwap::continuous_tail,
    flow::DeltaUnit,
    instruments::{Instrument, PRICE_SCALE},
    live_structure::Sensitivity,
    market_data::{Bar, Interval},
    trade_feed::Tape,
};

// The in-memory tape retains 180 one-minute buckets. Higher periods cannot
// reliably hold opposing swing confirmations within complete trade coverage.
pub const PERIODS: [Interval; 3] = [Interval::M1, Interval::M5, Interval::M15];

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AbsorptionRules {
    pub minimum_test_usdt: u32,
    pub minimum_total_usdt: u32,
    pub minimum_ratio: u8,
}

impl Default for AbsorptionRules {
    fn default() -> Self {
        Self {
            minimum_test_usdt: 1_000,
            minimum_total_usdt: 5_000,
            minimum_ratio: 2,
        }
    }
}

impl AbsorptionRules {
    pub const TEST_USDT: [u32; 4] = [500, 1_000, 2_500, 5_000];
    pub const TOTAL_USDT: [u32; 4] = [2_500, 5_000, 10_000, 25_000];
    pub const RATIOS: [u8; 4] = [2, 3, 4, 5];

    pub fn normalize(&mut self) {
        let defaults = Self::default();
        if !Self::TEST_USDT.contains(&self.minimum_test_usdt) {
            self.minimum_test_usdt = defaults.minimum_test_usdt;
        }
        if !Self::TOTAL_USDT.contains(&self.minimum_total_usdt) {
            self.minimum_total_usdt = defaults.minimum_total_usdt;
        }
        if !Self::RATIOS.contains(&self.minimum_ratio) {
            self.minimum_ratio = defaults.minimum_ratio;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalKind {
    BullishDivergence,
    BearishDivergence,
    BidAbsorption,
    AskAbsorption,
}

impl SignalKind {
    pub fn localized_label(self) -> super::Localized {
        match self {
            Self::BullishDivergence => {
                super::Localized::new("CVD 底背离", "Bullish CVD divergence")
            }
            Self::BearishDivergence => {
                super::Localized::new("CVD 顶背离", "Bearish CVD divergence")
            }
            Self::BidAbsorption => {
                super::Localized::new("买盘吸收候选", "Bid absorption candidate")
            }
            Self::AskAbsorption => {
                super::Localized::new("卖盘吸收候选", "Ask absorption candidate")
            }
        }
    }

    pub fn upward(self) -> bool {
        matches!(self, Self::BullishDivergence | Self::BidAbsorption)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Evidence {
    Divergence {
        first_time: u64,
        first_price: f64,
        second_price: f64,
        net: f64,
        unit: DeltaUnit,
    },
    Absorption {
        tests: [Option<u64>; 4],
        aggressive_usdt: f64,
        ratio: f64,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Signal {
    pub kind: SignalKind,
    pub time: u64,
    pub evidence_time: u64,
    pub level: f64,
    pub evidence: Evidence,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WatchKey {
    pub instrument: Instrument,
    pub period: Interval,
    pub unit: DeltaUnit,
    pub sensitivity: Sensitivity,
    pub rules: AbsorptionRules,
    pub enabled: [bool; 2],
}

#[derive(Default)]
pub struct Watch {
    key: Option<WatchKey>,
    processed: Option<u64>,
    pub pulse: Option<(Signal, Instant)>,
}

impl Watch {
    pub fn should_evaluate(
        &mut self,
        key: WatchKey,
        close: Option<(u64, Instant)>,
        tape: Option<&Tape>,
        now: Instant,
    ) -> Option<u64> {
        if self.key != Some(key) {
            *self = Self {
                key: Some(key),
                processed: close.map(|(bar, _)| bar),
                pulse: None,
            };
            return None;
        }
        let (bar, at) = close?;
        let end = bar + key.period.duration();
        if self.processed.is_some_and(|previous| previous >= bar) {
            return None;
        }
        let Some(tape) = tape else {
            self.processed = Some(bar);
            self.pulse = None;
            return None;
        };
        if now.saturating_duration_since(at) > Duration::from_secs(4) || tape.quiet_through >= end {
            self.processed = Some(bar);
            return None;
        }
        if tape.newest < end {
            return None;
        }
        self.processed = Some(bar);
        Some(bar)
    }

    pub fn feedback(
        &self,
        instrument: Instrument,
        period: Interval,
        now: Instant,
    ) -> Option<(Signal, f32)> {
        if !self
            .key
            .is_some_and(|key| key.instrument == instrument && key.period == period)
        {
            return None;
        }
        let (signal, at) = self.pulse?;
        let phase = now.saturating_duration_since(at).as_secs_f32() / super::FINISH.as_secs_f32();
        (phase < 1.).then_some((signal, phase))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Coverage {
    from: u64,
    to: u64,
}

struct Source<'a> {
    tape: &'a Tape,
    covered: Coverage,
}

impl<'a> Source<'a> {
    fn new(tape: &'a Tape, interval: Interval) -> Self {
        let period = interval.duration();
        let end = tape.newest / period * period;
        Self {
            tape,
            covered: Coverage {
                from: tape.retained_from().max(end.saturating_sub(89 * period)),
                to: end,
            },
        }
    }

    fn signals(
        &self,
        bars: &[Bar],
        interval: Interval,
        unit: DeltaUnit,
        sensitivity: Sensitivity,
        rules: AbsorptionRules,
    ) -> Vec<Signal> {
        let bars = continuous_tail(bars, interval);
        let closed = bars.iter().take_while(|bar| bar.closed).count();
        let bars = &bars[..closed];
        let config = sensitivity.config();
        let candles: Vec<_> = bars.iter().map(|bar| bar.candle).collect();
        let pivots = swings(&candles, config.swing_left, config.swing_right);
        // One normalized exchange price tick per group keeps the test near the pivot exact.
        let trades = self.tape.footprints(1, interval);
        let period = interval.duration();
        let covered = |first: u64, last: u64| {
            first >= self.covered.from && last.saturating_add(period) <= self.covered.to
        };
        let mut events = Vec::new();
        for side in [Side::Low, Side::High] {
            let same_side: Vec<_> = pivots.iter().filter(|p| p.side == side).collect();
            for pair in same_side.windows(2) {
                let (first, second) = (pair[0], pair[1]);
                let newer = bars[second.bar].time;
                let older = bars[first.bar].time;
                if !covered(older, newer) {
                    continue;
                }
                let from = trades.times.partition_point(|&time| time <= older);
                let to = trades.times.partition_point(|&time| time <= newer);
                let net: f64 = trades.deltas[from..to]
                    .iter()
                    .map(|delta| match unit {
                        DeltaUnit::Base => delta.quantity,
                        DeltaUnit::Quote => delta.notional,
                    })
                    .sum();
                let kind = match side {
                    Side::Low if second.price < first.price && net > 0. => {
                        SignalKind::BullishDivergence
                    }
                    Side::High if second.price > first.price && net < 0. => {
                        SignalKind::BearishDivergence
                    }
                    _ => continue,
                };
                events.push(Signal {
                    kind,
                    time: bars[second.confirmed_at].time,
                    evidence_time: newer,
                    level: second.price,
                    evidence: Evidence::Divergence {
                        first_time: older,
                        first_price: first.price,
                        second_price: second.price,
                        net,
                        unit,
                    },
                });
            }

            let mut known = same_side.into_iter().peekable();
            let mut level: Option<&Swing> = None;
            let mut last_signal = None;
            let mut tests: Vec<(usize, f64, f64)> = Vec::new();
            for (index, bar) in bars.iter().enumerate() {
                while let Some(pivot) = known.next_if(|pivot| pivot.confirmed_at < index) {
                    level = Some(pivot);
                    tests.clear();
                }
                let Some(pivot) = level else { continue };
                if last_signal == Some(pivot.bar) {
                    continue;
                }
                let tolerance = pivot.price * config.zone_tolerance;
                // Price closes invalidate a level even before complete trade coverage starts.
                let violated = match side {
                    Side::Low => bar.candle.close < pivot.price - tolerance,
                    Side::High => bar.candle.close > pivot.price + tolerance,
                };
                if violated {
                    level = None;
                    tests.clear();
                    continue;
                }
                if !covered(bar.time, bar.time) {
                    continue;
                }
                let rejected = match side {
                    Side::Low => {
                        (bar.candle.low - pivot.price).abs() <= tolerance
                            && bar.candle.close > pivot.price + tolerance
                    }
                    Side::High => {
                        (bar.candle.high - pivot.price).abs() <= tolerance
                            && bar.candle.close < pivot.price - tolerance
                    }
                };
                if !rejected {
                    continue;
                }
                let Ok(row) = trades.times.binary_search(&bar.time) else {
                    continue;
                };
                let (aggressive, opposite) =
                    local_execution(&trades.bars[row], side, pivot.price, tolerance);
                if aggressive < f64::from(rules.minimum_test_usdt)
                    || aggressive < opposite * f64::from(rules.minimum_ratio)
                {
                    continue;
                }
                tests.retain(|&(previous, _, _)| index - previous < 4);
                tests.push((index, aggressive, opposite));
                let totals = tests
                    .iter()
                    .fold((0., 0.), |(a, b), (_, buy, sell)| (a + buy, b + sell));
                if tests.len() >= 2 && totals.0 >= f64::from(rules.minimum_total_usdt) {
                    let mut times = [None; 4];
                    for (time, &(index, _, _)) in times.iter_mut().zip(&tests) {
                        *time = Some(bars[index].time);
                    }
                    let kind = if side == Side::Low {
                        SignalKind::BidAbsorption
                    } else {
                        SignalKind::AskAbsorption
                    };
                    events.push(Signal {
                        kind,
                        time: bar.time,
                        evidence_time: bars[pivot.bar].time,
                        level: pivot.price,
                        evidence: Evidence::Absorption {
                            tests: times,
                            aggressive_usdt: totals.0,
                            ratio: if totals.1 == 0. {
                                f64::INFINITY
                            } else {
                                totals.0 / totals.1
                            },
                        },
                    });
                    last_signal = Some(pivot.bar);
                }
            }
        }
        events.sort_by_key(|signal| std::cmp::Reverse(signal.time));
        events
    }
}

fn local_execution(footprint: &Footprint, side: Side, price: f64, tolerance: f64) -> (f64, f64) {
    let from = ((price - tolerance) * PRICE_SCALE as f64).ceil() as u64;
    let through = ((price + tolerance) * PRICE_SCALE as f64).floor() as u64;
    if from > through {
        return (0., 0.);
    }
    footprint
        .levels()
        .range(from..=through)
        .fold((0., 0.), |(a, b), (&ticks, volume)| {
            let price = ticks as f64 / PRICE_SCALE as f64;
            let (aggressive, opposite) = if side == Side::Low {
                (volume.sell, volume.buy)
            } else {
                (volume.buy, volume.sell)
            };
            (a + aggressive * price, b + opposite * price)
        })
}

#[derive(Default)]
pub struct Cache {
    entry: Option<Cached>,
}

struct Cached {
    instrument: Instrument,
    series: Vec<Bar>,
    period: Interval,
    unit: DeltaUnit,
    sensitivity: Sensitivity,
    rules: AbsorptionRules,
    since: u64,
    covered: Coverage,
    signals: Arc<[Signal]>,
}

impl Cache {
    pub fn signals(
        &mut self,
        instrument: Instrument,
        bars: &[Bar],
        tape: &Tape,
        interval: Interval,
        unit: DeltaUnit,
        sensitivity: Sensitivity,
        rules: AbsorptionRules,
    ) -> Arc<[Signal]> {
        let bars = &bars[..bars.iter().take_while(|bar| bar.closed).count()];
        let source = Source::new(tape, interval);
        if let Some(entry) = &self.entry
            && entry.instrument == instrument
            && entry.period == interval
            && entry.series == bars
            && entry.unit == unit
            && entry.sensitivity == sensitivity
            && entry.rules == rules
            && entry.since == tape.since
            && entry.covered == source.covered
        {
            return entry.signals.clone();
        }
        let signals: Arc<[Signal]> = source
            .signals(bars, interval, unit, sensitivity, rules)
            .into();
        self.entry = Some(Cached {
            instrument,
            series: bars.to_vec(),
            period: interval,
            unit,
            sensitivity,
            rules,
            since: tape.since,
            covered: source.covered,
            signals: signals.clone(),
        });
        signals
    }
}

#[cfg(test)]
mod tests {
    use super::super::trade_feed::Print;
    use super::*;
    use price_action::{indicators::Candle, order_flow::Aggressor};

    #[test]
    fn a_signal_waits_for_the_current_trade_bucket_and_never_replays_a_recovered_close() {
        use crate::instruments::{MarketKind, Pair};
        let now = Instant::now();
        let key = WatchKey {
            instrument: Instrument {
                kind: MarketKind::Spot,
                pair: Pair::BTC,
            },
            period: Interval::M1,
            unit: DeltaUnit::Base,
            sensitivity: Sensitivity::Standard,
            rules: AbsorptionRules::default(),
            enabled: [true; 2],
        };
        let mut watch = Watch::default();
        let mut trades = Tape::default();
        trades.newest = 120_000;
        assert_eq!(
            watch.should_evaluate(key, Some((60_000, now)), Some(&trades), now),
            None
        );
        assert_eq!(
            watch.should_evaluate(key, Some((120_000, now)), Some(&trades), now),
            None
        );
        trades.newest = 180_000;
        assert_eq!(
            watch.should_evaluate(key, Some((120_000, now)), Some(&trades), now),
            Some(120_000)
        );
        assert_eq!(
            watch.should_evaluate(key, Some((120_000, now)), Some(&trades), now),
            None
        );
        trades.newest = 240_000;
        trades.quiet_through = 240_000;
        assert_eq!(
            watch.should_evaluate(key, Some((180_000, now)), Some(&trades), now),
            None
        );
        trades.newest = 300_000;
        assert_eq!(
            watch.should_evaluate(key, Some((240_000, now)), Some(&trades), now),
            Some(240_000)
        );
    }

    #[test]
    fn absorption_threshold_changes_recalculate_the_cached_signal() {
        use crate::instruments::{MarketKind, Pair};
        let bars = bars(&[96., 90., 98., 90., 90., 99.]);
        let tape = tape(&[
            (0, 100., 1., Aggressor::Buy),
            (3, 90., 40., Aggressor::Sell),
            (3, 90., 12., Aggressor::Buy),
            (4, 90., 40., Aggressor::Sell),
            (4, 90., 12., Aggressor::Buy),
            (5, 100., 1., Aggressor::Buy),
        ]);
        let mut cache = Cache::default();
        let mut detects = |rules| {
            cache
                .signals(
                    Instrument {
                        kind: MarketKind::Spot,
                        pair: Pair::BTC,
                    },
                    &bars,
                    &tape,
                    Interval::M1,
                    DeltaUnit::Base,
                    Sensitivity::Sensitive,
                    rules,
                )
                .iter()
                .any(|signal| signal.kind == SignalKind::BidAbsorption)
        };
        let defaults = AbsorptionRules::default();
        assert!(detects(defaults));
        assert!(!detects(AbsorptionRules {
            minimum_test_usdt: 5_000,
            ..defaults
        }));
        assert!(!detects(AbsorptionRules {
            minimum_ratio: 4,
            ..defaults
        }));
        assert!(!detects(AbsorptionRules {
            minimum_total_usdt: 10_000,
            ..defaults
        }));
        assert!(detects(defaults));
    }

    fn bars(lows: &[f64]) -> Vec<Bar> {
        lows.iter()
            .enumerate()
            .map(|(i, &low)| Bar {
                time: i as u64 * 60_000,
                closed: true,
                candle: Candle {
                    open: 100.,
                    high: 110.,
                    low,
                    close: 102.,
                    volume: 5.,
                },
            })
            .collect()
    }

    fn tape(prints: &[(u64, f64, f64, Aggressor)]) -> Tape {
        let mut tape = Tape::default();
        let now = std::time::Instant::now();
        for (id, &(minute, price, quantity, side)) in prints.iter().enumerate() {
            tape.apply(
                Print::fixture(id as u64, minute * 60_000, price, quantity, side),
                now,
            );
        }
        tape
    }

    #[test]
    fn divergence_waits_for_the_second_pivot_and_full_trade_coverage() {
        let bars = bars(&[96., 90., 97., 85., 99., 100.]);
        let tape = tape(&[
            (0, 100., 1., Aggressor::Buy),
            (2, 100., 2., Aggressor::Buy),
            (3, 88., 1., Aggressor::Buy),
            (5, 100., 1., Aggressor::Buy),
        ]);
        let source = Source::new(&tape, Interval::M1);
        let find = |bars: &[Bar]| {
            source
                .signals(
                    bars,
                    Interval::M1,
                    DeltaUnit::Base,
                    Sensitivity::Sensitive,
                    AbsorptionRules::default(),
                )
                .into_iter()
                .find(|signal| signal.kind == SignalKind::BullishDivergence)
        };
        assert!(find(&bars[..4]).is_none());
        let confirmed = find(&bars[..5]).unwrap();
        assert_eq!(
            (confirmed.time, confirmed.evidence_time),
            (240_000, 180_000)
        );
        assert!(matches!(
            confirmed.evidence,
            Evidence::Divergence {
                first_time: 60_000,
                net: 3.,
                ..
            }
        ));
        let uncovered = Source {
            tape: &tape,
            covered: Coverage {
                from: 61_000,
                to: 300_000,
            },
        };
        assert!(
            uncovered
                .signals(
                    &bars,
                    Interval::M1,
                    DeltaUnit::Base,
                    Sensitivity::Sensitive,
                    AbsorptionRules::default()
                )
                .iter()
                .all(|signal| signal.kind != SignalKind::BullishDivergence)
        );
    }

    #[test]
    fn absorption_requires_repeated_sell_flow_and_rejection_near_support() {
        let bars = bars(&[96., 90., 98., 90., 90., 99.]);
        let tape = tape(&[
            (0, 100., 1., Aggressor::Buy),
            (3, 90., 40., Aggressor::Sell),
            (4, 90., 40., Aggressor::Sell),
            (5, 100., 1., Aggressor::Buy),
        ]);
        let source = Source::new(&tape, Interval::M1);
        let detect = |bars: &[Bar]| {
            source
                .signals(
                    bars,
                    Interval::M1,
                    DeltaUnit::Quote,
                    Sensitivity::Sensitive,
                    AbsorptionRules::default(),
                )
                .into_iter()
                .find(|signal| signal.kind == SignalKind::BidAbsorption)
        };
        assert!(detect(&bars[..4]).is_none());
        let signal = detect(&bars[..5]).unwrap();
        assert_eq!(signal.time, 240_000);
        assert!(matches!(
            signal.evidence,
            Evidence::Absorption {
                tests: [Some(180_000), Some(240_000), None, None],
                aggressive_usdt: 7200.,
                ..
            }
        ));
    }

    #[test]
    fn absorption_does_not_reuse_support_broken_before_trade_coverage() {
        let mut candles = bars(&[96., 90., 98., 87., 87., 90., 90., 99.]);
        candles[3].candle.close = 88.;
        let tape = tape(&[
            (5, 90., 40., Aggressor::Sell),
            (6, 90., 40., Aggressor::Sell),
            (7, 100., 1., Aggressor::Buy),
        ]);
        let source = Source::new(&tape, Interval::M1);
        let find = |bars: &[Bar]| {
            source
                .signals(
                    bars,
                    Interval::M1,
                    DeltaUnit::Quote,
                    Sensitivity::Sensitive,
                    AbsorptionRules::default(),
                )
                .into_iter()
                .any(|signal| signal.kind == SignalKind::BidAbsorption)
        };
        assert!(!find(&candles));
        candles[3].candle.close = 102.;
        assert!(find(&candles));
    }

    #[test]
    fn a_recovered_sequence_keeps_evidence_but_an_unfilled_gap_clears_it() {
        use crate::instruments::{MarketKind, Pair};

        let bars = bars(&[96., 90., 97., 85., 99., 100.]);
        let start = tape(&[(0, 100., 1., Aggressor::Buy), (2, 100., 2., Aggressor::Buy)]);
        let now = std::time::Instant::now();
        let resumed = Print::fixture(3, 300_000, 100., 1., Aggressor::Buy);
        let mut recovered = start.clone();
        recovered.apply(Print::fixture(2, 180_000, 88., 1., Aggressor::Buy), now);
        recovered.apply(resumed, now);
        let mut missing = start;
        missing.apply(resumed, now);
        assert!(missing.reset_after_gap);

        let mut cache = Cache::default();
        let mut has_divergence = |tape: &Tape| {
            cache
                .signals(
                    Instrument {
                        kind: MarketKind::Spot,
                        pair: Pair::BTC,
                    },
                    &bars,
                    tape,
                    Interval::M1,
                    DeltaUnit::Base,
                    Sensitivity::Sensitive,
                    AbsorptionRules::default(),
                )
                .iter()
                .any(|signal| signal.kind == SignalKind::BullishDivergence)
        };
        assert!(has_divergence(&recovered));
        assert!(!has_divergence(&missing));
    }
}
