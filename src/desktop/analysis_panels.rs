use std::cell::RefCell;

use gpui::{Context, Div, canvas, div, point, prelude::*, px};

use super::{
    DOWN, DataHint, EDGE, Icon, MUTED, Pane, TEXT, TermWorkspaceSettings, Terminal, UP, VIOLET,
    candle_patterns, date_label, display_clock, feed_ui,
    flow::{DeltaUnit, quantity_readout},
    flow_signals::{self, Evidence},
    instruments::Instrument,
    live_structure::Sensitivity,
    market_data::{Bar, Interval, Status},
    menu_row, rect, rgb, settings_tab, status_label, strip, tint,
    trade_feed::{Tape, TradeState},
    zone_label,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub source: Pane,
    pub instrument: Instrument,
    pub interval: Interval,
    pub sensitivity: Option<Sensitivity>,
    pub time: u64,
    pub evidence: Option<PriceEvidence>,
    pub price: f64,
    pub label: super::Localized,
    pub color: u32,
    pub downward: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PriceEvidence {
    Divergence { first: (u64, f64), second: u64 },
    Absorption { pivot: u64, tests: [Option<u64>; 4] },
}

impl PriceEvidence {
    pub fn first_time(self) -> u64 {
        match self {
            Self::Divergence { first, .. } => first.0,
            Self::Absorption { pivot, .. } => pivot,
        }
    }
}

impl Pin {
    pub fn for_signal(
        signal: &flow_signals::Signal,
        instrument: Instrument,
        interval: Interval,
        sensitivity: Sensitivity,
    ) -> Self {
        let upward = signal.kind.upward();
        let evidence = match signal.evidence {
            Evidence::Divergence {
                first_time,
                first_price,
                ..
            } => PriceEvidence::Divergence {
                first: (first_time, first_price),
                second: signal.evidence_time,
            },
            Evidence::Absorption { tests, .. } => PriceEvidence::Absorption {
                pivot: signal.evidence_time,
                tests,
            },
        };
        Self {
            source: Pane::Signals,
            instrument,
            interval,
            sensitivity: Some(sensitivity),
            time: signal.time,
            evidence: Some(evidence),
            price: signal.level,
            label: signal.kind.localized_label(),
            color: if upward { UP } else { DOWN },
            downward: !upward,
        }
    }
}

fn row(
    i: usize,
    pin: Pin,
    selected: Option<Pin>,
    glyph: Icon,
    summary: String,
    hint: String,
    cx: &mut Context<Terminal>,
) -> gpui::Stateful<Div> {
    div()
        .id(("analysis-row", i))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .h(px(27.))
        .border_b(px(1.))
        .border_color(rgb(EDGE))
        .when(selected == Some(pin), |row| {
            row.bg(rgb(super::theme::SELECTED))
        })
        .hover(|row| row.bg(rgb(super::theme::HOVER)))
        .cursor_pointer()
        .text_size(px(11.))
        .child(
            div()
                .flex_shrink_0()
                .text_color(rgb(MUTED))
                .child(display_clock(pin.time, false)),
        )
        .child(
            div()
                .min_w(px(0.))
                .flex_1()
                .child(status_label(glyph, pin.color, pin.label.text())),
        )
        .child(
            div()
                .max_w(px(185.))
                .truncate()
                .text_color(rgb(TEXT))
                .child(summary),
        )
        .tooltip(move |_, cx| cx.new(|_| DataHint(hint.clone().into())).into())
        .on_click(cx.listener(move |this, _, _, cx| this.select_analysis(pin, cx)))
}

fn readings() -> Div {
    div()
        .flex()
        .items_center()
        .px_2()
        .py_1()
        .text_size(px(10.))
        .text_color(rgb(MUTED))
}

fn parameter<T: Copy + PartialEq + std::fmt::Display + 'static>(
    pane: Pane,
    label: &'static str,
    unit: &'static str,
    values: [T; 4],
    current: T,
    set: fn(&mut TermWorkspaceSettings, T),
    cx: &mut Context<Terminal>,
) -> Div {
    div().child(strip(label, unit)).child(div().flex().children(
        values.into_iter().enumerate().map(|(i, value)| {
            settings_tab((label, i), value.to_string(), value == current)
                .h(px(26.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if value != current {
                        set(&mut this.settings, value);
                        this.clear_analysis_pin(pane);
                        cx.notify();
                    }
                }))
        }),
    ))
}

