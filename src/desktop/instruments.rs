use serde::{Deserialize, Serialize};

use super::market_data::{Bar, Interval};

// The desktop carries instrument keys by value across windows and feed messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Pair([u8; 32]);

impl Default for Pair {
    fn default() -> Self {
        Self::BTC
    }
}

impl Pair {
    pub const BTC: Self = Self::from_ascii(b"BTCUSDT");
    pub const ETH: Self = Self::from_ascii(b"ETHUSDT");
    pub const SOL: Self = Self::from_ascii(b"SOLUSDT");
    pub const BNB: Self = Self::from_ascii(b"BNBUSDT");
    pub const DEFAULTS: [Self; 4] = [Self::BTC, Self::ETH, Self::SOL, Self::BNB];

    const fn from_ascii(symbol: &[u8]) -> Self {
        let mut bytes = [0; 32];
        let mut i = 0;
        while i < symbol.len() {
            bytes[i] = symbol[i];
            i += 1;
        }
        Self(bytes)
    }

    pub fn from_symbol(symbol: &str) -> Option<Self> {
        let base = symbol.strip_suffix("USDT")?;
        if base.is_empty() || symbol.len() > 32 || !base.chars().all(char::is_alphanumeric) {
            return None;
        }
        Some(Self::from_ascii(symbol.as_bytes()))
    }

    pub fn symbol(&self) -> &str {
        let len = self
            .0
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(self.0.len());
        std::str::from_utf8(&self.0[..len]).expect("validated symbol")
    }

    pub fn base(&self) -> &str {
        self.symbol().strip_suffix("USDT").expect("USDT symbol")
    }

    pub fn label(&self) -> String {
        format!("{}/USDT", self.base())
    }

    pub fn footprint_ticks(self, preset: u64, price: Option<f64>) -> u64 {
        let unit = match self {
            Self::BTC => PRICE_SCALE,
            Self::ETH => PRICE_SCALE / 10,
            Self::SOL | Self::BNB => PRICE_SCALE / 100,
            _ => price.map_or(PRICE_SCALE / 100, |price| {
                let order = price.log10().floor() as i32 - 4;
                (PRICE_SCALE as f64 * 10_f64.powi(order)).max(1.) as u64
            }),
        };
        preset * unit
    }

    pub fn fallback_decimals(self) -> usize {
        if Self::DEFAULTS.contains(&self) { 2 } else { 8 }
    }
}

impl TryFrom<String> for Pair {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "btc" => Ok(Self::BTC),
            "eth" => Ok(Self::ETH),
            "sol" => Ok(Self::SOL),
            "bnb" => Ok(Self::BNB),
            _ => Self::from_symbol(&value).ok_or("invalid USDT trading symbol"),
        }
    }
}

impl From<Pair> for String {
    fn from(pair: Pair) -> Self {
        match pair {
            Pair::BTC | Pair::ETH | Pair::SOL | Pair::BNB => pair.base().to_ascii_lowercase(),
            _ => pair.symbol().to_owned(),
        }
    }
}

pub const PRICE_SCALE: u64 = 100_000_000;

