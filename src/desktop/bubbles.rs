use super::chart_settings::PriceRange;
use super::chart_view::{PriceRail, TimeRail};
use super::flow::{FlowSettings, quantity_readout};
use super::instruments::Pair;
use super::theme::rgb;
use super::time_link::{Link, Span};
use gpui::{
    Bounds, ContentMask, Context, Div, PathBuilder, Pixels, Point, Window, canvas, div, point,
    prelude::*, px, size,
};
use price_action::order_flow::Aggressor;
use std::{collections::HashMap, rc::Rc, time::Instant};

use super::trade_feed::{Print, Tape};
use super::{DOWN, EDGE, ICE, INK, MUTED, Motion, PANEL, TEXT, Terminal, ToolHint, UP};
use super::{chart_event_label, display_clock, fit_axis_label, rect, shape_label, stroke, tint};

fn side_color(side: Aggressor) -> u32 {
    match side {
        Aggressor::Buy => UP,
        Aggressor::Sell => DOWN,
    }
}

fn side_label(side: Aggressor) -> &'static str {
    match side {
        Aggressor::Buy => tr!("主动买", "Aggressive buy"),
        Aggressor::Sell => tr!("主动卖", "Aggressive sell"),
    }
}

const DENSITY_CELL: f32 = 12.;

fn bubble_style(weight: f64, neighbors: usize, large: bool) -> (f32, u8) {
    let congestion = neighbors.saturating_sub(2) as f32;
    let radius = weight.sqrt() as f32 * 2.2;
    if large {
        (radius.clamp(1.7, 10.), 118)
    } else {
        (
            (radius.clamp(2.2, 7.) / (1. + congestion * 0.27).sqrt()).max(1.35),
            (132. / (1. + congestion * 0.22).sqrt()).max(30.) as u8,
        )
    }
}

struct BubbleMark {
    print: Print,
    center: Point<Pixels>,
    radius: f32,
    opacity: u8,
    large: bool,
}

fn layout_bubbles(
    prints: &[(Print, bool)],
    settings: FlowSettings,
    locate: impl Fn(Print) -> Point<Pixels>,
) -> Vec<BubbleMark> {
    let cell = |center: Point<Pixels>| {
        (
            (f32::from(center.x) / DENSITY_CELL).floor() as i32,
            (f32::from(center.y) / DENSITY_CELL).floor() as i32,
        )
    };
    let mut density = HashMap::new();
    let mut marks: Vec<_> = prints
        .iter()
        .map(|&(print, large)| {
            let center = locate(print);
            *density.entry(cell(center)).or_insert(0_usize) += 1;
            BubbleMark {
                print,
                center,
                radius: 0.,
                opacity: 0,
                large,
            }
        })
        .collect();
    for mark in &mut marks {
        let (x, y) = cell(mark.center);
        let neighbors = ((x - 1)..=(x + 1))
            .flat_map(|x| ((y - 1)..=(y + 1)).map(move |y| (x, y)))
            .filter_map(|cell| density.get(&cell))
            .sum();
        (mark.radius, mark.opacity) =
            bubble_style(settings.bubble_weight(mark.print), neighbors, mark.large);
    }
    marks
}

fn ring_points(center: Point<Pixels>, radius: f32) -> impl Iterator<Item = Point<Pixels>> {
    let segments = if radius <= 4. { 12 } else { 28 };
    (0..=segments).map(move |i| {
        let angle = i as f32 * std::f32::consts::TAU / segments as f32;
        center + point(px(angle.cos() * radius), px(angle.sin() * radius))
    })
}

fn impact_glyph(window: &mut Window, center: Point<Pixels>, radius: f32, side: Aggressor) {
    let direction = if side == Aggressor::Buy { -1. } else { 1. };
    let tip = (radius * 0.5).clamp(1.3, 4.);
    let wings = [
        center + point(px(-tip), px(-tip * direction * 0.5)),
        center + point(px(0.), px(tip * direction)),
        center + point(px(tip), px(-tip * direction * 0.5)),
    ];
    stroke(window, wings, 2.8, tint(INK, 235));
    stroke(window, wings, 1.15, rgb(TEXT));
}

