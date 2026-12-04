use gpui::{Bounds, Context, Div, canvas, div, point, prelude::*, px, size};
use price_action::order_flow::ExecutedVolume;
use serde::{Deserialize, Serialize};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use super::flow::FlowSettings;
use super::instruments::{Instrument, PRICE_SCALE, tick_label};
use super::trade_feed::{ProfileLevels, ProfileSnapshot, Tape};
use super::{
    DOWN, EDGE, ICE, INK, MUTED, Motion, PANEL, TEXT, Terminal, UP, chart_event_label,
    display_clock, fit_axis_label, rect, rgb, shape_label, stroke, theme::POC_COLOR, tint,
    zone_label,
};

pub const VWAP_COLOR: u32 = 0xffcb79;
const SHIFT_LIFETIME: Duration = Duration::from_millis(880);

#[derive(Clone, Copy, PartialEq, Eq)]
struct ProfileKey {
    instrument: Instrument,
    bucket: u64,
    span: ProfileSpan,
    value_area: u8,
    since: u64,
}

#[derive(Clone, Copy)]
struct Shift {
    previous: f64,
    started: Instant,
}

#[derive(Default)]
pub(super) struct Tracker {
    key: Option<ProfileKey>,
    latest_id: Option<u64>,
    observed: Option<(Arc<ProfileSnapshot>, ProfileLevels)>,
    live: bool,
    shift: Option<Shift>,
}

impl Tracker {
    pub(super) fn pause(&mut self) {
        self.live = false;
        self.shift = None;
    }

    pub(super) fn observe(
        &mut self,
        tape: &Tape,
        instrument: Instrument,
        settings: FlowSettings,
        live: bool,
        now: Instant,
    ) {
        let (bucket, span, value_area) = settings.profile_inputs(instrument.pair, tape.last_price);
        let key = ProfileKey {
            instrument,
            bucket,
            span,
            value_area,
            since: tape.since,
        };
        let same = self.key == Some(key);
        if !same || !live || !self.live {
            self.shift = None;
        }
        if !same || self.latest_id != tape.latest_id || self.live != live {
            let next = tape.profile(bucket, span.bars()).and_then(|profile| {
                profile
                    .levels(bucket, value_area)
                    .map(|levels| (Arc::new(profile), levels))
            });
            if same
                && self.live
                && live
                && self.latest_id < tape.latest_id
                && let (Some((_, previous)), Some((_, current))) = (&self.observed, &next)
                && previous.poc != current.poc
            {
                self.shift = Some(Shift {
                    previous: previous.poc,
                    started: now,
                });
            }
            if next.is_none() {
                self.shift = None;
            }
            self.observed = next;
            self.key = Some(key);
            self.latest_id = tape.latest_id;
        }
        self.live = live;
    }

    fn pulse(&self, now: Instant, motion: Motion) -> Option<(f64, f32)> {
        let shift = self.shift.filter(|_| motion != Motion::Off)?;
        let elapsed = now.saturating_duration_since(shift.started);
        (elapsed < SHIFT_LIFETIME).then_some((
            shift.previous,
            elapsed.as_secs_f32() / SHIFT_LIFETIME.as_secs_f32(),
        ))
    }

    pub(super) fn animating(&self, now: Instant, motion: Motion) -> bool {
        self.pulse(now, motion).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        PreviewStep,
        instruments::{MarketKind, Pair},
        trade_feed::DEMO_SECOND_TRADE,
    };

    #[test]
    fn preview_has_two_price_level_shifts_and_the_pulse_expires() {
        let now = Instant::now();
        let instrument = Instrument {
            kind: MarketKind::Spot,
            pair: Pair::BTC,
        };
        let mut tracker = Tracker::default();
        let observe = |tracker: &mut Tracker, step, time| {
            tracker.observe(
                &Tape::demo(2, step, time),
                instrument,
                FlowSettings::default(),
                true,
                time,
            );
        };
        observe(&mut tracker, PreviewStep::BASELINE, now);
        assert!(!tracker.animating(now, Motion::Full));
        let first = now + Duration::from_secs(1);
        observe(&mut tracker, PreviewStep::Trigger, first);
        assert!(tracker.animating(first, Motion::Full));
        let (from, _) = tracker.pulse(first, Motion::Full).unwrap();
        assert!(tracker.observed.as_ref().unwrap().1.poc > from);
        assert!(!tracker.animating(first, Motion::Off));
        assert!(!tracker.animating(first + SHIFT_LIFETIME, Motion::Full));
        let second = first + Duration::from_secs(u64::from(DEMO_SECOND_TRADE));
        observe(
            &mut tracker,
            PreviewStep::After(DEMO_SECOND_TRADE - 1),
            second - Duration::from_secs(1),
        );
        observe(&mut tracker, PreviewStep::After(DEMO_SECOND_TRADE), second);
        assert!(tracker.animating(second, Motion::Full));
        let (from, _) = tracker.pulse(second, Motion::Full).unwrap();
        assert!(tracker.observed.as_ref().unwrap().1.poc < from);
    }