pub fn tick_label(ticks: u64) -> String {
    let fraction = format!("{:08}", ticks % PRICE_SCALE);
    let digits = fraction.trim_end_matches('0');
    if digits.is_empty() {
        (ticks / PRICE_SCALE).to_string()
    } else {
        format!("{}.{digits}", ticks / PRICE_SCALE)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketKind {
    #[default]
    Spot,
    Perpetual,
}

impl MarketKind {
    pub const ALL: [Self; 2] = [Self::Spot, Self::Perpetual];

    pub fn label(self) -> &'static str {
        match self {
            Self::Spot => tr!("现货", "Spot"),
            Self::Perpetual => tr!("USDT 永续", "USDT perpetual"),
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Spot => tr!("现货", "Spot"),
            Self::Perpetual => tr!("永续", "Perpetual"),
        }
    }

    pub fn rest(self, path: &str) -> String {
        let base = match self {
            Self::Spot => "https://data-api.binance.vision/api/v3",
            Self::Perpetual => "https://fapi.binance.com/fapi/v1",
        };
        format!("{base}/{path}")
    }

    pub fn combined(self, streams: &str) -> String {
        format!("{}/stream?streams={streams}", self.websocket(false))
    }

    fn websocket(self, depth: bool) -> &'static str {
        match (self, depth) {
            (Self::Spot, _) => "wss://data-stream.binance.vision",
            (Self::Perpetual, false) => "wss://fstream.binance.com/market",
            (Self::Perpetual, true) => "wss://fstream.binance.com/public",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Instrument {
    pub kind: MarketKind,
    pub pair: Pair,
}

impl Instrument {
    pub fn label(self) -> String {
        format!("{} {}", self.pair.label(), self.kind.short_label())
    }

    pub fn stream(self, channel: &str) -> String {
        let base = self
            .kind
            .websocket(channel.starts_with("depth") || channel == "bookTicker");
        let symbol = self.pair.symbol().to_ascii_lowercase();
        let symbol = encode_symbol(&symbol);
        format!("{base}/ws/{symbol}@{channel}")
    }
}

pub fn encode_symbol(symbol: &str) -> String {
    let mut encoded = String::with_capacity(symbol.len());
    for byte in symbol.bytes() {
        if byte.is_ascii_alphanumeric() {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(encoded, "%{byte:02X}").expect("writing to String");
        }
    }
    encoded
}

pub const DAY_MS: u64 = 86_400_000;

#[derive(Clone, Copy, Debug)]
pub struct Quote {
    pub last: f64,
    pub rolling_open: f64,
    pub time: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeBasis {
    #[default]
    Rolling,
    UtcOpen,
    PreviousClose,
}

impl ChangeBasis {
    pub const ALL: [Self; 3] = [Self::Rolling, Self::UtcOpen, Self::PreviousClose];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rolling => tr!("滚动 24 小时", "Rolling 24 hours"),
            Self::UtcOpen => tr!("UTC 今日开盘", "Today’s UTC open"),
            Self::PreviousClose => tr!("上一根已收盘", "Previous candle close"),
        }
    }

    pub fn short_label(self, period: Interval) -> String {
        match self {
            Self::Rolling => "24h".into(),
            Self::UtcOpen => tr!("UTC 日开", "UTC open").into(),
            Self::PreviousClose => tr_format!("前收 {}", "Prev close {}", period.name()),
        }
    }

    pub fn reference(
        self,
        quote: Option<Quote>,
        daily_open: Option<(u64, f64)>,
        bars: &[Bar],
    ) -> Option<(f64, f64)> {
        if self == Self::Rolling {
            return quote.map(|quote| (quote.last, quote.rolling_open));
        }
        let latest = bars.last();
        let last = quote
            .filter(|quote| latest.is_none_or(|bar| quote.time >= bar.time))
            .map(|quote| quote.last)
            .or_else(|| latest.map(|bar| bar.candle.close))?;
        let baseline = match self {
            Self::Rolling => unreachable!(),
            Self::UtcOpen => {
                let (open_time, open) = daily_open?;
                let sample_time = latest
                    .map_or(0, |bar| bar.time)
                    .max(quote.map_or(0, |quote| quote.time));
                (sample_time / DAY_MS * DAY_MS == open_time).then_some(open)?
            }
            Self::PreviousClose => bars.iter().rfind(|bar| bar.closed)?.candle.close,
        };
        Some((last, baseline))
    }
}

pub fn change_percent((last, baseline): (f64, f64)) -> f64 {
    (last / baseline - 1.) * 100.
}

pub fn change_label(value: f64) -> String {
    let rounded = (value * 100.).round() / 100.;
    if rounded == 0. {
        "0.00%".into()
    } else {
        format!("{rounded:+.2}%")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use price_action::indicators::Candle;

    #[test]
    fn bases_distinguish_rolling_open_daily_open_and_closed_bar() {
        let bar = |time, close, closed| Bar {
            time,
            candle: Candle {
                open: close,
                high: close,
                low: close,
                close,
                volume: 1.,
            },
            closed,
        };
        let bars = [bar(DAY_MS, 108., true), bar(DAY_MS + 60_000, 111., false)];
        let quote = Some(Quote {
            last: 112.,
            rolling_open: 120.,
            time: DAY_MS + 66_000,
        });
        assert_eq!(
            ChangeBasis::Rolling.reference(quote, None, &bars),
            Some((112., 120.))
        );
        assert_eq!(
            ChangeBasis::UtcOpen.reference(quote, Some((DAY_MS, 106.)), &bars),
            Some((112., 106.))
        );
        assert_eq!(
            ChangeBasis::UtcOpen.reference(quote, Some((0, 106.)), &bars),
            None
        );
        assert_eq!(
            ChangeBasis::PreviousClose.reference(quote, None, &bars),
            Some((112., 108.))
        );
        assert_eq!(change_label(-0.001), "0.00%");
    }
}