pub fn pattern_parameters(rules: candle_patterns::Rules, cx: &mut Context<Terminal>) -> Div {
    use candle_patterns::Rules;
    let pane = Pane::Patterns;
    div()
        .child(parameter(
            pane,
            tr!("十字星最大实体", "Max doji body"),
            "%",
            Rules::DOJI_BODY,
            rules.doji_body_percent,
            |s, value| s.pattern_rules.doji_body_percent = value,
            cx,
        ))
        .child(parameter(
            pane,
            tr!("拒绝形态最短影线", "Min rejection wick"),
            "%",
            Rules::REJECTION_WICK,
            rules.rejection_wick_percent,
            |s, value| s.pattern_rules.rejection_wick_percent = value,
            cx,
        ))
        .child(parameter(
            pane,
            tr!(
                "收盘距长影线端至少",
                "Min close distance from long wick tip"
            ),
            "%",
            Rules::REJECTION_CLOSE,
            rules.rejection_close_percent,
            |s, value| s.pattern_rules.rejection_close_percent = value,
            cx,
        ))
        .child(
            menu_row(
                "reset-pattern-rules",
                tr!("恢复形态默认阈值", "Reset pattern thresholds"),
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings.pattern_rules = Rules::default();
                this.clear_analysis_pin(Pane::Patterns);
                cx.notify();
            })),
        )
}

pub fn absorption_parameters(
    rules: flow_signals::AbsorptionRules,
    cx: &mut Context<Terminal>,
) -> Div {
    use flow_signals::AbsorptionRules;
    let pane = Pane::Signals;
    div()
        .child(parameter(
            pane,
            tr!(
                "单次测试最低主动成交额",
                "Minimum aggressive notional per test"
            ),
            "USDT",
            AbsorptionRules::TEST_USDT,
            rules.minimum_test_usdt,
            |s, value| s.absorption_rules.minimum_test_usdt = value,
            cx,
        ))
        .child(parameter(
            pane,
            tr!(
                "测试合计最低主动成交额",
                "Minimum total aggressive notional"
            ),
            "USDT",
            AbsorptionRules::TOTAL_USDT,
            rules.minimum_total_usdt,
            |s, value| s.absorption_rules.minimum_total_usdt = value,
            cx,
        ))
        .child(parameter(
            pane,
            tr!(
                "主动成交额至少为对侧",
                "Minimum ratio to opposite-side notional"
            ),
            tr!("倍", "×"),
            AbsorptionRules::RATIOS,
            rules.minimum_ratio,
            |s, value| s.absorption_rules.minimum_ratio = value,
            cx,
        ))
        .child(
            menu_row(
                "reset-absorption-rules",
                tr!("恢复吸收默认阈值", "Reset absorption thresholds"),
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings.absorption_rules = AbsorptionRules::default();
                this.clear_analysis_pin(Pane::Signals);
                cx.notify();
            })),
        )
}

