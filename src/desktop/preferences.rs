use std::{fs, io, path::PathBuf};

use serde::{Deserialize, Serialize};

use super::{
    Audio, Motion, Theme,
    display_time::DisplayZone,
    dock::{Dock, Preset},
    instruments::{Instrument, Pair},
    live_structure::Sensitivity,
    locale::Language,
    market_data::Interval,
    theme::DirectionPalette,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub language: Language,
    pub layout: Preset,
    pub theme: Theme,
    pub direction_palette: DirectionPalette,
    #[serde(deserialize_with = "deserialize_favorites")]
    pub perpetual_favorites: Vec<Pair>,
    pub display_zone: DisplayZone,
    #[serde(deserialize_with = "deserialize_favorites")]
    pub favorites: Vec<Pair>,
    pub show_exchange_time: bool,
    pub show_frame_rate: bool,
    pub motion: Motion,
    pub audio: Audio,
    pub trade_sound: bool,
    pub structure_sound: super::live_structure::EventFilter,
    pub structure_watches: Vec<StructureWatch>,
    pub liquidation_sound: bool,
    pub flow_signal_sound: bool,
    pub volume: u8,
    structure_presets: Vec<StructurePreference>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StructureWatch {
    pub instrument: Instrument,
    pub interval: Interval,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct StructurePreference {
    instrument: Instrument,
    interval: Interval,
    preset: Sensitivity,
}

fn deserialize_favorites<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Pair>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum SavedFavorites {
        Legacy([bool; 4]),
        Symbols(Vec<Pair>),
    }
    Ok(match SavedFavorites::deserialize(deserializer)? {
        SavedFavorites::Legacy(flags) => Pair::DEFAULTS
            .into_iter()
            .zip(flags)
            .filter_map(|(pair, selected)| selected.then_some(pair))
            .collect(),
        SavedFavorites::Symbols(pairs) => pairs,
    })
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            language: Language::default(),
            layout: Preset::default(),
            theme: Theme::Dark,
            direction_palette: DirectionPalette::default(),
            perpetual_favorites: vec![Pair::BTC, Pair::ETH],
            display_zone: DisplayZone::default(),
            favorites: vec![Pair::BTC, Pair::ETH],
            show_exchange_time: true,
            show_frame_rate: false,
            motion: Motion::Full,
            audio: Audio::Muted,
            trade_sound: false,
            structure_sound: super::live_structure::ALL_EVENTS,
            structure_watches: Vec::new(),
            liquidation_sound: false,
            flow_signal_sound: false,
            volume: 35,
            structure_presets: Vec::new(),
        }
    }
}

impl Preferences {
    pub fn set_structure_watch(&mut self, watch: StructureWatch, enabled: bool) {
        if enabled && !self.structure_watches.contains(&watch) {
            self.structure_watches.push(watch);
        } else if !enabled {
            self.structure_watches.retain(|saved| *saved != watch);
        }
    }

    pub fn structure_preset(&self, instrument: Instrument, interval: Interval) -> Sensitivity {
        self.structure_presets
            .iter()
            .rev()
            .find(|entry| (entry.instrument, entry.interval) == (instrument, interval))
            .map_or(Sensitivity::Standard, |entry| {
                entry.preset.parameters().sensitivity()
            })
    }

    pub fn set_structure_preset(
        &mut self,
        instrument: Instrument,
        interval: Interval,
        preset: Sensitivity,
    ) {
        let preset = preset.parameters().sensitivity();
        self.structure_presets
            .retain(|entry| (entry.instrument, entry.interval) != (instrument, interval));
        if preset != Sensitivity::Standard {
            self.structure_presets.push(StructurePreference {
                instrument,
                interval,
                preset,
            });
        }
    }

    pub fn load() -> Self {
        config_file("preferences.json")
            .and_then(|path| fs::read(path).ok())
            .and_then(|data| Self::decode(&data))
            .unwrap_or_default()
    }

    fn decode(data: &[u8]) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_slice(data).ok()?;
        let legacy_focus = value.get("layout").is_none()
            && value
                .get("focus_workspace")
                .and_then(serde_json::Value::as_bool)
                == Some(true);
        let mut prefs: Self = serde_json::from_value(value).ok()?;
        if legacy_focus {
            prefs.layout = Preset::Focus;
        }
        prefs.volume = prefs.volume.min(100);
        if prefs.motion == Motion::Reduced {
            prefs.motion = Motion::Full;
        }
        prefs.display_zone = prefs.display_zone.adjusted(0);
        let mut seen = std::collections::HashSet::new();
        prefs.structure_watches.retain(|watch| seen.insert(*watch));
        Some(prefs)
    }

    pub fn save(&self) -> io::Result<()> {
        let destination = config_file("preferences.json")
            .ok_or_else(|| io::Error::other("settings directory unavailable"))?;
        write_config(&destination, &serde_json::to_vec_pretty(self)?)
    }

    pub fn dock(&self) -> Dock {
        self.layout.dock()
    }
}

pub(super) fn config_file(name: &str) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    let base = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
    #[cfg(target_os = "windows")]
    let base =
        PathBuf::from(std::env::var_os("APPDATA").or_else(|| std::env::var_os("LOCALAPPDATA"))?);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("TrendChord").join(name))
}

