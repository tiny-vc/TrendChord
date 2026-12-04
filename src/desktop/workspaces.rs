use std::{fs, io, time::Duration};

use gpui::{App, Bounds, Global, Pixels, Window, WindowBounds, WindowId, point, px, size};
use serde::{Deserialize, Serialize};

use super::{
    TermWorkspaceSettings, Terminal,
    dock::{Dock, Pane},
    instruments::Instrument,
    preferences::{self, Preferences},
};

const FILE: &str = "workspaces.json";
const DEBOUNCE: Duration = Duration::from_millis(350);
const MIN_WIDTH: f32 = 535.;
const MIN_HEIGHT: f32 = 420.;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub dock: Dock,
    #[serde(default)]
    pub settings: TermWorkspaceSettings,
    #[serde(default)]
    pub placement: Option<Placement>,
}

impl Workspace {
    pub fn new(dock: Dock, settings: TermWorkspaceSettings) -> Self {
        Self {
            dock,
            settings,
            placement: None,
        }
    }

    pub fn starting_bounds(
        &self,
        cx: &App,
        secondary: bool,
    ) -> (Bounds<Pixels>, Option<gpui::DisplayId>) {
        let size = if secondary {
            size(px(820.), px(590.))
        } else {
            size(px(1180.), px(750.))
        };
        let fallback = (Bounds::centered(None, size, cx), None);
        let Some(placement) = self
            .placement
            .as_ref()
            .filter(|placement| placement.valid())
        else {
            return fallback;
        };
        if let Some(uuid) = placement.display.as_ref() {
            let Some(display) = cx
                .displays()
                .into_iter()
                .find(|display| display.uuid().is_ok_and(|id| id.to_string() == *uuid))
            else {
                return fallback;
            };
            return placement
                .restore(&[display.bounds()])
                .map_or(fallback, |frame| {
                    (placement.content_bounds(frame), Some(display.id()))
                });
        }
        if let Some(display) = cx.primary_display() {
            placement
                .restore(&[display.bounds()])
                .map_or(fallback, |frame| {
                    (placement.content_bounds(frame), Some(display.id()))
                })
        } else {
            fallback
        }
    }

    pub fn load() -> Vec<Self> {
        let Some(bytes) = preferences::config_file(FILE).and_then(|path| fs::read(path).ok())
        else {
            return Vec::new();
        };
        decode(&bytes)
    }
}

