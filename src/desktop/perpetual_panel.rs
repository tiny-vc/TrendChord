use std::time::Instant;

use gpui::{Div, SharedString, canvas, div, point, prelude::*, px};
use serde::{Deserialize, Serialize};

use super::{
    DataHint, EDGE, ICE, INK, Icon, MUTED, Motion, PANEL, TEXT, date_label, direction_color,
    display_clock, feed_ui, fit_axis_label, icon,
    instruments::Pair,
    liquidation_chart::{self, Filter, Inspector, Timeline, View},
    perpetual_feed::{Data, Sample, Status},
    rect, rgb, stroke, theme, tint, zone_label,
};

const COMPACT_DEMO_HEIGHT: f32 = 435.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    pub interest_trend: bool,
    pub premium_trend: bool,
    pub show_liquidations: bool,
    pub liquidation_filter: Filter,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            interest_trend: true,
            premium_trend: true,
            show_liquidations: true,
            liquidation_filter: Filter::default(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Display {
    pub timeline: Timeline,
    pub settings: Settings,
}

pub fn panel(
    data: Option<&Data>,
    pair: Pair,
    decimals: usize,
    size: (f32, f32),
    motion: Motion,
    display: Display,
    inspector: &Inspector,
) -> Div {
    let (width, height) = size;
    let Display { timeline, settings } = display;
    let Some(data) = data else {
        return feed_ui::empty(
            feed_ui::Stage::Waiting,
            tr!(
                "此品种没有可监测的 USDT 永续",
                "No monitorable USDT perpetual for this pair"
            ),
            tr!(
                "可在面板菜单的「交易对与联动」选择其他永续品种",
                "Choose another perpetual under Pair and Linking in the panel menu"
            ),
            false,
        );
    };
    let mark = data.mark;
    let oi = data.interest.back().copied();
    let oi_delta = oi
        .filter(|point| data.interest_status == Status::Live && !point.starts_segment)
        .zip(data.interest.iter().rev().nth(1))
        .filter(|(_, prior)| prior.value > 0.)
        .map(|(point, prior)| (point.value / prior.value - 1.) * 100.);
    let bps = mark.map(|mark| mark.premium_bps());
    let next_funding = mark.and_then(|mark| mark.next_funding).map_or_else(
        || tr!("等待结算时间", "Waiting for funding time").into(),
        |time| {
            tr_format!(
                "下次结算 {} {}",
                "Next funding {} {}",
                date_label(time),
                display_clock(time, false)
            )
        },
    );
    let mark_status = source_status(data.stream_status, mark.map(|mark| mark.time));
    let oi_status = source_status(data.interest_status, oi.map(|point| point.time));
    let price_digits = decimals.max(2);
    let tiles = [
        metric(
            tr!("持仓量 OI", "Open interest"),
            oi.map(|point| format!("{:.3} {}", point.value, pair.base())),
            oi_delta.map_or_else(
                || oi_status.clone(),
                |delta| {
                    tr_format!(
                        "{delta:+.3}% 较上次采样",
                        "{delta:+.3}% vs. previous sample"
                    )
                },
            ),
            theme::CVD_COLOR,
        ),
        metric(
            tr!("资金费率", "Funding rate"),
            mark.map(|mark| format!("{:+.4}%", mark.funding * 100.)),
            next_funding,
            mark.map_or(TEXT, |mark| direction_color(mark.funding)),
        ),
        metric(
            tr!("标记价", "Mark price"),
            mark.map(|mark| format!("{:.price_digits$}", mark.price)),
            bps.map_or_else(
                || tr!("等待标记价", "Waiting for mark price").into(),
                |value| tr_format!("较指数 {value:+.2} bp", "{value:+.2} bp vs. index"),
            ),
            ICE,
        ),
        metric(
            tr!("指数价", "Index price"),
            mark.map(|mark| format!("{:.price_digits$}", mark.index)),
            "USDT".into(),
            TEXT,
        ),
    ];
    let tiles_per_row = if width >= 690. { 4 } else { 2 };
    let mut tile_rows = div().flex().flex_col().gap_1();
    let mut row = div().flex().gap_1();
    for (i, tile) in tiles.into_iter().enumerate() {
        row = row.child(tile);
        if (i + 1) % tiles_per_row == 0 {
            tile_rows = tile_rows.child(row);
            row = div().flex().gap_1();
        }
    }
    let graph_height = if height < 325.
        || (matches!(timeline, Timeline::Demo(_)) && height < COMPACT_DEMO_HEIGHT)
    {
        52.
    } else {
        75.
    };
    let graphs = div()
        .flex()
        .gap_1()
        .when(width < 500., |graphs| graphs.flex_col())
        .when(settings.interest_trend, |graphs| {
            let mut history: Vec<_> = data
                .interest_history
                .iter()
                .copied()
                .filter(|point| {
                    data.interest
                        .front()
                        .is_none_or(|live| point.time < live.time)
                })
                .collect();
            history.extend(data.interest.iter().copied());
            let horizon = history
                .last()
                .map_or(0, |point| point.time.saturating_sub(3_600_000));
            history.retain(|point| point.time >= horizon);
            graphs.child(trend(
                TrendMetric::Interest(pair),
                history,
                data.interest_status,
                oi.is_some(),
                graph_height,
            ))
        })
        .when(settings.premium_trend, |graphs| {
            graphs.child(trend(
                TrendMetric::Premium,
                data.premium.iter().copied().collect(),
                data.stream_status,
                mark.is_some(),
                graph_height,
            ))
        });

    div()
        .size_full()
        .min_h(px(0.))
        .flex_1()
        .overflow_hidden()
        .child(
            div()
                .id("perpetual-monitor-body")
                .size_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .text_size(px(11.))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_3()
                        .text_color(rgb(MUTED))
                        .child(tr_format!(
                            "标记价 {mark_status}",
                            "Mark price {mark_status}"
                        ))
                        .child(tr_format!("持仓 {oi_status}", "Open interest {oi_status}"))
                        .child(zone_label()),
                )
                .child(tile_rows)
                .when(settings.interest_trend || settings.premium_trend, |panel| {
                    panel.child(graphs)
                })
                .when(settings.show_liquidations, |panel| {
                    panel.child(liquidations(
                        data,
                        pair,
                        price_digits,
                        size,
                        motion,
                        display,
                        inspector,
                    ))
                }),
        )
}

