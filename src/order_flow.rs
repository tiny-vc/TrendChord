//! Executed flow comes from aggressor-classified trades. Resting depth comes
//! from a synchronized order book supplied by the exchange adapter.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "desktop", derive(serde::Serialize, serde::Deserialize))]
pub enum Aggressor {
    Buy,
    Sell,
}

#[derive(Clone, Copy, Debug)]
pub struct Trade {
    pub price_ticks: u64,
    pub quantity: f64,
    pub aggressor: Aggressor,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "desktop", derive(serde::Serialize, serde::Deserialize))]
pub struct ExecutedVolume {
    pub buy: f64,
    pub sell: f64,
}

impl ExecutedVolume {
    pub fn total(self) -> f64 {
        self.buy + self.sell
    }

    pub fn delta(self) -> f64 {
        self.buy - self.sell
    }

    pub fn imbalance(self) -> Option<f64> {
        let total = self.total();
        (total > 0.0).then(|| self.delta() / total)
    }
}

/// One chronological bar or session, using deduplicated trades from one market.
#[derive(Debug)]
pub struct Footprint {
    bucket_ticks: NonZeroU64,
    levels: BTreeMap<u64, ExecutedVolume>,
    totals: ExecutedVolume,
    weighted_ticks: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValueArea {
    pub low_bucket: u64,
    pub high_bucket: u64,
    pub share: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiagonalImbalance {
    pub ratio: f64,
    pub stacked: bool,
}

impl Footprint {
    pub fn new(bucket_ticks: NonZeroU64) -> Self {
        Self {
            bucket_ticks,
            levels: BTreeMap::new(),
            totals: ExecutedVolume::default(),
            weighted_ticks: 0.0,
        }
    }

    pub fn apply(&mut self, trade: Trade) -> bool {
        if trade.price_ticks == 0 || !trade.quantity.is_finite() || trade.quantity <= 0.0 {
            return false;
        }
        let bucket = trade.price_ticks / self.bucket_ticks.get() * self.bucket_ticks.get();
        let level = self.levels.entry(bucket).or_default();
        match trade.aggressor {
            Aggressor::Buy => {
                level.buy += trade.quantity;
                self.totals.buy += trade.quantity;
            }
            Aggressor::Sell => {
                level.sell += trade.quantity;
                self.totals.sell += trade.quantity;
            }
        }
        self.weighted_ticks += trade.price_ticks as f64 * trade.quantity;
        true
    }

    pub fn levels(&self) -> &BTreeMap<u64, ExecutedVolume> {
        &self.levels
    }

    pub fn totals(&self) -> ExecutedVolume {
        self.totals
    }

    /// Compare a buy with the sell one bucket below, or a sell with the buy one
    /// bucket above. The minimum is expressed in price ticks times quantity.
    pub fn diagonal_imbalances(
        &self,
        side: Aggressor,
        ratio: f64,
        minimum_tick_notional: f64,
    ) -> BTreeMap<u64, DiagonalImbalance> {
        let bucket = self.bucket_ticks.get();
        let rows: Vec<_> = self
            .levels
            .iter()
            .filter_map(|(&price, volume)| {
                let (dominant, opposing) = match side {
                    Aggressor::Buy => (
                        volume.buy,
                        self.levels.get(&price.checked_sub(bucket)?)?.sell,
                    ),
                    Aggressor::Sell => (
                        volume.sell,
                        self.levels.get(&price.checked_add(bucket)?)?.buy,
                    ),
                };
                if opposing <= 0.
                    || dominant <= 0.
                    || price as f64 * dominant < minimum_tick_notional
                {
                    return None;
                }
                let multiple = dominant / opposing;
                (multiple.is_finite() && multiple >= ratio).then_some((price, multiple))
            })
            .collect();
        rows.chunk_by(|(low, _), (high, _)| high - low == bucket)
            .flat_map(|run| {
                run.iter().map(move |&(price, ratio)| {
                    (
                        price,
                        DiagonalImbalance {
                            ratio,
                            stacked: run.len() >= 3,
                        },
                    )
                })
            })
            .collect()
    }

    /// Lowest price bucket wins if multiple buckets have the same volume.
    pub fn point_of_control(&self) -> Option<u64> {
        self.levels
            .iter()
            .rev()
            .max_by(|(_, a), (_, b)| a.total().total_cmp(&b.total()))
            .map(|(price, _)| *price)
    }

    /// Trade-weighted price in exchange ticks.
    pub fn vwap_ticks(&self) -> Option<f64> {
        let volume = self.totals.total();
        (volume > 0.0).then(|| self.weighted_ticks / volume)
    }

    /// Start at POC and expand toward the next occupied bucket with more volume.
    /// Empty prices inside the resulting interval remain part of that interval.
    pub fn value_area(&self, target: f64) -> Option<ValueArea> {
        if !(0.0 < target && target <= 1.0) {
            return None;
        }
        let poc = self.point_of_control()?;
        let total = self.totals.total();
        let mut subtotal = self.levels.get(&poc)?.total();
        let (mut low_bucket, mut high_bucket) = (poc, poc);
        let mut lower = self.levels.range(..poc).rev().peekable();
        let mut upper = self
            .levels
            .range((std::ops::Bound::Excluded(poc), std::ops::Bound::Unbounded))
            .peekable();
        while subtotal < total * target {
            let next_low = lower.peek().map(|(_, level)| level.total());
            let next_high = upper.peek().map(|(_, level)| level.total());
            match (next_low, next_high) {
                (None, None) => break,
                (Some(low), high) if high.is_none_or(|high| low >= high) => {
                    let (&price, level) = lower.next()?;
                    low_bucket = price;
                    subtotal += level.total();
                }
                _ => {
                    let (&price, level) = upper.next()?;
                    high_bucket = price;
                    subtotal += level.total();
                }
            }
        }
        Some(ValueArea {
            low_bucket,
            high_bucket,
            share: (subtotal / total).min(1.),
        })
    }
}

/// Pass chronological, nonoverlapping bar totals. Reset by passing a new session slice.
pub fn cumulative_delta(bars: &[ExecutedVolume]) -> Vec<f64> {
    let mut delta = 0.0;
    bars.iter()
        .map(|bar| {
            delta += bar.delta();
            delta
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub price_ticks: u64,
    pub quantity: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DepthMetrics {
    pub spread_ticks: u64,
    pub midpoint_ticks: f64,
    pub microprice_ticks: f64,
    pub depth_imbalance: f64,
}

/// Bids and asks must be ordered best first and contain only live levels.
pub fn depth_metrics(bids: &[Level], asks: &[Level], levels: NonZeroU64) -> Option<DepthMetrics> {
    let bid = bids.first()?;
    let ask = asks.first()?;
    let spread = ask.price_ticks.checked_sub(bid.price_ticks)?;
    if spread == 0 {
        return None;
    }
    let count = usize::try_from(levels.get()).unwrap_or(usize::MAX);
    let sum = |side: &[Level]| -> Option<f64> {
        side.iter().take(count).try_fold(0.0, |total, level| {
            (level.quantity.is_finite() && level.quantity > 0.0).then_some(total + level.quantity)
        })
    };
    let bids = sum(bids)?;
    let asks = sum(asks)?;
    Some(DepthMetrics {
        spread_ticks: spread,
        midpoint_ticks: bid.price_ticks as f64 + spread as f64 / 2.0,
        microprice_ticks: bid.price_ticks as f64
            + spread as f64 * bid.quantity / (bid.quantity + ask.quantity),
        depth_imbalance: (bids - asks) / (bids + asks),
    })
}
