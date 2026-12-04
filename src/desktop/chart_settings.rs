use super::{anchored_vwap::Anchor, market_data::Interval};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartType {
    Candles,
    Ohlc,
    Line,
    Area,
}

impl ChartType {
    pub const ALL: [Self; 4] = [Self::Candles, Self::Ohlc, Self::Line, Self::Area];

    pub fn label(self) -> &'static str {
        match self {
            Self::Candles => tr!("蜡烛图", "Candlesticks"),
            Self::Ohlc => tr!("开高低收柱", "OHLC bars"),
            Self::Line => tr!("收盘折线", "Close line"),
            Self::Area => tr!("收盘面积图", "Closing price area"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    Sma,
    Ema,
    Bollinger,
    Donchian,
    Vwap,
}

impl Overlay {
    pub const ALL: [Self; 5] = [
        Self::Sma,
        Self::Ema,
        Self::Bollinger,
        Self::Donchian,
        Self::Vwap,
    ];
    pub fn color(self) -> u32 {
        match self {
            Self::Sma => super::theme::SMA_COLOR,
            Self::Ema => 0xf596bb,
            Self::Bollinger => super::VIOLET,
            Self::Donchian => super::ICE,
            Self::Vwap => 0x98f2ad,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Study {
    Off,
    Rsi,
    Atr,
    Macd,
    Volume,
    RelativeVolume,
}

impl Study {
    pub const ALL: [Self; 5] = [
        Self::Off,
        Self::Rsi,
        Self::Atr,
        Self::Macd,
        Self::RelativeVolume,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => tr!("无技术副图", "No study"),
            Self::Rsi => "RSI 14",
            Self::Atr => "ATR 14",
            Self::Macd => "MACD",
            Self::Volume => tr!("成交量", "Volume"),
            Self::RelativeVolume => tr!("相对成交量 20", "Relative volume 20"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MacdPreset {
    #[default]
    Fast,
    Standard,
    Slow,
}

impl MacdPreset {
    pub const ALL: [Self; 3] = [Self::Fast, Self::Standard, Self::Slow];

    pub fn periods(self) -> (usize, usize, usize) {
        match self {
            Self::Fast => (6, 13, 5),
            Self::Standard => (12, 26, 9),
            Self::Slow => (19, 39, 9),
        }
    }

    pub fn label(self) -> String {
        let (fast, slow, signal) = self.periods();
        format!("{fast}/{slow}/{signal}")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RsiBand {
    Wide,
    #[default]
    Standard,
    Narrow,
}

impl RsiBand {
    pub const ALL: [Self; 3] = [Self::Wide, Self::Standard, Self::Narrow];

    pub fn bounds(self) -> (u8, u8) {
        match self {
            Self::Wide => (20, 80),
            Self::Standard => (30, 70),
            Self::Narrow => (40, 60),
        }
    }

    pub fn label(self) -> String {
        let (lower, upper) = self.bounds();
        format!("{lower}/{upper}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChartSettings {
    pub kind: ChartType,
    pub interval: Interval,
    pub crosshair: bool,
    pub live_candle: bool,
    pub best_quotes: bool,
    pub show_details: bool,
    pub candle_patterns: bool,
    pub link_crosshair: bool,
    pub overlays: [bool; Overlay::ALL.len()],
    pub trade_vwap: bool,
    pub vwap_anchor: Option<Anchor>,
    pub study: Study,
    pub volume: bool,
    pub sma_period: usize,
    pub ema_period: usize,
    pub bollinger_period: usize,
    pub bollinger_deviation_tenths: u8,
    pub channel_fill: bool,
    pub channel_midline: bool,
    pub macd_preset: MacdPreset,
    pub donchian_period: usize,
    pub atr_period: usize,
    pub rsi_period: usize,
    pub rsi_band: RsiBand,
    pub relative_volume_period: usize,
    pub auto_scale: bool,
    pub market_range: Option<PriceRange>,
    pub grid: bool,
    pub basis_line: bool,
    pub zones: bool,
    pub auto_channel: bool,
    pub manual_drawings: bool,
    pub higher_zones: bool,
    pub profile_levels: bool,
    pub events: bool,
    pub swings: bool,
    pub regime: bool,
    pub bars: Option<usize>,
}

impl Default for ChartSettings {
    fn default() -> Self {
        Self {
            kind: ChartType::Candles,
            interval: Interval::M5,
            crosshair: true,
            live_candle: true,
            best_quotes: true,
            show_details: false,
            candle_patterns: false,
            link_crosshair: true,
            overlays: [false; Overlay::ALL.len()],
            trade_vwap: false,
            vwap_anchor: None,
            study: Study::Off,
            volume: false,
            sma_period: 10,
            ema_period: 10,
            bollinger_period: 14,
            bollinger_deviation_tenths: 20,
            channel_fill: true,
            channel_midline: true,
            macd_preset: MacdPreset::default(),
            donchian_period: 10,
            atr_period: 14,
            rsi_period: 14,
            rsi_band: RsiBand::default(),
            relative_volume_period: 20,
            auto_scale: true,
            market_range: None,
            grid: true,
            basis_line: false,
            zones: true,
            auto_channel: false,
            manual_drawings: true,
            higher_zones: false,
            profile_levels: false,
            events: true,
            swings: false,
            regime: true,
            bars: None,
        }
    }
}

impl ChartSettings {
    pub const BOLLINGER_DEVIATIONS: [u8; 4] = [15, 20, 25, 30];

    pub fn normalize_indicators(&mut self) {
        if self.study == Study::Volume {
            self.study = Study::Off;
            self.volume = true;
        }
        for period in [
            &mut self.sma_period,
            &mut self.ema_period,
            &mut self.bollinger_period,
            &mut self.donchian_period,
            &mut self.atr_period,
            &mut self.rsi_period,
            &mut self.relative_volume_period,
        ] {
            *period = (*period).clamp(2, 120);
        }
        if !Self::BOLLINGER_DEVIATIONS.contains(&self.bollinger_deviation_tenths) {
            self.bollinger_deviation_tenths = Self::default().bollinger_deviation_tenths;
        }
    }

    pub fn deviation_label(tenths: u8) -> String {
        format!("{}σ", f64::from(tenths) / 10.)
    }

    pub fn overlay_label(self, overlay: Overlay) -> String {
        match overlay {
            Overlay::Sma => format!("SMA {}", self.sma_period),
            Overlay::Ema => format!("EMA {}", self.ema_period),
            Overlay::Bollinger => tr_format!(
                "布林带 {} · {}",
                "Bollinger {} · {}",
                self.bollinger_period,
                Self::deviation_label(self.bollinger_deviation_tenths)
            ),
            Overlay::Donchian => {
                tr_format!("唐奇安通道 {}", "Donchian channel {}", self.donchian_period)
            }
            Overlay::Vwap => tr!("K 线 VWAP · UTC 日内", "Candle VWAP · UTC session").into(),
        }
    }

    pub fn study_label(self) -> String {
        match self.study {
            Study::Atr => format!("ATR {}", self.atr_period),
            Study::Rsi => format!("RSI {}", self.rsi_period),
            Study::Macd => format!("MACD {}", self.macd_preset.label()),
            Study::RelativeVolume => tr_format!(
                "相对成交量 {}",
                "Relative volume {}",
                self.relative_volume_period
            ),
            study => study.label().into(),
        }
    }
}

pub fn default_charts() -> [ChartSettings; 2] {
    [
        ChartSettings::default(),
        ChartSettings {
            interval: Interval::H1,
            ..ChartSettings::default()
        },
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceRange {
    pub min: f32,
    pub max: f32,
}

impl PriceRange {
    pub fn padded(min: f32, max: f32) -> Self {
        let margin = ((max - min) * 0.08)
            .max(max.abs().max(min.abs()) * 1e-6)
            .max(1e-9);
        Self {
            min: min - margin,
            max: max + margin,
        }
    }

    pub fn ticks(self, available_height: f32) -> Vec<f32> {
        let target = (available_height / 53.).clamp(2., 10.);
        let raw = f64::from(((self.max - self.min) / target).max(1e-9));
        let base = 10_f64.powf(raw.log10().floor());
        let step = [1., 2., 2.5, 5., 10.]
            .into_iter()
            .map(|factor| factor * base)
            .find(|step| *step >= raw)
            .unwrap_or(10. * base);
        let first = (f64::from(self.min) / step).ceil();
        let last = (f64::from(self.max) / step).floor();
        (0..=((last - first) as usize).min(12))
            .map(|i| ((first + i as f64) * step) as f32)
            .filter(|value| (*value >= self.min) && (*value <= self.max))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_volume_setting_migrates_to_independent_volume() {
        let mut chart: ChartSettings = serde_json::from_str(r#"{"study":"volume"}"#).unwrap();
        chart.normalize_indicators();
        assert!(chart.volume);
        assert_eq!(chart.study, Study::Off);
        assert_eq!(chart.sma_period, 10);
    }

    #[test]
    fn range_handles_flat_prices_and_ticks_stay_inside() {
        for (min, max) in [(67_200., 67_200.), (66_099., 67_815.), (0., 0.)] {
            let range = PriceRange::padded(min, max);
            assert!(range.min < min && range.max > max);
            let ticks = range.ticks(320.);
            assert!(!ticks.is_empty());
            assert!(ticks.windows(2).all(|pair| pair[0] < pair[1]));
            assert!(
                ticks
                    .iter()
                    .all(|tick| (range.min..=range.max).contains(tick))
            );
        }
    }

    #[test]
    fn sub_cent_price_range_uses_sub_cent_grid_spacing() {
        let range = PriceRange::padded(0.00000611, 0.00000635);
        assert!(range.min > 0. && range.max < 0.000007);
        assert!(range.ticks(320.).len() >= 2);
    }

    #[test]
    fn a_short_panel_has_fewer_ticks() {
        let range = PriceRange::padded(66_320., 67_590.);
        assert!(range.ticks(120.).len() < range.ticks(650.).len());
    }
}