fn source_status(status: Status, time: Option<u64>) -> String {
    match (status, time) {
        (Status::Live, Some(time)) => display_clock(time, true),
        (Status::Restricted, _) => tr!("地区受限", "Region-restricted").into(),
        (Status::Retrying, Some(time)) => tr_format!(
            "重试中 · {}",
            "Retrying · {}",
            feed_ui::last_observation(time)
        ),
        (Status::Retrying, None) => tr!("重试中", "Retrying").into(),
        _ => tr!("连接中", "Connecting").into(),
    }
}

fn metric(label: &'static str, value: Option<String>, detail: String, color: u32) -> Div {
    div()
        .flex_1()
        .min_w(px(0.))
        .px_2()
        .py_1()
        .bg(rgb(PANEL))
        .border_l(px(2.))
        .border_color(tint(color, 130))
        .flex()
        .flex_col()
        .child(div().text_color(rgb(MUTED)).child(label))
        .child(
            div()
                .text_size(px(14.))
                .text_color(rgb(color))
                .child(value.unwrap_or_else(|| "—".into())),
        )
        .child(
            div()
                .text_size(px(10.))
                .text_color(rgb(MUTED))
                .child(detail),
        )
}

#[derive(Clone, Copy)]
enum TrendMetric {
    Interest(Pair),
    Premium,
}