fn decode(bytes: &[u8]) -> Vec<Workspace> {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    if value.get("version").and_then(serde_json::Value::as_u64) != Some(1) {
        return Vec::new();
    }
    let Some(windows) = value.get("windows").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    windows
        .iter()
        .filter_map(|entry| {
            let mut workspace: Workspace = serde_json::from_value(entry.clone()).ok()?;
            workspace.dock.normalize();
            workspace.settings.normalize();
            workspace.placement = workspace.placement.filter(|placement| placement.valid());
            Some(workspace)
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    #[serde(default)]
    chrome: Option<[i32; 2]>,
    #[serde(default)]
    display: Option<String>,
}

impl Placement {
    pub fn current(window: &Window, cx: &App) -> Option<Self> {
        let WindowBounds::Windowed(bounds) = window.window_bounds() else {
            return None;
        };
        let content = window.viewport_size();
        let placement = Self {
            x: f32::from(bounds.origin.x).round() as i32,
            y: f32::from(bounds.origin.y).round() as i32,
            width: f32::from(bounds.size.width).round() as i32,
            height: f32::from(bounds.size.height).round() as i32,
            chrome: Some([
                f32::from(bounds.size.width - content.width).round().max(0.) as i32,
                f32::from(bounds.size.height - content.height)
                    .round()
                    .max(0.) as i32,
            ]),
            display: window
                .display(cx)
                .and_then(|display| display.uuid().ok())
                .map(|uuid| uuid.to_string()),
        };
        placement.valid().then_some(placement)
    }

    fn content_bounds(&self, frame: Bounds<Pixels>) -> Bounds<Pixels> {
        let [chrome_width, chrome_height] = self
            .chrome
            .unwrap_or([0, if cfg!(target_os = "macos") { 32 } else { 0 }]);
        Bounds::new(
            frame.origin,
            size(
                (frame.size.width - px(chrome_width.clamp(0, 160) as f32)).max(px(1.)),
                (frame.size.height - px(chrome_height.clamp(0, 160) as f32)).max(px(1.)),
            ),
        )
    }

    fn valid(&self) -> bool {
        self.width > 0 && self.height > 0
    }

    fn restore(&self, monitors: &[Bounds<Pixels>]) -> Option<Bounds<Pixels>> {
        let stored = Bounds::new(
            point(px(self.x as f32), px(self.y as f32)),
            size(px(self.width as f32), px(self.height as f32)),
        );
        let mut largest = 0.;
        let mut display = None;
        for monitor in monitors {
            let x =
                f32::from(stored.right().min(monitor.right()) - stored.left().max(monitor.left()))
                    .max(0.);
            let y =
                f32::from(stored.bottom().min(monitor.bottom()) - stored.top().max(monitor.top()))
                    .max(0.);
            if x * y > largest {
                largest = x * y;
                display = Some(*monitor);
            }
        }
        let monitor = display?;
        let w = stored.size.width.max(px(MIN_WIDTH)).min(monitor.size.width);
        // Leave the title bar visible on the display used for restoration.
        let top = monitor.top() + px(28.);
        let h = stored
            .size
            .height
            .max(px(MIN_HEIGHT))
            .min((monitor.bottom() - top).max(px(1.)));
        Some(Bounds::new(
            point(
                stored.left().clamp(monitor.left(), monitor.right() - w),
                stored.top().clamp(top, (monitor.bottom() - h).max(top)),
            ),
            size(w, h),
        ))
    }
}

#[derive(Default)]
pub struct Registry {
    open: Vec<(WindowId, Workspace)>,
    last_closed: Option<Workspace>,
    dirty: bool,
    pending_flush: bool,
}

impl Global for Registry {}

impl Registry {
    pub(super) fn auxiliary_demand(&self, instrument: Instrument) -> [bool; 3] {
        let mut demand = [false; 3];
        for (_, workspace) in &self.open {
            let uses = |pane| {
                workspace.dock.contains(pane)
                    && workspace.settings.instrument_for(pane) == instrument
            };
            demand[0] |= uses(Pane::Flow) || uses(Pane::Signals);
            demand[1] |= uses(Pane::Depth);
            for (index, pane) in [Pane::Chart, Pane::Trend].into_iter().enumerate() {
                if uses(pane) {
                    let settings = workspace.settings.charts[index];
                    demand[0] |=
                        settings.trade_vwap || settings.profile_levels || settings.live_candle;
                    demand[2] |= settings.best_quotes;
                }
            }
        }
        demand
    }

    pub fn install(cx: &mut App) {
        cx.set_global(Self::default());
        cx.on_window_closed(|cx| {
            let ids: Vec<_> = cx
                .windows()
                .into_iter()
                .map(|window| window.window_id())
                .collect();
            let registry = cx.global_mut::<Self>();
            registry.close_missing(&ids);
            registry.flush();
        })
        .detach();
        cx.on_app_quit(|cx| {
            for handle in cx
                .windows()
                .into_iter()
                .filter_map(|window| window.downcast::<Terminal>())
            {
                let _ = handle.update(cx, |terminal, window, cx| {
                    if terminal.preview.is_none() {
                        let snapshot = terminal.workspace_snapshot(window, cx);
                        Self::record(cx, window.window_handle().window_id(), snapshot);
                    }
                });
            }
            cx.global_mut::<Self>().flush();
            async {}
        })
        .detach();
    }

    pub fn record(cx: &mut App, id: WindowId, mut workspace: Workspace) {
        if workspace.placement.is_none() {
            workspace.placement = cx
                .global::<Self>()
                .open
                .iter()
                .find(|(existing, _)| *existing == id)
                .and_then(|(_, snapshot)| snapshot.placement.clone());
        }
        if cx
            .global::<Self>()
            .open
            .iter()
            .any(|(existing, snapshot)| *existing == id && *snapshot == workspace)
        {
            return;
        }
        let registry = cx.global_mut::<Self>();
        if let Some((_, saved)) = registry
            .open
            .iter_mut()
            .find(|(existing, _)| *existing == id)
        {
            *saved = workspace;
        } else {
            registry.open.push((id, workspace));
        }
        registry.dirty = true;
        if !registry.pending_flush {
            registry.pending_flush = true;
            let delay = cx.background_executor().timer(DEBOUNCE);
            cx.spawn(async move |cx| {
                delay.await;
                let _ = cx.update(|cx| {
                    let registry = cx.global_mut::<Self>();
                    registry.pending_flush = false;
                    registry.flush();
                });
            })
            .detach();
        }
    }

    fn close_missing(&mut self, ids: &[WindowId]) {
        self.open.retain(|(id, workspace)| {
            let keep = ids.contains(id);
            if !keep {
                self.last_closed = Some(workspace.clone());
                self.dirty = true;
            }
            keep
        });
    }

    fn flush(&mut self) {
        if !self.dirty {
            return;
        }
        let windows: Vec<_> = if self.open.is_empty() {
            self.last_closed.iter().collect()
        } else {
            self.open.iter().map(|(_, snapshot)| snapshot).collect()
        };
        if windows.is_empty() {
            return;
        }
        let result = (|| -> io::Result<()> {
            let file = preferences::config_file(FILE)
                .ok_or_else(|| io::Error::other("workspace location unavailable"))?;
            let payload = serde_json::json!({ "version": 1, "windows": windows });
            preferences::write_config(&file, &serde_json::to_vec_pretty(&payload)?)
        })();
        match result {
            Ok(()) => self.dirty = false,
            Err(error) => eprintln!("could not save workspaces: {error}"),
        }
    }
}

pub fn fresh(preferences: Preferences) -> Workspace {
    Workspace::new(preferences.dock(), TermWorkspaceSettings::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChangeBasis, ChartType, Interval, MarketKind, Pair, Pane, Preset};

    #[test]
    fn fresh_workspaces_use_order_flow_by_default_and_respect_a_saved_layout() {
        let workspace = fresh(Preferences::default());
        assert_eq!(workspace.dock.panes(0), [Pane::Chart, Pane::Flow]);
        assert_eq!(workspace.dock.panes(1), [Pane::Depth, Pane::Events]);
        assert_eq!(workspace.dock, Dock::default());

        let mut preferences: Preferences =
            serde_json::from_str(r#"{"layout":"multi_period"}"#).unwrap();
        assert_eq!(fresh(preferences.clone()).dock, Preset::MultiPeriod.dock());
        preferences.layout = Preset::Focus;
        assert_eq!(fresh(preferences).dock, Preset::Focus.dock());
    }

    #[test]
    fn auxiliary_feeds_only_follow_the_panels_that_still_need_them() {
        let mut chart = Workspace::new(Preset::Focus.dock(), TermWorkspaceSettings::default());
        chart.settings.pair = Pair::BTC;
        chart.settings.charts[0].live_candle = false;
        chart.settings.charts[0].profile_levels = false;
        chart.settings.charts[0].trade_vwap = false;
        chart.settings.charts[0].best_quotes = true;
        let mut depth = Workspace::new(Preset::Focus.dock(), TermWorkspaceSettings::default());
        depth.dock.set_visible(Pane::Chart, false);
        depth.dock.set_visible(Pane::Depth, true);
        depth.settings.pair = Pair::BTC;
        let instrument = chart.settings.instrument_for(Pane::Chart);
        let mut registry = Registry::default();
        registry.open = vec![(WindowId::from(1), chart), (WindowId::from(2), depth)];
        assert_eq!(registry.auxiliary_demand(instrument), [false, true, true]);
        registry.close_missing(&[WindowId::from(2)]);
        assert_eq!(registry.auxiliary_demand(instrument), [false, true, false]);
        registry.close_missing(&[]);
        assert_eq!(registry.auxiliary_demand(instrument), [false; 3]);
    }

    #[test]
    fn perpetual_settings_round_trip_and_legacy_windows_use_defaults() {
        use crate::{liquidation_chart::Filter, perpetual_panel::Settings};

        let mut workspace = Workspace::new(Preset::Focus.dock(), TermWorkspaceSettings::default());
        let custom = Settings {
            interest_trend: false,
            premium_trend: false,
            show_liquidations: true,
            liquidation_filter: Filter {
                minutes: 3,
                minimum_usdt: 50_000,
            },
        };
        workspace.settings.perpetual = custom;
        let mut json = serde_json::json!({ "version": 1, "windows": [workspace] });
        let read = |json: &serde_json::Value| {
            decode(&serde_json::to_vec(json).unwrap())[0]
                .settings
                .perpetual
        };
        assert_eq!(read(&json), custom);
        json["windows"][0]["settings"]["perpetual"]["liquidation_filter"] =
            serde_json::json!({ "minutes": 2, "minimum_usdt": 5_000 });
        assert_eq!(
            read(&json),
            Settings {
                liquidation_filter: Filter::default(),
                ..custom
            }
        );
        json["windows"][0]["settings"]
            .as_object_mut()
            .unwrap()
            .remove("perpetual");
        assert_eq!(read(&json), Settings::default());
    }

    #[test]
    fn saves_multiple_window_layouts_and_panel_options() {
        let mut first = Workspace::new(Preset::OrderFlow.dock(), TermWorkspaceSettings::default());
        first.dock.resize_columns(1000., 578.);
        first.settings.charts[0].interval = Interval::M15;
        first.settings.charts[0].kind = ChartType::Line;
        first.settings.charts[0].basis_line = true;
        first.settings.pair = Pair::ETH;
        first.settings.market_kind = MarketKind::Perpetual;
        first.settings.pane_pairs[Pane::Depth as usize] = Some(Pair::SOL);
        first.settings.change_basis = ChangeBasis::UtcOpen;
        first.placement = Some(Placement {
            x: 100,
            y: 100,
            width: 950,
            height: 560,
            chrome: Some([0, 32]),
            display: None,
        });
        let second = Workspace::new(Preset::Focus.dock(), TermWorkspaceSettings::default());
        let expected = [first, second];
        let json = serde_json::json!({ "version": 1, "windows": expected });
        assert_eq!(decode(&serde_json::to_vec(&json).unwrap()), expected);
        let mut legacy = json;
        legacy["windows"][0]["settings"]
            .as_object_mut()
            .unwrap()
            .remove("market_kind");
        let old_settings = decode(&serde_json::to_vec(&legacy).unwrap())[0].settings;
        assert_eq!(old_settings.instrument().kind, MarketKind::Spot);
        assert_eq!(
            old_settings.instrument_for(Pane::Depth).kind,
            MarketKind::Spot
        );
        let mut registry = Registry {
            open: expected
                .into_iter()
                .enumerate()
                .map(|(i, workspace)| (WindowId::from(i as u64 + 1), workspace))
                .collect(),
            ..Registry::default()
        };
        registry.close_missing(&[WindowId::from(2)]);
        assert_eq!(registry.open.len(), 1);
        assert!(!registry.open[0].1.dock.contains(Pane::Flow));
        registry.close_missing(&[]);
        assert!(registry.open.is_empty());
        assert!(registry.last_closed.unwrap().dock.contains(Pane::Chart));
    }

    #[test]
    fn placement_is_clamped_to_current_display() {
        let display = Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(800.)));
        let far = Placement {
            x: 3000,
            y: 20,
            width: 840,
            height: 600,
            chrome: Some([0, 32]),
            display: None,
        };
        assert!(far.restore(&[display]).is_none());
        let partly_off = Placement {
            x: 1000,
            y: 780,
            width: 840,
            height: 600,
            chrome: Some([0, 32]),
            display: None,
        };
        let restored = partly_off.restore(&[display]).unwrap();
        assert!(restored.right() <= display.right());
        assert!(restored.bottom() <= display.bottom());
        assert!(restored.top() >= display.top());
        assert_eq!(
            partly_off.content_bounds(restored).size.height,
            restored.size.height - px(32.)
        );
    }

    #[test]
    fn legacy_five_panel_arrays_restore_existing_workspace() {
        let settings = TermWorkspaceSettings {
            pair: Pair::ETH,
            ..Default::default()
        };
        let expected = Workspace::new(Preset::OrderFlow.dock(), settings);
        let mut value = serde_json::json!({ "version": 1, "windows": [expected] });
        for field in [
            "/windows/0/dock/weights",
            "/windows/0/settings/pane_pairs",
            "/windows/0/settings/pane_market_kinds",
        ] {
            value
                .pointer_mut(field)
                .unwrap()
                .as_array_mut()
                .unwrap()
                .truncate(5);
        }
        let restored = decode(&serde_json::to_vec(&value).unwrap());
        assert_eq!(restored, [expected]);
        let instrument = restored[0].settings.instrument_for(Pane::Perpetual);
        assert_eq!(instrument.pair, Pair::ETH);
        assert_eq!(instrument.kind, MarketKind::Perpetual);
    }

    #[test]
    fn analysis_panes_and_overlays_restore_with_their_own_settings() {
        use crate::{flow::DeltaUnit, market_data::Interval};

        let mut dock = Preset::OrderFlow.dock();
        dock.set_visible(Pane::Patterns, true);
        dock.set_visible(Pane::Signals, true);
        let mut settings = TermWorkspaceSettings {
            pattern_interval: Interval::M1,
            pattern_kinds: [false; 7],
            signal_interval: Interval::M5,
            signal_kinds: [true, false],
            signal_unit: DeltaUnit::Quote,
            ..Default::default()
        };
        settings.charts[0].auto_channel = true;
        settings.charts[0].manual_drawings = false;
        settings.pattern_rules.doji_body_percent = 15;
        settings.absorption_rules.minimum_total_usdt = 10_000;

        let expected = Workspace::new(dock, settings);
        let mut value = serde_json::json!({ "version": 1, "windows": [expected] });
        assert_eq!(decode(&serde_json::to_vec(&value).unwrap()), [expected]);
        let saved_settings = value
            .pointer_mut("/windows/0/settings")
            .unwrap()
            .as_object_mut()
            .unwrap();
        saved_settings.remove("pattern_rules");
        saved_settings.remove("absorption_rules");
        let restored = decode(&serde_json::to_vec(&value).unwrap());
        assert_eq!(restored[0].settings.pattern_rules, Default::default());
        assert_eq!(restored[0].settings.absorption_rules, Default::default());
    }

    #[test]
    fn indicator_parameters_round_trip_and_old_workspaces_keep_their_defaults() {
        use crate::chart_settings::{MacdPreset, RsiBand};
        use crate::flow::{CvdOrigin, DeltaDisplay, DeltaUnit};

        let mut settings = TermWorkspaceSettings::default();
        settings.charts[0].macd_preset = MacdPreset::Standard;
        settings.charts[0].bollinger_deviation_tenths = 25;
        settings.charts[0].channel_fill = false;
        settings.charts[0].channel_midline = false;
        settings.charts[0].rsi_band = RsiBand::Narrow;
        settings.flow.profile_value_area = 90;
        settings.flow.delta_unit = DeltaUnit::Quote;
        settings.flow.delta_display = DeltaDisplay::Cumulative;
        settings.flow.cvd_origin = CvdOrigin::UtcDay;
        let expected = Workspace::new(Preset::OrderFlow.dock(), settings);
        let mut value = serde_json::json!({ "version": 1, "windows": [expected] });
        assert_eq!(decode(&serde_json::to_vec(&value).unwrap()), [expected]);

        let settings = value.pointer_mut("/windows/0/settings").unwrap();
        let chart = settings["charts"][0].as_object_mut().unwrap();
        chart.remove("macd_preset");
        chart.remove("bollinger_deviation_tenths");
        chart.remove("channel_fill");
        chart.remove("channel_midline");
        chart.remove("rsi_band");
        settings["flow"]
            .as_object_mut()
            .unwrap()
            .remove("profile_value_area");
        settings["flow"]
            .as_object_mut()
            .unwrap()
            .remove("delta_unit");
        settings["flow"]
            .as_object_mut()
            .unwrap()
            .remove("delta_display");
        let flow = settings["flow"].as_object_mut().unwrap();
        flow.remove("cvd_origin");
        flow.insert("cvd_visible".into(), serde_json::json!(true));
        let decoded = decode(&serde_json::to_vec(&value).unwrap());
        let settings = decoded[0].settings;
        assert_eq!(settings.charts[0].macd_preset.periods(), (6, 13, 5));
        assert_eq!(settings.charts[0].bollinger_deviation_tenths, 20);
        assert!(settings.charts[0].channel_fill);
        assert!(settings.charts[0].channel_midline);
        assert_eq!(settings.charts[0].rsi_band.bounds(), (30, 70));
        assert_eq!(settings.flow.profile_value_area, 70);
        assert_eq!(settings.flow.delta_unit, DeltaUnit::Base);
        assert_eq!(settings.flow.delta_display, DeltaDisplay::Both);
        assert_eq!(settings.flow.cvd_origin, CvdOrigin::Visible);
    }
}
