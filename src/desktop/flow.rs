use super::instruments::{DAY_MS, PRICE_SCALE, Pair, tick_label};
use super::market_data::Interval;
use super::theme::rgb;
use super::time_link::{Link, Span};
use super::{
    bubbles, display_clock,
    trade_feed::{DeltaOffsets, Print, Tape, TradeDelta, price_ticks},
    volume_profile::{self, ProfileSpan},
    zone_label,
};
use super::{
    feed_ui::{self, Stage},
    trade_feed::TradeState,
};
use std::collections::BTreeSet;
#[cfg(test)]
use std::num::NonZeroU64;
use std::{sync::Arc, time::Instant};

use gpui::{
    App, Bounds, Context, Div, Pixels, Point, Window, canvas, div, linear_color_stop,
    linear_gradient, point, prelude::*, px, size,
};
#[cfg(test)]
use price_action::order_flow::Trade;
use price_action::order_flow::{Aggressor, Footprint};

use super::chart_view::TimeRail;
use super::{
    DOWN, EDGE, ICE, INK, Icon, MUTED, Motion, PANEL, TEXT, Terminal, UP, axis_label,
    chart_event_label, fit_axis_label, rect, shape_label, stroke,
    theme::{CVD_COLOR, POC_COLOR},
    tint,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowView {
    #[default]
    Footprint,
    Delta,
    Bubbles,
    Profile,
}

impl FlowView {
    pub const ALL: [Self; 4] = [Self::Footprint, Self::Delta, Self::Bubbles, Self::Profile];

    pub fn label(self) -> &'static str {
        match self {
            Self::Footprint => tr!("成交足迹图", "Footprint"),
            Self::Delta => tr!("成交量差", "Volume delta"),
            Self::Bubbles => tr!("成交气泡", "Trade bubbles"),
            Self::Profile => tr!("成交量分布", "Volume profile"),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Footprint => Icon::Footprint,
            Self::Delta => Icon::Delta,
            Self::Bubbles => Icon::Bubbles,
            Self::Profile => Icon::VolumeProfile,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FlowSettings {
    pub view: FlowView,
    pub bucket: u64,
    pub bubble_min: f64,
    pub bubble_notional: Option<u32>,
    pub bubble_seconds: u64,
    pub interval: Interval,
    #[serde(alias = "cvd_visible", deserialize_with = "deserialize_cvd_origin")]
    pub cvd_origin: CvdOrigin,
    pub delta_unit: DeltaUnit,
    pub delta_display: DeltaDisplay,
    pub profile_bucket: Option<u64>,
    pub imbalance_ratio: u32,
    pub imbalance_notional: u32,
    pub profile_span: ProfileSpan,
    pub profile_value_area: u8,
    pub diagonal_imbalance: bool,
    pub link_crosshair: bool,
}

impl Default for FlowSettings {
    fn default() -> Self {
        Self {
            view: FlowView::Footprint,
            bucket: 25,
            bubble_min: 0.05,
            bubble_notional: None,
            bubble_seconds: 120,
            interval: Interval::M5,
            cvd_origin: CvdOrigin::default(),
            delta_unit: DeltaUnit::default(),
            delta_display: DeltaDisplay::default(),
            profile_bucket: None,
            imbalance_ratio: 3,
            imbalance_notional: 1000,
            profile_span: ProfileSpan::default(),
            profile_value_area: Self::DEFAULT_VALUE_AREA,
            diagonal_imbalance: true,
            link_crosshair: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeltaUnit {
    #[default]
    Base,
    Quote,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CvdOrigin {
    #[default]
    Observation,
    Visible,
    UtcDay,
}

impl CvdOrigin {
    pub const ALL: [Self; 3] = [Self::Observation, Self::Visible, Self::UtcDay];

    pub fn label(self) -> &'static str {
        match self {
            Self::Observation => tr!("从观测开始", "From observation start"),
            Self::Visible => tr!("从可见区间开始", "From visible range"),
            Self::UtcDay => tr!("按 UTC 自然日", "By UTC day"),
        }
    }
}

fn deserialize_cvd_origin<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<CvdOrigin, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum SavedOrigin {
        Origin(CvdOrigin),
        Legacy(bool),
    }
    use serde::Deserialize as _;
    Ok(match SavedOrigin::deserialize(deserializer)? {
        SavedOrigin::Origin(origin) => origin,
        SavedOrigin::Legacy(true) => CvdOrigin::Visible,
        SavedOrigin::Legacy(false) => CvdOrigin::Observation,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeltaDisplay {
    #[default]
    Both,
    Bars,
    Cumulative,
}

impl DeltaDisplay {
    pub const ALL: [Self; 3] = [Self::Both, Self::Bars, Self::Cumulative];

    pub fn label(self) -> &'static str {
        match self {
            Self::Both => tr!("双图", "Both"),
            Self::Bars => tr!("仅量差", "Delta only"),
            Self::Cumulative => tr!("仅 CVD", "CVD only"),
        }
    }

    pub fn shows_cvd(self) -> bool {
        self != Self::Bars
    }

    fn bar_height(self, plot_height: f32) -> f32 {
        match self {
            Self::Both => (plot_height * 0.55).floor(),
            Self::Bars => plot_height,
            Self::Cumulative => 0.,
        }
    }

    fn readout(self, delta: &str, cvd: &str, unit: &str, compact: bool) -> String {
        let delta_label = if compact {
            "Δ"
        } else {
            tr!("量差", "Delta")
        };
        let cvd_label = if compact {
            "CVD"
        } else {
            tr!("累计量差", "Cumulative delta")
        };
        match self {
            Self::Both => format!("{delta_label} {delta}  {cvd_label} {cvd} {unit}"),
            Self::Bars => format!("{delta_label} {delta} {unit}"),
            Self::Cumulative => format!("{cvd_label} {cvd} {unit}"),
        }
    }
}

impl DeltaUnit {
    pub const ALL: [Self; 2] = [Self::Base, Self::Quote];

    pub fn symbol(self, pair: &Pair) -> &str {
        match self {
            Self::Base => pair.base(),
            Self::Quote => "USDT",
        }
    }

    fn value(self, delta: TradeDelta) -> f64 {
        match self {
            Self::Base => delta.quantity,
            Self::Quote => delta.notional,
        }
    }
}

impl FlowSettings {
    pub const INTERVALS: [Interval; 3] = [Interval::M1, Interval::M5, Interval::M15];
    pub const BUBBLE_SECONDS: [u64; 3] = [60, 120, 300];
    pub const NOTIONAL: [u32; 4] = [100, 500, 1000, 5000];
    pub const IMBALANCE_RATIOS: [u32; 3] = [2, 3, 5];
    pub const DEFAULT_VALUE_AREA: u8 = 70;
    pub const VALUE_AREAS: [u8; 4] = [60, Self::DEFAULT_VALUE_AREA, 80, 90];

    pub fn bubble_weight(self, print: Print) -> f64 {
        self.bubble_notional
            .map_or(print.quantity / self.bubble_min, |minimum| {
                print.notional() / f64::from(minimum)
            })
    }

    pub fn accepts_impact(self, print: Print) -> bool {
        self.view != FlowView::Bubbles || self.bubble_weight(print) >= 1.
    }

    pub fn distribution_bucket(self) -> u64 {
        self.profile_bucket.unwrap_or(self.bucket)
    }

    pub fn profile_inputs(self, pair: Pair, last_price: Option<f64>) -> (u64, ProfileSpan, u8) {
        (
            pair.footprint_ticks(self.distribution_bucket(), last_price),
            self.profile_span,
            self.profile_value_area,
        )
    }
}

#[derive(Clone, Copy)]
struct FlowCue {
    index: usize,
    price: u64,
    side: Aggressor,
    quantity: f64,
    notional: f64,
    phase: f32,
}

impl FlowCue {
    fn from_trade(
        print: Print,
        starts: &[u64],
        bucket: u64,
        interval: Interval,
        phase: f32,
    ) -> Option<Self> {
        let index = starts.binary_search(&print.bar_time(interval)).ok()?;
        Some(Self {
            index,
            price: print.footprint_bucket(bucket),
            side: print.side,
            quantity: print.quantity,
            notional: print.notional(),
            phase,
        })
    }

    fn color(self) -> u32 {
        match self.side {
            Aggressor::Buy => UP,
            Aggressor::Sell => DOWN,
        }
    }

    fn label(self) -> &'static str {
        match self.side {
            Aggressor::Buy => tr!("大额主动买入", "Large aggressive buy"),
            Aggressor::Sell => tr!("大额主动卖出", "Large aggressive sell"),
        }
    }

    fn trade_readout(self, value: f64, unit: &str) -> String {
        let side = match self.side {
            Aggressor::Buy => tr!("主动买", "Aggressive buy"),
            Aggressor::Sell => tr!("主动卖", "Aggressive sell"),
        };
        format!("{side} {} {unit}", quantity_readout(value))
    }

    fn fade(self) -> f32 {
        1. - self.phase.powf(1.55)
    }

    fn side_index(self) -> usize {
        usize::from(self.side == Aggressor::Buy)
    }
}

#[cfg(test)]
const TIMES: [&str; 7] = [
    "11:30", "11:35", "11:40", "11:45", "11:50", "11:55", "12:00",
];

// Deterministic trade fixture. Price ticks here are whole USDT and sizes are BTC.
#[cfg(test)]
const TAPE: [[(u64, f64, f64); 5]; TIMES.len()] = [
    [
        (66800, 0.5, 0.9),
        (66900, 1.2, 1.9),
        (67000, 2.8, 2.1),
        (67100, 2.6, 1.7),
        (67200, 0.7, 0.6),
    ],
    [
        (66900, 1.0, 1.8),
        (67000, 1.8, 1.2),
        (67100, 3.8, 1.5),
        (67200, 4.2, 2.6),
        (67265, 1.5, 2.1),
    ],
    [
        (67175, 0.8, 0.7),
        (67200, 5.8, 1.2),
        (67225, 6.4, 1.3),
        (67250, 4.4, 1.3),
        (67300, 3.2, 1.1),
    ],
    [
        (67250, 1.1, 1.6),
        (67350, 2.2, 2.6),
        (67400, 1.1, 1.9),
        (67475, 2.1, 2.3),
        (67570, 0.7, 1.9),
    ],
    [
        (67175, 2.6, 2.5),
        (67225, 3.1, 4.4),
        (67300, 1.4, 3.1),
        (67400, 2.5, 2.6),
        (67525, 1.2, 1.1),
    ],
    [
        (67200, 1.5, 1.7),
        (67275, 1.1, 0.9),
        (67325, 2.9, 1.5),
        (67370, 2.5, 1.8),
        (67425, 1.1, 0.9),
    ],
    [
        (66850, 2.1, 4.7),
        (66925, 1.4, 5.4),
        (67000, 2.3, 4.8),
        (67100, 1.7, 4.8),
        (67225, 1.8, 2.0),
    ],
];

#[cfg(test)]
fn fixture(count: usize, bucket: u64) -> Vec<Footprint> {
    TAPE[..count]
        .iter()
        .map(|bar| {
            let mut footprint =
                Footprint::new(NonZeroU64::new(bucket).expect("positive aggregation step"));
            for &(price_ticks, buy, sell) in bar {
                for (aggressor, quantity) in [(Aggressor::Buy, buy), (Aggressor::Sell, sell)] {
                    footprint.apply(Trade {
                        price_ticks: price_ticks * PRICE_SCALE,
                        quantity,
                        aggressor,
                    });
                }
            }
            footprint
        })
        .collect()
}

pub(super) fn preview_panel(
    settings: FlowSettings,
    tape: &Tape,
    motion: Motion,
    now: Instant,
    profile: &volume_profile::Tracker,
    cx: &mut Context<Terminal>,
) -> Div {
    trade_panel(
        settings,
        tape,
        TradeSource::Demo(now),
        motion,
        FlowDisplay {
            pair: Pair::BTC,
            profile,
            linked: None,
            compact_height: false,
        },
        cx,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TradeSource {
    Live,
    Stale,
    Demo(Instant),
}

pub(super) struct LiveFlow<'a> {
    pub tape: Option<&'a Tape>,
    pub state: TradeState,
    pub pair: Pair,
    pub placeholders: bool,
    pub profile: &'a volume_profile::Tracker,
    pub linked: Option<Link>,
    pub compact_height: bool,
}

pub(super) fn live_panel(
    settings: FlowSettings,
    feed: LiveFlow<'_>,
    motion: Motion,
    cx: &mut Context<Terminal>,
) -> Div {
    let LiveFlow {
        tape,
        state,
        pair,
        placeholders,
        profile,
        linked,
        compact_height,
    } = feed;
    let stage = match state {
        TradeState::Connecting => Stage::Connecting,
        TradeState::Recovering => Stage::Resyncing,
        TradeState::Retrying => Stage::Retrying,
        TradeState::Waiting | TradeState::Live => Stage::Waiting,
    };
    let Some(tape) = tape.filter(|tape| !tape.is_empty()) else {
        let detail = match state {
            TradeState::Connecting => tr!(
                "正在订阅币安聚合成交",
                "Subscribing to Binance aggregate trades"
            ),
            TradeState::Recovering => tr!("正在核对缺失成交编号", "Checking missing trade IDs"),
            TradeState::Retrying => tr!("正在尝试恢复成交订阅", "Reconnecting to trades"),
            TradeState::Waiting | TradeState::Live => tr!(
                "收到首笔聚合成交后出图",
                "Waiting for the first aggregate trade"
            ),
        };
        return feed_ui::empty(stage, state.label(), detail, placeholders);
    };
    let online = state == TradeState::Live;
    let panel = div()
        .size_full()
        .flex()
        .flex_col()
        .when(!online, |panel| {
            panel.child(feed_ui::line(
                stage,
                format!(
                    "{} · {}{}",
                    state.label(),
                    if tape
                        .restored_through
                        .is_some_and(|through| through == tape.newest)
                    {
                        tr!("本地缓存 · ", "Local cache · ")
                    } else {
                        ""
                    },
                    feed_ui::last_observation(tape.newest)
                ),
            ))
        })
        .when(online && tape.reset_after_gap, |panel| {
            panel.child(
                div()
                    .px_3()
                    .py_1()
                    .text_size(px(10.))
                    .text_color(rgb(0xffcb79))
                    .child(tr_format!(
                        "成交缺口 · 从 {} 重新累计",
                        "Trade gap · accumulation restarted at {}",
                        display_clock(tape.since, true)
                    )),
            )
        });
    panel.child(div().flex_1().min_h(px(0.)).child(trade_panel(
        settings,
        tape,
        if online {
            TradeSource::Live
        } else {
            TradeSource::Stale
        },
        motion,
        FlowDisplay {
            pair,
            profile,
            linked,
            compact_height,
        },
        cx,
    )))
}

struct FlowDisplay<'a> {
    pair: Pair,
    profile: &'a volume_profile::Tracker,
    linked: Option<Link>,
    compact_height: bool,
}

fn trade_panel(
    settings: FlowSettings,
    tape: &Tape,
    source: TradeSource,
    motion: Motion,
    display: FlowDisplay<'_>,
    cx: &mut Context<Terminal>,
) -> Div {
    let FlowDisplay {
        pair,
        profile,
        linked,
        compact_height,
    } = display;
    let caption = tr_format!(
        "从 {} {} 开始",
        "From {} {}",
        display_clock(tape.since, true),
        zone_label()
    );
    let now = match source {
        TradeSource::Demo(now) => now,
        _ => Instant::now(),
    };
    let chart_motion = if source == TradeSource::Stale {
        Motion::Off
    } else {
        motion
    };
    if settings.view == FlowView::Bubbles {
        return bubbles::panel(
            tape,
            settings,
            caption,
            pair,
            bubbles::Display {
                motion: chart_motion,
                now,
                linked,
            },
            cx,
        );
    }
    if settings.view == FlowView::Profile {
        return volume_profile::panel(
            profile,
            match source {
                TradeSource::Live => tr!("实时成交", "Live trades"),
                TradeSource::Stale => tr!("上次观测", "Last observed"),
                TradeSource::Demo(_) => tr!("区间成交", "Trades in range"),
            },
            chart_motion,
            now,
            cx,
        );
    }
    let bucket = pair.footprint_ticks(settings.bucket, tape.last_price);
    let aggregate = tape.footprints(bucket, settings.interval);
    let cues = if chart_motion != Motion::Off {
        tape.impacts(0., now)
            .filter(|(hit, _)| settings.accepts_impact(hit.print))
            .filter_map(|(hit, phase)| {
                FlowCue::from_trade(
                    hit.print,
                    &aggregate.times,
                    bucket,
                    settings.interval,
                    phase,
                )
            })
            .take(if motion == Motion::Full { 3 } else { 1 })
            .collect()
    } else {
        Vec::new()
    };
    let period = settings.interval.duration();
    let demo = matches!(source, TradeSource::Demo(_));
    render_flow(
        settings,
        FlowSeries {
            bars: aggregate.bars.clone(),
            cues,
            pair,
            bucket,
            latest_trade: tape.last_price.map(price_ticks),
            times: aggregate.times.clone(),
            observation: Some(Observation {
                since: tape.since,
                retained_from: tape.retained_from(),
                forming: match source {
                    TradeSource::Demo(_) => Some(tape.newest / period * period),
                    TradeSource::Live => tape.forming_bucket(settings.interval, now),
                    TradeSource::Stale => None,
                },
                show_missing_prefix: !demo,
            }),
            delta_offsets: aggregate.delta_offsets,
            deltas: aggregate.deltas.clone(),
            caption: tr_format!(
                "{} 聚合 · {caption}",
                "{} buckets · {caption}",
                settings.interval.name()
            ),
            linked,
            compact_height,
            coverage: Span {
                start: tape.retained_from(),
                end: tape.newest.saturating_add(1),
            },
        },
        chart_motion,
        cx,
    )
}

struct FlowSeries {
    bucket: u64,
    latest_trade: Option<u64>,
    pair: Pair,
    bars: Arc<[Footprint]>,
    cues: Vec<FlowCue>,
    times: Vec<u64>,
    observation: Option<Observation>,
    delta_offsets: DeltaOffsets,
    deltas: Arc<[TradeDelta]>,
    caption: String,
    linked: Option<Link>,
    compact_height: bool,
    coverage: Span,
}

#[derive(Clone, Copy)]
struct Observation {
    since: u64,
    retained_from: u64,
    forming: Option<u64>,
    show_missing_prefix: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SlotCoverage {
    Missing,
    Partial,
    Empty,
    Observed,
}

#[derive(Clone, Copy)]
struct DeltaSlot {
    time: u64,
    coverage: SlotCoverage,
    delta: Option<f64>,
    before: f64,
    cumulative: Option<f64>,
    forming: bool,
    daily_partial: bool,
}

fn delta_slots(
    deltas: &[TradeDelta],
    times: &[u64],
    period: u64,
    observation: Option<Observation>,
    offsets: DeltaOffsets,
    unit: DeltaUnit,
    origin: CvdOrigin,
) -> Vec<DeltaSlot> {
    let Some(&newest) = times.last() else {
        return Vec::new();
    };
    let first = if observation.is_some_and(|span| span.show_missing_prefix) {
        newest.saturating_sub(89 * period)
    } else {
        times[0]
    };
    // The tape resets on a sequence gap or reconnect. Within this retained span,
    // a complete interval without a print is an observed zero.
    let daily = origin == CvdOrigin::UtcDay;
    let mut cumulative = unit.value(if daily {
        offsets.daily
    } else {
        offsets.observation
    });
    let mut day = offsets.day;
    let mut observed = times.iter().copied().zip(deltas).peekable();
    (first..=newest)
        .step_by(period as usize)
        .map(|time| {
            let trade_delta = observed
                .next_if(|(start, _)| *start == time)
                .map(|(_, delta)| *delta);
            let coverage = if let Some(observation) = observation {
                if time + period <= observation.retained_from {
                    SlotCoverage::Missing
                } else if time < observation.retained_from {
                    SlotCoverage::Partial
                } else if trade_delta.is_none() {
                    SlotCoverage::Empty
                } else {
                    SlotCoverage::Observed
                }
            } else {
                SlotCoverage::Observed
            };
            let today = time / DAY_MS * DAY_MS;
            if daily && coverage != SlotCoverage::Missing && today != day {
                day = today;
                cumulative = 0.;
            }
            let previous = cumulative;
            let delta = (coverage != SlotCoverage::Missing)
                .then(|| trade_delta.map_or(0., |delta| unit.value(delta)));
            cumulative += delta.unwrap_or(0.);
            DeltaSlot {
                time,
                coverage,
                delta,
                before: previous,
                cumulative: delta.map(|_| cumulative),
                forming: observation.and_then(|state| state.forming) == Some(time),
                daily_partial: daily
                    && coverage != SlotCoverage::Missing
                    && observation.is_some_and(|span| today < span.since),
            }
        })
        .collect()
}

fn cvd_baseline(slots: &[DeltaSlot], origin: CvdOrigin) -> f64 {
    if origin == CvdOrigin::Visible {
        slots
            .iter()
            .find(|slot| slot.cumulative.is_some())
            .map_or(0., |slot| slot.before)
    } else {
        0.
    }
}

#[derive(Clone, Copy)]
struct FlowScale {
    low: f64,
    high: f64,
    top: f32,
    height: f32,
}

impl FlowScale {
    fn delta(values: &[f64], top: f32, height: f32) -> Self {
        let peak = values.iter().map(|value| value.abs()).fold(0., f64::max);
        let limit = if peak > 0. {
            // Keep small volumes readable and round the symmetric axis outwards.
            let step = 10_f64.powf(peak.log10().floor());
            (peak / step).ceil() * step
        } else {
            1.
        };
        Self {
            low: -limit,
            high: limit,
            top,
            height,
        }
    }

    fn cvd(values: &[f64], top: f32, height: f32) -> Self {
        let (mut low, mut high) = values
            .iter()
            .copied()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
                (low.min(value), high.max(value))
            });
        if low == high {
            let padding = (low.abs() * 0.01).max(0.000_001);
            low -= padding;
            high += padding;
        }
        Self {
            low,
            high,
            top,
            height,
        }
    }

    fn y(self, value: f64) -> f32 {
        let inset = 6_f32.min(self.height / 4.);
        let fraction = ((self.high - value) / (self.high - self.low)) as f32;
        self.top + inset + fraction * (self.height - 2. * inset)
    }
}

fn paint_flow_axis(
    window: &mut Window,
    cx: &mut App,
    rail_origin: Point<Pixels>,
    scale: FlowScale,
    name: &str,
    color: u32,
    unit: DeltaUnit,
) {
    if scale.height < 15. {
        return;
    }
    axis_label(
        window,
        cx,
        rail_origin + point(px(4.), px(scale.top + (scale.height - 14.) / 2.)),
        name.to_owned().into(),
        color,
    );
    if scale.height < 42. {
        return;
    }
    let precision = (1. - (scale.high - scale.low).log10().floor()).clamp(0., 8.) as usize;
    for value in [scale.high, scale.low] {
        let text = if unit == DeltaUnit::Quote && value.abs() >= 1000. {
            compact_notional(value)
        } else {
            format!("{value:.precision$}")
        };
        let mut label = shape_label(window, text.into(), MUTED, px(10.));
        if label.width > px(58.) {
            label = shape_label(window, format!("{value:.2e}").into(), MUTED, px(10.));
        }
        let y = (scale.y(value) - 7.).clamp(scale.top, scale.top + scale.height - 14.);
        let _ = label.paint(rail_origin + point(px(4.), px(y)), px(14.), window, cx);
    }
}

fn compact_notional(value: f64) -> String {
    for (scale, suffix) in [(1e9, "B"), (1e6, "M"), (1e3, "K")] {
        if value.abs() >= scale {
            return format!("{:.2}{suffix}", value / scale);
        }
    }
    quantity_readout(value)
}

pub(super) fn quantity_readout(value: f64) -> String {
    if (0.000_001..0.01).contains(&value) {
        return format!("{value:.6}").trim_end_matches('0').to_owned();
    }
    if value > 0. && value < 0.000_001 {
        return format!("{value:.2e}");
    }
    format!("{value:.2}")
}

fn flow_readout(value: f64) -> String {
    let sign = if value.is_sign_negative() { "-" } else { "+" };
    format!("{sign}{}", quantity_readout(value.abs()))
}

#[derive(Clone, Copy)]
struct FlowPlot {
    plot_width: f32,
    left: f32,
    column: f32,
    first: usize,
    count: usize,
    top: f32,
    time_y: f32,
    footer_y: f32,
}

impl FlowPlot {
    fn delta(bounds: Bounds<Pixels>, count: usize) -> Option<Self> {
        let height = f32::from(bounds.size.height);
        let width = f32::from(bounds.size.width);
        if width < 92. || height < 16. || count == 0 {
            return None;
        }
        let footer_y = height - 16.;
        let time_y = if height >= 52. {
            footer_y - 16.
        } else {
            footer_y
        };
        let top = if height >= 100. { 16. } else { 0. };
        let plot_width = width - 66.;
        let visible = ((plot_width / 47.) as usize).clamp(1, count);
        Some(Self {
            plot_width,
            left: 0.,
            column: plot_width / visible as f32,
            first: count - visible,
            count: visible,
            top,
            time_y,
            footer_y,
        })
    }

    fn footprint(
        bounds: Bounds<Pixels>,
        count: usize,
        label: &str,
        window: &mut Window,
    ) -> Option<Self> {
        let height = f32::from(bounds.size.height);
        let width = f32::from(bounds.size.width);
        if width < 92. || height < 16. || count == 0 {
            return None;
        }
        let rail = shape_label(
            window,
            gpui::SharedString::from(label.to_owned()),
            MUTED,
            px(10.),
        )
        .width
        .min(px(76.));
        let rail = (f32::from(rail) + 12.).clamp(46., (width * 0.45).max(46.));
        let plot_width = width - rail;
        // Reserve room for both buy and sell quantities before adding another column.
        let visible = ((plot_width / 58.) as usize).clamp(1, count);
        let column = (plot_width / visible as f32).min(142.);
        let time_y = if height >= 36. { height - 16. } else { height };
        Some(Self {
            plot_width,
            left: (plot_width - column * visible as f32).max(0.),
            column,
            first: count - visible,
            count: visible,
            top: if height >= 83. { 29. } else { 0. },
            time_y,
            footer_y: time_y,
        })
    }

    fn hit(self, bounds: Bounds<Pixels>, pointer: Point<Pixels>) -> Option<usize> {
        let local = pointer - bounds.origin;
        let (x, y) = (f32::from(local.x), f32::from(local.y));
        ((self.left..self.plot_width).contains(&x) && (self.top..self.footer_y).contains(&y))
            .then(|| (((x - self.left) / self.column) as usize).min(self.count - 1))
    }
}

fn linked_columns(
    times: impl Iterator<Item = u64>,
    period: u64,
    coverage: Span,
    peer: Option<Span>,
) -> Vec<usize> {
    let Some(shared) = peer.and_then(|peer| peer.intersect(coverage)) else {
        return Vec::new();
    };
    times
        .enumerate()
        .filter_map(|(i, time)| {
            Span::bucket(time, period)
                .intersect(shared)
                .is_some()
                .then_some(i)
        })
        .collect()
}

fn render_delta(
    settings: FlowSettings,
    series: FlowSeries,
    motion: Motion,
    cx: &mut Context<Terminal>,
) -> Div {
    let delta_unit = settings.delta_unit;
    let display = settings.delta_display;
    let origin = settings.cvd_origin;
    let unit = delta_unit.symbol(&series.pair).to_owned();
    let slots = delta_slots(
        &series.deltas,
        &series.times,
        settings.interval.duration(),
        series.observation,
        series.delta_offsets,
        delta_unit,
        origin,
    );
    let labels: Vec<gpui::SharedString> = slots
        .iter()
        .map(|slot| display_clock(slot.time, false).into())
        .collect();
    let cues: Vec<_> = series
        .cues
        .into_iter()
        .filter_map(|mut cue| {
            cue.index = slots
                .binary_search_by_key(&series.times[cue.index], |slot| slot.time)
                .ok()?;
            Some(cue)
        })
        .collect();

    let period = settings.interval.duration();
    let linked = series.linked;
    let source = linked.clone();
    let coverage = series.coverage;
    let opens: Option<Vec<_>> = source
        .as_ref()
        .map(|_| slots.iter().map(|slot| slot.time).collect());
    let slot_count = slots.len();

    let baseline_label = if !display.shows_cvd() {
        tr!("单柱量差（Delta）", "Volume delta per bar")
    } else {
        match origin {
            CvdOrigin::Observation => {
                tr!("累计量差（CVD）从观测起算", "CVD from observation start")
            }
            CvdOrigin::Visible => tr!("累计量差（CVD）从可见区间起算", "CVD from visible range"),
            CvdOrigin::UtcDay => tr!("CVD 按 UTC 换日", "CVD resets at UTC midnight"),
        }
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .px_3()
                .py_1()
                .text_size(px(10.))
                .text_color(rgb(MUTED))
                .child(format!("{unit} · {baseline_label} · {}", series.caption)),
        )
        .child(
            div()
                .id("delta-chart")
                .flex_1()
                .min_h(px(0.))
                .on_mouse_move(cx.listener(|_, _: &gpui::MouseMoveEvent, _, cx| cx.notify()))
                .on_hover(cx.listener(|_, _: &bool, _, cx| cx.notify()))
                .child(
                    canvas(
                        move |bounds, window, _| {
                            let plot = FlowPlot::delta(bounds, slot_count);
                            let local =
                                plot.and_then(|plot| plot.hit(bounds, window.mouse_position()));
                            if let Some(source) = &source {
                                source.publish(plot.zip(local).and_then(|(plot, i)| {
                                    Span::bucket(opens.as_ref()?[plot.first + i], period)
                                        .intersect(coverage)
                                }));
                            }
                            plot.map(|plot| (plot, local))
                        },
                        move |bounds, state, window, cx| {
                            let Some((plot, hover)) = state else {
                                return;
                            };
                            let width = f32::from(bounds.size.width);
                            let height = f32::from(bounds.size.height);
                            let at = |x, y| bounds.origin + point(px(x), px(y));
                            let FlowPlot {
                                plot_width,
                                count,
                                first,
                                column,
                                top,
                                time_y,
                                footer_y,
                                ..
                            } = plot;
                            let visible = &slots[first..];
                            let baseline = cvd_baseline(visible, origin);
                            let left = |i: usize| i as f32 * column;
                            let center = |i: usize| left(i) + column / 2.;
                            let plot_height = time_y - top;
                            let peer = linked
                                .as_ref()
                                .filter(|_| hover.is_none())
                                .and_then(Link::peer);
                            let selected = linked_columns(
                                visible.iter().map(|slot| slot.time),
                                period,
                                coverage,
                                peer,
                            );
                            let target = hover
                                .or_else(|| selected.last().copied())
                                .unwrap_or(count - 1);
                            let linked_missing = peer.is_some() && selected.is_empty();
                            let slot = visible[target];
                            let daily_partial = display.shows_cvd() && slot.daily_partial;
                            let status = match (slot.coverage, slot.forming) {
                                _ if linked_missing => tr!(
                                    "联动时段无可见成交数据",
                                    "No trades visible in the linked interval"
                                ),
                                (SlotCoverage::Missing, _) => {
                                    tr!("缺少成交数据", "Trade data unavailable")
                                }
                                (_, true) if daily_partial => {
                                    tr!("未结束 · 日内覆盖不足", "Open · partial session coverage")
                                }
                                (_, false) if daily_partial => {
                                    tr!("日内覆盖不足", "Partial session coverage")
                                }
                                (SlotCoverage::Partial, true) => {
                                    tr!("未结束 · 覆盖不足", "Open · partial coverage")
                                }
                                (SlotCoverage::Partial, false) => {
                                    tr!("覆盖不足", "Partial coverage")
                                }
                                (SlotCoverage::Empty, _) => {
                                    tr!("已观测 · 无成交", "Observed · no trades")
                                }
                                (SlotCoverage::Observed, true) => tr!("未结束", "Open"),
                                (SlotCoverage::Observed, false) if peer.is_some() => {
                                    tr!("联动观测", "Linked observation")
                                }
                                (SlotCoverage::Observed, false) if hover.is_some() => {
                                    tr!("已观测", "Observed")
                                }
                                (SlotCoverage::Observed, false) => {
                                    tr!("最新观测", "Latest observation")
                                }
                            };
                            rect(window, bounds.origin, width, height, rgb(INK));
                            rect(
                                window,
                                at(plot_width, 0.),
                                width - plot_width,
                                time_y,
                                rgb(PANEL),
                            );
                            rect(window, at(plot_width, 0.), 1., time_y, rgb(EDGE));
                            if top > 0. {
                                rect(window, bounds.origin, width, top, rgb(PANEL));
                                axis_label(
                                    window,
                                    cx,
                                    at(5., 1.),
                                    if linked_missing {
                                        status.into()
                                    } else {
                                        format!("{} · {status}", labels[first + target]).into()
                                    },
                                    if slot.forming || daily_partial {
                                        0xffcb79
                                    } else {
                                        MUTED
                                    },
                                );
                            }
                            if plot_height >= 8. {
                                for &i in &selected {
                                    rect(
                                        window,
                                        at(left(i), top),
                                        column,
                                        plot_height,
                                        tint(ICE, 28),
                                    );
                                }
                                let delta_height = display.bar_height(plot_height);
                                let cvd_top = top + delta_height;
                                let delta_scale = (delta_height > 0.).then(|| {
                                    let values: Vec<_> =
                                        visible.iter().filter_map(|slot| slot.delta).collect();
                                    FlowScale::delta(&values, top, delta_height)
                                });
                                let cvd_scale = display.shows_cvd().then(|| {
                                    let values: Vec<_> = visible
                                        .iter()
                                        .filter_map(|slot| {
                                            slot.cumulative.map(|value| value - baseline)
                                        })
                                        .collect();
                                    FlowScale::cvd(&values, cvd_top, time_y - cvd_top)
                                });
                                for (i, slot) in visible.iter().enumerate() {
                                    if slot.coverage == SlotCoverage::Missing {
                                        rect(
                                            window,
                                            at(left(i), top),
                                            column,
                                            plot_height,
                                            tint(EDGE, 90),
                                        );
                                    } else if slot.coverage == SlotCoverage::Partial {
                                        rect(
                                            window,
                                            at(left(i), top),
                                            column,
                                            plot_height,
                                            tint(0xffcb79, 12),
                                        );
                                        for dash in (0..column as usize).step_by(7) {
                                            rect(
                                                window,
                                                at(left(i) + dash as f32, top),
                                                4_f32.min(column - dash as f32),
                                                1.,
                                                tint(0xffcb79, 180),
                                            );
                                        }
                                    } else if slot.forming {
                                        rect(
                                            window,
                                            at(left(i), top),
                                            column,
                                            plot_height,
                                            tint(0xffcb79, 16),
                                        );
                                        rect(
                                            window,
                                            at(left(i), top),
                                            column,
                                            1.,
                                            tint(0xffcb79, 190),
                                        );
                                    }
                                }
                                let rail_origin = at(plot_width, 0.);
                                if display == DeltaDisplay::Both {
                                    rect(window, at(0., cvd_top), width, 1., rgb(EDGE));
                                }
                                if let Some(scale) = delta_scale {
                                    let zero = scale.y(0.);
                                    rect(window, at(0., zero), plot_width, 1., tint(MUTED, 130));
                                    for (i, slot) in visible.iter().enumerate() {
                                        if let Some(value) = slot.delta {
                                            if value != 0. {
                                                let y = scale.y(value);
                                                let bar_width = (column * 0.46).clamp(1., 56.);
                                                rect(
                                                    window,
                                                    at(center(i) - bar_width / 2., y.min(zero)),
                                                    bar_width,
                                                    (y - zero).abs().max(1.),
                                                    tint(if value > 0. { UP } else { DOWN }, 180),
                                                );
                                            } else if slot.coverage == SlotCoverage::Empty {
                                                rect(
                                                    window,
                                                    at(center(i) - 3., zero - 1.),
                                                    6.,
                                                    2.,
                                                    tint(MUTED, 188),
                                                );
                                            }
                                        }
                                    }
                                    paint_flow_axis(
                                        window,
                                        cx,
                                        rail_origin,
                                        scale,
                                        "Δ 0",
                                        MUTED,
                                        delta_unit,
                                    );
                                }
                                if let Some(scale) = cvd_scale {
                                    if origin == CvdOrigin::UtcDay {
                                        for (i, pair) in visible.windows(2).enumerate() {
                                            if pair[0].time / DAY_MS == pair[1].time / DAY_MS
                                                || pair[1].cumulative.is_none()
                                            {
                                                continue;
                                            }
                                            let x = left(i + 1);
                                            rect(
                                                window,
                                                at(x, cvd_top),
                                                1.,
                                                scale.height,
                                                tint(CVD_COLOR, 130),
                                            );
                                            if scale.height >= 30.
                                                && let Some(label) = fit_axis_label(
                                                    window,
                                                    tr!("UTC 换日", "UTC day boundary"),
                                                    CVD_COLOR,
                                                    plot_width - x - 7.,
                                                )
                                            {
                                                let _ = label.paint(
                                                    at(x + 4., cvd_top + 2.),
                                                    px(14.),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        }
                                    }
                                    if (scale.low..=scale.high).contains(&0.) {
                                        let y = scale.y(0.);
                                        for x in (0..plot_width as usize).step_by(8) {
                                            rect(
                                                window,
                                                at(x as f32, y),
                                                (plot_width - x as f32).min(4.),
                                                1.,
                                                tint(MUTED, 120),
                                            );
                                        }
                                        if y - cvd_top > 13.
                                            && time_y - y > 13.
                                            && (y - (cvd_top + time_y) / 2.).abs() > 12.
                                        {
                                            axis_label(
                                                window,
                                                cx,
                                                at(plot_width + 4., y - 7.),
                                                "0".into(),
                                                MUTED,
                                            );
                                        }
                                    }
                                    let mut offset = 0;
                                    for run in visible.chunk_by(|a, b| {
                                        a.cumulative.is_some() == b.cumulative.is_some()
                                            && (origin != CvdOrigin::UtcDay
                                                || a.time / DAY_MS == b.time / DAY_MS)
                                    }) {
                                        stroke(
                                            window,
                                            run.iter().enumerate().filter_map(|(i, slot)| {
                                                Some(at(
                                                    center(offset + i),
                                                    scale.y(slot.cumulative? - baseline),
                                                ))
                                            }),
                                            1.8,
                                            rgb(CVD_COLOR),
                                        );
                                        offset += run.len();
                                    }
                                    let dot = 2_f32.min(scale.height / 4.);
                                    for (i, slot) in visible.iter().enumerate() {
                                        if let Some(value) = slot.cumulative {
                                            rect(
                                                window,
                                                at(
                                                    center(i) - dot,
                                                    scale.y(value - baseline) - dot,
                                                ),
                                                2. * dot,
                                                2. * dot,
                                                rgb(CVD_COLOR),
                                            );
                                        }
                                    }
                                    paint_flow_axis(
                                        window,
                                        cx,
                                        rail_origin,
                                        scale,
                                        "CVD",
                                        CVD_COLOR,
                                        delta_unit,
                                    );
                                }
                                let mut active_endpoint = None;
                                for (offset, cue) in cues.iter().copied().enumerate() {
                                    if cue.index < first
                                        || cues[..offset]
                                            .iter()
                                            .any(|other| other.index == cue.index)
                                    {
                                        continue;
                                    }
                                    let i = cue.index - first;
                                    let slot = visible[i];
                                    let target = if let Some(scale) = delta_scale {
                                        slot.delta.map(|value| (scale, value, 0.))
                                    } else {
                                        cvd_scale.zip(slot.cumulative).map(|(scale, value)| {
                                            (scale, value - baseline, slot.before - baseline)
                                        })
                                    };
                                    if let Some((scale, value, reference)) = target {
                                        let lane = Bounds::new(
                                            at(left(i), scale.top),
                                            size(px(column), px(scale.height)),
                                        );
                                        let local_motion =
                                            motion.limited(scale.height < 54. || column < 44.);
                                        let tip = scale.y(value);
                                        let reference =
                                            scale.y(reference.clamp(scale.low, scale.high));
                                        delta_pulse(
                                            window,
                                            lane,
                                            tip - scale.top,
                                            reference - scale.top,
                                            cue,
                                            local_motion,
                                        );
                                        active_endpoint.get_or_insert((
                                            cue,
                                            at(center(i), tip),
                                            scale,
                                        ));
                                    }
                                }
                                if hover.is_none()
                                    && peer.is_none()
                                    && let Some((cue, tip, scale)) = active_endpoint
                                {
                                    chart_event_label(
                                        window,
                                        cx,
                                        Bounds::new(
                                            at(0., scale.top),
                                            size(px(plot_width), px(scale.height)),
                                        ),
                                        tip,
                                        cue.trade_readout(
                                            if delta_unit == DeltaUnit::Quote {
                                                cue.notional
                                            } else {
                                                cue.quantity
                                            },
                                            &unit,
                                        ),
                                        cue.color(),
                                    );
                                }
                                if let Some(i) = hover {
                                    rect(
                                        window,
                                        at(center(i), top),
                                        1.,
                                        plot_height,
                                        tint(ICE, 160),
                                    );
                                    rect(window, at(left(i), time_y - 2.), column, 2., rgb(ICE));
                                }
                                for &i in &selected {
                                    rect(
                                        window,
                                        at(left(i), time_y - 2.),
                                        column,
                                        2.,
                                        tint(ICE, 190),
                                    );
                                }
                            }
                            if time_y < footer_y {
                                rect(window, at(0., time_y), width, 1., rgb(EDGE));
                                let mut ticks = TimeRail::new(plot_width);
                                for i in std::iter::once(count - 1)
                                    .chain(hover.filter(|&i| i != count - 1))
                                    .chain((0..count - 1).rev().filter(|&i| Some(i) != hover))
                                {
                                    let slot = visible[i];
                                    let label = shape_label(
                                        window,
                                        labels[first + i].clone(),
                                        if slot.forming { 0xffcb79 } else { MUTED },
                                        px(10.),
                                    );
                                    if let Some(left) =
                                        ticks.place(center(i), f32::from(label.width))
                                    {
                                        let _ =
                                            label.paint(at(left, time_y + 1.), px(14.), window, cx);
                                    }
                                }
                                if top == 0. {
                                    let compact_status = match (slot.coverage, slot.forming) {
                                        (SlotCoverage::Missing, _) => tr!("缺数据", "No data"),
                                        _ if daily_partial => tr!("日内不全", "Partial session"),
                                        (SlotCoverage::Empty, _) => tr!("无成交", "No trades"),
                                        (_, true) => tr!("未结束", "Open"),
                                        (SlotCoverage::Partial, false) => {
                                            tr!("覆盖不足", "Partial coverage")
                                        }
                                        _ => "",
                                    };
                                    if !compact_status.is_empty() {
                                        axis_label(
                                            window,
                                            cx,
                                            at(plot_width + 4., time_y + 1.),
                                            compact_status.into(),
                                            if slot.forming || daily_partial {
                                                0xffcb79
                                            } else {
                                                MUTED
                                            },
                                        );
                                    }
                                }
                            }
                            rect(window, at(0., footer_y), width, 16., rgb(PANEL));
                            rect(window, at(0., footer_y), width, 1., rgb(EDGE));
                            let delta = slot.delta.map_or_else(|| "—".into(), flow_readout);
                            let cvd = slot
                                .cumulative
                                .map_or_else(|| "—".into(), |value| flow_readout(value - baseline));
                            let values = display.readout(&delta, &cvd, &unit, false);
                            if linked_missing {
                                if let Some(label) =
                                    fit_axis_label(window, status, MUTED, width - 8.)
                                {
                                    let _ = label.paint(at(4., footer_y + 1.), px(14.), window, cx);
                                }
                                return;
                            }
                            let prefix = if peer.is_some() { "↔ " } else { "" };
                            let full =
                                format!("{prefix}{}  {values}  · {status}", labels[first + target]);
                            let mut label = shape_label(window, full.into(), TEXT, px(10.));
                            if label.width + px(8.) > bounds.size.width {
                                label = shape_label(window, values.into(), TEXT, px(10.));
                            }
                            if label.width + px(8.) > bounds.size.width {
                                let compact = |value: Option<f64>| {
                                    value.map_or_else(
                                        || "—".into(),
                                        |value| {
                                            if delta_unit == DeltaUnit::Quote
                                                && value.abs() >= 1000.
                                            {
                                                let sign = if value.is_sign_negative() {
                                                    "-"
                                                } else {
                                                    "+"
                                                };
                                                format!("{sign}{}", compact_notional(value.abs()))
                                            } else {
                                                flow_readout(value)
                                            }
                                        },
                                    )
                                };
                                let compact = display.readout(
                                    &compact(slot.delta),
                                    &compact(slot.cumulative.map(|value| value - baseline)),
                                    &unit,
                                    true,
                                );
                                label = shape_label(window, compact.into(), TEXT, px(8.));
                            }
                            let _ = label.paint(at(4., footer_y + 1.), px(14.), window, cx);
                        },
                    )
                    .size_full(),
                ),
        )
}

fn render_flow(
    settings: FlowSettings,
    series: FlowSeries,
    motion: Motion,
    cx: &mut Context<Terminal>,
) -> Div {
    if settings.view == FlowView::Delta {
        return render_delta(settings, series, motion, cx);
    }
    let FlowSeries {
        pair,
        bucket,
        bars,
        cues,
        times,
        caption,
        latest_trade,
        linked,
        coverage,
        compact_height,
        ..
    } = series;
    let opens: std::rc::Rc<[u64]> = times.into();
    let times: Vec<gpui::SharedString> = opens
        .iter()
        .map(|&time| display_clock(time, false).into())
        .collect();
    let sources = std::rc::Rc::clone(&opens);
    let source = linked.clone();
    let period = settings.interval.duration();
    let rail_label = latest_trade.map_or_else(
        || "00000".into(),
        |price| tick_label(price / bucket * bucket),
    );
    let unit = pair.base().to_owned();
    let count = bars.len();
    let last = bars.last().expect("one or more bars");
    let control_prices: Vec<_> = bars.iter().map(Footprint::point_of_control).collect();
    let imbalances: Vec<_> = if settings.diagonal_imbalance {
        bars.iter()
            .map(|bar| {
                [Aggressor::Sell, Aggressor::Buy].map(|side| {
                    bar.diagonal_imbalances(
                        side,
                        f64::from(settings.imbalance_ratio),
                        f64::from(settings.imbalance_notional) * PRICE_SCALE as f64,
                    )
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    let poc = last
        .point_of_control()
        .map_or_else(|| "—".into(), |price| tick_label(price + bucket / 2));
    let imbalance = if settings.diagonal_imbalance {
        tr_format!(
            "{unit} · 描边 ≥{}×",
            "{unit} · outlined at ≥{}×",
            settings.imbalance_ratio
        )
    } else {
        unit.clone()
    };

    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .px_3()
                .py_1()
                .text_size(px(10.))
                .text_color(rgb(MUTED))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_2()
                        .child(
                            div()
                                .text_color(rgb(DOWN))
                                .child(tr!("主动卖出", "Aggressive sells")),
                        )
                        .child(
                            div()
                                .text_color(rgb(UP))
                                .child(tr!("主动买入", "Aggressive buys")),
                        )
                        .child(imbalance),
                )
                .child(div().text_size(px(10.)).child(caption)),
        )
        .child(
            div()
                .id("flow-chart")
                .flex_1()
                .min_h(px(0.))
                .on_mouse_move(cx.listener(|_, _: &gpui::MouseMoveEvent, _, cx| cx.notify()))
                .on_hover(cx.listener(|_, _: &bool, _, cx| cx.notify()))
                .child(
                    canvas(
                        move |bounds, window, _| {
                            let plot = FlowPlot::footprint(bounds, count, &rail_label, window);
                            let local = plot.and_then(|plot| {
                                plot.hit(bounds, window.mouse_position())
                                    .map(|index| plot.first + index)
                            });
                            if let Some(source) = &source {
                                source.publish(local.and_then(|i| {
                                    Span::bucket(sources[i], period).intersect(coverage)
                                }));
                            }
                            plot.map(|plot| (plot, local))
                        },
                        move |bounds, state, window, cx| {
                            let width = f32::from(bounds.size.width);
                            let height = f32::from(bounds.size.height);
                            let at = |x, y| bounds.origin + point(px(x), px(y));
                            rect(window, bounds.origin, width, height, rgb(INK));
                            let Some((plot, hover)) = state else {
                                return;
                            };
                            let FlowPlot {
                                plot_width,
                                left: grid_start,
                                first,
                                column,
                                top,
                                time_y,
                                count: visible,
                                ..
                            } = plot;
                            let rail = width - plot_width;
                            let plot_height = time_y - top;
                            let x = |i: usize| grid_start + (i - first) as f32 * column;
                            let mouse_y = f32::from(window.mouse_position().y - bounds.origin.y);
                            let peer = linked
                                .as_ref()
                                .filter(|_| hover.is_none())
                                .and_then(Link::peer);
                            let selected = linked_columns(
                                opens[first..].iter().copied(),
                                period,
                                coverage,
                                peer,
                            );
                            for &i in &selected {
                                rect(
                                    window,
                                    at(x(first + i), top),
                                    column,
                                    plot_height,
                                    tint(ICE, 28),
                                );
                            }
                            let mut probe = None;
                            let cues: Vec<_> = cues
                                .iter()
                                .copied()
                                .filter(|cue| cue.index >= first)
                                .collect();
                            let local_motion = motion.limited(plot_height < 105. || column < 44.);
                            rect(window, at(plot_width, 0.), rail, height, rgb(PANEL));
                            rect(window, at(plot_width, 0.), 1., height, rgb(EDGE));
                            rect(window, at(0., time_y), width, 1., rgb(EDGE));
                            if time_y < height {
                                let mut ticks = TimeRail::new(plot_width);
                                for i in (first..count).rev() {
                                    let label =
                                        shape_label(window, times[i].clone(), MUTED, px(10.));
                                    if let Some(left) =
                                        ticks.place(x(i) + column / 2., f32::from(label.width))
                                    {
                                        let _ =
                                            label.paint(at(left, time_y + 1.), px(14.), window, cx);
                                    }
                                }
                            }

                            let levels: BTreeSet<_> = bars[first..]
                                .iter()
                                .flat_map(|bar| bar.levels().keys().copied())
                                .collect();
                            let high = *levels.last().expect("fixture has trade levels");
                            let low = *levels.first().expect("fixture has trade levels");
                            let total_rows = ((high - low) / bucket + 1) as usize;
                            let rows = ((plot_height / 13.) as usize).clamp(1, total_rows);
                            let latest_bucket = latest_trade.map(|price| price / bucket * bucket);
                            let center = latest_bucket.unwrap_or(low).clamp(low, high);
                            let center_row = ((high - center) / bucket) as usize;
                            let row_start =
                                center_row.saturating_sub(rows / 2).min(total_rows - rows);
                            let row_height = (plot_height / rows as f32).min(23.);
                            let grid_height = row_height * rows as f32;
                            let grid_top = top + (plot_height - grid_height) * 0.5;
                            let grid_bottom = grid_top + grid_height;
                            let first_price = high - row_start as u64 * bucket;
                            let last_price = first_price - (rows - 1) as u64 * bucket;
                            let outside: Vec<_> = bars[first..]
                                .iter()
                                .map(|bar| footprint_outside_prices(bar, last_price, first_price))
                                .collect();
                            if grid_start >= 138. {
                                axis_label(
                                    window,
                                    cx,
                                    at(8., (top + time_y) * 0.5 - 7.),
                                    tr_format!(
                                        "正在积累成交柱 · {visible} 根",
                                        "Collecting trades · {visible} bars"
                                    )
                                    .into(),
                                    MUTED,
                                );
                            } else if plot_height - grid_height >= 32. {
                                axis_label(
                                    window,
                                    cx,
                                    at(6., grid_bottom + 4.),
                                    tr_format!(
                                        "当前观测 {} 个成交价档",
                                        "{} observed price levels",
                                        levels.len()
                                    )
                                    .into(),
                                    MUTED,
                                );
                            }
                            let max_volume = bars[first..]
                                .iter()
                                .flat_map(|bar| bar.levels().values())
                                .map(|v| v.buy.max(v.sell))
                                .fold(0.01, f64::max);
                            for row in 0..rows {
                                let price = high - (row_start + row) as u64 * bucket;
                                let y = grid_top + row as f32 * row_height;
                                if let Some(i) = hover.filter(|&i| {
                                    outside[i - first].is_none()
                                        && (y..y + row_height).contains(&mouse_y)
                                }) {
                                    let volume = bars[i].levels().get(&price).copied();
                                    let mut context = String::new();
                                    if let Some(marks) = imbalances.get(i) {
                                        for (side, label) in [tr!("卖", "Sell"), tr!("买", "Buy")]
                                            .into_iter()
                                            .enumerate()
                                        {
                                            if let Some(mark) = marks[side].get(&price) {
                                                let stack = if mark.stacked {
                                                    tr!("连续", "Stacked")
                                                } else {
                                                    ""
                                                };
                                                context.push_str(&format!(
                                                    " · {label}{stack} {:.1}×",
                                                    mark.ratio
                                                ));
                                            }
                                        }
                                    }
                                    probe = Some(FootprintReadout {
                                        head: format!("{} · {} USDT", times[i], tick_label(price)),
                                        compact: format!("{} USDT", tick_label(price)),
                                        volume,
                                        context,
                                        message: tr!("该价位无成交", "No trades at this price"),
                                    });
                                    rect(
                                        window,
                                        at(grid_start, y),
                                        plot_width - grid_start,
                                        row_height,
                                        tint(ICE, 21),
                                    );
                                }
                                rect(
                                    window,
                                    at(grid_start, y),
                                    plot_width - grid_start,
                                    1.,
                                    tint(EDGE, 155),
                                );
                                if row_height >= 13. {
                                    axis_label(
                                        window,
                                        cx,
                                        at(plot_width + 4., y + (row_height - 13.) / 2.),
                                        tick_label(price).into(),
                                        if Some(price) == latest_bucket {
                                            ICE
                                        } else {
                                            MUTED
                                        },
                                    );
                                }
                                for (i, bar) in bars.iter().enumerate().skip(first) {
                                    let Some(volume) = bar.levels().get(&price) else {
                                        continue;
                                    };
                                    let half = column / 2.;
                                    for (side, (value, color)) in
                                        [(volume.sell, DOWN), (volume.buy, UP)]
                                            .into_iter()
                                            .enumerate()
                                    {
                                        if value <= 0. {
                                            continue;
                                        }
                                        let opacity = 12 + (99. * value / max_volume) as u8;
                                        let left = x(i) + side as f32 * half;
                                        let cell = Bounds::new(
                                            at(left + 1., y + 1.),
                                            size(
                                                px((half - 2.).max(1.)),
                                                px((row_height - 2.).max(1.)),
                                            ),
                                        );
                                        rect(
                                            window,
                                            cell.origin,
                                            f32::from(cell.size.width),
                                            f32::from(cell.size.height),
                                            tint(color, opacity),
                                        );
                                        let cue = cues.iter().find(|cue| {
                                            cue.index == i
                                                && cue.price == price
                                                && cue.side_index() == side
                                        });
                                        if let Some(cue) = cue {
                                            footprint_pulse(window, cell, *cue, local_motion);
                                        }
                                        if let Some(mark) = imbalances
                                            .get(i)
                                            .and_then(|mark| mark[side].get(&price))
                                        {
                                            let w = f32::from(cell.size.width);
                                            let h = f32::from(cell.size.height);
                                            rect(window, cell.origin, w, 1., tint(color, 216));
                                            rect(
                                                window,
                                                cell.origin + point(px(0.), px(h - 1.)),
                                                w,
                                                1.,
                                                tint(color, 216),
                                            );
                                            let edge =
                                                if side == 0 { 0. } else { (w - 2.).max(0.) };
                                            rect(
                                                window,
                                                cell.origin + point(px(edge), px(0.)),
                                                if mark.stacked { 3. } else { 1. },
                                                h,
                                                rgb(color),
                                            );
                                        }
                                        if half >= 25. && row_height >= 13. {
                                            let label = shape_label(
                                                window,
                                                quantity_readout(value).into(),
                                                super::TEXT,
                                                px(10.),
                                            );
                                            if label.width + px(6.) <= px(half) {
                                                let label_y = y + (row_height - 13.) / 2.;
                                                if cue.is_some() {
                                                    rect(
                                                        window,
                                                        at(left + 2., label_y),
                                                        f32::from(label.width) + 3.,
                                                        13.,
                                                        tint(INK, 215),
                                                    );
                                                }
                                                let _ = label.paint(
                                                    at(left + 3., label_y),
                                                    px(13.),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        }
                                    }
                                    if control_prices[i] == Some(price) {
                                        rect(
                                            window,
                                            at(x(i) + 1., y + row_height - 2.),
                                            column - 2.,
                                            1.,
                                            rgb(POC_COLOR),
                                        );
                                    }
                                }
                            }
                            if row_height >= 10. {
                                for (i, &outside) in outside.iter().enumerate() {
                                    let column_index = first + i;
                                    let color =
                                        if hover == Some(column_index) || selected.contains(&i) {
                                            ICE
                                        } else {
                                            MUTED
                                        };
                                    let center = x(column_index) + column / 2.;
                                    for (direction, y, tip) in [
                                        (OutsidePrices::Above, grid_top + 7., grid_top + 3.),
                                        (OutsidePrices::Below, grid_bottom - 7., grid_bottom - 3.),
                                    ] {
                                        if outside == Some(direction)
                                            || outside == Some(OutsidePrices::Both)
                                        {
                                            stroke(
                                                window,
                                                [
                                                    at(center - 4., y),
                                                    at(center, tip),
                                                    at(center + 4., y),
                                                ],
                                                1.,
                                                tint(color, 175),
                                            );
                                        }
                                    }
                                }
                            }
                            for cue in &cues {
                                if (last_price..=first_price).contains(&cue.price) {
                                    continue;
                                }
                                let edge =
                                    x(cue.index) + column * (0.25 + cue.side_index() as f32 * 0.50);
                                let (yy, tip) = if cue.price > first_price {
                                    (grid_top + 8., grid_top + 3.)
                                } else {
                                    (grid_bottom - 8., grid_bottom - 3.)
                                };
                                stroke(
                                    window,
                                    [at(edge - 5., yy), at(edge, tip), at(edge + 5., yy)],
                                    1.7,
                                    tint(cue.color(), (225. * cue.fade()) as u8),
                                );
                            }
                            if hover.is_none()
                                && peer.is_none()
                                && let Some(&cue) = cues.first()
                                && (last_price..=first_price).contains(&cue.price)
                            {
                                let row = (first_price - cue.price) / bucket;
                                let center = at(
                                    x(cue.index) + column * (0.25 + cue.side_index() as f32 * 0.50),
                                    grid_top + (row as f32 + 0.5) * row_height,
                                );
                                chart_event_label(
                                    window,
                                    cx,
                                    Bounds::new(at(0., top), size(px(plot_width), px(plot_height))),
                                    center,
                                    cue.trade_readout(cue.quantity, &unit),
                                    cue.color(),
                                );
                            }
                            if let Some(i) = hover {
                                rect(window, at(x(i), time_y - 2.), column, 2., rgb(ICE));
                            }
                            for &i in &selected {
                                rect(
                                    window,
                                    at(x(first + i), time_y - 2.),
                                    column,
                                    2.,
                                    tint(ICE, 205),
                                );
                            }
                            if probe.is_none() {
                                if let Some(i) =
                                    hover.or_else(|| selected.last().map(|&index| first + index))
                                {
                                    let prefix = if hover.is_some() { "" } else { "↔ " };
                                    let label = outside[i - first].map_or(
                                        tr!("该柱成交", "Trades in this bar"),
                                        OutsidePrices::label,
                                    );
                                    probe = Some(FootprintReadout {
                                        head: format!("{prefix}{} · {label}", times[i]),
                                        compact: label.to_owned(),
                                        volume: Some(bars[i].totals()),
                                        context: String::new(),
                                        message: "",
                                    });
                                } else if let Some(peer) = peer {
                                    let visible_times = Span {
                                        start: opens[first],
                                        end: opens[count - 1].saturating_add(period),
                                    };
                                    let label =
                                        footprint_link_status(peer, coverage, visible_times);
                                    probe = Some(FootprintReadout {
                                        head: label.to_owned(),
                                        compact: label
                                            .trim_start_matches("联动")
                                            .trim_start_matches("Linked ")
                                            .to_owned(),
                                        volume: None,
                                        context: String::new(),
                                        message: "",
                                    });
                                }
                            }
                            if let Some(probe) = probe {
                                let lines = if top > 0. || plot_height >= 31. { 2 } else { 1 };
                                let card_height = if lines == 2 { 28. } else { 14. };
                                let y = if top == 0. && hover.is_some() && mouse_y < time_y / 2. {
                                    (time_y - card_height).max(0.)
                                } else {
                                    0.
                                };
                                let card = Bounds::new(at(0., y), size(px(width), px(card_height)));
                                paint_footprint_readout(window, cx, card, probe, &unit);
                            } else if top > 0. {
                                rect(window, at(0., 0.), width, top, rgb(PANEL));
                                rect(window, at(0., top - 1.), width, 1., rgb(EDGE));
                                if let Some(cue) = cues.first() {
                                    axis_label(
                                        window,
                                        cx,
                                        at(5., 1.),
                                        cue.label().into(),
                                        cue.color(),
                                    );
                                    axis_label(
                                        window,
                                        cx,
                                        at(5., 14.),
                                        tr_format!(
                                            "{} · 成交额 {:.0} USDT",
                                            "{} · notional {:.0} USDT",
                                            times[cue.index],
                                            cue.notional
                                        )
                                        .into(),
                                        TEXT,
                                    );
                                } else {
                                    axis_label(
                                        window,
                                        cx,
                                        at(5., 7.),
                                        tr!("悬停查看成交读数", "Hover for trade details").into(),
                                        MUTED,
                                    );
                                }
                            }
                        },
                    )
                    .size_full(),
                ),
        )
        .when(!compact_height, |panel| {
            panel.child(
                div()
                    .px_3()
                    .py_1()
                    .text_size(px(10.))
                    .text_color(rgb(MUTED))
                    .flex()
                    .flex_wrap()
                    .gap_x_2()
                    .child(
                        div()
                            .text_color(rgb(POC_COLOR))
                            .child(format!("POC {poc} USDT")),
                    )
                    .child(tr_format!(
                        "每档 {} USDT",
                        "{} USDT per level",
                        tick_label(bucket)
                    )),
            )
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutsidePrices {
    Above,
    Below,
    Both,
}

impl OutsidePrices {
    fn label(self) -> &'static str {
        match self {
            Self::Above => tr!("成交价高于可见价档", "Trades above visible prices"),
            Self::Below => tr!("成交价低于可见价档", "Trades below visible prices"),
            Self::Both => tr!(
                "成交价在可见价档上下两侧",
                "Trades above and below visible prices"
            ),
        }
    }
}

fn footprint_outside_prices(bar: &Footprint, low: u64, high: u64) -> Option<OutsidePrices> {
    let levels = bar.levels();
    if levels.range(low..=high).next().is_some() {
        return None;
    }
    let below = *levels.first_key_value()?.0 < low;
    let above = *levels.last_key_value()?.0 > high;
    match (below, above) {
        (false, true) => Some(OutsidePrices::Above),
        (true, false) => Some(OutsidePrices::Below),
        (true, true) => Some(OutsidePrices::Both),
        (false, false) => None,
    }
}

fn footprint_link_status(peer: Span, coverage: Span, visible: Span) -> &'static str {
    match peer.intersect(coverage) {
        None => tr!("联动时段超出成交覆盖", "Linked time outside trade coverage"),
        Some(overlap) if overlap.intersect(visible).is_none() => tr!(
            "联动时段超出可见时间范围",
            "Linked time outside visible range"
        ),
        Some(_) => tr!(
            "联动时段未观测到成交",
            "No trades observed in linked interval"
        ),
    }
}

struct FootprintReadout {
    head: String,
    compact: String,
    volume: Option<price_action::order_flow::ExecutedVolume>,
    context: String,
    message: &'static str,
}

fn paint_footprint_readout(
    window: &mut Window,
    cx: &mut App,
    bounds: Bounds<Pixels>,
    readout: FootprintReadout,
    unit: &str,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let at = |x, y| bounds.origin + point(px(x), px(y));
    let available = width - 10.;
    let compact = height < 20.;
    rect(window, bounds.origin, width, height, rgb(PANEL));
    if (!compact || readout.volume.is_none())
        && let Some(label) = fit_axis_label(window, readout.head, ICE, available)
            .or_else(|| fit_axis_label(window, readout.compact, ICE, available))
    {
        let _ = label.paint(at(5., 0.), px(14.), window, cx);
    }
    let y = if compact { 0. } else { 13. };
    if let Some(volume) = readout.volume {
        let sell = quantity_readout(volume.sell);
        let buy = quantity_readout(volume.buy);
        let delta = flow_readout(volume.delta());
        let amounts = tr_format!(
            "卖 {sell}  买 {buy}  Δ {delta}",
            "Sell {sell}  Buy {buy}  Δ {delta}"
        );
        if let Some(line) = fit_axis_label(
            window,
            format!("{amounts} {unit}{}", readout.context),
            TEXT,
            available,
        )
        .or_else(|| fit_axis_label(window, amounts, TEXT, available))
        {
            let _ = line.paint(at(5., y), px(14.), window, cx);
        } else {
            let column = available / 3.;
            for (i, (text, color)) in [
                (tr_format!("卖{sell}", "S {sell}"), DOWN),
                (tr_format!("买{buy}", "B {buy}"), UP),
                (format!("Δ{delta}"), TEXT),
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(label) = fit_axis_label(window, text, color, column - 2.) {
                    let _ = label.paint(at(5. + i as f32 * column, y), px(14.), window, cx);
                }
            }
        }
    } else if !compact && let Some(line) = fit_axis_label(window, readout.message, MUTED, available)
    {
        let _ = line.paint(at(5., y), px(14.), window, cx);
    }
}

fn footprint_pulse(window: &mut Window, cell: Bounds<Pixels>, cue: FlowCue, motion: Motion) {
    let width = f32::from(cell.size.width);
    let height = f32::from(cell.size.height);
    let at = |x, y| cell.origin + point(px(x), px(y));
    let color = cue.color();
    let fade = cue.fade();
    if motion == Motion::Full {
        let flare = (1. - cue.phase.powf(1.45)).max(0.);
        rect(
            window,
            cell.origin,
            width,
            height,
            linear_gradient(
                90.,
                linear_color_stop(tint(color, (150. * fade) as u8), 0.),
                linear_color_stop(tint(color, 0), 1.),
            ),
        );
        let beat = (width * (0.12 + 0.80 * (1. - (1. - cue.phase).powi(3)))).min(width - 1.);
        let x = if cue.side == Aggressor::Buy {
            beat
        } else {
            width - beat
        };
        let streak = (width * 0.28).clamp(12., 38.).min(width);
        rect(
            window,
            at((x - streak / 2.).clamp(0., width - streak), 0.),
            streak,
            height,
            tint(color, (128. * flare) as u8),
        );
        rect(
            window,
            at((x - 1.).clamp(0., (width - 2.).max(0.)), 0.),
            width.min(2.),
            height,
            tint(0xf1faff, (210. * flare) as u8),
        );
    }
    for y in [0., (height - 1.).max(0.)] {
        rect(
            window,
            at(0., y),
            width,
            1.,
            tint(color, (235. * fade) as u8),
        );
    }
    let edge = if cue.side == Aggressor::Buy {
        width - 2.
    } else {
        0.
    };
    rect(
        window,
        at(edge.max(0.), 0.),
        width.min(2.),
        height,
        tint(0xf1faff, (234. * fade) as u8),
    );
}

fn delta_pulse(
    window: &mut Window,
    lane: Bounds<Pixels>,
    value_y: f32,
    reference_y: f32,
    cue: FlowCue,
    motion: Motion,
) {
    let width = f32::from(lane.size.width);
    let height = f32::from(lane.size.height);
    if height < 6. {
        return;
    }
    let at = |x, y| lane.origin + point(px(x), px(y));
    let center = width / 2.;
    let yy = value_y.clamp(2., (height - 2.).max(2.));
    let color = cue.color();
    let fade = cue.fade();
    let sweep = 1. - (1. - cue.phase).powi(3);
    let full = motion == Motion::Full;
    let reach = (4. + if full { 18. } else { 5. } * sweep).min(width * 0.4);
    if full {
        let start = yy + (reference_y - yy).clamp(-25., 25.);
        let head = start + (yy - start) * sweep;
        stroke(
            window,
            [at(center, start), at(center, head)],
            7.,
            tint(color, (116. * fade) as u8),
        );
        stroke(
            window,
            [at(center, start), at(center, head)],
            1.5,
            tint(TEXT, (224. * fade) as u8),
        );
    }
    rect(
        window,
        at(center - reach, yy - 2.),
        reach * 2.,
        4.,
        tint(color, (102. * fade) as u8),
    );
    rect(
        window,
        at(center - reach, yy),
        reach * 2.,
        1.,
        tint(TEXT, (240. * fade) as u8),
    );
    if width >= 14. && height >= 14. {
        let direction = if cue.side == Aggressor::Buy { -1. } else { 1. };
        let y = yy.clamp(6., height - 6.);
        let head = at(center, y + 4. * direction);
        let wings = [at(center - 4., y), head, at(center + 4., y)];
        stroke(window, wings, 3.5, tint(INK, (225. * fade) as u8));
        stroke(window, wings, 1.6, tint(color, (255. * fade) as u8));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_footprint_columns_distinguish_offscreen_prices_from_missing_trades() {
        let mut bar = Footprint::new(NonZeroU64::MIN);
        assert_eq!(footprint_outside_prices(&bar, 100, 110), None);
        let trade = |price_ticks| Trade {
            price_ticks,
            aggressor: Aggressor::Buy,
            quantity: 2.,
        };
        assert!(bar.apply(trade(120)));
        assert_eq!(
            footprint_outside_prices(&bar, 100, 110),
            Some(OutsidePrices::Above)
        );
        assert_eq!(
            footprint_outside_prices(&bar, 130, 140),
            Some(OutsidePrices::Below)
        );
        assert!(bar.apply(trade(90)));
        assert_eq!(
            footprint_outside_prices(&bar, 100, 110),
            Some(OutsidePrices::Both)
        );
        assert_eq!(bar.totals().buy, 4.);
        assert!(bar.apply(trade(100)));
        assert_eq!(footprint_outside_prices(&bar, 100, 110), None);
    }

    #[test]
    fn a_footprint_link_explains_why_no_column_matches() {
        let coverage = Span {
            start: 60,
            end: 240,
        };
        let visible = Span {
            start: 120,
            end: 240,
        };
        assert_eq!(
            footprint_link_status(Span::bucket(0, 60), coverage, visible),
            "联动时段超出成交覆盖"
        );
        assert_eq!(
            footprint_link_status(Span::bucket(60, 60), coverage, visible),
            "联动时段超出可见时间范围"
        );
        assert_eq!(
            footprint_link_status(Span::bucket(120, 60), coverage, visible),
            "联动时段未观测到成交"
        );
    }

    #[test]
    fn single_delta_views_fill_the_plot_and_read_only_the_visible_measure() {
        assert_eq!(DeltaDisplay::Both.bar_height(100.), 55.);
        assert_eq!(DeltaDisplay::Bars.bar_height(100.), 100.);
        assert!(!DeltaDisplay::Bars.shows_cvd());
        assert_eq!(DeltaDisplay::Cumulative.bar_height(100.), 0.);
        assert!(DeltaDisplay::Cumulative.shows_cvd());
        assert_eq!(
            DeltaDisplay::Bars.readout("+10", "-20", "USDT", false),
            "量差 +10 USDT"
        );
        assert_eq!(
            DeltaDisplay::Cumulative.readout("+10", "-20", "USDT", true),
            "CVD -20 USDT"
        );
    }

    #[test]
    fn delta_timeline_separates_missing_partial_and_observed_empty_intervals() {
        let deltas = [
            TradeDelta {
                quantity: 8.,
                notional: 630.,
            },
            TradeDelta {
                quantity: -3.,
                notional: -220.,
            },
        ];
        let times = [60_000, 240_000];
        let slots = delta_slots(
            &deltas,
            &times,
            60_000,
            Some(Observation {
                since: 65_000,
                show_missing_prefix: true,
                retained_from: 65_000,
                forming: Some(240_000),
            }),
            DeltaOffsets {
                observation: TradeDelta {
                    quantity: 50.,
                    notional: 4_000.,
                },
                ..DeltaOffsets::default()
            },
            DeltaUnit::Base,
            CvdOrigin::Observation,
        );
        assert_eq!(slots.len(), 5);
        assert_eq!(slots[0].coverage, SlotCoverage::Missing);
        assert_eq!(slots[0].cumulative, None);
        assert_eq!(slots[1].coverage, SlotCoverage::Partial);
        assert_eq!(slots[2].coverage, SlotCoverage::Empty);
        assert_eq!(slots[2].delta, Some(0.));
        assert_eq!(slots[2].cumulative, slots[1].cumulative);
        assert!(slots[4].forming);
        assert_eq!(cvd_baseline(&slots, CvdOrigin::Observation), 0.);
        assert_eq!(cvd_baseline(&slots, CvdOrigin::Visible), 50.);
        let baseline = cvd_baseline(&slots[2..], CvdOrigin::Visible);
        assert_eq!(slots[2].cumulative.unwrap() - baseline, 0.);
        assert_eq!(slots[4].cumulative.unwrap() - baseline, deltas[1].quantity);

        let quote = delta_slots(
            &deltas,
            &times,
            60_000,
            None,
            DeltaOffsets {
                observation: TradeDelta {
                    quantity: 50.,
                    notional: 4_000.,
                },
                ..DeltaOffsets::default()
            },
            DeltaUnit::Quote,
            CvdOrigin::Observation,
        );
        assert_eq!(quote[0].delta, Some(630.));
        assert_eq!(quote[3].delta, Some(-220.));
        assert_eq!(quote[3].cumulative, Some(4_410.));
        assert_eq!(cvd_baseline(&quote[1..], CvdOrigin::Visible), 4_630.);
    }

    #[test]
    fn utc_cvd_resets_even_if_midnight_has_no_trades() {
        let minute = 60_000;
        let slots = delta_slots(
            &[TradeDelta {
                quantity: 1.,
                notional: 20.,
            }; 2],
            &[DAY_MS - minute, DAY_MS + minute],
            minute,
            Some(Observation {
                since: DAY_MS - minute,
                retained_from: DAY_MS - minute,
                forming: None,
                show_missing_prefix: true,
            }),
            DeltaOffsets {
                daily: TradeDelta {
                    quantity: 3.,
                    notional: 90.,
                },
                ..DeltaOffsets::default()
            },
            DeltaUnit::Quote,
            CvdOrigin::UtcDay,
        );
        let last = &slots[slots.len() - 3..];
        assert!(last[0].daily_partial);
        assert_eq!(last[0].cumulative, Some(110.));
        assert_eq!(last[1].coverage, SlotCoverage::Empty);
        assert_eq!(last[1].cumulative, Some(0.));
        assert_eq!(last[2].cumulative, Some(20.));
        assert!(!last[2].daily_partial);
    }

    #[test]
    fn utc_cvd_preserves_its_same_day_offset_after_an_uncovered_prefix() {
        let minute = 60_000;
        let start = DAY_MS + 2 * minute;
        let slots = delta_slots(
            &[TradeDelta {
                quantity: 2.,
                notional: 20.,
            }],
            &[start],
            minute,
            Some(Observation {
                since: DAY_MS - minute,
                retained_from: start,
                forming: None,
                show_missing_prefix: true,
            }),
            DeltaOffsets {
                day: DAY_MS,
                daily: TradeDelta {
                    quantity: 3.,
                    notional: 30.,
                },
                ..DeltaOffsets::default()
            },
            DeltaUnit::Base,
            CvdOrigin::UtcDay,
        );
        assert_eq!(slots[0].cumulative, None);
        assert_eq!(slots.last().unwrap().before, 3.);
        assert_eq!(slots.last().unwrap().cumulative, Some(5.));
    }

    #[test]
    fn small_delta_bars_keep_their_height_with_a_large_cvd_baseline() {
        let delta = FlowScale::delta(&[-0.003, 0.006], 20., 80.);
        let cvd = FlowScale::cvd(&[10_000., 10_000.006], 100., 60.);
        let zero = delta.y(0.);
        assert!((delta.y(0.006) - 26.).abs() < 1e-5);
        assert!(delta.y(-0.003) > zero);
        assert!(cvd.y(10_000.006) < cvd.y(10_000.));
        assert!(cvd.y(10_000.006) > 100.);
    }

    #[test]
    fn flat_flow_stays_finite_and_small_nonzero_readouts_remain_visible() {
        let delta = FlowScale::delta(&[0.], 20., 20.);
        let cvd = FlowScale::cvd(&[2_000., 2_000.], 40., 16.);
        assert_eq!(delta.y(0.), 30.);
        assert_eq!(cvd.y(2_000.), 48.);
        assert_eq!(flow_readout(-0.003), "-0.003");
        assert_eq!(flow_readout(0.000_000_02), "+2.00e-8");
        assert_eq!(quantity_readout(0.0003), "0.0003");
        assert_eq!(quantity_readout(0.000_000_04), "4.00e-8");
    }

    #[test]
    fn preview_impact_uses_the_same_trade_mapped_to_its_display_bucket() {
        let now = Instant::now();
        let tape = Tape::demo(3, super::super::PreviewStep::Trigger, now);
        let bucket = Pair::BTC.footprint_ticks(25, None);
        let aggregate = tape.footprints(bucket, Interval::M5);
        let (hit, phase) = tape.impacts(0., now).next().unwrap();
        let cue =
            FlowCue::from_trade(hit.print, &aggregate.times, bucket, Interval::M5, phase).unwrap();
        assert!(aggregate.bars[cue.index].levels().contains_key(&cue.price));
        assert_eq!(cue.side, Aggressor::Sell);
        assert_eq!(cue.quantity, hit.print.quantity);
        assert_eq!(
            cue.trade_readout(cue.quantity, "BTC"),
            format!("主动卖 {} BTC", quantity_readout(hit.print.quantity))
        );
    }

    #[test]
    fn live_cue_uses_trade_time_and_the_same_bucket_as_the_footprint() {
        let now = Instant::now();
        let tape = Tape::demo(0, super::super::PreviewStep::Trigger, now);
        let (hit, _) = tape.impacts(0., now).next().unwrap();
        let start = hit.print.bar_time(Interval::M5);
        let bucket = Pair::BTC.footprint_ticks(25, None);
        let aggregate = tape.footprints(bucket, Interval::M5);
        let (bars, times) = (&aggregate.bars, &aggregate.times);
        let cue = FlowCue::from_trade(hit.print, times, bucket, Interval::M5, 0.).unwrap();
        assert_eq!(times[cue.index], start);
        assert!(bars[cue.index].levels()[&cue.price].buy >= hit.print.quantity);
        assert_eq!(cue.side_index(), 1);

        let mut print = hit.print;
        print.time = start - 1;
        let previous =
            FlowCue::from_trade(print, &[start - 300_000, start], bucket, Interval::M5, 0.)
                .unwrap();
        assert_eq!(previous.index, 0);
        assert!(FlowCue::from_trade(print, &[start], bucket, Interval::M5, 0.).is_none());
    }

    #[test]
    fn price_aggregation_keeps_delta_and_total_volume() {
        let fine = fixture(TIMES.len(), 50);
        let coarse = fixture(TIMES.len(), 200);
        for (fine, coarse) in fine.iter().zip(&coarse) {
            assert!((fine.totals().buy - coarse.totals().buy).abs() < 1e-9);
            assert!((fine.totals().sell - coarse.totals().sell).abs() < 1e-9);
            assert!(fine.levels().len() >= coarse.levels().len());
        }
    }
}