impl TrendMetric {
    fn title(self) -> &'static str {
        match self {
            Self::Interest(_) => tr!("持仓量走势", "Open interest trend"),
            Self::Premium => tr!("标记价相对指数", "Mark vs. index"),
        }
    }

    fn unit(&self) -> &str {
        match self {
            Self::Interest(pair) => pair.base(),
            Self::Premium => "bp",
        }
    }

    fn color(self) -> u32 {
        match self {
            Self::Interest(_) => theme::CVD_COLOR,
            Self::Premium => ICE,
        }
    }

    fn value(self, value: f64) -> String {
        match self {
            Self::Interest(_) if value > 0. && value < 0.01 => format!("{value:.6}"),
            Self::Interest(_) => format!("{value:.3}"),
            Self::Premium => format!("{value:+.3}"),
        }
    }
}

struct TrendScale {
    low: f64,
    high: f64,
    step: f64,
}

fn nice_step(raw: f64) -> f64 {
    let power = 10_f64.powf(raw.log10().floor());
    [1., 2., 2.5, 5., 10.]
        .into_iter()
        .map(|factor| factor * power)
        .find(|step| *step >= raw)
        .unwrap_or(10. * power)
}

impl TrendScale {
    fn new(values: &[Sample], metric: TrendMetric) -> Self {
        let (low, high) = values
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), sample| {
                (low.min(sample.value), high.max(sample.value))
            });
        if matches!(metric, TrendMetric::Premium) {
            let limit = nice_step((high.abs().max(low.abs()) * 1.06).max(0.01));
            return Self {
                low: -limit,
                high: limit,
                step: limit,
            };
        }
        let pad = ((high - low) * 0.08).max(high.abs().max(1.) * 0.000001);
        let step = nice_step((high - low + 2. * pad) / 2.);
        let low = (((low - pad) / step).floor() * step).max(0.);
        let high = ((high + pad) / step).ceil() * step;
        Self { low, high, step }
    }

    fn labels(&self) -> impl Iterator<Item = (f64, String)> + '_ {
        let abs = self.low.abs().max(self.high.abs());
        let (divisor, suffix) = if abs >= 1e9 {
            (1e9, "B")
        } else if abs >= 1e6 {
            (1e6, "M")
        } else if abs >= 1e4 {
            (1e3, "k")
        } else {
            (1., "")
        };
        let scaled = self.step / divisor;
        let digits = (0..=8)
            .find(|&digits| {
                let shifted = scaled * 10_f64.powi(digits);
                (shifted - shifted.round()).abs() < 1e-8 * shifted.max(1e-4)
            })
            .unwrap_or(8) as usize;
        let count = ((self.high - self.low) / self.step).round().clamp(1., 5.) as usize;
        (0..=count).map(move |i| {
            let value = if i == count {
                self.high
            } else {
                self.low + self.step * i as f64
            };
            (value, format!("{:.digits$}{suffix}", value / divisor))
        })
    }
}

