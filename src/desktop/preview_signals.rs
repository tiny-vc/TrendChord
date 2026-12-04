use std::time::Instant;

use price_action::{indicators::Candle, order_flow::Aggressor};

use super::{
    PreviewStep,
    flow_signals::SignalKind,
    instruments::{Instrument, MarketKind, Pair},
    live_structure::Sensitivity,
    market_data::{Bar, Interval},
    trade_feed::Tape,
};

pub(super) const INSTRUMENT: Instrument = Instrument {
    kind: MarketKind::Spot,
    pair: Pair::BTC,
};
pub(super) const INTERVAL: Interval = Interval::M1;
pub(super) const SENSITIVITY: Sensitivity = Sensitivity::Sensitive;
pub(super) const LEAD: u8 = 3;
const BASELINE_LAST: usize = 14;

const DIVERGENCE: [f64; 25] = [
    67230., 67185., 67215., 67250., 67205., 67200., 67187., 67230., 67190., 67145., 67185., 67130.,
    66900., 67020., 66970., 66940., 66780., 66830., 66875., 66940., 66990., 66965., 67015., 67050.,
    67072.,
];
const ABSORPTION: [f64; 25] = [
    67230., 67245., 67217., 67275., 67205., 67200., 67187., 67230., 67190., 67185., 67180., 67130.,
    66900., 67050., 67042., 67037., 66912., 66911., 67040., 67082., 67049., 67105., 67094., 67135.,
    67172.,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scenario {
    Divergence,
    Absorption,
}

pub(super) struct Frame {
    pub bars: Vec<Bar>,
    pub tape: Tape,
}

impl Scenario {
    pub fn kind(self) -> SignalKind {
        match self {
            Self::Divergence => SignalKind::BullishDivergence,
            Self::Absorption => SignalKind::BidAbsorption,
        }
    }

    pub fn frame(self, step: PreviewStep, now: Instant) -> Frame {
        let tick = match step {
            PreviewStep::Before(tick) => tick,
            PreviewStep::Trigger => LEAD,
            PreviewStep::After(tick) => LEAD + tick,
        };
        let last = BASELINE_LAST + usize::from(tick);
        let lows = match self {
            Self::Divergence => DIVERGENCE,
            Self::Absorption => ABSORPTION,
        };
        let mut bars = Vec::new();
        let mut trades = Vec::new();
        for (index, low) in lows.into_iter().enumerate().take(last + 2) {
            let time = 43_200_000 + index as u64 * INTERVAL.duration();
            let closed = index <= last;
            let offset = [118., 152., 104., 137., 169.][index % 5];
            let open = if closed { low + offset } else { low + 74. };
            let close = if closed { low + 143. } else { low + 112. };
            let high = open.max(close) + if closed { 32. } else { 6. };
            let low = if closed { low } else { low + 64. };
            let (first, second) = match (self, index) {
                (Self::Divergence, 13..=16) => (
                    (low, 0.024, Aggressor::Sell),
                    (close, 0.165, Aggressor::Buy),
                ),
                (Self::Absorption, 16 | 17) => (
                    (low, 0.062, Aggressor::Sell),
                    (low + 22., 0.008, Aggressor::Buy),
                ),
                _ => (
                    (low, 0.012, Aggressor::Sell),
                    (close, 0.009, Aggressor::Buy),
                ),
            };
            trades.push((time, first.0, first.1, first.2));
            trades.push((time + 8_000, second.0, second.1, second.2));
            bars.push(Bar {
                time,
                closed,
                candle: Candle {
                    open,
                    high,
                    low,
                    close,
                    volume: first.1 + second.1,
                },
            });
        }
        Frame {
            bars,
            tape: Tape::from_preview_trades(trades, now),
        }
    }
}
