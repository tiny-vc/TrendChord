use price_action::{
    indicators::Candle,
    structure::{CandleShape, candle_shape},
};

use super::market_data::{Bar, Interval};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    Inside,
    Outside,
    Doji,
    LowerRejection,
    UpperRejection,
    BullishEngulfing,
    BearishEngulfing,
}

impl Pattern {
    pub const ALL: [Self; 7] = [
        Self::Inside,
        Self::Outside,
        Self::Doji,
        Self::LowerRejection,
        Self::UpperRejection,
        Self::BullishEngulfing,
        Self::BearishEngulfing,
    ];

    pub fn label(self) -> &'static str {
        self.localized_label().text()
    }

    pub fn localized_label(self) -> super::Localized {
        match self {
            Self::Inside => super::Localized::new("内包", "Inside bar"),
            Self::Outside => super::Localized::new("外包", "Outside bar"),
            Self::Doji => super::Localized::new("十字星", "Doji"),
            Self::LowerRejection => super::Localized::new("下影拒绝", "Lower wick rejection"),
            Self::UpperRejection => super::Localized::new("上影拒绝", "Upper wick rejection"),
            Self::BullishEngulfing => super::Localized::new("看涨吞没", "Bullish engulfing"),
            Self::BearishEngulfing => super::Localized::new("看跌吞没", "Bearish engulfing"),
        }
    }

    pub fn direction(self) -> Option<bool> {
        match self {
            Self::LowerRejection | Self::BullishEngulfing => Some(true),
            Self::UpperRejection | Self::BearishEngulfing => Some(false),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Match {
    pub bar: Bar,
    pub kind: Pattern,
    pub shape: CandleShape,
}

pub type Filter = [bool; Pattern::ALL.len()];
pub const ALL: Filter = [true; Pattern::ALL.len()];

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Rules {
    pub doji_body_percent: u8,
    pub rejection_wick_percent: u8,
    pub rejection_close_percent: u8,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            doji_body_percent: 10,
            rejection_wick_percent: 55,
            rejection_close_percent: 65,
        }
    }
}

impl Rules {
    pub const DOJI_BODY: [u8; 4] = [5, 10, 15, 20];
    pub const REJECTION_WICK: [u8; 4] = [45, 55, 65, 75];
    pub const REJECTION_CLOSE: [u8; 4] = [55, 65, 75, 85];

    pub fn normalize(&mut self) {
        let defaults = Self::default();
        if !Self::DOJI_BODY.contains(&self.doji_body_percent) {
            self.doji_body_percent = defaults.doji_body_percent;
        }
        if !Self::REJECTION_WICK.contains(&self.rejection_wick_percent) {
            self.rejection_wick_percent = defaults.rejection_wick_percent;
        }
        if !Self::REJECTION_CLOSE.contains(&self.rejection_close_percent) {
            self.rejection_close_percent = defaults.rejection_close_percent;
        }
    }
}

fn matches(
    candle: Candle,
    previous: Option<Candle>,
    shape: CandleShape,
    kind: Pattern,
    rules: Rules,
) -> bool {
    let fraction = |percent| f64::from(percent) / 100.;
    match kind {
        Pattern::Inside => shape.inside,
        Pattern::Outside => shape.outside,
        Pattern::Doji => shape.body_fraction <= fraction(rules.doji_body_percent),
        Pattern::LowerRejection => {
            shape.lower_wick_fraction >= fraction(rules.rejection_wick_percent)
                && shape.close_location >= fraction(rules.rejection_close_percent)
        }
        Pattern::UpperRejection => {
            shape.upper_wick_fraction >= fraction(rules.rejection_wick_percent)
                && shape.close_location <= fraction(100 - rules.rejection_close_percent)
        }
        Pattern::BullishEngulfing => previous.is_some_and(|prior| {
            prior.close < prior.open
                && candle.close > candle.open
                && candle.open <= prior.close
                && candle.close >= prior.open
                && (candle.open < prior.close || candle.close > prior.open)
        }),
        Pattern::BearishEngulfing => previous.is_some_and(|prior| {
            prior.close > prior.open
                && candle.close < candle.open
                && candle.open >= prior.close
                && candle.close <= prior.open
                && (candle.open > prior.close || candle.close < prior.open)
        }),
    }
}

pub fn recent(bars: &[Bar], interval: Interval, filter: Filter, rules: Rules) -> Vec<Match> {
    let first = bars.len().saturating_sub(180);
    bars.iter()
        .copied()
        .enumerate()
        .skip(first)
        .rev()
        .filter(|(_, bar)| bar.closed)
        .flat_map(|(index, bar)| {
            let previous = index
                .checked_sub(1)
                .and_then(|i| bars.get(i))
                .filter(|prev| {
                    prev.closed && bar.time.checked_sub(prev.time) == Some(interval.duration())
                })
                .map(|prev| prev.candle);
            candle_shape(bar.candle, previous)
                .into_iter()
                .flat_map(move |shape| {
                    Pattern::ALL
                        .into_iter()
                        .zip(filter)
                        .filter_map(move |(kind, enabled)| {
                            (enabled && matches(bar.candle, previous, shape, kind, rules))
                                .then_some(Match { bar, kind, shape })
                        })
                })
        })
        .take(60)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_thresholds_apply_to_the_same_closed_candle() {
        let bar = Bar {
            time: 0,
            closed: true,
            candle: Candle {
                open: 167.,
                high: 200.,
                low: 100.,
                close: 180.,
                volume: 1.,
            },
        };
        let enabled = |rules| {
            recent(&[bar], Interval::M1, ALL, rules)
                .into_iter()
                .map(|found| found.kind)
                .collect::<Vec<_>>()
        };
        let defaults = Rules::default();
        assert_eq!(enabled(defaults), [Pattern::LowerRejection]);
        assert_eq!(
            enabled(Rules {
                doji_body_percent: 15,
                ..defaults
            }),
            [Pattern::Doji, Pattern::LowerRejection]
        );
        assert!(
            enabled(Rules {
                rejection_wick_percent: 75,
                ..defaults
            })
            .is_empty()
        );
        assert!(
            enabled(Rules {
                rejection_close_percent: 85,
                ..defaults
            })
            .is_empty()
        );
    }

    #[test]
    fn engulfing_requires_a_contiguous_previous_bar_and_a_closed_signal() {
        let previous = Bar {
            time: 0,
            closed: true,
            candle: Candle {
                open: 104.,
                high: 105.,
                low: 100.,
                close: 101.,
                volume: 1.,
            },
        };
        let current = Bar {
            time: 60_000,
            closed: true,
            candle: Candle {
                open: 100.,
                high: 107.,
                low: 99.,
                close: 106.,
                volume: 1.,
            },
        };
        let mut filter = [false; 7];
        filter[Pattern::BullishEngulfing as usize] = true;
        assert_eq!(
            recent(&[previous, current], Interval::M1, filter, Rules::default()).len(),
            1
        );
        assert!(
            recent(
                &[
                    previous,
                    Bar {
                        closed: false,
                        ..current
                    }
                ],
                Interval::M1,
                filter,
                Rules::default(),
            )
            .is_empty()
        );
        assert!(
            recent(
                &[
                    previous,
                    Bar {
                        time: 120_000,
                        ..current
                    }
                ],
                Interval::M1,
                filter,
                Rules::default(),
            )
            .is_empty()
        );
    }
}