pub fn patterns(
    bars: &[Bar],
    instrument: Instrument,
    interval: Interval,
    enabled: candle_patterns::Filter,
    rules: candle_patterns::Rules,
    status: Status,
    placeholders: bool,
    decimals: usize,
    selected: Option<Pin>,
    cx: &mut Context<Terminal>,
) -> Div {
    if bars.is_empty() {
        return feed_ui::empty(
            status.into(),
            status.label(),
            tr!(
                "等待本周期 K 线识别形态",
                "Waiting for candles to identify patterns"
            ),
            placeholders,
        );
    }
    let patterns = candle_patterns::recent(bars, interval, enabled, rules);
    let mut view = div()
        .flex_1()
        .min_h(px(0.))
        .flex()
        .flex_col()
        .overflow_hidden();
    if status != Status::Live {
        view = view.child(super::feed_ui::line(
            status.into(),
            status.label().to_owned(),
        ));
    }
    if patterns.is_empty() {
        return view.child(feed_ui::empty(
            feed_ui::Stage::Waiting,
            tr!("暂无匹配形态", "No matching patterns"),
            tr!(
                "已收盘 K 线 · 可调整筛选",
                "Closed candles · adjust filters"
            ),
            false,
        ));
    }
    view
        .child(readings().child(tr!("已收盘 K 线 · 点击定位", "Closed candles · click to locate")))
        .child(div().id("pattern-records").flex_1().min_h(px(0.)).overflow_y_scroll().children(
            patterns.into_iter().enumerate().map(|(i, found)| {
                let color = found.kind.direction().map_or(VIOLET, |up| if up { UP } else { DOWN });
                let pin = Pin {
                    source: Pane::Patterns, instrument, interval, sensitivity: None,
                    time: found.bar.time, evidence: None, price: found.bar.candle.close,
                    label: found.kind.localized_label(), color, downward: found.kind.direction() == Some(false),
                };
                let bar = found.bar.candle;
                let stats = found.shape;
                let hint = tr_format!(
                    "{} · {} {} {}\n开 {:.decimals$}  高 {:.decimals$}  低 {:.decimals$}  收 {:.decimals$}\n实体 {:.0}% · 上影 {:.0}% · 下影 {:.0}% · 收盘位置 {:.0}%", "{} · {} {} {}\nO {:.decimals$}  H {:.decimals$}  L {:.decimals$}  C {:.decimals$}\nBody {:.0}% · upper wick {:.0}% · lower wick {:.0}% · close location {:.0}%",
                    pin.label.text(), date_label(pin.time), display_clock(pin.time, false), zone_label(),
                    bar.open, bar.high, bar.low, bar.close,
                    stats.body_fraction * 100., stats.upper_wick_fraction * 100.,
                    stats.lower_wick_fraction * 100., stats.close_location * 100.
                );
                row(i, pin, selected, Icon::Closed, format!("{:.decimals$}", bar.close), hint, cx)
                    .child(div().w(px(11.)).h(px(18.)).flex_shrink_0().child(canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let scale = (bar.high - bar.low).max(f64::EPSILON);
                            let y = |price| ((bar.high - price) / scale * 14. + 2.) as f32;
                            let at = |x, y| bounds.origin + point(px(x), px(y));
                            rect(window, at(5., 2.), 1., 14., rgb(color));
                            rect(window, at(2., y(bar.open.max(bar.close))), 7., (y(bar.open) - y(bar.close)).abs().max(1.), rgb(color));
                        },
                    ).size_full()))
            })
        ))
}

pub struct SignalView<'a> {
    pub bars: &'a [Bar],
    pub tape: Option<&'a Tape>,
    pub cache: &'a RefCell<flow_signals::Cache>,
    pub instrument: Instrument,
    pub interval: Interval,
    pub sensitivity: Sensitivity,
    pub unit: DeltaUnit,
    pub rules: flow_signals::AbsorptionRules,
    pub enabled: [bool; 2],
    pub trade_state: TradeState,
    pub price_status: Status,
    pub decimals: usize,
    pub selected: Option<Pin>,
    pub show_date: bool,
    pub feedback: Option<(flow_signals::Signal, f32)>,
}

