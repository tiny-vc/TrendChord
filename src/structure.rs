use crate::indicators::Candle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    High,
    Low,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    First,
    Higher,
    Lower,
    Equal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swing {
    pub side: Side,
    pub bar: usize,
    pub confirmed_at: usize,
    pub price: f64,
    pub comparison: Comparison,
}

/// Compute confirmed pivots from closed candles only.
/// Strict comparisons leave equal-price plateaus unmarked.
pub fn swings(closed: &[Candle], left: usize, right: usize) -> Vec<Swing> {
    let Some(width) = left.checked_add(right).and_then(|n| n.checked_add(1)) else {
        return Vec::new();
    };
    if left == 0 || right == 0 {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut previous = [None, None];
    for (start, window) in closed.windows(width).enumerate() {
        let center = window[left];
        let neighbors = || window[..left].iter().chain(&window[left + 1..]);
        for (index, side, price, is_pivot) in [
            (
                0,
                Side::High,
                center.high,
                neighbors().all(|c| center.high > c.high),
            ),
            (
                1,
                Side::Low,
                center.low,
                neighbors().all(|c| center.low < c.low),
            ),
        ] {
            if !is_pivot {
                continue;
            }
            let comparison = match previous[index] {
                None => Comparison::First,
                Some(last) if price > last => Comparison::Higher,
                Some(last) if price < last => Comparison::Lower,
                Some(_) => Comparison::Equal,
            };
            result.push(Swing {
                side,
                bar: start + left,
                confirmed_at: start + width - 1,
                price,
                comparison,
            });
            previous[index] = Some(price);
        }
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CandleShape {
    pub body_fraction: f64,
    pub upper_wick_fraction: f64,
    pub lower_wick_fraction: f64,
    pub close_location: f64,
    pub inside: bool,
    pub outside: bool,
}

pub fn candle_shape(candle: Candle, previous: Option<Candle>) -> Option<CandleShape> {
    let span = candle.high - candle.low;
    if span <= 0.0 {
        return None;
    }
    Some(CandleShape {
        body_fraction: (candle.close - candle.open).abs() / span,
        upper_wick_fraction: (candle.high - candle.open.max(candle.close)) / span,
        lower_wick_fraction: (candle.open.min(candle.close) - candle.low) / span,
        close_location: (candle.close - candle.low) / span,
        inside: previous.is_some_and(|p| candle.high < p.high && candle.low > p.low),
        outside: previous.is_some_and(|p| candle.high > p.high && candle.low < p.low),
    })
}