fn trend(
    metric: TrendMetric,
    values: Vec<Sample>,
    status: Status,
    has_live_sample: bool,
    height: f32,
) -> Div {
    let color = metric.color();
    let name = metric.title();
    let period = match metric {
        TrendMetric::Interest(_) => tr!("近 1 小时", "Last hour"),
        TrendMetric::Premium => tr!("近 300 个观测", "Last 300 observations"),
    };
    let frame = div()
        .flex_1()
        .min_w(px(0.))
        .bg(rgb(PANEL))
        .p_2()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_between()
                .gap_x_2()
                .child(name)
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .child(format!("{period} · {}", metric.unit())),
                ),
        );
    let Some(last) = values.last().copied() else {
        let empty = match status {
            Status::Restricted => tr!("接口地区受限", "Endpoint region-restricted"),
            Status::Retrying => tr!("重连中 · 尚无观测", "Reconnecting · no observations yet"),
            _ => tr!("等待观测", "Waiting for observations"),
        };
        return frame.child(
            div()
                .h(px(height))
                .flex()
                .items_center()
                .text_color(rgb(MUTED))
                .child(empty),
        );
    };
    let first = values[0].time;
    let label = if !has_live_sample {
        tr!("历史样本", "Historical samples")
    } else if status == Status::Live {
        tr!("最新", "Latest")
    } else {
        tr!("上次观测", "Last observed")
    };
    let scale = TrendScale::new(&values, metric);
    frame
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x_2()
                .text_size(px(10.))
                .child(div().text_color(rgb(color)).child(format!(
                    "{label} {} {}",
                    metric.value(last.value),
                    metric.unit()
                )))
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .child(display_clock(last.time, true)),
                ),
        )
        .child(
            div()
                .id(name)
                .h(px(height))
                .w_full()
                .on_mouse_move(|_, window, _| window.refresh())
                .on_hover(|_, window, _| window.refresh())
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, cx| {
                            let width: f32 = bounds.size.width.into();
                            if width < 65. {
                                return;
                            }
                            let rail = (width * 0.30).clamp(37., 71.);
                            let left = 4.;
                            let right = width - rail;
                            let span = last.time.saturating_sub(first).max(1);
                            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
                            let x = |time: u64| {
                                if last.time == first {
                                    right - 4.
                                } else {
                                    left + (time - first) as f32 / span as f32 * (right - left - 4.)
                                }
                            };
                            let y = |value: f64| {
                                7. + ((scale.high - value) / (scale.high - scale.low)) as f32
                                    * (height - 14.)
                            };
                            rect(window, at(right, 0.), 1., height, rgb(EDGE));
                            let mut prior_y = -20.;
                            for (value, text) in
                                scale.labels().collect::<Vec<_>>().into_iter().rev()
                            {
                                let row = y(value);
                                rect(
                                    window,
                                    at(0., row),
                                    right + 3.,
                                    1.,
                                    tint(EDGE, if value == 0. { 255 } else { 155 }),
                                );
                                if row - prior_y >= 13.
                                    && let Some(label) =
                                        fit_axis_label(window, text, MUTED, rail - 5.)
                                {
                                    let _ =
                                        label.paint(at(right + 4., row - 6.), px(14.), window, cx);
                                    prior_y = row;
                                }
                            }
                            let mut start = 0;
                            for end in values
                                .iter()
                                .enumerate()
                                .skip(1)
                                .filter_map(|(i, sample)| sample.starts_segment.then_some(i))
                                .chain(std::iter::once(values.len()))
                            {
                                let segment = &values[start..end];
                                if let [sample] = segment {
                                    rect(
                                        window,
                                        at(x(sample.time) - 1., y(sample.value) - 1.),
                                        3.,
                                        3.,
                                        rgb(color),
                                    );
                                } else {
                                    stroke(
                                        window,
                                        segment
                                            .iter()
                                            .map(|sample| at(x(sample.time), y(sample.value))),
                                        1.5,
                                        rgb(color),
                                    );
                                }
                                start = end;
                            }
                            rect(
                                window,
                                at(x(last.time) - 2., y(last.value) - 2.),
                                4.,
                                4.,
                                rgb(color),
                            );
                            let mouse = window.mouse_position() - bounds.origin;
                            let (mx, my) = (f32::from(mouse.x), f32::from(mouse.y));
                            if !(0. ..right).contains(&mx) || !(0. ..height).contains(&my) {
                                return;
                            }
                            if let Some(sample) = values
                                .iter()
                                .min_by(|a, b| {
                                    (x(a.time) - mx).abs().total_cmp(&(x(b.time) - mx).abs())
                                })
                                .filter(|sample| (x(sample.time) - mx).abs() <= 13.)
                            {
                                let center = x(sample.time);
                                rect(window, at(center, 0.), 1., height, tint(color, 120));
                                rect(
                                    window,
                                    at(center - 2., y(sample.value) - 2.),
                                    4.,
                                    4.,
                                    rgb(TEXT),
                                );
                                let text = format!(
                                    "{}  {} {}",
                                    display_clock(sample.time, true),
                                    metric.value(sample.value),
                                    metric.unit()
                                );
                                if let Some(label) = fit_axis_label(window, text, TEXT, right - 8.)
                                {
                                    let span: f32 = label.width.into();
                                    let left =
                                        (center - span / 2.).clamp(0., (right - span - 8.).max(0.));
                                    rect(window, at(left, 0.), span + 8., 15., rgb(INK));
                                    let _ = label.paint(at(left + 4., 1.), px(13.), window, cx);
                                }
                            }
                        },
                    )
                    .size_full(),
                ),
        )
}