fn hit_effect(
    window: &mut Window,
    center: Point<Pixels>,
    side: Aggressor,
    radius: f32,
    phase: f32,
    motion: Motion,
) {
    let color = side_color(side);
    let fade = 1. - phase.powf(1.65);
    let ease = 1. - (1. - phase).powi(3);
    if motion == Motion::Reduced {
        stroke(
            window,
            ring_points(center, radius + 3. + 14. * ease),
            1.4,
            tint(color, (190. * fade) as u8),
        );
        return;
    }

    let onset = (1. - phase / 0.33).max(0.);
    let burst_size = radius + 3. + ease * 42.;
    for (offset, width, strength) in [(0., 11., 43.), (1., 5., 107.), (2., 1.5, 239.)] {
        stroke(
            window,
            ring_points(center, burst_size + offset),
            width,
            tint(color, (strength * fade) as u8),
        );
    }
    if phase > 0.08 {
        let echo = ((phase - 0.08) / 0.92).clamp(0., 1.);
        let second = radius + 1. + 23. * (1. - (1. - echo).powi(2));
        stroke(
            window,
            ring_points(center, second),
            1.25,
            tint(ICE, (170. * (1. - echo).powi(2)) as u8),
        );
    }

    let direction = if side == Aggressor::Buy { -1. } else { 1. };
    let sweep = 19. + 37. * ease;
    for (line_width, strength) in [(10., 27.), (3.6, 77.), (1.2, 190.)] {
        stroke(
            window,
            [
                center + point(px(-sweep * 0.62), px(0.)),
                center,
                center + point(px(sweep), px(0.)),
            ],
            line_width,
            tint(color, (strength * fade) as u8),
        );
    }
    for i in 0..12 {
        let angle = (i as f32 / 12.) * std::f32::consts::TAU + direction * phase * 0.65;
        let spread = radius + 8. + ease * (32. + (i % 3) as f32 * 7.);
        let point_at = |distance: f32| {
            center
                + point(
                    px(angle.cos() * distance),
                    px(angle.sin() * distance + direction * 7. * phase),
                )
        };
        let length = (2. + 10. * fade) * if i % 2 == 0 { 1. } else { 0.65 };
        stroke(
            window,
            [point_at(spread - length), point_at(spread)],
            1.6,
            tint(if i % 3 == 0 { ICE } else { color }, (215. * fade) as u8),
        );
    }

    if onset > 0. {
        let extent = radius + 7. + 5. * ease;
        for (x, y) in [
            (extent, 0.),
            (0., extent),
            (extent * 0.44, extent * 0.44),
            (extent * 0.44, -extent * 0.44),
        ] {
            stroke(
                window,
                [center - point(px(x), px(y)), center + point(px(x), px(y))],
                1.4,
                tint(0xf1faff, (245. * onset) as u8),
            );
        }
    }
}

pub(super) struct Display {
    pub motion: Motion,
    pub now: Instant,
    pub linked: Option<Link>,
}

#[derive(Clone, Copy)]
struct BubblePlot {
    area: f32,
    top: f32,
    bottom: f32,
    right: f32,
}

struct HoveredTrade {
    print: Print,
    center: Point<Pixels>,
    distance: f32,
    radius: f32,
    large: bool,
}

impl HoveredTrade {
    fn order(&self, other: &Self) -> std::cmp::Ordering {
        (self.distance * 2.)
            .round()
            .total_cmp(&(other.distance * 2.).round())
            .then_with(|| other.large.cmp(&self.large))
            .then_with(|| self.distance.total_cmp(&other.distance))
            .then_with(|| other.print.time.cmp(&self.print.time))
    }
}

impl BubblePlot {
    fn new(bounds: Bounds<Pixels>) -> Option<Self> {
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        if width < 85. || height < 50. {
            return None;
        }
        let rail = if width >= 145. { 62. } else { 49. };
        let area = width - rail;
        let right = 8. + (area - 8. - (area * 0.11).clamp(10., 60.)).max(1.);
        Some(Self {
            area,
            right,
            top: if height >= 95. { 29. } else { 5. },
            bottom: height - 18.,
        })
    }

    fn x(self, time: u64, start: u64, newest: u64) -> f32 {
        8. + (time.saturating_sub(start) as f64 / newest.saturating_sub(start).max(1) as f64) as f32
            * (self.right - 8.)
    }

