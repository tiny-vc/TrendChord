use super::theme::rgb;
use super::{
    chart_view::TimeRail,
    feed_ui::{self, Stage},
};
use std::{
    borrow::Cow,
    cell::RefCell,
    num::NonZeroU64,
    rc::Rc,
    sync::{Arc, Weak},
    time::Instant,
};

use gpui::{
    Bounds, ContentMask, Context, Div, Pixels, Point, Window, canvas, div, linear_color_stop,
    linear_gradient, point, prelude::*, px, size,
};
use price_action::order_flow::depth_metrics;

use super::depth_feed::{
    BookSide, DISPLAY_LEVELS, DepthChange, Frame, HISTORY_MS, HeatLevel, price_label, quote_price,
};
use super::instruments::Instrument;
use super::{
    DOWN, EDGE, ICE, INK, Icon, MUTED, Motion, PANEL, TEXT, Terminal, ToolHint, UP, axis_label,
    chart_event_label, display_clock, fit_axis_label, rect, shape_label, status_label, stroke,
    tint, zone_label,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum DepthView {
    Ladder,
    Heatmap,
}

impl DepthView {
    pub const ALL: [Self; 2] = [Self::Ladder, Self::Heatmap];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ladder => tr!("买卖深度", "Bid / ask depth"),
            Self::Heatmap => tr!("历史热力图", "Historical heatmap"),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Ladder => Icon::DepthLadder,
            Self::Heatmap => Icon::Heatmap,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct DepthSettings {
    pub view: DepthView,
    pub ladder_rows: usize,
    pub heat_seconds: u64,
    pub heat_multiplier: u64,
}

impl Default for DepthSettings {
    fn default() -> Self {
        Self {
            view: DepthView::Ladder,
            ladder_rows: 16,
            heat_seconds: HISTORY_MS / 1000,
            heat_multiplier: 1,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum State {
    #[default]
    Syncing,
    Live,
    Demo(Instant),
    Retrying,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PriceRows {
    min: u64,
    count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PriceLayout {
    step: u64,
    seconds: u64,
    width: u32,
    height: u32,
}

#[derive(Default)]
struct HeatViewState {
    scope: Option<Instrument>,
    scale: Option<(u64, f64)>,
    drawn: Option<(PriceLayout, PriceRows)>,
    history: Option<CachedHeat>,
}

struct CachedHeat {
    frame: Weak<Frame>,
    step: u64,
    seconds: u64,
    prepared: Rc<HeatHistory>,
}

struct HeatHistory {
    first: usize,
    grouped: Option<Vec<Vec<HeatLevel>>>,
    low: u64,
    high: u64,
}

impl HeatHistory {
    fn levels<'a>(&'a self, frame: &'a Frame, index: usize) -> &'a [HeatLevel] {
        self.grouped.as_ref().map_or_else(
            || frame.history[self.first + index].levels.as_slice(),
            |levels| levels[index].as_slice(),
        )
    }
}

#[derive(Clone, Default)]
pub(super) struct HeatmapView(Rc<RefCell<HeatViewState>>);

impl HeatmapView {
    pub(super) fn bind(&self, scope: Option<Instrument>) {
        let mut state = self.0.borrow_mut();
        if state.scope != scope {
            *state = HeatViewState {
                scope,
                ..Default::default()
            };
        }
    }

    pub(super) fn recalibrate(&self) {
        self.0.borrow_mut().scale = None;
    }

    fn saturation(&self, step: u64, levels: &[HeatLevel]) -> f64 {
        let mut state = self.0.borrow_mut();
        if let Some((prior_step, value)) = state.scale
            && prior_step == step
        {
            return value;
        }
        let mut sizes: Vec<_> = levels
            .iter()
            .flat_map(|level| [level.bid, level.ask])
            .filter(|size| *size > 0. && size.is_finite())
            .collect();
        if sizes.is_empty() {
            return 1.;
        }
        let rank = (sizes.len() * 9).div_ceil(10) - 1;
        let (_, percentile, _) = sizes.select_nth_unstable_by(rank, f64::total_cmp);
        let saturation = (*percentile * 2.).clamp(f64::MIN_POSITIVE, f64::MAX);
        state.scale = Some((step, saturation));
        saturation
    }

    fn price_rows(&self, layout: PriceLayout, automatic: PriceRows, hovering: bool) -> PriceRows {
        let mut state = self.0.borrow_mut();
        let rows = state
            .drawn
            .filter(|(prior, _)| hovering && *prior == layout)
            .map_or(automatic, |(_, rows)| rows);
        state.drawn = Some((layout, rows));
        rows
    }

    fn history(&self, frame: &Arc<Frame>, step: u64, seconds: u64, mid: u64) -> Rc<HeatHistory> {
        let mut state = self.0.borrow_mut();
        let frame_key = Arc::downgrade(frame);
        if let Some(cache) = &state.history
            && cache.frame.ptr_eq(&frame_key)
            && cache.step == step
            && cache.seconds == seconds
        {
            return Rc::clone(&cache.prepared);
        }
        let start = frame.time.saturating_sub(seconds * 1000);
        let first_in_range = frame.history.partition_point(|sample| sample.time < start);
        let first = first_in_range
            .checked_sub(1)
            .filter(|&index| observed_end(frame.history[index].time, frame.time) > start)
            .unwrap_or(first_in_range);
        let samples = &frame.history[first..];
        let grouped = (frame.heat_step != step).then(|| {
            samples
                .iter()
                .map(|sample| heat_levels(&sample.levels, frame.heat_step, step).into_owned())
                .collect::<Vec<_>>()
        });
        let (low, high) =
            samples
                .iter()
                .enumerate()
                .fold((mid, mid), |(low, high), (i, sample)| {
                    let levels = grouped
                        .as_ref()
                        .map_or(sample.levels.as_slice(), |levels| &levels[i]);
                    levels
                        .first()
                        .zip(levels.last())
                        .map_or((low, high), |(first, last)| {
                            (low.min(first.price_ticks), high.max(last.price_ticks))
                        })
                });
        let prepared = Rc::new(HeatHistory {
            first,
            grouped,
            low,
            high,
        });
        state.history = Some(CachedHeat {
            frame: frame_key,
            step,
            seconds,
            prepared: Rc::clone(&prepared),
        });
        prepared
    }
}

#[derive(Clone, Copy)]
struct HeatPaint<'a> {
    view: &'a HeatmapView,
    saturation: f64,
    hovered: bool,
}

pub(super) fn panel(
    data: Option<Arc<Frame>>,
    state: State,
    settings: DepthSettings,
    motion: Motion,
    placeholders: bool,
    heatmap_view: &HeatmapView,
    cx: &mut Context<Terminal>,
) -> Div {
    let (glyph, color, label) = match state {
        State::Syncing => (Icon::Sync, MUTED, tr!("盘口同步中", "Syncing order book")),
        State::Live => (Icon::Live, UP, tr!("盘口实时", "Live order book")),
        State::Demo(_) => (Icon::DepthLadder, ICE, tr!("盘口观测", "Book observation")),
        State::Retrying => (
            Icon::Retry,
            0xffcb79,
            tr!("盘口断线 · 重试中", "Book disconnected · retrying"),
        ),
    };
    let status = div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .text_size(px(10.))
        .child(status_label(glyph, color, label))
        .when_some(data.as_ref(), |row, frame| {
            row.child(div().text_color(rgb(MUTED)).child(format!(
                "{} {}{}",
                display_clock(frame.time, true),
                zone_label(),
                if matches!(state, State::Live | State::Demo(_)) {
                    ""
                } else {
                    tr!(" · 上次观测", " · last observed")
                }
            )))
        });
    let Some(data) = data else {
        let (stage, detail) = if state == State::Retrying {
            (
                Stage::Retrying,
                tr!(
                    "重连后重新校准订单簿",
                    "Resyncs the order book after reconnecting"
                ),
            )
        } else {
            (
                Stage::Resyncing,
                tr!(
                    "正在校准深度快照与实时盘口序号",
                    "Aligning the snapshot and live order book sequence"
                ),
            )
        };
        return div().size_full().flex().flex_col().child(feed_ui::empty(
            stage,
            label,
            detail,
            placeholders,
        ));
    };
    let now = match state {
        State::Demo(now) => now,
        _ => Instant::now(),
    };
    let cue = if motion != Motion::Off && matches!(state, State::Live | State::Demo(_)) {
        data.last_change.and_then(|change| {
            change.phase(now).map(|phase| DepthPulse {
                change,
                phase,
                motion,
            })
        })
    } else {
        None
    };
    let microprice = microprice_row(&data);
    let saturation = if settings.view == DepthView::Heatmap {
        let step = data.heat_step * settings.heat_multiplier;
        data.history.last().map_or(1., |sample| {
            heatmap_view.saturation(step, &heat_levels(&sample.levels, data.heat_step, step))
        })
    } else {
        1.
    };
    let heatmap_view = heatmap_view.clone();
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(status)
        .when_some(microprice, |panel, row| panel.child(row))
        .when(settings.view == DepthView::Heatmap, |panel| {
            panel.child(
                div()
                    .px_2()
                    .pb_1()
                    .flex()
                    .flex_wrap()
                    .gap_x_2()
                    .text_size(px(10.))
                    .child(div().text_color(rgb(UP)).child(tr!("买盘", "Bids")))
                    .child(div().text_color(rgb(DOWN)).child(tr!("卖盘", "Asks")))
                    .child(div().text_color(rgb(ICE)).child(tr!("中间价", "Midprice")))
                    .when(
                        data.history.first().is_some_and(|sample| sample.restored),
                        |row| {
                            row.child(
                                div()
                                    .text_color(rgb(MUTED))
                                    .child(tr!("含本地历史", "Includes local history")),
                            )
                        },
                    )
                    .child(heat_legend(saturation, data.pair.base())),
            )
        })
        .child(
            div()
                .id("book-chart")
                .flex_1()
                .min_h(px(0.))
                .overflow_hidden()
                .on_mouse_move(cx.listener(|_, _: &gpui::MouseMoveEvent, _, cx| cx.notify()))
                .on_hover(cx.listener(|_, _: &bool, _, cx| cx.notify()))
                .child(
                    canvas(
                        |bounds, window, _| {
                            window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal)
                        },
                        move |bounds, hitbox, window, cx| {
                            let width = f32::from(bounds.size.width);
                            let height = f32::from(bounds.size.height);
                            rect(window, bounds.origin, width, height, rgb(INK));
                            if width < 120. || height < 57. {
                                return;
                            }
                            match settings.view {
                                DepthView::Ladder => {
                                    ladder(&data, settings, bounds, cue, window, cx)
                                }
                                DepthView::Heatmap => {
                                    let heat = HeatPaint {
                                        view: &heatmap_view,
                                        saturation,
                                        hovered: hitbox.is_hovered(window),
                                    };
                                    heatmap(&data, settings, bounds, cue, heat, window, cx)
                                }
                            }
                        },
                    )
                    .size_full(),
                ),
        )
}

fn heat_alpha(quantity: f64, saturation: f64) -> u8 {
    let normalized = (quantity / saturation).clamp(0., 1.);
    let strength = (7. * normalized).ln_1p() / 8_f64.ln();
    (7. + 222. * strength.powf(1.28)) as u8
}

fn heat_legend(saturation: f64, unit: &str) -> Div {
    let digits = (2. - saturation.log10().floor()).clamp(0., 9.) as usize;
    div().child(
        div().id("heatmap-scale").flex().items_center().gap_1().flex_shrink_0()
            .tooltip(|_, cx| {
                cx.new(|_| ToolHint(tr!("同一色阶用于整段历史，左浅右亮，达到标记数量后饱和。可在盘口设置重新标定。", "One color scale covers the full window. Intensity rises with size and saturates at the marked amount. Rescale in Order Book Settings."))).into()
            })
            .child(div().flex().gap(px(1.)).children([0.08, 0.2, 0.5, 1.].into_iter()
                .map(|fraction| {
                    let alpha = heat_alpha(saturation * fraction, saturation);
                    div().w(px(7.)).h(px(10.)).flex().flex_col()
                        .child(div().h(px(5.)).bg(tint(DOWN, alpha)))
                        .child(div().h(px(5.)).bg(tint(UP, alpha)))
                })))
            .child(div().text_color(rgb(MUTED)).child(format!("≥{saturation:.digits$} {unit}"))),
    )
}

fn microprice_row(frame: &Frame) -> Option<Div> {
    let bid = frame.bids.first()?.price_ticks as f64;
    let metrics = depth_metrics(&frame.bids, &frame.asks, NonZeroU64::new(1)?)?;
    let price = quote_price(metrics.microprice_ticks);
    let location =
        ((metrics.microprice_ticks - bid) / metrics.spread_ticks as f64).clamp(0., 1.) as f32;
    Some(
        div().child(
            div()
                .id("depth-microprice")
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .pb_1()
                .text_size(px(10.))
                .text_color(rgb(TEXT))
                .tooltip(|_, cx| {
                    cx.new(|_| ToolHint(tr!("最优买卖价按对侧挂单量加权，标记显示微价格在价差内的位置", "Best bid and ask weighted by opposite-side size. The marker shows the microprice inside the spread.")))
                        .into()
                })
                .child(if price < 1. {
                    tr_format!("微价格 {price:.8}", "Microprice {price:.8}")
                } else {
                    tr_format!("微价格 {price:.4}", "Microprice {price:.4}")
                })
                .child(
                    div().w(px(58.)).h(px(10.)).flex_shrink_0().child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                let at = |x, y| bounds.origin + point(px(x), px(y));
                                rect(window, at(2., 4.), 27., 2., tint(UP, 148));
                                rect(window, at(29., 4.), 27., 2., tint(DOWN, 148));
                                rect(window, at(29., 2.), 1., 6., rgb(MUTED));
                                let center = 2. + 54. * location;
                                rect(window, at(center - 1., 1.), 2., 8., rgb(ICE));
                            },
                        )
                        .size_full(),
                    ),
                ),
        ),
    )
}

#[derive(Clone, Copy)]
struct DepthPulse {
    change: DepthChange,
    phase: f32,
    motion: Motion,
}

impl DepthPulse {
    fn fade(self) -> f32 {
        1. - self.phase.powf(1.55)
    }
}

fn change_color(side: BookSide) -> u32 {
    match side {
        BookSide::Bid => UP,
        BookSide::Ask => DOWN,
    }
}

fn change_label(change: DepthChange) -> &'static str {
    match (change.side, change.quantity > 0.) {
        (BookSide::Bid, true) => tr!("买盘挂单增加", "Bid size increased"),
        (BookSide::Bid, false) => tr!("买盘挂单减少", "Bid size decreased"),
        (BookSide::Ask, true) => tr!("卖盘挂单增加", "Ask size increased"),
        (BookSide::Ask, false) => tr!("卖盘挂单减少", "Ask size decreased"),
    }
}

fn row_pulse(window: &mut Window, row: Bounds<Pixels>, pulse: DepthPulse) {
    let width = f32::from(row.size.width);
    let height = f32::from(row.size.height);
    let at = |x, y| row.origin + point(px(x), px(y));
    let color = change_color(pulse.change.side);
    let fade = pulse.fade();
    let increase = pulse.change.quantity > 0.;
    let outward = (pulse.change.side == BookSide::Ask) == increase;
    if pulse.motion == Motion::Full && width >= 80. {
        let progress = 1. - (1. - pulse.phase).powi(3);
        let direction = if outward { 90. } else { 270. };
        rect(
            window,
            row.origin,
            width,
            height,
            linear_gradient(
                direction,
                linear_color_stop(tint(color, (111. * fade) as u8), 0.),
                linear_color_stop(tint(color, 0), 1.),
            ),
        );
        let streak = (width - 6.) * (if outward { progress } else { 1. - progress });
        let trail = (width * 0.24).clamp(14., 90.);
        let left = if outward {
            (streak - trail).max(0.)
        } else {
            streak
        };
        let right = if outward {
            streak + 6.
        } else {
            (streak + trail).min(width)
        };
        rect(
            window,
            at(left, 1.),
            right - left,
            (height - 2.).max(1.),
            linear_gradient(
                if outward { 90. } else { 270. },
                linear_color_stop(tint(color, 0), 0.),
                linear_color_stop(tint(color, (150. * fade) as u8), 1.),
            ),
        );
        rect(
            window,
            at(streak.clamp(0., width - 6.), 1.),
            6.,
            (height - 2.).max(1.),
            tint(color, (170. * fade) as u8),
        );
        rect(
            window,
            at((streak + 2.).clamp(0., width - 1.), 1.),
            1.,
            (height - 2.).max(1.),
            tint(0xf1faff, (233. * fade) as u8),
        );
    }
    let key = tint(color, (211. * fade) as u8);
    if increase {
        for y in [0., (height - 1.).max(0.)] {
            rect(window, at(0., y), width, 1., key);
        }
    } else {
        for i in (0..width as usize).step_by(9) {
            let x = i as f32;
            for y in [0., (height - 1.).max(0.)] {
                rect(window, at(x, y), (width - x).min(5.), 1., key);
            }
        }
    }
}

fn heat_marker(window: &mut Window, center: Point<Pixels>, increase: bool, color: u32) {
    let step = px(2.);
    for (width, ink) in [(3.0, INK), (1.2, color)] {
        stroke(
            window,
            [center - point(step, px(0.)), center + point(step, px(0.))],
            width,
            rgb(ink),
        );
        if increase {
            stroke(
                window,
                [center - point(px(0.), step), center + point(px(0.), step)],
                width,
                rgb(ink),
            );
        }
    }
}

fn heat_pulse(window: &mut Window, center: Point<Pixels>, pulse: DepthPulse, margin: f32) {
    let fade = pulse.fade();
    let color = change_color(pulse.change.side);
    let progress = 1. - (1. - pulse.phase).powi(3);
    let outward = if pulse.change.quantity > 0. {
        progress
    } else {
        1. - progress
    };
    let ring = |radius: f32| {
        (0..=24).map(move |i| {
            let angle = std::f32::consts::TAU * i as f32 / 24.;
            center + point(px(radius * angle.cos()), px(radius * angle.sin()))
        })
    };
    let outer = match pulse.motion {
        Motion::Full => (margin - 9.).clamp(8., 45.),
        _ => 8.,
    };
    let radius = 4. + outer * outward;
    if pulse.motion == Motion::Full {
        let trail = (30. + 112. * progress).min(margin * 2.75);
        let head = center + point(px(8.), px(0.));
        let start = center - point(px(trail), px(0.));
        for (width, opacity, shade) in [(20., 50., color), (7., 145., color), (2., 220., ICE)] {
            stroke(
                window,
                [start, head],
                width,
                tint(shade, (opacity * fade) as u8),
            );
        }
        stroke(window, ring(radius), 8.0, tint(color, (45. * fade) as u8));
        stroke(window, ring(radius), 3.0, tint(color, (110. * fade) as u8));
        stroke(
            window,
            ring(4. + 12. * outward),
            1.,
            tint(ICE, (195. * fade) as u8),
        );
        let dash = 5. + radius;
        for (x, y) in [(dash, 0.), (-dash, 0.), (0., dash), (0., -dash)] {
            stroke(
                window,
                [
                    center + point(px(x * 0.8), px(y * 0.8)),
                    center + point(px(x), px(y)),
                ],
                1.5,
                tint(color, (220. * fade) as u8),
            );
        }
    }
    stroke(window, ring(radius), 1.3, tint(color, (220. * fade) as u8));
}

fn ladder(
    frame: &Frame,
    settings: DepthSettings,
    bounds: Bounds<Pixels>,
    pulse: Option<DepthPulse>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let at = |x, y| bounds.origin + point(px(x), px(y));
    let midpoint = width * 0.5;
    let pulse = pulse.map(|pulse| DepthPulse {
        motion: pulse.motion.limited(width < 275. || height < 160.),
        ..pulse
    });
    let mouse = window.mouse_position() - bounds.origin;
    let (mx, my) = (f32::from(mouse.x), f32::from(mouse.y));
    let top = 35.;
    let footer = if height >= 98. { 16. } else { 0. };
    let count = ((height - top - footer - 8.) / 15.).floor().max(1.) as usize;
    let count = count
        .min(settings.ladder_rows)
        .min(frame.bids.len())
        .min(frame.asks.len());
    if count == 0 {
        return;
    }
    let row_height = ((height - top - footer - 3.) / count as f32).min(23.);
    let bids = &frame.bids[..count];
    let asks = &frame.asks[..count];
    rect(
        window,
        at(midpoint, top),
        1.,
        height - top - footer,
        rgb(EDGE),
    );
    axis_label(window, cx, at(5., 19.), tr!("买盘", "Bids").into(), UP);
    axis_label(
        window,
        cx,
        at(midpoint + 5., 19.),
        tr!("卖盘", "Asks").into(),
        DOWN,
    );
    if let Some(metrics) = depth_metrics(
        &frame.bids,
        &frame.asks,
        NonZeroU64::new(DISPLAY_LEVELS as u64).unwrap(),
    ) {
        axis_label(
            window,
            cx,
            at(5., 3.),
            tr_format!(
                "价差 {} USDT",
                "Spread {} USDT",
                price_label(metrics.spread_ticks)
            )
            .into(),
            TEXT,
        );
        if width >= 235. {
            axis_label(
                window,
                cx,
                at(midpoint + 4., 3.),
                tr_format!(
                    "前 24 档差 {:+.0}%",
                    "Top 24 level imbalance {:+.0}%",
                    metrics.depth_imbalance * 100.
                )
                .into(),
                MUTED,
            );
        }
    }
    let max_volume = bids
        .iter()
        .chain(asks)
        .map(|level| level.quantity)
        .fold(0.0001, f64::max);
    for (side, levels) in [(BookSide::Bid, bids), (BookSide::Ask, asks)] {
        let color = change_color(side);
        let left = side as usize as f32 * midpoint;
        for (row, level) in levels.iter().enumerate() {
            let y = top + row as f32 * row_height;
            let hover = (left..left + midpoint).contains(&mx) && (y..y + row_height).contains(&my);
            let fill = (level.quantity / max_volume) as f32 * (midpoint - 2.);
            let start = if side == BookSide::Bid {
                midpoint - 1. - fill
            } else {
                left + 1.
            };
            rect(
                window,
                at(start, y + 1.),
                fill,
                (row_height - 2.).max(1.),
                tint(color, if hover { 145 } else { 77 }),
            );
            rect(
                window,
                at(left, y + row_height - 1.),
                midpoint,
                1.,
                tint(EDGE, 160),
            );
            let active_pulse = pulse.filter(|pulse| {
                pulse.change.side == side && pulse.change.price_ticks == level.price_ticks
            });
            if let Some(pulse) = active_pulse {
                let row = Bounds::new(
                    at(left + 1., y + 1.),
                    size(px(midpoint - 2.), px((row_height - 2.).max(1.))),
                );
                row_pulse(window, row, pulse);
            }
            if hover {
                rect(window, at(left, y), midpoint, 1., tint(color, 230));
            }
            let label_y = y + (row_height - 12.) * 0.5;
            let highlighted = hover || active_pulse.is_some();
            let price = super::shape_label(
                window,
                price_label(level.price_ticks).into(),
                if row == 0 { color } else { TEXT },
                px(10.),
            );
            if row == 0 || highlighted {
                rect(
                    window,
                    at(left + 3., label_y),
                    f32::from(price.width) + 3.,
                    12.,
                    tint(INK, 225),
                );
            }
            let _ = price.paint(at(left + 4., label_y), px(12.), window, cx);
            if midpoint >= 105. && row_height >= 12. {
                let quantity = super::shape_label(
                    window,
                    format!("{:.4}", level.quantity).into(),
                    TEXT,
                    px(10.),
                );
                let qty_width = f32::from(quantity.width);
                let x = left + midpoint - qty_width - 6.;
                if x >= left + f32::from(price.width) + 10. {
                    if highlighted {
                        rect(
                            window,
                            at(x - 1., label_y),
                            qty_width + 3.,
                            12.,
                            tint(INK, 225),
                        );
                    }
                    let _ = quantity.paint(at(x, label_y), px(12.), window, cx);
                }
            }
            if hover {
                rect(window, at(0., 0.), width, 18., rgb(PANEL));
                axis_label(
                    window,
                    cx,
                    at(5., 3.),
                    format!(
                        "{} USDT · {:.4} {}",
                        price_label(level.price_ticks),
                        level.quantity,
                        frame.pair.base()
                    )
                    .into(),
                    TEXT,
                );
            }
        }
    }
    if footer > 0. {
        let top = height - footer;
        rect(window, at(0., top), width, footer, rgb(PANEL));
        rect(window, at(0., top), width, 1., rgb(EDGE));
        if let Some(pulse) = pulse.filter(|pulse| {
            let levels = if pulse.change.side == BookSide::Bid {
                bids
            } else {
                asks
            };
            !levels
                .iter()
                .any(|level| level.price_ticks == pulse.change.price_ticks)
        }) {
            let row = Bounds::new(at(1., top + 1.), size(px(width - 2.), px(footer - 2.)));
            row_pulse(
                window,
                row,
                DepthPulse {
                    motion: Motion::Reduced,
                    ..pulse
                },
            );
        }
        if let Some(change) = frame
            .last_change
            .filter(|change| frame.time.saturating_sub(change.time) <= 15_000)
        {
            let text = if width >= 236. {
                format!(
                    "{} · {} · {:+.4} {}",
                    change_label(change),
                    price_label(change.price_ticks),
                    change.quantity,
                    frame.pair.base()
                )
            } else {
                format!("{} {:+.3}", change_label(change), change.quantity)
            };
            axis_label(
                window,
                cx,
                at(5., top + 2.),
                text.into(),
                change_color(change.side),
            );
        } else {
            axis_label(
                window,
                cx,
                at(5., top + 2.),
                tr_format!("挂单数量 · {}", "Order size · {}", frame.pair.base()).into(),
                MUTED,
            );
        }
    }
}

fn observed_end(time: u64, next: u64) -> u64 {
    next.min(time.saturating_add(1_000))
}

fn heat_levels(levels: &[HeatLevel], base: u64, step: u64) -> Cow<'_, [HeatLevel]> {
    if base == step {
        return Cow::Borrowed(levels);
    }
    let grouped = levels
        .chunk_by(|left, right| left.price_ticks / step == right.price_ticks / step)
        .map(|rows| HeatLevel {
            price_ticks: rows[0].price_ticks / step * step,
            bid: rows.iter().map(|level| level.bid).sum(),
            ask: rows.iter().map(|level| level.ask).sum(),
        })
        .collect();
    Cow::Owned(grouped)
}