fn liquidations(
    data: &Data,
    pair: Pair,
    decimals: usize,
    (width, height): (f32, f32),
    motion: Motion,
    display: Display,
    inspector: &Inspector,
) -> Div {
    let Display { timeline, settings } = display;
    let filter = settings.liquidation_filter;
    let view = View::new(data, timeline, filter);
    let coverage = match (timeline, data.stream_status, data.stream_since) {
        (Timeline::Demo(_), _, _) => None,
        (_, Status::Live, Some(since)) => Some(tr_format!(
            "本次连接自 {} · 覆盖 {} 秒",
            "Connected since {} · coverage {} s",
            display_clock(since, true),
            view.covered_seconds()
        )),
        (_, Status::Retrying, _) => Some(
            tr!(
                "断线 · 保留已观测快照",
                "Disconnected · previous snapshots retained"
            )
            .into(),
        ),
        (_, Status::Restricted, _) => {
            Some(tr!("连接地区受限", "Connection region-restricted").into())
        }
        _ => Some(tr!("等待连接确认", "Waiting for connection").into()),
    };
    let chart_height = if matches!(timeline, Timeline::Demo(_)) && height >= 475. {
        210.
    } else if matches!(timeline, Timeline::Demo(_)) && height < COMPACT_DEMO_HEIGHT {
        150.
    } else if height >= 360. {
        171.
    } else {
        134.
    };
    let active = view.impacts(data, motion, Instant::now());
    let mut panel = div()
        .bg(rgb(PANEL))
        .p_2()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_between()
                .gap_x_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(icon(Icon::Liquidations, MUTED, 13.))
                        .child(tr!("已观测强平", "Observed liquidations")),
                )
                .child(div().text_color(rgb(MUTED)).child(timeline.label(filter)))
                .when(filter.minimum_usdt > 0, |row| {
                    row.child(
                        div()
                            .text_color(rgb(MUTED))
                            .child(format!("≥ {} USDT", filter.minimum_usdt)),
                    )
                })
                .when_some(coverage, |row, coverage| {
                    row.child(div().text_color(rgb(MUTED)).child(coverage))
                }),
        )
        .child(div().text_size(px(10.)).text_color(rgb(MUTED)).child(tr!(
            "每秒最多 1 笔最大强平单快照 · 阴影为当前观测覆盖之外",
            "Up to one largest liquidation snapshot per second · shading marks gaps in coverage"
        )))
        .child(liquidation_chart::graph(
            &view,
            pair,
            decimals,
            chart_height,
            motion,
            active.clone(),
            inspector,
        ))
        .when_some(inspector.selection(), |panel, selection| {
            panel.child(inspect_row(inspector, selection, pair, decimals))
        });
    for (i, &order) in view.orders.iter().rev().take(8).enumerate() {
        let (side, color) = liquidation_chart::style(order);
        let row_inspector = inspector.clone();
        let selected = inspector.order() == Some(order);
        let pulse = active
            .iter()
            .find_map(|&(hit, phase)| (hit == order).then_some(phase));
        let hint = SharedString::from(tr_format!(
            "{} {} {} · {}\n均价 {:.decimals$} · 已成交 {:.6} {}\n成交名义金额 {:.2} USDT",
            "{} {} {} · {}\nAvg {:.decimals$} · filled {:.6} {}\nNotional {:.2} USDT",
            date_label(order.time),
            display_clock(order.time, true),
            zone_label(),
            side,
            order.average,
            order.filled,
            pair.base(),
            order.notional()
        ));
        panel = panel.child(
            div()
                .id(("liquidation-row", i))
                .px_1()
                .py_1()
                .flex()
                .flex_wrap()
                .justify_between()
                .gap_x_2()
                .border_t(px(1.))
                .border_color(rgb(EDGE))
                .when_some(pulse, |row, phase| {
                    row.bg(tint(color, (56. * (1. - phase)) as u8))
                })
                .when(selected, |row| row.bg(rgb(theme::SELECTED)))
                .hover(|row| row.bg(rgb(theme::HOVER)))
                .cursor_pointer()
                .on_click(move |_, window, _| {
                    row_inspector.select(order);
                    window.refresh();
                })
                .tooltip(move |_, cx| cx.new(|_| DataHint(hint.clone())).into())
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .child(display_clock(order.time, true)),
                )
                .child(div().text_color(rgb(color)).child(side))
                .when(width >= 310., |row| {
                    row.child(tr_format!(
                        "均价 {:.decimals$}",
                        "Avg {:.decimals$}",
                        order.average
                    ))
                })
                .child(format!("{:.2} USDT", order.notional())),
        );
    }
    panel
}