    #[test]
    fn reconnect_and_configuration_changes_establish_a_silent_baseline() {
        let now = Instant::now();
        let instrument = Instrument {
            kind: MarketKind::Spot,
            pair: Pair::BTC,
        };
        let before = Tape::demo(2, PreviewStep::BASELINE, now);
        let after = Tape::demo(2, PreviewStep::Trigger, now);
        let mut tracker = Tracker::default();
        let settings = FlowSettings::default();
        tracker.observe(&before, instrument, settings, true, now);
        tracker.pause();
        tracker.observe(&after, instrument, settings, true, now);
        assert!(!tracker.animating(now, Motion::Full));
        tracker.observe(&before, instrument, settings, true, now);
        tracker.observe(
            &after,
            instrument,
            FlowSettings {
                profile_span: ProfileSpan::Long,
                ..settings
            },
            true,
            now,
        );
        assert!(!tracker.animating(now, Motion::Full));
    }

    #[test]
    fn changing_value_area_recomputes_without_a_new_trade_or_a_poc_flash() {
        let now = Instant::now();
        let instrument = Instrument {
            kind: MarketKind::Spot,
            pair: Pair::BTC,
        };
        let tape = Tape::demo(2, PreviewStep::BASELINE, now);
        let mut tracker = Tracker::default();
        let settings = FlowSettings::default();
        tracker.observe(&tape, instrument, settings, true, now);
        let (_, previous) = tracker.observed.as_ref().unwrap();
        let (poc, share) = (previous.poc, previous.share);
        tracker.observe(
            &tape,
            instrument,
            FlowSettings {
                profile_value_area: 90,
                ..settings
            },
            true,
            now,
        );
        let (_, current) = tracker.observed.as_ref().unwrap();
        assert_eq!(current.poc, poc);
        assert!(current.share > share);
        assert!(current.share >= 0.9);
        assert!(!tracker.animating(now, Motion::Full));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileSpan {
    Short,
    #[default]
    Medium,
    Long,
    TwoHours,
    ThreeHours,
}

impl ProfileSpan {
    pub const ALL: [Self; 5] = [
        Self::Short,
        Self::Medium,
        Self::Long,
        Self::TwoHours,
        Self::ThreeHours,
    ];

    pub fn bars(self) -> usize {
        match self {
            Self::Short => 3,
            Self::Medium => 6,
            Self::Long => 12,
            Self::TwoHours => 24,
            Self::ThreeHours => 36,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Short => tr!("15 分钟", "15 min"),
            Self::Medium => tr!("30 分钟", "30 min"),
            Self::Long => tr!("1 小时", "1 hour"),
            Self::TwoHours => tr!("2 小时", "2 hours"),
            Self::ThreeHours => tr!("3 小时", "3 hours"),
        }
    }
}

pub(super) fn panel(
    tracker: &Tracker,
    source: &'static str,
    motion: Motion,
    now: Instant,
    cx: &mut Context<Terminal>,
) -> Div {
    let (Some(key), Some((data, references))) = (tracker.key, tracker.observed.as_ref()) else {
        return div().p_3().text_color(rgb(MUTED)).child(tr!(
            "当前区间暂无已观测成交",
            "No trades observed in this range"
        ));
    };
    let ProfileKey {
        bucket,
        span,
        value_area,
        instrument,
        ..
    } = key;
    let pair = instrument.pair;
    let shift = tracker.pulse(now, motion);
    let ProfileSnapshot {
        distribution,
        vwap,
        from,
        through,
        partial,
    } = data.as_ref();
    let (from, through, partial) = (*from, *through, *partial);
    let vwap = *vwap;
    let levels = distribution.levels();
    let Some(((&lowest, _), (&highest, _))) = levels.first_key_value().zip(levels.last_key_value())
    else {
        return div()
            .p_3()
            .text_color(rgb(MUTED))
            .child(tr!("等待区间内的成交", "Waiting for trades in this range"));
    };
    let upper = highest + bucket;
    let poc = references.poc;
    let (val, vah) = (references.val, references.vah);
    let data = Arc::clone(data);
    let share = references.share;
    let decimals =
        (2. - (bucket as f64 / PRICE_SCALE as f64).log10().floor()).clamp(2., 8.) as usize;
    let vwap_label = vwap.map_or_else(|| "—".into(), |price| format!("{price:.decimals$}"));
    let coverage = if partial {
        tr!(" · 覆盖不足", " · partial coverage")
    } else {
        ""
    };
    let header = div()
        .px_2()
        .py_1()
        .text_size(px(10.))
        .child(
            div().flex().flex_wrap().gap_x_2().children(
                [
                    (
                        tr_format!(
                            "成交量峰值价（POC） {}",
                            "Point of control (POC) {}",
                            tick_label(poc.round() as u64)
                        ),
                        POC_COLOR,
                    ),
                    (
                        tr_format!(
                            "价值区上沿（VAH） {}",
                            "Value area high (VAH) {}",
                            tick_label(vah)
                        ),
                        TEXT,
                    ),
                    (
                        tr_format!(
                            "价值区下沿（VAL） {}",
                            "Value area low (VAL) {}",
                            tick_label(val)
                        ),
                        TEXT,
                    ),
                    (
                        tr_format!("成交 VWAP {vwap_label}", "Trade VWAP {vwap_label}"),
                        VWAP_COLOR,
                    ),
                ]
                .into_iter()
                .map(|(label, color)| div().text_color(rgb(color)).child(label)),
            ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x_2()
                .child(div().text_color(rgb(DOWN)).child("主动卖"))
                .child(div().text_color(rgb(UP)).child("主动买"))
                .child(div().text_color(rgb(MUTED)).child(format!(
                    "{source} · {} · {}–{} {}{coverage}",
                    span.label(),
                    display_clock(from, true),
                    display_clock(through, true),
                    zone_label(),
                ))),
        );
    div().size_full().flex().flex_col().child(header).child(
        div()
            .id("volume-profile")
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .on_mouse_move(cx.listener(|_, _: &gpui::MouseMoveEvent, _, cx| cx.notify()))
            .on_hover(cx.listener(|_, _: &bool, _, cx| cx.notify()))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        let at = |x, y| bounds.origin + point(px(x), px(y));
                        rect(window, bounds.origin, width, height, rgb(INK));
                        if width < 100. || height < 48. {
                            return;
                        }

                        let rail = [lowest, upper]
                            .into_iter()
                            .map(|price| {
                                f32::from(
                                    shape_label(window, tick_label(price).into(), MUTED, px(10.))
                                        .width,
                                ) + 10.
                            })
                            .fold(50., f32::max)
                            .min((width * 0.45).clamp(50., 86.));
                        let plot = width - rail;
                        let stacked_readout = width <= 380. && height >= 100.;
                        let top = if stacked_readout {
                            43.
                        } else if height >= 64. {
                            30.
                        } else {
                            17.
                        };
                        let bottom = height - 16.;
                        let count = ((upper - lowest) / bucket) as usize;
                        let max_rows = (((bottom - top) / 6.) as usize).clamp(1, 96);
                        let group = count.div_ceil(max_rows);
                        let row_ticks = bucket * group as u64;
                        let mut rows = vec![ExecutedVolume::default(); count.div_ceil(group)];
                        for (&price, volume) in data.distribution.levels() {
                            let row = ((price - lowest) / row_ticks) as usize;
                            rows[row].buy += volume.buy;
                            rows[row].sell += volume.sell;
                        }
                        let max_total = rows.iter().map(|row| row.total()).fold(0.00001, f64::max);
                        let interval_total: f64 = rows.iter().map(|row| row.total()).sum();
                        let y = |ticks: f64| {
                            bottom
                                - ((ticks - lowest as f64) / (upper - lowest) as f64) as f32
                                    * (bottom - top)
                        };
                        rect(window, at(plot, 0.), rail, height, rgb(PANEL));
                        rect(window, at(plot, top), 1., bottom - top, rgb(EDGE));
                        rect(
                            window,
                            at(0., y(vah as f64)),
                            plot,
                            y(val as f64) - y(vah as f64),
                            tint(MUTED, 15),
                        );
                        for (i, volume) in rows.iter().enumerate() {
                            if volume.total() <= 0. {
                                continue;
                            }
                            let low = lowest + i as u64 * row_ticks;
                            let high = (low + row_ticks).min(upper);
                            let yy = y(high as f64);
                            let hh = (y(low as f64) - yy - 1.).max(1.);
                            let sell = (volume.sell / max_total) as f32 * (plot - 5.);
                            let buy = (volume.buy / max_total) as f32 * (plot - 5.);
                            if sell > 0. {
                                rect(window, at(1., yy), sell, hh, tint(DOWN, 155));
                            }
                            if buy > 0. {
                                rect(window, at(1. + sell, yy), buy, hh, tint(UP, 175));
                            }
                        }

                        for boundary in [val, vah] {
                            let yy = y(boundary as f64);
                            for x in (0..plot as usize).step_by(9) {
                                rect(
                                    window,
                                    at(x as f32, yy),
                                    5_f32.min(plot - x as f32),
                                    1.,
                                    tint(MUTED, 145),
                                );
                            }
                        }
                        let poc_y = y(poc);
                        rect(window, at(0., poc_y), plot, 1.7, rgb(POC_COLOR));
                        if let Some((previous, phase)) = shift {
                            let fade = (1. - phase).powf(1.5);
                            let full =
                                motion.limited(plot < 230. || bottom - top < 95.) == Motion::Full;
                            let reach = if full { 7. } else { 3. };
                            let span = plot.min(if full { 132. } else { 42. });
                            let halo = 2. + phase * reach;
                            let halo_top = (poc_y - halo).max(top);
                            let halo_bottom = (poc_y + halo).min(bottom);
                            rect(
                                window,
                                at(plot - span, halo_top),
                                span,
                                halo_bottom - halo_top,
                                tint(POC_COLOR, (96. * fade) as u8),
                            );
                            rect(
                                window,
                                at(plot - span, poc_y),
                                span,
                                1.5,
                                tint(TEXT, (230. * fade) as u8),
                            );
                            let old_y = y(previous.clamp(lowest as f64, upper as f64));
                            if (lowest as f64..=upper as f64).contains(&previous) {
                                for step in (0..span as usize).step_by(9) {
                                    let x = plot - span + step as f32;
                                    rect(
                                        window,
                                        at(x, old_y),
                                        (plot - x).min(5.),
                                        1.,
                                        tint(POC_COLOR, (178. * fade) as u8),
                                    );
                                }
                            }
                            let progress = 1. - (1. - (phase * 1.8).min(1.)).powi(3);
                            let tip = old_y + (poc_y - old_y) * progress;
                            let x = plot - 8.;
                            stroke(
                                window,
                                [at(x, old_y), at(x, tip)],
                                if full { 6. } else { 3. },
                                tint(POC_COLOR, (105. * fade) as u8),
                            );
                            stroke(
                                window,
                                [at(x, old_y), at(x, tip)],
                                1.5,
                                tint(POC_COLOR, (228. * fade) as u8),
                            );
                            let direction = if poc > previous { -1. } else { 1. };
                            if bottom - top >= 12. {
                                let point = tip.clamp(top + 5., bottom - 5.);
                                let base = point - direction * 5.;
                                stroke(
                                    window,
                                    [at(x - 4., base), at(x, point), at(x + 4., base)],
                                    1.6,
                                    tint(TEXT, (235. * fade) as u8),
                                );
                            }
                        }
                        if let Some(vwap) = vwap {
                            let yy =
                                y((vwap * PRICE_SCALE as f64).clamp(lowest as f64, upper as f64));
                            rect(window, at(0., yy), plot, 1., tint(VWAP_COLOR, 193));
                            rect(window, at(plot - 3., yy - 2.), 3., 5., rgb(VWAP_COLOR));
                        }

                        let labels = (((bottom - top) / 33.).floor() as usize).clamp(1, 6);
                        for i in (0..=count).step_by(count.div_ceil(labels)) {
                            let tick = lowest + bucket * i as u64;
                            let yy = y(tick as f64);
                            rect(window, at(plot, yy), 4., 1., rgb(EDGE));
                            if let Some(label) =
                                fit_axis_label(window, tick_label(tick), MUTED, rail - 7.)
                            {
                                let _ = label.paint(
                                    at(plot + 5., (yy - 6.).clamp(top - 9., bottom)),
                                    px(14.),
                                    window,
                                    cx,
                                );
                            }
                        }

                        let mouse = window.mouse_position() - bounds.origin;
                        let mx = f32::from(mouse.x);
                        let my = f32::from(mouse.y);
                        if (0. ..plot).contains(&mx) && (top..bottom).contains(&my) {
                            let ticks = (bottom - my) / (bottom - top) * (upper - lowest) as f32;
                            let i = (ticks as usize / row_ticks as usize).min(rows.len() - 1);
                            let low = lowest + i as u64 * row_ticks;
                            let high = (low + row_ticks).min(upper);
                            let volume = rows[i];
                            let yy = y(high as f64);
                            rect(
                                window,
                                at(0., yy),
                                plot,
                                (y(low as f64) - yy).max(1.),
                                tint(ICE, 45),
                            );
                            let price = format!("{}–{}", tick_label(low), tick_label(high));
                            let share = if interval_total > 0. {
                                volume.total() / interval_total * 100.
                            } else {
                                0.
                            };
                            let amounts = tr_format!(
                                "买 {:.4}  卖 {:.4} {}",
                                "Buy {:.4}  sell {:.4} {}",
                                volume.buy,
                                volume.sell,
                                pair.base()
                            );
                            let summary = tr_format!(
                                "总 {:.4}  Δ {:+.4}  占 {:.1}%",
                                "Total {:.4}  Δ {:+.4}  share {:.1}%",
                                volume.total(),
                                volume.delta(),
                                share
                            );
                            let available = width - 10.;
                            if let Some(line) = fit_axis_label(
                                window,
                                format!("{price}  ·  {summary}  ·  {amounts}"),
                                TEXT,
                                available,
                            ) {
                                let _ = line.paint(at(5., 2.), px(14.), window, cx);
                            } else if stacked_readout {
                                for (row, (text, color)) in
                                    [(price, ICE), (amounts, TEXT), (summary, TEXT)]
                                        .into_iter()
                                        .enumerate()
                                {
                                    if let Some(line) =
                                        fit_axis_label(window, text, color, available)
                                    {
                                        let _ = line.paint(
                                            at(5., 1. + row as f32 * 13.),
                                            px(14.),
                                            window,
                                            cx,
                                        );
                                    }
                                }
                            } else {
                                let head = fit_axis_label(
                                    window,
                                    format!("{price}  ·  {summary}"),
                                    ICE,
                                    available,
                                )
                                .or_else(|| fit_axis_label(window, price, ICE, available));
                                if let Some(head) = head {
                                    let _ = head.paint(at(5., 1.), px(14.), window, cx);
                                }
                                if top >= 30.
                                    && let Some(line) = fit_axis_label(
                                        window,
                                        format!("{summary}  ·  {amounts}"),
                                        TEXT,
                                        available,
                                    )
                                    .or_else(|| {
                                        fit_axis_label(
                                            window,
                                            format!("{amounts}  ·  Δ {:+.4}", volume.delta()),
                                            TEXT,
                                            available,
                                        )
                                    })
                                    .or_else(|| fit_axis_label(window, summary, TEXT, available))
                                {
                                    let _ = line.paint(at(5., 14.), px(14.), window, cx);
                                }
                            }
                        } else if let Some((previous, _)) = shift {
                            let direction = if poc > previous { "↑" } else { "↓" };
                            let label = format!(
                                "POC {direction} {} → {}",
                                tick_label(previous.round() as u64),
                                tick_label(poc.round() as u64)
                            );
                            if !chart_event_label(
                                window,
                                cx,
                                Bounds::new(at(0., top), size(px(plot), px(bottom - top))),
                                at(plot - 8., poc_y),
                                label.clone(),
                                POC_COLOR,
                            ) && let Some(label) =
                                fit_axis_label(window, label, POC_COLOR, width - 10.)
                            {
                                let _ = label.paint(at(5., 2.), px(14.), window, cx);
                            }
                        }
                        let coverage = tr_format!(
                            "价值区目标 {value_area}% · 实际 {:.1}%",
                            "Value area target {value_area}% · actual {:.1}%",
                            share * 100.
                        );
                        let footer = if group > 1 {
                            tr_format!(
                                "{coverage} · 图上合并 ×{group} 档",
                                "{coverage} · displayed in groups of {group} levels"
                            )
                        } else {
                            tr_format!(
                                "{coverage} · 每档 {} USDT",
                                "{coverage} · {} USDT per level",
                                tick_label(bucket)
                            )
                        };
                        if let Some(label) = fit_axis_label(window, footer, MUTED, width - 10.)
                            .or_else(|| fit_axis_label(window, coverage, MUTED, width - 10.))
                            .or_else(|| {
                                fit_axis_label(
                                    window,
                                    tr_format!("价值区 {value_area}%", "Value area {value_area}%"),
                                    MUTED,
                                    width - 10.,
                                )
                            })
                        {
                            let _ = label.paint(at(5., bottom + 2.), px(14.), window, cx);
                        }
                    },
                )
                .size_full(),
            ),
    )
}