fn portion(quantity: f64, opposite: f64) -> f32 {
    match (quantity > 0., opposite > 0.) {
        (false, _) => 0.,
        (true, true) => 0.5,
        (true, false) => 1.,
    }
}

fn heatmap(
    frame: &Arc<Frame>,
    settings: DepthSettings,
    bounds: Bounds<Pixels>,
    pulse: Option<DepthPulse>,
    heat: HeatPaint<'_>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if height < 58. {
        return;
    }
    let at = |x, y| bounds.origin + point(px(x), px(y));
    let mouse = window.mouse_position() - bounds.origin;
    let (mx, my) = (f32::from(mouse.x), f32::from(mouse.y));
    let newest = frame.time;
    let Some(current) = frame.history.last() else {
        return;
    };
    let duration = settings.heat_seconds * 1000;
    let start = newest.saturating_sub(duration);
    let step = frame.heat_step * settings.heat_multiplier;
    let mid = current.midpoint_ticks as u64 / step * step;
    let history = heat.view.history(frame, step, settings.heat_seconds, mid);
    let samples = &frame.history[history.first..];
    let quote = shape_label(window, price_label(mid).into(), MUTED, px(10.));
    let rail = (f32::from(quote.width) + 12.).clamp(50., (width * 0.42).clamp(50., 84.));
    let plot = (width - rail).max(1.);
    let bottom = height - 18.;
    let top = 26.;
    let pulse = pulse.map(|pulse| DepthPulse {
        motion: pulse.motion.limited(plot < 230. || bottom - top < 125.),
        ..pulse
    });
    let max_rows = (((bottom - top) / 8.) as usize).clamp(3, 56);
    let (low, high) = (history.low, history.high);
    let used_rows = (high - low) / step + 1;
    let row_count = (used_rows.saturating_add(4) as usize).clamp(max_rows.min(9), max_rows);
    let min = if used_rows <= row_count as u64 {
        low.saturating_sub((row_count as u64 - used_rows) / 2 * step)
    } else {
        mid.saturating_sub(row_count as u64 / 2 * step)
    };
    let hovering = heat.hovered && (0. ..plot).contains(&mx) && (top..bottom).contains(&my);
    let PriceRows {
        min,
        count: row_count,
    } = heat.view.price_rows(
        PriceLayout {
            step,
            seconds: settings.heat_seconds,
            width: width.round() as u32,
            height: height.round() as u32,
        },
        PriceRows {
            min,
            count: row_count,
        },
        hovering,
    );
    let max = min + (row_count as u64 - 1) * step;
    let row_height = ((bottom - top) / row_count as f32).min(16.);
    let grid_top = top + (bottom - top - row_height * row_count as f32) / 2.;
    let grid_bottom = grid_top + row_height * row_count as f32;
    let margin = (plot * 0.09).clamp(24., 56.);
    let history_width = (plot - margin).max(1.);
    let x = |time: u64| {
        time.saturating_sub(start).min(duration) as f32 / duration as f32 * history_width
    };
    let y = |price: u64| grid_top + ((max as f64 - price as f64) / step as f64) as f32 * row_height;
    let label_step = row_count
        .div_ceil(5)
        .max((17. / row_height).ceil() as usize);
    rect(window, at(plot, 0.), rail, height, rgb(PANEL));
    if history_width >= 320. {
        for quarter in 1..4 {
            let time = start + duration * quarter / 4;
            let position = x(time);
            rect(window, at(position, top), 1., bottom - top, tint(EDGE, 110));
        }
    }
    for row in (0..row_count).step_by(label_step) {
        let level = max - row as u64 * step;
        let yy = y(level) + row_height;
        if yy + 14. > bottom {
            break;
        }
        rect(window, at(0., yy), plot, 1., tint(EDGE, 130));
        if let Some(label) = fit_axis_label(window, price_label(level), MUTED, rail - 7.) {
            let _ = label.paint(at(plot + 4., yy), px(14.), window, cx);
        }
    }
    // Index the heat band once in GPUI's scene. Its quads paint in insertion order.
    let band_bounds = Bounds::new(at(0., top), size(px(history_width + 1.), px(bottom - top)));
    let (covered, first_observation, hover) = window.paint_layer(band_bounds, |window| {
        let mut covered = 0;
        let mut first_observation = None;
        let mut hover = None;
        let band = (row_height - 1.).max(1.);
        for (index, sample) in samples.iter().enumerate() {
            let levels = history.levels(frame, index);
            let begin = sample.time.max(start);
            let following = samples.get(index + 1);
            let next = following.map_or(newest, |sample| sample.time);
            let end = if following.is_some_and(|sample| sample.starts_segment) {
                sample.time
            } else {
                observed_end(sample.time, next)
            };
            let left = x(begin);
            let right = x(end);
            let span = (right - left).max(1.);
            if end < next {
                rect(
                    window,
                    at(right, top),
                    x(next) - right,
                    bottom - top,
                    tint(EDGE, 70),
                );
            }
            covered += end.saturating_sub(begin);
            first_observation.get_or_insert(left);
            let sample_hover = hovering
                && (left..left + span).contains(&mx)
                && (grid_top..grid_bottom).contains(&my);
            if sample_hover {
                let row = ((my - grid_top) / row_height) as u64;
                let price = max - row.min(row_count as u64 - 1) * step;
                let entry = levels
                    .binary_search_by_key(&price, |level| level.price_ticks)
                    .ok()
                    .map(|index| &levels[index]);
                hover = Some((
                    sample.time,
                    price,
                    entry.map(|level| (level.bid, level.ask)),
                    sample
                        .change
                        .filter(|change| change.price_ticks / step * step == price),
                ));
            }
            let first_visible = levels.partition_point(|level| level.price_ticks < min);
            let past_visible = levels.partition_point(|level| level.price_ticks <= max);
            for level in &levels[first_visible..past_visible] {
                let yy = y(level.price_ticks);
                let ask_height = band * portion(level.ask, level.bid);
                let bid_height = band * portion(level.bid, level.ask);
                if ask_height > 0. {
                    rect(
                        window,
                        at(left, yy),
                        span,
                        ask_height,
                        tint(DOWN, heat_alpha(level.ask, heat.saturation)),
                    );
                }
                if bid_height > 0. {
                    rect(
                        window,
                        at(left, yy + ask_height),
                        span,
                        bid_height,
                        tint(UP, heat_alpha(level.bid, heat.saturation)),
                    );
                }
            }
        }
        (covered, first_observation, hover)
    });
    if let Some(left) = first_observation.filter(|left| *left > 5.) {
        for row in (top as usize..bottom as usize).step_by(8) {
            rect(
                window,
                at(left, row as f32),
                1.,
                4_f32.min(bottom - row as f32),
                tint(MUTED, 145),
            );
        }
        if left >= 85. {
            axis_label(
                window,
                cx,
                at(5., (top + bottom) * 0.5 - 7.),
                tr!("暂无历史观测", "No historical observations").into(),
                MUTED,
            );
        }
    }
    let covered = covered.min(duration).div_ceil(1000);
    let position = |change: DepthChange| {
        let bucket = change.price_ticks / step * step;
        if !(min..=max).contains(&bucket) || !(start..=newest).contains(&change.time) {
            return None;
        }
        let sides = samples
            .binary_search_by_key(&change.time, |sample| sample.time)
            .ok()
            .and_then(|index| {
                let levels = history.levels(frame, index);
                levels
                    .binary_search_by_key(&bucket, |level| level.price_ticks)
                    .ok()
                    .map(|index| &levels[index])
            });
        let side_y = match (
            sides.is_some_and(|level| level.ask > 0. && level.bid > 0.),
            change.side,
        ) {
            (true, BookSide::Ask) => 0.25,
            (true, BookSide::Bid) => 0.75,
            _ => 0.5,
        };
        Some(at(x(change.time), y(bucket) + side_y * row_height))
    };
    let plot_bounds = Bounds::new(at(0., top), size(px(plot), px(bottom - top)));
    let visible_pulse =
        pulse.and_then(|pulse| position(pulse.change).map(|center| (pulse, center)));
    window.with_content_mask(
        Some(ContentMask {
            bounds: plot_bounds,
        }),
        |window| {
            let mut rightmost = f32::INFINITY;
            for change in samples
                .iter()
                .rev()
                .filter_map(|sample| sample.change)
                .take(16)
            {
                if let Some(center) = position(change) {
                    let x = f32::from(center.x);
                    if rightmost - x >= 7. {
                        heat_marker(
                            window,
                            center,
                            change.quantity > 0.,
                            change_color(change.side),
                        );
                        rightmost = x;
                    }
                }
            }
            if let Some((pulse, center)) = visible_pulse {
                heat_pulse(window, center, pulse, margin);
            }
        },
    );
    let trace = samples
        .chunk_by(|before, after| {
            !after.starts_segment && after.time.saturating_sub(before.time) <= 1_000
        })
        .filter(|run| run.len() > 1);
    window.with_content_mask(
        Some(ContentMask {
            bounds: Bounds::new(at(0., grid_top), size(px(plot), px(grid_bottom - grid_top))),
        }),
        |window| {
            for run in trace {
                let points = run.iter().map(|sample| {
                    at(
                        x(sample.time).min(plot - 1.),
                        y(sample.midpoint_ticks as u64) + row_height,
                    )
                });
                stroke(window, points, 1.4, tint(ICE, 206));
            }
        },
    );
    if !hovering && let Some((pulse, center)) = visible_pulse {
        let change = pulse.change;
        let side = match change.side {
            BookSide::Bid => tr!("买", "Bid"),
            BookSide::Ask => tr!("卖", "Ask"),
        };
        chart_event_label(
            window,
            cx,
            plot_bounds,
            center,
            format!("{side} {:+.4} {}", change.quantity, frame.pair.base()),
            change_color(change.side),
        );
    }
    rect(window, at(plot, 0.), 1., height, rgb(EDGE));
    rect(window, at(0., bottom), plot, 1., rgb(EDGE));
    let mut ticks = TimeRail::new(plot);
    for time in [newest, start].into_iter().chain(
        (1..4)
            .filter(|_| history_width >= 320.)
            .map(|quarter| start + duration * quarter / 4),
    ) {
        let label = shape_label(window, display_clock(time, true).into(), MUTED, px(10.));
        if let Some(x) = ticks.place(x(time), f32::from(label.width)) {
            let _ = label.paint(at(x, bottom + 2.), px(14.), window, cx);
        }
    }
    let mut second_line_width = 0.;
    if let Some((time, price, quantity, change)) = hover {
        let yy = y(price);
        rect(window, at(0., yy), plot, 1., tint(ICE, 155));
        rect(window, at(mx, top), 1., bottom - top, tint(ICE, 155));
        let qty = quantity.map_or_else(
            || tr!("该价档无观测挂单", "No observed orders at this price").to_string(),
            |(bid, ask)| {
                tr_format!(
                    "买 {bid:.3} · 卖 {ask:.3} {}",
                    "Bid {bid:.3} · ask {ask:.3} {}",
                    frame.pair.base()
                )
            },
        );
        if let Some(label) = fit_axis_label(
            window,
            format!(
                "{} · {} USDT",
                display_clock(time, true),
                price_label(price)
            ),
            ICE,
            width - 8.,
        ) {
            let _ = label.paint(at(4., 0.), px(14.), window, cx);
            let next = f32::from(label.width) + 14.;
            if let Some(change) = change
                && let Some(label) = fit_axis_label(
                    window,
                    format!("{} {:+.3}", change_label(change), change.quantity),
                    change_color(change.side),
                    width - next - 4.,
                )
            {
                let _ = label.paint(at(next, 0.), px(14.), window, cx);
            }
        }
        if let Some(label) = fit_axis_label(window, qty, TEXT, width - 8.) {
            second_line_width = f32::from(label.width) + 4.;
            let _ = label.paint(at(4., 13.), px(14.), window, cx);
        }
    } else if let Some(pulse) = pulse {
        axis_label(
            window,
            cx,
            at(4., 2.),
            format!(
                "{} · {:+.4} {}",
                change_label(pulse.change),
                pulse.change.quantity,
                frame.pair.base()
            )
            .into(),
            change_color(pulse.change.side),
        );
        let price = shape_label(
            window,
            format!("{} USDT", price_label(pulse.change.price_ticks)).into(),
            TEXT,
            px(10.),
        );
        second_line_width = f32::from(price.width) + 4.;
        let _ = price.paint(at(4., 14.), px(14.), window, cx);
    } else {
        axis_label(
            window,
            cx,
            at(4., 4.),
            tr_format!(
                "挂单热力 · 每档 {} USDT",
                "Liquidity heatmap · {} USDT per step",
                price_label(step)
            )
            .into(),
            MUTED,
        );
    }
    let report = shape_label(
        window,
        tr_format!(
            "{}覆盖 {covered}/{} 秒",
            "{}Coverage {covered}/{} s",
            if hovering {
                tr!("锁价 · ", "Price locked · ")
            } else {
                ""
            },
            settings.heat_seconds
        )
        .into(),
        MUTED,
        px(10.),
    );
    let report_x = plot - f32::from(report.width) - 4.;
    if report_x >= second_line_width + 10. {
        let _ = report.paint(at(report_x, 13.), px(14.), window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coarser_heatmap_buckets_sum_both_sides_separately() {
        let fine = [
            HeatLevel {
                price_ticks: 100,
                bid: 1.,
                ask: 0.,
            },
            HeatLevel {
                price_ticks: 105,
                bid: 2.,
                ask: 3.,
            },
            HeatLevel {
                price_ticks: 110,
                bid: 0.,
                ask: 4.,
            },
        ];
        let coarse = heat_levels(&fine, 5, 10);
        assert_eq!(coarse.len(), 2);
        assert_eq!(
            (coarse[0].price_ticks, coarse[0].bid, coarse[0].ask),
            (100, 3., 3.)
        );
    }

    #[test]
    fn heatmap_leaves_unsampled_time_outside_the_observed_span() {
        assert_eq!(observed_end(5_000, 5_250), 5_250);
        assert_eq!(observed_end(5_000, 7_000), 6_000);
        assert_eq!(observed_end(7_000, 7_000), 7_000);
    }

    #[test]
    fn heat_history_reuses_the_same_snapshot_and_rebuilds_when_inputs_change() {
        let view = HeatmapView::default();
        let frames = Frame::dense_heat_replay(
            std::time::Instant::now(),
            crate::perpetual_feed::DEMO_START,
            1,
            90,
        );
        let frame = &frames[0];
        let step = frame.heat_step * 2;
        let prepared = view.history(frame, step, 90, 0);
        assert!(Rc::ptr_eq(&prepared, &view.history(frame, step, 90, 0)));
        let expected = heat_levels(&frame.history[prepared.first].levels, frame.heat_step, step);
        assert!(
            prepared
                .levels(frame, 0)
                .iter()
                .zip(expected.iter())
                .all(
                    |(actual, expected)| (actual.price_ticks, actual.bid, actual.ask)
                        == (expected.price_ticks, expected.bid, expected.ask)
                )
        );

        let shorter = view.history(frame, step, 30, 0);
        assert!(shorter.first > prepared.first);
        let native = view.history(frame, frame.heat_step, 30, 0);
        assert!(native.grouped.is_none());
        let next = view.history(&frames[1], frame.heat_step, 30, 0);
        assert!(!Rc::ptr_eq(&native, &next));
    }

    #[test]
    fn heat_color_stays_stable_when_a_wall_arrives_and_resets_on_explicit_recalibration() {
        let view = HeatmapView::default();
        let mut levels = [HeatLevel {
            price_ticks: 100,
            bid: 6.,
            ask: 4.,
        }; 10];
        levels[0].bid = 8_000.;
        let initial = view.saturation(5, &levels);
        assert_eq!(initial, 12.);
        levels.fill(HeatLevel {
            price_ticks: 100,
            bid: 22.,
            ask: 18.,
        });
        let stable = view.saturation(5, &levels);
        assert_eq!(heat_alpha(6., initial), heat_alpha(6., stable));
        view.recalibrate();
        assert_eq!(view.saturation(5, &levels), 44.);
        assert!(heat_alpha(6., initial) > heat_alpha(6., 44.));
        assert_eq!(heat_alpha(44., 44.), heat_alpha(8_000., 44.));
        levels[0].ask = 18_000.;
        assert_eq!(view.saturation(10, &levels), 44.);
    }

    #[test]
    fn pointer_holds_the_price_axis_until_leaving_or_changing_resolution() {
        let view = HeatmapView::default();
        let layout = PriceLayout {
            step: 5,
            seconds: 90,
            width: 400,
            height: 240,
        };
        let before = PriceRows {
            min: 100,
            count: 16,
        };
        let after = PriceRows {
            min: 120,
            count: 18,
        };
        assert_eq!(view.price_rows(layout, before, false), before);
        assert_eq!(view.price_rows(layout, after, true), before);
        assert_eq!(view.price_rows(layout, after, false), after);
        assert_eq!(
            view.price_rows(PriceLayout { step: 10, ..layout }, before, true),
            before
        );
    }
}
