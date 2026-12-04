use gpui::{
    Bounds, Context, Corner, Div, KeyDownEvent, MouseButton, Pixels, Task, Window, anchored,
    canvas, div, point, prelude::*, px,
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use super::{
    Audio, BACKGROUND, ChartMarker, DemoPlot, EDGE, FINISH, ICE, INK, Icon, MUTED, Motion, PANEL,
    PRICES, PlotDisplay, SIGNALS, TEXT, Terminal, analysis_panels, chart,
    chart_settings::default_charts,
    demo_main_time,
    depth_chart::{self, DepthSettings, DepthView},
    depth_feed, display_clock, event_timeline,
    flow::{self, DeltaUnit, FlowSettings, FlowView},
    icon,
    instruments::{Instrument, MarketKind, Pair},
    liquidation_chart::{self, Timeline},
    live_candle, logo,
    market_data::Status,
    menu_row, perpetual_feed, perpetual_panel, plot_chart,
    preview_signals::{self, Scenario},
    product_name,
    replay_benchmark::Workbench,
    rgb, structure_fx, theme, tint,
    trade_feed::{self, TradeState},
    workbench_replay,
};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
pub(super) const FRAME_MS: u64 = 250;
const FRAMES_PER_SAMPLE: u8 = 4;
const EFFECT_WINDOW: Duration = Duration::from_millis(930);
const SAMPLE_TICKS: u8 = 9;
const PLAYBACK_SECONDS: u8 = SAMPLE_TICKS + 1;
const SECOND_CLOSE: u8 = 3;
const COMPACT_WIDTH: f32 = 860.;
const INTRADAY_PRICES: [f32; PRICES.len()] = {
    let mut prices = PRICES;
    prices[24] = 67_240.;
    prices[25] = 66_980.;
    prices
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreviewStep {
    Before(u8),
    Trigger,
    After(u8),
}

impl PreviewStep {
    pub(super) const BASELINE: Self = Self::Before(0);

    fn index(self) -> usize {
        match self {
            Self::Before(_) => 0,
            Self::Trigger => 1,
            Self::After(_) => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Structure(usize),
    StructureOverlap,
    Candle,
    TrendClose,
    Flow(FlowView),
    Signals(Scenario),
    Depth(DepthView),
    Liquidations,
    Workbench,
}

impl Scene {
    const CANDLES: [Self; 2] = [Self::Candle, Self::TrendClose];
    const STRUCTURE: [Self; 5] = [
        Self::Structure(0),
        Self::Structure(1),
        Self::Structure(2),
        Self::Structure(3),
        Self::StructureOverlap,
    ];
    const FLOW: [Self; 4] = [
        Self::Flow(FlowView::Footprint),
        Self::Flow(FlowView::Delta),
        Self::Flow(FlowView::Bubbles),
        Self::Flow(FlowView::Profile),
    ];
    const DEPTH: [Self; 2] = [
        Self::Depth(DepthView::Ladder),
        Self::Depth(DepthView::Heatmap),
    ];
    const SIGNALS: [Self; 2] = [
        Self::Signals(Scenario::Divergence),
        Self::Signals(Scenario::Absorption),
    ];
    const PERPETUAL: [Self; 1] = [Self::Liquidations];
    const GROUPS: [(super::Localized, &'static [Scene]); 7] = [
        (super::Localized::new("K 线", "Candles"), &Self::CANDLES),
        (
            super::Localized::new("结构事件", "Structure"),
            &Self::STRUCTURE,
        ),
        (super::Localized::new("订单流", "Order flow"), &Self::FLOW),
        (
            super::Localized::new("订单流信号", "Flow signals"),
            &Self::SIGNALS,
        ),
        (super::Localized::new("盘口", "Order book"), &Self::DEPTH),
        (
            super::Localized::new("永续", "Perpetuals"),
            &Self::PERPETUAL,
        ),
        (
            super::Localized::new("流畅度", "Performance"),
            &[Self::Workbench],
        ),
    ];
    const COUNT: usize = Self::CANDLES.len()
        + Self::STRUCTURE.len()
        + Self::FLOW.len()
        + Self::SIGNALS.len()
        + Self::DEPTH.len()
        + Self::PERPETUAL.len()
        + 1;

    fn all() -> impl Iterator<Item = Self> {
        Self::GROUPS
            .into_iter()
            .flat_map(|(_, scenes)| scenes.iter().copied())
    }

    fn label(self) -> &'static str {
        match self {
            Self::Structure(1) => tr!("收盘确认与突破", "Confirmed breakout"),
            Self::Structure(index) => SIGNALS[index].name.text(),
            Self::StructureOverlap => tr!("结构事件同屏", "Overlapping structure events"),
            Self::Candle => tr!("盘中更新与收盘", "Live candle and close"),
            Self::TrendClose => tr!("高周期 K 线", "Higher-timeframe candles"),
            Self::Flow(view) => view.label(),
            Self::Signals(Scenario::Divergence) => tr!("CVD 底背离", "Bullish CVD divergence"),
            Self::Signals(Scenario::Absorption) => tr!("买盘吸收候选", "Bid absorption candidate"),
            Self::Depth(view) => view.label(),
            Self::Liquidations => tr!("强平时间轴", "Liquidation timeline"),
            Self::Workbench => tr!("多图动效测试", "Multi-chart performance test"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Structure(0) => Icon::Pending,
            Self::Structure(1) => Icon::Up,
            Self::Structure(2) => Icon::Retest,
            Self::Structure(_) => Icon::Failed,
            Self::StructureOverlap => Icon::Panels,
            Self::Candle | Self::TrendClose => Icon::Closed,
            Self::Flow(view) => view.icon(),
            Self::Signals(Scenario::Divergence) => Icon::Delta,
            Self::Signals(Scenario::Absorption) => Icon::Retest,
            Self::Depth(view) => view.icon(),
            Self::Liquidations => Icon::Liquidations,
            Self::Workbench => Icon::Panels,
        }
    }

    fn notes(self) -> [&'static str; 3] {
        match self {
            Self::Structure(0) => [
                tr!(
                    "价格靠近阻力，最近一根 K 线尚未越界。",
                    "Price approaches resistance. The latest candle stays below it."
                ),
                tr!(
                    "最高价越过阻力，沿触及价位出现待确认提示。",
                    "The high crosses resistance. A pending marker appears at the touched price."
                ),
                tr!(
                    "随后一根 K 线收在阻力上方，结构事件保留两次记录。",
                    "The next candle closes above resistance. Both events remain in the structure list."
                ),
            ],
            Self::Structure(1) => [
                tr!(
                    "上一根 K 线曾越界，等待收盘确认。",
                    "The previous candle crossed the level. Confirmation requires a close above it."
                ),
                tr!(
                    "收盘价站上阻力。主图在触发价位闪击，事件图标出突破。",
                    "The candle closes above resistance. The chart flashes at the trigger and the event plot marks the breakout."
                ),
                tr!(
                    "下一根 K 线回落，已确认突破仍留在图上。",
                    "The next candle pulls back. The confirmed breakout stays on the chart."
                ),
            ],
            Self::Structure(2) => [
                tr!(
                    "突破后的价格回到关键边界附近。",
                    "After the breakout, price returns to the key boundary."
                ),
                tr!(
                    "最低价触及边界，收盘继续站在上方，形成回测。",
                    "The low touches the boundary and the close stays above it, confirming a retest."
                ),
                tr!(
                    "后续 K 线离开关键区，回测点仍可定位。",
                    "Price leaves the key zone. The retest remains available for inspection."
                ),
            ],
            Self::Structure(3) => [
                tr!(
                    "回测后价格仍在原突破边界上方。",
                    "Price stays above the original boundary after the retest."
                ),
                tr!(
                    "收盘重新进入原区间，标出失效与原有边界。",
                    "The candle closes back inside the range. The failure and original boundary are marked."
                ),
                tr!(
                    "价格继续回落，失效标记留在原来的时间和价位。",
                    "Price keeps falling. The failure marker stays at its original time and price."
                ),
            ],
            Self::StructureOverlap => [
                tr!(
                    "观察突破和回测留下的原始边界。",
                    "Watch the original boundary established by the breakout and retest."
                ),
                tr!(
                    "三个事件同屏时，失效向区间内扫回，突破与回测各留一条短标记。",
                    "With three events visible, the failure sweeps into the range. The breakout and retest keep smaller markers."
                ),
                tr!(
                    "扫光结束后，边界、失效点和事件时间轴仍可读。",
                    "The boundary, failure and timeline remain visible after the motion ends."
                ),
            ],
            Self::Structure(_) => unreachable!("structure scene index is drawn from SIGNALS"),
            Self::Candle => [
                tr!(
                    "当前 5 分钟 K 线的价格、影线与成交量随报价更新。",
                    "Price, wicks and volume update on the current 5-minute candle."
                ),
                tr!(
                    "收盘价亮起，下一根 K 线从这里开始。",
                    "The close price lights up as the next candle begins."
                ),
                tr!(
                    "后续 K 线继续变化，第二次收盘时再闪击。",
                    "The next candle updates and flashes again on its close."
                ),
            ],
            Self::TrendClose => [
                tr!(
                    "高周期最后一根仍在形成。",
                    "The latest higher-timeframe candle is still open."
                ),
                tr!(
                    "高周期收盘确认，收盘价亮起。",
                    "The higher-timeframe candle closes and its close price lights up."
                ),
                tr!(
                    "下一根高周期 K 线形成后再次收盘，第三根继续更新。",
                    "The next candle closes, and a third continues updating."
                ),
            ],
            Self::Flow(FlowView::Footprint) => [
                tr!(
                    "足迹格展示当前各价位的主动买量和卖量。",
                    "Footprint cells show aggressive buys and sells at each price."
                ),
                tr!(
                    "大额主动买入落到对应时间柱和价档。",
                    "A large aggressive buy lights its time bucket and price level."
                ),
                tr!(
                    "价格回落后，大额主动卖出点亮另一侧的足迹格。",
                    "As price pulls back, a large aggressive sell lights the other side of the footprint."
                ),
            ],
            Self::Flow(FlowView::Delta) => [
                tr!(
                    "量差柱与累计量差记录已有的主动成交。",
                    "Delta bars and CVD show the observed aggressive trade flow."
                ),
                tr!(
                    "大额主动卖出压低当前量差，轨迹跟随该柱。",
                    "A large aggressive sell lowers the current delta and highlights its bar."
                ),
                tr!(
                    "后续大额主动买入抬高量差，观察柱高与累计曲线分别变化。",
                    "A large buy raises delta. Watch the bar height and CVD line update."
                ),
            ],
            Self::Flow(FlowView::Bubbles) => [
                tr!(
                    "普通成交按发生时间、价格和规模绘制气泡。",
                    "Trade bubbles show time, price and size."
                ),
                tr!(
                    "大额主动买入形成醒目的气泡与短时扩散环。",
                    "A large aggressive buy appears as a highlighted bubble with an expanding ring."
                ),
                tr!(
                    "价格回落时出现大额主动卖出，两笔成交各自保留在原时间和价位。",
                    "A large aggressive sell arrives during the pullback. Both trades remain at their original time and price."
                ),
            ],
            Self::Flow(FlowView::Profile) => [
                tr!(
                    "区间内已经形成成交量分布和价值区。",
                    "The observed range already has a volume profile and value area."
                ),
                tr!(
                    "成交集中到新价位，观察成交量峰值价和价值区变化。",
                    "Trading concentrates at a new price. Watch the point of control and value area move."
                ),
                tr!(
                    "后续成交集中到不同价档，成交量峰值价再次移动。",
                    "Trades concentrate at another level and the point of control moves again."
                ),
            ],
            Self::Signals(Scenario::Divergence) => [
                tr!(
                    "价格走出更低的低点，等待收盘确认第二个摆动。",
                    "Price makes a lower low. The second swing still needs confirmation."
                ),
                tr!(
                    "第二个摆动确认。价格低点下移，期间累计主动成交差上升。",
                    "The second swing is confirmed. Price made a lower low while cumulative delta rose."
                ),
                tr!(
                    "点击信号可定位两处摆动与确认柱，悬停可查看 CVD 变化。",
                    "Click the signal to locate both swings and the confirmation bar. Hover for the CVD change."
                ),
            ],
            Self::Signals(Scenario::Absorption) => [
                tr!(
                    "主动卖单集中在支撑附近，观察价格能否再次收回。",
                    "Aggressive selling concentrates near support. Watch whether price reclaims the level."
                ),
                tr!(
                    "第二次测试收回，图中标出关键价位、测试柱与确认柱。",
                    "Price reclaims the level on the second test. The key price, test bars and confirmation bar are marked."
                ),
                tr!(
                    "点击信号可重新定位，悬停可查看主动成交额与方向比。",
                    "Click the signal to locate it. Hover for aggressive notional and the buy/sell ratio."
                ),
            ],
            Self::Depth(DepthView::Ladder) => [
                tr!(
                    "盘口已同步，先观察买盘原有挂单量。",
                    "The order book is synced. Observe the initial bid sizes."
                ),
                tr!(
                    "一处买盘挂单增加，扫光定位到对应价档。",
                    "Bid liquidity increases and the sweep highlights its price level."
                ),
                tr!(
                    "原买墙缩减，随后另一侧出现新挂单。",
                    "The bid wall shrinks, then new liquidity appears on the ask side."
                ),
            ],
            Self::Depth(DepthView::Heatmap) => [
                tr!(
                    "青色线显示盘口中间价，买卖挂单在各自价格上形成色带。",
                    "The cyan line shows the midprice. Bid and ask liquidity form bands at their price levels."
                ),
                tr!(
                    "新挂单从出现时刻起延伸，减少时色带变暗或结束。",
                    "New liquidity bands extend from the time they appear. Bands dim or end as orders are removed."
                ),
                tr!(
                    "中间价随报价移动，挂单变化留在发生的时间和价档。",
                    "The midprice follows quotes. Order changes stay at their original time and price."
                ),
            ],
            Self::Liquidations => [
                tr!(
                    "上方为空头强平，下方为多头强平，柱高表示成交名义金额。",
                    "Short liquidations appear above zero and long liquidations below. Bar height shows filled notional."
                ),
                tr!(
                    "较大的强平快照会在对应方向和时刻亮起。",
                    "Large liquidation snapshots light up at their time and side."
                ),
                tr!(
                    "悬停柱形查看方向、成交均价、成交量和金额。",
                    "Hover over a bar for side, average fill price, quantity and notional."
                ),
            ],
            Self::Workbench => [
                tr!(
                    "四张图播放同一段 10 秒行情。可悬停或拖动中间分隔条。",
                    "Four charts replay the same 10 seconds of market data. You can hover or drag the divider."
                ),
                tr!(
                    "5 分钟 K 线收在边界上方。足迹、盘口与强平同步显示收盘后的变化。",
                    "The 5-minute candle closes above the boundary. Footprint, book and liquidations show what happens next."
                ),
                tr!(
                    "播放结束后显示帧间隔和各面板绘制开销。",
                    "Frame intervals and rendering times appear after playback."
                ),
            ],
        }
    }

    fn sample(self) -> usize {
        match self {
            Self::Flow(FlowView::Footprint) => 0,
            Self::Flow(FlowView::Profile) => 2,
            Self::Flow(FlowView::Delta) | Self::Depth(DepthView::Heatmap) => 3,
            Self::Depth(DepthView::Ladder) => 0,
            _ => 1,
        }
    }

    fn duration(self) -> Duration {
        match self {
            Self::Structure(_) | Self::StructureOverlap | Self::Signals(_) => FINISH,
            Self::Candle | Self::TrendClose => live_candle::FLASH,
            Self::Flow(FlowView::Profile) => Duration::ZERO,
            Self::Flow(_) => trade_feed::IMPACT_LIFETIME,
            Self::Depth(_) => depth_feed::CHANGE_LIFETIME,
            Self::Liquidations => perpetual_feed::IMPACT_LIFETIME,
            Self::Workbench => FINISH,
        }
    }

    fn animates(self, step: PreviewStep) -> bool {
        self.duration() != Duration::ZERO
            && (step == PreviewStep::Trigger
                || matches!(
                    (self, step),
                    (
                        Self::Flow(FlowView::Footprint | FlowView::Delta | FlowView::Bubbles),
                        PreviewStep::After(trade_feed::DEMO_SECOND_TRADE)
                    ) | (Self::Structure(0), PreviewStep::After(1))
                        | (
                            Self::Candle | Self::TrendClose,
                            PreviewStep::After(SECOND_CLOSE)
                        )
                        | (
                            Self::Depth(_),
                            PreviewStep::After(
                                depth_feed::DEMO_SECOND_CHANGE | depth_feed::DEMO_THIRD_CHANGE
                            )
                        )
                ))
    }

    fn playback(self) -> impl Iterator<Item = PreviewStep> {
        let lead = self.trigger_second();
        (1..lead)
            .map(PreviewStep::Before)
            .chain(std::iter::once(PreviewStep::Trigger))
            .chain((1..=SAMPLE_TICKS - lead).map(PreviewStep::After))
    }

    fn trigger_second(self) -> u8 {
        match self {
            Self::Signals(_) => preview_signals::LEAD,
            Self::Candle | Self::TrendClose => 3,
            _ => 1,
        }
    }

    fn is_candle(self) -> bool {
        matches!(self, Self::Candle | Self::TrendClose)
    }

    fn is_structure(self) -> bool {
        matches!(self, Self::Structure(_) | Self::StructureOverlap)
    }

    fn prices(self) -> &'static [f32] {
        match self {
            Self::TrendClose => &BACKGROUND,
            Self::Candle => &INTRADAY_PRICES,
            _ => &PRICES,
        }
    }

    fn candle_close_index(self) -> usize {
        if self == Self::TrendClose {
            BACKGROUND.len() - 3
        } else {
            23
        }
    }

    fn chart_bounds(self, step: PreviewStep) -> (usize, Option<usize>) {
        match self {
            Self::StructureOverlap => Self::Structure(3).chart_bounds(step),
            Self::Structure(index) => {
                let last = SIGNALS[index].bar;
                let bar = match step {
                    PreviewStep::Before(_) => last - 1,
                    PreviewStep::Trigger => last,
                    PreviewStep::After(tick) if index == 0 && tick > 1 => last + 2,
                    PreviewStep::After(_) => last + 1,
                };
                let event = match step {
                    PreviewStep::Before(_) => index.checked_sub(1),
                    PreviewStep::Trigger => Some(index),
                    PreviewStep::After(_) => SIGNALS
                        .get(index + 1)
                        .filter(|signal| signal.bar <= bar)
                        .map_or(Some(index), |_| Some(index + 1)),
                };
                (bar, event)
            }
            Self::Candle | Self::TrendClose => (
                self.candle_close_index()
                    + match step {
                        PreviewStep::After(tick) if tick > SECOND_CLOSE => 2,
                        PreviewStep::After(_) => 1,
                        _ => 0,
                    },
                None,
            ),
            _ => unreachable!("only price scenes have candle bounds"),
        }
    }

    fn forming(self, step: PreviewStep) -> bool {
        !matches!(
            (self, step),
            (Self::Structure(0), PreviewStep::After(1))
                | (
                    Self::Structure(1..) | Self::StructureOverlap,
                    PreviewStep::Trigger
                )
                | (
                    Self::Structure(0 | 2 | 3) | Self::StructureOverlap,
                    PreviewStep::Before(_)
                )
                | (Self::Candle | Self::TrendClose, PreviewStep::Trigger)
                | (
                    Self::Candle | Self::TrendClose,
                    PreviewStep::After(SECOND_CLOSE)
                )
        )
    }

    fn candle_updates(
        self,
        step: PreviewStep,
        last: usize,
        subframe: u8,
    ) -> [Option<(usize, price_action::indicators::Candle)>; 3] {
        let prices = self.prices();
        if self.is_candle() {
            let closed = self.candle_close_index();
            let ticks = match step {
                PreviewStep::Before(tick) => usize::from(tick) + 1,
                PreviewStep::Trigger => 4,
                PreviewStep::After(tick) if tick > SECOND_CLOSE => usize::from(tick - SECOND_CLOSE),
                PreviewStep::After(tick) => usize::from(tick) + 1,
            };
            let previous = matches!(step, PreviewStep::After(_))
                .then(|| (closed, candle_path(prices, closed, 4)));
            let second =
                (last == closed + 2).then(|| (closed + 1, candle_path(prices, closed + 1, 4)));
            let fraction = if self.forming(step) { subframe } else { 0 };
            [
                Some((last, interpolate_candle(prices, last, ticks, fraction))),
                previous,
                second,
            ]
        } else if let PreviewStep::After(tick) = step
            && self.forming(step)
        {
            [
                Some((
                    last,
                    interpolate_candle(prices, last, usize::from(tick), subframe),
                )),
                None,
                None,
            ]
        } else {
            [None, None, None]
        }
    }
}

#[derive(Clone, Copy)]
struct PreviewMenu {
    anchor: Bounds<Pixels>,
    cursor: usize,
}

fn interpolate_candle(
    prices: &[f32],
    index: usize,
    ticks: usize,
    subframe: u8,
) -> price_action::indicators::Candle {
    let mut candle = candle_path(prices, index, ticks);
    if subframe == 0 {
        return candle;
    }
    let next = candle_path(prices, index, ticks + 1);
    let fraction = f64::from(subframe) / f64::from(FRAMES_PER_SAMPLE);
    candle.close += (next.close - candle.close) * fraction;
    candle.low = candle.low.min(candle.close);
    candle.high = candle.high.max(candle.close);
    candle.volume += (next.volume - candle.volume) * fraction;
    candle
}

fn candle_path(prices: &[f32], index: usize, ticks: usize) -> price_action::indicators::Candle {
    let open = f64::from(prices[index - 1]);
    let delta = f64::from(prices[index]) - open;
    let mut bar = price_action::indicators::Candle {
        open,
        high: open,
        low: open,
        close: open,
        volume: 0.,
    };
    for (progress, volume) in [
        (0.08, 3.),
        (0.56, 7.),
        (-0.18, 8.),
        (1., 14.),
        (0.72, 6.),
        (1.13, 4.),
        (0.82, 7.),
        (1.18, 3.),
    ]
    .into_iter()
    .take(ticks)
    {
        bar.close = open + progress * delta;
        bar.high = bar.high.max(bar.close);
        bar.low = bar.low.min(bar.close);
        bar.volume += volume;
    }
    bar
}

enum Sample {
    Price,
    Trades(Box<trade_feed::Tape>),
    Signals(Box<preview_signals::Frame>),
    Book(Arc<depth_feed::Frame>),
    Perpetual(Box<perpetual_feed::Data>),
    Workbench(Box<workbench_replay::Sample>),
}

pub(super) struct Preview {
    scene: Scene,
    step: PreviewStep,
    entered: Instant,
    sample: Sample,
    playback: Option<Task<()>>,
    playing: bool,
    elapsed: Option<u8>,
    subframe: u8,
    started: Instant,
    motion: Motion,
    menu: Option<PreviewMenu>,
    sound: bool,
    heat_seconds: u64,
    pub(super) bench: Option<Workbench>,
}

impl Preview {
    pub(super) fn new() -> Self {
        Self {
            scene: Scene::CANDLES[0],
            step: PreviewStep::BASELINE,
            entered: Instant::now(),
            sample: Sample::Price,
            playback: None,
            playing: false,
            elapsed: None,
            subframe: 0,
            started: Instant::now(),
            motion: Motion::Full,
            menu: None,
            sound: true,
            heat_seconds: DepthSettings::default().heat_seconds,
            bench: None,
        }
    }

    fn set_step(&mut self, step: PreviewStep) {
        self.step = step;
        self.entered = Instant::now();
        self.subframe = 0;
        self.update_sample();
    }

    fn update_sample(&mut self) {
        self.sample = match self.scene {
            Scene::Structure(_) | Scene::StructureOverlap | Scene::Candle | Scene::TrendClose => {
                Sample::Price
            }
            Scene::Flow(_) => Sample::Trades(Box::new(trade_feed::Tape::demo_frame(
                self.scene.sample(),
                self.step,
                self.entered,
                u64::from(self.subframe) * FRAME_MS,
            ))),
            Scene::Signals(scenario) => {
                Sample::Signals(Box::new(scenario.frame(self.step, self.entered)))
            }
            Scene::Depth(DepthView::Heatmap) => {
                Sample::Book(Arc::new(depth_feed::Frame::demo_heat(
                    self.started,
                    self.elapsed.unwrap_or(0) * FRAMES_PER_SAMPLE + self.subframe,
                    self.heat_seconds,
                )))
            }
            Scene::Depth(_) => Sample::Book(Arc::new(depth_feed::Frame::demo_frame(
                self.scene.sample(),
                self.step,
                self.entered,
                u64::from(self.subframe) * FRAME_MS,
            ))),
            Scene::Liquidations => {
                let elapsed = u64::from(self.elapsed.unwrap_or(0)) * 1_000
                    + u64::from(self.subframe) * FRAME_MS;
                Sample::Perpetual(Box::new(perpetual_feed::demo(
                    elapsed.min(perpetual_feed::DEMO_WINDOW_MS),
                    self.started,
                )))
            }
            Scene::Workbench => {
                let tick = self.elapsed.unwrap_or(0) * FRAMES_PER_SAMPLE + self.subframe;
                let bench = self.bench.as_ref().expect("workbench scene is prepared");
                Sample::Workbench(Box::new(
                    bench.replay.sample(usize::from(tick), self.started),
                ))
            }
        };
    }

    fn animation_time(&self, now: Instant) -> Instant {
        self.entered
            + now
                .saturating_duration_since(self.entered)
                .mul_f32(self.scene.duration().as_secs_f32() / EFFECT_WINDOW.as_secs_f32())
    }

    fn cancel_playback(&mut self) {
        self.playing = false;
        self.elapsed = None;
        self.playback = None;
    }

    fn heat_sound(&self) {
        if self.sound
            && self.scene == Scene::Depth(DepthView::Heatmap)
            && let Sample::Book(book) = &self.sample
            && let Some(change) = book.last_change.filter(|change| change.time == book.time)
        {
            Audio::Glass.play(if change.quantity > 0. { 1 } else { 2 }, 45);
        }
    }
}

impl Terminal {
    fn toggle_preview_motion(&mut self, cx: &mut Context<Self>) {
        let preview = self.preview.as_mut().expect("demo window");
        preview.motion = preview.motion.toggled();
        cx.notify();
    }

    fn toggle_preview_sound(&mut self, cx: &mut Context<Self>) {
        let preview = self.preview.as_mut().expect("demo window");
        preview.sound = !preview.sound;
        if preview.sound {
            Audio::Glass.play(1, 45);
        }
        cx.notify();
    }

    fn preview_toggle(
        id: &'static str,
        label: &'static str,
        glyph: Icon,
        enabled: bool,
        toggle: fn(&mut Self, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let color = if enabled { ICE } else { MUTED };
        div()
            .id(id)
            .tab_index(0)
            .h(px(30.))
            .px_2()
            .flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .whitespace_nowrap()
            .rounded_xs()
            .border(px(1.))
            .border_color(tint(color, if enabled { 100 } else { 0 }))
            .cursor_pointer()
            .text_color(rgb(color))
            .hover(|button| button.bg(rgb(theme::HOVER)))
            .focus(|button| button.bg(rgb(theme::SELECTED)).border_color(rgb(ICE)))
            .child(icon(glyph, color, 14.))
            .child(label)
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                if event.mouse_position().is_some() {
                    toggle(this, cx);
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if !event.is_held
                    && !key.modifiers.control
                    && !key.modifiers.platform
                    && !key.modifiers.alt
                    && matches!(key.key.as_str(), "enter" | "space")
                {
                    toggle(this, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
    }

    pub(super) fn close_preview_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(preview) = self.preview.as_mut()
            && preview.menu.take().is_some()
        {
            cx.notify();
        }
    }

    fn preview_menu_trigger(
        &self,
        label: impl Into<gpui::SharedString>,
        open: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let measured = bounds.clone();
        let pointer_bounds = bounds.clone();
        div()
            .id("preview-scene-chooser")
            .relative()
            .tab_index(0)
            .h(px(30.))
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .whitespace_nowrap()
            .rounded_xs()
            .border(px(1.))
            .border_color(rgb(EDGE))
            .cursor_pointer()
            .when(open, |button| button.bg(rgb(theme::SELECTED)))
            .hover(|button| button.bg(rgb(theme::HOVER)))
            .focus(|button| button.border_color(rgb(ICE)))
            .child(
                canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(label.into())
            .child(icon(Icon::Chevron, MUTED, 11.))
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                if event.mouse_position().is_some() {
                    this.toggle_preview_menu(pointer_bounds.get(), cx);
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if !event.is_held
                    && this
                        .preview
                        .as_ref()
                        .is_some_and(|preview| preview.menu.is_none())
                    && matches!(event.keystroke.key.as_str(), "enter" | "space")
                {
                    this.toggle_preview_menu(bounds.get(), cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
    }

    fn toggle_preview_menu(&mut self, anchor: Bounds<Pixels>, cx: &mut Context<Self>) {
        let preview = self.preview.as_mut().expect("demo window");
        let cursor = Scene::all()
            .position(|scene| scene == preview.scene)
            .unwrap_or_default();
        preview.menu = preview
            .menu
            .is_none()
            .then_some(PreviewMenu { anchor, cursor });
        cx.notify();
    }

    fn choose_preview_menu(&mut self, index: usize, cx: &mut Context<Self>) {
        self.close_preview_menu(cx);
        if let Some(scene) = Scene::all().nth(index) {
            self.preview_scene(scene, cx);
        }
    }

    fn preview_menu(
        &self,
        menu: PreviewMenu,
        preview: &Preview,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut index = 0;
        let options =
            div()
                .w(px(198.))
                .children(Scene::GROUPS.into_iter().map(|(label, scenes)| {
                    div()
                        .child(
                            div()
                                .px_3()
                                .py_1()
                                .text_size(px(10.))
                                .text_color(rgb(MUTED))
                                .child(label.text()),
                        )
                        .children(scenes.iter().map(|scene| {
                            let choice = index;
                            index += 1;
                            menu_row(
                                ("preview-scene-choice", choice),
                                scene.label(),
                                *scene == preview.scene,
                            )
                            .when(choice == menu.cursor, |row| {
                                row.border_l(px(1.)).border_color(rgb(ICE))
                            })
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.choose_preview_menu(choice, cx),
                            ))
                        }))
                }));
        let margin = px(8.);
        let y = menu.anchor.bottom() + px(4.);
        let x = menu.anchor.left();
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("dismiss-preview-menu")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_click(cx.listener(|this, _, _, cx| this.close_preview_menu(cx))),
            )
            .child(
                anchored()
                    .anchor(Corner::TopLeft)
                    .position(point(x, y))
                    .snap_to_window_with_margin(gpui::Edges::all(margin))
                    .child(
                        div()
                            .id("preview-dropdown")
                            .max_h(window.viewport_size().height - y - margin)
                            .overflow_y_scroll()
                            .rounded_md()
                            .shadow_lg()
                            .border(px(1.))
                            .border_color(rgb(EDGE))
                            .bg(rgb(PANEL))
                            .occlude()
                            .py_1()
                            .child(options),
                    ),
            )
    }

    fn preview_scene(&mut self, scene: Scene, cx: &mut Context<Self>) {
        self.profile = Default::default();
        self.heatmap = Default::default();
        self.liquidation_inspector.clear();
        let preview = self.preview.as_mut().expect("demo window");
        preview.cancel_playback();
        preview.scene = scene;
        preview.bench = (scene == Scene::Workbench)
            .then(|| Workbench::new(PLAYBACK_SECONDS * FRAMES_PER_SAMPLE));
        preview.heat_seconds = self.settings.depth.heat_seconds;
        preview.started = Instant::now();
        self.preview_step(PreviewStep::BASELINE, cx);
    }

    fn preview_step(&mut self, step: PreviewStep, cx: &mut Context<Self>) {
        let preview = self.preview.as_mut().expect("demo window");
        if preview.playing {
            preview.elapsed = preview.elapsed.map(|elapsed| elapsed + 1);
        }
        preview.set_step(step);
        self.selected = None;
        if step == PreviewStep::BASELINE {
            self.analysis_pin = None;
        }
        if preview.sound
            && preview.scene == Scene::Liquidations
            && let Some(hit) = preview.elapsed.and_then(|elapsed| {
                perpetual_feed::DEMO_HITS
                    .iter()
                    .position(|&second| second == elapsed)
            })
        {
            Audio::Glass.play(if hit == 1 { 1 } else { 3 }, 45);
        }
        if preview.sound && preview.scene.animates(step) {
            let signal = match (preview.scene, step) {
                (Scene::Structure(index), PreviewStep::Trigger) => Some(index),
                (Scene::StructureOverlap, PreviewStep::Trigger) => Some(3),
                (Scene::Structure(0), PreviewStep::After(1)) => Some(1),
                (Scene::Flow(FlowView::Footprint | FlowView::Delta | FlowView::Bubbles), _) => {
                    let sell = (preview.scene == Scene::Flow(FlowView::Delta))
                        != matches!(step, PreviewStep::After(_));
                    Some(if sell { 3 } else { 1 })
                }
                (Scene::Candle | Scene::TrendClose, _) => Some(1),
                (Scene::Depth(DepthView::Ladder), _) => Some(2),
                (Scene::Workbench, PreviewStep::Trigger) => Some(1),
                (Scene::Signals(Scenario::Divergence), PreviewStep::Trigger) => Some(1),
                (Scene::Signals(Scenario::Absorption), PreviewStep::Trigger) => Some(2),
                _ => None,
            };
            if let Some(signal) = signal {
                Audio::Glass.play(signal, 45);
            }
        }
        if preview.playing {
            preview.heat_sound();
        }
        cx.notify();
    }

    fn preview_play(&mut self, cx: &mut Context<Self>) {
        let preview = self.preview.as_ref().expect("demo window");
        if preview.playing {
            return;
        }
        let scene = preview.scene;
        self.profile = Default::default();
        self.heatmap = Default::default();
        self.liquidation_inspector.clear();
        let started = Instant::now();
        let preview = self.preview.as_mut().expect("demo window");
        preview.elapsed = Some(0);
        preview.started = started;
        self.preview_step(PreviewStep::BASELINE, cx);
        let task = cx.spawn(async move |weak, cx| {
            let mut steps = scene.playback();
            for frame in 1..PLAYBACK_SECONDS * FRAMES_PER_SAMPLE {
                let deadline = started + Duration::from_millis(u64::from(frame) * FRAME_MS);
                cx.background_executor()
                    .timer(deadline.saturating_duration_since(Instant::now()))
                    .await;
                if weak
                    .update(cx, |this, cx: &mut Context<Self>| {
                        let subframe = frame % FRAMES_PER_SAMPLE;
                        if subframe == 0 {
                            this.preview_step(steps.next().expect("scheduled sample"), cx);
                        } else {
                            let preview = this.preview.as_mut().expect("demo window");
                            preview.subframe = subframe;
                            if matches!(
                                scene,
                                Scene::Flow(_)
                                    | Scene::Depth(_)
                                    | Scene::Liquidations
                                    | Scene::Workbench
                            ) {
                                preview.update_sample();
                                preview.heat_sound();
                            }
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
            let end = started + SAMPLE_INTERVAL * u32::from(PLAYBACK_SECONDS);
            cx.background_executor()
                .timer(end.saturating_duration_since(Instant::now()))
                .await;
            let _ = weak.update(cx, |this, cx| {
                let preview = this.preview.as_mut().expect("demo window");
                preview.playing = false;
                preview.elapsed = Some(PLAYBACK_SECONDS);
                if let Some(bench) = &preview.bench {
                    bench.meter.stop();
                    if let Some(report) = bench.meter.report() {
                        eprintln!("{report}");
                    }
                }
                if matches!(scene, Scene::Liquidations | Scene::Workbench) {
                    preview.subframe = 0;
                    preview.update_sample();
                }
                cx.notify();
            });
        });
        let preview = self.preview.as_mut().expect("demo window");
        preview.playing = true;
        preview.elapsed = Some(0);
        preview.playback = Some(task);
        if let Some(bench) = &preview.bench {
            bench.meter.start();
        }
        cx.notify();
    }

    pub(super) fn render_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let clock = Instant::now();
        let preview = self.preview.as_ref().expect("demo window");
        if let Some(bench) = &preview.bench {
            bench.begin_frame(clock);
        }
        let compact = window.viewport_size().width < px(COMPACT_WIDTH);
        let active_menu = preview.menu.filter(|_| compact);
        let heat = preview.scene == Scene::Depth(DepthView::Heatmap);
        let profile = preview.scene == Scene::Flow(FlowView::Profile);
        let perpetual = preview.scene == Scene::Liquidations;
        if profile && let Sample::Trades(tape) = &preview.sample {
            let settings = FlowSettings::default();
            self.profile.observe(
                tape,
                Instrument {
                    kind: MarketKind::Spot,
                    pair: Pair::BTC,
                },
                settings,
                preview.playing && preview.motion != Motion::Off,
                clock,
            );
        }
        let now = if heat || profile {
            clock
        } else {
            preview.animation_time(clock)
        };
        if (preview.scene == Scene::Workbench && preview.playing)
            || (preview.motion != Motion::Off
                && if profile {
                    self.profile.animating(clock, preview.motion)
                } else if perpetual {
                    matches!(&preview.sample, Sample::Perpetual(data) if data.impacts(clock).next().is_some())
                } else if heat {
                    matches!(&preview.sample, Sample::Book(book) if book.last_change.is_some_and(|change| change.phase(now).is_some()))
                } else {
                    preview.scene.animates(preview.step)
                        && now.duration_since(preview.entered) < preview.scene.duration()
                })
        {
            window.request_animation_frame();
        }

        let rail = div()
            .w(px(175.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_r(px(1.))
            .border_color(rgb(EDGE))
            .bg(rgb(PANEL))
            .child(
                div()
                    .px_3()
                    .pt_3()
                    .pb_2()
                    .text_color(rgb(TEXT))
                    .child(tr!("演示场景", "Demo scenes")),
            )
            .child(
                div()
                    .id("preview-scenes")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .children(Scene::GROUPS.into_iter().map(|(label, scenes)| {
                        div()
                            .px_2()
                            .pb_2()
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .text_color(rgb(MUTED))
                                    .text_size(px(10.))
                                    .child(label.text()),
                            )
                            .children(scenes.iter().copied().map(|scene| {
                                div()
                                    .id(scene.label())
                                    .mx_1()
                                    .px_2()
                                    .py_1()
                                    .min_h(px(29.))
                                    .rounded_xs()
                                    .cursor_pointer()
                                    .hover(|row| row.bg(rgb(theme::HOVER)))
                                    .when(scene == preview.scene, |row| {
                                        row.bg(rgb(theme::SELECTED)).text_color(rgb(ICE))
                                    })
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon(
                                        scene.icon(),
                                        if scene == preview.scene { ICE } else { MUTED },
                                        13.,
                                    ))
                                    .child(scene.label())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.preview_scene(scene, cx)
                                    }))
                            }))
                    })),
            );

        let header = div()
            .h(px(50.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .border_b(px(1.))
            .border_color(rgb(EDGE))
            .bg(rgb(PANEL))
            .child(logo(23.))
            .child(div().text_size(px(14.)).child(product_name()))
            .when(compact, |header| {
                header.child(self.preview_menu_trigger(
                    preview.scene.label(),
                    active_menu.is_some(),
                    cx,
                ))
            })
            .child(div().flex_1())
            .child(Self::preview_toggle(
                "preview-sound",
                if preview.sound {
                    tr!("声音 开", "Sound on")
                } else {
                    tr!("声音 关", "Sound off")
                },
                Icon::Sound(preview.sound),
                preview.sound,
                Self::toggle_preview_sound,
                cx,
            ))
            .child(Self::preview_toggle(
                "preview-motion",
                if preview.motion.enabled() {
                    tr!("动效 开", "Motion on")
                } else {
                    tr!("动效 关", "Motion off")
                },
                Icon::Motion(preview.motion.enabled()),
                preview.motion.enabled(),
                Self::toggle_preview_motion,
                cx,
            ))
            .child(
                div()
                    .id("preview-play")
                    .h(px(30.))
                    .min_w(px(104.))
                    .px_2()
                    .rounded_xs()
                    .border(px(1.))
                    .border_color(rgb(if preview.playing { EDGE } else { ICE }))
                    .bg(if preview.playing {
                        rgb(PANEL)
                    } else {
                        tint(ICE, 28)
                    })
                    .text_color(rgb(if preview.playing { MUTED } else { ICE }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .when(!preview.playing, |button| {
                        button
                            .tab_index(0)
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::HOVER)))
                            .focus(|style| style.bg(rgb(theme::SELECTED)))
                            .child(icon(Icon::Play, ICE, 12.))
                            .on_click(cx.listener(|this, _, _, cx| this.preview_play(cx)))
                            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                                if !event.is_held && event.keystroke.key == "enter" {
                                    this.preview_play(cx);
                                    window.prevent_default();
                                    cx.stop_propagation();
                                }
                            }))
                    })
                    .child(if preview.playing {
                        tr_format!(
                            "{} / {PLAYBACK_SECONDS} 秒",
                            "{} / {PLAYBACK_SECONDS} s",
                            preview.elapsed.unwrap_or_default()
                        )
                    } else {
                        tr!("播放", "Play").into()
                    }),
            );

        let viewport = window.viewport_size();
        let width = f32::from(viewport.width) - if compact { 0. } else { 175. };
        let report = preview
            .bench
            .as_ref()
            .and_then(|bench| bench.meter.report());
        let chart_height = f32::from(viewport.height) - if report.is_some() { 207. } else { 145. };
        let chart = self.preview_chart(preview, now, (width, chart_height), cx);

        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(INK))
            .text_color(rgb(TEXT))
            .text_size(px(12.))
            .track_focus(&self.focus)
            .when_some(preview.bench.as_ref(), |root, bench| {
                root.relative()
                    .child(bench.meter.frame_probe(false))
                    .on_mouse_move(
                        cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
                            if let Some(bench) = this
                                .preview
                                .as_mut()
                                .and_then(|preview| preview.bench.as_mut())
                                && bench.move_divider(event, width)
                            {
                                cx.notify();
                            }
                        }),
                    )
                    .capture_any_mouse_up(cx.listener(
                        move |this, event: &gpui::MouseUpEvent, _, cx| {
                            if event.button == MouseButton::Left
                                && this
                                    .preview
                                    .as_mut()
                                    .and_then(|preview| preview.bench.as_mut())
                                    .is_some_and(|bench| {
                                        bench.finish_drag(event.position.x.into(), width)
                                    })
                            {
                                cx.notify();
                            }
                        },
                    ))
            })
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if event.is_held
                    || key.modifiers.control
                    || key.modifiers.platform
                    || key.modifiers.alt
                {
                    return;
                }
                if key.key == "tab" {
                    this.close_preview_menu(cx);
                    if key.modifiers.shift {
                        window.focus_prev();
                    } else {
                        window.focus_next();
                    }
                    cx.stop_propagation();
                    window.prevent_default();
                    return;
                }
                let preview = this.preview.as_mut().expect("demo window");
                if let Some(menu) = preview
                    .menu
                    .as_mut()
                    .filter(|_| window.viewport_size().width < px(COMPACT_WIDTH))
                {
                    match key.key.as_str() {
                        "escape" => preview.menu = None,
                        "up" => menu.cursor = (menu.cursor + Scene::COUNT - 1) % Scene::COUNT,
                        "down" => menu.cursor = (menu.cursor + 1) % Scene::COUNT,
                        "enter" | "space" => {
                            let cursor = menu.cursor;
                            this.choose_preview_menu(cursor, cx);
                        }
                        _ => return,
                    }
                    cx.notify();
                    cx.stop_propagation();
                    window.prevent_default();
                    return;
                }
                if key.key == "space" {
                    this.preview_play(cx);
                    cx.stop_propagation();
                    window.prevent_default();
                }
            }))
            .child(header)
            .child(div().h(px(2.)).flex_shrink_0().bg(rgb(EDGE)).when_some(
                preview.elapsed,
                |track, elapsed| {
                    track.child(
                        div()
                            .h_full()
                            .w(gpui::relative(
                                f32::from(elapsed) / f32::from(PLAYBACK_SECONDS),
                            ))
                            .bg(rgb(ICE)),
                    )
                },
            ))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .when(!compact, |body| body.child(rail))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .min_h(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .px_4()
                                    .py_2()
                                    .flex_shrink_0()
                                    .border_b(px(1.))
                                    .border_color(rgb(EDGE))
                                    .when(!compact, |heading| {
                                        heading.child(
                                            div()
                                                .text_size(px(17.))
                                                .text_color(rgb(TEXT))
                                                .child(preview.scene.label()),
                                        )
                                    })
                                    .child(
                                        div()
                                            .mt_1()
                                            .text_size(px(11.))
                                            .text_color(rgb(MUTED))
                                            .child(preview.scene.notes()[preview.step.index()]),
                                    )
                                    .when_some(report, |heading, report| {
                                        heading.child(
                                            div()
                                                .mt_1()
                                                .text_size(px(11.))
                                                .text_color(rgb(ICE))
                                                .child(report),
                                        )
                                    }),
                            )
                            .child(div().flex_1().min_h(px(0.)).overflow_hidden().child(chart)),
                    ),
            )
            .when_some(active_menu, |root, menu| {
                root.child(self.preview_menu(menu, preview, window, cx))
            })
            .when_some(preview.bench.as_ref(), |root, bench| {
                root.child(bench.meter.frame_probe(true))
            })
    }

    fn preview_workbench(
        &self,
        preview: &Preview,
        sample: &workbench_replay::Sample,
        now: Instant,
        (width, height): (f32, f32),
        cx: &mut Context<Self>,
    ) -> Div {
        let bench = preview.bench.as_ref().expect("workbench scene is prepared");
        let width = width.max(280.);
        let [left, right] = bench.widths(width);
        let height = height.max(300.);
        let upper = (height * 0.51).round();
        let lower = height - upper;
        let book_time = bench.replay.book_clock(
            now.saturating_duration_since(preview.started)
                .min(Duration::from_secs(u64::from(PLAYBACK_SECONDS))),
        );
        let mut chart_settings = default_charts()[0];
        chart_settings.volume = true;
        chart_settings.zones = false;
        chart_settings.regime = false;
        let breakout = sample.breakout_bar();
        let phase = (preview.step == PreviewStep::Trigger && breakout.is_some())
            .then(|| {
                now.saturating_duration_since(preview.entered).as_secs_f32() / FINISH.as_secs_f32()
            })
            .filter(|phase| *phase < 1.);
        let supporting = structure_fx::supporting_motion(
            preview.motion,
            phase.map(|_| structure_fx::Effect::Breakout),
        );
        let marker = breakout.map(|(bar, closed)| ChartMarker {
            bar,
            price: workbench_replay::BOUNDARY as f32,
            event_price: closed.candle.close as f32,
            color: ICE,
            effect: 1,
            related_bar: None,
            downward: false,
            label: tr!("突破确认", "Confirmed breakout"),
            analysis_pin: false,
            evidence: None,
        });
        let price = plot_chart(
            &sample.bars,
            marker,
            phase,
            preview.motion,
            chart_settings,
            PlotDisplay {
                animation_time: Some(now),
                last_price: sample.tape.last_price.map(|value| live_candle::Price {
                    value,
                    from_trade: true,
                    flash: breakout
                        .filter(|_| phase.is_some())
                        .map(|(_, bar)| (bar.time, preview.entered)),
                }),
                ..Default::default()
            },
        );
        let flow = flow::preview_panel(
            FlowSettings {
                bucket: 10,
                ..Default::default()
            },
            &sample.tape,
            supporting,
            now,
            &self.profile,
            cx,
        );
        let heat = depth_chart::panel(
            Some(sample.book.clone()),
            depth_chart::State::Demo(book_time),
            DepthSettings {
                view: DepthView::Heatmap,
                heat_seconds: 90,
                heat_multiplier: 2,
                ..Default::default()
            },
            supporting,
            false,
            &self.heatmap,
            cx,
        );
        let liquidation_view = liquidation_chart::View::new(
            &sample.perpetual,
            Timeline::Demo(workbench_replay::START),
            Default::default(),
        );
        let liquidation = div().child(liquidation_chart::graph(
            &liquidation_view,
            Pair::BTC,
            2,
            (lower - 26.).max(110.),
            supporting,
            liquidation_view.impacts(&sample.perpetual, supporting, now),
            &self.liquidation_inspector,
        ));
        div()
            .size_full()
            .flex()
            .overflow_hidden()
            .child(
                div()
                    .w(px(left))
                    .flex_shrink_0()
                    .child(bench.meter.pane(0, upper, price))
                    .child(bench.meter.pane(1, lower, flow)),
            )
            .child(bench.divider(width, cx))
            .child(
                div()
                    .w(px(right))
                    .flex_shrink_0()
                    .child(bench.meter.pane(2, upper, heat))
                    .child(bench.meter.pane(3, lower, liquidation)),
            )
    }

    fn preview_chart(
        &self,
        preview: &Preview,
        now: Instant,
        size: (f32, f32),
        cx: &mut Context<Self>,
    ) -> Div {
        let container = div().size_full().min_h(px(0.)).flex().flex_col();
        let motion = preview.motion;
        match (&preview.sample, preview.scene) {
            (Sample::Signals(frame), Scene::Signals(scenario)) => {
                self.preview_signal_chart(preview, scenario, frame, now, cx)
            }
            (Sample::Workbench(sample), Scene::Workbench) => {
                self.preview_workbench(preview, sample, now, size, cx)
            }
            (Sample::Perpetual(data), Scene::Liquidations) => {
                container.child(perpetual_panel::panel(
                    Some(data),
                    Pair::BTC,
                    2,
                    size,
                    motion,
                    perpetual_panel::Display {
                        timeline: Timeline::DEMO,
                        settings: Default::default(),
                    },
                    &self.liquidation_inspector,
                ))
            }
            (Sample::Trades(tape), Scene::Flow(view)) => container.child(flow::preview_panel(
                FlowSettings {
                    view,
                    bubble_seconds: 60,
                    ..Default::default()
                },
                tape,
                motion,
                now,
                &self.profile,
                cx,
            )),
            (Sample::Book(book), Scene::Depth(view)) => container.child(depth_chart::panel(
                Some(book.clone()),
                depth_chart::State::Demo(now),
                DepthSettings {
                    view,
                    ..self.settings.depth
                },
                motion,
                false,
                &self.heatmap,
                cx,
            )),
            (
                Sample::Price,
                scene @ (Scene::Structure(_)
                | Scene::StructureOverlap
                | Scene::Candle
                | Scene::TrendClose),
            ) => {
                let is_main = scene != Scene::TrendClose;
                let structure = scene.is_structure();
                let mut settings = default_charts()[usize::from(!is_main)];
                settings.volume = true;
                if !structure {
                    settings.zones = false;
                    settings.regime = false;
                }
                let (last, head) = scene.chart_bounds(preview.step);
                let selected = self
                    .selected
                    .filter(|&index| head.is_some_and(|head| index <= head))
                    .or(head);
                let impact = structure && scene.animates(preview.step) && self.selected.is_none();
                let phase = impact
                    .then(|| {
                        now.duration_since(preview.entered).as_secs_f32() / FINISH.as_secs_f32()
                    })
                    .filter(|phase| *phase < 1.);
                let flash = match (scene, preview.step) {
                    (Scene::Structure(1), PreviewStep::Trigger)
                    | (
                        Scene::Candle | Scene::TrendClose,
                        PreviewStep::Trigger | PreviewStep::After(SECOND_CLOSE),
                    ) => Some((last, preview.entered)),
                    (Scene::Structure(0), PreviewStep::After(1)) => Some((last, preview.entered)),
                    _ => None,
                };
                let forming = scene.forming(preview.step);
                let prices = scene.prices();
                let updates = scene.candle_updates(preview.step, last, preview.subframe);
                let latest = updates[0].map_or(f64::from(prices[last]), |(_, candle)| candle.close);
                container
                    .child(div().flex_1().min_h(px(0.)).child(chart(
                        prices,
                        last,
                        selected,
                        DemoPlot {
                            phase,
                            companions: if scene == Scene::StructureOverlap && phase.is_some() {
                                [Some(1), Some(2)]
                            } else {
                                [None; 2]
                            },
                            flash,
                            forming,
                            animation_time: Some(now),
                            updates,
                        },
                        motion,
                        settings,
                    )))
                    .when(structure, |container| {
                        container.child(
                            div()
                                .h(px(108.))
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .border_t(px(1.))
                                .border_color(rgb(EDGE))
                                .child(event_timeline(head, selected, phase, motion, cx)),
                        )
                    })
                    .child(
                        div()
                            .h(px(24.))
                            .px_3()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(10.))
                            .text_color(rgb(MUTED))
                            .child(display_clock(
                                if is_main {
                                    demo_main_time(last)
                                } else {
                                    (660 + 60 * last) as u64 * 60_000
                                },
                                false,
                            ))
                            .child(format!(
                                "{} {:.2}",
                                if forming {
                                    tr!("盘中价", "Live price")
                                } else {
                                    tr!("收盘价", "Close price")
                                },
                                latest
                            ))
                            .when_some(selected, |row, index| {
                                row.child(
                                    div()
                                        .text_color(rgb(SIGNALS[index].color))
                                        .child(SIGNALS[index].detail.text()),
                                )
                            }),
                    )
            }
            _ => unreachable!("demo sample matches its scene"),
        }
    }

    fn preview_signal_chart(
        &self,
        preview: &Preview,
        scenario: Scenario,
        frame: &preview_signals::Frame,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> Div {
        use preview_signals::{INSTRUMENT, INTERVAL, SENSITIVITY};

        let unit = DeltaUnit::Base;
        let signals = self.flow_signals.borrow_mut().signals(
            INSTRUMENT,
            &frame.bars,
            &frame.tape,
            INTERVAL,
            unit,
            SENSITIVITY,
            Default::default(),
        );
        let latest = signals
            .iter()
            .find(|signal| signal.kind == scenario.kind())
            .map(|signal| {
                analysis_panels::Pin::for_signal(signal, INSTRUMENT, INTERVAL, SENSITIVITY)
            });
        let selected = self.analysis_pin.or(latest);
        let marker = selected.and_then(|pin| ChartMarker::from_analysis(pin, &frame.bars));
        let phase = (preview.step == PreviewStep::Trigger && marker.is_some())
            .then(|| now.duration_since(preview.entered).as_secs_f32() / FINISH.as_secs_f32())
            .filter(|&phase| phase < 1.);
        let mut settings = default_charts()[0];
        settings.interval = INTERVAL;
        settings.auto_scale = true;
        settings.volume = true;
        settings.zones = false;
        settings.regime = false;
        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h(px(0.))
            .child(div().flex_1().min_h(px(0.)).child(plot_chart(
                &frame.bars,
                marker,
                phase,
                preview.motion,
                settings,
                PlotDisplay {
                    animation_time: Some(now),
                    last_price: frame.bars.last().map(|bar| live_candle::Price {
                        value: bar.candle.close,
                        from_trade: false,
                        flash: None,
                    }),
                    ..Default::default()
                },
            )))
            .child(
                div()
                    .h(px(120.))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .border_t(px(1.))
                    .border_color(rgb(EDGE))
                    .child(analysis_panels::signals(
                        analysis_panels::SignalView {
                            bars: &frame.bars,
                            tape: Some(&frame.tape),
                            cache: &self.flow_signals,
                            instrument: INSTRUMENT,
                            interval: INTERVAL,
                            unit,
                            rules: Default::default(),
                            sensitivity: SENSITIVITY,
                            enabled: [
                                scenario == Scenario::Divergence,
                                scenario == Scenario::Absorption,
                            ],
                            trade_state: TradeState::Live,
                            price_status: Status::Live,
                            decimals: 2,
                            selected,
                            show_date: false,
                            feedback: None,
                        },
                        cx,
                    )),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{instruments::Pair, market_data::Interval};

    #[test]
    fn each_scene_has_one_trigger_and_nine_updates_in_ten_seconds() {
        assert_eq!(
            SAMPLE_INTERVAL * (u32::from(SAMPLE_TICKS) + 1),
            Duration::from_secs(10)
        );
        for scene in Scene::all() {
            let sequence: Vec<_> = scene.playback().collect();
            let lead = scene.trigger_second();
            assert_eq!(sequence.len(), usize::from(SAMPLE_TICKS));
            assert_eq!(sequence[usize::from(lead - 1)], PreviewStep::Trigger);
            assert_eq!(
                sequence
                    .iter()
                    .filter(|&&step| step == PreviewStep::Trigger)
                    .count(),
                1
            );
            assert_eq!(
                sequence.last(),
                Some(&PreviewStep::After(SAMPLE_TICKS - lead))
            );
            let mut preview = Preview::new();
            preview.scene = scene;
            let visual = preview
                .animation_time(preview.entered + EFFECT_WINDOW)
                .duration_since(preview.entered);
            assert!(visual.abs_diff(scene.duration()) < Duration::from_micros(5));
        }
    }

    #[test]
    fn demo_signals_confirm_on_the_third_second_using_the_live_rules() {
        use preview_signals::{INSTRUMENT, INTERVAL, SENSITIVITY};

        for scene in Scene::SIGNALS {
            let Scene::Signals(scenario) = scene else {
                unreachable!()
            };
            let now = Instant::now();
            let mut cache = crate::flow_signals::Cache::default();
            let mut confirmation = None;
            let mut previous = 0;
            for step in std::iter::once(PreviewStep::BASELINE).chain(scene.playback()) {
                let frame = scenario.frame(step, now);
                if previous > 0 {
                    assert_eq!(frame.bars.len(), previous + 1);
                }
                previous = frame.bars.len();
                let signals = cache.signals(
                    INSTRUMENT,
                    &frame.bars,
                    &frame.tape,
                    INTERVAL,
                    DeltaUnit::Base,
                    SENSITIVITY,
                    Default::default(),
                );
                let mut matching = signals
                    .iter()
                    .filter(|signal| signal.kind == scenario.kind());
                let signal = matching.next();
                assert!(matching.next().is_none(), "{scenario:?} {step:?}");
                match step {
                    PreviewStep::Before(_) => assert!(signal.is_none(), "{scenario:?} {step:?}"),
                    PreviewStep::Trigger => {
                        let signal = signal.unwrap_or_else(|| {
                            panic!("{scenario:?} must confirm at the trigger: {signals:?}")
                        });
                        assert_eq!(signal.time, frame.bars[frame.bars.len() - 2].time);
                        let pin = analysis_panels::Pin::for_signal(
                            signal,
                            INSTRUMENT,
                            INTERVAL,
                            SENSITIVITY,
                        );
                        assert!(ChartMarker::from_analysis(pin, &frame.bars).is_some());
                        confirmation = Some(signal.time);
                    }
                    PreviewStep::After(_) => {
                        assert_eq!(signal.map(|signal| signal.time), confirmation)
                    }
                }
            }
        }
    }

    #[test]
    fn a_candle_holds_its_time_until_close_and_preserves_its_final_ohlcv() {
        for scene in Scene::CANDLES {
            let first = scene.candle_close_index();
            let mut previous = None::<price_action::indicators::Candle>;
            for step in [
                PreviewStep::BASELINE,
                PreviewStep::Before(1),
                PreviewStep::Before(2),
                PreviewStep::Trigger,
            ] {
                let (index, marker) = scene.chart_bounds(step);
                assert_eq!(index, first);
                assert!(marker.is_none());
                assert_eq!(scene.forming(step), step != PreviewStep::Trigger);
                let (_, candle) = scene.candle_updates(step, index, 0)[0].unwrap();
                assert!(previous.is_none_or(|prior| candle.open == prior.open
                    && candle.close != prior.close
                    && candle.high >= prior.high
                    && candle.low <= prior.low
                    && candle.volume > prior.volume));
                previous = Some(candle);
            }
            let mut second_close = None;
            let mut prior = None;
            let summary = |bar: price_action::indicators::Candle| {
                (bar.open, bar.high, bar.low, bar.close, bar.volume)
            };
            for tick in 1..=SAMPLE_TICKS - 3 {
                let step = PreviewStep::After(tick);
                let (index, _) = scene.chart_bounds(step);
                let third = tick > SECOND_CLOSE;
                assert_eq!(index, first + if third { 2 } else { 1 });
                assert_eq!(scene.forming(step), tick != SECOND_CLOSE);
                assert_eq!(scene.animates(step), tick == SECOND_CLOSE);
                let [
                    Some((_, candle)),
                    Some((finished_index, closed)),
                    retained_second,
                ] = scene.candle_updates(step, index, 0)
                else {
                    panic!("following frame retains the closed candle")
                };
                assert_eq!(finished_index, first);
                assert_eq!(summary(closed), summary(previous.unwrap()));
                if third {
                    let (finished, retained) = retained_second.unwrap();
                    assert_eq!(finished, first + 1);
                    assert_eq!(Some(summary(retained)), second_close);
                    assert_eq!(candle.open, retained.close);
                } else {
                    assert_eq!(candle.open, closed.close);
                    assert!(retained_second.is_none());
                }
                assert!(prior.is_none_or(|(prev_index, prev_close, prev_volume)| {
                    index != prev_index
                        || (candle.close != prev_close && candle.volume > prev_volume)
                }));
                if tick == SECOND_CLOSE {
                    second_close = Some(summary(candle));
                }
                prior = Some((index, candle.close, candle.volume));
            }
        }
    }

    #[test]
    fn structure_events_stay_inside_their_visible_candles() {
        for scene in Scene::STRUCTURE {
            let mut previous = 0;
            for step in std::iter::once(PreviewStep::BASELINE).chain(scene.playback()) {
                let (last, marker) = scene.chart_bounds(step);
                assert!((previous..PRICES.len()).contains(&last));
                assert!(marker.is_none_or(|event| SIGNALS[event].bar <= last));
                previous = last;
            }
        }
        assert_eq!(
            std::array::from_fn::<_, 4, _>(
                |i| super::super::demo_event_price(i) - super::super::LEVEL
            ),
            [90., 370., -5., -340.]
        );
        assert!(
            (0..SIGNALS[0].bar)
                .all(|i| super::super::ohlc(&PRICES, i, true).1 < super::super::LEVEL)
        );
    }

    #[test]
    fn order_flow_scenes_update_each_second_and_only_large_trades_pulse() {
        let now = Instant::now();
        for scene in Scene::FLOW {
            let build = |step| trade_feed::Tape::demo(scene.sample(), step, now);
            let before = build(PreviewStep::BASELINE);
            let trigger = build(PreviewStep::Trigger);
            let after = build(PreviewStep::After(SAMPLE_TICKS - 1));
            assert!(before.newest < trigger.newest && trigger.newest < after.newest);
            for tick in 1..=SAMPLE_TICKS - 1 {
                assert_eq!(
                    build(PreviewStep::After(tick)).newest,
                    trigger.newest + u64::from(tick) * 1000
                );
            }
            assert!(before.impacts(0., now).next().is_none());
            assert!(trigger.impacts(0., now).next().is_some());
            assert!(after.impacts(0., now).next().is_none());
            for tick in 1..=SAMPLE_TICKS - 1 {
                let step = PreviewStep::After(tick);
                let tape = build(step);
                let impact = tape.impacts(0., now).next();
                assert_eq!(impact.is_some(), scene.animates(step));
                if let Some((hit, _)) = impact {
                    let expected = if scene == Scene::Flow(FlowView::Delta) {
                        price_action::order_flow::Aggressor::Buy
                    } else {
                        price_action::order_flow::Aggressor::Sell
                    };
                    assert_eq!(hit.print.side, expected);
                    assert_eq!(hit.print.time, tape.newest);
                }
            }
            let bucket = Pair::BTC.footprint_ticks(25, None);
            let last_bar_delta = |tape: &trade_feed::Tape| {
                tape.footprints(bucket, Interval::M5)
                    .bars
                    .last()
                    .unwrap()
                    .totals()
                    .delta()
            };
            assert_ne!(last_bar_delta(&before), last_bar_delta(&trigger));
            assert_ne!(last_bar_delta(&trigger), last_bar_delta(&after));
            if scene == Scene::Flow(FlowView::Delta) {
                assert!(last_bar_delta(&before) > 0.);
                assert!(last_bar_delta(&trigger) < 0.);
            }
            if scene == Scene::Flow(FlowView::Profile) {
                let poc = |tape: &trade_feed::Tape| {
                    tape.profile(bucket, 6)
                        .unwrap()
                        .levels(bucket, FlowSettings::DEFAULT_VALUE_AREA)
                        .unwrap()
                        .poc
                };
                assert_ne!(poc(&before), poc(&trigger));
                assert_ne!(poc(&trigger), poc(&after));
                let volume = |tape: &trade_feed::Tape| {
                    tape.profile(bucket, 6)
                        .unwrap()
                        .distribution
                        .totals()
                        .total()
                };
                assert!(volume(&before) < volume(&trigger) && volume(&trigger) < volume(&after));
            }
        }
    }

    #[test]
    fn each_depth_scene_updates_its_book_and_retains_the_trigger_in_history() {
        let now = Instant::now();
        for scene in Scene::DEPTH {
            let build = |step| depth_feed::Frame::demo(scene.sample(), step, now);
            let before = build(PreviewStep::BASELINE);
            let trigger = build(PreviewStep::Trigger);
            let after = build(PreviewStep::After(SAMPLE_TICKS - 1));
            let change = trigger.last_change.unwrap();
            let quantity = |book: &depth_feed::Frame| {
                book.bids
                    .iter()
                    .chain(&book.asks)
                    .find(|level| level.price_ticks == change.price_ticks)
                    .map_or(0., |level| level.quantity)
            };
            assert_ne!(quantity(&before), quantity(&trigger));
            assert_eq!(change.phase(now), Some(0.));
            assert!(
                after
                    .last_change
                    .and_then(|change| change.phase(now))
                    .is_none()
            );
            for tick in 1..=SAMPLE_TICKS - 1 {
                let step = PreviewStep::After(tick);
                let frame = build(step);
                assert_eq!(frame.time, trigger.time + u64::from(tick) * 1000);
                if scene.animates(step) {
                    let cue = frame.last_change.unwrap();
                    assert_eq!(cue.phase(now), Some(0.));
                    assert_eq!(cue.time, frame.time);
                }
            }
            assert!(
                after
                    .history
                    .iter()
                    .filter(|sample| sample.time >= change.time && sample.change.is_some())
                    .count()
                    >= 3
            );
            assert!(
                after
                    .history
                    .iter()
                    .any(|sample| sample.time == change.time && sample.change.is_some())
            );
        }
    }
}
