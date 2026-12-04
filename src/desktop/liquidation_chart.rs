use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

use gpui::{
    Bounds, ClickEvent, ContentMask, Pixels, Point, Window, canvas, div, point, prelude::*, px,
    size,
};
use serde::{Deserialize, Serialize};

use super::{
    DOWN, EDGE, INK, MUTED, Motion, TEXT, UP, chart_event_label, display_clock, fit_axis_label,
    instruments::Pair,
    perpetual_feed::{DEMO_START, DEMO_WINDOW_MS, Data, LIQUIDATION_CAPACITY, Liquidation},
    rect, rgb, stroke, tint,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Timeline {
    Live,
    Demo(u64),
}

impl Timeline {
    pub const DEMO: Self = Self::Demo(DEMO_START);

    pub fn label(self, filter: Filter) -> String {
        match self {
            Self::Live => tr_format!("近 {} 分钟", "Last {} min", filter.minutes),
            Self::Demo(_) => tr!("10 秒", "10 s").into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Filter {
    pub minutes: u8,
    pub minimum_usdt: u32,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            minutes: 5,
            minimum_usdt: 0,
        }
    }
}

impl Filter {
    pub const WINDOWS: [u8; 3] = [1, 3, 5];
    pub const MINIMUMS: [u32; 4] = [0, 10_000, 50_000, 100_000];

    pub fn normalize(&mut self) {
        let defaults = Self::default();
        if !Self::WINDOWS.contains(&self.minutes) {
            self.minutes = defaults.minutes;
        }
        if !Self::MINIMUMS.contains(&self.minimum_usdt) {
            self.minimum_usdt = defaults.minimum_usdt;
        }
    }

    pub fn accepts(self, order: Liquidation) -> bool {
        order.notional() >= f64::from(self.minimum_usdt)
    }
}

pub(super) struct View {
    pub orders: Rc<[Liquidation]>,
    start: u64,
    end: u64,
    last_sample: u64,
    coverage: u64,
    observed_in_window: bool,
    timeline: Timeline,
}

impl View {
    pub fn new(data: &Data, timeline: Timeline, filter: Filter) -> Self {
        let mut orders: Vec<_> = data
            .liquidations
            .iter()
            .map(|record| record.order)
            .collect();
        orders.sort_by_key(|order| order.time);
        let last_sample = data
            .mark
            .map_or(0, |mark| mark.time)
            .max(orders.last().map_or(0, |order| order.time));
        let (start, end) = match timeline {
            Timeline::Live => (
                last_sample.saturating_sub(u64::from(filter.minutes) * 60_000),
                last_sample,
            ),
            Timeline::Demo(start) => (start, start + DEMO_WINDOW_MS),
        };
        let retained_from = (orders.len() >= LIQUIDATION_CAPACITY).then(|| orders[0].time);
        let coverage = data
            .stream_since
            .map_or(end, |since| since.max(retained_from.unwrap_or(0)));
        orders.retain(|order| (start..=end).contains(&order.time));
        let observed_in_window = !orders.is_empty();
        orders.retain(|&order| filter.accepts(order));
        Self {
            orders: orders.into(),
            start,
            end,
            last_sample,
            coverage,
            observed_in_window,
            timeline,
        }
    }

    pub fn covered_seconds(&self) -> u64 {
        self.end.saturating_sub(self.coverage.max(self.start)) / 1_000
    }

    pub fn impacts(&self, data: &Data, motion: Motion, now: Instant) -> Vec<(Liquidation, f32)> {
        if motion == Motion::Off {
            return Vec::new();
        }
        data.impacts(now)
            .filter(|(order, _)| self.orders.contains(order))
            .collect()
    }
}

pub fn style(order: Liquidation) -> (&'static str, u32) {
    if order.long {
        (tr!("多头强平", "Long liquidation"), DOWN)
    } else {
        (tr!("空头强平", "Short liquidation"), UP)
    }
}

fn bar_height(order: Liquidation, scale: f64, half: f32) -> f32 {
    (order.notional() / scale * f64::from(half)) as f32
}

#[derive(Clone)]
pub(super) struct Selection {
    orders: Vec<Liquidation>,
    index: usize,
}

impl Selection {
    pub fn current(&self) -> Liquidation {
        self.orders[self.index]
    }
    pub fn count(&self) -> usize {
        self.orders.len()
    }
    pub fn position(&self) -> usize {
        self.index + 1
    }
}

#[derive(Clone, Default)]
pub(super) struct Inspector(Rc<RefCell<Option<Selection>>>);

impl Inspector {
    pub fn selection(&self) -> Option<Selection> {
        self.0.borrow().clone()
    }
    pub fn order(&self) -> Option<Liquidation> {
        self.0.borrow().as_ref().map(Selection::current)
    }
    pub fn clear(&self) {
        self.0.borrow_mut().take();
    }

    pub fn select(&self, order: Liquidation) {
        *self.0.borrow_mut() = Some(Selection {
            orders: vec![order],
            index: 0,
        });
    }

    pub fn step(&self, direction: isize) {
        if let Some(selection) = self.0.borrow_mut().as_mut() {
            selection.index = (selection.index as isize + direction)
                .rem_euclid(selection.orders.len() as isize) as usize;
        }
    }
}

#[derive(Clone, Copy)]
struct Plot {
    bounds: Bounds<Pixels>,
    start: u64,
    end: u64,
    maximum: f64,
}

impl Plot {
    fn width(self) -> f32 {
        self.bounds.size.width.into()
    }
    fn top(self) -> f32 {
        35.
    }
    fn bottom(self) -> f32 {
        f32::from(self.bounds.size.height) - 19.
    }
    fn zero(self) -> f32 {
        (self.top() + self.bottom()) / 2.
    }
    fn bar_width(self) -> f32 {
        (self.width() / 82.).clamp(4., 10.)
    }
    fn x(self, time: u64) -> f32 {
        let fraction = (time.saturating_sub(self.start) as f64
            / self.end.saturating_sub(self.start).max(1) as f64)
            .clamp(0., 1.);
        12. + fraction as f32 * (self.width() - 34.)
    }
    fn y(self, order: Liquidation) -> f32 {
        let extent = bar_height(
            order,
            self.maximum,
            (self.zero() - self.top() - 16.).max(4.),
        )
        .max(2.);
        self.zero() + if order.long { extent } else { -extent }
    }

    fn pick(self, orders: &[Liquidation], cursor: Point<Pixels>) -> Option<Selection> {
        let cursor = cursor - self.bounds.origin;
        let (mx, my) = (f32::from(cursor.x), f32::from(cursor.y));
        if self.width() < 92.
            || !(0. ..self.width()).contains(&mx)
            || !(self.top()..self.bottom()).contains(&my)
        {
            return None;
        }
        let zero = self.zero();
        let nearest = orders
            .iter()
            .copied()
            .filter(|order| {
                let end = self.y(*order);
                (self.x(order.time) - mx).abs() <= self.bar_width() + 4.
                    && (zero.min(end) - 5. ..=zero.max(end) + 5.).contains(&my)
            })
            .min_by(|a, b| {
                let score = |order: Liquidation| {
                    (self.x(order.time) - mx).powi(2) + (self.y(order) - my).powi(2) * 0.12
                };
                score(*a).total_cmp(&score(*b))
            })?;
        let origin = orders.iter().position(|order| *order == nearest)?;
        let connected =
            |a: Liquidation, b: Liquidation| self.x(b.time) - self.x(a.time) <= self.bar_width();
        let mut left = origin;
        let mut right = origin;
        while left > 0 && connected(orders[left - 1], orders[left]) {
            left -= 1;
        }
        while right + 1 < orders.len() && connected(orders[right], orders[right + 1]) {
            right += 1;
        }
        Some(Selection {
            orders: orders[left..=right].iter().rev().copied().collect(),
            index: right - origin,
        })
    }
}

pub fn graph(
    view: &View,
    pair: Pair,
    decimals: usize,
    height: f32,
    motion: Motion,
    impacts: Vec<(Liquidation, f32)>,
    inspector: &Inspector,
) -> impl IntoElement {
    let View {
        start,
        end,
        last_sample,
        coverage,
        observed_in_window,
        timeline,
        ..
    } = *view;
    let orders = Rc::clone(&view.orders);
    let maximum = orders
        .iter()
        .map(|order| order.notional())
        .fold(1., f64::max);
    let click_orders = Rc::clone(&orders);
    let geometry = Rc::new(Cell::new(None::<Plot>));
    let click_geometry = Rc::clone(&geometry);
    let click_inspector = inspector.clone();
    let selected = inspector.order();
    div()
        .id("liquidation-timeline")
        .h(px(height))
        .flex_shrink_0()
        .overflow_hidden()
        .on_mouse_move(|_, window, _| window.refresh())
        .on_hover(|_, window, _| window.refresh())
        .on_click(move |event: &ClickEvent, window, _| {
            if let Some(group) = event
                .mouse_position()
                .and_then(|point| click_geometry.get()?.pick(&click_orders, point))
            {
                *click_inspector.0.borrow_mut() = Some(group);
                window.refresh();
            }
        })
        .child(
            canvas(
                move |bounds, _, _| {
                    let plot = Plot {
                        bounds,
                        start,
                        end,
                        maximum,
                    };
                    geometry.set(Some(plot));
                    plot
                },
                move |bounds, plot, window, cx| {
                    let width = plot.width();
                    if width < 92. {
                        return;
                    }
                    let top = plot.top();
                    let bottom = plot.bottom();
                    let zero = plot.zero();
                    let bar_width = plot.bar_width();
                    let at = |x, y| bounds.origin + point(px(x), px(y));
                    let x = |time| plot.x(time);
                    let y = |order| plot.y(order);
                    rect(window, bounds.origin, width, height, rgb(INK));
                    if coverage > start {
                        rect(
                            window,
                            at(0., top),
                            x(coverage),
                            bottom - top,
                            tint(MUTED, 25),
                        );
                        if coverage < end {
                            rect(
                                window,
                                at(x(coverage), top),
                                1.,
                                bottom - top,
                                tint(MUTED, 120),
                            );
                        }
                    }
                    if matches!(timeline, Timeline::Demo(_)) && last_sample < end {
                        rect(
                            window,
                            at(x(last_sample), top),
                            width - x(last_sample),
                            bottom - top,
                            tint(MUTED, 18),
                        );
                    }
                    for grid in [top, zero, bottom] {
                        rect(window, at(0., grid), width, 1., rgb(EDGE));
                    }
                    for tick in 0..=4 {
                        let time = start + end.saturating_sub(start) * tick / 4;
                        rect(window, at(x(time), top), 1., bottom - top, tint(EDGE, 140));
                    }
                    let group = plot.pick(&orders, window.mouse_position());
                    let hovered = group.as_ref().map(Selection::current);
                    let plot_bounds = Bounds::new(at(0., top), size(px(width), px(bottom - top)));
                    let motion = motion.limited(width < 260. || bottom - top < 105.);
                    window.with_content_mask(
                        Some(ContentMask {
                            bounds: plot_bounds,
                        }),
                        |window| {
                            let focused = hovered.or(selected);
                            for order in orders
                                .iter()
                                .copied()
                                .filter(|order| Some(*order) != focused)
                                .chain(focused.filter(|order| orders.contains(order)))
                            {
                                let (_, color) = style(order);
                                let x = x(order.time);
                                let cap = y(order);
                                let active = hovered == Some(order) || selected == Some(order);
                                if active {
                                    rect(window, at(x, top), 1., bottom - top, tint(color, 145));
                                    rect(
                                        window,
                                        at(x - bar_width, zero.min(cap)),
                                        bar_width * 2.,
                                        (zero - cap).abs(),
                                        tint(color, 63),
                                    );
                                }
                                rect(
                                    window,
                                    at(x - bar_width / 2., zero.min(cap)),
                                    bar_width,
                                    (zero - cap).abs(),
                                    tint(color, if active { 230 } else { 166 }),
                                );
                                rect(
                                    window,
                                    at(x - bar_width / 2. - 1., cap - 1.),
                                    bar_width + 2.,
                                    2.,
                                    rgb(color),
                                );
                            }
                            for &(order, phase) in &impacts {
                                hit(window, plot, order, phase, motion);
                            }
                        },
                    );
                    if hovered.is_none()
                        && let Some(&(order, _)) = impacts.first()
                    {
                        let (side, color) = style(order);
                        chart_event_label(
                            window,
                            cx,
                            plot_bounds,
                            at(x(order.time), y(order)),
                            format!("{side} {:.0} USDT", order.notional()),
                            color,
                        );
                    }
                    if let Some(order) = hovered {
                        let (side, color) = style(order);
                        let time = display_clock(order.time, true);
                        let heading = format!("{time}  {side}  {:.2} USDT", order.notional());
                        let count = group.as_ref().map_or(1, Selection::count);
                        let detail = if count > 1 {
                            tr_format!(
                                "重叠 {count} 笔 · 点击逐笔查看",
                                "{count} overlapping trades · click to inspect"
                            )
                        } else {
                            tr_format!(
                                "均价 {:.decimals$}  成交 {:.6} {}",
                                "Avg {:.decimals$}  filled {:.6} {}",
                                order.average,
                                order.filled,
                                pair.base()
                            )
                        };
                        let fallback = format!("{side}  {:.2} U", order.notional());
                        for (row, (text, color, fallback)) in [
                            (heading, color, fallback),
                            (
                                detail,
                                TEXT,
                                tr_format!(
                                    "均价 {:.decimals$}",
                                    "Avg {:.decimals$}",
                                    order.average
                                ),
                            ),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            if let Some(label) = fit_axis_label(window, text, color, width - 12.)
                                .or_else(|| fit_axis_label(window, fallback, color, width - 12.))
                            {
                                let _ =
                                    label.paint(at(6., 2. + 14. * row as f32), px(14.), window, cx);
                            }
                        }
                    } else {
                        if let Some(label) = fit_axis_label(
                            window,
                            tr!(
                                "↑ 空头强平    ↓ 多头强平",
                                "↑ Short liquidations    ↓ Long liquidations"
                            ),
                            TEXT,
                            width - 12.,
                        ) {
                            let _ = label.paint(at(6., 2.), px(14.), window, cx);
                        }
                        let note = if orders.is_empty() {
                            if observed_in_window {
                                tr!("无符合金额条件的强平", "No liquidations meet the threshold")
                            } else {
                                tr!(
                                    "该时段尚无强平观测",
                                    "No liquidations observed in this period"
                                )
                            }
                            .to_owned()
                        } else {
                            tr_format!("最高单笔 {:.0} USDT", "Largest event {:.0} USDT", maximum)
                        };
                        if let Some(label) = fit_axis_label(window, note, MUTED, width - 12.) {
                            let _ = label.paint(at(6., 16.), px(14.), window, cx);
                        }
                    }
                    if end != 0 {
                        for (time, right_edge) in [(start, false), (end, true)] {
                            if let Some(label) = fit_axis_label(
                                window,
                                display_clock(time, true),
                                MUTED,
                                width / 2. - 8.,
                            ) {
                                let x = if right_edge {
                                    width - 4. - f32::from(label.width)
                                } else {
                                    4.
                                };
                                let _ = label.paint(at(x, bottom + 2.), px(14.), window, cx);
                            }
                        }
                    }
                },
            )
            .size_full(),
        )
}

fn hit(window: &mut Window, plot: Plot, order: Liquidation, phase: f32, motion: Motion) {
    let (_, color) = style(order);
    let fade = (1. - phase).powf(1.55);
    let expansion = 1. - (1. - phase).powi(3);
    let direction = if order.long { 1. } else { -1. };
    let tip = plot.y(order);
    let origin = plot.bounds.origin + point(px(plot.x(order.time)), px(tip));
    let room = if order.long {
        plot.bottom() - tip
    } else {
        tip - plot.top()
    };
    let at = |x, y| origin + point(px(x), px(y * direction));
    let full = motion == Motion::Full;
    let radius = 4. + expansion * if full { 22. } else { 10. };
    let travel =
        (4. + expansion * if full { 25. } else { 8. }).min((room - radius * 0.55 - 3.).max(0.));
    let center = at(0., travel);
    let tail = (plot.zero() - tip).abs().min(if full { 22. } else { 10. });
    let head = at(0., -tail * (1. - expansion));
    let stem = at(0., -tail);
    stroke(
        window,
        [stem, head],
        if full { 7. } else { 4. },
        tint(color, (154. * fade) as u8),
    );
    stroke(window, [stem, head], 1.5, tint(TEXT, (230. * fade) as u8));
    stroke(
        window,
        [origin, center],
        if full { 7. } else { 3. },
        tint(color, (78. * fade) as u8),
    );
    stroke(
        window,
        [origin, center],
        1.5,
        tint(color, (204. * fade) as u8),
    );
    let diamond = [
        at(0., travel - radius * 0.55),
        at(radius, travel),
        at(0., travel + radius * 0.55),
        at(-radius, travel),
        at(0., travel - radius * 0.55),
    ];
    if full {
        stroke(window, diamond, 5., tint(color, (52. * fade) as u8));
        for side in [-1., 1.] {
            let edge = at(side * radius * 0.8, travel * 0.65);
            stroke(
                window,
                [edge, at(side * radius * 1.25, travel * 1.14)],
                1.2,
                tint(color, (165. * fade) as u8),
            );
        }
    }
    stroke(window, diamond, 1.3, tint(color, (245. * fade) as u8));
    let cap_width = plot.bar_width() + if full { 10. } else { 4. };
    stroke(
        window,
        [at(-cap_width / 2., 0.), at(cap_width / 2., 0.)],
        5.,
        tint(color, (120. * fade) as u8),
    );
    stroke(
        window,
        [at(-cap_width / 2., 0.), at(cap_width / 2., 0.)],
        1.5,
        tint(TEXT, (244. * fade) as u8),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn minimum_notional_filters_orders_and_pulses_without_changing_coverage() {
        let started = Instant::now();
        let data = crate::perpetual_feed::demo(1_200, started);
        let now = started + Duration::from_millis(1_200);
        let all = View::new(&data, Timeline::Live, Filter::default());
        let filtered = View::new(
            &data,
            Timeline::Live,
            Filter {
                minimum_usdt: 100_000,
                ..Filter::default()
            },
        );
        assert_eq!(all.orders.len(), 2);
        assert_eq!(data.impacts(now).count(), 1);
        assert_eq!(all.impacts(&data, Motion::Full, now).len(), 1);
        assert!(filtered.observed_in_window);
        assert!(filtered.orders.is_empty());
        assert!(filtered.impacts(&data, Motion::Full, now).is_empty());
        assert_eq!(filtered.covered_seconds(), all.covered_seconds());
    }

    #[test]
    fn live_window_excludes_older_orders_and_demo_retains_its_own_timeline() {
        let mut data = crate::perpetual_feed::demo(7_500, Instant::now());
        data.mark.as_mut().unwrap().time += 120_000;
        let short = View::new(
            &data,
            Timeline::Live,
            Filter {
                minutes: 1,
                ..Filter::default()
            },
        );
        let long = View::new(&data, Timeline::Live, Filter::default());
        assert!(!short.observed_in_window);
        assert!(short.orders.is_empty());
        assert_eq!(short.covered_seconds(), 60);
        assert_eq!(long.orders.len(), 7);
        let filter = Filter {
            minutes: 1,
            minimum_usdt: 100_000,
        };
        let demo = View::new(&data, Timeline::DEMO, filter);
        assert_eq!(demo.end - demo.start, DEMO_WINDOW_MS);
        assert_eq!(
            demo.orders
                .iter()
                .map(|order| order.time)
                .collect::<Vec<_>>(),
            [DEMO_START + 4_000, DEMO_START + 7_000]
        );
    }

    #[test]
    fn overlapping_orders_remain_selectable_after_the_view_changes() {
        let plot = Plot {
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(800.), px(150.))),
            start: 0,
            end: 10_000,
            maximum: 1000.,
        };
        let order = |time, long| Liquidation {
            time,
            long,
            average: 100.,
            filled: 10.,
        };
        let orders = [
            order(3000, true),
            order(3090, true),
            order(3180, false),
            order(5000, true),
        ];
        let selection = plot
            .pick(&orders, point(px(plot.x(3000)), px(plot.y(orders[0]))))
            .unwrap();
        assert_eq!(selection.count(), 3);
        assert_eq!(selection.current(), orders[0]);
        let inspector = Inspector::default();
        *inspector.0.borrow_mut() = Some(selection);
        inspector.step(-1);
        assert_eq!(inspector.order(), Some(orders[1]));
        inspector.step(-1);
        assert_eq!(inspector.order(), Some(orders[2]));
        inspector.clear();
        assert_eq!(inspector.order(), None);
    }
}
