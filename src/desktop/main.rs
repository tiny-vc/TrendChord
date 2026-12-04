#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

#[macro_use]
mod locale;
use locale::{Language, Localized};

mod alert_inbox;
mod alert_sound;
mod market_cache;
mod preview;
mod preview_signals;
mod structure_fx;
use preview::{Preview, PreviewStep};

mod display_time;
mod workspaces;
use display_time::{DisplayZone, date_label, display_clock, display_date, zone_label};
use workspaces::{Placement, Registry, Workspace};
mod theme;
use theme::{DirectionPalette, Theme, direction_color, rgb, rgba};
mod instruments;
use instruments::{
    ChangeBasis, Instrument, MarketKind, Pair, change_label, change_percent, tick_label,
};
mod binance_net;
mod book_ticker;
mod depth_chart;
mod depth_feed;
mod live_candle;
use depth_chart::{DepthSettings, DepthView};
mod icons;
use icons::{Icon, icon};
mod bubbles;
mod liquidation_chart;
mod performance;
mod perpetual_feed;
mod perpetual_panel;
mod preferences;
mod replay_benchmark;
mod time_link;
mod workbench_replay;
use performance::Performance;
mod trade_feed;
use preferences::{Preferences, StructureWatch};
mod live_structure;
use live_structure::{
    ALL_EVENTS, BREAKOUTS, EVENT_TYPES, EventFilter, EventKey, LiveEvent, Sensitivity,
};
mod feed_ui;
mod market_data;
use feed_ui::Stage;
use market_data::{Bar, History, Interval, Status};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU8, Ordering},
    },
};
use trade_feed::TradeState;
mod flow;
mod volume_profile;
use flow::{CvdOrigin, DeltaDisplay, DeltaUnit, FlowSettings, FlowView};
use volume_profile::{ProfileSpan, VWAP_COLOR};
mod analysis_panels;
mod anchored_vwap;
mod candle_patterns;
mod chart_references;
mod chart_settings;
mod chart_view;
mod drawings;
mod flow_signals;
use chart_references::{ChartReferences, ProjectedZone, nearby_zones};
use chart_view::{
    ChartView, EvidenceView, PanAnchor, PlotLayout, PriceRail, Visible, bar_at_time, bar_spacing,
    plot_width,
};
mod dock;

use chart_settings::{
    ChartSettings, ChartType, MacdPreset, Overlay, PriceRange, RsiBand, Study, default_charts,
};
use dock::{Dock, GRIP, Pane, Preset, Slot, TOOLBAR_HEIGHT};
use gpui::{
    App, Application, Background, Bounds, ContentMask, Context, Corner, Div, Entity, FocusHandle,
    Image, ImageFormat, MouseButton, PathBuilder, Pixels, Point, Render, Rgba, ScrollHandle,
    Subscription, Task, TextRun, TitlebarOptions, WeakEntity, Window, WindowBounds, WindowOptions,
    anchored, canvas, div, fill, img, linear_color_stop, linear_gradient, point, prelude::*, px,
    size,
};
use price_action::indicators::{self, Candle, Series};
use price_action::market_structure::{EventKind, MarketStructure, Regime, SetupFailure, Zone};
use price_action::structure::{Comparison, Side, swings};
use std::time::{Duration, Instant};

fn product_name() -> &'static str {
    tr!("趋弦", "TrendChord")
}
fn product_title() -> &'static str {
    tr!("趋弦 · TrendChord", "TrendChord")
}
const LOGO: &[u8] = include_bytes!("../../assets/trendchord-logo.png");
const PROJECT_URL: &str = env!("CARGO_PKG_REPOSITORY");
const CONTACT_EMAIL: &str = "1467503496@qq.com";

fn logo(size: f32) -> gpui::Img {
    static IMAGE: OnceLock<Arc<Image>> = OnceLock::new();
    img(Arc::clone(IMAGE.get_or_init(|| {
        Arc::new(Image::from_bytes(ImageFormat::Png, LOGO.to_vec()))
    })))
    .w(px(size))
    .h(px(size))
    .flex_shrink_0()
}

const INK: u32 = 0x090c14;
const PANEL: u32 = 0x101521;
const EDGE: u32 = 0x242e40;
const MUTED: u32 = 0x91a3be;
const TEXT: u32 = 0xe6efff;
const UP: u32 = 0x64e9c3;
const DOWN: u32 = 0xfd718b;
const ICE: u32 = 0x63dcff;
const VIOLET: u32 = 0xb295ff;
const LEVEL: f32 = 67_200.0;
const FINISH: Duration = Duration::from_millis(950);

const PRICES: [f32; 34] = [
    66330., 66450., 66410., 66560., 66720., 66610., 66590., 66870., 67000., 66830., 66650., 66780.,
    66920., 67070., 66920., 66720., 66930., 67010., 66980., 67095., 67040., 66980., 66890., 67010.,
    67050., 67100., 67120., 67130., 67570., 67420., 67350., 67400., 66860., 66780.,
];
const BACKGROUND: [f32; 26] = [
    66550., 66370., 66310., 66180., 66230., 66060., 66120., 66230., 66050., 66180., 66300., 66410.,
    66800., 66500., 66610., 66710., 67050., 66800., 66470., 66540., 66900., 67020., 67300., 67110.,
    67200., 67325.,
];

struct Signal {
    bar: usize,
    name: Localized,
    detail: Localized,
    color: u32,
}

fn demo_event_price(index: usize) -> f32 {
    let (_, high, low, close) = ohlc(&PRICES, SIGNALS[index].bar, true);
    match index {
        0 => high,
        2 => low,
        _ => close,
    }
}

const SIGNALS: [Signal; 4] = [
    Signal {
        bar: 27,
        name: Localized::new("盘中越界", "Intrabar breach"),
        detail: Localized::new("最高 67,290 · 收盘待确认", "High 67,290 · awaiting close"),
        color: 0xffcb79,
    },
    Signal {
        bar: 28,
        name: Localized::new("突破确认", "Confirmed breakout"),
        detail: Localized::new(
            "收盘 67,570 · 高于边界 370 USDT",
            "Close 67,570 · 370 USDT above boundary",
        ),
        color: ICE,
    },
    Signal {
        bar: 30,
        name: Localized::new("回测边界", "Boundary retest"),
        detail: Localized::new(
            "最低 67,195 · 收盘仍在边界上方",
            "Low 67,195 · close held above boundary",
        ),
        color: VIOLET,
    },
    Signal {
        bar: 32,
        name: Localized::new("突破失效", "Failed breakout"),
        detail: Localized::new(
            "收盘 66,860 · 重新进入交易区间",
            "Close 66,860 · back inside the range",
        ),
        color: DOWN,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Motion {
    Full,
    Reduced,
    Off,
}

impl Motion {
    fn enabled(self) -> bool {
        self != Self::Off
    }

    fn toggled(self) -> Self {
        if self.enabled() {
            Self::Off
        } else {
            Self::Full
        }
    }

    fn limited(self, compact: bool) -> Self {
        if compact && self == Self::Full {
            Self::Reduced
        } else {
            self
        }
    }
}

struct WorkbenchEffects {
    motion: Motion,
    supporting: Motion,
    chart_cues: live_structure::VisualCues,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Audio {
    #[default]
    Muted,
    Glass,
    Pulse,
}

impl Audio {
    fn label(self) -> &'static str {
        match self {
            Self::Muted => tr!("静音", "Mute"),
            Self::Glass => tr!("清脆", "Glass"),
            Self::Pulse => tr!("脉冲", "Pulse"),
        }
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn playback(self, signal: usize, volume: u8) -> Option<Duration> {
        let sounds = match self {
            Self::Muted => return None,
            Self::Glass => ["Tink", "Glass", "Pop", "Funk"],
            Self::Pulse => ["Morse", "Ping", "Pop", "Submarine"],
        };
        if volume == 0 {
            return None;
        }
        let file = sounds[signal % sounds.len()];
        alert_sound::play(file, volume)
    }

    fn play(self, signal: usize, volume: u8) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        let _ = self.playback(signal, volume);
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let _ = (signal, volume);
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum SoundPreview {
    #[default]
    Idle,
    Playing,
    Played,
    Failed,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum HistoryEdge {
    #[default]
    Available,
    Loading(u64),
    Exhausted,
    Failed,
}

struct ConfirmedZones {
    last_close: Bar,
    zones: Vec<Zone>,
}

type ProfileCache = HashMap<(u64, usize, u8), Option<trade_feed::ProfileLevels>>;

struct Market {
    instrument: Instrument,
    market: History,
    history_edges: [HistoryEdge; Interval::ALL.len()],
    trades: Option<Arc<trade_feed::Tape>>,
    trade_state: TradeState,
    profile_cache: RefCell<ProfileCache>,
    confirmed_zones: RefCell<[Option<ConfirmedZones>; Interval::ALL.len()]>,
    trade_started_at: Instant,
    depth: Option<Arc<depth_feed::Frame>>,
    book_quote: Option<book_ticker::Quote>,
    book_live: bool,
    book_task: Option<Task<()>>,
    live_clocks: [Option<(u64, Instant)>; Interval::ALL.len()],
    candle_flashes: [Option<(u64, Instant)>; Interval::ALL.len()],
    depth_state: depth_chart::State,
    depth_started_at: Instant,
    created_at: Instant,
    priority: Arc<AtomicU8>,
    series_status: [Status; Interval::ALL.len()],
    series_recovery: [feed_ui::Recovery; Interval::ALL.len()],
    series_time: [Option<u64>; Interval::ALL.len()],
    daily_open: Option<(u64, f64)>,
    quote: Option<instruments::Quote>,
    structure: [live_structure::Series; Interval::ALL.len()],
    _prices: Task<()>,
    trade_task: Option<Task<()>>,
    depth_task: Option<Task<()>>,
}

impl Market {
    fn new(
        instrument: Instrument,
        selected: u8,
        presets: [Sensitivity; Interval::ALL.len()],
        cx: &mut Context<Self>,
    ) -> Self {
        let priority = Arc::new(AtomicU8::new(selected));
        let feed = market_data::subscribe(instrument, priority.clone());
        let now = Instant::now();
        feed_ui::reveal_later(cx);
        let prices = cx.spawn(async move |weak, cx| {
            while let Ok(update) = feed.recv().await {
                if weak
                    .update(cx, |market, cx| market.receive(update, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            instrument,
            market: Default::default(),
            history_edges: Default::default(),
            trades: None,
            trade_state: TradeState::Connecting,
            profile_cache: Default::default(),
            confirmed_zones: Default::default(),
            trade_started_at: now,
            depth: None,
            book_quote: None,
            book_live: false,
            book_task: None,
            live_clocks: Default::default(),
            candle_flashes: Default::default(),
            depth_state: Default::default(),
            depth_started_at: now,
            created_at: now,
            priority,
            series_status: [Status::Loading; Interval::ALL.len()],
            series_recovery: Default::default(),
            series_time: Default::default(),
            daily_open: None,
            quote: None,
            structure: std::array::from_fn(|i| {
                live_structure::Series::new(presets[i], Interval::ALL[i])
            }),
            _prices: prices,
            trade_task: None,
            depth_task: None,
        }
    }

    fn structure_preset(&self, interval: Interval) -> Sensitivity {
        self.structure[interval.index()].preset
    }

    fn set_structure_preset(
        &mut self,
        interval: Interval,
        preset: Sensitivity,
        cx: &mut Context<Self>,
    ) {
        let index = interval.index();
        if self.structure[index].preset == preset {
            return;
        }
        let bars = &self.market[index];
        let recent = &bars[bars.len().saturating_sub(market_data::RECENT_BARS)..];
        self.structure[index].apply_preset(preset, recent);
        self.confirmed_zones.get_mut()[index] = None;
        cx.notify();
    }

    fn project_zones(&self, interval: Interval, reference: f64) -> Vec<ProjectedZone> {
        let bars = &self.market[interval.index()];
        let Some(last) = bars.iter().rposition(|bar| bar.closed) else {
            return Vec::new();
        };
        let last_close = bars[last];
        let mut cache = self.confirmed_zones.borrow_mut();
        let cached = &mut cache[interval.index()];
        if cached
            .as_ref()
            .is_none_or(|entry| entry.last_close != last_close)
        {
            let first = (last + 1).saturating_sub(market_data::RECENT_BARS);
            let continuous = anchored_vwap::continuous_tail(&bars[first..=last], interval);
            let mut structure = MarketStructure::new(self.structure_preset(interval).config())
                .expect("valid structure preset");
            for bar in continuous.iter().filter(|bar| bar.closed) {
                structure.push_closed(bar.candle);
            }
            *cached = Some(ConfirmedZones {
                last_close,
                zones: structure.zones().to_vec(),
            });
        }
        nearby_zones(
            &cached.as_ref().expect("confirmed zones initialized").zones,
            reference,
        )
        .map(|zone| ProjectedZone {
            low: zone.low as f32,
            high: zone.high as f32,
            side: zone.side,
            source: interval,
        })
        .collect()
    }

    fn event_history(&self, interval: Interval, enabled: EventFilter) -> Vec<LiveEvent> {
        self.structure[interval.index()]
            .history(enabled)
            .take(40)
            .collect()
    }

    fn structure_alert(
        &self,
        interval: Interval,
        enabled: EventFilter,
    ) -> Option<(LiveEvent, Instant)> {
        let index = interval.index();
        (self.series_status[index] == Status::Live)
            .then(|| self.structure[index].latest(enabled))
            .flatten()
    }

    fn structure_visual(
        &self,
        interval: Interval,
        enabled: EventFilter,
    ) -> live_structure::VisualCues {
        let index = interval.index();
        if self.series_status[index] == Status::Live {
            self.structure[index].visual_cues(enabled, Instant::now(), FINISH)
        } else {
            [None; 3]
        }
    }

    fn profile_levels(&self, settings: FlowSettings) -> Option<trade_feed::ProfileLevels> {
        let tape = self.trades.as_deref()?;
        let (bucket, span, value_area) =
            settings.profile_inputs(self.instrument.pair, tape.last_price);
        let count = span.bars();
        *self
            .profile_cache
            .borrow_mut()
            .entry((bucket, count, value_area))
            .or_insert_with(|| tape.profile(bucket, count)?.levels(bucket, value_area))
    }

    fn start_trades(&mut self, cx: &mut Context<Self>) {
        if self.trade_task.is_some() {
            return;
        }
        self.trade_started_at = Instant::now();
        feed_ui::reveal_later(cx);
        let feed = trade_feed::subscribe(self.instrument);
        self.trade_task = Some(cx.spawn(async move |weak, cx| {
            while let Ok(update) = feed.recv().await {
                if weak
                    .update(cx, |market, cx| {
                        match update {
                            trade_feed::Update::Connected => {
                                market.trade_state = TradeState::Waiting
                            }
                            trade_feed::Update::Recovering => {
                                market.trade_state = TradeState::Recovering
                            }
                            trade_feed::Update::Frame(tape) => {
                                market.trades = Some(tape);
                                market.profile_cache.get_mut().clear();
                                market.trade_state = TradeState::Live;
                            }
                            trade_feed::Update::Cached(tape) => {
                                market.trades = Some(tape);
                                market.profile_cache.get_mut().clear();
                            }
                            trade_feed::Update::Offline => {
                                market.trade_state = TradeState::Retrying
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn start_book_quotes(&mut self, cx: &mut Context<Self>) {
        let feed = book_ticker::subscribe(self.instrument);
        self.book_task = Some(cx.spawn(async move |weak, cx| {
            while let Ok(update) = feed.recv().await {
                if weak
                    .update(cx, |market, cx| {
                        match update {
                            book_ticker::Update::Quote(quote) => {
                                market.book_quote = Some(quote);
                                market.book_live = true;
                            }
                            book_ticker::Update::Offline => market.book_live = false,
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn best_quotes(&self) -> Option<(book_ticker::Quote, bool)> {
        let depth_quotes = self.depth.as_ref().and_then(|depth| {
            book_ticker::Quote::new(
                depth_feed::quote_price(depth.bids.first()?.price_ticks as f64),
                depth_feed::quote_price(depth.asks.first()?.price_ticks as f64),
            )
        });
        if self.depth_state == depth_chart::State::Live
            && let Some(quote) = depth_quotes
        {
            return Some((quote, true));
        }
        self.book_quote
            .map(|quote| (quote, self.book_live))
            .or(depth_quotes.map(|quote| (quote, false)))
    }

    fn start_depth(&mut self, cx: &mut Context<Self>) {
        if self.depth_task.is_some() {
            return;
        }
        self.depth_started_at = Instant::now();
        feed_ui::reveal_later(cx);
        let feed = depth_feed::subscribe(self.instrument);
        self.depth_task = Some(cx.spawn(async move |weak, cx| {
            while let Ok(update) = feed.recv().await {
                if weak
                    .update(cx, |market, cx| {
                        match update {
                            depth_feed::Update::Syncing => {
                                market.depth_state = depth_chart::State::Syncing
                            }
                            depth_feed::Update::Frame(frame) => {
                                market.depth = Some(frame);
                                market.depth_state = depth_chart::State::Live;
                                market.book_task = None;
                                market.book_live = false;
                            }
                            depth_feed::Update::Retrying => {
                                market.depth_state = depth_chart::State::Retrying
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn receive_recent(&mut self, interval: Interval, bars: Arc<[Bar]>) {
        let index = interval.index();
        let previous = self.market[index].first().map(|bar| bar.time);
        let result = market_data::extend_recent(&self.market[index], bars, interval);
        if previous != result.first().map(|bar| bar.time) {
            self.history_edges[index] = HistoryEdge::Available;
        }
        self.market[index] = result;
    }

    fn restricted(&self) -> bool {
        self.series_status[0] == Status::Restricted
    }

    fn can_load_history(&self, interval: Interval) -> bool {
        let index = interval.index();
        self.market[index].len() < market_data::RETAINED_BARS
            && !matches!(self.history_edges[index], HistoryEdge::Exhausted)
            && !self.restricted()
    }

    fn load_older(&mut self, interval: Interval, retry: bool, cx: &mut Context<Self>) {
        let index = interval.index();
        if !self.can_load_history(interval)
            || !(self.history_edges[index] == HistoryEdge::Available
                || (retry && self.history_edges[index] == HistoryEdge::Failed))
        {
            return;
        }
        let Some(before) = self.market[index].first().map(|bar| bar.time) else {
            return;
        };
        self.history_edges[index] = HistoryEdge::Loading(before);
        let receiver = market_data::older_page(self.instrument, interval, before);
        cx.spawn(async move |weak, cx| {
            let page = receiver.recv().await.ok().flatten();
            let _ = weak.update(cx, |market, cx| {
                if market.history_edges[index] != HistoryEdge::Loading(before)
                    || market.market[index].first().map(|bar| bar.time) != Some(before)
                {
                    return;
                }
                market.history_edges[index] = match page {
                    Some(page) if page.is_empty() => HistoryEdge::Exhausted,
                    Some(page) => {
                        market.market[index] =
                            market_data::prepend_older(&page, &market.market[index]);
                        HistoryEdge::Available
                    }
                    None => HistoryEdge::Failed,
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn receive(&mut self, update: market_data::Update, cx: &mut Context<Self>) {
        match update {
            market_data::Update::Snapshot {
                interval,
                bars,
                observed_at,
            } => {
                let index = interval.index();
                self.structure[index].update(&bars, None);
                self.receive_recent(interval, bars);
                self.candle_flashes[index] = None;
                self.live_clocks[index] = None;
                self.confirmed_zones.get_mut()[index] = None;
                if self.series_status[index] == Status::Loading {
                    self.series_status[index] = Status::Connecting;
                }
                self.series_time[index] = Some(
                    self.series_time[index]
                        .map_or(observed_at, |previous| previous.max(observed_at)),
                );
            }
            market_data::Update::Frame {
                series,
                bars,
                event_time,
            } => {
                let now = Instant::now();
                self.structure[series].update(
                    &bars,
                    (self.series_status[series] == Status::Live).then_some(now),
                );
                if self.series_status[series] == Status::Live
                    && let Some(time) =
                        live_candle::confirmed_close(self.market[series].last(), &bars)
                {
                    self.candle_flashes[series] = Some((time, now));
                }
                if self.live_clocks[series].is_none_or(|(time, _)| event_time > time) {
                    self.live_clocks[series] = Some((event_time, now));
                }
                self.receive_recent(Interval::ALL[series], bars);
                self.series_time[series] = Some(
                    self.series_time[series]
                        .map_or(event_time, |previous| previous.max(event_time)),
                );
                self.series_recovery[series].frame(self.series_status[series], now);
                self.series_status[series] = Status::Live;
            }
            market_data::Update::DailyOpen(time, open) => {
                if self.daily_open.is_some_and(|(last, _)| time <= last) {
                    return;
                }
                self.daily_open = Some((time, open));
            }
            market_data::Update::Quote(quote) => {
                if self
                    .quote
                    .is_some_and(|previous| previous.time > quote.time)
                {
                    return;
                }
                self.quote = Some(quote);
            }
            market_data::Update::Restricted => {
                self.series_status.fill(Status::Restricted);
                self.profile_cache.get_mut().clear();
                *self.confirmed_zones.get_mut() = Default::default();
                self.market = Default::default();
                self.history_edges = Default::default();
                self.trades = None;
                self.depth = None;
                self.trade_task = None;
                self.depth_task = None;
                self.book_task = None;
                self.book_live = false;
                self.book_quote = None;
                self.live_clocks.fill(None);
                self.candle_flashes.fill(None);
                self.structure
                    .iter_mut()
                    .for_each(live_structure::Series::clear);
                self.daily_open = None;
                self.quote = None;
                self.series_time.fill(None);
            }
            market_data::Update::Retrying(interval) => {
                if let Some(interval) = interval {
                    self.series_status[interval.index()] = Status::Resyncing;
                    self.structure[interval.index()].clear_alerts();
                } else {
                    self.series_status.fill(Status::Retrying);
                    self.structure
                        .iter_mut()
                        .for_each(live_structure::Series::clear_alerts);
                }
            }
        }
        cx.notify();
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum CatalogStatus {
    #[default]
    Loading,
    Ready,
    Restricted,
    Unavailable,
}

struct WatchedMarket {
    market: Entity<Market>,
    _observation: gpui::Subscription,
    status: [Status; Interval::ALL.len()],
}

type StructureNotice = (Instrument, Interval, LiveEvent, Instant);

struct Session {
    markets: HashMap<Instrument, WeakEntity<Market>>,
    perpetual_feeds: HashMap<Pair, WeakEntity<perpetual_feed::Feed>>,
    catalog_status: [CatalogStatus; MarketKind::ALL.len()],
    symbol_metadata: [market_data::SymbolCatalog; MarketKind::ALL.len()],
    metadata_tasks: [Option<Task<()>>; MarketKind::ALL.len()],
    preview_window: Option<gpui::WindowHandle<Terminal>>,
    sounds: alert_sound::Queue,
    alert_inbox: alert_inbox::Inbox,
    watched_markets: HashMap<Instrument, WatchedMarket>,
    watch_armed_since: HashMap<StructureWatch, Instant>,
    watched_notice: Option<StructureNotice>,

    preferences: Preferences,
    drawings: drawings::Store,
    drawings_write_failed: bool,
    settings_write_failed: bool,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    sound_preview: SoundPreview,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pending_sound_preview: Option<(Audio, u8)>,
}

impl Session {
    fn refresh_structure_watches(&mut self, cx: &mut Context<Self>) {
        let watches = &self.preferences.structure_watches;
        self.watch_armed_since
            .retain(|watch, _| watches.contains(watch));
        self.watched_markets
            .retain(|instrument, _| watches.iter().any(|watch| watch.instrument == *instrument));
        let now = Instant::now();
        for watch in watches.clone() {
            self.watch_armed_since.entry(watch).or_insert(now);
            let StructureWatch {
                instrument,
                interval,
            } = watch;
            if let Some(existing) = self.watched_markets.get(&instrument) {
                existing
                    .market
                    .read(cx)
                    .priority
                    .fetch_or(interval.priority_bit(), Ordering::Relaxed);
                continue;
            }
            let market = self.market(instrument, interval.priority_bit(), cx);
            let status = market.read(cx).series_status;
            let observation = cx.observe(&market, Self::watched_market_changed);
            self.watched_markets.insert(
                instrument,
                WatchedMarket {
                    market,
                    _observation: observation,
                    status,
                },
            );
        }
    }

    fn set_structure_watch(
        &mut self,
        watch: StructureWatch,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if self.preferences.structure_watches.contains(&watch) != enabled {
            self.change_preferences(cx, |prefs| prefs.set_structure_watch(watch, enabled));
        }
    }

    fn watched_market_changed(&mut self, entity: Entity<Market>, cx: &mut Context<Self>) {
        let market = entity.read(cx);
        let instrument = market.instrument;
        let Some(watched) = self.watched_markets.get_mut(&instrument) else {
            return;
        };
        let changed = watched.status != market.series_status;
        watched.status = market.series_status;
        let [trade, depth, quotes] = cx.global::<Registry>().auxiliary_demand(instrument);
        let stop_trade = !trade && market.trade_task.is_some();
        let stop_depth = !depth && market.depth_task.is_some();
        let stop_quotes = !quotes && market.book_task.is_some();

        let mut cues = Vec::new();
        let mut records = Vec::new();
        let mut latest = self.watched_notice;
        for &watch in &self.preferences.structure_watches {
            if watch.instrument != instrument {
                continue;
            }
            let Some(&armed) = self.watch_armed_since.get(&watch) else {
                continue;
            };
            let interval = watch.interval;
            for category in 0..EVENT_TYPES.len() {
                let mask = std::array::from_fn(|index| category == index);
                if let Some((event, at)) = market.structure_alert(interval, mask)
                    && at > armed
                    && at.elapsed() < Duration::from_millis(500)
                {
                    let effect = live_structure::effect(event.kind);
                    if effect != 0 {
                        records.push(alert_inbox::Notice {
                            instrument,
                            interval,
                            event,
                            observed: at,
                        });
                        if latest.is_none_or(|(_, _, _, previous)| at > previous) {
                            latest = Some((instrument, interval, event, at));
                        }
                    }
                    cues.push(alert_sound::Cue {
                        class: alert_sound::Class::Structure(category),
                        sample: effect,
                        observed: at,
                        event_id: None,
                    });
                }
            }
        }
        if stop_trade || stop_depth || stop_quotes {
            entity.update(cx, |market, _| {
                if stop_trade {
                    market.trade_task = None;
                    market.trades = None;
                    market.trade_state = TradeState::Connecting;
                    market.profile_cache.get_mut().clear();
                }
                if stop_depth {
                    market.depth_task = None;
                    market.depth = None;
                    market.depth_state = depth_chart::State::Syncing;
                }
                if stop_quotes {
                    market.book_task = None;
                    market.book_quote = None;
                    market.book_live = false;
                }
            });
        }
        for cue in cues {
            self.queue_sound(instrument, cue, cx);
        }
        let added = self.record_alerts(records);
        if latest.map(|notice| notice.3) != self.watched_notice.map(|notice| notice.3) {
            self.watched_notice = latest;
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let _ = weak.update(cx, |_, cx| cx.notify());
            })
            .detach();
            cx.notify();
        } else if changed || added {
            cx.notify();
        }
    }

    fn record_alerts(&mut self, notices: Vec<alert_inbox::Notice>) -> bool {
        let mut changed = false;
        for notice in notices {
            changed |= self.alert_inbox.record(notice);
        }
        changed
    }

    fn perpetual_feed(
        &mut self,
        pair: Pair,
        cx: &mut Context<Self>,
    ) -> Entity<perpetual_feed::Feed> {
        self.start_metadata(MarketKind::Perpetual, cx);
        self.perpetual_feeds
            .retain(|_, feed| feed.upgrade().is_some());
        if let Some(feed) = self
            .perpetual_feeds
            .get(&pair)
            .and_then(WeakEntity::upgrade)
        {
            return feed;
        }
        let feed = cx.new(|cx| perpetual_feed::Feed::new(pair, cx));
        self.perpetual_feeds.insert(pair, feed.downgrade());
        feed
    }

    fn sound_enabled(&self, class: alert_sound::Class) -> bool {
        use alert_sound::Class;
        self.preferences.audio != Audio::Muted
            && self.preferences.volume > 0
            && match class {
                Class::Structure(index) => self.preferences.structure_sound[index],
                Class::Trade => self.preferences.trade_sound,
                Class::Liquidation => self.preferences.liquidation_sound,
                Class::Flow => self.preferences.flow_signal_sound,
            }
    }

    fn queue_sound(
        &mut self,
        instrument: Instrument,
        cue: alert_sound::Cue,
        cx: &mut Context<Self>,
    ) {
        if !self.sound_enabled(cue.class) {
            return;
        }
        let Some(delay) = self.sounds.push(instrument, cue, Instant::now()) else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(delay).await;
            let _ = weak.update(cx, |session, _| {
                let now = Instant::now();
                if let Some(cue) = session.sounds.take(now)
                    && session.sound_enabled(cue.class)
                {
                    session.sounds.played(now);
                    session
                        .preferences
                        .audio
                        .play(cue.sample, session.preferences.volume);
                }
            });
        })
        .detach();
    }

    fn symbol_metadata(&self, instrument: Instrument) -> Option<market_data::SymbolMetadata> {
        self.symbol_metadata[instrument.kind as usize]
            .get(&instrument.pair)
            .copied()
    }

    fn start_metadata(&mut self, kind: MarketKind, cx: &mut Context<Self>) {
        let index = kind as usize;
        if self.metadata_tasks[index].is_some() {
            return;
        }
        let feed = market_data::subscribe_symbol_metadata(kind);
        self.metadata_tasks[index] = Some(cx.spawn(async move |weak, cx| {
            while let Ok(update) = feed.recv().await {
                if weak
                    .update(cx, |session, cx| {
                        session.catalog_status[index] = match update {
                            market_data::CatalogUpdate::Ready(catalog) => {
                                session.symbol_metadata[index] = catalog;
                                CatalogStatus::Ready
                            }
                            market_data::CatalogUpdate::Restricted => CatalogStatus::Restricted,
                            market_data::CatalogUpdate::Unavailable => CatalogStatus::Unavailable,
                        };
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = weak.update(cx, |session, _| session.metadata_tasks[index] = None);
        }));
    }

    fn market(
        &mut self,
        instrument: Instrument,
        priority: u8,
        cx: &mut Context<Self>,
    ) -> Entity<Market> {
        self.start_metadata(instrument.kind, cx);
        if let Some(market) = self.markets.get(&instrument).and_then(WeakEntity::upgrade) {
            return market;
        }
        let presets =
            Interval::ALL.map(|interval| self.preferences.structure_preset(instrument, interval));
        let market = cx.new(|cx| Market::new(instrument, priority, presets, cx));
        self.markets.insert(instrument, market.downgrade());
        market
    }

    fn change_preferences(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Preferences),
    ) {
        let previous = self.preferences.clone();
        change(&mut self.preferences);
        if previous.structure_watches != self.preferences.structure_watches {
            self.refresh_structure_watches(cx);
        }
        if previous.theme != self.preferences.theme {
            self.preferences.theme.install();
        }
        if previous.language != self.preferences.language {
            self.preferences.language.install();
        }
        if previous.display_zone != self.preferences.display_zone {
            self.preferences.display_zone.install();
        }
        if previous.direction_palette != self.preferences.direction_palette {
            self.preferences.direction_palette.install();
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if self.sound_preview != SoundPreview::Playing
            && (previous.audio != self.preferences.audio
                || previous.volume != self.preferences.volume)
        {
            self.sound_preview = SoundPreview::Idle;
        }
        self.settings_write_failed = self.preferences.save().is_err();
        cx.notify();
    }

    fn set_structure_preset(
        &mut self,
        instrument: Instrument,
        interval: Interval,
        preset: Sensitivity,
        cx: &mut Context<Self>,
    ) {
        if preset == self.preferences.structure_preset(instrument, interval) {
            return;
        }
        if let Some(market) = self.markets.get(&instrument).and_then(WeakEntity::upgrade) {
            market.update(cx, |market, cx| {
                market.set_structure_preset(interval, preset, cx)
            });
        }
        self.change_preferences(cx, |preferences| {
            preferences.set_structure_preset(instrument, interval, preset)
        });
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn preview_sound(&mut self, cx: &mut Context<Self>) {
        let (audio, volume) = (self.preferences.audio, self.preferences.volume);
        if audio == Audio::Muted || volume == 0 {
            return;
        }
        if self.sound_preview == SoundPreview::Playing {
            self.pending_sound_preview = Some((audio, volume));
            return;
        }
        self.sound_preview = SoundPreview::Playing;
        let Some(duration) = audio.playback(1, volume) else {
            self.sound_preview = SoundPreview::Failed;
            cx.notify();
            return;
        };
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(duration).await;
            let _ = weak.update(cx, |session, cx| {
                let current = (session.preferences.audio, session.preferences.volume);
                session.sound_preview = if current == (audio, volume) {
                    SoundPreview::Played
                } else {
                    SoundPreview::Idle
                };
                if session.pending_sound_preview.take() == Some(current)
                    && current != (audio, volume)
                {
                    session.preview_sound(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Panels,
    Layout,
    Settings(GlobalPage),
    Pane(Pane),
    Chart(Pane, ChartMenu),
    ChartType(Pane),
    Period(Pane),
    Pair(Option<Pane>),
    Basis,
    Flow,
    Depth,
    Events,
    Perpetual,
    Drawings(Pane),
    Analysis(Pane),
    AlertInbox,
}

#[derive(Clone, Copy)]
enum QuickChoice {
    Basis(ChangeBasis),
    Layout(Preset),
    TogglePane(Pane),
    DefaultLayout,
    Period(Pane, Interval),
    ChartType(Pane, ChartType),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GlobalPage {
    General,
    Appearance,
    Time,
    Motion,
    Sound,
    Alerts,
    About,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChartMenu {
    Style,
    Studies,
    AnchoredVwap,
}

type ChartSwitch = (&'static str, bool, fn(&mut ChartSettings));

#[derive(Clone, Copy)]
enum Drag {
    Pane {
        pane: Pane,
        start: Point<Pixels>,
    },
    Columns {
        offset: f32,
    },
    Chart {
        pane: Pane,
        start: Pixels,
        anchor: PanAnchor,
        spacing: f32,
    },
    Rows {
        column: usize,
        row: usize,
        start: f32,
        height: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct TermWorkspaceSettings {
    charts: [ChartSettings; 2],
    pair: Pair,
    market_kind: MarketKind,
    #[serde(deserialize_with = "dock::pane_array")]
    pane_market_kinds: [MarketKind; Pane::ALL.len()],
    #[serde(deserialize_with = "dock::pane_array")]
    pane_pairs: [Option<Pair>; Pane::ALL.len()],
    change_basis: ChangeBasis,
    flow: FlowSettings,
    depth: DepthSettings,
    perpetual: perpetual_panel::Settings,
    event_interval: Interval,
    #[serde(deserialize_with = "live_structure::deserialize_filters")]
    event_kinds: EventFilter,
    pattern_interval: Interval,
    pattern_kinds: candle_patterns::Filter,
    pattern_rules: candle_patterns::Rules,
    signal_interval: Interval,
    signal_kinds: [bool; 2],
    signal_unit: DeltaUnit,
    absorption_rules: flow_signals::AbsorptionRules,
}

impl Default for TermWorkspaceSettings {
    fn default() -> Self {
        Self {
            charts: default_charts(),
            pair: Pair::default(),
            market_kind: MarketKind::default(),
            pane_market_kinds: [MarketKind::Spot; Pane::ALL.len()],
            pane_pairs: [None; Pane::ALL.len()],
            change_basis: ChangeBasis::default(),
            flow: FlowSettings::default(),
            depth: DepthSettings::default(),
            perpetual: Default::default(),
            event_interval: Interval::M5,
            event_kinds: ALL_EVENTS,
            pattern_interval: Interval::M5,
            pattern_kinds: candle_patterns::ALL,
            pattern_rules: Default::default(),
            signal_interval: Interval::M1,
            signal_kinds: [true; 2],
            signal_unit: DeltaUnit::Base,
            absorption_rules: Default::default(),
        }
    }
}

impl TermWorkspaceSettings {
    fn period_for(self, pane: Pane) -> Interval {
        match pane {
            Pane::Events => self.event_interval,
            Pane::Patterns => self.pattern_interval,
            Pane::Signals if flow_signals::PERIODS.contains(&self.signal_interval) => {
                self.signal_interval
            }
            Pane::Signals => flow_signals::PERIODS[0],
            _ => self.charts[usize::from(pane == Pane::Trend)].interval,
        }
    }

    fn instrument(self) -> Instrument {
        Instrument {
            kind: self.market_kind,
            pair: self.pair,
        }
    }

    fn override_for(self, pane: Pane) -> Option<Instrument> {
        let index = pane as usize;
        self.pane_pairs[index].map(|pair| Instrument {
            kind: self.pane_market_kinds[index],
            pair,
        })
    }

    fn instrument_for(self, pane: Pane) -> Instrument {
        let mut instrument = self.override_for(pane).unwrap_or_else(|| self.instrument());
        if pane == Pane::Perpetual {
            instrument.kind = MarketKind::Perpetual;
        }
        instrument
    }

    fn normalize(&mut self) {
        self.pattern_rules.normalize();
        self.absorption_rules.normalize();
        self.perpetual.liquidation_filter.normalize();
        for chart in &mut self.charts {
            chart.normalize_indicators();
            chart.bars = chart.bars.filter(|value| *value > 0);
            chart.market_range = chart.market_range.filter(|range| {
                range.min > 0.
                    && range.max > range.min
                    && range.min.is_finite()
                    && range.max.is_finite()
            });
        }
        if ![10, 25, 50, 100, 200].contains(&self.flow.bucket) {
            self.flow.bucket = FlowSettings::default().bucket;
        }
        let flow_default = FlowSettings::default();
        if !FlowSettings::INTERVALS.contains(&self.flow.interval) {
            self.flow.interval = flow_default.interval;
        }
        if !FlowSettings::BUBBLE_SECONDS.contains(&self.flow.bubble_seconds) {
            self.flow.bubble_seconds = flow_default.bubble_seconds;
        }
        self.flow.bubble_notional = self
            .flow
            .bubble_notional
            .filter(|value| FlowSettings::NOTIONAL.contains(value));
        self.flow.profile_bucket = self
            .flow
            .profile_bucket
            .filter(|value| [10, 25, 50, 100, 200].contains(value));
        if !FlowSettings::VALUE_AREAS.contains(&self.flow.profile_value_area) {
            self.flow.profile_value_area = flow_default.profile_value_area;
        }
        if !FlowSettings::IMBALANCE_RATIOS.contains(&self.flow.imbalance_ratio) {
            self.flow.imbalance_ratio = flow_default.imbalance_ratio;
        }
        if !FlowSettings::NOTIONAL.contains(&self.flow.imbalance_notional) {
            self.flow.imbalance_notional = flow_default.imbalance_notional;
        }
        if ![0.01, 0.05, 0.1, 0.5].contains(&self.flow.bubble_min) {
            self.flow.bubble_min = FlowSettings::default().bubble_min;
        }
        if ![8, 16, 24].contains(&self.depth.ladder_rows) {
            self.depth.ladder_rows = DepthSettings::default().ladder_rows;
        }
        if ![1, 2, 4].contains(&self.depth.heat_multiplier) {
            self.depth.heat_multiplier = 1;
        }
        if ![30, 60, 90].contains(&self.depth.heat_seconds) {
            self.depth.heat_seconds = DepthSettings::default().heat_seconds;
        }
    }
}

const PAIR_PAGE_SIZE: usize = 8;

#[derive(Clone, Default)]
struct PairSearch {
    text: String,
    caret: usize,
    anchor: usize,
    marked: Option<std::ops::Range<usize>>,
}

impl PairSearch {
    fn selection(&self) -> std::ops::Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn move_to(&mut self, index: usize, extend: bool) {
        self.caret = index.min(self.text.len());
        while !self.text.is_char_boundary(self.caret) {
            self.caret -= 1;
        }
        if !extend {
            self.anchor = self.caret;
        }
    }

    fn utf16_offset(&self, byte: usize) -> usize {
        self.text[..byte].encode_utf16().count()
    }

    fn byte_range(&self, range: std::ops::Range<usize>) -> std::ops::Range<usize> {
        let byte_at = |offset| {
            let mut consumed = 0;
            for (byte, ch) in self.text.char_indices() {
                if consumed >= offset {
                    return byte;
                }
                consumed += ch.len_utf16();
            }
            self.text.len()
        };
        byte_at(range.start)..byte_at(range.end)
    }

    fn previous_char(&self) -> usize {
        self.text[..self.caret]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next_char(&self) -> usize {
        self.caret
            + self.text[self.caret..]
                .chars()
                .next()
                .map_or(0, char::len_utf8)
    }

    fn replace(&mut self, input: &str) {
        let selection = self.selection();
        let limit = 24 - (self.text.chars().count() - self.text[selection.clone()].chars().count());
        let inserted: String = input
            .chars()
            .filter(|ch| ch.is_alphanumeric() || *ch == '/')
            .take(limit)
            .map(|ch| ch.to_ascii_uppercase())
            .collect();
        if !input.is_empty() && inserted.is_empty() {
            return;
        }
        let caret = selection.start + inserted.len();
        self.text.replace_range(selection, &inserted);
        self.move_to(caret, false);
    }
}

struct Terminal {
    displayed_language: Language,
    session: Entity<Session>,
    markets: HashMap<Instrument, (Entity<Market>, Subscription)>,
    perpetual: Option<(Entity<perpetual_feed::Feed>, Subscription)>,
    liquidation_inspector: liquidation_chart::Inspector,
    profile: volume_profile::Tracker,
    heatmap: depth_chart::HeatmapView,
    pair_search: PairSearch,
    pair_search_focus: FocusHandle,
    pair_cursor: Option<Pair>,
    pair_page: usize,
    pair_search_bounds: Rc<Cell<Bounds<Pixels>>>,
    pair_composition_committed: bool,
    pair_menu_kind: MarketKind,
    dock: Dock,
    settings: TermWorkspaceSettings,
    chart_views: [ChartView; 2],
    evidence_views: [Option<EvidenceView>; 2],
    chart_analysis: [RefCell<ChartAnalysisCache>; 2],
    vwap_picker: Option<(Pane, Instrument, Interval)>,
    drawing_draft: Option<(Pane, Instrument, Interval, drawings::Draft)>,
    analysis_pin: Option<analysis_panels::Pin>,
    flow_signals: RefCell<flow_signals::Cache>,
    flow_watch: flow_signals::Watch,
    recent_notice: Option<StructureNotice>,
    notice_seek: Option<NoticeSeek>,
    scroll_pan: [f32; 2],
    performance: Option<Performance>,
    focus: FocusHandle,
    selected: Option<usize>,
    preview: Option<Preview>,
    live_selected: Option<LiveEvent>,
    event_scroll: ScrollHandle,
    menu: Option<Menu>,
    _candle_clock: Option<Task<()>>,
    menu_cursor: Option<usize>,
    menu_return_focus: Option<FocusHandle>,
    menu_scroll: ScrollHandle,
    menu_anchor: Bounds<Pixels>,
    drag: Option<Drag>,
    drop_target: Option<Slot>,
}

#[derive(Clone, Copy)]
struct NoticeSeek {
    pin: analysis_panels::Pin,
    requested_before: Option<u64>,
    failed: bool,
}

fn main() {
    Application::new().run(|cx: &mut App| {
        #[cfg(target_os = "macos")]
        alert_sound::preload();
        let preferences = Preferences::load();
        preferences.language.install();
        preferences.theme.install();
        preferences.display_zone.install();
        preferences.direction_palette.install();
        Registry::install(cx);
        let session = cx.new(|_| Session {
            markets: HashMap::new(),
            perpetual_feeds: HashMap::new(),
            catalog_status: Default::default(),
            symbol_metadata: Default::default(),
            metadata_tasks: Default::default(),
            preview_window: None,
            sounds: Default::default(),
            alert_inbox: Default::default(),
            watched_markets: Default::default(),
            watch_armed_since: Default::default(),
            watched_notice: None,

            preferences: preferences.clone(),
            drawings: drawings::Store::load(),
            drawings_write_failed: false,
            settings_write_failed: false,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            sound_preview: SoundPreview::Idle,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            pending_sound_preview: None,
        });
        session.update(cx, Session::refresh_structure_watches);
        let mut opened = false;
        for workspace in Workspace::load() {
            match open_terminal(cx, session.clone(), workspace, opened) {
                Ok(()) => opened = true,
                Err(error) => eprintln!("could not reopen a workspace: {error:#}"),
            }
        }
        if !opened {
            open_terminal(cx, session, workspaces::fresh(preferences), false)
                .expect("open TrendChord");
        }
        cx.activate(true);
    });
}

fn open_terminal(
    cx: &mut App,
    session: Entity<Session>,
    workspace: Workspace,
    secondary: bool,
) -> gpui::Result<()> {
    open_workspace_window(cx, session, Some((workspace, secondary)))?;
    Ok(())
}

fn open_workspace_window(
    cx: &mut App,
    session: Entity<Session>,
    live: Option<(Workspace, bool)>,
) -> gpui::Result<gpui::WindowHandle<Terminal>> {
    let is_preview = live.is_none();
    let (bounds, display_id) = live.as_ref().map_or_else(
        || (Bounds::centered(None, size(px(1160.), px(730.)), cx), None),
        |(workspace, secondary)| workspace.starting_bounds(cx, *secondary),
    );
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id,
            titlebar: Some(TitlebarOptions {
                title: Some(product_title().into()),
                ..Default::default()
            }),
            window_min_size: Some(if is_preview {
                size(px(710.), px(520.))
            } else {
                size(px(535.), px(420.))
            }),
            ..Default::default()
        },
        move |window, cx| {
            let workspace = if let Some((workspace, _)) = live {
                window.on_window_should_close(cx, |window, cx| {
                    if let Some(Some(terminal)) = window.root::<Terminal>() {
                        let snapshot = terminal.read(cx).workspace_snapshot(window, cx);
                        Registry::record(cx, window.window_handle().window_id(), snapshot);
                    }
                    true
                });
                Registry::record(cx, window.window_handle().window_id(), workspace.clone());
                workspace
            } else {
                Workspace::new(Dock::default(), TermWorkspaceSettings::default())
            };
            cx.new(|cx| {
                cx.observe(&session, |_, _, cx| cx.notify()).detach();
                if is_preview {
                    cx.observe_window_bounds(window, |this: &mut Terminal, _, cx| {
                        this.close_preview_menu(cx);
                    })
                    .detach();
                }
                let candle_clock = (!is_preview).then(|| {
                    cx.spawn(async |weak: WeakEntity<Terminal>, cx| {
                        loop {
                            cx.background_executor().timer(Duration::from_secs(1)).await;
                            if weak
                                .update(cx, |this, cx| {
                                    let candle_open =
                                        this.live_price_charts(cx).any(|(market, interval)| {
                                            let index = interval.index();
                                            market.series_status[index] == Status::Live
                                                && market.market[index]
                                                    .last()
                                                    .is_some_and(|bar| !bar.closed)
                                        });
                                    let delta_live = this.settings.flow.view == FlowView::Delta
                                        && this.dock.contains(Pane::Flow)
                                        && this.preview.is_none()
                                        && this
                                            .markets
                                            .get(&this.settings.instrument_for(Pane::Flow))
                                            .is_some_and(|(market, _)| {
                                                market.read(cx).trade_state == TradeState::Live
                                            });
                                    if candle_open || delta_live {
                                        cx.notify();
                                    }
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                });
                let focus = cx.focus_handle();
                focus.focus(window);
                Terminal {
                    displayed_language: session.read(cx).preferences.language,
                    session,
                    markets: HashMap::new(),
                    pair_search: PairSearch::default(),
                    pair_search_focus: cx.focus_handle(),
                    pair_cursor: None,
                    pair_page: 0,
                    pair_search_bounds: Default::default(),
                    pair_composition_committed: false,
                    pair_menu_kind: MarketKind::Spot,
                    dock: workspace.dock,
                    settings: workspace.settings,
                    chart_views: Default::default(),
                    evidence_views: Default::default(),
                    chart_analysis: Default::default(),
                    perpetual: None,
                    liquidation_inspector: Default::default(),
                    profile: Default::default(),
                    heatmap: Default::default(),
                    vwap_picker: None,
                    drawing_draft: None,
                    analysis_pin: None,
                    flow_signals: Default::default(),
                    flow_watch: Default::default(),
                    recent_notice: None,
                    notice_seek: None,
                    scroll_pan: [0.; 2],
                    performance: None,
                    focus,
                    selected: None,
                    preview: is_preview.then(Preview::new),
                    live_selected: None,
                    event_scroll: ScrollHandle::new(),
                    menu: None,
                    _candle_clock: candle_clock,
                    menu_cursor: None,
                    menu_return_focus: None,
                    menu_scroll: ScrollHandle::new(),
                    menu_anchor: Bounds::default(),
                    drag: None,
                    drop_target: None,
                }
            })
        },
    )
}

fn command(id: &'static str, label: &'static str) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .px_3()
        .h(px(27.))
        .flex()
        .items_center()
        .border_l(px(1.))
        .border_color(rgb(EDGE))
        .text_size(px(12.))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(|style| style.bg(rgb(0x202a3e)))
        .when(!label.is_empty(), |button| button.child(label))
}

struct ToolHint(&'static str);

struct DataHint(gpui::SharedString);

impl Render for DataHint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        hint(self.0.clone())
    }
}

impl Render for ToolHint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        hint(self.0)
    }
}

fn hint(label: impl Into<gpui::SharedString>) -> Div {
    div()
        .px_2()
        .py_1()
        .text_size(px(11.))
        .bg(rgb(0x202a3e))
        .text_color(rgb(TEXT))
        .border(px(1.))
        .border_color(rgb(EDGE))
        .child(label.into())
}

fn command_icon(id: &'static str, label: &'static str, glyph: Icon) -> gpui::Stateful<Div> {
    command(id, "")
        .gap_1()
        .child(icon(glyph, MUTED, 14.))
        .when(!label.is_empty(), |button| button.child(label))
}

fn menu_trigger(
    control: gpui::Stateful<Div>,
    menu: Menu,
    cx: &mut Context<Terminal>,
) -> gpui::Stateful<Div> {
    let bounds = Rc::new(Cell::new(Bounds::default()));
    let measured = bounds.clone();
    let keyboard_bounds = bounds.clone();
    control
        .relative()
        .tab_index(0)
        .focus(|style| style.bg(rgb(theme::HOVER)).text_color(rgb(ICE)))
        .child(
            canvas(move |bounds, _, _| measured.set(bounds), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
        .on_click(
            cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                if event.mouse_position().is_some() {
                    this.menu_anchor = bounds.get();
                    this.toggle_menu(menu, window, cx);
                }
            }),
        )
        .on_key_up(
            cx.listener(move |this, event: &gpui::KeyUpEvent, window, cx| {
                let key = &event.keystroke;
                let modifiers = key.modifiers;
                if !modifiers.control
                    && !modifiers.alt
                    && !modifiers.platform
                    && !modifiers.shift
                    && matches!(key.key.as_str(), "enter" | "space")
                {
                    this.menu_anchor = keyboard_bounds.get();
                    this.toggle_menu(menu, window, cx);
                    cx.stop_propagation();
                    window.prevent_default();
                }
            }),
        )
}

fn scroll_indicator(handle: ScrollHandle) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let length = f32::from(bounds.size.height);
            let overflow = f32::from(handle.max_offset().height);
            if length <= 0. || overflow <= 0. {
                return;
            }
            let visible = f32::from(handle.bounds().size.height);
            let thumb = (length * visible / (visible + overflow)).clamp(12_f32.min(length), length);
            let progress = (-f32::from(handle.offset().y) / overflow).clamp(0., 1.);
            let width = f32::from(bounds.size.width);
            rect(window, bounds.origin, width, length, rgb(EDGE));
            rect(
                window,
                bounds.origin + point(px(0.), px((length - thumb) * progress)),
                width,
                thumb,
                rgb(MUTED),
            );
        },
    )
    .absolute()
    .top(px(4.))
    .bottom(px(4.))
    .right(px(2.))
    .w(px(3.))
}

fn settings_tab(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    active: bool,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex_1()
        .h(px(34.))
        .flex()
        .items_center()
        .justify_center()
        .border_b(px(2.))
        .border_color(rgb(if active { ICE } else { PANEL }))
        .text_color(rgb(if active { ICE } else { MUTED }))
        .when(active, |tab| tab.bg(rgb(theme::SELECTED)))
        .hover(|tab| tab.bg(rgb(theme::HOVER)).text_color(rgb(TEXT)))
        .cursor_pointer()
        .child(label.into())
}

fn pane_view_control(
    id: &'static str,
    label: &'static str,
    glyph: Icon,
    menu: Menu,
    cx: &mut Context<Terminal>,
) -> gpui::Stateful<Div> {
    menu_trigger(
        div()
            .id(id)
            .flex_shrink_0()
            .h(px(23.))
            .px_2()
            .gap_1()
            .flex()
            .items_center()
            .cursor_pointer()
            .bg(rgb(theme::SELECTED))
            .text_color(rgb(ICE))
            .text_size(px(11.))
            .hover(|style| style.bg(rgb(theme::HOVER)))
            .child(icon(glyph, ICE, 14.))
            .child(label)
            .child(icon(Icon::Chevron, ICE, 9.)),
        menu,
        cx,
    )
}

fn status_label(glyph: Icon, color: u32, label: impl Into<gpui::SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .text_color(rgb(color))
        .child(icon(glyph, color, 13.))
        .child(div().truncate().child(label.into()))
}

fn time_step(
    step: i16,
    label: &'static str,
    zone: DisplayZone,
    cx: &mut Context<Terminal>,
) -> gpui::Stateful<Div> {
    let next = zone.adjusted(step);
    div()
        .id(("zone-step", (step + 60) as usize))
        .px_2()
        .py_1()
        .border(px(1.))
        .border_color(rgb(EDGE))
        .text_color(rgb(if next == zone { MUTED } else { TEXT }))
        .when(next != zone, |button| {
            button
                .cursor_pointer()
                .hover(|style| style.bg(rgb(0x26364d)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.session.update(cx, |session, cx| {
                        session.change_preferences(cx, |prefs| prefs.display_zone = next)
                    });
                }))
        })
        .child(label)
}

fn menu_row(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    active: bool,
) -> gpui::Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .min_h(px(27.))
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .when(active, |row| row.bg(rgb(theme::SELECTED)))
        .hover(|style| style.bg(rgb(theme::HOVER)))
        .child(
            div()
                .w(px(13.))
                .flex_shrink_0()
                .text_color(rgb(ICE))
                .child(if active { "✓" } else { "" }),
        )
        .when(!label.is_empty(), |row| {
            row.child(div().min_w(px(0.)).py_1().whitespace_normal().child(label))
        })
}

impl Terminal {
    fn market_changed(&mut self, market: Entity<Market>, cx: &mut Context<Self>) {
        if self.preview.is_some() {
            return;
        }
        let session = self.session.read(cx);
        let prefs = &session.preferences;
        let market = market.read(cx);
        if self.settings.instrument_for(Pane::Events) == market.instrument
            && self.live_selected.is_some_and(|event| {
                event.key.preset != market.structure_preset(self.settings.event_interval)
            })
        {
            self.live_selected = None;
            self.event_scroll.set_offset(Point::default());
            self.release_event_pins();
        }
        if let Some(pin) = self.analysis_pin.filter(|pin| {
            pin.instrument == market.instrument
                && pin
                    .sensitivity
                    .is_some_and(|preset| preset != market.structure_preset(pin.interval))
        }) {
            self.clear_analysis_pin(pin.source);
        }
        if self.settings.instrument_for(Pane::Flow) == market.instrument
            && market.trade_state != TradeState::Live
        {
            self.profile.pause();
        }
        let hit = if prefs.trade_sound
            && prefs.audio != Audio::Muted
            && prefs.volume > 0
            && self.dock.contains(Pane::Flow)
            && self.settings.flow.view != FlowView::Profile
            && self.settings.instrument_for(Pane::Flow) == market.instrument
            && market.trade_state == TradeState::Live
        {
            let now = Instant::now();
            market.trades.as_ref().and_then(|tape| {
                tape.impacts(0., now)
                    .find(|(hit, _)| self.settings.flow.accepts_impact(hit.print))
                    .map(|(hit, _)| hit)
                    .filter(|hit| now.duration_since(hit.started) < Duration::from_millis(420))
            })
        } else {
            None
        };
        let instrument = market.instrument;
        let mut cues = Vec::new();
        let mut records = Vec::new();
        let mut visited = [false; Interval::ALL.len()];
        let mut notice_changed = false;
        for pane in [Pane::Chart, Pane::Trend, Pane::Events] {
            if !self.dock.contains(pane) || self.settings.instrument_for(pane) != instrument {
                continue;
            }
            let interval = self.settings.period_for(pane);
            if std::mem::replace(&mut visited[interval.index()], true) {
                continue;
            }
            for (category, enabled) in prefs.structure_sound.into_iter().enumerate() {
                let mask = std::array::from_fn(|index| category == index);
                if let Some((event, observed)) = market.structure_alert(interval, mask)
                    && observed.elapsed() < Duration::from_millis(500)
                {
                    let effect = live_structure::effect(event.kind);
                    if effect != 0 {
                        records.push(alert_inbox::Notice {
                            instrument,
                            interval,
                            event,
                            observed,
                        });
                        if self.recent_notice.is_none_or(|(_, _, _, at)| observed > at) {
                            self.recent_notice = Some((instrument, interval, event, observed));
                            notice_changed = true;
                        }
                    }
                    if enabled {
                        cues.push(alert_sound::Cue {
                            class: alert_sound::Class::Structure(category),
                            sample: effect,
                            observed,
                            event_id: None,
                        });
                    }
                }
            }
        }
        if notice_changed {
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let _ = weak.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        if let Some(hit) = hit {
            cues.push(alert_sound::Cue {
                class: alert_sound::Class::Trade,
                sample: if hit.print.side == price_action::order_flow::Aggressor::Buy {
                    1
                } else {
                    3
                },
                observed: hit.started,
                event_id: None,
            });
        }
        if self.dock.contains(Pane::Signals)
            && self.settings.instrument_for(Pane::Signals) == instrument
        {
            let period = self.settings.period_for(Pane::Signals);
            let index = period.index();
            let key = flow_signals::WatchKey {
                instrument,
                period,
                unit: self.settings.signal_unit,
                sensitivity: market.structure_preset(period),
                rules: self.settings.absorption_rules,
                enabled: self.settings.signal_kinds,
            };
            let live_tape = market.trades.as_deref().filter(|_| {
                market.trade_state == TradeState::Live
                    && market.series_status[index] == Status::Live
            });
            let now = Instant::now();
            if let Some(bar) =
                self.flow_watch
                    .should_evaluate(key, market.candle_flashes[index], live_tape, now)
                && let Some(tape) = live_tape
            {
                let signals = self.flow_signals.borrow_mut().signals(
                    instrument,
                    &market.market[index],
                    tape,
                    period,
                    key.unit,
                    key.sensitivity,
                    key.rules,
                );
                if let Some(&signal) = signals.iter().find(|signal| {
                    let category = usize::from(matches!(
                        signal.evidence,
                        flow_signals::Evidence::Absorption { .. }
                    ));
                    signal.time == bar && key.enabled[category]
                }) {
                    self.flow_watch.pulse = Some((signal, now));
                    cues.push(alert_sound::Cue {
                        class: alert_sound::Class::Flow,
                        sample: if signal.kind.upward() { 1 } else { 3 },
                        observed: now,
                        event_id: Some(bar ^ period.index() as u64),
                    });
                }
            }
        }
        if !cues.is_empty() || !records.is_empty() {
            self.session.update(cx, |session, cx| {
                for cue in cues {
                    session.queue_sound(instrument, cue, cx);
                }
                if session.record_alerts(records) {
                    cx.notify();
                }
            });
        }
        if self
            .notice_seek
            .is_some_and(|seek| seek.pin.instrument == instrument)
        {
            self.advance_notice_seek(cx);
        }
        cx.notify();
    }

    fn chart_structure_alert(&self, market: &Market) -> Option<(LiveEvent, Instant)> {
        self.chart_structure_visible(market)
            .then(|| market.structure_alert(self.settings.charts[0].interval, ALL_EVENTS))
            .flatten()
    }

    fn chart_structure_visible(&self, market: &Market) -> bool {
        self.dock.contains(Pane::Chart)
            && self.settings.instrument_for(Pane::Chart) == market.instrument
            && self.chart_views[0].end.is_none()
            && self.settings.charts[0].events
    }

    fn workbench_effects(&self, market: &Market, motion: Motion) -> WorkbenchEffects {
        let chart = self.settings.charts[0];
        let bars = &market.market[chart.interval.index()];
        let chart_cues = if motion.enabled() && self.chart_structure_visible(market) {
            market.structure_visual(chart.interval, ALL_EVENTS)
        } else {
            [None; 3]
        };
        let primary = chart_cues[0]
            .and_then(|(event, _)| ChartMarker::from_live(event, bars, chart.interval))
            .filter(|marker| {
                let visible = self.chart_views[0].visible(bars, chart.bars);
                (visible.first..=visible.last).contains(&marker.bar)
                    && (chart.auto_scale
                        || chart
                            .market_range
                            .is_none_or(|range| (range.min..=range.max).contains(&marker.price)))
            })
            .map(|marker| structure_fx::Effect::structure(marker.effect));
        WorkbenchEffects {
            motion,
            supporting: structure_fx::supporting_motion(motion, primary),
            chart_cues,
        }
    }

    fn event_feedback(&self, market: &Market) -> Option<(EventKey, f32)> {
        if self.settings.instrument_for(Pane::Events) != market.instrument
            || self.live_selected.is_some()
            || self.event_scroll.offset().y < px(-1.)
        {
            return None;
        }
        let (event, started) =
            market.structure_visual(self.settings.event_interval, self.settings.event_kinds)[0]?;
        let phase = feedback_phase(started);
        (phase < 1.).then_some((event.key, phase))
    }

    fn live_price_charts<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = (&'a Market, Interval)> {
        [Pane::Chart, Pane::Trend]
            .into_iter()
            .filter_map(move |pane| {
                let index = usize::from(pane == Pane::Trend);
                let chart = self.settings.charts[index];
                if self.preview.is_some()
                    || !self.dock.contains(pane)
                    || !chart.live_candle
                    || self.chart_views[index].end.is_some()
                {
                    return None;
                }
                let (market, _) = self.markets.get(&self.settings.instrument_for(pane))?;
                Some((market.read(cx), chart.interval))
            })
    }

    fn refresh_markets(&mut self, cx: &mut Context<Self>) {
        if self.preview.is_some() {
            return;
        }
        if !self.dock.contains(Pane::Signals) {
            self.flow_watch = Default::default();
        }
        self.notice_seek = self.notice_seek.filter(|seek| {
            [Pane::Chart, Pane::Trend].into_iter().any(|pane| {
                self.dock.contains(pane)
                    && self.settings.instrument_for(pane) == seek.pin.instrument
                    && self.settings.period_for(pane) == seek.pin.interval
            })
        });
        if self.dock.contains(Pane::Perpetual) {
            let pair = self.settings.instrument_for(Pane::Perpetual).pair;
            let session = self.session.read(cx);
            if session.catalog_status[MarketKind::Perpetual as usize] == CatalogStatus::Ready
                && !session
                    .symbol_metadata(Instrument {
                        kind: MarketKind::Perpetual,
                        pair,
                    })
                    .is_some_and(|metadata| metadata.trading)
            {
                self.perpetual = None;
            } else if self
                .perpetual
                .as_ref()
                .is_none_or(|(feed, _)| feed.read(cx).pair != pair)
            {
                let feed = self
                    .session
                    .update(cx, |session, cx| session.perpetual_feed(pair, cx));
                let observation = cx.observe(&feed, |this, feed, cx| {
                    let feed = feed.read(cx);
                    let now = Instant::now();
                    if this.settings.perpetual.show_liquidations
                        && feed.data.stream_status == perpetual_feed::Status::Live
                        && let Some(record) = feed.data.liquidations.iter().rev().find(|record| {
                            record.phase(now).is_some()
                                && this
                                    .settings
                                    .perpetual
                                    .liquidation_filter
                                    .accepts(record.order)
                        })
                    {
                        let cue = alert_sound::Cue {
                            class: alert_sound::Class::Liquidation,
                            sample: if record.order.long { 3 } else { 1 },
                            observed: record.received,
                            event_id: None,
                        };
                        let instrument = Instrument {
                            kind: MarketKind::Perpetual,
                            pair: feed.pair,
                        };
                        this.session
                            .update(cx, |session, cx| session.queue_sound(instrument, cue, cx));
                    }
                    cx.notify();
                });
                self.perpetual = Some((feed, observation));
            }
        } else {
            self.perpetual = None;
        }
        let active = |pane| {
            self.dock
                .contains(pane)
                .then(|| self.settings.instrument_for(pane))
        };
        let mut needed = vec![self.settings.instrument()];
        for instrument in Pane::ALL
            .into_iter()
            .filter(|&pane| pane != Pane::Perpetual)
            .filter_map(active)
        {
            if !needed.contains(&instrument) {
                needed.push(instrument);
            }
        }
        let flow = active(Pane::Flow);
        let signals = active(Pane::Signals);
        let chart_trade_feeds = [Pane::Chart, Pane::Trend].map(|pane| {
            let chart = self.settings.charts[usize::from(pane == Pane::Trend)];
            if chart.trade_vwap || chart.profile_levels || chart.live_candle {
                active(pane)
            } else {
                None
            }
        });
        let chart_book_feeds = [Pane::Chart, Pane::Trend].map(|pane| {
            self.settings.charts[usize::from(pane == Pane::Trend)]
                .best_quotes
                .then(|| active(pane))
                .flatten()
        });
        let depth = active(Pane::Depth);
        self.markets
            .retain(|instrument, _| needed.contains(instrument));
        for instrument in needed {
            let mut priority = 0;
            for (pane, interval) in [
                (Pane::Chart, self.settings.charts[0].interval),
                (Pane::Trend, self.settings.charts[1].interval),
                (Pane::Events, self.settings.event_interval),
                (Pane::Patterns, self.settings.pattern_interval),
                (Pane::Signals, self.settings.period_for(Pane::Signals)),
            ] {
                if active(pane) == Some(instrument) {
                    priority |= interval.priority_bit();
                    if matches!(pane, Pane::Chart | Pane::Trend)
                        && self.settings.charts[usize::from(pane == Pane::Trend)].higher_zones
                        && let Some(higher) = interval.higher()
                    {
                        priority |= higher.priority_bit();
                    }
                }
            }
            if priority == 0 {
                priority = self.settings.charts[0].interval.priority_bit();
            }
            let (market, _) = self.markets.entry(instrument).or_insert_with(|| {
                let market = self
                    .session
                    .update(cx, |session, cx| session.market(instrument, priority, cx));
                let observation = cx.observe(&market, Terminal::market_changed);
                (market, observation)
            });
            let data = market.read(cx);
            data.priority.fetch_or(priority, Ordering::Relaxed);
            if instrument.kind == MarketKind::Perpetual
                && data.market.iter().all(|bars| bars.is_empty())
            {
                continue;
            }
            if (flow == Some(instrument)
                || signals == Some(instrument)
                || chart_trade_feeds.contains(&Some(instrument)))
                && market.read(cx).trade_task.is_none()
            {
                market.update(cx, Market::start_trades);
            }
            if depth == Some(instrument) && market.read(cx).depth_task.is_none() {
                market.update(cx, Market::start_depth);
            }
            let data = market.read(cx);
            if chart_book_feeds.contains(&Some(instrument))
                && !data.restricted()
                && data.depth_state != depth_chart::State::Live
                && data.book_task.is_none()
            {
                market.update(cx, Market::start_book_quotes);
            }
        }
    }

    fn market(&self, instrument: Instrument) -> &Entity<Market> {
        &self.markets[&instrument].0
    }

    fn switch_instrument(
        &mut self,
        pane: Option<Pane>,
        instrument: Option<Instrument>,
        cx: &mut Context<Self>,
    ) {
        let before = self.settings;
        if let Some(pane) = pane {
            self.settings.pane_pairs[pane as usize] = instrument.map(|instrument| instrument.pair);
            self.settings.pane_market_kinds[pane as usize] =
                instrument.map_or(MarketKind::Spot, |instrument| instrument.kind);
        } else if let Some(instrument) = instrument {
            self.settings.pair = instrument.pair;
            self.settings.market_kind = instrument.kind;
        }
        if before.instrument_for(Pane::Perpetual) != self.settings.instrument_for(Pane::Perpetual) {
            self.liquidation_inspector.clear();
        }
        for (index, chart) in [Pane::Chart, Pane::Trend].into_iter().enumerate() {
            if before.instrument_for(chart) != self.settings.instrument_for(chart) {
                self.restore_evidence_view(index);
                self.settings.charts[index].market_range = None;
                self.chart_views[index] = ChartView::default();
            }
        }
        if [Pane::Chart, Pane::Events]
            .into_iter()
            .any(|pane| before.instrument_for(pane) != self.settings.instrument_for(pane))
        {
            self.live_selected = None;
            self.release_event_pins();
            self.event_scroll.set_offset(Point::default());
        }
        self.menu = None;
        cx.notify();
    }

    fn reference(&self, instrument: Instrument, period: Interval, cx: &App) -> Option<(f64, f64)> {
        let market = self.market(instrument).read(cx);
        if market.restricted() {
            return None;
        }
        self.settings.change_basis.reference(
            market.quote,
            market.daily_open,
            &market.market[period.index()],
        )
    }

    fn pair_favorites<'a>(&self, cx: &'a App) -> &'a [Pair] {
        let preferences = &self.session.read(cx).preferences;
        match self.pair_menu_kind {
            MarketKind::Spot => &preferences.favorites,
            MarketKind::Perpetual => &preferences.perpetual_favorites,
        }
    }

    fn matching_pairs(&self, cx: &App) -> Vec<Pair> {
        let favorites = self.pair_favorites(cx);
        let session = self.session.read(cx);
        let market = self.pair_menu_kind as usize;
        let catalog = &session.symbol_metadata[market];
        let mut pairs: Vec<_> =
            if catalog.is_empty() && session.catalog_status[market] != CatalogStatus::Ready {
                let mut known = Pair::DEFAULTS.to_vec();
                known.extend_from_slice(favorites);
                known.sort_unstable();
                known.dedup();
                known
            } else {
                catalog
                    .iter()
                    .filter_map(|(&pair, data)| data.trading.then_some(pair))
                    .collect()
            };
        let query = self.pair_search.text.replace('/', "").to_ascii_uppercase();
        pairs.retain(|pair| pair.symbol().contains(&query));
        pairs.sort_by_key(|pair| {
            let rank = if !query.is_empty() && (pair.base() == query || pair.symbol() == query) {
                0
            } else if pair.base().starts_with(&query) {
                1
            } else {
                2
            };
            (rank, !favorites.contains(pair), *pair)
        });
        pairs
    }

    fn handle_pair_key(
        &mut self,
        pane: Option<Pane>,
        key: &gpui::Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let edit = |key: &gpui::Keystroke| {
            !key.modifiers.control && !key.modifiers.platform && !key.modifiers.alt
        };
        let shortcut = (key.modifiers.platform || key.modifiers.control) && !key.modifiers.alt;
        match key.key.as_str() {
            "a" if shortcut => {
                self.pair_search.move_to(0, false);
                self.pair_search.move_to(self.pair_search.text.len(), true);
            }
            "c" | "x" if shortcut => {
                let range = self.pair_search.selection();
                if !range.is_empty() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                        self.pair_search.text[range].to_owned(),
                    ));
                    if key.key == "x" {
                        self.pair_search.replace("");
                        self.pair_cursor = None;
                        self.pair_page = 0;
                    }
                }
            }
            "v" if shortcut => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.pair_search.replace(&text);
                    self.pair_cursor = None;
                    self.pair_page = 0;
                }
            }
            "left" | "right" | "home" | "end" if edit(key) || shortcut => {
                let input = &mut self.pair_search;
                let selection = input.selection();
                let extend = key.modifiers.shift;
                let target = match key.key.as_str() {
                    "home" => 0,
                    "end" => input.text.len(),
                    "left" if shortcut => 0,
                    "right" if shortcut => input.text.len(),
                    "left" if !extend && !selection.is_empty() => selection.start,
                    "right" if !extend && !selection.is_empty() => selection.end,
                    "left" => input.previous_char(),
                    _ => input.next_char(),
                };
                input.move_to(target, extend);
            }
            "backspace" | "delete" if edit(key) => {
                let input = &mut self.pair_search;
                if input.selection().is_empty() {
                    input.move_to(
                        if key.key == "backspace" {
                            input.previous_char()
                        } else {
                            input.next_char()
                        },
                        true,
                    );
                }
                input.replace("");
                self.pair_cursor = None;
                self.pair_page = 0;
            }
            "up" | "down" if edit(key) => {
                let pairs = self.matching_pairs(cx);
                let current = pairs
                    .iter()
                    .position(|pair| Some(*pair) == self.pair_cursor);
                self.pair_cursor = match (key.key.as_str(), current) {
                    ("down", Some(index)) => {
                        pairs.get(index + 1).or_else(|| pairs.first()).copied()
                    }
                    ("down", None) => pairs
                        .get(self.pair_page * PAIR_PAGE_SIZE)
                        .or_else(|| pairs.first())
                        .copied(),
                    (_, Some(index)) if index > 0 => pairs.get(index - 1).copied(),
                    (_, Some(_)) => pairs.last().copied(),
                    (_, None) => pairs
                        .get(
                            ((self.pair_page + 1) * PAIR_PAGE_SIZE)
                                .min(pairs.len())
                                .saturating_sub(1),
                        )
                        .copied(),
                };
                if let Some(index) = pairs
                    .iter()
                    .position(|pair| Some(*pair) == self.pair_cursor)
                {
                    self.pair_page = index / PAIR_PAGE_SIZE;
                }
            }
            "enter" if edit(key) => {
                let pairs = self.matching_pairs(cx);
                let current = pane.map_or(self.settings.instrument(), |pane| {
                    self.settings.instrument_for(pane)
                });
                if self.pair_cursor.is_none()
                    && self.pair_search.text.is_empty()
                    && current.kind == self.pair_menu_kind
                    && pane.is_some_and(|pane| self.settings.override_for(pane).is_none())
                {
                    self.switch_instrument(pane, None, cx);
                    return true;
                }
                let pair = self
                    .pair_cursor
                    .filter(|pair| pairs.contains(pair))
                    .or_else(|| {
                        (self.pair_search.text.is_empty() && current.kind == self.pair_menu_kind)
                            .then_some(current.pair)
                            .filter(|pair| pairs.contains(pair))
                    })
                    .or_else(|| {
                        pairs
                            .get(self.pair_page * PAIR_PAGE_SIZE)
                            .or_else(|| pairs.first())
                            .copied()
                    });
                if let Some(pair) = pair {
                    self.switch_instrument(
                        pane,
                        Some(Instrument {
                            kind: self.pair_menu_kind,
                            pair,
                        }),
                        cx,
                    );
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn pair_search_control(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let input = self.pair_search.clone();
        let bounds = self.pair_search_bounds.clone();
        let measured = bounds.clone();
        let focus = self.pair_search_focus.clone();
        let entity = cx.entity();
        let empty = input.text.is_empty();
        div()
            .id("pair-search")
            .mx_2()
            .my_2()
            .px_2()
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .rounded_sm()
            .border(px(1.))
            .border_color(rgb(0x384761))
            .bg(rgb(PANEL))
            .child(icon(Icon::Search, MUTED, 14.))
            .child(
                div()
                    .id("pair-search-input")
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .cursor_text()
                    .track_focus(&self.pair_search_focus)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                            let area = bounds.get();
                            let label = shape_label(
                                window,
                                this.pair_search.text.clone().into(),
                                TEXT,
                                px(12.),
                            );
                            let index = label.closest_index_for_x(event.position.x - area.left());
                            this.pair_search.move_to(index, event.modifiers.shift);
                            this.pair_search_focus.focus(window);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| measured.set(bounds),
                            move |bounds, _, window, cx| {
                                let y = bounds.top() + (bounds.size.height - px(16.)) / 2.;
                                let label = shape_label(
                                    window,
                                    if empty {
                                        tr!("搜索交易对", "Search pairs").into()
                                    } else {
                                        input.text.clone().into()
                                    },
                                    if empty { MUTED } else { TEXT },
                                    px(12.),
                                );
                                window.handle_input(
                                    &focus,
                                    gpui::ElementInputHandler::new(bounds, entity.clone()),
                                    cx,
                                );
                                let focused = focus.is_focused(window);
                                if focused && !empty && !input.selection().is_empty() {
                                    let selection = input.selection();
                                    let from = label.x_for_index(selection.start);
                                    let to = label.x_for_index(selection.end);
                                    rect(
                                        window,
                                        point(bounds.left() + from, y),
                                        f32::from(to - from),
                                        16.,
                                        tint(ICE, 80),
                                    );
                                }
                                let _ = label.paint(point(bounds.left(), y), px(16.), window, cx);
                                if let Some(marked) = input.marked.as_ref() {
                                    let from = label.x_for_index(marked.start);
                                    let to = label.x_for_index(marked.end);
                                    rect(
                                        window,
                                        point(bounds.left() + from, y + px(15.)),
                                        f32::from(to - from),
                                        1.,
                                        rgb(ICE),
                                    );
                                }
                                if focused {
                                    let x = if empty {
                                        px(0.)
                                    } else {
                                        label.x_for_index(input.caret)
                                    };
                                    rect(
                                        window,
                                        point(bounds.left() + x, y + px(1.)),
                                        1.,
                                        14.,
                                        rgb(ICE),
                                    );
                                }
                            },
                        )
                        .size_full(),
                    ),
            )
            .when(!empty, |row| {
                row.child(
                    div()
                        .id("clear-pair-search")
                        .p_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::HOVER)))
                        .tooltip(|_, cx| {
                            cx.new(|_| ToolHint(tr!("清除搜索", "Clear search"))).into()
                        })
                        .child(icon(Icon::Close, MUTED, 13.))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.pair_search = PairSearch::default();
                            this.pair_cursor = None;
                            this.pair_page = 0;
                            this.pair_search_focus.focus(window);
                            cx.notify();
                        })),
                )
            })
    }

    fn pair_menu(&self, menu: Div, pane: Option<Pane>, cx: &mut Context<Self>) -> Div {
        let search_control = self.pair_search_control(cx);
        let session = self.session.read(cx);
        let kind = self.pair_menu_kind;
        let favorites = self.pair_favorites(cx).to_vec();
        let status = session.catalog_status[kind as usize];
        let metadata = &session.symbol_metadata[kind as usize];
        let current = pane.map_or(Some(self.settings.instrument()), |pane| {
            self.settings.override_for(pane)
        });
        let pairs = self.matching_pairs(cx);
        let page_count = pairs.len().div_ceil(PAIR_PAGE_SIZE);
        let page = self.pair_page.min(page_count.saturating_sub(1));
        let catalog_label = match status {
            CatalogStatus::Ready => tr_format!("{} 个结果", "{} results", pairs.len()),
            CatalogStatus::Loading => tr!("目录加载中", "Loading pairs").into(),
            CatalogStatus::Restricted => tr!(
                "币安限制当前地区访问目录",
                "Binance pair catalog is region-restricted"
            )
            .into(),
            CatalogStatus::Unavailable if metadata.is_empty() => tr!(
                "目录加载失败 · 正在重试",
                "Pair catalog unavailable · retrying"
            )
            .into(),
            CatalogStatus::Unavailable => tr!(
                "上次加载的目录 · 正在重试",
                "Cached pair catalog · retrying"
            )
            .into(),
        };
        let market_tabs = div()
            .flex()
            .border_b(px(1.))
            .border_color(rgb(EDGE))
            .children(
                MarketKind::ALL
                    .into_iter()
                    .filter(|&option| {
                        pane != Some(Pane::Perpetual) || option == MarketKind::Perpetual
                    })
                    .map(|option| {
                        settings_tab(
                            ("market-kind", option as usize),
                            option.label(),
                            option == kind,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.pair_menu_kind = option;
                                this.pair_cursor = None;
                                this.pair_page = 0;
                                this.pair_search_focus.focus(window);
                                this.session
                                    .update(cx, |session, cx| session.start_metadata(option, cx));
                                cx.notify();
                            },
                        ))
                    }),
            );
        menu.child(strip(tr!("币安", "Binance"), tr!("USDT 交易对", "USDT pairs")))
            .child(market_tabs)
            .child(search_control)
            .child(
                div()
                    .px_3()
                    .pb_1()
                    .text_size(px(10.))
                    .text_color(rgb(MUTED))
                    .child(catalog_label),
            )
            .when_some(pane, |menu, _| {
                menu.child(
                    menu_row(
                        "follow-pair",
                        if pane == Some(Pane::Perpetual) {
                            tr_format!("跟随工作台品种 · {} 永续", "Follow workspace pair · {} perpetual", self.settings.pair.label())
                        } else {
                            tr_format!("跟随工作台 · {}", "Follow workspace · {}", self.settings.instrument().label())
                        },
                        current.is_none(),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.switch_instrument(pane, None, cx);
                        this.restore_menu_focus(window);
                    })),
                )
            })
            .when(pairs.is_empty() && status == CatalogStatus::Ready, |menu| {
                menu.child(
                    div()
                        .px_3()
                        .py_2()
                        .text_color(rgb(MUTED))
                        .child(tr!("未找到交易对", "No matching pairs")),
                )
            })
            .children(
                pairs
                    .into_iter()
                    .skip(page * PAIR_PAGE_SIZE)
                    .take(PAIR_PAGE_SIZE)
                    .enumerate()
                    .map(|(index, pair)| {
                        let instrument = Instrument { kind, pair };
                        let meta = metadata.get(&pair).copied();
                        let decimals =
                            meta.map_or(pair.fallback_decimals(), |data| data.price_decimals);
                        let quote = session
                            .markets
                            .get(&instrument)
                            .and_then(WeakEntity::upgrade)
                            .and_then(|market| market.read(cx).quote);
                        let favorite = favorites.contains(&pair);
                        div()
                            .flex()
                            .items_center()
                            .child(
                                menu_row(
                                    ("select-pair", index),
                                    pair.label(),
                                    current == Some(instrument),
                                )
                                .when(self.pair_cursor == Some(pair), |row| {
                                    row.bg(rgb(theme::HOVER)).text_color(rgb(TEXT))
                                })
                                .px_2()
                                .min_w(px(0.))
                                .flex_1()
                                .when_some(quote, |row, quote| {
                                    let change = change_percent((quote.last, quote.rolling_open));
                                    row.child(
                                        div()
                                            .ml_auto()
                                            .text_size(px(11.))
                                            .text_color(rgb(MUTED))
                                            .child(format!("{:.decimals$}", quote.last)),
                                    )
                                    .child(
                                        div()
                                            .text_right()
                                            .text_size(px(11.))
                                            .text_color(rgb(direction_color(change)))
                                            .child(change_label(change)),
                                    )
                                })
                                .when_some(meta, |row, meta| {
                                    row.tooltip(move |_, cx| {
                                        let state = if meta.trading {
                                            tr!("交易中", "Trading")
                                        } else {
                                            tr!("当前不可交易", "Trading unavailable")
                                        };
                                        let detail = tr_format!(
                                            "{state} · 报价 {} 位小数 · 数量 {} 位小数", "{state} · price {} decimal places · size {} decimal places",
                                            meta.price_decimals, meta.quantity_decimals
                                        );
                                        cx.new(|_| DataHint(detail.into())).into()
                                    })
                                })
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.switch_instrument(pane, Some(instrument), cx);
                                        this.restore_menu_focus(window);
                                    },
                                )),
                            )
                            .child(
                                div()
                                    .id(("favorite-pair", index))
                                    .px_2()
                                    .py_1()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(0x202a3e)))
                                    .text_color(rgb(if favorite { 0xffcb79 } else { MUTED }))
                                    .child(if favorite { "★" } else { "☆" })
                                    .tooltip(move |_, cx| {
                                        cx.new(|_| {
                                            ToolHint(if favorite {
                                                tr!("移出自选", "Remove from favorites")
                                            } else {
                                                tr!("加入自选", "Add to favorites")
                                            })
                                        })
                                        .into()
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.session.update(cx, |session, cx| {
                                            session.change_preferences(cx, |prefs| {
                                                let list = match kind {
                                                    MarketKind::Spot => &mut prefs.favorites,
                                                    MarketKind::Perpetual => {
                                                        &mut prefs.perpetual_favorites
                                                    }
                                                };
                                                if favorite {
                                                    list.retain(|saved| *saved != pair);
                                                } else {
                                                    list.push(pair);
                                                }
                                            })
                                        });
                                    })),
                            )
                    }),
            )
            .when(page_count > 1, |menu| {
                menu.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px_2()
                        .children([Some(false), None, Some(true)].into_iter().map(|next| {
                            let Some(next) = next else {
                                return div()
                                    .text_size(px(10.))
                                    .text_color(rgb(MUTED))
                                    .child(format!("{} / {page_count}", page + 1))
                                    .into_any_element();
                            };
                            let label = if next { tr!("下一页", "Next page") } else { tr!("上一页", "Previous page") };
                            let enabled = if next {
                                page + 1 < page_count
                            } else {
                                page > 0
                            };
                            div()
                                .id(("pair-page", usize::from(next)))
                                .px_2()
                                .py_1()
                                .text_color(rgb(if enabled { ICE } else { MUTED }))
                                .child(label)
                                .when(enabled, |button| {
                                    button.cursor_pointer().on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.pair_page = if next { page + 1 } else { page - 1 };
                                            this.pair_cursor = None;
                                            this.pair_search_focus.focus(window);
                                            cx.notify();
                                        },
                                    ))
                                })
                                .into_any_element()
                        })),
                )
            })
            .child(
                div()
                    .px_3()
                    .py_1()
                    .border_t(px(1.))
                    .border_color(rgb(EDGE))
                    .text_size(px(10.))
                    .text_color(rgb(MUTED))
                    .child(tr!("↑↓ 移动　↵ 选择　Esc 关闭", "↑↓ Navigate   ↵ Select   Esc Close")),
            )
    }

    fn new_window(&mut self, cx: &mut Context<Self>) {
        let prefs = self.session.read(cx).preferences.clone();
        let mut workspace = workspaces::fresh(prefs);
        workspace.settings.pair = self.settings.pair;
        workspace.settings.market_kind = self.settings.market_kind;
        workspace.settings.change_basis = self.settings.change_basis;
        if let Err(error) = open_terminal(cx, self.session.clone(), workspace, true) {
            eprintln!("could not open a workspace: {error:#}");
        }
        self.menu = None;
        cx.notify();
    }

    fn workspace_snapshot(&self, window: &Window, cx: &App) -> Workspace {
        let mut settings = self.settings;
        for (chart, saved) in settings.charts.iter_mut().zip(self.evidence_views) {
            if let Some(saved) = saved {
                saved.restore_settings(chart);
            }
        }
        Workspace {
            dock: self.dock.clone(),
            settings,
            placement: Placement::current(window, cx),
        }
    }

    fn apply_layout(&mut self, dock: Dock, cx: &mut Context<Self>) {
        self.dock = dock;
        self.menu = None;
        self.drag = None;
        self.drop_target = None;
        cx.notify();
    }

    fn open_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let existing = self.session.read(cx).preview_window;
        let raised = existing.is_some_and(|handle| {
            handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        });
        let result = if raised {
            Ok(())
        } else {
            open_workspace_window(cx, self.session.clone(), None).map(|handle| {
                let depth = self.settings.depth;
                let _ = handle.update(cx, |preview, _, cx| {
                    preview.settings.depth = depth;
                    cx.notify();
                });
                self.session
                    .update(cx, |session, _| session.preview_window = Some(handle));
            })
        };
        match result {
            Ok(()) => {
                self.menu = None;
                self.restore_menu_focus(window);
            }
            Err(error) => eprintln!("could not open the demonstration: {error:#}"),
        }
        cx.notify();
    }

    fn toggle_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_none() {
            self.menu_return_focus = window.focused(cx);
        }
        self.menu = (self.menu != Some(menu)).then_some(menu);
        self.menu_cursor = None;
        self.drag = None;
        self.drop_target = None;
        self.scroll_pan = [0.; 2];
        self.menu_scroll = ScrollHandle::new();
        self.pair_search = PairSearch::default();
        self.pair_composition_committed = false;
        self.pair_cursor = None;
        self.pair_page = 0;
        if let Some(Menu::Pair(scope)) = self.menu {
            self.pair_menu_kind = scope
                .map_or(self.settings.instrument(), |pane| {
                    self.settings.instrument_for(pane)
                })
                .kind;
            self.pair_search_focus.focus(window);
        } else if self.menu.is_some() {
            self.focus.focus(window);
        } else {
            self.restore_menu_focus(window);
        }
        cx.notify();
    }

    fn gesture_data(&self, pane: Pane, cx: &App) -> Option<(Entity<Market>, Interval, Arc<[Bar]>)> {
        let (market, _) = self.markets.get(&self.settings.instrument_for(pane))?;
        let interval = self.settings.charts[usize::from(pane == Pane::Trend)].interval;
        let bars = market.read(cx).market[interval.index()].clone();
        (!bars.is_empty()).then(|| (market.clone(), interval, bars))
    }

    fn pan_chart(&mut self, pane: Pane, anchor: PanAnchor, steps: i64, cx: &mut Context<Self>) {
        let Some((market, interval, bars)) = self.gesture_data(pane, cx) else {
            return;
        };
        let index = usize::from(pane == Pane::Trend);
        let mut next = self.chart_views[index];
        let can_load = market.read(cx).can_load_history(interval);
        next.pan(&bars, interval, anchor, steps, can_load);
        if next.end == self.chart_views[index].end {
            return;
        }
        self.notice_seek = None;
        self.chart_views[index] = next;
        if steps < 0 && next.visible(&bars, self.settings.charts[index].bars).first <= 5 {
            market.update(cx, |market, cx| market.load_older(interval, false, cx));
        }
        cx.notify();
    }

    fn scroll_chart_horizontally(
        &mut self,
        pane: Pane,
        pixels: f32,
        width: f32,
        cx: &mut Context<Self>,
    ) {
        let Some((_, _, bars)) = self.gesture_data(pane, cx) else {
            return;
        };
        let index = usize::from(pane == Pane::Trend);
        let view = self.chart_views[index];
        let visible = view.visible(&bars, self.settings.charts[index].bars);
        self.scroll_pan[index] -= pixels;
        let spacing = bar_spacing(width, visible.count());
        let steps = (self.scroll_pan[index] / spacing).trunc() as i64;
        self.scroll_pan[index] -= steps as f32 * spacing;
        if steps != 0 {
            self.pan_chart(
                pane,
                PanAnchor {
                    end: bars[visible.last].time,
                    count: visible.count(),
                    following: view.end.is_none(),
                },
                steps,
                cx,
            );
        }
    }

    fn zoom_chart(&mut self, pane: Pane, cursor: f32, delta: f32, cx: &mut Context<Self>) {
        let Some((market, interval, bars)) = self.gesture_data(pane, cx) else {
            return;
        };
        let index = usize::from(pane == Pane::Trend);
        self.notice_seek = None;
        let preset = self.settings.charts[index].bars;
        let view = &mut self.chart_views[index];
        let visible = view.visible(&bars, preset);
        view.zoom(
            &bars,
            interval,
            visible,
            cursor,
            delta,
            market.read(cx).can_load_history(interval),
        );
        if delta < 0. && view.visible(&bars, preset).first <= 5 {
            market.update(cx, |market, cx| market.load_older(interval, false, cx));
        }
        cx.notify();
    }

    fn select_live_event(&mut self, event: LiveEvent, cx: &mut Context<Self>) {
        self.release_event_pins();
        self.analysis_pin = None;
        self.notice_seek = None;
        self.live_selected = Some(event);
        let instrument = self.settings.instrument_for(Pane::Events);
        let interval = self.settings.event_interval;
        if !self.pin_price_chart(instrument, interval, event.key.time, None, cx) {
            let pin = structure_evidence_pin(instrument, interval, event);
            if self.has_price_chart(instrument) {
                self.select_notice_pin(pin, cx);
                self.live_selected = Some(event);
            } else {
                self.open_evidence_chart(pin, Some(event), cx);
            }
        }
        cx.notify();
    }

    fn select_analysis(&mut self, pin: analysis_panels::Pin, cx: &mut Context<Self>) {
        if self.preview.is_some() {
            self.analysis_pin = Some(pin);
            cx.notify();
            return;
        }
        self.release_event_pins();
        self.live_selected = None;
        self.notice_seek = None;
        self.analysis_pin = Some(pin);
        if !self.has_price_chart(pin.instrument) {
            let pane = if self.dock.contains(Pane::Chart) && !self.dock.contains(Pane::Trend) {
                Pane::Trend
            } else {
                Pane::Chart
            };
            self.dock.set_visible(pane, true);
            self.settings.pane_pairs[pane as usize] = Some(pin.instrument.pair);
            self.settings.pane_market_kinds[pane as usize] = pin.instrument.kind;
            self.chart_views[usize::from(pane == Pane::Trend)] = ChartView::default();
            let chart = &mut self.settings.charts[usize::from(pane == Pane::Trend)];
            chart.market_range = None;
        }
        if !self.markets.contains_key(&pin.instrument) {
            self.refresh_markets(cx);
        }
        self.pin_price_chart(
            pin.instrument,
            pin.interval,
            pin.time,
            pin.evidence.map(analysis_panels::PriceEvidence::first_time),
            cx,
        );
        cx.notify();
    }

    fn clear_analysis_pin(&mut self, source: Pane) {
        if self.analysis_pin.is_some_and(|pin| pin.source == source) {
            self.analysis_pin = None;
            self.release_event_pins();
        }
    }

    fn focus_notice(
        &mut self,
        instrument: Instrument,
        interval: Interval,
        event: LiveEvent,
        cx: &mut Context<Self>,
    ) {
        self.session.update(cx, |session, cx| {
            session.alert_inbox.read(alert_inbox::NoticeKey {
                instrument,
                interval,
                event: event.key,
            });
            cx.notify();
        });
        let pin = structure_evidence_pin(instrument, interval, event);
        let both_occupied = [Pane::Chart, Pane::Trend].into_iter().all(|pane| {
            self.dock.contains(pane) && self.settings.instrument_for(pane) != instrument
        });
        if both_occupied {
            self.open_evidence_chart(pin, None, cx);
        } else {
            self.select_notice_pin(pin, cx);
        }
    }

    fn has_price_chart(&self, instrument: Instrument) -> bool {
        [Pane::Chart, Pane::Trend].into_iter().any(|pane| {
            self.dock.contains(pane) && self.settings.instrument_for(pane) == instrument
        })
    }

    fn open_evidence_chart(
        &self,
        pin: analysis_panels::Pin,
        event: Option<LiveEvent>,
        cx: &mut Context<Self>,
    ) {
        let mut settings = TermWorkspaceSettings {
            pair: pin.instrument.pair,
            market_kind: pin.instrument.kind,
            change_basis: self.settings.change_basis,
            ..Default::default()
        };
        settings.charts[0].interval = pin.interval;
        settings.event_interval = pin.interval;
        let workspace = Workspace::new(Preset::Focus.dock(), settings);
        match open_workspace_window(cx, self.session.clone(), Some((workspace, true))) {
            Ok(handle) => {
                let _ = handle.update(cx, |terminal, _, cx| {
                    terminal.select_notice_pin(pin, cx);
                    terminal.live_selected = event;
                    cx.notify();
                });
            }
            Err(error) => eprintln!("could not open a structure evidence chart: {error:#}"),
        }
    }

    fn select_notice_pin(&mut self, pin: analysis_panels::Pin, cx: &mut Context<Self>) {
        self.select_analysis(pin, cx);
        if !self.chart_views.iter().any(|view| view.is_event_pinned()) {
            self.notice_seek = Some(NoticeSeek {
                pin,
                requested_before: None,
                failed: false,
            });
            self.advance_notice_seek(cx);
        }
    }

    fn advance_notice_seek(&mut self, cx: &mut Context<Self>) {
        let Some(mut seek) = self.notice_seek.filter(|seek| !seek.failed) else {
            return;
        };
        let pin = seek.pin;
        if self.pin_price_chart(pin.instrument, pin.interval, pin.time, None, cx) {
            self.notice_seek = None;
            return;
        }
        let Some((entity, _)) = self.markets.get(&pin.instrument) else {
            return;
        };
        let market = entity.read(cx);
        let i = pin.interval.index();
        if market.series_status[i] == Status::Restricted {
            seek.failed = true;
        } else if let Some((first, last)) = market.market[i].first().zip(market.market[i].last()) {
            if pin.time < first.time {
                let edge = market.history_edges[i];
                if edge == HistoryEdge::Available
                    && market.can_load_history(pin.interval)
                    && seek.requested_before != Some(first.time)
                {
                    seek.requested_before = Some(first.time);
                    self.notice_seek = Some(seek);
                    entity
                        .clone()
                        .update(cx, |market, cx| market.load_older(pin.interval, false, cx));
                    return;
                }
                seek.failed = !matches!(edge, HistoryEdge::Loading(_));
            } else if pin.time <= last.time {
                seek.failed = true;
            }
        }
        self.notice_seek = Some(seek);
    }

    fn pin_price_chart(
        &mut self,
        instrument: Instrument,
        interval: Interval,
        time: u64,
        evidence_start: Option<u64>,
        cx: &App,
    ) -> bool {
        use Pane::{Chart, Trend};
        let mut matching = [Chart, Trend].into_iter().enumerate().filter(|&(_, pane)| {
            self.dock.contains(pane) && self.settings.instrument_for(pane) == instrument
        });
        let preferred = matching
            .clone()
            .find(|&(i, _)| self.settings.charts[i].interval == interval)
            .or_else(|| matching.next());
        if let Some((i, _)) = preferred
            && let Some((market, _)) = self.markets.get(&instrument)
        {
            let bars = market.read(cx).market[interval.index()].clone();
            let chart = &mut self.settings.charts[i];
            let view = &mut self.chart_views[i];
            self.evidence_views[i].get_or_insert_with(|| EvidenceView::capture(*view, *chart));
            if chart.interval != interval {
                chart.interval = interval;
                chart.market_range = None;
                chart.auto_scale = true;
                *view = ChartView::default();
            }
            if let Some(index) = bars.partition_point(|bar| bar.time <= time).checked_sub(1)
                && time - bars[index].time < interval.duration()
            {
                if let Some(earliest) = evidence_start
                    .and_then(|time| bars.binary_search_by_key(&time, |bar| bar.time).ok())
                    .filter(|&earliest| earliest <= index)
                {
                    view.pin_evidence(&bars, index, earliest, chart.bars);
                } else {
                    let visible = view.visible(&bars, chart.bars);
                    view.pin_event(bars[(index + visible.count() / 2).min(bars.len() - 1)].time);
                }
                return true;
            }
        }
        false
    }

    fn start_drawing(
        &mut self,
        pane: Pane,
        tool: drawings::Tool,
        replacement: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vwap_picker = None;
        self.menu = None;
        self.restore_menu_focus(window);
        self.focus.focus(window);
        self.settings.charts[usize::from(pane == Pane::Trend)].manual_drawings = true;
        self.drawing_draft = Some((
            pane,
            self.settings.instrument_for(pane),
            self.settings.period_for(pane),
            drawings::Draft::new(tool, replacement),
        ));
        cx.notify();
    }

    fn place_drawing(&mut self, point: drawings::Anchor, cx: &mut Context<Self>) {
        let Some((_, instrument, _, draft)) = &mut self.drawing_draft else {
            return;
        };
        if let Some(shape) = draft.place(point) {
            let (instrument, replacement) = (*instrument, draft.replacement);
            self.drawing_draft = None;
            self.session.update(cx, |session, cx| {
                if session.drawings.put(instrument, replacement, shape) {
                    session.drawings_write_failed = session.drawings.save().is_err();
                    cx.notify();
                }
            });
        }
        cx.notify();
    }

    fn release_event_pins(&mut self) {
        for index in 0..self.chart_views.len() {
            self.restore_evidence_view(index);
        }
    }

    fn restore_evidence_view(&mut self, index: usize) -> bool {
        if let Some(saved) = self.evidence_views[index].take() {
            saved.restore(
                &mut self.settings.charts[index],
                &mut self.chart_views[index],
            );
            true
        } else {
            let pinned = self.chart_views[index].is_event_pinned();
            self.chart_views[index].release_event_pin();
            pinned
        }
    }

    fn history_notice(
        &self,
        pane: Pane,
        state: HistoryEdge,
        can_load: bool,
        at_left_edge: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let status = match state {
            HistoryEdge::Loading(_) => tr!("加载更早 K 线…", "Loading earlier candles…"),
            HistoryEdge::Failed if at_left_edge => tr!("历史加载失败", "History unavailable"),
            HistoryEdge::Exhausted if at_left_edge => tr!("已到最早记录", "Start of history"),
            _ if at_left_edge && !can_load => tr!("已到缓存上限", "History cache limit"),
            _ => return None,
        };
        Some(
            div()
                .absolute()
                .left(px(8.))
                .bottom(px(42.))
                .flex()
                .items_center()
                .gap_1()
                .bg(rgb(PANEL))
                .border(px(1.))
                .border_color(rgb(EDGE))
                .rounded_sm()
                .px_1()
                .text_size(px(10.))
                .text_color(rgb(MUTED))
                .child(status)
                .when(state == HistoryEdge::Failed, |row| {
                    row.child(
                        command("retry-older", tr!("重试", "Retry"))
                            .px_1()
                            .h(px(19.))
                            .text_size(px(10.))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some((market, interval, _)) = this.gesture_data(pane, cx) {
                                    market.update(cx, |market, cx| {
                                        market.load_older(interval, true, cx)
                                    });
                                }
                            })),
                    )
                }),
        )
    }

    fn chart_navigation(&self, pane: Pane, width: f32, cx: &mut Context<Self>) -> Div {
        let index = usize::from(pane == Pane::Trend);
        let paused = self.chart_views[index].end.is_some() || self.evidence_views[index].is_some();
        div()
            .ml_auto()
            .flex()
            .items_center()
            .flex_shrink_0()
            .when(!paused && width >= 370., |row| {
                row.text_size(px(10.)).child(status_label(
                    Icon::Live,
                    MUTED,
                    tr!("跟随最新", "Follow live"),
                ))
            })
            .when(paused, |row| {
                row.child(
                    command_icon("latest-bars", tr!("回到最新", "Go live"), Icon::Latest)
                        .px_1()
                        .h(px(19.))
                        .text_size(px(11.))
                        .text_color(rgb(ICE))
                        .tooltip(|_, cx| {
                            cx.new(|_| {
                                ToolHint(tr!("正在查看历史 K 线", "Viewing historical candles"))
                            })
                            .into()
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let was_event_pinned = this.restore_evidence_view(index);
                            this.chart_views[index].follow_latest();
                            if was_event_pinned {
                                this.live_selected = None;
                                this.analysis_pin = None;
                                this.notice_seek = None;
                                this.event_scroll.set_offset(Point::default());
                            }
                            cx.notify();
                        })),
                )
            })
    }

    fn pointer_moved(
        &mut self,
        at: Point<Pixels>,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) {
        match self.drag {
            Some(Drag::Pane { start, .. }) => {
                if (at.x - start.x).abs().max((at.y - start.y).abs()) < px(5.)
                    && self.drop_target.is_none()
                {
                    return;
                }
                self.drop_target = self.dock.slot_at(
                    f32::from(at.x),
                    f32::from(at.y) - TOOLBAR_HEIGHT,
                    width,
                    height,
                );
            }
            Some(Drag::Chart {
                pane,
                start,
                anchor,
                spacing,
            }) => {
                let delta = f32::from(start - at.x);
                if delta.abs() >= 3.
                    || self.chart_views[usize::from(pane == Pane::Trend)]
                        .end
                        .is_some()
                {
                    self.pan_chart(pane, anchor, (delta / spacing).round() as i64, cx);
                }
                return;
            }
            Some(Drag::Columns { offset }) => {
                if !self.dock.resize_columns(width, f32::from(at.x) - offset) {
                    return;
                }
            }
            Some(Drag::Rows {
                column,
                row,
                start,
                height: initial,
            }) => {
                if !self
                    .dock
                    .resize_rows(column, row, height, initial + f32::from(at.y) - start)
                {
                    return;
                }
            }
            None => return,
        }
        cx.notify();
    }

    fn panel_header(
        &self,
        pane: Pane,
        width: f32,
        summary: impl Into<gpui::SharedString>,
        cx: &mut Context<Self>,
    ) -> Div {
        let summary = summary.into();
        let live = self.preview.is_none();
        let compact = width < 265.;
        let instrument = self.settings.instrument_for(pane);
        let summaries = [
            summary.clone(),
            format!(
                "{} {}",
                instrument.pair.base(),
                instrument.kind.short_label()
            )
            .into(),
            instrument.pair.base().to_owned().into(),
        ];
        let title = if compact {
            match pane {
                Pane::Chart => tr!("价格", "Price"),
                Pane::Trend => tr!("趋势", "Trend"),
                Pane::Events => tr!("事件", "Events"),
                Pane::Depth => tr!("盘口", "Book"),
                Pane::Perpetual => tr!("永续", "Perpetual"),
                Pane::Patterns => tr!("形态", "Patterns"),
                Pane::Signals => tr!("信号", "Signals"),
                Pane::Flow => pane.title(),
            }
        } else {
            pane.title()
        };
        div()
            .h(px(30.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(rgb(PANEL))
            .border_b(px(1.))
            .border_color(rgb(EDGE))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .h_full()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(compact, |header| header.px_1().gap_1())
                    .cursor_grab()
                    .child(icon(Icon::Grip, MUTED, 13.))
                    .child(div().flex_shrink_0().whitespace_nowrap().child(title))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .h_full()
                            .child(measured_caption(summaries, MUTED)),
                    )
                    .id(("pane-title", pane.id()))
                    .tooltip(move |_, cx| {
                        let label = format!("{} · {summary}", pane.title()).into();
                        cx.new(|_| DataHint(label)).into()
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                            this.focus.focus(window);
                            this.drag = Some(Drag::Pane {
                                pane,
                                start: event.position,
                            });
                            this.drop_target = None;
                            cx.notify();
                        }),
                    ),
            )
            .when(
                live && matches!(
                    pane,
                    Pane::Chart | Pane::Trend | Pane::Patterns | Pane::Signals
                ),
                |header| {
                    let interval = self.settings.period_for(pane);
                    header.child(menu_trigger(
                        div()
                            .id(("quick-period", pane.id()))
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .px_2()
                            .text_size(px(11.))
                            .text_color(rgb(ICE))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(0x202a3e)))
                            .child(interval.name())
                            .child(icon(Icon::Chevron, ICE, 10.)),
                        Menu::Period(pane),
                        cx,
                    ))
                },
            )
            .when(matches!(pane, Pane::Chart | Pane::Trend), |header| {
                let kind = self.settings.charts[usize::from(pane == Pane::Trend)].kind;
                let title = match kind {
                    ChartType::Candles => tr!("蜡烛", "Candles"),
                    ChartType::Ohlc => tr!("开高低收", "OHLC"),
                    ChartType::Line => tr!("折线", "Line"),
                    ChartType::Area => tr!("面积", "Area"),
                };
                header.child(menu_trigger(
                    div()
                        .id(("quick-chart-type", pane.id()))
                        .h_full()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .px_2()
                        .text_size(px(11.))
                        .text_color(rgb(MUTED))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(0x202a3e)))
                        .child(title)
                        .child(icon(Icon::Chevron, MUTED, 10.)),
                    Menu::ChartType(pane),
                    cx,
                ))
            })
            .when(pane == Pane::Flow, |header| {
                let view = self.settings.flow.view;
                let label = if compact {
                    match view {
                        FlowView::Footprint => tr!("足迹", "Footprint"),
                        FlowView::Delta => tr!("量差", "Delta"),
                        FlowView::Bubbles => tr!("气泡", "Bubbles"),
                        FlowView::Profile => tr!("成交分布", "Profile"),
                    }
                } else {
                    view.label()
                };
                let button =
                    pane_view_control("active-flow-view", label, view.icon(), Menu::Flow, cx);
                header.child(button.tooltip(move |_, cx| cx.new(|_| ToolHint(view.label())).into()))
            })
            .when(pane == Pane::Depth, |header| {
                let view = self.settings.depth.view;
                let label = if compact {
                    match view {
                        DepthView::Ladder => tr!("深度", "Depth"),
                        DepthView::Heatmap => tr!("热力图", "Heatmap"),
                    }
                } else {
                    view.label()
                };
                let button =
                    pane_view_control("active-depth-view", label, view.icon(), Menu::Depth, cx);
                header.child(button.tooltip(move |_, cx| cx.new(|_| ToolHint(view.label())).into()))
            })
            .child(menu_trigger(
                div()
                    .id(("pane-options", pane.id()))
                    .w(px(29.))
                    .flex_shrink_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(0x202a3e)))
                    .child(icon(Icon::More, MUTED, 16.))
                    .tooltip(|_, cx| {
                        cx.new(|_| ToolHint(tr!("面板操作", "Panel actions")))
                            .into()
                    }),
                Menu::Pane(pane),
                cx,
            ))
    }

    fn live_chart_references(
        &self,
        market: &Market,
        index: usize,
        bar: &Bar,
        decimals: usize,
    ) -> (ChartReferences, Option<String>) {
        let chart = self.settings.charts[index];
        let interval = chart.interval;
        let trade_state = market.trade_state;
        let following = self.chart_views[index].end.is_none();
        let higher = chart.higher_zones.then(|| interval.higher()).flatten();
        let references = ChartReferences {
            decimals,
            zones: higher
                .filter(|_| following)
                .map_or_else(Vec::new, |source| {
                    market.project_zones(source, bar.candle.close)
                }),
            profile: (chart.profile_levels && following)
                .then(|| market.profile_levels(self.settings.flow))
                .flatten(),
            profile_stale: trade_state != TradeState::Live,
        };
        let mut sources = Vec::new();
        if chart.higher_zones {
            sources.push(match higher {
                Some(source) if !references.zones.is_empty() => {
                    let retrying = matches!(
                        market.series_status[source.index()],
                        Status::Retrying | Status::Resyncing
                    );
                    tr_format!(
                        "{} 关键区{}",
                        "{} key zones{}",
                        source.name(),
                        if retrying {
                            tr!(" · 上次观测", " · last observed")
                        } else {
                            ""
                        }
                    )
                }
                Some(source) => {
                    let status = match market.series_status[source.index()] {
                        Status::Loading => tr!("加载中", "Loading"),
                        Status::Retrying | Status::Resyncing => tr!("同步中", "Syncing"),
                        _ => tr!("暂无已确认区域", "No confirmed zones"),
                    };
                    tr_format!(
                        "{} 关键区 · {status}",
                        "{} key zones · {status}",
                        source.name()
                    )
                }
                None => tr!(
                    "日线已是最高支持周期",
                    "Daily is the highest supported interval"
                )
                .into(),
            });
        }
        if chart.profile_levels {
            let coverage = references.profile.map_or(trade_state.label(), |levels| {
                match (references.profile_stale, levels.partial) {
                    (true, true) => tr!("上次观测 · 覆盖不足", "Last observed · partial coverage"),
                    (true, false) => tr!("上次观测", "Last observed"),
                    (false, true) => tr!("覆盖不足", "Partial coverage"),
                    _ => tr!("实时成交", "Live trades"),
                }
            });
            sources.push(tr_format!(
                "分布参考 · {} · 价值区目标 {}% · {coverage}",
                "Profile levels · {} · target value area {}% · {coverage}",
                self.settings.flow.profile_span.label(),
                self.settings.flow.profile_value_area,
            ));
        }
        let reference_status = (!sources.is_empty()).then(|| {
            if following {
                sources.join("  /  ")
            } else {
                tr!(
                    "回到最新后显示实时参考",
                    "Go live to see current reference levels"
                )
                .to_string()
            }
        });
        (references, reference_status)
    }

    fn pane(
        &self,
        pane: Pane,
        width: f32,
        pane_height: f32,
        linked: Option<&Rc<time_link::Links>>,
        effects: &WorkbenchEffects,
        cx: &mut Context<Self>,
    ) -> Div {
        let session = self.session.read(cx);
        let motion = match pane {
            Pane::Trend | Pane::Flow | Pane::Depth | Pane::Perpetual => effects.supporting,
            _ => effects.motion,
        };
        let panel = div()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(rgb(INK));
        let instrument = self.settings.instrument_for(pane);
        let pair = instrument.pair;
        let decimals = session
            .symbol_metadata(instrument)
            .map_or(instrument.pair.fallback_decimals(), |meta| {
                meta.price_decimals
            });
        if pane == Pane::Perpetual {
            let header = self.panel_header(pane, width, instrument.label(), cx);
            let data = self.perpetual.as_ref().map(|(feed, _)| &feed.read(cx).data);
            return panel.child(header).child(perpetual_panel::panel(
                data,
                pair,
                decimals,
                (width, pane_height),
                motion,
                perpetual_panel::Display {
                    timeline: liquidation_chart::Timeline::Live,
                    settings: self.settings.perpetual,
                },
                &self.liquidation_inspector,
            ));
        }
        let market = self.market(instrument).read(cx);
        let index = usize::from(pane == Pane::Trend);
        let interval = self.settings.period_for(pane);
        let bars = market.market[interval.index()].clone();
        let history_edge = market.history_edges[interval.index()];
        let can_load_history = market.can_load_history(interval);
        let status = market.series_status[interval.index()];
        let observed = market.series_time[interval.index()];
        let stage = feed_ui::Stage::from(status);
        let placeholders = feed_ui::delayed(market.created_at);
        let trades = market.trades.clone();
        let trade_state = market.trade_state;
        let trade_placeholders =
            market.trade_task.is_some() && feed_ui::delayed(market.trade_started_at);
        let depth_placeholders =
            market.depth_task.is_some() && feed_ui::delayed(market.depth_started_at);
        let depth = market.depth.clone();
        let depth_state = market.depth_state;
        let structure_preset = market.structure_preset(interval);
        let summary = if pane == Pane::Events {
            format!(
                "{} · {} · {}",
                instrument.label(),
                interval.name(),
                structure_preset.label()
            )
        } else if matches!(pane, Pane::Patterns | Pane::Signals) {
            format!("{} · {}", instrument.label(), interval.name())
        } else if matches!(pane, Pane::Chart | Pane::Trend)
            && structure_preset != Sensitivity::Standard
        {
            format!("{} · {}", instrument.label(), structure_preset.label())
        } else {
            instrument.label()
        };
        let saved_drawings = if matches!(pane, Pane::Chart | Pane::Trend)
            && self.settings.charts[index].manual_drawings
        {
            session
                .drawings
                .drawings(instrument)
                .map(|drawing| drawing.shape)
                .collect()
        } else {
            Vec::new()
        };
        let selected_event = self
            .live_selected
            .filter(|_| {
                matches!(pane, Pane::Chart | Pane::Trend)
                    && self.chart_views[index].is_event_pinned()
            })
            .filter(|_| interval == self.settings.event_interval)
            .filter(|_| instrument == self.settings.instrument_for(Pane::Events));
        let structure_cues = if pane == Pane::Chart {
            effects.chart_cues
        } else {
            [None; 3]
        };
        let alert = structure_cues[0].or_else(|| {
            (pane == Pane::Chart)
                .then(|| self.chart_structure_alert(market))
                .flatten()
        });
        let event_feedback = (pane == Pane::Events)
            .then(|| self.event_feedback(market))
            .flatten()
            .map(|(key, phase)| (key, phase, motion));
        let pinned = selected_event.or_else(|| alert.map(|(event, _)| event));
        let analysis_marker = self
            .analysis_pin
            .filter(|pin| {
                matches!(pane, Pane::Chart | Pane::Trend)
                    && self.chart_views[index].is_event_pinned()
                    && pin.instrument == instrument
                    && pin.interval == interval
            })
            .and_then(|pin| ChartMarker::from_analysis(pin, &bars));
        let phase = structure_cues[0]
            .filter(|_| selected_event.is_none())
            .map(|(_, at)| feedback_phase(at))
            .filter(|phase| *phase < 1.);
        let flow_feedback = (matches!(pane, Pane::Chart | Pane::Trend)
            && self.dock.contains(Pane::Signals)
            && motion.enabled()
            && self.settings.instrument_for(Pane::Signals) == instrument
            && self.chart_views[index].end.is_none()
            && status == Status::Live
            && trade_state == TradeState::Live
            && selected_event.is_none()
            && analysis_marker.is_none()
            && phase.is_none())
        .then(|| {
            self.flow_watch
                .feedback(instrument, interval, Instant::now())
        })
        .flatten()
        .and_then(|(signal, phase)| {
            ChartMarker::from_analysis(
                analysis_panels::Pin::for_signal(&signal, instrument, interval, structure_preset),
                &bars,
            )
            .map(|marker| (marker, phase))
        });
        let history = if pane == Pane::Events {
            market.event_history(interval, self.settings.event_kinds)
        } else {
            Vec::new()
        };
        let chart = self.settings.charts[index];
        let is_price_chart = matches!(pane, Pane::Chart | Pane::Trend);
        let best = (is_price_chart && chart.best_quotes).then(|| market.best_quotes());
        let clock = market.live_clocks[interval.index()];
        let last_price = (is_price_chart
            && chart.live_candle
            && self.chart_views[index].end.is_none()
            && status == Status::Live)
            .then(|| {
                let bar = bars.last()?;
                let trade = trades
                    .as_deref()
                    .filter(|_| trade_state == TradeState::Live)
                    .filter(|tape| {
                        tape.newest >= bar.time
                            && tape.newest.saturating_add(3_000)
                                >= clock.map_or(0, |(event, at)| {
                                    event.saturating_add(at.elapsed().as_millis() as u64)
                                })
                    })
                    .and_then(|tape| tape.last_price);
                Some(live_candle::Price {
                    value: trade.unwrap_or(bar.candle.close),
                    from_trade: trade.is_some(),
                    flash: market.candle_flashes[interval.index()],
                })
            })
            .flatten();
        let (references, reference_status) = match (pane, bars.last()) {
            (Pane::Chart | Pane::Trend, Some(bar)) => {
                self.live_chart_references(market, index, bar, decimals)
            }
            _ => Default::default(),
        };
        let panel = panel
            .child(self.panel_header(pane, width, summary, cx))
            .when_some(
                self.notice_seek.filter(|seek| {
                    matches!(pane, Pane::Chart | Pane::Trend)
                        && seek.pin.instrument == instrument
                        && seek.pin.interval == interval
                }),
                |panel, seek| {
                    panel.child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .text_size(px(10.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_color(rgb(if seek.failed { 0xffcb79 } else { MUTED }))
                                    .child(if seek.failed {
                                        tr_format!(
                                            "当前 K 线历史无法定位 {} {} 的提醒",
                                            "Candle history does not cover the alert at {} {}",
                                            date_label(seek.pin.time),
                                            display_clock(seek.pin.time, false)
                                        )
                                    } else {
                                        tr_format!(
                                            "正在查找 {} {} 的 K 线",
                                            "Looking up the candle at {} {}",
                                            date_label(seek.pin.time),
                                            display_clock(seek.pin.time, false)
                                        )
                                    }),
                            )
                            .child(
                                command_icon("dismiss-notice-seek", "", Icon::Close)
                                    .flex_shrink_0()
                                    .h(px(18.))
                                    .px_1()
                                    .tooltip(|_, cx| {
                                        cx.new(|_| {
                                            ToolHint(tr!("关闭定位提示", "Dismiss lookup notice"))
                                        })
                                        .into()
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.notice_seek = None;
                                        this.release_event_pins();
                                        this.live_selected = None;
                                        this.analysis_pin = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                },
            );
        if status == Status::Restricted {
            return panel.child(feed_ui::empty(
                stage,
                status.label(),
                tr!(
                    "当前市场的币安接口不可用",
                    "Binance feed unavailable for this market"
                ),
                false,
            ));
        }
        if pane == Pane::Depth {
            return panel.child(div().flex_1().min_h(px(0.)).child(depth_chart::panel(
                depth,
                depth_state,
                self.settings.depth,
                motion,
                depth_placeholders,
                &self.heatmap,
                cx,
            )));
        }
        if pane == Pane::Flow {
            return panel.child(div().flex_1().min_h(px(0.)).child(flow::live_panel(
                self.settings.flow,
                flow::LiveFlow {
                    tape: trades.as_deref(),
                    state: trade_state,
                    pair,
                    placeholders: trade_placeholders,
                    profile: &self.profile,
                    linked: linked.and_then(|plots| plots.handle(2)),
                    compact_height: pane_height < 145.,
                },
                motion,
                cx,
            )));
        }
        if pane == Pane::Patterns {
            return panel.child(analysis_panels::patterns(
                &bars,
                instrument,
                interval,
                self.settings.pattern_kinds,
                self.settings.pattern_rules,
                status,
                placeholders,
                decimals,
                self.analysis_pin,
                cx,
            ));
        }
        if pane == Pane::Signals {
            return panel.child(analysis_panels::signals(
                analysis_panels::SignalView {
                    bars: &bars,
                    tape: trades.as_deref(),
                    cache: &self.flow_signals,
                    instrument,
                    interval,
                    sensitivity: structure_preset,
                    unit: self.settings.signal_unit,
                    rules: self.settings.absorption_rules,
                    enabled: self.settings.signal_kinds,
                    trade_state,
                    price_status: status,
                    decimals,
                    selected: self.analysis_pin,
                    show_date: true,
                    feedback: (motion.enabled()
                        && status == Status::Live
                        && trade_state == TradeState::Live)
                        .then(|| {
                            self.flow_watch
                                .feedback(instrument, interval, Instant::now())
                        })
                        .flatten(),
                },
                cx,
            ));
        }
        let panel = panel.when(!bars.is_empty() && status != Status::Live, |panel| {
            let label = observed.map_or_else(
                || status.label().to_string(),
                |time| format!("{} · {}", status.label(), feed_ui::last_observation(time)),
            );
            panel.child(feed_ui::line(stage, label))
        });
        if pane == Pane::Events {
            return if bars.is_empty() {
                panel.child(feed_ui::empty(
                    stage,
                    status.label(),
                    tr!(
                        "等待所选周期的 K 线建立结构",
                        "Waiting for candles to establish market structure"
                    ),
                    placeholders,
                ))
            } else if history.is_empty() && self.live_selected.is_none() {
                panel.child(feed_ui::empty(
                    Stage::Waiting,
                    tr!("暂无匹配的结构事件", "No matching structure events"),
                    tr!(
                        "可从面板菜单调整结构周期和事件筛选",
                        "Use the panel menu to change the interval or event filters"
                    ),
                    false,
                ))
            } else {
                let status_height = if status == Status::Live { 0. } else { 22. };
                panel.child(live_events_panel(
                    &history,
                    self.live_selected,
                    pane_height - 30. - status_height,
                    decimals,
                    &self.event_scroll,
                    event_feedback,
                    cx,
                ))
            };
        }
        if matches!(pane, Pane::Chart | Pane::Trend)
            && let Some(bar) = bars.last()
        {
            let visible = self.chart_views[index].visible(&bars, self.settings.charts[index].bars);
            let navigation = self.chart_navigation(pane, width, cx);
            let history_notice =
                self.history_notice(pane, history_edge, can_load_history, visible.first <= 5, cx);
            let geometry: PlotBounds = Rc::new(Cell::new(None));
            let drawing_range = Rc::new(Cell::new(None));
            let drawing = self
                .drawing_draft
                .filter(|&(target, symbol, period, _)| {
                    target == pane && symbol == instrument && period == interval
                })
                .map(|(_, _, _, draft)| draft);
            let inspected_index = selected_event
                .and_then(|event| {
                    let duration = self.settings.charts[index].interval.duration();
                    let time = event.key.time / duration * duration;
                    bars.binary_search_by_key(&time, |bar| bar.time).ok()
                })
                .or_else(|| analysis_marker.as_ref().map(|marker| marker.bar));
            let inspected = inspected_index.map_or(*bar, |index| bars[index]);
            let detail = inspected.candle;
            let readout_time = format!("{} {}", display_clock(inspected.time, false), zone_label());
            let high_open = tr_format!(
                "开 {:.decimals$}  高 {:.decimals$}",
                "O {:.decimals$}  H {:.decimals$}",
                detail.open,
                detail.high
            );
            let low_close = tr_format!(
                "低 {:.decimals$}  收 {:.decimals$}",
                "L {:.decimals$}  C {:.decimals$}",
                detail.low,
                detail.close
            );
            let volume = tr_format!("量 {:.4} {}", "Vol {:.4} {}", detail.volume, pair.base());
            let readout_hint = format!("{readout_time}  {high_open}  {low_close}  {volume}");
            let chart = self.settings.charts[index];
            let picking_vwap = self.vwap_picker == Some((pane, instrument, interval));
            let anchor = chart.vwap_anchor;
            let anchored_line = anchor
                .filter(|anchor| anchor.matches(instrument, interval))
                .and_then(|anchor| anchor.line(&bars));
            let anchor_status = anchor.map(|anchor| {
                vwap_anchor_status(anchor, instrument, interval, anchored_line.as_ref())
            });
            let trade_vwap = chart.trade_vwap && chart.interval != Interval::D1;
            let executed_status = trade_vwap.then(|| {
                trades
                    .as_deref()
                    .and_then(trade_feed::Tape::vwap_summary)
                    .map_or_else(
                        || tr_format!("成交 VWAP · {}", "Trade VWAP · {}", trade_state.label()),
                        |(since, price)| {
                            tr_format!(
                                "成交 VWAP {price:.decimals$} · 从 {} {} 观测{}",
                                "Trade VWAP {price:.decimals$} · observed from {} {}{}",
                                display_clock(since, true),
                                zone_label(),
                                trades
                                    .as_ref()
                                    .filter(|_| trade_state != TradeState::Live)
                                    .map(|tape| format!(
                                        " · {} · {}",
                                        trade_state.label(),
                                        feed_ui::last_observation(tape.newest)
                                    ))
                                    .unwrap_or_default(),
                            )
                        },
                    )
            });
            let reference = self.reference(instrument, self.settings.charts[index].interval, cx);
            let following = self.chart_views[index].end.is_none();
            let headline = last_price.map_or(detail.close, |price| price.value);
            let source = inspected_index
                .map(|_| tr!("事件 K 线", "Event candle"))
                .or_else(|| {
                    last_price.map(|price| {
                        if price.from_trade {
                            tr!("实时报价线 · 成交", "Live price line · trades")
                        } else {
                            tr!("实时报价线 · K 线", "Live price line · candles")
                        }
                    })
                });
            let (candle_icon, candle_color, candle_status) = if inspected.closed {
                (
                    Icon::Closed,
                    MUTED,
                    if inspected_index.is_some() {
                        tr!("事件柱 · 已收盘", "Event bar · closed")
                    } else {
                        tr!("已收盘", "Closed")
                    }
                    .to_string(),
                )
            } else if inspected_index.is_some() {
                (
                    Icon::Pending,
                    0xffcb79,
                    tr!("事件柱 · 未收盘", "Event bar · open").to_string(),
                )
            } else {
                let status = clock
                    .filter(|_| last_price.is_some())
                    .map(|clock| {
                        tr_format!(
                            "未收盘 {}",
                            "Open {}",
                            live_candle::countdown(bar.time, interval, clock)
                        )
                    })
                    .unwrap_or_else(|| tr!("未收盘", "Open").to_string());
                (Icon::Pending, 0xffcb79, status)
            };
            return panel
                .child(
                    div()
                        .id(("live-chart-headline", pane.id()))
                        .px_3()
                        .pt_1()
                        .flex()
                        .flex_wrap()
                        .flex_shrink_0()
                        .items_center()
                        .gap_x_2()
                        .when(width < 260., |row| row.px_2().gap_x_1())
                        .child(
                            div()
                                .id(("headline-price", pane.id()))
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .text_size(px(17.))
                                .text_color(rgb(direction_color(headline - detail.open)))
                                .child(format!("{headline:.decimals$}"))
                                .tooltip({
                                    let hint = readout_hint.clone();
                                    move |_, cx| {
                                        let label = source.map_or_else(|| hint.clone(), |source| format!("{source} · {hint}"));
                                        cx.new(|_| DataHint(label.into())).into()
                                    }
                                }),
                        )
                        .when(inspected_index.is_some() || following || width >= 360., |row| {
                            row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_shrink_0()
                                    .gap_1()
                                    .whitespace_nowrap()
                                    .text_size(px(11.))
                                    .text_color(rgb(candle_color))
                                    .child(icon(candle_icon, candle_color, 13.))
                                    .child(candle_status),
                            )
                        })
                        .child(
                            div()
                                .id(("chart-detail-toggle", pane.id()))
                                .h(px(23.))
                                .px_2()
                                .flex().items_center().rounded_xs()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(rgb(if chart.show_details { ICE } else { MUTED }))
                                .cursor_pointer()
                                .hover(|button| button.bg(rgb(theme::HOVER)))
                                .child(if chart.show_details { tr!("收起详情", "Hide details") } else { tr!("详情", "Details") })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let settings = &mut this.settings.charts[index];
                                    settings.show_details = !settings.show_details;
                                    cx.notify();
                                })),
                        )
                        .child(navigation),
                )
                .when(chart.show_details, |panel| {
                    panel.child(
                        div()
                            .id(("chart-detail-strip", pane.id()))
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .pt_1()
                            .bg(rgb(PANEL))
                .child(
                    div()
                        .px_3()
                        .pb_1()
                        .id(("candle-summary", pane.id()))
                        .text_size(px(11.))
                        .text_color(rgb(MUTED))
                        .flex()
                        .flex_wrap()
                        .gap_x_2()
                        .child(readout_time)
                        .child(high_open)
                        .child(low_close)
                        .child(volume)
                        .when_some(source, |row, source| row.child(source))
                        .tooltip(move |_, cx| {
                            let label = readout_hint.clone().into();
                            cx.new(|_| DataHint(label)).into()
                        }),
                )
                .when_some(best, |panel, quote| {
                    let mut row = div()
                        .px_3()
                        .pb_1()
                        .text_size(px(10.))
                        .flex()
                        .flex_wrap()
                        .gap_x_2();
                    if let Some((quote, live)) = quote {
                        let format_price = |value: f64| {
                            let text = format!("{value:.decimals$}");
                            if decimals == 0 {
                                text
                            } else {
                                text.trim_end_matches('0').trim_end_matches('.').to_owned()
                            }
                        };
                        row = row
                            .child(
                                div()
                                    .text_color(rgb(UP))
                                    .child(tr_format!("买一 {}", "Bid {}", format_price(quote.bid))),
                            )
                            .child(
                                div()
                                    .text_color(rgb(DOWN))
                                    .child(tr_format!("卖一 {}", "Ask {}", format_price(quote.ask))),
                            )
                            .child(div().text_color(rgb(MUTED)).child(tr_format!(
                                "价差 {}{}", "Spread {}{}",
                                format_price(quote.ask - quote.bid),
                                if live { "" } else { tr!(" · 上次观测", " · last observed") }
                            )));
                    } else {
                        row = row.child(div().text_color(rgb(MUTED)).child(tr!("等待买一、卖一报价", "Waiting for best bid and ask")));
                    }
                    panel.child(row)
                })
                .when_some(reference_status, |panel, label| {
                    let detail = references.details();
                    panel.child(
                        div()
                            .id(("chart-reference-sources", pane.id()))
                            .px_3()
                            .pb_1()
                            .text_size(px(10.))
                            .text_color(rgb(MUTED))
                            .truncate()
                            .child(label)
                            .when(!detail.is_empty(), |row| {
                                row.tooltip(move |_, cx| {
                                    let detail = detail.clone();
                                    cx.new(|_| DataHint(detail.into())).into()
                                })
                            }),
                    )
                })
                .when_some(executed_status, |panel, status| {
                    panel.child(
                        div()
                            .px_3()
                            .pb_1()
                            .text_size(px(10.))
                            .text_color(rgb(VWAP_COLOR))
                            .truncate()
                            .child(status),
                    )
                })
                .when_some(anchor_status, |panel, status| {
                    panel.child(
                        div()
                            .id(("anchor-details", pane.id()))
                            .px_3()
                            .pb_1()
                            .text_size(px(10.))
                            .text_color(rgb(theme::CVD_COLOR))
                            .truncate()
                            .child(status.clone())
                            .tooltip(move |_, cx| {
                                cx.new(|_| DataHint(status.clone().into())).into()
                            }),
                    )
                })
                .child(
                    div().px_3().pb_1().flex().flex_wrap().gap_x_2().text_size(px(10.))
                        .children(Overlay::ALL.into_iter().zip(chart.overlays)
                            .filter(|(overlay, enabled)| *enabled && (*overlay != Overlay::Vwap || chart.interval != Interval::D1))
                            .map(|(overlay, _)| div().text_color(rgb(overlay.color())).child(chart.overlay_label(overlay)))),
                )
                    )
                })
                .when(picking_vwap, |panel| {
                    panel.child(
                        div()
                            .px_3()
                            .py_1()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .bg(rgb(theme::SELECTED))
                            .text_color(rgb(TEXT))
                            .child(tr!("点击 K 线设置锚点 · Esc 取消", "Click a candle to anchor · Esc Cancel")),
                    )
                })
                .when_some(drawing, |panel, draft| {
                    let count = draft.anchors.iter().flatten().count();
                    panel.child(div().px_3().pb_1().text_size(px(11.)).text_color(rgb(ICE))
                        .child(tr_format!("{} · {} · Esc 取消", "{} · {} · Esc Cancel", draft.tool.label(), draft.tool.prompt(count))))
                })
                .child(
                    div()
                        .id(("live-chart-viewport", pane.id()))
                        .flex_1()
                        .min_h(px(0.))
                        .relative()
                        .on_mouse_down(MouseButton::Left, {
                            let geometry = Rc::clone(&geometry);
                            let drawing_range = Rc::clone(&drawing_range);
                            let drawing_bars = drawing.map(|_| Arc::clone(&bars));
                            let pick_bars = picking_vwap.then(|| Arc::clone(&bars));
                            let anchor = PanAnchor {
                                end: bars[visible.last].time,
                                count: visible.count(),
                                following: self.chart_views[index].end.is_none(),
                            };
                            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                                let Some(bounds) = geometry.get() else {
                                    return;
                                };
                                let Some((_, width)) = chart_gesture_hit(bounds, event.position)
                                else {
                                    return;
                                };
                                if this.menu.is_some() || this.drag.is_some() {
                                    return;
                                }
                                cx.stop_propagation();
                                this.focus.focus(window);
                                if let Some(bars) = &drawing_bars {
                                    if let Some(range) = drawing_range.get()
                                        && let Some(layout) = chart_plot_layout(bounds, visible.count(), chart)
                                        && let Some(point) = drawing_anchor(
                                            &layout, event.position - bounds.origin, range, decimals,
                                            |i| bars[visible.first + i].time,
                                        )
                                    {
                                        this.place_drawing(point, cx);
                                    }
                                    return;
                                }
                                if let Some(bars) = &pick_bars {
                                    let relative = event.position - bounds.origin;
                                    if let Some(bar) = chart_plot_layout(bounds, visible.count(), chart)
                                        .and_then(|layout| layout.hovered_bar(relative.x.into(), relative.y.into()))
                                    {
                                        this.settings.charts[index].vwap_anchor = Some(anchored_vwap::Anchor {
                                            instrument,
                                            interval,
                                            time: bars[visible.first + bar].time,
                                            source: anchored_vwap::Source::Manual,
                                        });
                                        this.vwap_picker = None;
                                        cx.notify();
                                    }
                                    return;
                                }
                                this.scroll_pan[index] = 0.;
                                this.drag = Some(Drag::Chart {
                                    pane,
                                    start: event.position.x,
                                    anchor,
                                    spacing: bar_spacing(width, anchor.count),
                                });
                                cx.notify();
                            })
                        })
                        .on_scroll_wheel({
                            let geometry = Rc::clone(&geometry);
                            cx.listener(move |this, event: &gpui::ScrollWheelEvent, _, cx| {
                                let Some(bounds) = geometry.get() else {
                                    return;
                                };
                                let Some((x, width)) = chart_gesture_hit(bounds, event.position)
                                else {
                                    return;
                                };
                                if this.menu.is_some() || this.drag.is_some() {
                                    cx.stop_propagation();
                                    return;
                                }
                                let gap = event.delta.pixel_delta(px(38.));
                                let horizontal = f32::from(gap.x);
                                let vertical = f32::from(gap.y);
                                cx.stop_propagation();
                                if horizontal.abs() > vertical.abs() {
                                    this.scroll_chart_horizontally(pane, horizontal, width, cx);
                                } else if vertical.abs() >= 0.5 {
                                    this.scroll_pan[index] = 0.;
                                    this.zoom_chart(pane, (x - 8.) / (width - 16.), vertical, cx);
                                }
                            })
                        })
                        .child(plot_chart(
                            &bars,
                            flow_feedback.map(|(marker, _)| marker).or_else(|| pinned
                                .and_then(|event| ChartMarker::from_live(event, &bars, interval))
                                .map(|mut marker| {
                                    marker.analysis_pin = selected_event.is_some();
                                    marker
                                })
                                .or(analysis_marker)),
                            phase.filter(|_| pane == Pane::Chart).or(flow_feedback.map(|(_, phase)| phase)),
                            motion,
                            self.settings.charts[index],
                            PlotDisplay {
                                simulation: false,
                                panning: matches!(self.drag, Some(Drag::Chart { pane: target, .. }) if target == pane),
                                animation_time: None,
                                inspect: self.menu.is_none() && self.drag.is_none(),
                                units: pair.base().to_owned(),
                                decimals,
                                basis: reference
                                    .map(|(_, value)| (self.settings.change_basis, value)),
                                visible: Some(visible),
                                anchored_line,
                                picking_vwap,
                                trade_tape: if trade_vwap { trades } else { None },
                                geometry: Some(geometry),
                                linked: linked.and_then(|plots| plots.handle(index)),
                                references,
                                last_price,
                                companions: [structure_cues[1], structure_cues[2]].map(|cue| {
                                    cue.and_then(|(event, _)| ChartMarker::from_live(event, &bars, interval))
                                }),
                                structure_preset,
                                analysis_cache: Some(&self.chart_analysis[index]),
                                drawing_range: Some(drawing_range),
                                drawings: saved_drawings,
                                draft: drawing,
                            },
                        ))
                        .when_some(history_notice, |plot, note| plot.child(note)),
                );
        }
        panel.child(feed_ui::empty(
            stage,
            status.label(),
            tr!(
                "正在获取当前周期的近期 K 线",
                "Loading recent candles for this interval"
            ),
            placeholders,
        ))
    }

    fn column(
        &self,
        index: usize,
        width: f32,
        height: f32,
        linked: Option<&Rc<time_link::Links>>,
        effects: &WorkbenchEffects,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut column = div()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .relative();
        let heights = self.dock.row_heights(index, height);
        for (row, (&pane, &pane_height)) in self.dock.panes(index).iter().zip(&heights).enumerate()
        {
            if row > 0 {
                let upper = heights[row - 1];
                column = column.child(
                    div()
                        .h(px(GRIP))
                        .flex_shrink_0()
                        .w_full()
                        .bg(rgb(EDGE))
                        .cursor_ns_resize()
                        .hover(|style| style.bg(rgb(ICE)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                this.drag = Some(Drag::Rows {
                                    column: index,
                                    row: row - 1,
                                    start: event.position.y.into(),
                                    height: upper,
                                });
                                cx.notify();
                            }),
                        ),
                );
            }
            column = column.child(div().h(px(pane_height)).flex_shrink_0().child(self.pane(
                pane,
                width,
                pane_height,
                linked,
                effects,
                cx,
            )));
        }
        if let Some(slot) = self.drop_target.filter(|slot| slot.column == index) {
            let line = heights.iter().take(slot.before).sum::<f32>() + GRIP * slot.before as f32;
            column = column.child(
                div()
                    .absolute()
                    .top(px(line.min(height - 3.)))
                    .w_full()
                    .h(px(3.))
                    .bg(rgb(ICE)),
            );
        }
        column
    }

    fn anchored_vwap_menu(&self, pane: Pane, cx: &mut Context<Self>) -> Div {
        use anchored_vwap::{Anchor, Source};

        let index = usize::from(pane == Pane::Trend);
        let chart = self.settings.charts[index];
        let instrument = self.settings.instrument_for(pane);
        let interval = chart.interval;
        let market = self.market(instrument).read(cx);
        let bars = &market.market[interval.index()];
        let swing = anchored_vwap::latest_swing(bars, interval, market.structure_preset(interval));
        let cutoff = anchored_vwap::continuous_tail(bars, interval).first();
        let breakout = cutoff.and_then(|first| {
            market
                .event_history(interval, BREAKOUTS)
                .into_iter()
                .find(|event| event.key.time >= first.time)
                .map(|event| event.key.time)
        });
        let status = chart.vwap_anchor.map_or_else(
            || tr!("未设锚点", "No anchor").to_owned(),
            |anchor| {
                let line = anchor
                    .matches(instrument, interval)
                    .then(|| anchor.line(bars))
                    .flatten();
                vwap_anchor_status(anchor, instrument, interval, line.as_ref())
            },
        );
        let mut content = div()
            .flex()
            .flex_col()
            .child(strip(tr!("选择起算位置", "Select an anchor"), ""))
            .child(
                div()
                    .mx_3()
                    .py_2()
                    .text_color(rgb(theme::CVD_COLOR))
                    .child(status),
            );
        for (id, source, time, available, unavailable) in [
            (
                "vwap-swing",
                Source::Swing,
                swing,
                tr!("最近已确认摆动点", "Last confirmed swing"),
                tr!("暂无已确认摆动点", "No confirmed swing"),
            ),
            (
                "vwap-breakout",
                Source::Breakout,
                breakout,
                tr!("最近收盘突破", "Last confirmed breakout"),
                tr!("暂无收盘突破", "No confirmed breakout"),
            ),
        ] {
            content = if let Some(time) = time {
                content.child(menu_row(id, available, false).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.settings.charts[index].vwap_anchor = Some(Anchor {
                            instrument,
                            interval,
                            time,
                            source,
                        });
                        this.vwap_picker = None;
                        this.menu = None;
                        this.restore_menu_focus(window);
                        cx.notify();
                    },
                )))
            } else {
                content.child(
                    div()
                        .min_h(px(27.))
                        .pl(px(33.))
                        .flex()
                        .items_center()
                        .text_color(rgb(MUTED))
                        .child(unavailable),
                )
            };
        }
        content
            .when(!bars.is_empty(), |content| {
                content.child(menu_row("vwap-pick", tr!("在图上选择 K 线", "Pick a candle on the chart"), false).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.vwap_picker = Some((pane, instrument, interval));
                        this.drawing_draft = None;
                        this.menu = None;
                        this.restore_menu_focus(window);
                        this.focus.focus(window);
                        cx.notify();
                    }),
                ))
            })
            .when(chart.vwap_anchor.is_some(), |content| {
                content.child(menu_row("vwap-clear", tr!("清除锚点", "Clear anchor"), false).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.settings.charts[index].vwap_anchor = None;
                        this.vwap_picker = None;
                        cx.notify();
                    }),
                ))
            })
            .child(div().mx_3().mt_2().mb_3().text_size(px(11.)).text_color(rgb(MUTED))
                .child(tr!("从锚点累计 K 线典型价（高、低、收的均值）与成交量。锚点固定在当前品种和周期，遇到 K 线缺口时暂停计算。", "Accumulates typical price (the average of high, low and close) weighted by candle volume from the anchor. The anchor applies to this pair and interval. The line stops at the first gap.")))
    }

    fn structure_settings(
        &self,
        instrument: Instrument,
        interval: Interval,
        cx: &mut Context<Self>,
    ) -> Div {
        let session = self.session.read(cx);
        let current = session.preferences.structure_preset(instrument, interval);
        let watch = StructureWatch {
            instrument,
            interval,
        };
        let watched = session.preferences.structure_watches.contains(&watch);
        let save_failed = session.settings_write_failed;
        let parameters = current.parameters();
        use live_structure::StructureParameters;
        let threshold_row = |title: &'static str,
                             unit: &'static str,
                             values: &[u8],
                             selected: u8,
                             amend: fn(&mut StructureParameters, u8),
                             cx: &mut Context<Self>| {
            div().child(strip(title, unit)).child(div().flex().children(
                values.iter().copied().map(|value| {
                    let label = if unit == "%" {
                        format!("{:.2}", f64::from(value) / 100.)
                    } else {
                        value.to_string()
                    };
                    settings_tab((title, usize::from(value)), label, selected == value)
                        .h(px(26.))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                let mut current = session
                                    .preferences
                                    .structure_preset(instrument, interval)
                                    .parameters();
                                amend(&mut current, value);
                                session.set_structure_preset(
                                    instrument,
                                    interval,
                                    current.sensitivity(),
                                    cx,
                                );
                            });
                        }))
                }),
            ))
        };
        div()
            .flex()
            .flex_col()
            .child(strip(
                if matches!(current, Sensitivity::Custom(_)) {
                    tr!("结构灵敏度 · 自定义", "Structure sensitivity · custom")
                } else {
                    tr!("结构灵敏度", "Structure sensitivity")
                },
                format!("{} · {}", instrument.label(), interval.name()),
            ))
            .child(
                div()
                    .flex()
                    .children(Sensitivity::ALL.into_iter().enumerate().map(|(i, preset)| {
                        settings_tab(
                            ("structure-sensitivity", i),
                            preset.label(),
                            current == preset,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                session.set_structure_preset(instrument, interval, preset, cx)
                            });
                        }))
                    })),
            )
            .child(threshold_row(
                tr!("摆动点左右各需收盘", "Closed bars on each side of a swing"),
                tr!("根", "bars"),
                &StructureParameters::SWING_BARS,
                parameters.swing_bars,
                |p, value| p.swing_bars = value,
                cx,
            ))
            .child(threshold_row(
                tr!("关键区价格容差", "Zone price tolerance"),
                "%",
                &StructureParameters::ZONE_BPS,
                parameters.zone_bps,
                |p, value| p.zone_bps = value,
                cx,
            ))
            .child(threshold_row(
                tr!("收盘突破缓冲", "Breakout close buffer"),
                "%",
                &StructureParameters::BREAKOUT_BPS,
                parameters.breakout_bps,
                |p, value| p.breakout_bps = value,
                cx,
            ))
            .child(
                div()
                    .px_3()
                    .py_1()
                    .text_size(px(10.))
                    .text_color(rgb(MUTED))
                    .child(tr!("同市场、同交易对、同周期的窗口共用。选择「标准」恢复默认。", "Shared across windows for this market, pair and interval. Select Standard to reset.")),
            )
            .child(
                menu_row("watch-current-structure", tr!("持续关注此交易对和周期", "Keep watching this pair and interval"), watched).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.session.update(cx, |session, cx| {
                            session.set_structure_watch(watch, !watched, cx)
                        });
                    }),
                ),
            )
            .when(save_failed, |section| {
                section.child(
                    div()
                        .px_3()
                        .py_1()
                        .text_size(px(10.))
                        .text_color(rgb(0xffcb79))
                        .child(tr!("偏好保存失败 · 更改仅在本次运行有效", "Could not save preferences · changes apply to this session")),
                )
            })
    }

    fn chart_menu(&self, pane: Pane, section: ChartMenu, cx: &mut Context<Self>) -> (Div, Div) {
        let index = usize::from(pane == Pane::Trend);
        let settings = self.settings.charts[index];
        let navigation = div()
            .flex()
            .border_b(px(1.))
            .border_color(rgb(EDGE))
            .children(
                [
                    (ChartMenu::Style, tr!("图表", "Chart")),
                    (ChartMenu::Studies, tr!("指标", "Indicators")),
                    (ChartMenu::AnchoredVwap, tr!("锚定 VWAP", "Anchored VWAP")),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (page, label))| {
                    settings_tab(("chart-tab", i), label, section == page).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.menu = Some(Menu::Chart(pane, page));
                            cx.notify();
                        },
                    ))
                }),
            );
        let mut content = div().flex().flex_col();
        let content = match section {
            ChartMenu::AnchoredVwap => self.anchored_vwap_menu(pane, cx),
            ChartMenu::Style => {
                content = content
                    .child(self.structure_settings(
                        self.settings.instrument_for(pane),
                        settings.interval,
                        cx,
                    ))
                    .child(strip(tr!("显示和交互", "Display and interaction"), ""));
                let switches: [ChartSwitch; 13] = [
                    (
                        tr!("自动价格范围", "Auto price range"),
                        settings.auto_scale,
                        |s| s.auto_scale = !s.auto_scale,
                    ),
                    (tr!("网格", "Grid"), settings.grid, |s| s.grid = !s.grid),
                    (tr!("十字光标", "Crosshair"), settings.crosshair, |s| {
                        s.crosshair = !s.crosshair
                    }),
                    (
                        tr!("同步十字光标时间", "Link crosshair time"),
                        settings.link_crosshair,
                        |s| s.link_crosshair = !s.link_crosshair,
                    ),
                    (
                        tr!("最新价线与收盘提示", "Live price line and close cue"),
                        settings.live_candle,
                        |s| s.live_candle = !s.live_candle,
                    ),
                    (
                        tr!("买一、卖一与价差", "Best bid, ask and spread"),
                        settings.best_quotes,
                        |s| s.best_quotes = !s.best_quotes,
                    ),
                    (
                        tr!("市场状态带", "Market regime band"),
                        settings.regime,
                        |s| s.regime = !s.regime,
                    ),
                    (
                        tr!("已确认摆动点", "Confirmed swings"),
                        settings.swings,
                        |s| s.swings = !s.swings,
                    ),
                    (
                        tr!("标记内包与外包 K 线", "Mark inside and outside bars"),
                        settings.candle_patterns,
                        |s| s.candle_patterns = !s.candle_patterns,
                    ),
                    (
                        tr!("关键价格区域", "Key price zones"),
                        settings.zones,
                        |s| s.zones = !s.zones,
                    ),
                    (
                        tr!("高周期关键区", "Higher-interval zones"),
                        settings.higher_zones,
                        |s| s.higher_zones = !s.higher_zones,
                    ),
                    (
                        tr!("涨跌基准线", "Change baseline"),
                        settings.basis_line,
                        |s| s.basis_line = !s.basis_line,
                    ),
                    (
                        tr!("事件标记与动效", "Event markers and effects"),
                        settings.events,
                        |s| s.events = !s.events,
                    ),
                ];
                for (i, (label, enabled, change)) in switches.into_iter().enumerate() {
                    if i == switches.len() - 1 && pane == Pane::Trend {
                        break;
                    }
                    content =
                        content.child(menu_row(("chart-option", i), label, enabled).on_click(
                            cx.listener(move |this, _, _, cx| {
                                change(&mut this.settings.charts[index]);
                                if i == 0 {
                                    let instrument = this.settings.instrument_for(pane);
                                    let bars = this.market(instrument).read(cx).market
                                        [this.settings.charts[index].interval.index()]
                                    .clone();
                                    let settings = &mut this.settings.charts[index];
                                    settings.market_range =
                                        if !settings.auto_scale && !bars.is_empty() {
                                            let visible = this.chart_views[index]
                                                .visible(&bars, settings.bars);
                                            let (low, high) =
                                                bars[visible.first..=visible.last].iter().fold(
                                                    (f32::INFINITY, f32::NEG_INFINITY),
                                                    |(low, high), bar| {
                                                        (
                                                            low.min(bar.candle.low as f32),
                                                            high.max(bar.candle.high as f32),
                                                        )
                                                    },
                                                );
                                            Some(PriceRange::padded(low, high))
                                        } else {
                                            None
                                        };
                                }
                                cx.notify();
                            }),
                        ));
                }
                content.child(
                    menu_row(
                        "bar-window",
                        if settings.bars.is_some() {
                            tr!("显示最近 180 根", "Show last 180 bars")
                        } else {
                            tr!("显示最近 16 根", "Show last 16 bars")
                        },
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let chart = &mut this.settings.charts[index];
                        chart.bars = chart.bars.is_none().then_some(16);
                        this.chart_views[index].count = None;
                        cx.notify();
                    })),
                )
            }
            ChartMenu::Studies => {
                content = content.child(strip(
                    tr!("主图叠加", "Overlays"),
                    tr!("可多选", "Multiple selections"),
                ));
                for (i, overlay) in Overlay::ALL.into_iter().enumerate() {
                    if overlay == Overlay::Vwap && settings.interval == Interval::D1 {
                        continue;
                    }
                    content = content.child(
                        menu_row(
                            ("overlay", i),
                            settings.overlay_label(overlay),
                            settings.overlays[i],
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.charts[index].overlays[i] =
                                !this.settings.charts[index].overlays[i];
                            cx.notify();
                        })),
                    );
                }
                if settings.interval == Interval::D1 {
                    content = content.child(strip(
                        tr!("日内 VWAP", "Intraday VWAP"),
                        tr!("日内周期可用", "Intraday intervals only"),
                    ));
                } else {
                    content = content.child(
                        menu_row(
                            "trade-vwap",
                            tr!(
                                "成交 VWAP · UTC 日内观测",
                                "Trade VWAP · UTC intraday observation"
                            ),
                            settings.trade_vwap,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.charts[index].trade_vwap =
                                !this.settings.charts[index].trade_vwap;
                            cx.notify();
                        })),
                    );
                }
                content = content.child(
                    menu_row(
                        "profile-levels",
                        tr!("成交量分布关键价位", "Volume profile levels"),
                        settings.profile_levels,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings.charts[index].profile_levels =
                            !this.settings.charts[index].profile_levels;
                        cx.notify();
                    })),
                );
                if settings.overlays[Overlay::Bollinger as usize]
                    || settings.overlays[Overlay::Donchian as usize]
                {
                    content = content
                        .child(strip(
                            tr!("通道显示", "Channel display"),
                            tr!("布林带与唐奇安", "Bollinger and Donchian"),
                        ))
                        .child(
                            menu_row(
                                "channel-fill",
                                tr!("通道填充", "Channel fill"),
                                settings.channel_fill,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let chart = &mut this.settings.charts[index];
                                    chart.channel_fill = !chart.channel_fill;
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            menu_row(
                                "channel-midline",
                                tr!("通道中线", "Channel midline"),
                                settings.channel_midline,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let chart = &mut this.settings.charts[index];
                                    chart.channel_midline = !chart.channel_midline;
                                    cx.notify();
                                },
                            )),
                        );
                }
                content = content
                    .child(strip(
                        tr!("副图", "Studies"),
                        tr!("成交量独立", "Separate volume pane"),
                    ))
                    .child(
                        menu_row(
                            "independent-volume",
                            tr!("成交量", "Volume"),
                            settings.volume,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.charts[index].volume =
                                !this.settings.charts[index].volume;
                            cx.notify();
                        })),
                    );
                for (i, study) in Study::ALL.into_iter().enumerate() {
                    content = content.child(
                        menu_row(
                            ("study", i),
                            ChartSettings { study, ..settings }.study_label(),
                            settings.study == study,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.charts[index].study = study;
                            cx.notify();
                        })),
                    );
                }
                type PeriodControl = (
                    &'static str,
                    bool,
                    usize,
                    &'static [usize],
                    fn(&mut ChartSettings, usize),
                );
                let parameters: [PeriodControl; 7] = [
                    (
                        tr!("SMA 周期", "SMA period"),
                        settings.overlays[Overlay::Sma as usize],
                        settings.sma_period,
                        &[5, 10, 20, 50, 120],
                        |s, n| s.sma_period = n,
                    ),
                    (
                        tr!("EMA 周期", "EMA period"),
                        settings.overlays[Overlay::Ema as usize],
                        settings.ema_period,
                        &[5, 10, 20, 50, 120],
                        |s, n| s.ema_period = n,
                    ),
                    (
                        tr!("布林周期", "Bollinger period"),
                        settings.overlays[Overlay::Bollinger as usize],
                        settings.bollinger_period,
                        &[10, 14, 20, 30, 50],
                        |s, n| s.bollinger_period = n,
                    ),
                    (
                        tr!("唐奇安周期", "Donchian period"),
                        settings.overlays[Overlay::Donchian as usize],
                        settings.donchian_period,
                        &[10, 20, 30, 55, 120],
                        |s, n| s.donchian_period = n,
                    ),
                    (
                        tr!("ATR 周期", "ATR period"),
                        settings.study == Study::Atr,
                        settings.atr_period,
                        &[7, 14, 21, 28, 50],
                        |s, n| s.atr_period = n,
                    ),
                    (
                        tr!("RSI 周期", "RSI period"),
                        settings.study == Study::Rsi,
                        settings.rsi_period,
                        &[7, 14, 21, 28, 50],
                        |s, n| s.rsi_period = n,
                    ),
                    (
                        tr!("相对成交量周期", "Relative volume period"),
                        settings.study == Study::RelativeVolume,
                        settings.relative_volume_period,
                        &[10, 20, 30, 50, 120],
                        |s, n| s.relative_volume_period = n,
                    ),
                ];
                for (group, (label, enabled, current, values, set)) in
                    parameters.into_iter().enumerate()
                {
                    if enabled {
                        content = content.child(strip(label, tr!("根", "bars"))).child(
                            div().flex().children(values.iter().copied().map(|value| {
                                settings_tab(
                                    ("indicator-period", group * 128 + value),
                                    value.to_string(),
                                    current == value,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        set(&mut this.settings.charts[index], value);
                                        cx.notify();
                                    },
                                ))
                            })),
                        );
                    }
                }
                if settings.overlays[Overlay::Bollinger as usize] {
                    content = content
                        .child(strip(
                            tr!("布林带倍数", "Bollinger multiplier"),
                            tr!("标准差", "Std. dev."),
                        ))
                        .child(
                            div().flex().children(
                                ChartSettings::BOLLINGER_DEVIATIONS
                                    .into_iter()
                                    .map(|tenths| {
                                        settings_tab(
                                            ("bollinger-deviation", usize::from(tenths)),
                                            ChartSettings::deviation_label(tenths),
                                            settings.bollinger_deviation_tenths == tenths,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.settings.charts[index]
                                                    .bollinger_deviation_tenths = tenths;
                                                cx.notify();
                                            }),
                                        )
                                    }),
                            ),
                        );
                }
                if settings.study == Study::Rsi {
                    content =
                        content
                            .child(strip(
                                tr!("RSI 参考区间", "RSI reference band"),
                                tr!("下沿 / 上沿", "Lower / upper"),
                            ))
                            .child(div().flex().children(
                                RsiBand::ALL.into_iter().enumerate().map(|(i, band)| {
                                    settings_tab(
                                        ("rsi-band", i),
                                        band.label(),
                                        settings.rsi_band == band,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.settings.charts[index].rsi_band = band;
                                            cx.notify();
                                        },
                                    ))
                                }),
                            ));
                }
                if settings.study == Study::Macd {
                    content =
                        content
                            .child(strip(
                                tr!("MACD 参数", "MACD parameters"),
                                tr!("快线 / 慢线 / 信号线", "Fast / slow / signal"),
                            ))
                            .child(div().flex().children(
                                MacdPreset::ALL.into_iter().enumerate().map(|(i, preset)| {
                                    settings_tab(
                                        ("macd-preset", i),
                                        preset.label(),
                                        settings.macd_preset == preset,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.settings.charts[index].macd_preset = preset;
                                            cx.notify();
                                        },
                                    ))
                                }),
                            ));
                }
                content
            }
        };
        (navigation, content)
    }

    fn global_settings(&self, page: GlobalPage, cx: &mut Context<Self>) -> (Div, Div) {
        let prefs = self.session.read(cx).preferences.clone();
        let navigation = div()
            .flex()
            .border_b(px(1.))
            .border_color(rgb(EDGE))
            .children(
                [
                    (GlobalPage::General, tr!("常规", "General")),
                    (GlobalPage::Appearance, tr!("外观", "Appearance")),
                    (GlobalPage::Time, tr!("时区", "Time zone")),
                    (GlobalPage::Motion, tr!("动效", "Motion")),
                    (GlobalPage::Sound, tr!("声音", "Sound")),
                    (GlobalPage::Alerts, tr!("关注提醒", "Watches")),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (target, title))| {
                    settings_tab(("global-page", i), title, page == target).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.menu = Some(Menu::Settings(target));
                            cx.notify();
                        },
                    ))
                }),
            );
        let content = match page {
            GlobalPage::General => {
                let mut content = div().child(strip(tr!("界面语言", "Language"), ""));
                for language in Language::ALL {
                    content = content.child(
                        menu_row(
                            ("language", language as usize),
                            language.label(),
                            prefs.language == language,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                session.change_preferences(cx, |prefs| prefs.language = language)
                            });
                        })),
                    );
                }
                let mut content = content.child(strip(
                    tr!("新窗口默认布局", "Default layout for new windows"),
                    "",
                ));
                for (i, preset) in Preset::ALL.into_iter().enumerate() {
                    content = content.child(
                        menu_row(
                            ("workspace-layout", i),
                            preset.label(),
                            prefs.layout == preset,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                session.change_preferences(cx, |prefs| prefs.layout = preset)
                            });
                        })),
                    );
                }
                content
                    .child(strip(tr!("行情状态栏", "Feed status"), ""))
                    .child(
                        menu_row(
                            "exchange-time",
                            tr!("显示交易所更新时间", "Show exchange update time"),
                            prefs.show_exchange_time,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                session.change_preferences(cx, |prefs| {
                                    prefs.show_exchange_time = !prefs.show_exchange_time;
                                })
                            });
                        })),
                    )
                    .child(
                        menu_row(
                            "show-frame-rate",
                            tr!("显示绘制帧率", "Show render FPS"),
                            prefs.show_frame_rate,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                session.change_preferences(cx, |prefs| {
                                    prefs.show_frame_rate = !prefs.show_frame_rate;
                                })
                            });
                        })),
                    )
            }
            GlobalPage::Appearance => {
                let content = div().child(strip(
                    tr!("主题", "Theme"),
                    tr!("应用于所有窗口", "All windows"),
                ));
                let content =
                    Theme::ALL
                        .into_iter()
                        .enumerate()
                        .fold(content, |content, (i, theme)| {
                            let option =
                                menu_row(("theme", i), theme.label(), prefs.theme == theme)
                                    .child(
                                        div().flex().gap_1().ml_2().children(
                                            [
                                                INK,
                                                prefs.direction_palette.colors()[0],
                                                prefs.direction_palette.colors()[1],
                                                ICE,
                                            ]
                                            .into_iter()
                                            .map(
                                                |color| {
                                                    div()
                                                        .w(px(13.))
                                                        .h(px(13.))
                                                        .rounded_sm()
                                                        .border(px(1.))
                                                        .border_color(rgb(EDGE))
                                                        .bg(gpui::rgb(theme.color(color)))
                                                },
                                            ),
                                        ),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.session.update(cx, |session, cx| {
                                            session
                                                .change_preferences(cx, |prefs| prefs.theme = theme)
                                        });
                                    }));
                            content.child(option)
                        });
                content
                    .child(strip(
                        tr!("涨跌配色", "Up / down colors"),
                        tr!("价格图与涨跌幅", "Charts and price change"),
                    ))
                    .children(
                        DirectionPalette::ALL
                            .into_iter()
                            .enumerate()
                            .map(|(i, palette)| {
                                let option = menu_row(
                                    ("direction-palette", i),
                                    palette.label(),
                                    palette == prefs.direction_palette,
                                );
                                option
                                    .child(div().flex().gap_2().ml_2().children(
                                        palette.colors().into_iter().zip(["+", "−"]).map(
                                            |(color, sign)| {
                                                div()
                                                    .px_1()
                                                    .text_color(gpui::rgb(prefs.theme.color(color)))
                                                    .child(sign)
                                            },
                                        ),
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.session.update(cx, |session, cx| {
                                            session.change_preferences(cx, |prefs| {
                                                prefs.direction_palette = palette
                                            })
                                        });
                                    }))
                            }),
                    )
            }
            GlobalPage::Time => {
                let zone = prefs.display_zone;
                let label = zone.label();
                let stepper = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .children(
                        [
                            (-60, tr!("−1 小时", "−1 hour")),
                            (-15, tr!("−15 分钟", "−15 min")),
                        ]
                        .into_iter()
                        .map(|(step, label)| time_step(step, label, zone, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_center()
                            .text_color(rgb(ICE))
                            .child(label),
                    )
                    .children(
                        [
                            (15, tr!("+15 分钟", "+15 min")),
                            (60, tr!("+1 小时", "+1 hour")),
                        ]
                        .into_iter()
                        .map(|(step, label)| time_step(step, label, zone, cx)),
                    );
                div()
                    .child(strip(tr!("时间显示", "Time display"), tr!("应用于所有实时面板", "All live panels")))
                    .child(stepper)
                    .child(strip(tr!("常用偏移", "Common offsets"), ""))
                    .children([0, 480, 540, 330, -240, -300].into_iter().enumerate().map(
                        |(i, offset)| {
                            let next = DisplayZone::from_minutes(offset);
                            menu_row(("zone-preset", i), next.label(), next == zone).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.session.update(cx, |session, cx| {
                                        session.change_preferences(cx, |prefs| {
                                            prefs.display_zone = next
                                        })
                                    });
                                }),
                            )
                        },
                    ))
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .child(
                                tr!("时间轴、十字光标和行情时间即时更新。日开与日内 VWAP 以 UTC 划分。", "Updates chart times, crosshairs and feed times. Daily open and intraday VWAP use UTC."),
                            ),
                    )
            }
            GlobalPage::Motion => div()
                .child(strip(
                    tr!("图表动效", "Chart motion"),
                    tr!("小面板自动减弱", "Reduced in compact panels"),
                ))
                .child(
                    menu_row(
                        "motion-enabled",
                        tr!("开启图表动效", "Enable chart motion"),
                        prefs.motion.enabled(),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.update(cx, |session, cx| {
                            session.change_preferences(cx, |prefs| {
                                prefs.motion = prefs.motion.toggled()
                            })
                        });
                    })),
                )
                .child(strip(
                    tr!("声光演示", "Effects demo"),
                    tr!("独立窗口", "Separate window"),
                ))
                .child(
                    command_icon(
                        "preview-feedback",
                        tr!("打开声光演示", "Open effects demo"),
                        Icon::Play,
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.open_preview(window, cx))),
                ),
            GlobalPage::Alerts => self.structure_watch_settings(cx),
            GlobalPage::About => {
                div()
                    .px_4()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child(tr_format!(
                                "版本 {}",
                                "Version {}",
                                env!("CARGO_PKG_VERSION")
                            ))
                            .child(tr_format!(
                                "{} 许可证",
                                "{} License",
                                env!("CARGO_PKG_LICENSE")
                            )),
                    )
                    .child(div().text_size(px(13.)).child(tr!(
                        "用于实时观察数字货币价格行为和订单流的桌面工作台。",
                        "A desktop workspace for live crypto price action and order-flow analysis."
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                command_icon(
                                    "about-github",
                                    tr!("GitHub 项目", "GitHub project"),
                                    Icon::Link,
                                )
                                .tab_index(0)
                                .rounded_sm()
                                .bg(rgb(theme::SELECTED))
                                .text_color(rgb(ICE))
                                .focus(|style| style.bg(rgb(theme::HOVER)))
                                .on_click(|_, _, cx| cx.open_url(PROJECT_URL)),
                            )
                            .child(div().text_size(px(11.)).text_color(rgb(MUTED)).child(
                                PROJECT_URL.strip_prefix("https://").unwrap_or(PROJECT_URL),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.))
                            .child(
                                div()
                                    .text_color(rgb(MUTED))
                                    .child(tr!("联系邮箱", "Contact email")),
                            )
                            .child(
                                div()
                                    .id("about-contact")
                                    .tab_index(0)
                                    .rounded_sm()
                                    .py_1()
                                    .px_1()
                                    .text_color(rgb(ICE))
                                    .cursor_pointer()
                                    .focus(|style| style.bg(rgb(theme::HOVER)))
                                    .hover(|style| style.bg(rgb(theme::HOVER)))
                                    .child(CONTACT_EMAIL)
                                    .on_click(|_, _, cx| {
                                        cx.open_url(&format!("mailto:{CONTACT_EMAIL}"));
                                    }),
                            ),
                    )
            }
            GlobalPage::Sound => {
                let mut content = div().child(strip(tr!("提示音音色", "Alert sound"), ""));
                for (i, audio) in [Audio::Muted, Audio::Glass, Audio::Pulse]
                    .into_iter()
                    .enumerate()
                {
                    content = content.child(
                        menu_row(("audio-option", i), audio.label(), audio == prefs.audio)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session.update(cx, |session, cx| {
                                    session.change_preferences(cx, |prefs| prefs.audio = audio);
                                    #[cfg(any(target_os = "macos", target_os = "windows"))]
                                    session.preview_sound(cx);
                                });
                            })),
                    );
                }
                content
                    .child(strip(tr!("音量", "Volume"), ""))
                    .child(
                        div()
                            .min_h(px(36.))
                            .px_3()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(command("sound-down", "−").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.session.update(cx, |session, cx| {
                                        session.change_preferences(cx, |prefs| {
                                            prefs.volume = prefs.volume.saturating_sub(5);
                                        })
                                    });
                                },
                            )))
                            .child(
                                div()
                                    .w(px(39.))
                                    .text_color(rgb(MUTED))
                                    .child(format!("{}%", prefs.volume)),
                            )
                            .child(command("sound-up", "＋").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.session.update(cx, |session, cx| {
                                        session.change_preferences(cx, |prefs| {
                                            prefs.volume = (prefs.volume + 5).min(100);
                                        })
                                    });
                                },
                            ))),
                    )
                    .child(self.sound_preview_control(cx))
                    .child(strip(
                        tr!("结构事件提示音", "Structure alert sounds"),
                        tr!("图表与关注提醒", "Charts and watches"),
                    ))
                    .children(EVENT_TYPES.into_iter().enumerate().map(|(index, label)| {
                        let label = label.text();
                        menu_row(
                            ("structure-sound", index),
                            label,
                            prefs.structure_sound[index],
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                session.change_preferences(cx, |prefs| {
                                    prefs.structure_sound[index] = !prefs.structure_sound[index];
                                })
                            });
                        }))
                    }))
                    .child(strip(
                        tr!("订单流与永续提示音", "Order flow and perpetual alerts"),
                        "",
                    ))
                    .child(
                        menu_row(
                            "trade-sound",
                            tr!("大额成交提示音", "Large trades"),
                            prefs.trade_sound,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                session.change_preferences(cx, |prefs| {
                                    prefs.trade_sound = !prefs.trade_sound
                                })
                            });
                        })),
                    )
                    .child(
                        menu_row(
                            "flow-signal-sound",
                            tr!("订单流信号确认", "Confirmed order flow signals"),
                            prefs.flow_signal_sound,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                session.change_preferences(cx, |prefs| {
                                    prefs.flow_signal_sound = !prefs.flow_signal_sound
                                })
                            });
                        })),
                    )
                    .child(
                        menu_row(
                            "liquidation-sound",
                            tr!("大额强平", "Large liquidations"),
                            prefs.liquidation_sound,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                session.change_preferences(cx, |prefs| {
                                    prefs.liquidation_sound = !prefs.liquidation_sound
                                })
                            });
                        })),
                    )
            }
        };
        (navigation, content)
    }

    fn structure_watch_settings(&self, cx: &mut Context<Self>) -> Div {
        let session = self.session.read(cx);
        let watches = &session.preferences.structure_watches;
        let current = [Pane::Chart, Pane::Trend, Pane::Events]
            .into_iter()
            .find(|&pane| self.dock.contains(pane));
        let mut section = div().child(strip(
            tr!("关注的交易对和周期", "Watched pairs and intervals"),
            watches.len().to_string(),
        ));
        if let Some(pane) = current {
            let watch = StructureWatch {
                instrument: self.settings.instrument_for(pane),
                interval: self.settings.period_for(pane),
            };
            if !watches.contains(&watch) {
                section = section.child(
                    menu_row(
                        "add-current-watch",
                        tr_format!(
                            "关注 {} · {}",
                            "Watch {} · {}",
                            watch.instrument.label(),
                            watch.interval.name()
                        ),
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.update(cx, |session, cx| {
                            session.set_structure_watch(watch, true, cx)
                        });
                    })),
                );
            }
        }
        if watches.is_empty() {
            section = section.child(
                div()
                    .px_3()
                    .py_2()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(tr!(
                        "可从价格图或结构事件设置关注其他交易对和周期。",
                        "Add watches from the chart or structure event settings."
                    )),
            );
        }
        section
            .children(watches.iter().copied().enumerate().map(|(i, watch)| {
                let status = session
                    .watched_markets
                    .get(&watch.instrument)
                    .map_or(Status::Loading, |watched| {
                        watched.status[watch.interval.index()]
                    });
                let (glyph, color) = feed_ui::status_style(status);
                div()
                    .flex()
                    .items_center()
                    .min_h(px(32.))
                    .pl_3()
                    .pr_2()
                    .gap_2()
                    .border_b(px(1.))
                    .border_color(rgb(EDGE))
                    .child(div().flex_1().min_w(px(0.)).truncate().child(format!(
                        "{} · {}",
                        watch.instrument.label(),
                        watch.interval.name()
                    )))
                    .child(div().flex_shrink_0().text_size(px(10.)).child(status_label(
                        glyph,
                        color,
                        status.label(),
                    )))
                    .child(
                        div()
                            .id(("remove-structure-watch", i))
                            .flex_shrink_0()
                            .w(px(23.))
                            .h(px(23.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|row| row.bg(rgb(theme::HOVER)))
                            .child(icon(Icon::Close, MUTED, 13.))
                            .tooltip(|_, cx| cx.new(|_| ToolHint(tr!("取消关注", "Remove watch"))).into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.session.update(cx, |session, cx| {
                                    session.set_structure_watch(watch, false, cx)
                                });
                            })),
                    )
            }))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_size(px(11.))
                    .text_color(rgb(MUTED))
                    .child(tr!("切换或关闭图表后继续关注。声音由「声音」中的结构事件开关控制。", "Watches stay active when you switch or close charts. Configure their sounds in Sound.")),
            )
    }

    fn sound_preview_control(&self, cx: &mut Context<Self>) -> Div {
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = cx;
            div()
                .px_3()
                .py_2()
                .text_size(px(11.))
                .text_color(rgb(MUTED))
                .child(tr!(
                    "当前平台暂无音效输出",
                    "Sound is unavailable on this platform"
                ))
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            let session = self.session.read(cx);
            let prefs = &session.preferences;
            let state = session.sound_preview;
            let enabled = prefs.audio != Audio::Muted && prefs.volume > 0;
            let ready = enabled && state != SoundPreview::Playing;
            let button_color = if ready { ICE } else { MUTED };
            let message = if prefs.audio == Audio::Muted {
                tr!(
                    "已静音，请先选择音色",
                    "Muted. Choose an alert sound first."
                )
            } else if prefs.volume == 0 {
                tr!(
                    "音量为 0%，请先调高音量",
                    "Volume is at 0%. Raise it to preview."
                )
            } else {
                match state {
                    SoundPreview::Idle => "",
                    SoundPreview::Playing => tr!("播放中…", "Playing…"),
                    SoundPreview::Played => tr!("已播放", "Played"),
                    SoundPreview::Failed => tr!(
                        "播放失败，请检查系统声音输出后重试",
                        "Could not play sound. Check your system output and retry."
                    ),
                }
            };
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_3()
                .pb_2()
                .child(
                    div()
                        .id("sound-preview")
                        .px_3()
                        .h(px(27.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1()
                        .rounded_sm()
                        .text_color(rgb(button_color))
                        .child(icon(Icon::Play, button_color, 14.))
                        .child(tr!("试听", "Preview sound"))
                        .when(ready, |button| {
                            button
                                .bg(rgb(theme::SELECTED))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(theme::HOVER)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.session.update(cx, Session::preview_sound);
                                }))
                        }),
                )
                .child(
                    div()
                        .min_w(px(0.))
                        .whitespace_normal()
                        .text_size(px(11.))
                        .text_color(rgb(if state == SoundPreview::Failed {
                            0xffcb79
                        } else {
                            MUTED
                        }))
                        .child(message),
                )
        }
    }

    fn alert_inbox_menu(&self, panel: Div, cx: &mut Context<Self>) -> Div {
        let session = self.session.read(cx);
        let unread = session.alert_inbox.unread();
        let records = session.alert_inbox.entries();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .h(px(34.))
            .border_b(px(1.))
            .border_color(rgb(EDGE))
            .child(
                div()
                    .text_color(rgb(TEXT))
                    .child(tr!("结构提醒", "Structure alerts")),
            )
            .when(unread > 0, |header| {
                header.child(
                    command("alerts-read-all", tr!("全部已读", "Mark all read"))
                        .h(px(25.))
                        .px_2()
                        .text_size(px(11.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.session.update(cx, |session, cx| {
                                session.alert_inbox.read_all();
                                cx.notify();
                            });
                        })),
                )
            });
        panel
            .child(header)
            .when(session.alert_inbox.entries().next().is_none(), |menu| {
                menu.child(
                    div()
                        .px_3()
                        .py_3()
                        .text_size(px(11.))
                        .text_color(rgb(MUTED))
                        .child(tr!("暂无新的结构提醒", "No new structure alerts")),
                )
            })
            .children(records.map(|entry| {
                let alert_inbox::Notice {
                    instrument,
                    interval,
                    event,
                    ..
                } = entry.notice;
                let decimals = session
                    .symbol_metadata(instrument)
                    .map_or(instrument.pair.fallback_decimals(), |meta| {
                        meta.price_decimals
                    });
                let context = format!(
                    "{} · {} · {} {}",
                    instrument.label(),
                    interval.name(),
                    date_label(event.key.time),
                    display_clock(event.key.time, false)
                );
                let price = format!("{:.*}", decimals, event.price);
                div()
                    .id(("inbox-row", entry.id))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(46.))
                    .px_3()
                    .border_b(px(1.))
                    .border_color(rgb(EDGE))
                    .cursor_pointer()
                    .when(entry.unread, |row| row.bg(rgb(theme::SELECTED)))
                    .when(self.menu_cursor == Some(entry.id), |row| {
                        row.bg(rgb(theme::HOVER))
                            .border_l(px(1.))
                            .border_color(rgb(ICE))
                    })
                    .hover(|row| row.bg(rgb(theme::HOVER)))
                    .child(icon(live_event_icon(event), live_color(event), 14.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .gap_2()
                                    .text_size(px(11.))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_color(rgb(live_color(event)))
                                            .child(event.name()),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_color(rgb(if entry.unread {
                                                TEXT
                                            } else {
                                                MUTED
                                            }))
                                            .child(price),
                                    ),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(10.))
                                    .text_color(rgb(MUTED))
                                    .child(context.clone()),
                            ),
                    )
                    .tooltip(move |_, cx| {
                        cx.new(|_| {
                            DataHint(
                                tr_format!(
                                    "{context} {}\n{} · 事件价 {:.*} · 结构边界 {:.*} · 点击定位", "{context} {}\n{} · event price {:.*} · boundary {:.*} · click to locate",
                                    zone_label(),
                                    event.name(),
                                    decimals,
                                    event.price,
                                    decimals,
                                    event.boundary
                                )
                                .into(),
                            )
                        })
                        .into()
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.menu = None;
                        this.restore_menu_focus(window);
                        this.focus_notice(instrument, interval, event, cx);
                    }))
            }))
    }

    fn handle_alert_key(
        &mut self,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let entries: Vec<_> = self
            .session
            .read(cx)
            .alert_inbox
            .entries()
            .map(|entry| (entry.id, entry.notice))
            .collect();
        if entries.is_empty() {
            return false;
        }
        let selected = self
            .menu_cursor
            .and_then(|id| entries.iter().position(|entry| entry.0 == id));
        let last = entries.len() - 1;
        let index = match key.key.as_str() {
            "up" => selected.map_or(last, |i| i.checked_sub(1).unwrap_or(last)),
            "down" => selected.map_or(0, |i| (i + 1) % entries.len()),
            "home" => 0,
            "end" => last,
            "enter" | "space" => {
                let (_, notice) = entries[selected.unwrap_or(0)];
                self.menu = None;
                self.restore_menu_focus(window);
                self.focus_notice(notice.instrument, notice.interval, notice.event, cx);
                return true;
            }
            _ => return false,
        };
        self.menu_cursor = Some(entries[index].0);
        let offset = self.menu_scroll.offset();
        let height = self.menu_scroll.bounds().size.height;
        let top = px(38. + 46. * index as f32);
        let bottom = top + px(46.);
        let scroll = -offset.y;
        if index == 0 {
            self.menu_scroll.set_offset(point(offset.x, px(0.)));
        } else if top < scroll {
            self.menu_scroll.set_offset(point(offset.x, -top));
        } else if bottom > height + scroll {
            self.menu_scroll
                .set_offset(point(offset.x, height - bottom));
        }
        cx.notify();
        true
    }

    fn settings_dialog(
        &self,
        menu: Menu,
        viewport: gpui::Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (title, scope, height) = match menu {
            Menu::Chart(pane, page) => (
                tr_format!("图表设置 · {}", "Chart settings · {}", pane.title()),
                if page == ChartMenu::Style {
                    tr!(
                        "显示按面板 · 结构按品种周期",
                        "Display by panel · structure by pair and interval"
                    )
                } else {
                    tr!("仅应用于当前面板", "This panel only")
                },
                450.,
            ),
            Menu::Settings(GlobalPage::About) => {
                (tr!("关于趋弦", "About TrendChord").to_string(), "", 310.)
            }
            _ => (
                tr!("全局设置", "Settings").to_string(),
                tr!("应用于所有工作台窗口", "All workspace windows"),
                400.,
            ),
        };
        let (navigation, contents, scroll_id) = match menu {
            Menu::Chart(pane, page) => {
                let (navigation, contents) = self.chart_menu(pane, page, cx);
                (
                    navigation,
                    contents,
                    ("chart-settings-body", pane.id() * 2 + page as u32),
                )
            }
            Menu::Settings(page) => {
                let (navigation, contents) = self.global_settings(page, cx);
                (navigation, contents, ("global-settings-body", page as u32))
            }
            _ => return div(),
        };
        let scroll = window
            .with_id("settings-scroll", |window| {
                window.use_keyed_state(scroll_id, cx, |_, _| ScrollHandle::new())
            })
            .read(cx)
            .clone();
        let footer_label = match menu {
            Menu::Settings(GlobalPage::About) => "",
            Menu::Settings(_) if self.session.read(cx).settings_write_failed => {
                tr!(
                    "保存失败 · 更改仅在本次运行有效",
                    "Could not save · changes apply to this session"
                )
            }
            Menu::Settings(_) => tr!("设置自动保存", "Changes save automatically"),
            _ => tr!("更改即时生效", "Changes apply immediately"),
        };
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(474.).min(viewport.width - px(32.)))
                    .h(px(height).min(viewport.height - px(40.)))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .occlude()
                    .rounded_md()
                    .shadow_lg()
                    .bg(rgb(0x151b2a))
                    .border(px(1.))
                    .border_color(rgb(0x3b4860))
                    .child(
                        div()
                            .flex_shrink_0()
                            .h(px(53.))
                            .px_4()
                            .gap_2()
                            .flex()
                            .items_center()
                            .border_b(px(1.))
                            .border_color(rgb(EDGE))
                            .when(matches!(menu, Menu::Settings(_)), |header| {
                                header.child(logo(26.))
                            })
                            .child(div().flex_1().text_size(px(17.)).child(title))
                            .child(div().text_size(px(11.)).text_color(rgb(MUTED)).child(scope))
                            .child(
                                div()
                                    .id("settings-close")
                                    .w(px(30.))
                                    .h(px(29.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(0x26364d)))
                                    .tooltip(|_, cx| {
                                        cx.new(|_| ToolHint(tr!("关闭设置", "Close settings")))
                                            .into()
                                    })
                                    .child(icon(Icon::Close, MUTED, 15.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.menu = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(navigation.flex_shrink_0())
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h(px(0.))
                            .child(
                                div()
                                    .id(scroll_id)
                                    .flex_1()
                                    .min_h(px(0.))
                                    .overflow_y_scroll()
                                    .scrollbar_width(px(7.))
                                    .track_scroll(&scroll)
                                    .child(contents),
                            )
                            .child(scroll_indicator(scroll)),
                    )
                    .child(
                        div()
                            .h(px(44.))
                            .flex_shrink_0()
                            .px_4()
                            .flex()
                            .items_center()
                            .gap_2()
                            .border_t(px(1.))
                            .border_color(rgb(EDGE))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .text_size(px(11.))
                                    .text_color(rgb(MUTED))
                                    .child(footer_label),
                            )
                            .when(
                                matches!(menu, Menu::Settings(page) if page != GlobalPage::About),
                                |footer| {
                                    footer.child(
                                        command("settings-about", tr!("关于", "About"))
                                            .tab_index(0)
                                            .focus(|style| style.bg(rgb(theme::HOVER)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.menu = Some(Menu::Settings(GlobalPage::About));
                                                cx.notify();
                                            })),
                                    )
                                },
                            )
                            .child(
                                div()
                                    .id("settings-done")
                                    .px_3()
                                    .py_1()
                                    .bg(rgb(theme::SELECTED))
                                    .text_color(rgb(ICE))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(theme::HOVER)))
                                    .child(tr!("完成", "Done"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.menu = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
    }

    fn quick_choices(&self, menu: Menu) -> Vec<(QuickChoice, String, bool)> {
        match menu {
            Menu::Basis => ChangeBasis::ALL
                .into_iter()
                .map(|basis| {
                    let label = if basis == ChangeBasis::PreviousClose {
                        format!(
                            "{} · {}",
                            basis.label(),
                            self.settings.charts[0].interval.name()
                        )
                    } else {
                        basis.label().into()
                    };
                    (
                        QuickChoice::Basis(basis),
                        label,
                        basis == self.settings.change_basis,
                    )
                })
                .collect(),
            Menu::Layout => Preset::ALL
                .into_iter()
                .map(|preset| {
                    (
                        QuickChoice::Layout(preset),
                        preset.label().into(),
                        self.dock == preset.dock(),
                    )
                })
                .collect(),
            Menu::Panels => Pane::ALL
                .into_iter()
                .map(|pane| {
                    (
                        QuickChoice::TogglePane(pane),
                        pane.title().into(),
                        self.dock.contains(pane),
                    )
                })
                .chain([(
                    QuickChoice::DefaultLayout,
                    tr!("恢复默认布局", "Reset to default layout").into(),
                    false,
                )])
                .collect(),
            Menu::Period(pane) => {
                let current = self.settings.period_for(pane);
                let periods: &[Interval] = if pane == Pane::Signals {
                    &flow_signals::PERIODS
                } else {
                    &Interval::ALL
                };
                periods
                    .iter()
                    .copied()
                    .map(|interval| {
                        (
                            QuickChoice::Period(pane, interval),
                            interval.name().into(),
                            current == interval,
                        )
                    })
                    .collect()
            }
            Menu::ChartType(pane) => {
                let settings = self.settings.charts[usize::from(pane == Pane::Trend)];
                ChartType::ALL
                    .into_iter()
                    .map(|kind| {
                        (
                            QuickChoice::ChartType(pane, kind),
                            kind.label().into(),
                            settings.kind == kind,
                        )
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn restore_menu_focus(&mut self, window: &mut Window) {
        if let Some(focus) = self.menu_return_focus.take() {
            focus.focus(window);
        }
    }

    fn activate_quick_choice(
        &mut self,
        choice: QuickChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match choice {
            QuickChoice::Basis(basis) => self.settings.change_basis = basis,
            QuickChoice::Layout(preset) => self.apply_layout(preset.dock(), cx),
            QuickChoice::TogglePane(pane) => {
                self.dock.set_visible(pane, !self.dock.contains(pane));
                cx.notify();
                return;
            }
            QuickChoice::DefaultLayout => {
                let dock = self.session.read(cx).preferences.dock();
                self.apply_layout(dock, cx);
            }
            QuickChoice::Period(pane, interval) => {
                if pane == Pane::Patterns || pane == Pane::Signals {
                    if pane == Pane::Patterns {
                        self.settings.pattern_interval = interval;
                    } else {
                        self.settings.signal_interval = interval;
                    }
                    self.clear_analysis_pin(pane);
                    self.menu = None;
                    self.restore_menu_focus(window);
                    cx.notify();
                    return;
                }
                let index = usize::from(pane == Pane::Trend);
                if self.restore_evidence_view(index) {
                    self.live_selected = None;
                    self.analysis_pin = None;
                    self.notice_seek = None;
                }
                let settings = &mut self.settings.charts[index];
                if settings.interval != interval {
                    if self.chart_views[index].is_event_pinned() {
                        self.live_selected = None;
                    }
                    settings.interval = interval;
                    self.chart_views[index] = ChartView::default();
                    settings.market_range = None;
                    settings.auto_scale = true;
                }
            }
            QuickChoice::ChartType(pane, kind) => {
                self.settings.charts[usize::from(pane == Pane::Trend)].kind = kind;
            }
        }
        self.menu = None;
        self.restore_menu_focus(window);
        cx.notify();
    }

    fn handle_quick_key(
        &mut self,
        menu: Menu,
        key: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.modifiers.control || key.modifiers.alt || key.modifiers.platform {
            return false;
        }
        let choices = self.quick_choices(menu);
        if choices.is_empty() {
            return false;
        }
        let selected = self.menu_cursor.or_else(|| {
            if menu == Menu::Panels {
                None
            } else {
                choices.iter().position(|(_, _, selected)| *selected)
            }
        });
        let last = choices.len() - 1;
        let next = match key.key.as_str() {
            "tab" if key.modifiers.shift => {
                selected.map_or(last, |row| row.checked_sub(1).unwrap_or(last))
            }
            "up" => selected.map_or(last, |row| row.checked_sub(1).unwrap_or(last)),
            "down" | "tab" => selected.map_or(0, |row| (row + 1) % choices.len()),
            "home" => 0,
            "end" => last,
            "enter" | "space" => {
                self.activate_quick_choice(choices[selected.unwrap_or(0)].0, window, cx);
                return true;
            }
            _ => return false,
        };
        self.menu_cursor = Some(next);
        cx.notify();
        true
    }

    fn menu(&self, menu: Menu, viewport: gpui::Size<Pixels>, cx: &mut Context<Self>) -> Div {
        let menu_width = match menu {
            Menu::Pair(_) => 281.,
            Menu::AlertInbox => 344.,
            _ => 225.,
        };
        let mut popover = div()
            .flex()
            .flex_col()
            .w(px(menu_width).min(viewport.width - px(16.)))
            .py_1();
        let choices = self.quick_choices(menu);
        if !choices.is_empty() {
            if menu == Menu::Basis {
                popover = popover.child(strip(
                    tr!("涨跌基准", "Change baseline"),
                    tr!("当前工作台", "This workspace"),
                ));
            }
            return popover
                .children(choices.into_iter().enumerate().map(
                    |(row, (choice, label, selected))| {
                        menu_row(("quick-option", row), label, selected)
                            .when(self.menu_cursor == Some(row), |row| {
                                row.bg(rgb(theme::HOVER)).text_color(rgb(TEXT))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.activate_quick_choice(choice, window, cx)
                            }))
                    },
                ))
                .child(
                    div()
                        .px_3()
                        .py_1()
                        .border_t(px(1.))
                        .border_color(rgb(EDGE))
                        .text_size(px(10.))
                        .text_color(rgb(MUTED))
                        .child(tr!(
                            "↑↓ 移动　↵ 选择　Esc 关闭",
                            "↑↓ Navigate   ↵ Select   Esc Close"
                        )),
                );
        }
        match menu {
            Menu::AlertInbox => self.alert_inbox_menu(popover, cx),
            Menu::Pair(pane) => self.pair_menu(popover, pane, cx),
            Menu::Basis
            | Menu::Panels
            | Menu::Layout
            | Menu::Period(_)
            | Menu::ChartType(_)
            | Menu::Settings(_)
            | Menu::Chart(_, _) => unreachable!("rendered separately"),
            Menu::Flow => {
                let pair = if self.preview.is_some() {
                    Pair::BTC
                } else {
                    self.settings.instrument_for(Pane::Flow).pair
                };
                let unit = pair.base();
                let live_price = if self.preview.is_some() {
                    None
                } else {
                    self.market(self.settings.instrument_for(Pane::Flow))
                        .read(cx)
                        .trades
                        .as_deref()
                        .and_then(|tape| tape.last_price)
                };
                popover = popover.child(strip(tr!("订单流视图", "Order flow view"), ""));
                for (i, view) in FlowView::ALL.into_iter().enumerate() {
                    let active = self.settings.flow.view == view;
                    popover = popover.child(
                        menu_row(("flow-view", i), "", active)
                            .when(active, |row| {
                                row.bg(rgb(theme::SELECTED)).text_color(rgb(ICE))
                            })
                            .child(icon(view.icon(), if active { ICE } else { MUTED }, 15.))
                            .child(view.label())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.flow.view = view;
                                cx.notify();
                            })),
                    );
                }
                let view = self.settings.flow.view;
                if view != FlowView::Profile {
                    popover = popover.child(
                        menu_row(
                            "flow-time-link",
                            tr!("同步十字光标时间", "Link crosshair time"),
                            self.settings.flow.link_crosshair,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings.flow.link_crosshair = !this.settings.flow.link_crosshair;
                            cx.notify();
                        })),
                    );
                }
                if matches!(view, FlowView::Footprint | FlowView::Delta) {
                    popover = popover
                        .child(strip(tr!("成交聚合周期", "Trade aggregation interval"), ""))
                        .children(FlowSettings::INTERVALS.into_iter().enumerate().map(
                            |(i, interval)| {
                                menu_row(
                                    ("flow-interval", i),
                                    interval.name(),
                                    self.settings.flow.interval == interval,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.settings.flow.interval = interval;
                                        cx.notify();
                                    },
                                ))
                            },
                        ));
                }
                if view == FlowView::Delta {
                    let display = self.settings.flow.delta_display;
                    popover = popover
                        .child(strip(tr!("显示内容", "Display"), ""))
                        .child(div().flex().children(
                            DeltaDisplay::ALL.into_iter().enumerate().map(|(i, mode)| {
                                settings_tab(("delta-display", i), mode.label(), display == mode)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.settings.flow.delta_display = mode;
                                        cx.notify();
                                    }))
                            }),
                        ))
                        .child(strip(tr!("量差单位", "Delta unit"), ""))
                        .child(
                            div()
                                .flex()
                                .children(DeltaUnit::ALL.into_iter().enumerate().map(
                                    |(i, unit)| {
                                        let label = match unit {
                                            DeltaUnit::Base => {
                                                tr_format!("数量 {}", "Quantity {}", pair.base())
                                            }
                                            DeltaUnit::Quote => {
                                                tr!("成交额 USDT", "Notional USDT").into()
                                            }
                                        };
                                        settings_tab(
                                            ("delta-unit", i),
                                            label,
                                            self.settings.flow.delta_unit == unit,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.settings.flow.delta_unit = unit;
                                                cx.notify();
                                            }),
                                        )
                                    },
                                )),
                        );
                    if display.shows_cvd() {
                        popover = popover
                            .child(strip(tr!("累计量差起点", "CVD baseline"), "CVD"))
                            .children(CvdOrigin::ALL.into_iter().enumerate().map(|(i, origin)| {
                                menu_row(
                                    ("cvd-baseline", i),
                                    origin.label(),
                                    self.settings.flow.cvd_origin == origin,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.settings.flow.cvd_origin = origin;
                                        cx.notify();
                                    },
                                ))
                            }));
                    }
                }
                if matches!(view, FlowView::Footprint | FlowView::Profile) {
                    let distribution = view == FlowView::Profile;
                    let active_bucket = if distribution {
                        self.settings.flow.distribution_bucket()
                    } else {
                        self.settings.flow.bucket
                    };
                    popover = popover.child(strip(tr!("价格聚合", "Price grouping"), "USDT"));
                    for bucket in [10_u64, 25, 50, 100, 200] {
                        popover = popover.child(
                            menu_row(
                                ("flow-bucket", bucket as usize),
                                tick_label(pair.footprint_ticks(bucket, live_price)),
                                active_bucket == bucket,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let flow = &mut this.settings.flow;
                                    if distribution {
                                        flow.profile_bucket = Some(bucket);
                                    } else {
                                        flow.profile_bucket.get_or_insert(flow.bucket);
                                        flow.bucket = bucket;
                                    }
                                    cx.notify();
                                },
                            )),
                        );
                    }
                }
                if self.settings.flow.view == FlowView::Footprint {
                    popover = popover.child(
                        menu_row(
                            "diagonal-imbalance",
                            tr!("斜向失衡", "Diagonal imbalance"),
                            self.settings.flow.diagonal_imbalance,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings.flow.diagonal_imbalance =
                                !this.settings.flow.diagonal_imbalance;
                            cx.notify();
                        })),
                    );
                }
                if view == FlowView::Footprint && self.settings.flow.diagonal_imbalance {
                    popover = popover
                        .child(strip(tr!("失衡倍数", "Imbalance ratio"), ""))
                        .child(div().flex().children(
                            FlowSettings::IMBALANCE_RATIOS.into_iter().map(|ratio| {
                                settings_tab(
                                    ("flow-imbalance-ratio", ratio),
                                    match ratio {
                                        2 => "2×",
                                        3 => "3×",
                                        _ => "5×",
                                    },
                                    self.settings.flow.imbalance_ratio == ratio,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.settings.flow.imbalance_ratio = ratio;
                                        cx.notify();
                                    },
                                ))
                            }),
                        ))
                        .child(strip(
                            tr!("失衡最小成交额", "Minimum imbalance notional"),
                            "USDT",
                        ))
                        .children(FlowSettings::NOTIONAL.into_iter().map(|minimum| {
                            menu_row(
                                ("imbalance-notional", minimum),
                                minimum.to_string(),
                                self.settings.flow.imbalance_notional == minimum,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.settings.flow.imbalance_notional = minimum;
                                    cx.notify();
                                },
                            ))
                        }));
                }
                if view == FlowView::Bubbles {
                    popover = popover.child(strip(tr!("观察窗口", "Lookback"), "")).child(
                        div().flex().children(
                            [
                                (60, tr!("1 分钟", "1 min")),
                                (120, tr!("2 分钟", "2 min")),
                                (300, tr!("5 分钟", "5 min")),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (seconds, label))| {
                                settings_tab(
                                    ("bubble-span", i),
                                    label,
                                    self.settings.flow.bubble_seconds == seconds,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.settings.flow.bubble_seconds = seconds;
                                        cx.notify();
                                    },
                                ))
                            }),
                        ),
                    );
                    popover = popover.child(strip(
                        tr!("气泡最小成交量", "Minimum bubble size"),
                        unit.to_owned(),
                    ));
                    for (i, minimum) in [0.01_f64, 0.05, 0.1, 0.5].into_iter().enumerate() {
                        popover = popover.child(
                            menu_row(
                                ("bubble-size", i),
                                format!("{minimum:.2} {unit}"),
                                self.settings.flow.bubble_notional.is_none()
                                    && self.settings.flow.bubble_min == minimum,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.settings.flow.bubble_min = minimum;
                                    this.settings.flow.bubble_notional = None;
                                    cx.notify();
                                },
                            )),
                        );
                    }
                }
                if view == FlowView::Bubbles {
                    popover = popover
                        .child(strip(
                            tr!("气泡最小成交额", "Minimum bubble notional"),
                            "USDT",
                        ))
                        .children(FlowSettings::NOTIONAL.into_iter().map(|minimum| {
                            menu_row(
                                ("bubble-notional", minimum),
                                minimum.to_string(),
                                self.settings.flow.bubble_notional == Some(minimum),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.settings.flow.bubble_notional = Some(minimum);
                                    cx.notify();
                                },
                            ))
                        }));
                }
                if self.settings.flow.view == FlowView::Profile {
                    popover = popover
                        .child(strip(
                            tr!("观测区间", "Observation window"),
                            tr!("含当前柱", "Includes current bar"),
                        ))
                        .child(
                            div()
                                .flex()
                                .border_t(px(1.))
                                .border_color(rgb(EDGE))
                                .children(ProfileSpan::ALL.into_iter().enumerate().map(
                                    |(i, span)| {
                                        div()
                                            .id(("profile-span", i))
                                            .flex_1()
                                            .h(px(27.))
                                            .flex()
                                            .justify_center()
                                            .items_center()
                                            .text_size(px(11.))
                                            .cursor_pointer()
                                            .hover(|style| style.bg(rgb(0x202a3e)))
                                            .when(self.settings.flow.profile_span == span, |row| {
                                                row.bg(rgb(theme::SELECTED)).text_color(rgb(ICE))
                                            })
                                            .child(span.label())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.settings.flow.profile_span = span;
                                                cx.notify();
                                            }))
                                    },
                                )),
                        );
                    popover =
                        popover
                            .child(strip(
                                tr!("价值区比例", "Value area percentage"),
                                tr!("目标成交量", "Target volume"),
                            ))
                            .child(div().flex().children(
                                FlowSettings::VALUE_AREAS.into_iter().map(|percent| {
                                    settings_tab(
                                        ("profile-value-area", usize::from(percent)),
                                        format!("{percent}%"),
                                        self.settings.flow.profile_value_area == percent,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.settings.flow.profile_value_area = percent;
                                            cx.notify();
                                        },
                                    ))
                                }),
                            ));
                }
                popover
            }
            Menu::Events => {
                let current = self.settings.event_interval;
                popover
                    .child(strip(tr!("结构周期", "Structure interval"), ""))
                    .children(Interval::ALL.into_iter().map(|interval| {
                        menu_row(
                            ("event-period", interval.index()),
                            interval.name(),
                            current == interval,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.settings.event_interval != interval {
                                this.settings.event_interval = interval;
                                this.live_selected = None;
                                this.event_scroll.set_offset(Point::default());
                                this.release_event_pins();
                                cx.notify();
                            }
                        }))
                    }))
                    .child(self.structure_settings(
                        self.settings.instrument_for(Pane::Events),
                        current,
                        cx,
                    ))
                    .child(strip(
                        tr!("显示事件", "Visible events"),
                        tr!("可多选", "Multiple selections"),
                    ))
                    .children(EVENT_TYPES.into_iter().enumerate().map(|(i, label)| {
                        let label = label.text();
                        menu_row(("event-type", i), label, self.settings.event_kinds[i]).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.settings.event_kinds[i] = !this.settings.event_kinds[i];
                                if !this.settings.event_kinds[i]
                                    && this
                                        .live_selected
                                        .is_some_and(|event| event.key.category() == i)
                                {
                                    this.live_selected = None;
                                    this.release_event_pins();
                                }
                                this.event_scroll.set_offset(Point::default());
                                cx.notify();
                            }),
                        )
                    }))
            }
            Menu::Analysis(Pane::Patterns) => popover
                .child(strip(
                    tr!("形态筛选", "Pattern filters"),
                    tr!("已收盘", "Closed"),
                ))
                .children(candle_patterns::Pattern::ALL.into_iter().enumerate().map(
                    |(i, pattern)| {
                        menu_row(
                            ("pattern-filter", i),
                            pattern.label(),
                            self.settings.pattern_kinds[i],
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.pattern_kinds[i] = !this.settings.pattern_kinds[i];
                            this.clear_analysis_pin(Pane::Patterns);
                            cx.notify();
                        }))
                    },
                ))
                .child(analysis_panels::pattern_parameters(
                    self.settings.pattern_rules,
                    cx,
                )),
            Menu::Analysis(_) => popover
                .child(strip(
                    tr!("显示信号", "Visible signals"),
                    tr!("可多选", "Multiple selections"),
                ))
                .children(
                    [
                        tr!("CVD 背离", "CVD divergence"),
                        tr!("吸收候选", "Absorption candidate"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, label)| {
                        menu_row(("signal-filter", i), label, self.settings.signal_kinds[i])
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.signal_kinds[i] = !this.settings.signal_kinds[i];
                                this.clear_analysis_pin(Pane::Signals);
                                cx.notify();
                            }))
                    }),
                )
                .child(strip(tr!("CVD 比较口径", "CVD comparison unit"), ""))
                .child(
                    div().flex().children(
                        [
                            (DeltaUnit::Base, tr!("标的币", "Base asset")),
                            (DeltaUnit::Quote, "USDT"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, (unit, label))| {
                            settings_tab(
                                ("signal-unit", i),
                                label,
                                self.settings.signal_unit == unit,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if this.settings.signal_unit != unit {
                                        this.settings.signal_unit = unit;
                                        this.clear_analysis_pin(Pane::Signals);
                                    }
                                    cx.notify();
                                },
                            ))
                        }),
                    ),
                )
                .child(analysis_panels::absorption_parameters(
                    self.settings.absorption_rules,
                    cx,
                )),
            Menu::Drawings(pane) => {
                let index = usize::from(pane == Pane::Trend);
                let chart = self.settings.charts[index];
                let instrument = self.settings.instrument_for(pane);
                let session = self.session.read(cx);
                let tools = drawings::Tool::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(i, tool)| {
                        menu_row(("drawing-tool", i), tool.label(), false).on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.start_drawing(pane, tool, None, window, cx);
                            },
                        ))
                    });
                let saved =
                    session
                        .drawings
                        .drawings(instrument)
                        .rev()
                        .enumerate()
                        .map(|(i, drawing)| {
                            let label = format!(
                                "{} · {}",
                                drawing.shape.tool().label(),
                                flow::quantity_readout(drawing.shape.first_price())
                            );
                            div()
                                .flex()
                                .items_center()
                                .child(
                                    div().flex_1().min_w(px(0.)).child(
                                        menu_row(("redraw", i), label, false)
                                            .tooltip(|_, cx| {
                                                cx.new(|_| {
                                                    ToolHint(tr!(
                                                        "重画此标注",
                                                        "Redraw this annotation"
                                                    ))
                                                })
                                                .into()
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.start_drawing(
                                                    pane,
                                                    drawing.shape.tool(),
                                                    Some(drawing.id),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                                )
                                .child(
                                    div()
                                        .id(("delete-drawing", i))
                                        .w(px(30.))
                                        .h(px(28.))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|row| row.bg(rgb(theme::HOVER)))
                                        .child(icon(Icon::Close, MUTED, 12.))
                                        .tooltip(|_, cx| {
                                            cx.new(|_| {
                                                ToolHint(tr!(
                                                    "删除此标注",
                                                    "Delete this annotation"
                                                ))
                                            })
                                            .into()
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.session.update(cx, |session, cx| {
                                                if session.drawings.remove(instrument, drawing.id) {
                                                    session.drawings_write_failed =
                                                        session.drawings.save().is_err();
                                                    cx.notify();
                                                }
                                            });
                                            cx.notify();
                                        })),
                                )
                        });
                popover
                    .child(strip(
                        tr!("通道与标注", "Channels and drawings"),
                        instrument.pair.base().to_owned(),
                    ))
                    .child(
                        menu_row(
                            "auto-trend-channel",
                            tr!("自动趋势通道", "Automatic trend channel"),
                            chart.auto_channel,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.charts[index].auto_channel = !chart.auto_channel;
                            cx.notify();
                        })),
                    )
                    .child(
                        menu_row(
                            "show-manual-drawings",
                            tr!("显示手工标注", "Show manual drawings"),
                            chart.manual_drawings,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings.charts[index].manual_drawings = !chart.manual_drawings;
                            cx.notify();
                        })),
                    )
                    .child(strip(tr!("添加标注", "Add drawing"), ""))
                    .children(tools)
                    .when(
                        session.drawings.drawings(instrument).next().is_some(),
                        |row| {
                            row.child(strip(
                                tr!("已保存标注", "Saved drawings"),
                                tr!("点击重画", "Click to redraw"),
                            ))
                        },
                    )
                    .children(saved)
                    .when(session.drawings_write_failed, |row| {
                        row.child(strip(
                            tr!("标注未写入磁盘", "Could not save drawings"),
                            tr!("本窗口仍可查看", "Still available in this window"),
                        ))
                    })
            }
            Menu::Perpetual => {
                use liquidation_chart::Filter;
                use perpetual_panel::Settings;

                let settings = self.settings.perpetual;
                type Switch = (&'static str, bool, fn(&mut Settings));
                let switches: [Switch; 3] = [
                    (
                        tr!("持仓量走势", "Open interest trend"),
                        settings.interest_trend,
                        |s| s.interest_trend = !s.interest_trend,
                    ),
                    (
                        tr!("标记价相对指数", "Mark vs. index"),
                        settings.premium_trend,
                        |s| s.premium_trend = !s.premium_trend,
                    ),
                    (
                        tr!("强平时间轴与明细", "Liquidation timeline and details"),
                        settings.show_liquidations,
                        |s| s.show_liquidations = !s.show_liquidations,
                    ),
                ];
                popover = popover
                    .child(strip(
                        tr!("显示子图", "Visible charts"),
                        tr!("可多选", "Multiple selections"),
                    ))
                    .children(switches.into_iter().enumerate().map(
                        |(index, (label, enabled, toggle))| {
                            menu_row(("perpetual-section", index), label, enabled).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    toggle(&mut this.settings.perpetual);
                                    if !this.settings.perpetual.show_liquidations {
                                        this.liquidation_inspector.clear();
                                    }
                                    cx.notify();
                                }),
                            )
                        },
                    ));
                if settings.show_liquidations {
                    let filter = settings.liquidation_filter;
                    popover = popover
                        .child(strip(tr!("强平观察区间", "Liquidation lookback"), ""))
                        .child(
                            div()
                                .flex()
                                .children(Filter::WINDOWS.into_iter().map(|minutes| {
                                    settings_tab(
                                        ("liquidation-window", usize::from(minutes)),
                                        tr_format!("{minutes} 分钟", "{minutes} min"),
                                        filter.minutes == minutes,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if this.settings.perpetual.liquidation_filter.minutes
                                                != minutes
                                            {
                                                this.settings
                                                    .perpetual
                                                    .liquidation_filter
                                                    .minutes = minutes;
                                                this.liquidation_inspector.clear();
                                                cx.notify();
                                            }
                                        },
                                    ))
                                })),
                        )
                        .child(strip(
                            tr!("最小强平成交额", "Minimum liquidation notional"),
                            "USDT",
                        ))
                        .children(Filter::MINIMUMS.into_iter().map(|minimum| {
                            let label = if minimum == 0 {
                                tr!("不限", "No minimum").to_owned()
                            } else {
                                format!("≥ {minimum}")
                            };
                            menu_row(
                                ("liquidation-minimum", minimum as usize),
                                label,
                                filter.minimum_usdt == minimum,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if this.settings.perpetual.liquidation_filter.minimum_usdt
                                        != minimum
                                    {
                                        this.settings.perpetual.liquidation_filter.minimum_usdt =
                                            minimum;
                                        this.liquidation_inspector.clear();
                                        cx.notify();
                                    }
                                },
                            ))
                        }));
                }
                popover
            }
            Menu::Depth => {
                popover = popover.child(strip(tr!("盘口视图", "Order book view"), ""));
                for (i, view) in DepthView::ALL.into_iter().enumerate() {
                    let active = self.settings.depth.view == view;
                    popover = popover.child(
                        menu_row(("depth-view", i), "", active)
                            .when(active, |row| {
                                row.bg(rgb(theme::SELECTED)).text_color(rgb(ICE))
                            })
                            .child(icon(view.icon(), if active { ICE } else { MUTED }, 15.))
                            .child(view.label())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.depth.view = view;
                                cx.notify();
                            })),
                    );
                }
                match self.settings.depth.view {
                    DepthView::Ladder => {
                        popover = popover.child(strip(tr!("每侧显示档数", "Levels per side"), ""));
                        for rows in [8, 16, 24] {
                            popover = popover.child(
                                menu_row(
                                    ("depth-rows", rows),
                                    tr_format!("{rows} 档", "{rows} levels"),
                                    self.settings.depth.ladder_rows == rows,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.settings.depth.ladder_rows = rows;
                                        cx.notify();
                                    },
                                )),
                            );
                        }
                    }
                    DepthView::Heatmap => {
                        let heat_step = if self.preview.is_some() {
                            depth_feed::heat_step(Pair::BTC, None)
                        } else {
                            let instrument = self.settings.instrument_for(Pane::Depth);
                            let market = self.market(instrument).read(cx);
                            market.depth.as_ref().map_or_else(
                                || {
                                    depth_feed::heat_step(
                                        instrument.pair,
                                        market.quote.map(|quote| quote.last),
                                    )
                                },
                                |frame| frame.heat_step,
                            )
                        };
                        popover = popover
                            .child(strip(tr!("价格档距", "Price step"), "USDT"))
                            .children([1, 2, 4].into_iter().map(|multiplier| {
                                menu_row(
                                    ("heat-step", multiplier as usize),
                                    depth_feed::price_label(heat_step * multiplier),
                                    self.settings.depth.heat_multiplier == multiplier,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.settings.depth.heat_multiplier = multiplier;
                                        cx.notify();
                                    },
                                ))
                            }))
                            .child(strip(tr!("热力图窗口", "Heatmap window"), ""));
                        for seconds in [30_u64, 60, 90] {
                            popover = popover.child(
                                menu_row(
                                    ("heat-duration", seconds as usize),
                                    tr_format!("{seconds} 秒", "{seconds} s"),
                                    self.settings.depth.heat_seconds == seconds,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.settings.depth.heat_seconds = seconds;
                                        cx.notify();
                                    },
                                )),
                            );
                        }
                        popover = popover.child(
                            menu_row(
                                "heat-recalibrate",
                                tr!("按当前盘口重标色阶", "Rescale colors to current book"),
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.heatmap.recalibrate();
                                cx.notify();
                            })),
                        );
                    }
                }
                popover
            }
            Menu::Pane(pane) => popover
                .child(strip(pane.title(), ""))
                .when(self.preview.is_none(), |menu| {
                    menu.child(
                        menu_row("pane-pair", tr!("交易对与联动", "Pair and linking"), false)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_menu(Menu::Pair(Some(pane)), window, cx)
                            })),
                    )
                })
                .when(pane == Pane::Events && self.preview.is_none(), |menu| {
                    menu.child(
                        menu_row(
                            "event-settings",
                            tr!("结构事件设置", "Structure event settings"),
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.menu_scroll = ScrollHandle::new();
                            this.menu = Some(Menu::Events);
                            cx.notify();
                        })),
                    )
                })
                .when(
                    matches!(pane, Pane::Patterns | Pane::Signals) && self.preview.is_none(),
                    |menu| {
                        menu.child(
                            menu_row(
                                "analysis-settings",
                                if pane == Pane::Patterns {
                                    tr!("形态设置", "Pattern settings")
                                } else {
                                    tr!("信号设置", "Signal settings")
                                },
                                false,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.menu_scroll = ScrollHandle::new();
                                    this.menu = Some(Menu::Analysis(pane));
                                    cx.notify();
                                },
                            )),
                        )
                    },
                )
                .when(pane == Pane::Perpetual && self.preview.is_none(), |menu| {
                    menu.child(
                        menu_row(
                            "perpetual-settings",
                            tr!("永续监测设置", "Perpetual monitor settings"),
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.menu_scroll = ScrollHandle::new();
                            this.menu = Some(Menu::Perpetual);
                            cx.notify();
                        })),
                    )
                })
                .when(pane == Pane::Depth, |menu| {
                    menu.child(
                        menu_row(
                            "depth-settings",
                            tr!("盘口设置", "Order book settings"),
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.menu_scroll = ScrollHandle::new();
                            this.menu = Some(Menu::Depth);
                            cx.notify();
                        })),
                    )
                })
                .when(pane == Pane::Flow, |menu| {
                    menu.child(
                        menu_row(
                            "flow-settings",
                            tr!("订单流设置", "Order flow settings"),
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.menu_scroll = ScrollHandle::new();
                            this.menu = Some(Menu::Flow);
                            cx.notify();
                        })),
                    )
                })
                .when(matches!(pane, Pane::Chart | Pane::Trend), |menu| {
                    let index = usize::from(pane == Pane::Trend);
                    let volume = self.settings.charts[index].volume;
                    menu.child(
                        menu_row("quick-volume", tr!("成交量副图", "Volume pane"), volume)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings.charts[index].volume = !volume;
                                this.menu = None;
                                cx.notify();
                            })),
                    )
                    .when(self.preview.is_none(), |menu| {
                        menu.child(
                            menu_row(
                                "drawing-tools",
                                tr!("趋势通道与画线", "Trend channels and drawings"),
                                false,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.menu_scroll = ScrollHandle::new();
                                    this.menu = Some(Menu::Drawings(pane));
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .child(
                        menu_row("chart-settings", tr!("图表设置…", "Chart settings…"), false)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.menu = Some(Menu::Chart(pane, ChartMenu::Style));
                                cx.notify();
                            })),
                    )
                })
                .when(self.preview.is_none(), |menu| {
                    menu.child(
                        menu_row("detach", tr!("分离到新窗口", "Detach to new window"), false)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let mut dock = Dock::default();
                                for item in Pane::ALL {
                                    dock.set_visible(item, item == pane);
                                }
                                let mut settings = this.settings;
                                let instrument = settings.instrument_for(pane);
                                settings.pair = instrument.pair;
                                settings.market_kind = instrument.kind;
                                settings.pane_pairs = [None; Pane::ALL.len()];
                                settings.pane_market_kinds = [MarketKind::Spot; Pane::ALL.len()];
                                let workspace = Workspace::new(dock, settings);
                                match open_terminal(cx, this.session.clone(), workspace, true) {
                                    Ok(()) => this.dock.set_visible(pane, false),
                                    Err(error) => eprintln!("could not detach the pane: {error:#}"),
                                }
                                this.menu = None;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    menu_row("close-pane", tr!("关闭面板", "Close panel"), false).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.dock.set_visible(pane, false);
                            this.menu = None;
                            cx.notify();
                        }),
                    ),
                ),
        }
    }
}

impl gpui::EntityInputHandler for Terminal {
    fn text_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        actual: &mut Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let input = &self.pair_search;
        let range = input.byte_range(range);
        *actual = Some(input.utf16_offset(range.start)..input.utf16_offset(range.end));
        Some(input.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<gpui::UTF16Selection> {
        let input = &self.pair_search;
        let range = input.selection();
        Some(gpui::UTF16Selection {
            range: input.utf16_offset(range.start)..input.utf16_offset(range.end),
            reversed: input.caret < input.anchor,
        })
    }

    fn marked_text_range(
        &self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        let input = &self.pair_search;
        let range = input.marked.as_ref()?;
        Some(input.utf16_offset(range.start)..input.utf16_offset(range.end))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.pair_search.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(text, "\n" | "\r") {
            return;
        }
        let input = &mut self.pair_search;
        let marked = input.marked.take();
        self.pair_composition_committed = marked.is_some();
        let range = range
            .map(|range| input.byte_range(range))
            .or(marked)
            .unwrap_or_else(|| input.selection());
        input.anchor = range.start;
        input.caret = range.end;
        input.replace(text);
        self.pair_cursor = None;
        self.pair_page = 0;
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        selected: Option<std::ops::Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = &mut self.pair_search;
        let range = range
            .map(|range| input.byte_range(range))
            .or_else(|| input.marked.take())
            .unwrap_or_else(|| input.selection());
        let start = range.start;
        let available = 24_usize
            .saturating_sub(input.text.chars().count() - input.text[range.clone()].chars().count());
        let byte_len = text
            .char_indices()
            .nth(available)
            .map_or(text.len(), |(index, _)| index);
        input.text.replace_range(range, &text[..byte_len]);
        let end = start + byte_len;
        input.marked = (end > start).then_some(start..end);
        let offset = input.utf16_offset(start);
        let selected = selected
            .map(|range| input.byte_range(offset + range.start..offset + range.end))
            .unwrap_or(end..end);
        input.anchor = selected.start.min(end);
        input.caret = selected.end.min(end);
        self.pair_cursor = None;
        self.pair_page = 0;
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let input = &self.pair_search;
        let range = input.byte_range(range);
        let label = shape_label(window, input.text.clone().into(), TEXT, px(12.));
        Some(Bounds::from_corners(
            point(bounds.left() + label.x_for_index(range.start), bounds.top()),
            point(
                bounds.left() + label.x_for_index(range.end),
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.pair_search_bounds.get();
        if !bounds.contains(&position) {
            return None;
        }
        let input = &self.pair_search;
        let label = shape_label(window, input.text.clone().into(), TEXT, px(12.));
        let byte = label.closest_index_for_x(position.x - bounds.left());
        Some(input.utf16_offset(byte))
    }
}

impl Render for Terminal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.session.read(cx).preferences.language;
        if self.displayed_language != language {
            self.displayed_language = language;
            window.set_window_title(product_title());
        }
        if self.preview.is_some() {
            return self.render_preview(window, cx).into_any_element();
        }
        self.vwap_picker = self.vwap_picker.filter(|&(pane, instrument, interval)| {
            self.dock.contains(pane)
                && self.settings.instrument_for(pane) == instrument
                && self.settings.charts[usize::from(pane == Pane::Trend)].interval == interval
        });
        self.drawing_draft = self
            .drawing_draft
            .filter(|&(pane, instrument, interval, _)| {
                self.dock.contains(pane)
                    && self.settings.instrument_for(pane) == instrument
                    && self.settings.period_for(pane) == interval
            });
        if self.session.read(cx).preferences.show_frame_rate {
            self.performance.get_or_insert_with(|| Performance::new(cx));
        } else {
            self.performance = None;
        }
        if !self.dock.contains(Pane::Perpetual) {
            self.liquidation_inspector.clear();
        }
        self.refresh_markets(cx);
        self.heatmap.bind(
            (self.dock.contains(Pane::Depth) && self.settings.depth.view == DepthView::Heatmap)
                .then(|| self.settings.instrument_for(Pane::Depth)),
        );
        let flow = self.settings.flow;
        let flow_instrument = self.settings.instrument_for(Pane::Flow);
        let motion = self.session.read(cx).preferences.motion;
        if self.dock.contains(Pane::Flow)
            && flow.view == FlowView::Profile
            && let Some(market) = self
                .markets
                .get(&flow_instrument)
                .map(|(market, _)| market.read(cx))
            && let Some(tape) = market.trades.as_deref()
        {
            self.profile.observe(
                tape,
                flow_instrument,
                flow,
                market.trade_state == TradeState::Live && motion != Motion::Off,
                Instant::now(),
            );
        } else {
            self.profile = Default::default();
        }
        if !matches!(self.drag, Some(Drag::Columns { .. } | Drag::Rows { .. })) {
            let snapshot = self.workspace_snapshot(window, cx);
            Registry::record(cx, window.window_handle().window_id(), snapshot);
        }
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width).max(535.);
        let compact_toolbar = width < 850.;
        let height = (f32::from(viewport.height) - TOOLBAR_HEIGHT).max(1.);
        let [left, right] = self.dock.column_widths(width);
        let session = self.session.read(cx);
        let group = self.market(self.settings.instrument()).read(cx);
        let event_market = self
            .settings
            .instrument_for(if self.dock.contains(Pane::Events) {
                Pane::Events
            } else {
                Pane::Chart
            });
        let selected_market = self
            .markets
            .get(&event_market)
            .map_or(group, |(market, _)| market.read(cx));
        let chart_market = self
            .markets
            .get(&self.settings.instrument_for(Pane::Chart))
            .map_or(group, |(market, _)| market.read(cx));
        let effects = self.workbench_effects(chart_market, motion);
        let group_interval = self.settings.charts[0].interval;
        let group_index = group_interval.index();
        let group_status = group.series_status[group_index];
        let recovery = if group_status == Status::Live && motion.enabled() {
            group.series_recovery[group_index].phase(Instant::now())
        } else {
            None
        };
        let timestamp = group.series_time[group_index]
            .filter(|_| session.preferences.show_exchange_time)
            .map(|time| {
                if group_status == Status::Live {
                    format!(" · {} {}", display_clock(time, true), zone_label())
                } else {
                    format!(" · {}", feed_ui::last_observation(time))
                }
            })
            .unwrap_or_default();
        let group_label = if recovery.is_some() {
            tr!("已恢复实时", "Live feed restored")
        } else if group_status == Status::Restricted {
            tr!("工作台报价地区受限", "Workspace feed region-restricted")
        } else {
            group_status.label()
        };
        let data_status = format!("{group_label}{timestamp}");
        let (status_icon, status_color) = if recovery.is_some() {
            (Icon::Closed, UP)
        } else {
            feed_ui::status_style(group_status)
        };
        let local_notice = self
            .recent_notice
            .filter(|(instrument, interval, event, at)| {
                at.elapsed() < Duration::from_secs(4)
                    && self.markets.get(instrument).is_some_and(|(market, _)| {
                        let market = market.read(cx);
                        market.structure_preset(*interval) == event.key.preset
                            && market.series_status[interval.index()] == Status::Live
                    })
                    && [Pane::Chart, Pane::Trend, Pane::Events]
                        .into_iter()
                        .any(|pane| {
                            self.dock.contains(pane)
                                && self.settings.instrument_for(pane) == *instrument
                                && self.settings.period_for(pane) == *interval
                        })
            });
        let watched_notice = session
            .watched_notice
            .filter(|&(instrument, interval, event, at)| {
                at.elapsed() < Duration::from_secs(4)
                    && session
                        .preferences
                        .structure_watches
                        .contains(&StructureWatch {
                            instrument,
                            interval,
                        })
                    && session
                        .watched_markets
                        .get(&instrument)
                        .is_some_and(|watched| {
                            let market = watched.market.read(cx);
                            market.series_status[interval.index()] == Status::Live
                                && market.structure_preset(interval) == event.key.preset
                        })
            });
        let recent_notice = local_notice
            .into_iter()
            .chain(watched_notice)
            .max_by_key(|notice| notice.3);
        let unread_alerts = session.alert_inbox.unread();
        let flow_motion = self.dock.contains(Pane::Flow)
            && self.settings.flow.view != FlowView::Profile
            && self
                .markets
                .get(&self.settings.instrument_for(Pane::Flow))
                .is_some_and(|(market, _)| {
                    let market = market.read(cx);
                    market.trade_state == TradeState::Live
                        && market.trades.as_ref().is_some_and(|tape| {
                            tape.impacts(0., Instant::now())
                                .any(|(hit, _)| self.settings.flow.accepts_impact(hit.print))
                        })
                });
        let depth_motion = self.dock.contains(Pane::Depth)
            && self
                .markets
                .get(&self.settings.instrument_for(Pane::Depth))
                .map(|(market, _)| market.read(cx))
                .filter(|market| market.depth_state == depth_chart::State::Live)
                .and_then(|market| market.depth.as_deref())
                .and_then(|frame| frame.last_change)
                .is_some_and(|change| change.phase(Instant::now()).is_some());
        let animate = self
            .chart_structure_alert(chart_market)
            .is_some_and(|(_, time)| time.elapsed() < FINISH);
        let event_motion =
            self.dock.contains(Pane::Events) && self.event_feedback(selected_market).is_some();
        let candle_motion = self.live_price_charts(cx).any(|(market, interval)| {
            market.series_status[interval.index()] == Status::Live
                && market.candle_flashes[interval.index()]
                    .is_some_and(|(_, at)| at.elapsed() < live_candle::FLASH)
        });
        let liquidation_motion = self.settings.perpetual.show_liquidations
            && self.perpetual.as_ref().is_some_and(|(feed, _)| {
                feed.read(cx)
                    .data
                    .impacts(Instant::now())
                    .any(|(order, _)| self.settings.perpetual.liquidation_filter.accepts(order))
            });
        let signal_motion = self.dock.contains(Pane::Signals)
            && self
                .flow_watch
                .feedback(
                    self.settings.instrument_for(Pane::Signals),
                    self.settings.period_for(Pane::Signals),
                    Instant::now(),
                )
                .is_some();
        if (recovery.is_some()
            || animate
            || flow_motion
            || depth_motion
            || candle_motion
            || event_motion
            || liquidation_motion
            || signal_motion
            || self.profile.animating(Instant::now(), motion))
            && session.preferences.motion != Motion::Off
        {
            window.request_animation_frame();
        }
        let instrument = self.settings.instrument();
        let toolbar_decimals = session
            .symbol_metadata(instrument)
            .map_or(instrument.pair.fallback_decimals(), |meta| {
                meta.price_decimals
            });
        let interval = self.settings.charts[0].interval;
        let reference = self.reference(instrument, interval, cx);
        let change = reference.map(change_percent);
        let last = reference
            .map(|(last, _)| last)
            .or_else(|| group.quote.map(|quote| quote.last))
            .or_else(|| {
                group.market[interval.index()]
                    .last()
                    .map(|bar| bar.candle.close)
            })
            .filter(|_| !group.restricted());
        let linked = (self.menu.is_none() && self.drag.is_none() && self.vwap_picker.is_none())
            .then(|| {
                time_link::Links::new([Pane::Chart, Pane::Trend, Pane::Flow].map(|pane| {
                    let enabled = if pane == Pane::Flow {
                        self.settings.flow.link_crosshair
                            && self.settings.flow.view != FlowView::Profile
                    } else {
                        let chart = self.settings.charts[usize::from(pane == Pane::Trend)];
                        chart.crosshair && chart.link_crosshair
                    };
                    (enabled && self.dock.contains(pane))
                        .then(|| self.settings.instrument_for(pane))
                }))
            });
        let mut body = div().w_full().flex_1().min_h(px(0.)).flex().relative();
        if self.dock.is_empty() {
            body = body
                .items_center()
                .justify_center()
                .text_color(rgb(MUTED))
                .child(tr!(
                    "从「面板」菜单打开图表或事件栏",
                    "Open a chart or events from the Panels menu"
                ));
        } else {
            if left > 0. {
                body = body.child(self.column(0, left, height, linked.as_ref(), &effects, cx));
            }
            if left > 0. && right > 0. {
                body = body.child(
                    div()
                        .w(px(GRIP))
                        .h_full()
                        .flex_shrink_0()
                        .bg(rgb(EDGE))
                        .cursor_ew_resize()
                        .hover(|style| style.bg(rgb(ICE)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                this.drag = Some(Drag::Columns {
                                    offset: f32::from(event.position.x) - left,
                                });
                                cx.notify();
                            }),
                        ),
                );
            }
            if right > 0. {
                body = body.child(self.column(1, right, height, linked.as_ref(), &effects, cx));
            }
            if let Some(slot) = self
                .drop_target
                .filter(|slot| self.dock.panes(slot.column).is_empty())
            {
                body = body.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .w(px(72.))
                        .bg(rgba(0x63dcff30))
                        .when(slot.column == 0, |zone| zone.left_0())
                        .when(slot.column == 1, |zone| zone.right_0()),
                );
            }
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .overflow_hidden()
            .bg(rgb(INK))
            .text_color(rgb(TEXT))
            .text_size(px(13.))
            .track_focus(&self.focus)
            .tab_group()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if matches!(this.menu, Some(Menu::Pair(_))) {
                    if this.pair_search.marked.is_some() {
                        return;
                    }
                    if key.key != "enter" {
                        this.pair_composition_committed = false;
                    }
                }
                let plain_tab = key.key == "tab"
                    && !key.modifiers.control
                    && !key.modifiers.platform
                    && !key.modifiers.alt;
                let handled = if key.key == "escape" {
                    this.menu = None;
                    this.restore_menu_focus(window);
                    this.vwap_picker = None;
                    this.drawing_draft = None;
                    this.drag = None;
                    this.drop_target = None;
                    cx.notify();
                    true
                } else if let Some(menu) = this.menu {
                    let navigation = match menu {
                        Menu::Pair(_) if key.key == "enter" => true,
                        Menu::Pair(pane) => this.handle_pair_key(pane, key, cx),
                        _ if matches!(key.key.as_str(), "enter" | "space") => return,
                        Menu::AlertInbox => this.handle_alert_key(key, window, cx),
                        _ => this.handle_quick_key(menu, key, window, cx),
                    };
                    navigation || plain_tab
                } else if plain_tab {
                    if key.modifiers.shift {
                        window.focus_prev();
                    } else {
                        window.focus_next();
                    }
                    true
                } else {
                    false
                };
                if handled {
                    cx.stop_propagation();
                    window.prevent_default();
                }
            }))
            .on_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, window, cx| {
                let key = &event.keystroke;
                let handled = match (this.menu, key.key.as_str()) {
                    (Some(Menu::Pair(pane)), "enter") => {
                        if this.pair_search.marked.is_some()
                            || std::mem::take(&mut this.pair_composition_committed)
                        {
                            return;
                        }
                        this.handle_pair_key(pane, key, cx)
                    }
                    (Some(Menu::Pair(_)), _) => false,
                    (Some(Menu::AlertInbox), "enter" | "space") => {
                        this.handle_alert_key(key, window, cx)
                    }
                    (Some(menu), "enter" | "space") => this.handle_quick_key(menu, key, window, cx),
                    _ => false,
                };
                if handled {
                    if this.menu.is_none() {
                        this.restore_menu_focus(window);
                    }
                    cx.stop_propagation();
                    window.prevent_default();
                }
            }))
            .on_mouse_move(
                cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.pointer_moved(event.position, width, height, cx);
                    } else if this.drag.take().is_some() {
                        this.drop_target = None;
                        cx.notify();
                    } else if this.menu.is_none()
                        && this.settings.charts.iter().any(|chart| chart.crosshair)
                    {
                        cx.notify();
                    }
                }),
            )
            .capture_any_mouse_up(cx.listener(move |this, event: &gpui::MouseUpEvent, _, cx| {
                if event.button != MouseButton::Left {
                    return;
                }
                if matches!(
                    this.drag,
                    Some(Drag::Chart { .. } | Drag::Columns { .. } | Drag::Rows { .. })
                ) {
                    this.pointer_moved(event.position, width, height, cx);
                }
                let drag = this.drag.take();
                let target = this.drop_target.take();
                if let Some(Drag::Pane { pane, .. }) = drag
                    && target.is_some()
                    && let Some(slot) = this.dock.slot_at(
                        f32::from(event.position.x),
                        f32::from(event.position.y) - TOOLBAR_HEIGHT,
                        width,
                        height,
                    )
                {
                    this.dock.move_to(pane, slot);
                }
                if drag.is_some() {
                    cx.notify();
                }
            }))
            .child(
                div()
                    .h(px(TOOLBAR_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .border_b(px(1.))
                    .border_color(rgb(EDGE))
                    .bg(rgb(PANEL))
                    .child(
                        div()
                            .px_3()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .when(width < 600., |brand| brand.px_2())
                            .child(logo(24.))
                            .when(width >= 600., |brand| {
                                brand.child(
                                    div()
                                        .text_size(px(14.))
                                        .text_color(rgb(TEXT))
                                        .child(product_name()),
                                )
                            }),
                    )
                    .child(menu_trigger(
                        command("work-pair", "")
                            .gap_1()
                            .flex_shrink_0()
                            .when(compact_toolbar, |button| button.px_2())
                            .child(instrument.label())
                            .child(icon(Icon::Chevron, MUTED, 10.)),
                        Menu::Pair(None),
                        cx,
                    ))
                    .child(menu_trigger(
                        command("work-basis", "")
                            .gap_1()
                            .flex_shrink_0()
                            .when(compact_toolbar, |button| button.px_2())
                            .child(
                                div()
                                    .text_color(rgb(MUTED))
                                    .child(self.settings.change_basis.short_label(interval)),
                            )
                            .child(
                                div()
                                    .text_color(rgb(direction_color(change.unwrap_or(0.))))
                                    .child(change.map_or_else(|| "—".into(), change_label)),
                            )
                            .child(icon(Icon::Chevron, MUTED, 9.)),
                        Menu::Basis,
                        cx,
                    ))
                    .when(width >= 700., |toolbar| {
                        toolbar.child(div().px_2().text_color(rgb(TEXT)).child(last.map_or_else(
                            || "—".into(),
                            |price| format!("{price:.toolbar_decimals$}"),
                        )))
                    })
                    .child(
                        div()
                            .id("toolbar-feed-status")
                            .flex_1()
                            .min_w(px(13.))
                            .h_full()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when_some(recovery, |status, phase| {
                                status.bg(tint(UP, (42. * (1. - phase)) as u8))
                            })
                            .child(icon(status_icon, status_color, 13.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h_full()
                                    .child(measured_caption(
                                        [data_status.clone().into(), group_label.into()],
                                        status_color,
                                    )),
                            )
                            .tooltip(move |_, cx| {
                                let label = data_status.clone().into();
                                cx.new(|_| DataHint(label)).into()
                            }),
                    )
                    .when_some(
                        recent_notice,
                        |toolbar, (instrument, interval, event, _)| {
                            toolbar.child(
                                div()
                                    .id("toolbar-structure-notice")
                                    .flex_shrink_0()
                                    .px_2()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_size(px(10.))
                                    .cursor_pointer()
                                    .hover(|notice| notice.bg(rgb(theme::HOVER)))
                                    .child(icon(live_event_icon(event), live_color(event), 13.))
                                    .when(width >= 1_120., |notice| {
                                        notice.text_color(rgb(live_color(event))).child(format!(
                                            "{} {} · {}",
                                            instrument.pair.base(),
                                            interval.name(),
                                            event.name()
                                        ))
                                    })
                                    .tooltip(move |_, cx| {
                                        cx.new(|_| {
                                            DataHint(
                                                tr_format!(
                                                    "{} · {} · {}\n{} · 点击定位",
                                                    "{} · {} · {}\n{} · click to locate",
                                                    instrument.label(),
                                                    interval.name(),
                                                    display_clock(event.key.time, false),
                                                    event.name()
                                                )
                                                .into(),
                                            )
                                        })
                                        .into()
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.focus_notice(instrument, interval, event, cx)
                                    })),
                            )
                        },
                    )
                    .when_some(self.performance.as_ref(), |toolbar, performance| {
                        toolbar.child(performance.label(width < 900.))
                    })
                    .child(menu_trigger(
                        command("alert-inbox", "")
                            .flex_shrink_0()
                            .gap_1()
                            .when(compact_toolbar, |button| button.px_2())
                            .child(icon(
                                Icon::Alerts,
                                if unread_alerts > 0 { ICE } else { MUTED },
                                15.,
                            ))
                            .when(unread_alerts > 0, |button| {
                                button.child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(rgb(ICE))
                                        .child(unread_alerts.to_string()),
                                )
                            })
                            .tooltip(move |_, cx| {
                                cx.new(|_| {
                                    DataHint(
                                        tr_format!(
                                            "结构提醒 · {unread_alerts} 条未读",
                                            "Structure alerts · {unread_alerts} unread"
                                        )
                                        .into(),
                                    )
                                })
                                .into()
                            }),
                        Menu::AlertInbox,
                        cx,
                    ))
                    .child(menu_trigger(
                        command_icon(
                            "layout",
                            if width >= 600. {
                                tr!("布局", "Layout")
                            } else {
                                ""
                            },
                            Icon::Layout,
                        )
                        .flex_shrink_0()
                        .when(compact_toolbar, |button| button.px_2())
                        .tooltip(|_, cx| {
                            cx.new(|_| ToolHint(tr!("切换布局", "Switch layout")))
                                .into()
                        })
                        .child(icon(Icon::Chevron, MUTED, 10.)),
                        Menu::Layout,
                        cx,
                    ))
                    .child(menu_trigger(
                        command_icon(
                            "panels",
                            if width >= 600. {
                                tr!("面板", "Panels")
                            } else {
                                ""
                            },
                            Icon::Panels,
                        )
                        .flex_shrink_0()
                        .when(compact_toolbar, |button| button.px_2())
                        .tooltip(|_, cx| {
                            cx.new(|_| ToolHint(tr!("管理面板", "Manage panels")))
                                .into()
                        })
                        .child(icon(Icon::Chevron, MUTED, 10.)),
                        Menu::Panels,
                        cx,
                    ))
                    .child(
                        command_icon(
                            "new-window",
                            if width >= 820. {
                                tr!("新建窗口", "New window")
                            } else {
                                ""
                            },
                            Icon::NewWindow,
                        )
                        .flex_shrink_0()
                        .when(compact_toolbar, |button| button.px_2())
                        .tooltip(|_, cx| {
                            cx.new(|_| ToolHint(tr!("新建工作台窗口", "New workspace window")))
                                .into()
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.new_window(cx))),
                    )
                    .child(
                        command_icon(
                            "settings",
                            if width >= 650. {
                                tr!("全局设置", "Settings")
                            } else {
                                ""
                            },
                            Icon::Settings,
                        )
                        .flex_shrink_0()
                        .when(compact_toolbar, |button| button.px_2())
                        .tooltip(|_, cx| cx.new(|_| ToolHint(tr!("全局设置", "Settings"))).into())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_menu(Menu::Settings(GlobalPage::General), window, cx)
                        })),
                    ),
            )
            .child(body)
            .when_some(self.menu, |root, menu| {
                root.child(
                    div()
                        .id("menu-dismiss")
                        .absolute()
                        .inset_0()
                        .when(
                            matches!(menu, Menu::Settings(_) | Menu::Chart(_, _)),
                            |layer| layer.bg(rgba(0x060911b5)),
                        )
                        .occlude()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.menu = None;
                            this.restore_menu_focus(window);
                            cx.notify();
                        })),
                )
                .map(|root| {
                    if matches!(menu, Menu::Settings(_) | Menu::Chart(_, _)) {
                        root.child(self.settings_dialog(menu, viewport, window, cx))
                    } else {
                        let left_aligned = matches!(menu, Menu::Pair(None) | Menu::Basis);
                        let gap = px(4.);
                        let margin = px(8.);
                        let top = self
                            .menu_anchor
                            .top()
                            .clamp(margin, viewport.height - margin);
                        let bottom = self
                            .menu_anchor
                            .bottom()
                            .clamp(margin, viewport.height - margin);
                        let above = top - gap - margin;
                        let below = viewport.height - margin - bottom - gap;
                        let opens_up = above > below;
                        let (corner, y) = match (opens_up, left_aligned) {
                            (true, true) => (Corner::BottomLeft, top - gap),
                            (true, false) => (Corner::BottomRight, top - gap),
                            (false, true) => (Corner::TopLeft, bottom + gap),
                            (false, false) => (Corner::TopRight, bottom + gap),
                        };
                        let x = if left_aligned {
                            self.menu_anchor.left()
                        } else {
                            self.menu_anchor.right()
                        };
                        root.child(
                            anchored()
                                .anchor(corner)
                                .position(point(x, y))
                                .snap_to_window_with_margin(gpui::Edges::all(margin))
                                .child(
                                    div()
                                        .relative()
                                        .flex()
                                        .flex_col()
                                        .max_h(viewport.height - margin * 2.)
                                        .bg(rgb(0x161d2e))
                                        .border(px(1.))
                                        .border_color(rgb(0x384761))
                                        .rounded_md()
                                        .shadow_lg()
                                        .occlude()
                                        .child(
                                            div()
                                                .id("anchored-dropdown")
                                                .min_h(px(0.))
                                                .overflow_y_scroll()
                                                .scrollbar_width(px(7.))
                                                .track_scroll(&self.menu_scroll)
                                                .child(self.menu(menu, viewport, cx)),
                                        )
                                        .child(scroll_indicator(self.menu_scroll.clone())),
                                ),
                        )
                    }
                })
            })
            .into_any_element()
    }
}

fn event_fraction(index: usize) -> f32 {
    let first = SIGNALS[0].bar;
    let last = SIGNALS[SIGNALS.len() - 1].bar;
    0.12 + 0.76 * (SIGNALS[index].bar - first) as f32 / (last - first) as f32
}

fn paint_event_feedback(
    window: &mut Window,
    center: Point<Pixels>,
    color: u32,
    phase: f32,
    motion: Motion,
    kind: EventKind,
) {
    if motion == Motion::Off {
        return;
    }
    let fade = 1. - phase.powf(1.7);
    let reach = if motion == Motion::Full { 25. } else { 11. };
    let at = |x, y| center + point(px(x), px(y));
    let eased = 1. - (1. - phase).powi(3);
    let accent = tint(color, (228. * fade) as u8);
    let effect = live_structure::effect(kind);
    match effect {
        2 => {
            let offset = 4. + reach * (1. - eased);
            for side in [-1., 1.] {
                stroke(
                    window,
                    [
                        at((offset + 5.) * side, -4.),
                        at(offset * side, 0.),
                        at((offset + 5.) * side, 4.),
                    ],
                    1.6,
                    accent,
                );
            }
            rect(window, at(-2., -2.), 4., 4., accent);
            return;
        }
        3 => {
            let offset = 4. + reach * (1. - eased);
            for side in [-1., 1.] {
                stroke(
                    window,
                    [at(offset * side, -6.), at(-offset * side, 6.)],
                    1.6,
                    accent,
                );
            }
            rect(
                window,
                at(-offset, -0.5),
                offset * 2.,
                1.,
                tint(color, (150. * fade) as u8),
            );
            return;
        }
        _ => {}
    }
    let span = 5. + phase * reach;
    let thickness = if motion == Motion::Full { 2. } else { 1. };
    rect(
        window,
        center - point(px(span), px(thickness / 2.)),
        span * 2.,
        thickness,
        tint(color, (190. * fade) as u8),
    );
    if motion == Motion::Full && effect == 1 {
        let radius = 5. + 18. * eased;
        let corners = [
            (0., -radius),
            (radius, 0.),
            (0., radius),
            (-radius, 0.),
            (0., -radius),
        ];
        for (width, opacity) in [(5., 44.), (1.2, 227.)] {
            stroke(
                window,
                corners.map(|(x, y)| center + point(px(x), px(y))),
                width,
                tint(color, (opacity * fade) as u8),
            );
        }
        let rise = 3. + 9. * eased;
        let edge = tint(color, (130. * fade) as u8);
        for side in [-1., 1.] {
            let outer = center + point(px(span * side), px(0.));
            stroke(
                window,
                [
                    outer + point(px(-3. * side), px(-rise)),
                    outer,
                    outer + point(px(-3. * side), px(rise)),
                ],
                1.,
                edge,
            );
        }
        rect(
            window,
            center - point(px(2.), px(2.)),
            4.,
            4.,
            tint(TEXT, (200. * fade) as u8),
        );
    }
}

fn live_event_graph(
    events: &[LiveEvent],
    active: LiveEvent,
    feedback: Option<(EventKey, f32, Motion)>,
    decimals: usize,
    cx: &mut Context<Terminal>,
) -> Div {
    let latest = events[0];
    let mut samples: Vec<_> = events.iter().take(15).copied().collect();
    if !samples.iter().any(|event| event.key == active.key) {
        samples.push(active);
    }
    let start = samples
        .iter()
        .map(|event| event.key.time)
        .min()
        .unwrap_or(latest.key.time);
    let end = latest.key.time.max(active.key.time);
    let elapsed = end.saturating_sub(start);
    let fraction = move |time: u64| {
        if elapsed == 0 {
            0.5
        } else {
            0.10 + 0.8 * time.saturating_sub(start) as f32 / elapsed as f32
        }
    };
    let limit = samples
        .iter()
        .map(|event| (event.price - event.boundary).abs())
        .fold(1e-12, f64::max);
    let event_y =
        move |event: LiveEvent| 49. - ((event.price - event.boundary) / limit) as f32 * 26.;
    let graph = div().h(px(94.)).flex_shrink_0().relative().child(
        canvas(|_, _, _| (), {
            let samples = samples.clone();
            move |bounds, _, window, cx| {
                let width = f32::from(bounds.size.width);
                let at = |x, y| bounds.origin + point(px(x), px(y));
                rect(window, bounds.origin, width, 94., rgb(INK));
                rect(window, at(0., 49.), width, 1., tint(VIOLET, 105));
                axis_label(
                    window,
                    cx,
                    at(8., 4.),
                    tr!("事件价距各自边界 · USDT", "Event price vs. boundary · USDT").into(),
                    MUTED,
                );
                let bar_width = (width / 35.).clamp(3., 7.);
                for event in samples.iter().rev() {
                    let x = fraction(event.key.time) * width;
                    let y = event_y(*event);
                    let color = live_color(*event);
                    rect(
                        window,
                        at(x - bar_width / 2., y.min(49.)),
                        bar_width,
                        (y - 49.).abs().max(1.),
                        tint(color, 165),
                    );
                    if let Some((key, phase, motion)) = feedback
                        && event.key == key
                    {
                        paint_event_feedback(window, at(x, y), color, phase, motion, event.kind);
                    }
                    if event.key == active.key {
                        rect(window, at(x - 5., y - 3.), 10., 2., rgb(color));
                        rect(window, at(x, 17.), 1., 61., tint(color, 120));
                    }
                }
                axis_label(
                    window,
                    cx,
                    at(7., 78.),
                    display_clock(start, false).into(),
                    MUTED,
                );
                if elapsed != 0 {
                    axis_label(
                        window,
                        cx,
                        at((width - 37.).max(7.), 78.),
                        display_clock(end, false).into(),
                        MUTED,
                    );
                }
            }
        })
        .size_full(),
    );
    samples
        .into_iter()
        .rev()
        .enumerate()
        .fold(graph, |graph, (i, event)| {
            graph.child(
                div()
                    .id(("live-event-point", i))
                    .absolute()
                    .top(px(event_y(event) - 8.))
                    .h(px(16.))
                    .left(gpui::relative(fraction(event.key.time)))
                    .ml(px(-7.))
                    .w(px(14.))
                    .cursor_pointer()
                    .rounded_sm()
                    .hover(|hit| hit.bg(tint(live_color(event), 74)))
                    .tooltip(move |_, cx| {
                        cx.new(|_| DataHint(live_event_hint(event, decimals).into()))
                            .into()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_live_event(event, cx);
                    })),
            )
        })
}

fn live_event_hint(event: LiveEvent, decimals: usize) -> String {
    let time = event.key.time;
    let mut hint = tr_format!(
        "{} · {} {} {}\n{} {:.decimals$} · 边界 {:.decimals$}\n距边界 {:+.decimals$} USDT",
        "{} · {} {} {}\n{} {:.decimals$} · boundary {:.decimals$}\nFrom boundary {:+.decimals$} USDT",
        event.name(),
        date_label(time),
        display_clock(time, false),
        zone_label(),
        event.price_label(),
        event.price,
        event.boundary,
        event.price - event.boundary,
    );
    if let Some(setup) = event.setup {
        let buffer = event.key.preset.config().breakout_buffer * event.boundary.abs();
        let confirmation = event.boundary
            + if event.side == Side::High {
                buffer
            } else {
                -buffer
            };
        let comparison = if event.side == Side::High { ">" } else { "<" };
        hint.push_str(&tr_format!(
            "\n触发摆动 {} {}\n确认条件 收盘价 {comparison} {confirmation:.decimals$}", "\nTrigger swing {} {}\nConfirmation requires close {comparison} {confirmation:.decimals$}",
            date_label(setup.trigger_time),
            display_clock(setup.trigger_time, false),
        ));
        if let Some((time, price)) = setup.pullback {
            hint.push_str(&tr_format!(
                "\n回调摆动 {price:.decimals$} · {} {}",
                "\nPullback swing {price:.decimals$} · {} {}",
                date_label(time),
                display_clock(time, false),
            ));
        }
        if let Some(confirmed) = event
            .related_time
            .filter(|&time| time != setup.trigger_time)
        {
            hint.push_str(&tr_format!(
                "\n原确认 {} {}",
                "\nOriginal confirmation {} {}",
                date_label(confirmed),
                display_clock(confirmed, false),
            ));
        }
        if let Some(failure) = setup.failure {
            hint.push_str(&format!("\n{}", setup_failure_label(failure, event.side)));
        }
    } else if let Some(related) = event.related_time {
        hint.push_str(&tr_format!(
            "\n原突破 {} {}",
            "\nOriginal breakout {} {}",
            date_label(related),
            display_clock(related, false)
        ));
    }
    hint
}

fn setup_failure_label(reason: SetupFailure, side: Side) -> &'static str {
    match reason {
        SetupFailure::Rejected => tr!(
            "盘中越界，收盘未达确认价",
            "Intrabar breach without a confirming close"
        ),
        SetupFailure::PullbackBroken if side == Side::High => {
            tr!("收盘跌破回调低点", "Close below pullback low")
        }
        SetupFailure::PullbackBroken => tr!("收盘突破回调高点", "Close above pullback high"),
        SetupFailure::TriggerReclaimed => tr!(
            "确认后收盘重新穿过触发边界",
            "Close crossed back over the trigger after confirmation"
        ),
    }
}

fn live_events_panel(
    events: &[LiveEvent],
    selected: Option<LiveEvent>,
    height: f32,
    decimals: usize,
    scroll: &ScrollHandle,
    feedback: Option<(EventKey, f32, Motion)>,
    cx: &mut Context<Terminal>,
) -> Div {
    let panel = div()
        .flex_1()
        .min_h(px(0.))
        .bg(rgb(PANEL))
        .flex()
        .flex_col();
    let Some(active) = selected.or_else(|| events.first().copied()) else {
        return panel.child(
            div()
                .p_3()
                .text_color(rgb(MUTED))
                .child(tr!("等待结构事件", "Waiting for structure events")),
        );
    };
    let following = selected.is_none()
        && (scroll.max_offset().height <= px(1.) || scroll.offset().y >= px(-1.));
    let evidence = tr_format!(
        "{} {:.decimals$}  ·  边界 {:.decimals$}  ·  差值 {:+.decimals$}",
        "{} {:.decimals$}  ·  boundary {:.decimals$}  ·  difference {:+.decimals$}",
        active.price_label(),
        active.price,
        active.boundary,
        active.price - active.boundary
    );
    let compact = height < 105.;
    let brief = tr_format!(
        "边界 {:.decimals$} · {:+.decimals$}",
        "Boundary {:.decimals$} · {:+.decimals$}",
        active.boundary,
        active.price - active.boundary
    );
    let mut details = div()
        .id("live-event-details")
        .px_2()
        .when(!compact, |details| details.py_1())
        .text_size(px(11.))
        .text_color(rgb(MUTED))
        .when_some(
            feedback.filter(|(key, _, motion)| *key == active.key && *motion != Motion::Off),
            |row, (_, phase, _)| row.bg(tint(live_color(active), (32. * (1. - phase)) as u8)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .min_h(px(21.))
                .gap_1()
                .child(div().flex_1().min_w(px(0.)).child(status_label(
                    live_event_icon(active),
                    live_color(active),
                    active.name(),
                )))
                .when(following, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .child(tr!("最新事件", "Latest event")),
                    )
                })
                .when(!following, |row| {
                    row.child(
                        command("follow-live-events", tr!("跟随最新", "Follow live"))
                            .px_1()
                            .h(px(19.))
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .text_color(rgb(ICE))
                            .tooltip(|_, cx| {
                                cx.new(|_| {
                                    ToolHint(tr!(
                                        "回到最新事件和列表顶部",
                                        "Return to latest events and scroll to top"
                                    ))
                                })
                                .into()
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.live_selected = None;
                                this.event_scroll.set_offset(Point::default());
                                this.release_event_pins();
                                cx.notify();
                            })),
                    )
                }),
        )
        .child(if compact { brief } else { evidence.clone() })
        .when(compact || active.setup.is_some(), |details| {
            details.tooltip(move |_, cx| {
                cx.new(|_| DataHint(live_event_hint(active, decimals).into()))
                    .into()
            })
        });
    if height >= 135. {
        if let Some(setup) = active.setup {
            let trigger = display_clock(setup.trigger_time, false);
            let summary = match (setup.failure, setup.pullback) {
                (Some(reason), _) => setup_failure_label(reason, active.side).into(),
                (None, Some((_, price))) => {
                    tr_format!(
                        "触发摆动 {trigger} · 回调价 {price:.decimals$}",
                        "Trigger swing {trigger} · pullback {price:.decimals$}"
                    )
                }
                (None, None) => tr_format!("受保护摆动 {trigger}", "Protected swing {trigger}"),
            };
            details = details.child(div().truncate().child(summary));
        } else if let Some(time) = active.related_time {
            details = details.child(tr_format!(
                "原突破 {} {}",
                "Original breakout {} {}",
                display_clock(time, false),
                zone_label()
            ));
        }
    }
    panel
        .when(height >= 190. && !events.is_empty(), |panel| {
            panel.child(live_event_graph(events, active, feedback, decimals, cx))
        })
        .child(details)
        .when(!compact, |panel| {
            panel.child(
                div()
                    .flex()
                    .px_2()
                    .py_1()
                    .border_t(px(1.))
                    .border_color(rgb(EDGE))
                    .text_size(px(10.))
                    .text_color(rgb(MUTED))
                    .child(div().w(px(46.)).child(tr!("时间", "Time")))
                    .child(div().flex_1().child(tr!("结构事件", "Structure events")))
                    .child(tr!("价差", "Spread")),
            )
        })
        .child(
            div()
                .id("live-event-rows")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .track_scroll(scroll)
                .children(events.iter().copied().enumerate().map(|(i, event)| {
                    div()
                        .id(("live-event-row", i))
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .text_size(px(10.))
                        .cursor_pointer()
                        .when(event.key == active.key, |row| row.bg(rgb(0x202a3e)))
                        .hover(|row| row.bg(rgb(0x26364d)))
                        .tooltip(move |_, cx| {
                            cx.new(|_| DataHint(live_event_hint(event, decimals).into()))
                                .into()
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .w(px(42.))
                                .text_color(rgb(MUTED))
                                .child(display_clock(event.key.time, false)),
                        )
                        .child(div().flex_1().child(status_label(
                            live_event_icon(event),
                            live_color(event),
                            event.name(),
                        )))
                        .child(
                            div()
                                .flex_shrink_0()
                                .child(format!("{:+.decimals$}", event.price - event.boundary)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_live_event(event, cx);
                        }))
                })),
        )
}

fn event_timeline(
    latest: Option<usize>,
    selected: Option<usize>,
    phase: Option<f32>,
    motion: Motion,
    cx: &mut Context<Terminal>,
) -> Div {
    let mut chart = div()
        .relative()
        .w_full()
        .flex_1()
        .min_h(px(20.))
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let width = f32::from(bounds.size.width);
                    let height = f32::from(bounds.size.height);
                    let at = |x, y| bounds.origin + point(px(x), px(y));
                    rect(window, bounds.origin, width, height, rgb(INK));
                    let rich = height >= 100.;
                    let top = if rich { 23. } else { 2. };
                    let bottom = if rich { height - 21. } else { height - 2. };
                    let zero = (top + bottom) / 2.;
                    let y = |difference: f32| zero - difference / 400. * (bottom - top) / 2.;
                    rect(window, at(0., zero), width, 1., tint(VIOLET, 130));
                    if rich {
                        axis_label(
                            window,
                            cx,
                            at(8., 4.),
                            tr!("价格距 67,200 · USDT", "Price vs. 67,200 · USDT").into(),
                            MUTED,
                        );
                        for level in [-400., 400.] {
                            rect(window, at(0., y(level)), width, 1., tint(EDGE, 135));
                        }
                    }
                    let Some(head) = latest else {
                        if height >= 46. {
                            axis_label(
                                window,
                                cx,
                                at(8., zero + 4.),
                                tr!("等待结构事件", "Waiting for structure events").into(),
                                MUTED,
                            );
                        }
                        return;
                    };
                    let bar_width = (width * 0.05).clamp(4., 14.);
                    let mut previous = None;
                    for (i, event) in SIGNALS.iter().take(head + 1).enumerate() {
                        let center = event_fraction(i) * width;
                        let difference = demo_event_price(i) - LEVEL;
                        let value_y = y(difference);
                        let active = selected == Some(i);
                        if let Some(previous) = previous {
                            stroke(
                                window,
                                [previous, at(center, value_y)],
                                1.,
                                tint(MUTED, 130),
                            );
                        }
                        previous = Some(at(center, value_y));
                        rect(
                            window,
                            at(center - bar_width / 2., value_y.min(zero)),
                            bar_width,
                            (zero - value_y).abs().max(1.),
                            tint(event.color, if active { 195 } else { 95 }),
                        );
                        rect(
                            window,
                            at(center - 3., value_y - 3.),
                            6.,
                            6.,
                            rgb(event.color),
                        );
                        if active
                            && i == head
                            && let Some(phase) = phase
                        {
                            paint_event_feedback(
                                window,
                                at(center, value_y),
                                event.color,
                                phase,
                                motion,
                                [
                                    EventKind::IntrabarCandidate,
                                    EventKind::Breakout,
                                    EventKind::Retest,
                                    EventKind::Failed,
                                ][i],
                            );
                        }
                        if active {
                            rect(window, at(center - 5., value_y - 5.), 10., 1., rgb(TEXT));
                            rect(window, at(center - 5., value_y + 4.), 10., 1., rgb(TEXT));
                        }
                        if rich && (i == 0 || i == 3 || width >= 255.) {
                            axis_label(
                                window,
                                cx,
                                at(
                                    (center - 13.).clamp(3., (width - 34.).max(3.)),
                                    height - 17.,
                                ),
                                display_clock(demo_main_time(event.bar), false).into(),
                                if active { event.color } else { MUTED },
                            );
                        }
                        if rich && active {
                            let text = format!("{difference:+.0}");
                            let label_x = if center + 58. < width {
                                center + 22.
                            } else {
                                (center - 58.).max(3.)
                            };
                            axis_label(
                                window,
                                cx,
                                at(label_x, value_y - 7.),
                                text.into(),
                                event.color,
                            );
                        }
                    }
                },
            )
            .size_full(),
        );

    if let Some(head) = latest {
        for (i, signal) in SIGNALS.iter().take(head + 1).enumerate() {
            chart = chart.child(
                div()
                    .id(("timeline-event", i))
                    .absolute()
                    .left(gpui::relative(event_fraction(i)))
                    .ml(px(-11.))
                    .top_0()
                    .bottom_0()
                    .w(px(22.))
                    .cursor_pointer()
                    .hover(|style| style.bg(tint(signal.color, 28)))
                    .tooltip(move |_, cx| {
                        let price = demo_event_price(i);
                        let mut label = tr_format!(
                            "{} · {} {}\n事件价 {:.2} · 边界 {:.2}\n距边界 {:+.2} USDT", "{} · {} {}\nEvent price {:.2} · boundary {:.2}\nFrom boundary {:+.2} USDT",
                            signal.name.text(),
                            display_clock(demo_main_time(signal.bar), false),
                            zone_label(),
                            price,
                            LEVEL,
                            price - LEVEL,
                        );
                        if matches!(i, 2 | 3) {
                            label.push_str(&tr_format!(
                                "\n原突破 {}", "\nOriginal breakout {}",
                                display_clock(demo_main_time(SIGNALS[1].bar), false),
                            ));
                        }
                        cx.new(|_| DataHint(label.into())).into()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = (Some(i) != latest).then_some(i);
                        cx.notify();
                    })),
            );
        }
    }
    chart
}

fn strip(label: &'static str, right: impl Into<gpui::SharedString>) -> Div {
    let right = right.into();
    div()
        .flex_shrink_0()
        .flex()
        .justify_between()
        .items_center()
        .min_h(px(29.))
        .px_3()
        .gap_2()
        .border_b(px(1.))
        .border_color(rgb(EDGE))
        .bg(rgb(PANEL))
        .text_size(px(11.))
        .child(div().min_w(px(0.)).py_1().whitespace_normal().child(label))
        .when(!right.is_empty(), |row| {
            row.child(
                div()
                    .min_w(px(0.))
                    .py_1()
                    .text_right()
                    .whitespace_normal()
                    .text_color(rgb(MUTED))
                    .child(right),
            )
        })
}

fn ohlc(prices: &[f32], i: usize, main: bool) -> (f32, f32, f32, f32) {
    let close = prices[i];
    let open = i.checked_sub(1).map_or(close - 45., |prior| prices[prior]);
    let high = match (main, i) {
        (true, 26) => 67190.,
        (true, 27) => 67290.,
        _ => open.max(close) + 70. + (i % 3) as f32 * 16.,
    };
    let low = if main && i == 30 {
        67195.
    } else {
        open.min(close) - 52.
    };
    (open, high, low, close)
}

struct PlotSeries {
    values: Series,
    color: u32,
}

#[derive(Clone, Copy)]
enum PriceOverlay {
    Indicator(Overlay),
    TradeVwap,
    AnchoredVwap,
}

impl PriceOverlay {
    fn name(self) -> &'static str {
        match self {
            Self::Indicator(Overlay::Sma) => "SMA",
            Self::Indicator(Overlay::Ema) => "EMA",
            Self::Indicator(Overlay::Bollinger) => tr!("布林", "Bollinger"),
            Self::Indicator(Overlay::Donchian) => tr!("唐奇安", "Donchian"),
            Self::Indicator(Overlay::Vwap) => tr!("K 线 VWAP", "Candle VWAP"),
            Self::TradeVwap => tr!("成交 VWAP", "Trade VWAP"),
            Self::AnchoredVwap => tr!("锚定 VWAP", "Anchored VWAP"),
        }
    }

    fn color(self) -> u32 {
        match self {
            Self::Indicator(overlay) => overlay.color(),
            Self::TradeVwap => VWAP_COLOR,
            Self::AnchoredVwap => theme::CVD_COLOR,
        }
    }
}

struct OverlayPlot {
    kind: PriceOverlay,
    lines: Vec<PlotSeries>,
}

impl OverlayPlot {
    fn channel(&self) -> Option<(&PlotSeries, &PlotSeries, &PlotSeries)> {
        if let [lower, middle, upper] = self.lines.as_slice()
            && matches!(
                self.kind,
                PriceOverlay::Indicator(Overlay::Bollinger | Overlay::Donchian)
            )
        {
            Some((lower, middle, upper))
        } else {
            None
        }
    }

    fn captions(&self, index: usize, decimals: usize) -> [String; 2] {
        let name = self.kind.name();
        if let Some((lower, middle, upper)) = self.channel()
            && let (Some(low), Some(mid), Some(high)) = (
                lower.values[index],
                middle.values[index],
                upper.values[index],
            )
        {
            return [
                tr_format!(
                    "{name} 下 {low:.decimals$} 中 {mid:.decimals$} 上 {high:.decimals$}",
                    "{name} L {low:.decimals$} M {mid:.decimals$} U {high:.decimals$}"
                ),
                format!("{name} {low:.decimals$}–{high:.decimals$}"),
            ];
        }
        let value = self.lines.iter().find_map(|line| line.values[index]);
        if value.is_none() && matches!(self.kind, PriceOverlay::Indicator(Overlay::Vwap)) {
            return [
                tr!(
                    "K 线 VWAP · 日内数据不足",
                    "Candle VWAP · incomplete session"
                )
                .into(),
                tr!("VWAP 暂缺", "VWAP unavailable").into(),
            ];
        }
        let label = value.map_or_else(
            || format!("{name} —"),
            |value| format!("{name} {value:.decimals$}"),
        );
        [label.clone(), label]
    }
}

fn channel_runs(
    timestamps: &[u64],
    lower: &[Option<f64>],
    upper: &[Option<f64>],
    first: usize,
    period: u64,
) -> Vec<std::ops::Range<usize>> {
    let mut runs = Vec::new();
    let mut start = None;
    for i in first..timestamps.len() {
        let valid = lower[i].is_some() && upper[i].is_some();
        if let Some(from) = start
            && (!valid || timestamps[i].checked_sub(timestamps[i - 1]) != Some(period))
        {
            if i - from >= 2 {
                runs.push(from..i);
            }
            start = None;
        }
        if valid && start.is_none() {
            start = Some(i);
        }
    }
    if let Some(from) = start
        && timestamps.len() - from >= 2
    {
        runs.push(from..timestamps.len());
    }
    runs
}

fn paint_channel_fill(
    window: &mut Window,
    runs: &[std::ops::Range<usize>],
    lower: &PlotSeries,
    upper: &PlotSeries,
    at: impl Fn(usize, f32) -> Point<Pixels>,
) {
    let mut path = PathBuilder::fill();
    for run in runs {
        path.move_to(at(run.start, upper.values[run.start].unwrap() as f32));
        for index in run.start + 1..run.end {
            path.line_to(at(index, upper.values[index].unwrap() as f32));
        }
        for index in run.clone().rev() {
            path.line_to(at(index, lower.values[index].unwrap() as f32));
        }
        path.close();
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, tint(lower.color, 23));
    }
}

fn paint_channel_line(
    window: &mut Window,
    runs: &[std::ops::Range<usize>],
    series: &PlotSeries,
    middle: bool,
    at: impl Fn(usize, f32) -> Point<Pixels>,
) {
    let mut path = if middle {
        PathBuilder::stroke(px(1.)).dash_array(&[px(4.), px(4.)])
    } else {
        PathBuilder::stroke(px(1.2))
    };
    for run in runs {
        let mut points = run
            .clone()
            .filter_map(|index| series.values[index].map(|value| at(index, value as f32)));
        if let Some(point) = points.next() {
            path.move_to(point);
            for point in points {
                path.line_to(point);
            }
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, tint(series.color, if middle { 138 } else { 228 }));
    }
}

#[derive(Default)]
struct OverlayReadout {
    items: Vec<(usize, Pixels, gpui::ShapedLine)>,
    width: Pixels,
    rows: usize,
}

impl OverlayReadout {
    fn layout(
        window: &mut Window,
        overlays: &[OverlayPlot],
        index: usize,
        decimals: usize,
        width: f32,
        max_rows: usize,
    ) -> Self {
        let mut readout = Self::default();
        let mut row = 0;
        let mut left = px(0.);
        let compact_bands = width < 340. && overlays.len() > 3;
        for overlay in overlays {
            if row >= max_rows {
                break;
            }
            let [full, compact] = overlay.captions(index, decimals);
            let color = overlay.kind.color();
            let full = shape_label(
                window,
                if compact_bands { compact.clone() } else { full }.into(),
                color,
                px(10.),
            );
            let label = if full.width <= px(width) {
                full
            } else if let Some(label) = fit_axis_label(window, compact, color, width) {
                label
            } else {
                continue;
            };
            if left + label.width > px(width) {
                row += 1;
                if row >= max_rows {
                    break;
                }
                left = px(0.);
            }
            let right = left + label.width;
            readout.width = readout.width.max(right);
            readout.rows = row + 1;
            readout.items.push((row, left, label));
            left = right + px(14.);
        }
        readout
    }
}

fn observed_candle_shape(
    bars: &[Bar],
    index: usize,
    interval: Interval,
) -> Option<price_action::structure::CandleShape> {
    let bar = bars.get(index)?;
    let previous = index
        .checked_sub(1)
        .map(|index| bars[index])
        .filter(|prior| {
            prior.closed && bar.time.checked_sub(prior.time) == Some(interval.duration())
        });
    price_action::structure::candle_shape(bar.candle, previous.map(|prior| prior.candle))
}

fn continuous_ranges(bars: &[Bar], period: u64) -> Vec<std::ops::Range<usize>> {
    let mut start = 0;
    bars.chunk_by(|a, b| b.time.checked_sub(a.time) == Some(period))
        .map(|chunk| {
            let range = start..start + chunk.len();
            start = range.end;
            range
        })
        .collect()
}

fn segmented_studies<const N: usize>(
    ranges: &[std::ops::Range<usize>],
    mut calculate: impl FnMut(std::ops::Range<usize>) -> [Series; N],
) -> [Series; N] {
    let mut series = std::array::from_fn(|_| Vec::new());
    for range in ranges {
        for (line, segment) in series.iter_mut().zip(calculate(range.clone())) {
            line.extend(segment);
        }
    }
    series
}

fn daily_vwap(bars: &[Bar], candles: &[Candle], period: u64) -> Vec<Series> {
    let mut start = 0;
    let mut series = Vec::new();
    for session in
        bars.chunk_by(|a, b| a.time / instruments::DAY_MS == b.time / instruments::DAY_MS)
    {
        let end = start + session.len();
        let mut values = vec![None; candles.len()];
        // The cumulative value requires UTC midnight and stops at the first missing bar.
        if session[0].time % instruments::DAY_MS == 0 {
            let continuous_end = start
                + session
                    .windows(2)
                    .position(|pair| pair[1].time.checked_sub(pair[0].time) != Some(period))
                    .map_or(session.len(), |index| index + 1);
            values[start..continuous_end]
                .copy_from_slice(&indicators::bar_vwap(&candles[start..continuous_end]));
        }
        series.push(values);
        start = end;
    }
    series
}

fn overlays(
    bars: &[Bar],
    candles: &[Candle],
    closes: &[f64],
    ranges: &[std::ops::Range<usize>],
    settings: ChartSettings,
) -> Vec<OverlayPlot> {
    let mut plots = Vec::new();
    for (enabled, overlay) in settings.overlays.into_iter().zip(Overlay::ALL) {
        if !enabled || (overlay == Overlay::Vwap && settings.interval == Interval::D1) {
            continue;
        }
        let band_lines = |bands: Vec<Option<indicators::Bands>>| {
            let fields: [fn(indicators::Bands) -> f64; 3] =
                [|b| b.lower, |b| b.middle, |b| b.upper];
            fields.map(|value| bands.iter().map(|band| band.map(value)).collect())
        };
        let series = match overlay {
            Overlay::Sma => Vec::from(segmented_studies(ranges, |range| {
                [indicators::sma(&closes[range], settings.sma_period)]
            })),
            Overlay::Ema => Vec::from(segmented_studies(ranges, |range| {
                [indicators::ema(&closes[range], settings.ema_period)]
            })),
            Overlay::Bollinger => Vec::from(segmented_studies(ranges, |range| {
                band_lines(indicators::bollinger(
                    &closes[range],
                    settings.bollinger_period,
                    f64::from(settings.bollinger_deviation_tenths) / 10.,
                ))
            })),
            Overlay::Donchian => Vec::from(segmented_studies(ranges, |range| {
                band_lines(indicators::donchian(
                    &candles[range],
                    settings.donchian_period,
                ))
            })),
            Overlay::Vwap => daily_vwap(bars, candles, settings.interval.duration()),
        };
        plots.push(OverlayPlot {
            kind: PriceOverlay::Indicator(overlay),
            lines: series
                .into_iter()
                .map(|values| PlotSeries {
                    values,
                    color: overlay.color(),
                })
                .collect(),
        });
    }
    plots
}

#[derive(Default)]
struct DemoPlot {
    phase: Option<f32>,
    companions: [Option<usize>; 2],
    flash: Option<(usize, Instant)>,
    forming: bool,
    animation_time: Option<Instant>,
    updates: [Option<(usize, Candle)>; 3],
}

fn demo_main_time(index: usize) -> u64 {
    (560 + 5 * index) as u64 * 60_000
}

fn feedback_phase(started: Instant) -> f32 {
    started.elapsed().as_secs_f32() / FINISH.as_secs_f32()
}

fn chart(
    prices: &'static [f32],
    last: usize,
    selected: Option<usize>,
    demo: DemoPlot,
    motion: Motion,
    settings: ChartSettings,
) -> Div {
    let main = prices.len() == PRICES.len();
    let bars: Vec<_> = (0..=last)
        .map(|index| {
            let (open, high, low, close) = ohlc(prices, index, main);
            let time = if main {
                demo_main_time(index)
            } else {
                (660 + 60 * index) as u64 * 60_000
            };
            let candle = demo
                .updates
                .into_iter()
                .flatten()
                .find_map(|(bar, candle)| (index == bar).then_some(candle));
            Bar {
                candle: candle.unwrap_or(Candle {
                    open: open.into(),
                    high: high.into(),
                    low: low.into(),
                    close: close.into(),
                    volume: 16. + ((index * 13) % 19) as f64 * 5.,
                }),
                time,
                closed: !(demo.forming && index == last),
            }
        })
        .collect();
    let demo_marker = |i: usize| ChartMarker {
        bar: SIGNALS[i].bar,
        price: LEVEL,
        event_price: demo_event_price(i),
        color: SIGNALS[i].color,
        effect: i,
        related_bar: (i == 2).then_some(SIGNALS[1].bar),
        downward: i == 3,
        label: SIGNALS[i].name.text(),
        analysis_pin: false,
        evidence: None,
    };
    let marker = selected.map(demo_marker);
    let last_price = settings.live_candle.then(|| live_candle::Price {
        value: bars[last].candle.close,
        from_trade: false,
        flash: demo
            .flash
            .map(|(index, started)| (bars[index].time, started)),
    });
    plot_chart(
        &bars,
        marker,
        demo.phase,
        motion,
        settings,
        PlotDisplay {
            last_price,
            companions: demo.companions.map(|entry| entry.map(demo_marker)),
            animation_time: demo.animation_time,
            ..Default::default()
        },
    )
}

#[derive(Clone, Copy)]
struct ChartMarker {
    bar: usize,
    price: f32,
    event_price: f32,
    color: u32,
    effect: usize,
    related_bar: Option<usize>,
    downward: bool,
    label: &'static str,
    analysis_pin: bool,
    evidence: Option<analysis_panels::PriceEvidence>,
}

impl ChartMarker {
    fn from_analysis(pin: analysis_panels::Pin, bars: &[Bar]) -> Option<Self> {
        let bar = bars.binary_search_by_key(&pin.time, |bar| bar.time).ok()?;
        Some(Self {
            bar,
            price: pin.price as f32,
            event_price: bars[bar].candle.close as f32,
            color: pin.color,
            effect: 1,
            related_bar: None,
            downward: pin.downward,
            label: pin.label.text(),
            analysis_pin: true,
            evidence: pin.evidence,
        })
    }

    fn from_live(event: LiveEvent, bars: &[Bar], interval: Interval) -> Option<Self> {
        let start = event.key.time / interval.duration() * interval.duration();
        let bar = bars.binary_search_by_key(&start, |bar| bar.time).ok()?;
        Some(Self {
            bar,
            price: event.boundary as f32,
            event_price: event.price as f32,
            color: live_color(event),
            effect: live_structure::effect(event.kind),
            related_bar: event.related_time.and_then(|time| {
                let start = time / interval.duration() * interval.duration();
                bars.binary_search_by_key(&start, |bar| bar.time).ok()
            }),
            downward: (event.side == Side::Low) != (live_structure::effect(event.kind) == 3),
            label: event.name(),
            analysis_pin: false,
            evidence: None,
        })
    }
}

fn structure_evidence_pin(
    instrument: Instrument,
    interval: Interval,
    event: LiveEvent,
) -> analysis_panels::Pin {
    analysis_panels::Pin {
        source: Pane::Events,
        instrument,
        interval,
        sensitivity: None,
        time: event.key.time / interval.duration() * interval.duration(),
        evidence: None,
        price: event.boundary,
        label: event.localized_label(),
        color: live_color(event),
        downward: (event.side == Side::Low) != (live_structure::effect(event.kind) == 3),
    }
}

fn live_event_icon(event: LiveEvent) -> Icon {
    match live_structure::effect(event.kind) {
        0 => Icon::Pending,
        1 if event.side == Side::High => Icon::Up,
        1 => Icon::Down,
        2 => Icon::Retest,
        _ => Icon::Failed,
    }
}

fn live_color(event: LiveEvent) -> u32 {
    match live_structure::effect(event.kind) {
        1 if event.side == Side::Low => DOWN,
        effect => SIGNALS[effect].color,
    }
}

fn chart_gesture_area(bounds: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let width = plot_width(bounds.size.width.into());
    let height = f32::from(bounds.size.height);
    (width > 24. && height >= 41.)
        .then(|| Bounds::new(bounds.origin, size(px(width), px(height - 22.))))
}

fn chart_gesture_hit(bounds: Bounds<Pixels>, at: Point<Pixels>) -> Option<(f32, f32)> {
    let area = chart_gesture_area(bounds)?;
    let relative = at - area.origin;
    let width = f32::from(area.size.width);
    let x = f32::from(relative.x);
    ((0. ..width).contains(&x) && (px(0.)..area.size.height).contains(&relative.y))
        .then_some((x, width))
}

fn chart_plot_layout(
    bounds: Bounds<Pixels>,
    count: usize,
    settings: ChartSettings,
) -> Option<PlotLayout> {
    PlotLayout::new(
        bounds.size.width.into(),
        bounds.size.height.into(),
        count,
        settings.regime,
        !matches!(settings.study, Study::Off | Study::Volume),
        settings.volume || settings.study == Study::Volume,
    )
}

fn drawing_anchor(
    layout: &PlotLayout,
    pointer: Point<Pixels>,
    range: PriceRange,
    decimals: usize,
    at: impl FnOnce(usize) -> u64,
) -> Option<drawings::Anchor> {
    let index = layout.hovered_bar(pointer.x.into(), pointer.y.into())?;
    let y = f32::from(pointer.y);
    let price =
        range.max - (y - 6.) / (layout.price_bottom - 12.).max(1.) * (range.max - range.min);
    let multiplier = 10_f64.powi(decimals as i32);
    let price = (f64::from(price) * multiplier).round() / multiplier;
    (price.is_finite() && price > 0.).then(|| drawings::Anchor {
        time: at(index),
        price,
    })
}

fn drawing_time_x(time: u64, opens: &[u64], spacing: f32) -> f32 {
    let index = opens
        .partition_point(|&open| open <= time)
        .saturating_sub(1);
    let fraction = opens.get(index + 1).map_or(0., |next| {
        time.saturating_sub(opens[index]) as f32 / (next - opens[index]) as f32
    });
    8. + (index as f32 + 0.5 + fraction) * spacing
}

fn vwap_anchor_status(
    anchor: anchored_vwap::Anchor,
    instrument: Instrument,
    interval: Interval,
    line: Option<&anchored_vwap::Line>,
) -> String {
    if !anchor.matches(instrument, interval) {
        return tr_format!(
            "锚定 VWAP · 仅用于 {} {}",
            "Anchored VWAP · applies to {} {}",
            anchor.instrument.label(),
            anchor.interval.name(),
        );
    }
    let coverage = match line {
        None => tr!(" · 当前历史未覆盖锚点", " · anchor outside loaded history"),
        Some(line) if line.has_gap => tr!(
            " · K 线有缺口，曲线在缺口前停止",
            " · line stops at first candle gap"
        ),
        Some(_) => "",
    };
    tr_format!(
        "锚定 VWAP · {} {} {} · {} · K 线估算{}",
        "Anchored VWAP · {} {} {} · {} · candle estimate{}",
        date_label(anchor.time),
        display_clock(anchor.time, false),
        zone_label(),
        anchor.source.label(),
        coverage,
    )
}

type PlotBounds = Rc<Cell<Option<Bounds<Pixels>>>>;
struct PlotCursor {
    index: usize,
    price_y: Option<f32>,
}

struct PlotDisplay<'a> {
    simulation: bool,
    panning: bool,
    animation_time: Option<Instant>,
    inspect: bool,
    units: String,
    decimals: usize,
    basis: Option<(ChangeBasis, f64)>,
    visible: Option<Visible>,
    anchored_line: Option<anchored_vwap::Line>,
    picking_vwap: bool,
    geometry: Option<PlotBounds>,
    linked: Option<time_link::Link>,
    trade_tape: Option<Arc<trade_feed::Tape>>,
    references: ChartReferences,
    last_price: Option<live_candle::Price>,
    companions: [Option<ChartMarker>; 2],
    structure_preset: Sensitivity,
    analysis_cache: Option<&'a RefCell<ChartAnalysisCache>>,
    drawing_range: Option<Rc<Cell<Option<PriceRange>>>>,
    drawings: Vec<drawings::Shape>,
    draft: Option<drawings::Draft>,
}

impl Default for PlotDisplay<'_> {
    fn default() -> Self {
        Self {
            simulation: true,
            panning: false,
            animation_time: None,
            inspect: true,
            units: "BTC".into(),
            decimals: 2,
            basis: None,
            visible: None,
            anchored_line: None,
            picking_vwap: false,
            geometry: None,
            linked: None,
            trade_tape: None,
            references: Default::default(),
            last_price: None,
            companions: [None; 2],
            structure_preset: Sensitivity::Standard,
            analysis_cache: None,
            drawing_range: None,
            drawings: Vec::new(),
            draft: None,
        }
    }
}

fn plot_chart(
    bars: &[Bar],
    marker: Option<ChartMarker>,
    phase: Option<f32>,
    motion: Motion,
    settings: ChartSettings,
    display: PlotDisplay<'_>,
) -> Div {
    let PlotDisplay {
        simulation,
        panning,
        animation_time,
        inspect,
        units,
        decimals,
        basis,
        visible,
        anchored_line,
        picking_vwap,
        geometry,
        linked,
        trade_tape,
        references,
        last_price,
        companions,
        structure_preset,
        analysis_cache,
        drawing_range,
        drawings,
        draft,
    } = display;
    let basis = basis.filter(|_| settings.basis_line);
    let marker = marker.filter(|marker| settings.events || marker.analysis_pin);
    let visible = visible.unwrap_or_else(|| {
        let first = settings
            .bars
            .map_or(0, |count| bars.len().saturating_sub(count));
        Visible {
            first: marker.map_or(first, |marker| first.min(marker.bar)),
            last: bars.len() - 1,
        }
    });
    // Keep the indicator warm-up while rendering and scaling only the visible range.
    let mut warmup = visible.first.saturating_sub(market_data::RECENT_BARS);
    if settings.interval != Interval::D1 && settings.overlays[Overlay::Vwap as usize] {
        let day = bars[visible.first].time / instruments::DAY_MS * instruments::DAY_MS;
        warmup = warmup.min(bars.partition_point(|bar| bar.time < day));
    }
    let bars = &bars[warmup..=visible.last];
    let first = visible.first - warmup;
    let last = visible.last - warmup;
    let companions = companions.map(|cue| {
        cue.filter(|cue| settings.events && (visible.first..=visible.last).contains(&cue.bar))
            .map(|mut cue| {
                cue.bar -= warmup;
                cue
            })
    });
    let marker = marker
        .filter(|marker| (visible.first..=visible.last).contains(&marker.bar))
        .map(|mut marker| {
            marker.bar -= warmup;
            marker.related_bar = marker
                .related_bar
                .filter(|bar| (visible.first..=visible.last).contains(bar))
                .map(|bar| bar - warmup);
            marker
        });
    let candles: Vec<_> = bars.iter().map(|bar| bar.candle).collect();
    let shapes = settings.candle_patterns.then(|| {
        bars.iter()
            .enumerate()
            .map(|(index, bar)| {
                (
                    bar.closed,
                    observed_candle_shape(bars, index, settings.interval),
                )
            })
            .collect::<Vec<_>>()
    });
    let timestamps: Rc<[u64]> = bars.iter().map(|bar| bar.time).collect();
    let closes: Vec<_> = candles.iter().map(|c| c.close).collect();
    let has_open_candle = !bars[last].closed;
    let analysis = if let Some(cache) = analysis_cache {
        cache.borrow_mut().get(
            bars,
            settings.interval,
            structure_preset,
            settings.auto_channel,
        )
    } else {
        let period = if simulation && bars.len() > 1 {
            bars[1].time - bars[0].time
        } else {
            settings.interval.duration()
        };
        ChartAnalysis::new(bars, period, structure_preset, settings.auto_channel)
    };
    let regimes = settings.regime.then_some(analysis.regimes);
    let auto_channel = analysis.channel;
    let period = settings.interval.duration();
    let ranges = continuous_ranges(bars, period);
    let mut overlays = overlays(bars, &candles, &closes, &ranges, settings);
    let anchor_marker = anchored_line.as_ref().and_then(|line| {
        (visible.first..=visible.last)
            .contains(&line.start)
            .then(|| (line.start - warmup, line.value_at(line.start)))
    });
    if let Some(line) = &anchored_line {
        overlays.push(OverlayPlot {
            kind: PriceOverlay::AnchoredVwap,
            lines: vec![PlotSeries {
                values: (warmup..=visible.last)
                    .map(|bar| line.value_at(bar))
                    .collect(),
                color: theme::CVD_COLOR,
            }],
        });
    }
    let trade_vwap_marker = trade_tape.as_ref().and_then(|tape| {
        let values = tape.vwap_line(bars, settings.interval);
        let latest = values
            .iter()
            .enumerate()
            .rev()
            .take(last - first + 1)
            .find_map(|(i, value)| value.map(|value| (i, value as f32)));
        overlays.push(OverlayPlot {
            kind: PriceOverlay::TradeVwap,
            lines: vec![PlotSeries {
                values,
                color: VWAP_COLOR,
            }],
        });
        latest
    });
    if trade_tape.is_none() && settings.trade_vwap && settings.interval != Interval::D1 {
        overlays.push(OverlayPlot {
            kind: PriceOverlay::TradeVwap,
            lines: Vec::new(),
        });
    }
    let channel_spans: Vec<_> = overlays
        .iter()
        .map(|overlay| {
            overlay.channel().map(|(lower, _, upper)| {
                channel_runs(
                    &timestamps,
                    &lower.values,
                    &upper.values,
                    first,
                    settings.interval.duration(),
                )
            })
        })
        .collect();
    let has_channels = channel_spans.iter().any(Option::is_some);
    let pivots = if settings.swings {
        let closed = candles.len() - usize::from(has_open_candle);
        let config = structure_preset.config();
        ranges
            .iter()
            .flat_map(|range| {
                let start = range.start;
                let end = range.end.min(closed);
                swings(
                    &candles[start.min(end)..end],
                    config.swing_left,
                    config.swing_right,
                )
                .into_iter()
                .map(move |mut pivot| {
                    pivot.bar += start;
                    pivot.confirmed_at += start;
                    pivot
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut zones = Vec::new();
    if settings.zones {
        if simulation {
            zones.push((66_500., LEVEL));
        } else {
            zones.extend(
                nearby_zones(&analysis.zones, closes[last])
                    .map(|zone| (zone.low as f32, zone.high as f32)),
            );
        }
    }
    let (mut min, mut max) = (f32::INFINITY, f32::NEG_INFINITY);
    for &(lower, upper) in &zones {
        min = min.min(lower);
        max = max.max(upper);
    }
    for candle in &candles[first..] {
        let use_close = matches!(settings.kind, ChartType::Line | ChartType::Area);
        min = min.min(if use_close { candle.close } else { candle.low } as f32);
        max = max.max(if use_close { candle.close } else { candle.high } as f32);
    }
    for val in overlays
        .iter()
        .flat_map(|overlay| &overlay.lines)
        .flat_map(|line| line.values[first..].iter().flatten())
    {
        min = min.min(*val as f32);
        max = max.max(*val as f32);
    }
    if let Some(marker) = marker {
        min = min.min(marker.price).min(marker.event_price);
        max = max.max(marker.price).max(marker.event_price);
    }
    let automatic_range = PriceRange::padded(min, max);
    let range = if settings.auto_scale || marker.is_some_and(|marker| marker.analysis_pin) {
        automatic_range
    } else if simulation {
        PriceRange {
            min: 65_650.,
            max: 67_850.,
        }
    } else {
        settings.market_range.unwrap_or(automatic_range)
    };
    if let Some(drawing_range) = drawing_range {
        drawing_range.set(Some(range));
    }
    let has_volume = candles.iter().any(|c| c.volume > 0.);
    let mut study_histogram = Vec::new();
    let study_line = |[values]: [Series; 1], color| vec![PlotSeries { values, color }];
    let studies = match settings.study {
        Study::Off | Study::Volume => Vec::new(),
        Study::RelativeVolume => study_line(
            segmented_studies(&ranges, |range| {
                [indicators::relative_volume(
                    &candles[range],
                    settings.relative_volume_period,
                )]
            }),
            ICE,
        ),
        Study::Rsi => study_line(
            segmented_studies(&ranges, |range| {
                [indicators::rsi(&closes[range], settings.rsi_period)]
            }),
            VIOLET,
        ),
        Study::Atr => study_line(
            segmented_studies(&ranges, |range| {
                [indicators::atr(&candles[range], settings.atr_period)]
            }),
            0xf9c36d,
        ),
        Study::Macd => {
            let (fast, slow, signal) = settings.macd_preset.periods();
            let [line, signal_line, histogram] = segmented_studies(&ranges, |range| {
                let macd = indicators::macd(&closes[range], fast, slow, signal);
                [macd.line, macd.signal, macd.histogram]
            });
            study_histogram = histogram;
            vec![
                PlotSeries {
                    values: line,
                    color: ICE,
                },
                PlotSeries {
                    values: signal_line,
                    color: 0xf9c36d,
                },
            ]
        }
    };

    let layout =
        move |bounds: Bounds<Pixels>| chart_plot_layout(bounds, last + 1 - first, settings);
    let source = linked.clone();
    let source_times = Rc::clone(&timestamps);
    div()
        .size_full()
        .overflow_hidden()
        .when(simulation && settings.crosshair, |plot| {
            plot.cursor_crosshair()
        })
        .child(
            canvas(
                move |bounds, window, _| {
                    if let Some(geometry) = geometry {
                        geometry.set(Some(bounds));
                    }
                    let hitbox = (!simulation && inspect)
                        .then(|| chart_gesture_area(bounds))
                        .flatten()
                        .map(|area| window.insert_hitbox(area, gpui::HitboxBehavior::Normal));
                    if let Some(source) = &source {
                        let local = window.mouse_position() - bounds.origin;
                        let span = layout(bounds)
                            .and_then(|layout| layout.hovered_bar(local.x.into(), local.y.into()))
                            .map(|i| time_link::Span::bucket(source_times[first + i], settings.interval.duration()));
                        source.publish(span);
                    }
                    hitbox
                },
                move |bounds, pan_area, window, cx| {
                    if panning {
                        window.set_window_cursor_style(gpui::CursorStyle::ClosedHand);
                    } else if let Some(hitbox) = pan_area {
                        let cursor = if settings.crosshair || picking_vwap || draft.is_some() {
                            gpui::CursorStyle::Crosshair
                        } else {
                            gpui::CursorStyle::OpenHand
                        };
                        window.set_cursor_style(cursor, &hitbox);
                    }
                    let origin = bounds.origin;
                    let full_width = f32::from(bounds.size.width);
                    let height = f32::from(bounds.size.height);
                    let at = |x: f32, y: f32| origin + point(px(x), px(y));
                    rect(window, origin, full_width, height, rgb(INK));
                    let Some(layout) = layout(bounds) else {
                        return;
                    };
                    let PlotLayout {
                        width,
                        time_axis,
                        regime_height,
                        study_height,
                        volume_height,
                        price_bottom,
                        spacing: dx,
                        ..
                    } = layout;
                    let motion = motion.limited(panning || width < 285. || price_bottom < 132.);
                    let strong_structure_cue = marker.zip(phase).is_some_and(|(marker, _)| {
                        !marker.analysis_pin && structure_fx::Effect::structure(marker.effect).leads_workbench()
                    });
                    let plot = time_axis - regime_height;
                    let x = |i: usize| 8. + ((i - first) as f32 + 0.5) * dx;
                    let y = |p: f32| {
                        6. + (range.max - p) / (range.max - range.min) * (price_bottom - 12.)
                    };
                    let pointer = window.mouse_position() - bounds.origin;
                    let draft_point = if draft.is_some() && inspect {
                        drawing_anchor(&layout, pointer, range, decimals, |i| timestamps[first + i])
                    } else {
                        None
                    };
                    let local_cursor = (settings.crosshair && inspect && draft.is_none())
                        .then(|| {
                            let mouse = window.mouse_position() - bounds.origin;
                            layout.hovered_bar(mouse.x.into(), mouse.y.into()).map(|index| PlotCursor {
                                index: first + index,
                                price_y: Some(mouse.y.into()),
                            })
                        }).flatten();
                    let peer = linked.as_ref().filter(|_| local_cursor.is_none())
                        .and_then(time_link::Link::peer);
                    let mut linked_index = None;
                    if let Some(span) = peer {
                        for i in first..=last {
                            let bar = time_link::Span::bucket(timestamps[i], settings.interval.duration());
                            if bar.intersect(span).is_some() {
                                rect(window, at(x(i) - dx / 2., 0.), dx, time_axis, tint(ICE, 30));
                                linked_index.get_or_insert(i);
                            }
                        }
                        if let Some(i) = bar_at_time(&timestamps[first..=last], settings.interval, span.start) {
                            linked_index = Some(first + i);
                        }
                    }
                    let ticks = range.ticks(price_bottom);
                    let step = (57. / dx).ceil().max(1.) as usize;
                    let boundary = marker.map_or(VIOLET, |marker| marker.color);
                    for &(lower, upper) in &zones {
                        rect(
                            window,
                            at(0., y(upper)),
                            width,
                            (y(lower) - y(upper)).max(1.),
                            rgba(0x6551cc24),
                        );
                        rect(window, at(0., y(upper)), width, 1., tint(boundary, 150));
                    }
                    let price_mask = || Some(ContentMask {
                        bounds: Bounds::new(origin, size(px(width), px(price_bottom))),
                    });
                    let price_bounds = Bounds::new(origin, size(px(width), px(price_bottom)));
                    let visible_time = (timestamps[first], timestamps[last]);
                    let map_x = |time| drawing_time_x(time, &timestamps[first..=last], dx);
                    let map_y = |price: f64| y(price as f32);
                    if let Some(channel) = auto_channel {
                        let start = channel.confirmed_at;
                        let end = visible_time.1.max(channel.through);
                        let point = |time| drawings::Anchor {
                            time,
                            price: drawings::line_price(channel.start, channel.end, time),
                        };
                        if start < end {
                            let color = if channel.regime == Regime::Uptrend { ICE } else { VIOLET };
                            drawings::paint(window, price_bounds, visible_time, drawings::Shape::Parallel {
                                start: point(start), end: point(end), offset: channel.offset,
                            }, color, map_x, map_y);
                        }
                    }
                    let overlay_point = |index, value| at(x(index), y(value));
                    if has_channels && settings.channel_fill {
                        window.with_content_mask(price_mask(), |window| {
                            for (overlay, spans) in overlays.iter().zip(&channel_spans) {
                                if let (Some((lower, _, upper)), Some(spans)) = (overlay.channel(), spans)
                                    && !spans.is_empty()
                                {
                                    paint_channel_fill(window, spans, lower, upper, overlay_point);
                                }
                            }
                        });
                    }
                    if settings.grid {
                        for price in &ticks {
                            rect(window, at(0., y(*price)), width, 1., rgb(EDGE));
                        }
                        for i in (first..=last).step_by(step) {
                            rect(window, at(x(i), 0.), 1., plot, rgba(0x29344b66));
                        }
                    }
                    references.paint_lines(window, origin, width, range, y);
                    if let Some((kind, price)) = basis {
                        let value = price as f32;
                        let row = y(value.clamp(range.min, range.max));
                        let marker = if value > range.max {
                            " ↑"
                        } else if value < range.min {
                            " ↓"
                        } else {
                            for j in 0..(width / 9.).floor() as usize {
                                rect(window, at(j as f32 * 9., row), 5., 1., tint(VIOLET, 170));
                            }
                            ""
                        };
                        axis_label(
                            window,
                            cx,
                            at(8., (row - 14.).max(0.)),
                            format!(
                                "{}  {price:.decimals$}{marker}",
                                kind.short_label(settings.interval)
                            )
                            .into(),
                            VIOLET,
                        );
                    }

                    if let Some((marker, phase)) = marker.zip(phase)
                        && motion != Motion::Off
                        && marker.bar >= first
                        && (range.min..=range.max).contains(&marker.price)
                    {
                        window.with_content_mask(
                            Some(ContentMask {
                                bounds: Bounds::new(origin, size(px(width), px(price_bottom))),
                            }),
                            |window| {
                                structure_fx::paint(
                                    window,
                                    structure_fx::Cue {
                                        effect: if marker.evidence.is_some() { structure_fx::Effect::Flow } else { structure_fx::Effect::structure(marker.effect) },
                                        boundary: at(x(marker.bar), y(marker.price)),
                                        event: at(x(marker.bar), y(marker.event_price.clamp(range.min, range.max))),
                                        related: marker.related_bar.map(|bar| at(x(bar), y(marker.price))),
                                        color: marker.color,
                                        downward: marker.downward,
                                    },
                                    phase,
                                    motion,
                                    price_bottom,
                                );
                            },
                        );
                    }
                    match settings.kind {
                        ChartType::Candles | ChartType::Ohlc => {
                            let body = (dx * 0.56).clamp(1., 15.);
                            for (i, candle) in candles.iter().enumerate().skip(first) {
                                let (open, high, low, close) = (
                                    candle.open as f32,
                                    candle.high as f32,
                                    candle.low as f32,
                                    candle.close as f32,
                                );
                                let color = direction_color(f64::from(close - open));
                                rect(
                                    window,
                                    at(x(i), y(high)),
                                    1.,
                                    y(low) - y(high),
                                    tint(color, 210),
                                );
                                if settings.kind == ChartType::Candles {
                                    rect(
                                        window,
                                        at(x(i) - body / 2., y(open.max(close))),
                                        body,
                                        (y(open) - y(close)).abs().max(1.),
                                        rgb(color),
                                    );
                                } else {
                                    rect(
                                        window,
                                        at(x(i) - body / 2., y(open)),
                                        body / 2. + 1.,
                                        1.,
                                        rgb(color),
                                    );
                                    rect(
                                        window,
                                        at(x(i), y(close)),
                                        body / 2. + 1.,
                                        1.,
                                        rgb(color),
                                    );
                                }
                            }
                        }
                        ChartType::Line | ChartType::Area => {
                            for run in ranges.iter().filter(|run| run.end > first) {
                                let start = run.start.max(first);
                                let end = run.end - 1;
                                let points = || (start..=end).map(|i| at(x(i), y(closes[i] as f32)));
                                if start == end {
                                    rect(window, at(x(start) - 1., y(closes[start] as f32) - 1.), 2., 2., rgb(ICE));
                                    continue;
                                }
                                if settings.kind == ChartType::Area {
                                    let mut path = PathBuilder::fill();
                                    path.move_to(at(x(start), price_bottom));
                                    for point in points() {
                                        path.line_to(point);
                                    }
                                    path.line_to(at(x(end), price_bottom));
                                    path.close();
                                    if let Ok(area) = path.build() {
                                        window.paint_path(
                                            area,
                                            linear_gradient(
                                                0.,
                                                linear_color_stop(tint(ICE, 14), 0.),
                                                linear_color_stop(tint(ICE, 112), 1.),
                                            ),
                                        );
                                    }
                                }
                                stroke(window, points(), 1.6, rgb(ICE));
                            }
                        }
                    }
                    if let Some(latest) = last_price {
                        if has_open_candle
                            && matches!(settings.kind, ChartType::Line | ChartType::Area)
                        {
                            rect(
                                window,
                                at(x(last) - 2., y(candles[last].close as f32) - 2.),
                                4.,
                                4.,
                                rgb(ICE),
                            );
                        } else if has_open_candle {
                            let body = (dx * 0.72).clamp(2., 13.);
                            let center = x(last);
                            let candle = candles[last];
                            let top = y(candle.open.max(candle.close) as f32)
                                .clamp(0., price_bottom - 2.);
                            let bottom = y(candle.open.min(candle.close) as f32)
                                .clamp(top + 2., price_bottom);
                            let left = (center - body / 2. - 1.).max(0.);
                            let right = (center + body / 2. + 1.).min(width);
                            rect(window, at(left, top), right - left, 1., tint(ICE, 160));
                            rect(
                                window,
                                at(left, bottom - 1.),
                                right - left,
                                1.,
                                tint(ICE, 160),
                            );
                            rect(window, at(left, top), 1., bottom - top, tint(ICE, 140));
                            rect(
                                window,
                                at(right - 1., top),
                                1.,
                                bottom - top,
                                tint(ICE, 140),
                            );
                        }
                        if motion != Motion::Off
                            && let Some((time, flash)) = latest.flash
                            && let Ok(index) = timestamps[first..=last].binary_search(&time)
                            && let Some(remaining) =
                                live_candle::FLASH.checked_sub(animation_time.map_or_else(
                                    || flash.elapsed(),
                                    |now| now.saturating_duration_since(flash),
                                ))
                        {
                            let phase =
                                1. - remaining.as_secs_f32() / live_candle::FLASH.as_secs_f32();
                            let fade = 1. - phase.powf(1.65);
                            let index = first + index;
                            let candle = candles[index];
                            let center = x(index);
                            let close_y = y(candle.close as f32).clamp(2., price_bottom - 2.);
                            let color = direction_color(candle.close - candle.open);
                            if motion == Motion::Full && !strong_structure_cue {
                                let half = (dx * 0.33 + phase * 8.).clamp(2., 15.);
                                let top = y(candle.high as f32).clamp(1., price_bottom - 2.);
                                let bottom =
                                    y(candle.low as f32).clamp(top + 1., price_bottom - 1.);
                                let left = (center - half).max(0.);
                                let right = (center + half).min(width);
                                rect(
                                    window,
                                    at(left, top),
                                    right - left,
                                    bottom - top,
                                    tint(color, (46. * fade) as u8),
                                );
                                let sweep = 1. - (1. - phase).powi(3);
                                let reach =
                                    8. + sweep * if animation_time.is_some() { 110. } else { 44. };
                                let tail = at((center - reach).max(0.), close_y);
                                let tip = at((center + reach).min(width), close_y);
                                for (weight, opacity) in [(8., 56.), (2.3, 218.)] {
                                    stroke(
                                        window,
                                        [tail, tip],
                                        weight,
                                        tint(color, (opacity * fade) as u8),
                                    );
                                }
                                let radius =
                                    4. + sweep * if animation_time.is_some() { 23. } else { 10. };
                                let mid = at(center, close_y);
                                stroke(
                                    window,
                                    [
                                        (0., -radius),
                                        (radius, 0.),
                                        (0., radius),
                                        (-radius, 0.),
                                        (0., -radius),
                                    ]
                                    .map(|(x, y)| mid + point(px(x), px(y))),
                                    1.2,
                                    tint(TEXT, (230. * fade) as u8),
                                );
                            } else {
                                let half = (dx * 0.35).clamp(2., 5.);
                                let left = (center - half).max(0.);
                                let right = (center + half).min(width);
                                rect(
                                    window,
                                    at(left, close_y),
                                    right - left,
                                    1.,
                                    tint(color, (190. * fade) as u8),
                                );
                            }
                        }
                        let value = (latest.value as f32).clamp(range.min, range.max);
                        for dash in (0..width as usize).step_by(10) {
                            rect(
                                window,
                                at(dash as f32, y(value)),
                                (width - dash as f32).min(5.),
                                1.,
                                tint(ICE, 145),
                            );
                        }
                    }
                    if has_channels {
                        window.with_content_mask(price_mask(), |window| {
                            for (overlay, spans) in overlays.iter().zip(&channel_spans) {
                                if let (Some((lower, middle, upper)), Some(spans)) = (overlay.channel(), spans)
                                    && !spans.is_empty()
                                {
                                    paint_channel_line(window, spans, lower, false, overlay_point);
                                    paint_channel_line(window, spans, upper, false, overlay_point);
                                    if settings.channel_midline {
                                        paint_channel_line(window, spans, middle, true, overlay_point);
                                    }
                                }
                            }
                        });
                    }
                    for line in overlays.iter().zip(&channel_spans)
                        .filter(|(_, spans)| spans.is_none())
                        .flat_map(|(overlay, _)| &overlay.lines)
                    {
                        plot_series(window, line, &timestamps, first, period, |i, value| at(x(i), y(value)));
                    }
                    if let Some((index, value)) = anchor_marker {
                        let center = x(index);
                        let color = theme::CVD_COLOR;
                        rect(window, at(center - 2., price_bottom - 5.), 5., 3., rgb(color));
                        if let Some(price) = value.map(|price| price as f32)
                            && (range.min..=range.max).contains(&price)
                        {
                            rect(window, at(center - 3., y(price) - 3.), 7., 7., rgb(INK));
                            rect(window, at(center - 2., y(price) - 2.), 5., 5., rgb(color));
                        }
                    }
                    if let Some((index, price)) = trade_vwap_marker
                        && (range.min..=range.max).contains(&price)
                    {
                        rect(
                            window,
                            at(x(index) - 2., y(price) - 2.),
                            4.,
                            4.,
                            rgb(VWAP_COLOR),
                        );
                    }
                    if !drawings.is_empty() || draft.is_some() {
                        for &shape in &drawings {
                            drawings::paint(window, price_bounds, visible_time, shape, 0xf9c36d, map_x, map_y);
                        }
                        if let Some(draft) = draft {
                            if let Some(shape) = draft_point.and_then(|point| draft.preview(point)) {
                                drawings::paint(window, price_bounds, visible_time, shape, ICE, map_x, map_y);
                            }
                            for anchor in draft.anchors.iter().flatten()
                                .filter(|anchor| (visible_time.0..=visible_time.1).contains(&anchor.time))
                            {
                                let level = map_y(anchor.price);
                                if (3. ..price_bottom - 3.).contains(&level) {
                                    rect(window, at(map_x(anchor.time) - 3., level - 3.), 6., 6., rgb(ICE));
                                }
                            }
                        }
                    }
                    if let Some(shapes) = &shapes
                        && price_bottom >= 65.
                        && matches!(settings.kind, ChartType::Candles | ChartType::Ohlc)
                    {
                        let mut tags = chart_view::TimeRail::new(width);
                        for (i, &(closed, shape)) in shapes.iter().enumerate().skip(first).rev() {
                            let (true, Some(shape)) = (closed, shape) else { continue };
                            let (label, color) = match (shape.inside, shape.outside) {
                                (true, _) => (tr!("内", "I"), ICE),
                                (_, true) => (tr!("外", "O"), VIOLET),
                                _ => continue,
                            };
                            let Some(slot) = tags.place(x(i), 22.) else { continue };
                            let left = slot + 4.5;
                            let top = price_bottom - 16.;
                            rect(window, at(left, top), 13., 14., rgb(PANEL));
                            rect(window, at(left, top + 13.), 13., 1., tint(color, 172));
                            axis_label(window, cx, at(left + 1., top), label.into(), color);
                        }
                    }

                    for pivot in pivots.iter().filter(|pivot| pivot.bar >= first) {
                        let price_y = y(pivot.price as f32);
                        let center = x(pivot.bar);
                        if !(4. ..price_bottom - 4.).contains(&price_y) {
                            continue;
                        }
                        let (direction, color) = if pivot.side == Side::High {
                            (-1., direction_color(-1.))
                        } else {
                            (1., direction_color(1.))
                        };
                        stroke(
                            window,
                            [
                                at(center - 3., price_y + direction * 5.),
                                at(center, price_y + direction * 2.),
                                at(center + 3., price_y + direction * 5.),
                            ],
                            1.2,
                            rgb(color),
                        );
                        if dx >= 13. && price_bottom >= 100. {
                            let name = match (pivot.side, pivot.comparison) {
                                (Side::High, Comparison::Higher) => "HH",
                                (Side::High, Comparison::Lower) => "LH",
                                (Side::Low, Comparison::Higher) => "HL",
                                (Side::Low, Comparison::Lower) => "LL",
                                (Side::High, _) => "H",
                                (Side::Low, _) => "L",
                            };
                            let label_y = if pivot.side == Side::High {
                                price_y - 19.
                            } else {
                                price_y + 5.
                            };
                            if (0. ..price_bottom - 14.).contains(&label_y) {
                                axis_label(
                                    window,
                                    cx,
                                    at(center - 6., label_y),
                                    name.into(),
                                    color,
                                );
                            }
                        }
                    }

                    if let Some(marker) = marker.filter(|marker| {
                        marker.bar >= first && (range.min..=range.max).contains(&marker.price)
                    }) {
                        let (center, level) = (x(marker.bar), y(marker.price));
                        let event_y = y(marker.event_price.clamp(range.min, range.max));
                        rect(
                            window,
                            at(center, 0.),
                            1.,
                            price_bottom,
                            tint(marker.color, 120),
                        );
                        if let Some(evidence) = marker.evidence {
                            window.with_content_mask(price_mask(), |window| {
                                paint_signal_evidence(window, evidence, marker, phase.filter(|_| motion.enabled()), |time, price| {
                                    let index = timestamps.binary_search(&time).ok()?;
                                    (index >= first).then(|| at(x(index), y(price)))
                                });
                            });
                        } else {
                            rect(window, at(0., level), width, 1., tint(marker.color, 100));
                            rect(
                                window,
                                at(center, level.min(event_y)),
                                1.,
                                (event_y - level).abs(),
                                tint(marker.color, 225),
                            );
                        }
                        rect(
                            window,
                            at(center - 3., event_y - 3.),
                            7.,
                            7.,
                            rgb(marker.color),
                        );
                    }

                    if let Some((primary, phase)) = marker.zip(phase) && motion.enabled() {
                        window.with_content_mask(price_mask(), |window| {
                            for (index, other) in companions.into_iter().flatten().enumerate() {
                                if !(range.min..=range.max).contains(&other.price) { continue; }
                                let (other_x, other_y) = (x(other.bar), y(other.price));
                                let near_primary = (other_x - x(primary.bar)).abs() < 11. && (other_y - y(primary.price)).abs() < 9.;
                                let offset = if near_primary { 13. + 9. * index as f32 } else { 0. };
                                let beside_candle = if other.effect == 1 && !near_primary {
                                    (dx * 0.28).clamp(1., 8.) + 5.
                                } else {
                                    0.
                                };
                                let x = (other_x + beside_candle - offset).clamp(6., (width - 6.).max(6.));
                                structure_fx::mark_secondary(window, structure_fx::Effect::structure(other.effect), at(x, other_y), other.downward, other.color, phase);
                            }
                        });
                    }

                    // Paint volume, study and axes after the effects so readouts stay legible.
                    let selected_bar = local_cursor.as_ref().map(|cursor| cursor.index).or(linked_index);
                    let readout_bar = selected_bar.unwrap_or(last);
                    if volume_height > 0. {
                        let volume_bottom = price_bottom + volume_height;
                        let ceiling = candles[first..].iter().map(|c| c.volume).fold(0., f64::max);
                        rect(window, at(0., price_bottom), width, volume_height, rgb(INK));
                        rect(window, at(0., price_bottom), width, 1., rgb(EDGE));
                        if ceiling > 0. {
                            for (i, candle) in candles.iter().enumerate().skip(first) {
                                let bar_height =
                                    (candle.volume / ceiling) as f32 * (volume_height - 17.);
                                let color = direction_color(candle.close - candle.open);
                                rect(
                                    window,
                                    at(x(i) - dx * 0.23, volume_bottom - bar_height),
                                    (dx * 0.46).max(1.),
                                    bar_height,
                                    tint(color, if selected_bar == Some(i) { 230 } else { 145 }),
                                );
                            }
                        }
                        let label = if has_volume {
                            tr_format!("成交量  {:.4} {units}", "Volume  {:.4} {units}", candles[readout_bar].volume)
                        } else {
                            tr!("成交量数据不可用", "Volume unavailable").into()
                        };
                        if let Some(label) = fit_axis_label(window, label, MUTED, width - 12.) {
                            let _ = label.paint(at(8., price_bottom + 2.), px(14.), window, cx);
                        }
                    }
                    rect(
                        window,
                        at(width, 0.),
                        full_width - width,
                        height,
                        rgb(PANEL),
                    );
                    if study_height > 0. {
                        let study_top = price_bottom + volume_height;
                        rect(window, at(0., study_top), width, study_height, rgb(INK));
                        rect(window, at(0., study_top), width, 1., rgb(EDGE));
                        let is_rsi = settings.study == Study::Rsi;
                        let (low, high) = if is_rsi {
                            (0., 100.)
                        } else {
                            let high_floor: f32 = if settings.study == Study::RelativeVolume { 1. } else { 0. };
                            studies
                                .iter()
                                .flat_map(|line| line.values[first..].iter().flatten())
                                .chain(study_histogram.iter().skip(first).flatten())
                                .fold((0_f32, high_floor), |(low, high), &value| {
                                    (low.min(value as f32), high.max(value as f32))
                                })
                        };
                        let study_y = |v: f32| {
                            plot - 4. - (v - low) / (high - low).max(1e-12) * (study_height - 22.)
                        };
                        if is_rsi {
                            let (lower, upper) = settings.rsi_band.bounds();
                            let upper_y = study_y(f32::from(upper));
                            let lower_y = study_y(f32::from(lower));
                            let top = study_y(100.);
                            let bottom = study_y(0.);
                            rect(window, at(0., top), width, upper_y - top, tint(VIOLET, 24));
                            rect(window, at(0., lower_y), width, bottom - lower_y, tint(VIOLET, 24));
                            rect(window, at(0., upper_y), width, 1., tint(VIOLET, 115));
                            rect(window, at(0., lower_y), width, 1., tint(VIOLET, 115));
                            rect(window, at(0., study_y(50.)), width, 1., tint(MUTED, 85));
                            if lower_y - upper_y >= 14. {
                                for (level, y) in [(upper, upper_y), (lower, lower_y)] {
                                    axis_label(
                                        window,
                                        cx,
                                        at(width + 6., y - 7.),
                                        level.to_string().into(),
                                        VIOLET,
                                    );
                                }
                            } else {
                                axis_label(
                                    window,
                                    cx,
                                    at(width + 6., study_top + 3.),
                                    settings.rsi_band.label().into(),
                                    VIOLET,
                                );
                            }
                        }
                        let reference = match settings.study {
                            Study::RelativeVolume => Some((1., "1×")),
                            Study::Macd => Some((0., "0")),
                            _ => None,
                        };
                        if let Some((value, text)) = reference {
                            let level = study_y(value);
                            rect(window, at(0., level), width, 1., tint(MUTED, 100));
                            axis_label(window, cx, at(width + 6., (level - 7.).min(plot - 14.)), text.into(), MUTED);
                        }
                        for (index, value) in study_histogram.iter().enumerate().skip(first) {
                            if let Some(value) = value {
                                let position = study_y(*value as f32);
                                let zero = study_y(0.);
                                let change = *value;
                                rect(
                                    window,
                                    at(x(index) - dx * 0.23, position.min(zero)),
                                    (dx * 0.46).max(1.),
                                    (zero - position).abs().max(1.),
                                    tint(direction_color(change), if selected_bar == Some(index) { 230 } else { 109 }),
                                );
                            }
                        }
                        for line in &studies {
                            plot_series(window, line, &timestamps, first, period, |i, v| at(x(i), study_y(v)));
                            if let Some(index) = selected_bar
                                && let Some(value) = line.values[index]
                            {
                                let (center, level) = (x(index), study_y(value as f32));
                                rect(window, at(center - 3., level - 3.), 6., 6., rgb(INK));
                                rect(window, at(center - 2., level - 2.), 4., 4., rgb(line.color));
                            }
                        }
                        let values = [
                            studies.first().and_then(|line| line.values[readout_bar]),
                            studies.get(1).and_then(|line| line.values[readout_bar]),
                            study_histogram.get(readout_bar).copied().flatten(),
                        ];
                        let labels = study_captions(settings, values, candles[readout_bar].close, decimals, has_volume);
                        if let Some(label) = labels
                            .into_iter()
                            .find_map(|label| fit_axis_label(window, label, MUTED, width - 12.))
                        {
                            let _ = label.paint(at(8., study_top + 3.), px(14.), window, cx);
                        }
                    }
                    rect(window, at(0., plot), width, height - plot, rgb(PANEL));
                    if regime_height > 0.
                        && let Some(regimes) = &regimes
                    {
                        let visible = &regimes[first..];
                        let mut start = 0;
                        for segment in visible.chunk_by(|a, b| a == b) {
                            let (color, label) = regime_style(segment[0]);
                            let x0 = x(first + start) - dx / 2.;
                            let span = segment.len() as f32 * dx;
                            rect(
                                window,
                                at(x0, plot + 1.),
                                span - 1.,
                                regime_height - 2.,
                                tint(color, 43),
                            );
                            rect(
                                window,
                                at(x0, time_axis - 2.),
                                span - 1.,
                                1.,
                                tint(color, 200),
                            );
                            if regime_height >= 16. && span >= 45. {
                                axis_label(window, cx, at(x0 + 4., plot + 1.), label.into(), color);
                            }
                            start += segment.len();
                        }
                    }
                    rect(window, at(width, 0.), 1., height, rgb(EDGE));
                    rect(window, at(0., plot), width, 1., rgb(EDGE));
                    references.paint_labels(
                        window,
                        cx,
                        Bounds::new(origin, size(px(width), px(price_bottom))),
                        range,
                        y,
                    );
                    let cursor = local_cursor.or_else(|| {
                        let index = linked_index?;
                        Some(PlotCursor { index, price_y: None })
                    });
                    if peer.is_some() && linked_index.is_none() && price_bottom >= 36.
                        && let Some(label) = fit_axis_label(window, tr!("联动时段不在当前视图", "Linked time is outside this view"), MUTED, width - 12.)
                    {
                        rect(window, at(0., 0.), f32::from(label.width) + 12., 16., rgb(PANEL));
                        let _ = label.paint(at(6., 1.), px(14.), window, cx);
                    }
                    let mut price_rail = PriceRail::new(price_bottom);
                    if let Some(latest) = last_price.filter(|_| price_bottom >= 30.) {
                        let value = latest.value as f32;
                        let edge = if value > range.max {
                            "↑"
                        } else if value < range.min {
                            "↓"
                        } else {
                            ""
                        };
                        let rail = full_width - width;
                        let price_y = y(value.clamp(range.min, range.max));
                        if let Some(top) = price_rail.place(price_y, true) {
                            let source = if latest.from_trade { tr!("成", "T") } else { "K" };
                            let text = format!("{source}{edge} {:.decimals$}", latest.value);
                            let label = shape_label(window, text.into(), TEXT, px(10.));
                            let label = if label.width <= px(rail - 7.) {
                                Some(label)
                            } else {
                                fit_axis_label(
                                    window,
                                    format!("{edge}{:.decimals$}", latest.value),
                                    TEXT,
                                    rail - 7.,
                                )
                            };
                            rect(
                                window,
                                at(width + 1., top),
                                rail - 1.,
                                17.,
                                rgb(theme::SELECTED),
                            );
                            rect(window, at(width + 1., top), 2., 17., rgb(ICE));
                            if let Some(label) = label {
                                let _ = label.paint(at(width + 4., top + 1.), px(14.), window, cx);
                            }
                        }
                    }
                    let hover_price_top = cursor
                        .as_ref()
                        .and_then(|cursor| cursor.price_y)
                        .and_then(|y| price_rail.place(y, true));
                    for &(_, upper) in &zones {
                        if (range.min..=range.max).contains(&upper)
                            && let Some(top) = price_rail.place(y(upper), false)
                        {
                            rect(
                                window,
                                at(width + 1., top),
                                full_width - width - 1.,
                                16.,
                                tint(boundary, 60),
                            );
                            axis_label(
                                window,
                                cx,
                                at(width + 6., top + 1.),
                                format!("{upper:.decimals$}").into(),
                                boundary,
                            );
                        }
                    }
                    for price in ticks {
                        let precision = if range.max - range.min < 10. {
                            decimals
                        } else {
                            0
                        };
                        if let Some(top) = price_rail.place(y(price), false)
                            && let Some(label) = fit_axis_label(
                                window,
                                format!("{price:.precision$}"),
                                MUTED,
                                full_width - width - 8.,
                            )
                        {
                            let _ = label.paint(at(width + 6., top + 1.), px(14.), window, cx);
                        }
                    }
                    let time_badge = cursor.as_ref().and_then(|cursor| {
                        let index = cursor.index;
                        let clock = display_clock(timestamps[index], false);
                        let datetime = if simulation {
                            clock
                        } else {
                            format!("{} {clock}", date_label(timestamps[index]))
                        };
                        let label = match cursor.price_y {
                            Some(_) => shape_label(window, datetime.into(), TEXT, px(11.)),
                            None => {
                                let tagged = shape_label(
                                    window,
                                    format!("↔ {datetime}").into(),
                                    TEXT,
                                    px(11.),
                                );
                                if tagged.width + px(10.) <= px(width) {
                                    tagged
                                } else {
                                    shape_label(window, datetime.into(), TEXT, px(11.))
                                }
                            }
                        };
                        let label_width = f32::from(label.width) + 8.;
                        (label_width + 2. <= width).then(|| {
                            (
                                (x(index) - label_width / 2.).clamp(1., width - label_width),
                                label_width,
                                label,
                            )
                        })
                    });
                    let multi_day = !simulation
                        && timestamps[last].saturating_sub(timestamps[first]) >= 86_400_000;
                    let mut display_day = None;
                    for i in (first..=last).step_by(step) {
                        let label = if multi_day {
                            let day = display_date(timestamps[i]);
                            if display_day == day {
                                continue;
                            }
                            display_day = day;
                            date_label(timestamps[i])
                        } else {
                            display_clock(timestamps[i], false)
                        };
                        let line = shape_label(window, label.into(), MUTED, px(10.));
                        let label_width = f32::from(line.width);
                        let x =
                            (x(i) - label_width / 2.).clamp(2., (width - label_width - 2.).max(2.));
                        if time_badge.as_ref().is_some_and(|(left, span, _)| {
                            x + label_width + 3. > *left && x < left + span + 3.
                        }) {
                            continue;
                        }
                        let _ = line.paint(at(x, time_axis + 3.), px(14.), window, cx);
                    }
                    let readout = cursor
                        .as_ref()
                        .filter(|_| price_bottom >= 42.)
                        .map(|cursor| {
                            let bar = candles[cursor.index];
                            let open_high =
                                tr_format!("开 {:.decimals$}  高 {:.decimals$}", "O {:.decimals$}  H {:.decimals$}", bar.open, bar.high);
                            let low_close =
                                tr_format!("低 {:.decimals$}  收 {:.decimals$}", "L {:.decimals$}  C {:.decimals$}", bar.low, bar.close);
                            let volume =
                                has_volume.then(|| tr_format!("量 {:.4} {units}", "Vol {:.4} {units}", bar.volume));
                            let full = match &volume {
                                Some(volume) => format!("{open_high}  {low_close}  {volume}"),
                                None => format!("{open_high}  {low_close}"),
                            };
                            let full = shape_label(window, full.into(), TEXT, px(11.));
                            let mut lines = if full.width + px(12.) <= px(width) {
                                vec![full]
                            } else {
                                [
                                    Some(open_high),
                                    Some(low_close),
                                    volume.filter(|_| price_bottom >= 70. && volume_height == 0.),
                                ]
                                .into_iter()
                                .flatten()
                                .map(|row| shape_label(window, row.into(), TEXT, px(11.)))
                                .filter(|line| line.width + px(12.) <= px(width))
                                .collect()
                            };
                            if price_bottom >= 72.
                                && let Some((closed, Some(shape))) = shapes.as_ref().map(|shapes| shapes[cursor.index])
                            {
                                let pattern = if !closed { tr!("盘中 ", "Live ") } else if shape.inside { tr!("内包 ", "Inside ") } else if shape.outside { tr!("外包 ", "Outside ") } else { "" };
                                let label = tr_format!(
                                    "{pattern}实体 {:.0}%  上影 {:.0}%  下影 {:.0}%  收盘位置 {:.0}%", "{pattern}Body {:.0}%  upper wick {:.0}%  lower wick {:.0}%  close location {:.0}%",
                                    shape.body_fraction * 100., shape.upper_wick_fraction * 100.,
                                    shape.lower_wick_fraction * 100., shape.close_location * 100.,
                                );
                                if let Some(line) = fit_axis_label(window, label, MUTED, width - 12.) {
                                    lines.push(line);
                                } else {
                                    let summary = [
                                        tr_format!("{pattern}实体 {:.0}%  收位 {:.0}%", "{pattern}Body {:.0}%  close position {:.0}%", shape.body_fraction * 100., shape.close_location * 100.),
                                        tr_format!("上影 {:.0}%  下影 {:.0}%", "Upper wick {:.0}%  lower wick {:.0}%", shape.upper_wick_fraction * 100., shape.lower_wick_fraction * 100.),
                                    ];
                                    let remaining = ((price_bottom / 15.) as usize).saturating_sub(lines.len() + 1);
                                    lines.extend(summary.into_iter().take(remaining)
                                        .filter_map(|text| fit_axis_label(window, text, MUTED, width - 12.)));
                                }
                            }
                            lines
                        })
                        .unwrap_or_default();
                    let overlay_readout = cursor.as_ref().filter(|_| price_bottom >= 65.)
                        .map(|cursor| {
                            let max_rows = ((price_bottom * 0.45 / 15.) as usize)
                                .clamp(2, 6).saturating_sub(readout.len());
                            OverlayReadout::layout(window, &overlays, cursor.index, decimals, width - 12., max_rows)
                        })
                        .unwrap_or_default();
                    let readout_height = (readout.len() + overlay_readout.rows) as f32 * 15.;
                    if let Some(marker) = marker
                        && (range.min..=range.max).contains(&marker.price)
                        && width >= 100.
                    {
                        let top = readout_height + 3.;
                        if price_bottom - top >= 18. {
                            let full =
                                format!("{} · {:.decimals$}", marker.label, marker.event_price);
                            let label = shape_label(window, full.into(), TEXT, px(11.));
                            let label = if f32::from(label.width) + 14. <= width {
                                label
                            } else {
                                shape_label(window, marker.label.into(), TEXT, px(11.))
                            };
                            let badge_width = f32::from(label.width) + 10.;
                            if badge_width + 4. <= width {
                                let center = x(marker.bar);
                                let left = if center + 7. + badge_width <= width {
                                    center + 7.
                                } else {
                                    (center - 7. - badge_width).max(2.)
                                };
                                let label_y = (y(marker.event_price.clamp(range.min, range.max))
                                    - 19.)
                                    .clamp(top, price_bottom - 17.);
                                rect(window, at(left, label_y), badge_width, 16., rgb(PANEL));
                                rect(window, at(left, label_y), 2., 16., rgb(marker.color));
                                let _ =
                                    label.paint(at(left + 6., label_y + 1.), px(14.), window, cx);
                            }
                        }
                    }
                    if let Some(PlotCursor { index, price_y }) = cursor {
                        let center = x(index);
                        if let Some(my) = price_y {
                            rect(window, at(center, 0.), 1., time_axis, tint(ICE, 155));
                            let price = range.max
                                - (my - 6.) / (price_bottom - 12.).max(1.)
                                    * (range.max - range.min);
                            rect(window, at(0., my), width, 1., tint(ICE, 125));
                            if let Some(axis_y) = hover_price_top {
                                rect(
                                    window,
                                    at(width + 1., axis_y),
                                    full_width - width - 1.,
                                    16.,
                                    rgb(0x264960),
                                );
                                let price_label = shape_label(
                                    window,
                                    format!("{price:.decimals$}").into(),
                                    TEXT,
                                    px(11.),
                                );
                                if price_label.width + px(6.) <= px(full_width - width) {
                                    let _ = price_label.paint(
                                        at(width + 4., axis_y + 1.),
                                        px(14.),
                                        window,
                                        cx,
                                    );
                                } else if let Some(price_label) = fit_axis_label(
                                    window,
                                    format!("{price:.decimals$}"),
                                    TEXT,
                                    full_width - width - 6.,
                                ) {
                                    let _ = price_label.paint(
                                        at(width + 3., axis_y + 1.),
                                        px(14.),
                                        window,
                                        cx,
                                    );
                                }
                            }
                        } else {
                            for dash in (0..time_axis as usize).step_by(8) {
                                let y = dash as f32;
                                rect(
                                    window,
                                    at(center, y),
                                    1.,
                                    (time_axis - y).min(4.),
                                    tint(ICE, 175),
                                );
                            }
                        }
                        if let Some((bx, label_width, time_label)) = time_badge {
                            rect(
                                window,
                                at(bx, time_axis + 2.),
                                label_width,
                                16.,
                                rgb(0x264960),
                            );
                            let _ =
                                time_label.paint(at(bx + 4., time_axis + 3.), px(14.), window, cx);
                        }
                        for line in overlays.iter().zip(&channel_spans).flat_map(|(overlay, spans)| {
                            overlay.lines.iter().enumerate().filter_map(move |(i, line)| {
                                (spans.is_none() || i != 1 || settings.channel_midline).then_some(line)
                            })
                        }) {
                            if let Some(value) = line.values[index].map(|value| value as f32)
                                .filter(|value| (range.min..=range.max).contains(value))
                            {
                                let level = y(value);
                                rect(window, at(center - 3., level - 3.), 6., 6., rgb(INK));
                                rect(window, at(center - 2., level - 2.), 4., 4., rgb(line.color));
                            }
                        }
                        if readout_height > 0. {
                            let card_width = readout
                                .iter()
                                .map(|line| f32::from(line.width))
                                .fold(f32::from(overlay_readout.width), f32::max)
                                + 12.;
                            rect(window, at(0., 0.), card_width, readout_height, rgb(PANEL));
                            for (row, line) in readout.iter().enumerate() {
                                let _ =
                                    line.paint(at(6., 1. + row as f32 * 15.), px(14.), window, cx);
                            }
                            for (row, left, line) in overlay_readout.items {
                                let location = at(6. + f32::from(left), 1. + (readout.len() + row) as f32 * 15.);
                                let _ = line.paint(location, px(14.), window, cx);
                            }
                        }
                    }
                },
            )
            .size_full(),
        )
}

#[derive(Clone)]
struct ChartAnalysis {
    regimes: Rc<[Option<Regime>]>,
    zones: Rc<[Zone]>,
    channel: Option<drawings::AutoChannel>,
}

impl ChartAnalysis {
    fn new(bars: &[Bar], period: u64, preset: Sensitivity, channel_enabled: bool) -> Self {
        let engine = || MarketStructure::new(preset.config()).expect("valid structure preset");
        let mut structure = engine();
        let mut preceding = None::<u64>;
        let mut segment = 0;
        let regimes: Rc<[_]> = bars
            .iter()
            .enumerate()
            .map(|(i, bar)| {
                if preceding.is_some_and(|time| bar.time.checked_sub(time) != Some(period)) {
                    structure = engine();
                    segment = i;
                }
                preceding = Some(bar.time);
                bar.closed.then(|| structure.push_closed(bar.candle).regime)
            })
            .collect();
        let channel = if channel_enabled {
            let end = bars.iter().take_while(|bar| bar.closed).count();
            end.checked_sub(1)
                .filter(|&index| index >= segment)
                .and_then(|index| {
                    drawings::auto_channel(&bars[segment..=index], regimes[index]?, preset)
                })
        } else {
            None
        };
        Self {
            regimes,
            zones: structure.zones().into(),
            channel,
        }
    }
}

struct CachedChartAnalysis {
    closed: Vec<Bar>,
    forming: Option<u64>,
    interval: Interval,
    preset: Sensitivity,
    channel_enabled: bool,
    analysis: ChartAnalysis,
}

#[derive(Default)]
struct ChartAnalysisCache(Option<CachedChartAnalysis>);

impl ChartAnalysisCache {
    fn get(
        &mut self,
        bars: &[Bar],
        interval: Interval,
        preset: Sensitivity,
        channel_enabled: bool,
    ) -> ChartAnalysis {
        let forming = bars.last().filter(|bar| !bar.closed).map(|bar| bar.time);
        let closed = &bars[..bars.len() - usize::from(forming.is_some())];
        if let Some(entry) = &self.0
            && entry.interval == interval
            && entry.preset == preset
            && entry.channel_enabled == channel_enabled
            && entry.forming == forming
            && entry.closed == closed
        {
            return entry.analysis.clone();
        }
        let analysis = ChartAnalysis::new(bars, interval.duration(), preset, channel_enabled);
        self.0 = Some(CachedChartAnalysis {
            closed: closed.to_vec(),
            forming,
            interval,
            preset,
            channel_enabled,
            analysis: analysis.clone(),
        });
        analysis
    }
}

fn regime_style(regime: Option<Regime>) -> (u32, &'static str) {
    match regime {
        Some(Regime::Uptrend) => (direction_color(1.), tr!("上涨", "Uptrend")),
        Some(Regime::Downtrend) => (direction_color(-1.), tr!("下跌", "Downtrend")),
        Some(Regime::Range) => (VIOLET, tr!("震荡", "Range")),
        Some(Regime::Undetermined) => (MUTED, tr!("待定", "Pending")),
        None => (0xffcb79, tr!("未收盘", "Open")),
    }
}

fn study_captions(
    settings: ChartSettings,
    [primary, signal, histogram]: [Option<f64>; 3],
    close: f64,
    decimals: usize,
    has_volume: bool,
) -> [String; 2] {
    let name = settings.study_label();
    match settings.study {
        Study::Macd => {
            let signed = |value: Option<f64>| match value {
                Some(0.) => format!("{:.decimals$}", 0.),
                Some(value) => format!("{value:+.decimals$}"),
                None => "—".into(),
            };
            let (dif, dea, bar) = (signed(primary), signed(signal), signed(histogram));
            [
                tr_format!(
                    "{name}  DIF {dif}  DEA {dea}  柱 {bar}",
                    "{name}  DIF {dif}  DEA {dea}  Hist {bar}"
                ),
                tr_format!(
                    "DIF {dif}  DEA {dea}  柱 {bar}",
                    "DIF {dif}  DEA {dea}  Hist {bar}"
                ),
            ]
        }
        Study::Atr => primary.map_or_else(
            || [format!("{name}  —"), name.clone()],
            |value| {
                let amount = format!("{name}  {value:.decimals$}");
                let detail = if close > 0. {
                    format!("{amount} USDT  ·  {:.2}%", 100. * value / close)
                } else {
                    format!("{amount} USDT")
                };
                [detail, amount]
            },
        ),
        Study::Rsi | Study::RelativeVolume => {
            let value = match (settings.study, primary) {
                (Study::Rsi, Some(value)) => format!("{value:.1}"),
                (_, Some(value)) => format!("{value:.2}×"),
                (Study::RelativeVolume, None) if !has_volume => {
                    tr!("成交量数据不可用", "Volume unavailable").into()
                }
                _ => "—".into(),
            };
            [format!("{name}  {value}"), value]
        }
        Study::Off | Study::Volume => [name.clone(), name],
    }
}

fn plot_series(
    window: &mut Window,
    series: &PlotSeries,
    timestamps: &[u64],
    first: usize,
    period: u64,
    at: impl Fn(usize, f32) -> Point<Pixels>,
) {
    let runs = channel_runs(timestamps, &series.values, &series.values, first, period);
    paint_channel_line(window, &runs, series, false, at);
}

fn axis_label(
    window: &mut Window,
    cx: &mut App,
    origin: Point<Pixels>,
    text: gpui::SharedString,
    color: u32,
) {
    let line = shape_label(window, text, color, px(10.));
    let _ = line.paint(origin, px(14.), window, cx);
}

fn shape_label(
    window: &mut Window,
    text: gpui::SharedString,
    color: u32,
    size: Pixels,
) -> gpui::ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: window.text_style().font(),
        color: rgb(color).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window.text_system().shape_line(text, size, &[run], None)
}

fn measured_caption<const N: usize>(
    choices: [gpui::SharedString; N],
    color: u32,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            let origin = bounds.origin + point(px(0.), (bounds.size.height - px(14.)) / 2.);
            for text in &choices {
                let line = shape_label(window, text.clone(), color, px(11.));
                if line.width <= bounds.size.width {
                    let _ = line.paint(origin, px(14.), window, cx);
                    break;
                }
            }
        },
    )
    .size_full()
}

fn fit_axis_label(
    window: &mut Window,
    text: impl Into<gpui::SharedString>,
    color: u32,
    available: f32,
) -> Option<gpui::ShapedLine> {
    let text = text.into();
    let line = shape_label(window, text.clone(), color, px(10.));
    if line.width <= px(available) {
        return Some(line);
    }
    let size = (10. * available / f32::from(line.width)).max(8.);
    let compact = shape_label(window, text, color, px(size));
    (compact.width <= px(available)).then_some(compact)
}

fn chart_event_label(
    window: &mut Window,
    cx: &mut App,
    plot: Bounds<Pixels>,
    anchor: Point<Pixels>,
    text: String,
    color: u32,
) -> bool {
    let height = px(16.);
    if plot.size.height < height + px(4.) {
        return false;
    }
    let left = plot.left() + px(3.);
    let right = plot.right() - px(3.);
    let gap = px(12.);
    let room_right = right - anchor.x - gap;
    let room_left = anchor.x - gap - left;
    let Some(label) = fit_axis_label(
        window,
        text,
        TEXT,
        f32::from(room_right.max(room_left) - px(10.)),
    ) else {
        return false;
    };
    let width = label.width + px(10.);
    let (x, edge, tail) = if width <= room_right {
        (anchor.x + gap, anchor.x + gap, anchor.x + px(4.))
    } else {
        (anchor.x - gap - width, anchor.x - gap, anchor.x - px(4.))
    };
    let y = (anchor.y - height / 2.).clamp(plot.top() + px(2.), plot.bottom() - height - px(2.));
    let mid = y + height / 2.;
    stroke(
        window,
        [point(tail, anchor.y), point(edge, mid)],
        1.,
        tint(color, 200),
    );
    rect(window, point(x, y), width.into(), height.into(), rgb(PANEL));
    rect(
        window,
        point(if edge == x { x } else { edge - px(2.) }, y),
        2.,
        height.into(),
        rgb(color),
    );
    let _ = label.paint(point(x + px(5.), y + px(1.)), px(14.), window, cx);
    true
}

fn tint(color: u32, alpha: u8) -> Rgba {
    rgba((color << 8) | u32::from(alpha))
}

fn rect(
    window: &mut Window,
    origin: Point<Pixels>,
    width: f32,
    height: f32,
    color: impl Into<Background>,
) {
    window.paint_quad(fill(
        Bounds::new(origin, size(px(width), px(height))),
        color,
    ));
}

fn stroke(
    window: &mut Window,
    points: impl IntoIterator<Item = Point<Pixels>>,
    width: f32,
    color: Rgba,
) {
    let mut points = points.into_iter();
    let Some(first) = points.next() else { return };
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(first);
    for point in points {
        path.line_to(point);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn paint_signal_evidence(
    window: &mut Window,
    evidence: analysis_panels::PriceEvidence,
    marker: ChartMarker,
    phase: Option<f32>,
    locate: impl Fn(u64, f32) -> Option<Point<Pixels>>,
) {
    use analysis_panels::PriceEvidence;

    let diamond = |window: &mut Window, center: Point<Pixels>, radius: Pixels| {
        let top = center - point(px(0.), radius);
        stroke(
            window,
            [
                top,
                center + point(radius, px(0.)),
                center + point(px(0.), radius),
                center - point(radius, px(0.)),
                top,
            ],
            1.35,
            tint(marker.color, 235),
        );
    };
    let mut path = PathBuilder::stroke(px(1.4)).dash_array(&[px(5.), px(3.)]);
    let sweep = |window: &mut Window, start: Point<Pixels>, end: Point<Pixels>, directed: bool| {
        let Some(phase) = phase else {
            return;
        };
        let fade = (1. - phase).powf(1.3);
        let position = |factor| {
            point(
                start.x + (end.x - start.x) * factor,
                start.y + (end.y - start.y) * factor,
            )
        };
        let progress = 1. - (1. - phase).powi(3);
        let (a, b) = if directed {
            (position((progress - 0.28).max(0.)), position(progress))
        } else {
            (
                position((1. - progress) / 2.),
                position((1. + progress) / 2.),
            )
        };
        stroke(window, [a, b], 7., tint(marker.color, (72. * fade) as u8));
        stroke(window, [a, b], 2., tint(marker.color, (240. * fade) as u8));
    };
    match evidence {
        PriceEvidence::Divergence { first, second } => {
            let start = locate(first.0, first.1 as f32);
            let end = locate(second, marker.price);
            if let Some((start, end)) = start.zip(end) {
                path.move_to(start);
                path.line_to(end);
                sweep(window, start, end, true);
            }
            for center in start.into_iter().chain(end) {
                diamond(window, center, px(4.));
            }
        }
        PriceEvidence::Absorption { pivot, tests } => {
            let pivot = locate(pivot, marker.price);
            let tests = tests
                .into_iter()
                .flatten()
                .filter_map(|time| locate(time, marker.price));
            let mut points = pivot.into_iter().chain(tests);
            if let Some(start) = points.next() {
                path.move_to(start);
                let mut end = start;
                for center in points {
                    diamond(window, center, px(3.));
                    end = center;
                }
                path.line_to(end);
                sweep(window, start, end, false);
            }
            if let Some(pivot) = pivot {
                diamond(window, pivot, px(5.));
            }
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, tint(marker.color, 185));
    }
}

#[cfg(test)]
mod chart_state_tests {
    use super::*;

    #[test]
    fn channel_paths_split_at_missing_values_and_missing_candles() {
        let timestamps = [0, 60, 120, 180, 240, 300, 420, 480, 540, 600];
        let lower = [Some(5.); 10];
        let mut upper = [Some(10.); 10];
        upper[3] = None;
        assert_eq!(
            channel_runs(&timestamps, &lower, &upper, 1, 60),
            [1..3, 4..6, 6..10]
        );
        assert!(channel_runs(&timestamps, &lower, &upper, 9, 60).is_empty());
    }

    #[test]
    fn overlay_readout_uses_the_hovered_band_and_vwap_session() {
        let make_bar = |time, close| Bar {
            time,
            closed: true,
            candle: Candle {
                open: close,
                high: close,
                low: close,
                close,
                volume: 1.,
            },
        };
        let midnight = instruments::DAY_MS;
        let bars = [
            make_bar(midnight - 120_000, 10.),
            make_bar(midnight - 60_000, 20.),
            make_bar(midnight, 40.),
        ];
        let candles = bars.map(|bar| bar.candle);
        let closes = candles.map(|candle| candle.close);
        let settings = ChartSettings {
            overlays: [true, false, false, true, true],
            sma_period: 2,
            donchian_period: 2,
            interval: Interval::M1,
            ..ChartSettings::default()
        };
        let ranges = continuous_ranges(&bars, settings.interval.duration());
        let plots = overlays(&bars, &candles, &closes, &ranges, settings);
        assert_eq!(plots[0].captions(0, 2)[0], "SMA —");
        assert_eq!(plots[0].captions(1, 2)[0], "SMA 15.00");
        assert_eq!(
            plots[1].captions(1, 2),
            ["唐奇安 下 10.00 中 15.00 上 20.00", "唐奇安 10.00–20.00"]
        );
        assert_eq!(
            plots[2].captions(1, 2)[0],
            tr!(
                "K 线 VWAP · 日内数据不足",
                "Candle VWAP · incomplete session"
            )
        );
        assert_eq!(plots[2].captions(2, 2)[0], "K 线 VWAP 40.00");
    }

    #[test]
    fn indicator_windows_and_strokes_restart_at_missing_candles() {
        let bars = [
            (0, 10.),
            (60_000, 20.),
            (180_000, 40.),
            (240_000, 50.),
            (300_000, 60.),
        ]
        .map(|(time, close)| Bar {
            time,
            closed: true,
            candle: Candle {
                open: close,
                high: close,
                low: close,
                close,
                volume: 1.,
            },
        });
        let candles = bars.map(|bar| bar.candle);
        let closes = candles.map(|candle| candle.close);
        let settings = ChartSettings {
            interval: Interval::M1,
            sma_period: 2,
            ema_period: 2,
            bollinger_period: 2,
            donchian_period: 2,
            overlays: [true; Overlay::ALL.len()],
            ..Default::default()
        };
        let ranges = continuous_ranges(&bars, settings.interval.duration());
        assert_eq!(ranges, [0..2, 2..5]);
        let plots = overlays(&bars, &candles, &closes, &ranges, settings);
        for plot in &plots[..4] {
            assert!(plot.lines.iter().all(|line| line.values[2].is_none()));
            assert!(plot.lines.iter().all(|line| line.values[3].is_some()));
        }
        assert_eq!(
            plots[0].lines[0].values,
            [None, Some(15.), None, Some(45.), Some(55.)]
        );
        assert_eq!(
            plots[4].lines[0].values,
            [Some(10.), Some(15.), None, None, None]
        );
        let [returns] = segmented_studies(&ranges, |range| [indicators::rsi(&closes[range], 1)]);
        assert_eq!(returns[2], None);
        let timestamps = bars.map(|bar| bar.time);
        let values = closes.map(Some);
        assert_eq!(
            channel_runs(&timestamps, &values, &values, 0, 60_000),
            ranges
        );
    }

    #[test]
    fn study_readouts_distinguish_missing_values_from_zero() {
        let settings = |study| ChartSettings {
            study,
            ..ChartSettings::default()
        };
        let macd = study_captions(
            settings(Study::Macd),
            [Some(-1.25), None, Some(0.)],
            100.,
            2,
            true,
        );
        assert_eq!(macd[1], "DIF -1.25  DEA —  柱 0.00");
        let atr = study_captions(settings(Study::Atr), [Some(2.), None, None], 80., 2, true);
        assert_eq!(atr[0], "ATR 14  2.00 USDT  ·  2.50%");
        let relative_volume = |value| {
            study_captions(
                settings(Study::RelativeVolume),
                [value, None, None],
                80.,
                2,
                true,
            )
        };
        assert_eq!(relative_volume(Some(0.))[1], "0.00×");
        assert_eq!(relative_volume(None)[1], "—");
    }

    #[test]
    fn candle_shape_compares_only_contiguous_closed_predecessors() {
        let prior = Bar {
            time: 0,
            closed: true,
            candle: Candle {
                open: 10.,
                high: 14.,
                low: 8.,
                close: 12.,
                volume: 1.,
            },
        };
        let current = Bar {
            time: 60_000,
            closed: true,
            candle: Candle {
                open: 10.,
                high: 13.,
                low: 9.,
                close: 11.,
                volume: 1.,
            },
        };
        let shape = observed_candle_shape(&[prior, current], 1, Interval::M1).unwrap();
        assert!(shape.inside);
        assert_eq!(shape.body_fraction, 0.25);
        assert!(
            !observed_candle_shape(&[prior, current], 1, Interval::M5)
                .unwrap()
                .inside
        );
        let unsettled_prior = Bar {
            closed: false,
            ..prior
        };
        assert!(
            !observed_candle_shape(&[unsettled_prior, current], 1, Interval::M1)
                .unwrap()
                .inside
        );
    }

    #[test]
    fn pair_search_inserts_and_replaces_at_the_caret() {
        let mut search = PairSearch::default();
        search.replace("bt/usdt");
        search.move_to(2, false);
        search.replace("c");
        assert_eq!(search.text, "BTC/USDT");
        assert_eq!(search.caret, 3);
        search.move_to(0, false);
        search.move_to(3, true);
        search.replace(" eth ");
        assert_eq!(search.text, "ETH/USDT");
        assert!(search.selection().is_empty());
    }

    #[test]
    fn chart_panning_hit_does_not_include_price_or_time_axes() {
        let bounds = Bounds::new(point(px(20.), px(30.)), size(px(400.), px(240.)));
        assert!(chart_gesture_hit(bounds, point(px(40.), px(60.))).is_some());
        assert!(chart_gesture_hit(bounds, point(px(395.), px(60.))).is_none());
        assert!(chart_gesture_hit(bounds, point(px(40.), px(259.))).is_none());
        assert!(chart_gesture_hit(bounds, point(px(40.), px(29.))).is_none());
    }

    #[test]
    fn provisional_candle_does_not_generate_confirmed_state() {
        let candle = Candle {
            open: 100.,
            high: 103.,
            low: 95.,
            close: 102.,
            volume: 1.,
        };
        let mut bars: [Bar; 4] = std::array::from_fn(|i| Bar {
            time: i as u64 * Interval::M5.duration(),
            candle,
            closed: i < 3,
        });
        let mut cache = ChartAnalysisCache::default();
        let pending = cache.get(&bars, Interval::M5, Sensitivity::Standard, false);
        assert_eq!(
            pending.regimes.as_ref(),
            [
                Some(Regime::Undetermined),
                Some(Regime::Undetermined),
                Some(Regime::Undetermined),
                None,
            ]
        );
        bars[3].candle.close = 101.;
        let refreshed = cache.get(&bars, Interval::M5, Sensitivity::Standard, false);
        assert!(Rc::ptr_eq(&pending.regimes, &refreshed.regimes));
        bars[3].closed = true;
        let closed = cache.get(&bars, Interval::M5, Sensitivity::Standard, false);
        assert!(!Rc::ptr_eq(&pending.regimes, &closed.regimes));
        assert_eq!(closed.regimes.as_ref(), [Some(Regime::Undetermined); 4]);
    }
}
