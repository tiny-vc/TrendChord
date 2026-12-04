use std::cell::Cell;

use gpui::Rgba;
use serde::{Deserialize, Serialize};

pub const HOVER: u32 = 0x25354a;
pub const SELECTED: u32 = 0x23374e;
pub const CVD_COLOR: u32 = 0x8da8ff;
pub const SMA_COLOR: u32 = 0xb4c9e8;
pub const POC_COLOR: u32 = 0xc6a3ff;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

thread_local! {
    // GPUI renders each application window on the same UI thread.
    static ACTIVE: Cell<Theme> = const { Cell::new(Theme::Dark) };
    static DIRECTIONS: Cell<DirectionPalette> = const { Cell::new(DirectionPalette::GreenUp) };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectionPalette {
    #[default]
    GreenUp,
    RedUp,
    BlueOrange,
}

impl DirectionPalette {
    pub const ALL: [Self; 3] = [Self::GreenUp, Self::RedUp, Self::BlueOrange];

    pub fn label(self) -> &'static str {
        match self {
            Self::GreenUp => tr!("绿涨红跌", "Green up / red down"),
            Self::RedUp => tr!("红涨绿跌", "Red up / green down"),
            Self::BlueOrange => tr!("蓝涨橙跌", "Blue up / orange down"),
        }
    }

    pub fn colors(self) -> [u32; 2] {
        match self {
            Self::GreenUp => [super::UP, super::DOWN],
            Self::RedUp => [super::DOWN, super::UP],
            Self::BlueOrange => [0x70adff, 0xffaa65],
        }
    }

    pub fn install(self) {
        DIRECTIONS.set(self);
    }
}

pub fn direction_color(change: f64) -> u32 {
    let [up, down] = DIRECTIONS.with(|active| active.get().colors());
    if change > 0. {
        up
    } else if change < 0. {
        down
    } else {
        super::MUTED
    }
}

impl Theme {
    pub const ALL: [Self; 2] = [Self::Dark, Self::Light];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => tr!("深色 · 深空", "Dark · Deep Space"),
            Self::Light => tr!("浅色 · 雾白", "Light · Mist"),
        }
    }

    pub fn install(self) {
        ACTIVE.set(self);
        #[cfg(target_os = "macos")]
        if let Some(main) = objc2::MainThreadMarker::new() {
            use objc2_app_kit::{
                NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication,
            };

            // AppKit exports these immutable singleton names.
            let name = unsafe {
                match self {
                    Self::Dark => NSAppearanceNameDarkAqua,
                    Self::Light => NSAppearanceNameAqua,
                }
            };
            let appearance = NSAppearance::appearanceNamed(name);
            NSApplication::sharedApplication(main).setAppearance(appearance.as_deref());
        }
    }

    pub fn color(self, source: u32) -> u32 {
        if self == Self::Dark {
            return source;
        }
        match source {
            // Chart, chrome, separators and readouts.
            0x090c14 => 0xf8faff,
            0x101521 => 0xeef2f9,
            0x242e40 => 0xc3ccdc,
            0x91a3be => 0x536781,
            0xe6efff => 0x182638,

            // Keep directional and structure colors legible against light surfaces.
            0x64e9c3 => 0x007657,
            0xfd718b => 0xb7234a,
            0x70adff => 0x245baf,
            0xffaa65 => 0xa54805,
            0x63dcff => 0x006b8a,
            super::VIOLET => 0x684ab4,
            0xffcb79 => 0x8b5110,
            0xf9c36d => 0x865411,
            0xf596bb => 0xaf477a,
            0x98f2ad => 0x187a4b,
            0xf1faff => 0x174b66,
            CVD_COLOR => 0x3c55a0,
            SMA_COLOR => 0x455e80,
            POC_COLOR => 0x633990,

            // Hover, selection, form surfaces, cursor tags and grid.
            0x202a3e => 0xe0e8f4,
            0x26364d => 0xd5e4f4,
            0x264960 => 0xcde6f5,
            0x151b2a => 0xf6f8fc,
            0x3b4860 | 0x384761 => 0x97a7bf,
            SELECTED => 0xd7ecf6,
            HOVER => 0xdbeaf5,
            0x161d2e => 0xf8faff,
            0x29344b => 0xaab8cb,
            _ => source,
        }
    }
}

pub fn rgb(color: u32) -> Rgba {
    gpui::rgb(ACTIVE.with(|active| active.get().color(color)))
}

pub fn rgba(color: u32) -> Rgba {
    let mapped = ACTIVE.with(|active| active.get().color(color >> 8));
    gpui::rgba((mapped << 8) | (color & 255))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: u32) -> f64 {
        let linear = |channel| {
            let value = f64::from(channel) / 255.;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color >> 16)
            + 0.7152 * linear((color >> 8) & 255)
            + 0.0722 * linear(color & 255)
    }

    #[test]
    fn market_colors_and_text_remain_legible_on_interactive_rows() {
        for theme in Theme::ALL {
            for background in [super::super::INK, HOVER, SELECTED] {
                for foreground in [
                    super::super::TEXT,
                    super::super::MUTED,
                    super::super::ICE,
                    super::super::UP,
                    super::super::DOWN,
                    0x70adff,
                    0xffaa65,
                    CVD_COLOR,
                    SMA_COLOR,
                    POC_COLOR,
                    super::super::VIOLET,
                    0xffcb79,
                ] {
                    let a = luminance(theme.color(background));
                    let b = luminance(theme.color(foreground));
                    assert!(
                        (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5,
                        "{theme:?} contrast for #{foreground:06x} on #{background:06x}"
                    );
                }
            }
        }
    }

    #[test]
    fn essential_readouts_remain_legible_in_both_themes() {
        for theme in Theme::ALL {
            for background in [0x090c14, 0x101521, 0x151b2a] {
                for foreground in [0xe6efff, 0x91a3be] {
                    let a = luminance(theme.color(background));
                    let b = luminance(theme.color(foreground));
                    assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) > 4.5);
                }
            }
        }
    }
}
