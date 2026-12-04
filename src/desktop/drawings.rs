use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};

use super::{instruments::Instrument, live_structure::Sensitivity, market_data::Bar, preferences};
use price_action::market_structure::Regime;
use price_action::structure::{Side, swings};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub time: u64,
    pub price: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Horizontal,
    Trend,
    Parallel,
    Rectangle,
}

impl Tool {
    pub const ALL: [Self; 4] = [
        Self::Horizontal,
        Self::Trend,
        Self::Parallel,
        Self::Rectangle,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Horizontal => tr!("水平线", "Horizontal line"),
            Self::Trend => tr!("趋势线", "Trend line"),
            Self::Parallel => tr!("平行通道", "Parallel channel"),
            Self::Rectangle => tr!("区间矩形", "Range rectangle"),
        }
    }

    pub fn prompt(self, used: usize) -> &'static str {
        match (self, used) {
            (Self::Horizontal, _) => tr!(
                "点击价格放置水平线",
                "Click a price to place a horizontal line"
            ),
            (_, 0) => tr!("点击设置起点", "Click to set the start"),
            (Self::Parallel, 2) => tr!("点击设置平行边界", "Click to set the parallel boundary"),
            _ => tr!("点击设置终点", "Click to set the end"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Shape {
    Horizontal {
        price: f64,
    },
    Trend {
        start: Anchor,
        end: Anchor,
    },
    Parallel {
        start: Anchor,
        end: Anchor,
        offset: f64,
    },
    Rectangle {
        start: Anchor,
        end: Anchor,
    },
}

impl Shape {
    pub fn tool(self) -> Tool {
        match self {
            Self::Horizontal { .. } => Tool::Horizontal,
            Self::Trend { .. } => Tool::Trend,
            Self::Parallel { .. } => Tool::Parallel,
            Self::Rectangle { .. } => Tool::Rectangle,
        }
    }

    pub fn first_price(self) -> f64 {
        match self {
            Self::Horizontal { price } => price,
            Self::Trend { start, .. }
            | Self::Parallel { start, .. }
            | Self::Rectangle { start, .. } => start.price,
        }
    }

    fn valid(self) -> bool {
        let valid_price = |price: f64| price.is_finite() && price > 0.;
        match self {
            Self::Horizontal { price } => valid_price(price),
            Self::Trend { start, end } => {
                start.time != end.time && valid_price(start.price) && valid_price(end.price)
            }
            Self::Rectangle { start, end } => {
                start.time != end.time
                    && start.price != end.price
                    && valid_price(start.price)
                    && valid_price(end.price)
            }
            Self::Parallel { start, end, offset } => {
                start.time != end.time
                    && offset != 0.
                    && valid_price(start.price)
                    && valid_price(end.price)
                    && valid_price(start.price + offset)
                    && valid_price(end.price + offset)
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Draft {
    pub tool: Tool,
    pub replacement: Option<u64>,
    pub anchors: [Option<Anchor>; 2],
}

impl Draft {
    pub fn new(tool: Tool, replacement: Option<u64>) -> Self {
        Self {
            tool,
            replacement,
            anchors: [None, None],
        }
    }

    pub fn preview(self, point: Anchor) -> Option<Shape> {
        let result = match (self.tool, self.anchors) {
            (Tool::Horizontal, _) => Shape::Horizontal { price: point.price },
            (Tool::Trend, [Some(start), _]) | (Tool::Parallel, [Some(start), None]) => {
                Shape::Trend { start, end: point }
            }
            (Tool::Parallel, [Some(start), Some(end)]) => Shape::Parallel {
                start,
                end,
                offset: point.price - line_price(start, end, point.time),
            },
            (Tool::Rectangle, [Some(start), _]) => Shape::Rectangle { start, end: point },
            _ => return None,
        };
        result.valid().then_some(result)
    }

    pub fn place(&mut self, point: Anchor) -> Option<Shape> {
        if matches!(self.tool, Tool::Horizontal) {
            return self.preview(point);
        }
        match self.anchors {
            [None, _] => self.anchors[0] = Some(point),
            [Some(start), None] if self.tool == Tool::Parallel && start.time != point.time => {
                self.anchors[1] = Some(point);
            }
            _ if self.tool != Tool::Parallel || self.anchors[1].is_some() => {
                return self.preview(point);
            }
            _ => {}
        }
        None
    }
}

fn distance(time: u64, base: u64) -> f64 {
    (i128::from(time) - i128::from(base)) as f64
}

pub fn line_price(start: Anchor, end: Anchor, time: u64) -> f64 {
    start.price
        + (end.price - start.price) * distance(time, start.time) / distance(end.time, start.time)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    pub id: u64,
    pub instrument: Instrument,
    pub shape: Shape,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    entries: Vec<Drawing>,
    next_id: u64,
}

impl Store {
    pub fn load() -> Self {
        preferences::config_file("drawings.json")
            .and_then(|path| fs::read(path).ok())
            .and_then(|data| Self::decode(&data))
            .unwrap_or_default()
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let mut saved: Self = serde_json::from_slice(bytes).ok()?;
        let mut ids = std::collections::HashSet::new();
        saved
            .entries
            .retain(|entry| entry.shape.valid() && ids.insert(entry.id));
        saved.next_id = saved.next_id.max(
            saved
                .entries
                .iter()
                .map(|entry| entry.id)
                .max()
                .unwrap_or(0),
        );
        Some(saved)
    }

    pub fn save(&self) -> io::Result<()> {
        let path = preferences::config_file("drawings.json")
            .ok_or_else(|| io::Error::other("drawing storage unavailable"))?;
        self.save_at(&path)
    }

    fn save_at(&self, path: &Path) -> io::Result<()> {
        preferences::write_config(path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn drawings(
        &self,
        instrument: Instrument,
    ) -> impl DoubleEndedIterator<Item = Drawing> + '_ {
        self.entries
            .iter()
            .copied()
            .filter(move |entry| entry.instrument == instrument)
    }

    pub fn put(&mut self, instrument: Instrument, id: Option<u64>, shape: Shape) -> bool {
        if !shape.valid() {
            return false;
        }
        if let Some(id) = id {
            let Some(entry) = self
                .entries
                .iter_mut()
                .find(|entry| entry.id == id && entry.instrument == instrument)
            else {
                return false;
            };
            entry.shape = shape;
        } else {
            let Some(id) = self.next_id.checked_add(1) else {
                return false;
            };
            self.next_id = id;
            self.entries.push(Drawing {
                id,
                instrument,
                shape,
            });
        }
        true
    }

    pub fn remove(&mut self, instrument: Instrument, id: u64) -> bool {
        let count = self.entries.len();
        self.entries
            .retain(|entry| entry.id != id || entry.instrument != instrument);
        self.entries.len() != count
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoChannel {
    pub start: Anchor,
    pub end: Anchor,
    pub offset: f64,
    pub confirmed_at: u64,
    pub through: u64,
    pub regime: Regime,
}

pub fn auto_channel(
    closed: &[Bar],
    regime: Regime,
    sensitivity: Sensitivity,
) -> Option<AutoChannel> {
    let side = match regime {
        Regime::Uptrend => Side::Low,
        Regime::Downtrend => Side::High,
        _ => return None,
    };
    let config = sensitivity.config();
    let window = &closed[closed.len().saturating_sub(config.lookback)..];
    let candles: Vec<_> = window.iter().map(|bar| bar.candle).collect();
    let pivots = swings(&candles, config.swing_left, config.swing_right);
    let mut anchors = pivots.iter().rev().filter(|pivot| pivot.side == side);
    let (recent, older) = (anchors.next()?, anchors.next()?);
    let start = Anchor {
        time: window[older.bar].time,
        price: older.price,
    };
    let end = Anchor {
        time: window[recent.bar].time,
        price: recent.price,
    };
    let direction = if side == Side::Low { 1. } else { -1. };
    if direction * (end.price - start.price) <= 0. {
        return None;
    }
    let offset = pivots
        .iter()
        .filter(|pivot| pivot.side != side && (older.bar..=recent.bar).contains(&pivot.bar))
        .map(|pivot| direction * (pivot.price - line_price(start, end, window[pivot.bar].time)))
        .fold(0., f64::max)
        * direction;
    if offset == 0.
        || window[recent.confirmed_at..].iter().any(|bar| {
            let baseline = line_price(start, end, bar.time);
            direction * (bar.candle.close - baseline) < -baseline.abs() * config.breakout_buffer
        })
    {
        return None;
    }
    Some(AutoChannel {
        start,
        end,
        offset,
        confirmed_at: window[recent.confirmed_at].time,
        through: window.last()?.time,
        regime,
    })
}

pub fn paint(
    window: &mut gpui::Window,
    bounds: gpui::Bounds<gpui::Pixels>,
    visible: (u64, u64),
    shape: Shape,
    color: u32,
    x: impl Fn(u64) -> f32,
    y: impl Fn(f64) -> f32,
) {
    use super::{stroke, tint};
    use gpui::{ContentMask, PathBuilder, point, px};

    let at = |x, y| bounds.origin + point(px(x), px(y));
    let (start, end, offsets, rectangle) = match shape {
        Shape::Horizontal { price } => {
            if (0. ..f32::from(bounds.size.height)).contains(&y(price)) {
                stroke(
                    window,
                    [at(0., y(price)), at(bounds.size.width.into(), y(price))],
                    1.25,
                    tint(color, 230),
                );
            }
            return;
        }
        Shape::Trend { start, end } => (start, end, None, false),
        Shape::Parallel { start, end, offset } => (start, end, Some(offset), false),
        Shape::Rectangle { start, end } => (start, end, Some(end.price - start.price), true),
    };
    let from = start.time.min(end.time).max(visible.0);
    let to = start.time.max(end.time).min(visible.1);
    if from >= to {
        return;
    }
    let line = |time| {
        if rectangle {
            start.price
        } else {
            line_price(start, end, time)
        }
    };
    let base = [at(x(from), y(line(from))), at(x(to), y(line(to)))];
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        if let Some(offset) = offsets {
            let outer = [
                at(x(from), y(line(from) + offset)),
                at(x(to), y(line(to) + offset)),
            ];
            let mut area = PathBuilder::fill();
            area.move_to(base[0]);
            area.line_to(base[1]);
            area.line_to(outer[1]);
            area.line_to(outer[0]);
            area.close();
            if let Ok(area) = area.build() {
                window.paint_path(area, tint(color, if rectangle { 24 } else { 19 }));
            }
            stroke(window, outer, 1.2, tint(color, 195));
            if rectangle {
                if from == start.time.min(end.time) {
                    stroke(window, [base[0], outer[0]], 1.2, tint(color, 195));
                }
                if to == start.time.max(end.time) {
                    stroke(window, [base[1], outer[1]], 1.2, tint(color, 195));
                }
            }
        }
        stroke(window, base, 1.35, tint(color, 225));
    });
}

#[cfg(test)]
mod tests {
    use super::super::{
        instruments::{MarketKind, Pair},
        market_data::Interval,
    };
    use super::*;
    use price_action::indicators::Candle;

    #[test]
    fn parallel_line_uses_projected_price_at_the_third_anchor() {
        let mut draft = Draft::new(Tool::Parallel, None);
        let start = Anchor {
            time: 0,
            price: 100.,
        };
        let end = Anchor {
            time: 120_000,
            price: 104.,
        };
        assert_eq!(draft.place(start), None);
        assert_eq!(draft.place(end), None);
        assert_eq!(
            draft.place(Anchor {
                time: 60_000,
                price: 109.
            }),
            Some(Shape::Parallel {
                start,
                end,
                offset: 7.
            })
        );
    }

    #[test]
    fn saved_drawings_are_shared_by_symbol_and_separate_by_market() {
        let spot = Instrument {
            kind: MarketKind::Spot,
            pair: Pair::BTC,
        };
        let perpetual = Instrument {
            kind: MarketKind::Perpetual,
            ..spot
        };
        let mut store = Store::default();
        assert!(store.put(spot, None, Shape::Horizontal { price: 100. }));
        assert!(store.put(perpetual, None, Shape::Horizontal { price: 125. }));
        let first = store.drawings(spot).next().unwrap();
        assert!(!store.put(perpetual, Some(first.id), Shape::Horizontal { price: 130. }));

        let dir = std::env::temp_dir().join(format!(
            "trendchord-drawings-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        let path = dir.join("drawings.json");
        store.save_at(&path).unwrap();
        let mut restored = Store::decode(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(restored.drawings(spot).collect::<Vec<_>>(), [first]);
        assert_eq!(restored.drawings(perpetual).count(), 1);
        assert!(restored.remove(spot, first.id));
        restored.save_at(&path).unwrap();
        assert_eq!(
            Store::decode(&fs::read(&path).unwrap())
                .unwrap()
                .drawings(spot)
                .count(),
            0
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn automatic_channel_waits_for_confirmed_pivots_and_stops_after_a_closed_break() {
        let mut bars = [
            (105., 96., 102.),
            (110., 97., 108.),
            (104., 90., 98.),
            (113., 98., 111.),
            (108., 94., 100.),
            (111., 97., 107.),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (high, low, close))| Bar {
            time: i as u64 * Interval::M1.duration(),
            closed: true,
            candle: Candle {
                open: close,
                high,
                low,
                close,
                volume: 1.,
            },
        })
        .collect::<Vec<_>>();
        let preset = Sensitivity::Sensitive;
        assert!(auto_channel(&bars[..5], Regime::Uptrend, preset).is_none());
        let channel = auto_channel(&bars, Regime::Uptrend, preset).unwrap();
        assert_eq!(channel.confirmed_at, bars[5].time);
        assert_eq!(
            (channel.start.price, channel.end.price, channel.offset),
            (90., 94., 21.)
        );
        assert!(auto_channel(&bars, Regime::Range, preset).is_none());
        bars.push(Bar {
            time: bars[5].time + Interval::M1.duration(),
            closed: true,
            candle: Candle {
                open: 100.,
                high: 110.,
                low: 90.,
                close: 91.,
                volume: 1.,
            },
        });
        assert!(auto_channel(&bars, Regime::Uptrend, preset).is_none());
    }
}