fn inspect_row(
    inspector: &Inspector,
    selection: liquidation_chart::Selection,
    pair: Pair,
    decimals: usize,
) -> Div {
    let current = selection.current();
    let (side, color) = liquidation_chart::style(current);
    let mut controls = div().flex().items_center().gap_1().flex_shrink_0();
    for (id, symbol, hint, step) in [
        (
            "force-prev",
            "‹",
            tr!("上一笔强平", "Previous liquidation"),
            -1,
        ),
        ("force-next", "›", tr!("下一笔强平", "Next liquidation"), 1),
        ("force-clear", "×", tr!("取消选中", "Clear selection"), 0),
    ] {
        if step != 0 && selection.count() < 2 {
            continue;
        }
        let inspector = inspector.clone();
        controls = controls.child(
            div()
                .id(id)
                .px_2()
                .h(px(20.))
                .flex()
                .items_center()
                .bg(rgb(INK))
                .hover(|button| button.bg(rgb(theme::HOVER)))
                .cursor_pointer()
                .tooltip(move |_, cx| cx.new(|_| super::ToolHint(hint)).into())
                .on_click(move |_, window, _| {
                    if step == 0 {
                        inspector.clear();
                    } else {
                        inspector.step(step);
                    }
                    window.refresh();
                })
                .child(symbol),
        );
    }
    let fraction = format!("{}/{}", selection.position(), selection.count());
    let millis = current.time % 1000;
    div()
        .border_l(px(2.))
        .border_color(rgb(color))
        .bg(rgb(theme::SELECTED))
        .p_1()
        .px_2()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_x_2()
                .flex_wrap()
                .child(
                    div()
                        .text_color(rgb(color))
                        .child(format!("{side}  {fraction}")),
                )
                .child(controls),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x_2()
                .text_size(px(10.))
                .child(format!(
                    "{} {}.{millis:03}",
                    date_label(current.time),
                    display_clock(current.time, true)
                ))
                .child(tr_format!(
                    "均价 {:.decimals$}",
                    "Avg {:.decimals$}",
                    current.average
                ))
                .child(tr_format!(
                    "已成交 {:.6} {}",
                    "Filled {:.6} {}",
                    current.filled,
                    pair.base()
                ))
                .child(format!("{:.2} USDT", current.notional())),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trend_axis_labels_preserve_small_steps_and_basis_zero() {
        let sample = |value| Sample {
            time: 1,
            value,
            starts_segment: true,
        };
        let oi = TrendScale::new(
            &[sample(91_211.), sample(91_216.)],
            TrendMetric::Interest(Pair::BTC),
        );
        assert!(oi.low < 91_211. && oi.high > 91_216.);
        let values = oi.labels().map(|(_, label)| label).collect::<Vec<_>>();
        assert!(values.windows(2).all(|pair| pair[0] != pair[1]));
        let bps = TrendScale::new(&[sample(-0.02)], TrendMetric::Premium);
        assert_eq!(
            bps.labels().map(|(_, text)| text).collect::<Vec<_>>(),
            ["-0.025", "0.000", "0.025"]
        );
    }
}