    fn time(self, x: f32, start: u64, newest: u64) -> Option<u64> {
        (8. ..=self.right).contains(&x).then(|| {
            let span = newest.saturating_sub(start);
            let fraction = f64::from((x - 8.) / (self.right - 8.));
            start + ((fraction * span as f64).round() as u64).min(span)
        })
    }

    fn y(self, price: f64, low: f64, high: f64) -> f32 {
        self.top
            + 4.
            + ((high - price) / (high - low)) as f32 * (self.bottom - self.top - 8.).max(1.)
    }
}

pub(super) fn panel(
    tape: &Tape,
    settings: FlowSettings,
    caption: String,
    pair: Pair,
    display: Display,
    cx: &mut Context<Terminal>,
) -> Div {
    let Display {
        motion,
        now,
        linked,
    } = display;
    let unit = pair.base().to_owned();
    let newest = tape.newest;
    let start = tape.bubble_start(settings.bubble_seconds);
    let threshold = settings.bubble_notional.map_or_else(
        || format!("{:.2} {unit}", settings.bubble_min),
        |minimum| format!("{minimum} USDT"),
    );
    let coverage = newest.saturating_sub(start).div_ceil(1000);
    let prints: Rc<[(Print, bool)]> = tape
        .bubbles
        .iter()
        .filter(|print| settings.accepts_impact(**print) && print.time >= start)
        .map(|&print| (print, tape.highlighted(print)))
        .collect();
    let (lowest, highest) = if prints.is_empty() {
        (0., 0.)
    } else {
        prints.iter().fold(
            (f64::INFINITY, f64::NEG_INFINITY),
            |(low, high), (print, _)| (low.min(print.price), high.max(print.price)),
        )
    };
    let pad = ((highest - lowest) * 0.13)
        .max(highest * 0.000015)
        .max(1e-8);
    let low = lowest - pad;
    let high = highest + pad;
    let source = linked.clone();
    let source_prints = Rc::clone(&prints);
    let hits: Vec<_> = if motion == Motion::Off {
        Vec::new()
    } else {
        tape.impacts(0., now)
            .filter(|(hit, _)| prints.iter().any(|(print, _)| *print == hit.print))
            .take(if motion == Motion::Full { 3 } else { 1 })
            .collect()
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id("bubble-guide")
                .px_3()
                .py_1()
                .text_size(px(10.))
                .text_color(rgb(MUTED))
                .tooltip(|_, cx| {
                    cx.new(|_| ToolHint(tr!("气泡大小反映成交数量或金额。密集时缩小普通成交点。", "Bubble size reflects quantity or notional value. Ordinary trades shrink in dense areas.")))
                        .into()
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_2()
                        .child(tr_format!(
                            "≥ {threshold} · 覆盖 {coverage}/{} 秒", "≥ {threshold} · coverage {coverage}/{} s",
                            settings.bubble_seconds
                        ))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(div().text_color(rgb(UP)).child(tr!("主动买入", "Aggressive buys")))
                                .child(div().text_color(rgb(DOWN)).child(tr!("主动卖出", "Aggressive sells"))),
                        ),
                )
                .child(caption),
        )
        .child(
            div()
                .id("bubble-chart")
                .min_h(px(0.))
                .flex_1()
                .on_mouse_move(cx.listener(|_, _: &gpui::MouseMoveEvent, _, cx| cx.notify()))
                .on_hover(cx.listener(|_, _: &bool, _, cx| cx.notify()))
                .child(
                    canvas(
                        move |bounds, window, _| {
                            let Some(plot) = BubblePlot::new(bounds) else {
                                if let Some(source) = &source {
                                    source.publish(None);
                                }
                                return None;
                            };
                            let mouse = window.mouse_position() - bounds.origin;
                            let (mx, my) = (f32::from(mouse.x), f32::from(mouse.y));
                            let marks = layout_bubbles(&source_prints, settings, |print| {
                                point(
                                    px(plot.x(print.time, start, newest)),
                                    px(plot.y(print.price, low, high)),
                                )
                            });
                            let mut closest = None;
                            let mut hovered_time = None;
                            if (0. ..plot.area).contains(&mx)
                                && (plot.top..plot.bottom).contains(&my)
                            {
                                let best = |mark: &BubbleMark| {
                                    let local = mouse - mark.center;
                                    let distance = f32::from(local.x).hypot(f32::from(local.y));
                                    (distance <= mark.radius + 3.).then_some(HoveredTrade {
                                        print: mark.print,
                                        center: bounds.origin + mark.center,
                                        distance,
                                        radius: mark.radius,
                                        large: mark.large,
                                    })
                                };
                                closest = marks.iter().filter_map(best).min_by(HoveredTrade::order);
                                hovered_time = closest
                                    .as_ref()
                                    .map(|hit| hit.print.time)
                                    .or_else(|| plot.time(mx, start, newest));
                            }
                            if let Some(source) = &source {
                                source.publish(hovered_time.map(|time| Span::bucket(time, 1)));
                            }
                            Some((plot, marks, closest, hovered_time))
                        },
                        move |bounds, state, window, cx| {
                            let width = f32::from(bounds.size.width);
                            let height = f32::from(bounds.size.height);
                            rect(window, bounds.origin, width, height, rgb(INK));
                            let Some((plot, marks, closest, hovered_time)) = state else {
                                return;
                            };
                            let BubblePlot {
                                area, top, bottom, ..
                            } = plot;
                            let at = |x, y| bounds.origin + point(px(x), px(y));
                            let rail = width - area;
                            let x = |time| plot.x(time, start, newest);
                            let y = |price| plot.y(price, low, high);
                            rect(window, at(area, 0.), rail, height, rgb(PANEL));
                            rect(window, at(area, 0.), 1., height, rgb(EDGE));
                            rect(window, at(0., bottom), area, 1., rgb(EDGE));
                            let peer = linked
                                .as_ref()
                                .filter(|_| hovered_time.is_none())
                                .and_then(Link::peer);
                            let passive_span = peer.and_then(|span| {
                                span.intersect(Span {
                                    start,
                                    end: newest.saturating_add(1),
                                })
                            });
                            if let Some(span) = passive_span {
                                let left = x(span.start);
                                let right = x(span.end.min(newest));
                                rect(
                                    window,
                                    at(left, top),
                                    (right - left).max(1.5),
                                    bottom - top,
                                    tint(ICE, 38),
                                );
                                for boundary in [left, right] {
                                    rect(
                                        window,
                                        at(boundary, top),
                                        1.,
                                        bottom - top,
                                        tint(ICE, 145),
                                    );
                                }
                            }
                            let mut ticks = TimeRail::new(area);
                            for time in [newest, start] {
                                let label = shape_label(
                                    window,
                                    display_clock(time, true).into(),
                                    MUTED,
                                    px(10.),
                                );
                                let anchor = x(time);
                                if let Some(left) = ticks.place(anchor, f32::from(label.width)) {
                                    rect(window, at(anchor, bottom), 1., 3., tint(MUTED, 175));
                                    let _ = label.paint(at(left, bottom + 2.), px(14.), window, cx);
                                }
                            }
                            if prints.is_empty()
                                && let Some(label) =
                                    fit_axis_label(window, tr!("暂无符合门槛的成交", "No trades meet the threshold"), MUTED, area - 12.)
                            {
                                let _ = label.paint(at(6., height / 2. - 6.), px(14.), window, cx);
                            }
                            let range = highest - lowest;
                            let decimals =
                                (-(range / 2.).max(1e-8).log10().floor()).clamp(2., 8.) as usize;
                            let mut labels = PriceRail::new(bottom - top);
                            let mut previous_label = String::new();
                            let axis = PriceRange {
                                min: (lowest - pad) as f32,
                                max: (highest + pad) as f32,
                            };
                            for price in axis
                                .ticks((bottom - top) * 0.58)
                                .into_iter()
                                .filter(|_| !prints.is_empty())
                                .rev()
                                .map(f64::from)
                            {
                                let label = format!("{price:.decimals$}");
                                if previous_label == label {
                                    continue;
                                }
                                previous_label.clone_from(&label);
                                let position = y(price);
                                rect(window, at(0., position), area, 1., tint(EDGE, 160));
                                if let Some(label_y) = labels.place(position - top, false)
                                    && let Some(line) =
                                        fit_axis_label(window, label, MUTED, rail - 7.)
                                {
                                    let _ = line.paint(
                                        at(area + 4., top + label_y),
                                        px(14.),
                                        window,
                                        cx,
                                    );
                                }
                            }
                            let plot_bounds =
                                Bounds::new(at(0., top), size(px(area), px(bottom - top)));
                            let motion = motion.limited(area < 200. || bottom - top < 115.);
                            window.with_content_mask(
                                Some(ContentMask {
                                    bounds: plot_bounds,
                                }),
                                |window| {
                                    let effects = if motion == Motion::Full {
                                        hits.len()
                                    } else {
                                        1
                                    };
                                    for (index, &(hit, phase)) in
                                        hits[..hits.len().min(effects)].iter().enumerate().rev()
                                    {
                                        let print = hit.print;
                                        let motion = motion.limited(index > 0);
                                        hit_effect(
                                            window,
                                            at(x(print.time), y(print.price)),
                                            print.side,
                                            bubble_style(settings.bubble_weight(print), 1, true).0,
                                            phase,
                                            motion,
                                        );
                                    }
                                    for mark in marks
                                        .iter()
                                        .filter(|mark| !mark.large)
                                        .chain(marks.iter().filter(|mark| mark.large))
                                    {
                                        let color = side_color(mark.print.side);
                                        let radius = mark.radius;
                                        let center = bounds.origin + mark.center;
                                        let mut shape = PathBuilder::fill();
                                        let mut points = ring_points(center, radius);
                                        if let Some(first) = points.next() {
                                            shape.move_to(first);
                                            for point in points {
                                                shape.line_to(point);
                                            }
                                            shape.close();
                                            if let Ok(path) = shape.build() {
                                                window.paint_path(path, tint(color, mark.opacity));
                                            }
                                        }
                                        if mark.large || radius >= 5. {
                                            stroke(
                                                window,
                                                ring_points(center, radius),
                                                if mark.large { 1.35 } else { 0.8 },
                                                tint(color, if mark.large { 229 } else { 120 }),
                                            );
                                        }
                                        if mark.large {
                                            impact_glyph(window, center, radius, mark.print.side);
                                        }
                                    }
                                    if let Some(hit) = &closest {
                                        stroke(
                                            window,
                                            ring_points(hit.center, hit.radius + 2.),
                                            1.4,
                                            rgb(ICE),
                                        );
                                    }
                                },
                            );
                            if let Some(HoveredTrade {
                                print,
                                center,
                                large,
                                ..
                            }) = closest
                            {
                                let local = center - bounds.origin;
                                let (x, y) = (f32::from(local.x), f32::from(local.y));
                                rect(window, at(x, top), 1., bottom - top, tint(ICE, 132));
                                rect(window, at(0., y), area, 1., tint(ICE, 132));
                                let side = side_label(print.side);
                                let tag = if large { tr!("大额 · ", "Large · ") } else { "" };
                                let quantity = if print.quantity >= 0.0001 {
                                    format!("{:.4}", print.quantity)
                                } else {
                                    quantity_readout(print.quantity)
                                };
                                let readout_y = if top >= 25. || y >= bottom / 2. {
                                    0.
                                } else {
                                    (bottom - 28.).max(0.)
                                };
                                if top < 25. {
                                    rect(window, at(0., readout_y), width, 28., rgb(PANEL));
                                }
                                let time = display_clock(print.time, true);
                                let time = format!("{time}.{:03}", print.time % 1000);
                                if let Some(label) = fit_axis_label(
                                    window,
                                    format!("{time} · {tag}{side} {quantity} {unit}"),
                                    ICE,
                                    width - 10.,
                                )
                                .or_else(|| {
                                    fit_axis_label(
                                        window,
                                        format!("{time} {quantity} {unit}"),
                                        side_color(print.side),
                                        width - 10.,
                                    )
                                })
                                .or_else(|| {
                                    fit_axis_label(
                                        window,
                                        format!("{side} {quantity} {unit}"),
                                        side_color(print.side),
                                        width - 10.,
                                    )
                                }) {
                                    let _ =
                                        label.paint(at(5., readout_y + 1.), px(14.), window, cx);
                                }
                                if let Some(label) = fit_axis_label(
                                    window,
                                    tr_format!(
                                        "{:.decimals$} USDT · 成交额 {:.2} USDT", "{:.decimals$} USDT · notional {:.2} USDT",
                                        print.price,
                                        print.notional()
                                    ),
                                    TEXT,
                                    width - 10.,
                                )
                                .or_else(|| {
                                    fit_axis_label(
                                        window,
                                        format!("{:.decimals$} USDT", print.price),
                                        TEXT,
                                        width - 10.,
                                    )
                                }) {
                                    let _ =
                                        label.paint(at(5., readout_y + 14.), px(14.), window, cx);
                                }
                            } else if let Some(peer) = peer {
                                let label = if let Some(span) = passive_span {
                                    if peer.end - peer.start <= 1 {
                                        format!("↔ {}", display_clock(span.start, true))
                                    } else {
                                        format!(
                                            "↔ {}–{}",
                                            display_clock(span.start, true),
                                            display_clock(span.end.min(newest), true)
                                        )
                                    }
                                } else {
                                    tr!("联动时段无可见成交数据", "No trades visible in the linked interval").to_owned()
                                };
                                if let Some(label) = fit_axis_label(window, label, ICE, width - 10.)
                                {
                                    let w = f32::from(label.width) + 10.;
                                    rect(window, at(0., 0.), w, 14., rgb(PANEL));
                                    let _ = label.paint(at(5., 0.), px(14.), window, cx);
                                }
                            } else if hovered_time.is_none()
                                && let Some((hit, _)) = hits.first()
                            {
                                let print = hit.print;
                                let action = side_label(print.side);
                                let color = side_color(print.side);
                                let placed = chart_event_label(
                                    window,
                                    cx,
                                    plot_bounds,
                                    at(x(print.time), y(print.price)),
                                    format!("{action} {} {unit}", quantity_readout(print.quantity)),
                                    color,
                                );
                                if !placed
                                    && top >= 25.
                                    && let Some(label) = fit_axis_label(
                                        window,
                                        format!("{action} · {:.0} USDT", print.notional()),
                                        color,
                                        area - 12.,
                                    )
                                {
                                    let _ = label.paint(at(6., 5.), px(14.), window, cx);
                                }
                            }
                        },
                    )
                    .size_full(),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_bubbles_are_legible_in_open_space_and_shrink_in_clusters() {
        assert_eq!(bubble_style(0.25, 1, false), (2.2, 132));
        let (radius, opacity) = bubble_style(0.25, 24, false);
        assert_eq!(radius, 1.35);
        assert!(opacity < 66);
        assert_eq!(bubble_style(0.25, 24, true), (1.7, 118));
    }

    #[test]
    fn dense_bubbles_preserve_trades_and_reduce_only_ordinary_marks() {
        let tape = Tape::demo(1, super::super::PreviewStep::BASELINE, Instant::now());
        let prints: Vec<_> = tape
            .bubbles
            .iter()
            .take(12)
            .enumerate()
            .map(|(i, &print)| (print, i == 0))
            .collect();
        let position = |print: Print| {
            let i = prints
                .iter()
                .position(|&(candidate, _)| candidate == print)
                .unwrap();
            point(px(i as f32 * 48.), px(0.))
        };
        let spread = layout_bubbles(&prints, FlowSettings::default(), position);
        let dense = layout_bubbles(&prints, FlowSettings::default(), |_| point(px(0.), px(0.)));
        assert_eq!(dense.len(), prints.len());
        assert_eq!(dense[0].radius, spread[0].radius);
        for (dense, spread) in dense.iter().skip(1).zip(spread.iter().skip(1)) {
            assert_eq!(dense.print, spread.print);
            assert!(dense.radius <= spread.radius);
            assert!(dense.opacity < spread.opacity);
        }
    }

    #[test]
    fn picking_prefers_a_marked_trade_at_the_same_pixel_but_respects_clear_distance() {
        let tape = Tape::demo(1, super::super::PreviewStep::BASELINE, Instant::now());
        let print = tape.bubbles[0];
        let hit = |distance, large| HoveredTrade {
            print,
            center: point(px(0.), px(0.)),
            distance,
            radius: 3.,
            large,
        };
        let large = hit(5.1, true);
        assert!(large.order(&hit(5., false)).is_lt());
        assert!(large.order(&hit(4., false)).is_gt());
    }
}