pub(super) fn write_config(destination: &std::path::Path, data: &[u8]) -> io::Result<()> {
    let parent = destination
        .parent()
        .ok_or_else(|| io::Error::other("settings directory unavailable"))?;
    fs::create_dir_all(parent)?;
    let temporary = destination.with_extension(format!("{}.tmp", std::process::id()));
    let result = fs::write(&temporary, data).and_then(|()| fs::rename(&temporary, destination));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structure_watches_round_trip_without_duplicate_market_periods() {
        use crate::instruments::MarketKind;
        let spot = Instrument {
            kind: MarketKind::Spot,
            pair: Pair::BTC,
        };
        let m1 = StructureWatch {
            instrument: spot,
            interval: Interval::M1,
        };
        let m5 = StructureWatch {
            interval: Interval::M5,
            ..m1
        };
        let perpetual = StructureWatch {
            instrument: Instrument {
                kind: MarketKind::Perpetual,
                ..spot
            },
            ..m1
        };
        let mut prefs = Preferences::decode(b"{}").unwrap();
        assert!(prefs.structure_watches.is_empty());
        for watch in [m1, m1, m5, perpetual] {
            prefs.set_structure_watch(watch, true);
        }
        assert_eq!(prefs.structure_watches, [m1, m5, perpetual]);
        let mut value = serde_json::to_value(prefs).unwrap();
        value["structure_watches"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::to_value(m1).unwrap());
        let mut restored = Preferences::decode(&serde_json::to_vec(&value).unwrap()).unwrap();
        assert_eq!(restored.structure_watches, [m1, m5, perpetual]);
        restored.set_structure_watch(m1, false);
        assert_eq!(restored.structure_watches, [m5, perpetual]);
    }

    #[test]
    fn structure_presets_persist_only_for_the_selected_market_and_interval() {
        use crate::instruments::MarketKind;
        use crate::live_structure::StructureParameters;

        let spot = Instrument {
            kind: MarketKind::Spot,
            pair: Pair::BTC,
        };
        let perpetual = Instrument {
            kind: MarketKind::Perpetual,
            ..spot
        };
        let mut prefs = Preferences::decode(b"{}").unwrap();
        assert_eq!(
            prefs.structure_preset(spot, Interval::M1),
            Sensitivity::Standard
        );
        prefs.set_structure_preset(spot, Interval::M1, Sensitivity::Sensitive);
        prefs.set_structure_preset(perpetual, Interval::M1, Sensitivity::Steady);
        let custom = StructureParameters {
            swing_bars: 4,
            zone_bps: 50,
            breakout_bps: 0,
        }
        .sensitivity();
        prefs.set_structure_preset(spot, Interval::M15, custom);
        let mut restored = Preferences::decode(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert_eq!(
            restored.structure_preset(spot, Interval::M1),
            Sensitivity::Sensitive
        );
        assert_eq!(
            restored.structure_preset(spot, Interval::M5),
            Sensitivity::Standard
        );
        assert_eq!(restored.structure_preset(spot, Interval::M15), custom);
        assert_eq!(
            restored.structure_preset(perpetual, Interval::M15),
            Sensitivity::Standard
        );
        assert_eq!(
            restored.structure_preset(perpetual, Interval::M1),
            Sensitivity::Steady
        );
        restored.set_structure_preset(spot, Interval::M1, Sensitivity::Standard);
        assert_eq!(restored.structure_presets.len(), 2);
        assert_eq!(
            restored.structure_preset(spot, Interval::M1),
            Sensitivity::Standard
        );
    }

    #[test]
    fn legacy_favorites_and_new_symbols_round_trip_independently() {
        let mut prefs = Preferences::decode(
            br#"{"favorites":[false,true,false,true],"perpetual_favorites":[true,false,false,false]}"#
        ).unwrap();
        assert_eq!(prefs.favorites, vec![Pair::ETH, Pair::BNB]);
        assert_eq!(prefs.perpetual_favorites, vec![Pair::BTC]);
        prefs
            .favorites
            .push(Pair::from_symbol("币安人生USDT").unwrap());
        assert_eq!(
            Preferences::decode(&serde_json::to_vec(&prefs).unwrap()),
            Some(prefs)
        );
    }

    #[test]
    fn legacy_reduced_motion_remains_enabled_and_off_stays_off() {
        let prefs = |data: &[u8]| Preferences::decode(data).unwrap().motion;
        assert_eq!(prefs(br#"{"motion":"reduced"}"#), Motion::Full);
        assert_eq!(prefs(br#"{"motion":"off"}"#), Motion::Off);
        assert_eq!(Motion::Full.limited(true), Motion::Reduced);
        assert_eq!(Motion::Off.limited(true), Motion::Off);
    }

    #[test]
    fn preferences_preserve_defaults_and_restore_focus_layout() {
        use super::super::Pane;

        let prefs =
            Preferences::decode(br#"{"focus_workspace":true,"audio":"pulse","theme":"light"}"#)
                .unwrap();
        assert_eq!(prefs.layout, Preset::Focus);
        assert_eq!(prefs.theme, Theme::Light);
        assert!(prefs.show_exchange_time);
        assert!(!prefs.show_frame_rate);
        assert_eq!(prefs.audio, Audio::Pulse);
        let dock = prefs.dock();
        assert!(dock.contains(Pane::Chart));
        assert!(!dock.contains(Pane::Events));
        assert_eq!(
            prefs,
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap()
        );
    }
}
#[test]
fn language_persists_and_missing_or_unknown_values_use_chinese() {
    let legacy = Preferences::decode(br#"{"volume":25}"#).unwrap();
    assert_eq!(legacy.language, Language::ChineseSimplified);
    let unknown = Preferences::decode(br#"{"language":"future_locale","volume":25}"#).unwrap();
    assert_eq!(unknown.language, Language::ChineseSimplified);
    assert_eq!(unknown.volume, 25);
    let english = Preferences {
        language: Language::English,
        ..legacy
    };
    let saved = serde_json::to_vec(&english).unwrap();
    assert_eq!(Preferences::decode(&saved).unwrap(), english);
}