pub fn signals(input: SignalView<'_>, cx: &mut Context<Terminal>) -> Div {
    let Some(tape) = input.tape.filter(|tape| !tape.is_empty()) else {
        let stage = match input.trade_state {
            TradeState::Connecting => feed_ui::Stage::Connecting,
            TradeState::Recovering => feed_ui::Stage::Resyncing,
            TradeState::Retrying => feed_ui::Stage::Retrying,
            _ => feed_ui::Stage::Waiting,
        };
        return feed_ui::empty(
            stage,
            input.trade_state.label(),
            tr!(
                "需要同品种的已收盘 K 线和连续成交",
                "Requires closed candles and continuous trades for the same pair"
            ),
            false,
        );
    };
    if input.bars.is_empty() {
        return feed_ui::empty(
            feed_ui::Stage::Waiting,
            tr!("等待价格图数据", "Waiting for chart data"),
            tr!(
                "需要同品种的已收盘 K 线和连续成交",
                "Requires closed candles and continuous trades for the same pair"
            ),
            false,
        );
    }
    let events = input.cache.borrow_mut().signals(
        input.instrument,
        input.bars,
        tape,
        input.interval,
        input.unit,
        input.sensitivity,
        input.rules,
    );
    let pair = input.instrument.pair;
    let decimals = input.decimals;
    let mut view = div()
        .flex_1()
        .min_h(px(0.))
        .flex()
        .flex_col()
        .overflow_hidden();
    if input.trade_state != TradeState::Live {
        let stage = match input.trade_state {
            TradeState::Recovering => feed_ui::Stage::Resyncing,
            TradeState::Retrying => feed_ui::Stage::Retrying,
            _ => feed_ui::Stage::Connecting,
        };
        view = view.child(feed_ui::line(
            stage,
            format!(
                "{} · {}{}",
                input.trade_state.label(),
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
        ));
    }
    if input.price_status != Status::Live {
        view = view.child(feed_ui::line(
            input.price_status.into(),
            tr_format!("K 线 · {}", "Candles · {}", input.price_status.label()),
        ));
    }
    let matches = |signal: &flow_signals::Signal| {
        input.enabled[usize::from(matches!(signal.evidence, Evidence::Absorption { .. }))]
    };
    if !events.iter().any(matches) {
        let minimum = tape.newest / input.interval.duration() * input.interval.duration();
        let loading = minimum.saturating_sub(tape.retained_from()) < input.interval.duration() * 2;
        return view.child(feed_ui::empty(
            feed_ui::Stage::Waiting,
            if loading {
                tr!("成交覆盖积累中", "Collecting trades")
            } else {
                tr!("暂无匹配信号", "No matching signals")
            },
            tr!(
                "等待确认摆动与完整成交周期",
                "Waiting for confirmed swings and complete trade coverage"
            ),
            false,
        ));
    }
    view
        .child(readings().child(tr!("已确认摆动 · 吸收为候选", "Confirmed swings · absorption candidates")))
        .child(div().id("flow-signal-records").flex_1().min_h(px(0.)).overflow_y_scroll().children(
            events.iter().filter(|signal| matches(signal)).take(60).enumerate().map(|(i, signal)| {
                let upward = signal.kind.upward();
                let is_divergence = matches!(signal.evidence, Evidence::Divergence { .. });
                let clock = |time| {
                    let clock = display_clock(time, false);
                    if input.show_date { format!("{} {clock}", date_label(time)) } else { clock }
                };
                let (caption, detail) = match signal.evidence {
                    Evidence::Divergence { first_time, first_price, second_price, net, unit } => {
                        let value = format!("{}{} {}", if net < 0. { "-" } else { "+" }, quantity_readout(net.abs()), unit.symbol(&pair));
                        (
                            value.clone(),
                            tr_format!("第一摆动 {} · {:.decimals$}\n第二摆动 {} · {:.decimals$}\n两摆动收盘间 CVD 变化 {value}", "First swing {} · {:.decimals$}\nSecond swing {} · {:.decimals$}\nCVD change between swing closes {value}", clock(first_time), first_price, clock(signal.evidence_time), second_price),
                        )
                    }
                    Evidence::Absorption { tests, aggressive_usdt, ratio } => {
                        let side = if upward { tr!("主动卖出", "Aggressive sells") } else { tr!("主动买入", "Aggressive buys") };
                        let ratio = if ratio.is_finite() { format!("{ratio:.1}×") } else { tr!("对侧为零", "Opposite side is zero").into() };
                        let count = tests.iter().flatten().count();
                        let times = tests.iter().flatten().map(|&time| display_clock(time, false)).collect::<Vec<_>>().join(" · ");
                        (
                            tr_format!("{count} 次测试", "{count} tests"),
                            tr_format!("关键摆动 {} · {:.decimals$}\n{count} 次测试 · {times}\n{side} {:.2} USDT · 近价档方向比 {ratio}", "Key swing {} · {:.decimals$}\n{count} tests · {times}\n{side} {:.2} USDT · nearby level side ratio {ratio}", clock(signal.evidence_time), signal.level, aggressive_usdt),
                        )
                    }
                };
                let pin = Pin::for_signal(signal, input.instrument, input.interval, input.sensitivity);
                let hint = tr_format!(
                    "{} · 确认柱 {} {}\n{detail}", "{} · confirming bar {} {}\n{detail}", pin.label.text(), clock(pin.time), zone_label(),
                );
                row(i, pin, input.selected, if is_divergence { Icon::Delta } else { Icon::Retest }, caption, hint, cx)
                    .when_some(input.feedback.filter(|(latest, _)| latest.kind == signal.kind && latest.time == signal.time), |row, (_, phase)| {
                        row.bg(tint(pin.color, (115. * (1. - phase)) as u8))
                    })
            }),
        ))
}
