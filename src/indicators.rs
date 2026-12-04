//! These calculations consume OHLCV in chronological order.
//! The caller chooses whether to include a provisional candle.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candle {
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

pub type Series = Vec<Option<f64>>;

pub fn sma(values: &[f64], period: usize) -> Series {
    let mut result = vec![None; values.len()];
    if period == 0 {
        return result;
    }
    let mut sum = 0.0;
    for (i, value) in values.iter().enumerate() {
        sum += value;
        if i >= period {
            sum -= values[i - period];
        }
        if i + 1 >= period {
            result[i] = Some(sum / period as f64);
        }
    }
    result
}

fn smooth(values: &[f64], period: usize, alpha: f64) -> Series {
    let mut result = vec![None; values.len()];
    if period == 0 || period > values.len() {
        return result;
    }
    let mut average = values[..period].iter().sum::<f64>() / period as f64;
    result[period - 1] = Some(average);
    for i in period..values.len() {
        average += alpha * (values[i] - average);
        result[i] = Some(average);
    }
    result
}

pub fn ema(values: &[f64], period: usize) -> Series {
    smooth(values, period, 2.0 / (period as f64 + 1.0))
}

pub fn rsi(closes: &[f64], period: usize) -> Series {
    let (gains, losses): (Vec<_>, Vec<_>) = closes
        .windows(2)
        .map(|pair| {
            let change = pair[1] - pair[0];
            (change.max(0.0), (-change).max(0.0))
        })
        .unzip();
    let alpha = 1.0 / period as f64;
    std::iter::once(None)
        .chain(
            smooth(&gains, period, alpha)
                .into_iter()
                .zip(smooth(&losses, period, alpha))
                .map(|(gain, loss)| {
                    let (gain, loss) = (gain?, loss?);
                    Some(if gain + loss == 0.0 {
                        50.0
                    } else {
                        100.0 * gain / (gain + loss)
                    })
                }),
        )
        .take(closes.len())
        .collect()
}

pub fn atr(candles: &[Candle], period: usize) -> Series {
    let ranges: Vec<_> = candles
        .iter()
        .enumerate()
        .map(|(i, candle)| {
            let previous = i.checked_sub(1).map_or(candle.close, |j| candles[j].close);
            (candle.high - candle.low)
                .max((candle.high - previous).abs())
                .max((candle.low - previous).abs())
        })
        .collect();
    smooth(&ranges, period, 1.0 / period as f64)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bands {
    pub lower: f64,
    pub middle: f64,
    pub upper: f64,
}

pub fn bollinger(values: &[f64], period: usize, deviations: f64) -> Vec<Option<Bands>> {
    sma(values, period)
        .into_iter()
        .enumerate()
        .map(|(i, middle)| {
            let middle = middle?;
            let variance = values[i + 1 - period..=i]
                .iter()
                .map(|value| (value - middle).powi(2))
                .sum::<f64>()
                / period as f64;
            let width = variance.sqrt() * deviations;
            Some(Bands {
                lower: middle - width,
                middle,
                upper: middle + width,
            })
        })
        .collect()
}

pub fn donchian(candles: &[Candle], period: usize) -> Vec<Option<Bands>> {
    let mut result = vec![None; candles.len()];
    if period == 0 {
        return result;
    }
    for (i, window) in candles.windows(period).enumerate() {
        let upper = window
            .iter()
            .map(|c| c.high)
            .fold(f64::NEG_INFINITY, f64::max);
        let lower = window.iter().map(|c| c.low).fold(f64::INFINITY, f64::min);
        result[i + period - 1] = Some(Bands {
            lower,
            middle: (upper + lower) / 2.0,
            upper,
        });
    }
    result
}

#[derive(Debug)]
pub struct Macd {
    pub line: Series,
    pub signal: Series,
    pub histogram: Series,
}

pub fn macd(values: &[f64], fast: usize, slow: usize, signal_period: usize) -> Macd {
    let line: Series = ema(values, fast)
        .into_iter()
        .zip(ema(values, slow))
        .map(|(fast, slow)| Some(fast? - slow?))
        .collect();
    let start = line.iter().position(Option::is_some).unwrap_or(line.len());
    let available: Vec<_> = line[start..].iter().filter_map(|value| *value).collect();
    let mut signal = vec![None; start];
    signal.extend(ema(&available, signal_period));
    let histogram = line
        .iter()
        .zip(&signal)
        .map(|(line, signal)| Some((*line)? - (*signal)?))
        .collect();
    Macd {
        line,
        signal,
        histogram,
    }
}

/// Start a new slice at the session boundary. Uses HLC3 as the bar price proxy.
pub fn bar_vwap(candles: &[Candle]) -> Series {
    let mut weighted = 0.0;
    let mut volume = 0.0;
    candles
        .iter()
        .map(|c| {
            weighted += (c.high + c.low + c.close) / 3.0 * c.volume;
            volume += c.volume;
            (volume > 0.0).then(|| weighted / volume)
        })
        .collect()
}

/// Compares each bar to the mean volume of the preceding bars.
pub fn relative_volume(candles: &[Candle], period: usize) -> Series {
    let volumes: Vec<_> = candles.iter().map(|c| c.volume).collect();
    let averages = sma(&volumes, period);
    volumes
        .iter()
        .enumerate()
        .map(|(i, volume)| {
            let average = averages[i.checked_sub(1)?]?;
            (average > 0.0).then(|| volume / average)
        })
        .collect()
}
