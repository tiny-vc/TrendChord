use price_action::{indicators, structure::swings};
use serde::{Deserialize, Serialize};

use super::{
    instruments::Instrument,
    live_structure::Sensitivity,
    market_data::{Bar, Interval},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Swing,
    Breakout,
    Manual,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::Swing => tr!("已确认摆动点", "Confirmed swings"),
            Self::Breakout => tr!("收盘突破", "Confirmed breakout"),
            Self::Manual => tr!("手选 K 线", "Manually picked candle"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub instrument: Instrument,
    pub interval: Interval,
    pub time: u64,
    pub source: Source,
}

impl Anchor {
    pub fn matches(self, instrument: Instrument, interval: Interval) -> bool {
        self.instrument == instrument && self.interval == interval
    }

    pub fn line(self, bars: &[Bar]) -> Option<Line> {
        let start = bars.binary_search_by_key(&self.time, |bar| bar.time).ok()?;
        let suffix = &bars[start..];
        let end = suffix
            .windows(2)
            .position(|pair| !consecutive(pair, self.interval))
            .map_or(suffix.len(), |gap| gap + 1);
        let candles: Vec<_> = suffix[..end].iter().map(|bar| bar.candle).collect();
        Some(Line {
            start,
            values: indicators::bar_vwap(&candles),
            has_gap: end < suffix.len(),
        })
    }
}

pub struct Line {
    pub start: usize,
    pub values: indicators::Series,
    pub has_gap: bool,
}

impl Line {
    pub fn value_at(&self, bar: usize) -> Option<f64> {
        *self.values.get(bar.checked_sub(self.start)?)?
    }
}

fn consecutive(pair: &[Bar], interval: Interval) -> bool {
    pair[1].time.checked_sub(pair[0].time) == Some(interval.duration())
}

pub fn continuous_tail(bars: &[Bar], interval: Interval) -> &[Bar] {
    let start = bars
        .windows(2)
        .rposition(|pair| !consecutive(pair, interval))
        .map_or(0, |gap| gap + 1);
    &bars[start..]
}

pub fn latest_swing(bars: &[Bar], interval: Interval, preset: Sensitivity) -> Option<u64> {
    let len = bars.len() - usize::from(bars.last().is_some_and(|bar| !bar.closed));
    let closed = continuous_tail(&bars[..len], interval);
    let candles: Vec<_> = closed.iter().map(|bar| bar.candle).collect();
    let config = preset.config();
    let pivot = swings(&candles, config.swing_left, config.swing_right).pop()?;
    Some(closed[pivot.bar].time)
}

#[cfg(test)]
mod tests {
    use price_action::indicators::Candle;

    use super::*;
    use crate::instruments::{MarketKind, Pair};

    fn bar(slot: u64, price: f64, volume: f64) -> Bar {
        Bar {
            time: slot * Interval::M1.duration(),
            candle: Candle {
                open: price,
                high: price + 3.,
                low: price - 3.,
                close: price,
                volume,
            },
            closed: true,
        }
    }

    fn anchor(bar: Bar) -> Anchor {
        Anchor {
            instrument: Instrument {
                kind: MarketKind::Spot,
                pair: Pair::BTC,
            },
            interval: Interval::M1,
            time: bar.time,
            source: Source::Manual,
        }
    }

    #[test]
    fn pinned_time_and_running_value_survive_history_prepend_and_live_candle_updates() {
        let first = bar(2, 100., 3.);
        let anchor = anchor(first);
        let mut live = bar(3, 110., 1.);
        live.closed = false;
        let before = anchor.line(&[first, live]).unwrap();
        assert_eq!(before.values, [Some(100.), Some(102.5)]);

        live.candle.close = 113.;
        live.candle.volume = 3.;
        let after = anchor.line(&[bar(1, 900., 500.), first, live]).unwrap();
        assert_eq!(after.start, 1);
        assert_eq!(after.value_at(0), None);
        assert_eq!(after.value_at(1), Some(100.));
        assert_eq!(after.value_at(2), Some(105.5));
    }

    #[test]
    fn no_values_without_the_anchor_or_across_a_gap() {
        let first = bar(2, 100., 0.);
        let anchor = anchor(first);
        assert!(anchor.line(&[bar(3, 110., 2.)]).is_none());
        let line = anchor
            .line(&[first, bar(3, 110., 2.), bar(5, 140., 3.)])
            .unwrap();
        assert!(line.has_gap);
        assert_eq!(line.value_at(0), None);
        assert_eq!(line.value_at(1), Some(110.));
        assert_eq!(line.value_at(2), None);
    }

    #[test]
    fn swing_requires_two_contiguous_closed_bars_after_the_pivot() {
        let mut bars = [
            bar(0, 100., 1.),
            bar(1, 120., 1.),
            bar(2, 137., 1.),
            bar(3, 115., 1.),
            bar(4, 100., 1.),
        ];
        bars[4].closed = false;
        assert_eq!(
            latest_swing(&bars, Interval::M1, Sensitivity::Standard),
            None
        );
        assert_eq!(
            latest_swing(&bars, Interval::M1, Sensitivity::Sensitive),
            Some(bars[2].time)
        );
        bars[4].closed = true;
        assert_eq!(
            latest_swing(&bars, Interval::M1, Sensitivity::Standard),
            Some(bars[2].time)
        );
        assert_eq!(latest_swing(&bars, Interval::M1, Sensitivity::Steady), None);
        bars[4].time = bar(5, 100., 1.).time;
        assert_eq!(
            latest_swing(&bars, Interval::M1, Sensitivity::Standard),
            None
        );
    }

    #[test]
    fn serialized_anchor_is_bound_to_the_exact_market_pair_and_period() {
        let anchor = anchor(bar(1, 100., 1.));
        let saved = serde_json::to_string(&anchor).unwrap();
        assert_eq!(serde_json::from_str::<Anchor>(&saved).unwrap(), anchor);
        assert!(anchor.matches(anchor.instrument, Interval::M1));
        assert!(!anchor.matches(anchor.instrument, Interval::M5));
        assert!(!anchor.matches(
            Instrument {
                kind: MarketKind::Perpetual,
                ..anchor.instrument
            },
            Interval::M1,
        ));
        assert!(!anchor.matches(
            Instrument {
                pair: Pair::ETH,
                ..anchor.instrument
            },
            Interval::M1,
        ));
    }
}
