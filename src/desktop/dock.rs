use serde::{Deserialize, Serialize};

pub const TOOLBAR_HEIGHT: f32 = 39.;
pub const GRIP: f32 = 6.;
const MIN_COLUMN: f32 = 180.;
const MIN_WINDOW_ROW: f32 = 98.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pane {
    Chart,
    Trend,
    Events,
    Flow,
    Depth,
    Perpetual,
    Patterns,
    Signals,
}

impl Pane {
    pub const ALL: [Self; 8] = [
        Self::Chart,
        Self::Trend,
        Self::Events,
        Self::Flow,
        Self::Depth,
        Self::Perpetual,
        Self::Patterns,
        Self::Signals,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Chart => tr!("价格图", "Price chart"),
            Self::Trend => tr!("趋势背景", "Higher-timeframe trend"),
            Self::Events => tr!("结构事件", "Structure events"),
            Self::Flow => tr!("订单流", "Order flow"),
            Self::Depth => tr!("盘口深度", "Order book"),
            Self::Perpetual => tr!("永续监测", "Perpetual monitor"),
            Self::Patterns => tr!("K 线形态", "Candle patterns"),
            Self::Signals => tr!("订单流信号", "Order flow signals"),
        }
    }

    pub fn id(self) -> u32 {
        self as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub column: usize,
    pub before: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Focus,
    MultiPeriod,
    #[default]
    OrderFlow,
}

impl Preset {
    pub const ALL: [Self; 3] = [Self::Focus, Self::MultiPeriod, Self::OrderFlow];

    pub fn label(self) -> &'static str {
        match self {
            Self::Focus => tr!("专注主图", "Price chart focus"),
            Self::MultiPeriod => tr!("多周期对照", "Multi-timeframe"),
            Self::OrderFlow => tr!("订单流工作台", "Order flow workspace"),
        }
    }

    pub fn dock(self) -> Dock {
        match self {
            Self::Focus => Dock {
                columns: [vec![Pane::Chart], Vec::new()],
                ..Self::MultiPeriod.dock()
            },
            Self::MultiPeriod => Dock {
                columns: [vec![Pane::Chart], vec![Pane::Trend, Pane::Events]],
                left_fraction: 0.75,
                weights: [1., 0.85, 1.15, 1., 1., 1., 1., 1.],
            },
            Self::OrderFlow => Dock {
                columns: [
                    vec![Pane::Chart, Pane::Flow],
                    vec![Pane::Depth, Pane::Events],
                ],
                left_fraction: 0.67,
                weights: [1.55, 0.85, 1., 0.8, 1.2, 1., 1., 1.],
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Dock {
    columns: [Vec<Pane>; 2],
    left_fraction: f32,
    #[serde(deserialize_with = "pane_array")]
    weights: [f32; Pane::ALL.len()],
}

pub(super) fn pane_array<'de, D, T>(deserializer: D) -> Result<[T; Pane::ALL.len()], D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    let mut values = Vec::<T>::deserialize(deserializer)?.into_iter();
    Ok(std::array::from_fn(|_| values.next().unwrap_or_default()))
}

impl Default for Dock {
    fn default() -> Self {
        Preset::default().dock()
    }
}

impl Dock {
    pub(super) fn normalize(&mut self) {
        let mut seen = [false; Pane::ALL.len()];
        for column in &mut self.columns {
            column.retain(|pane| !std::mem::replace(&mut seen[*pane as usize], true));
        }
        let default = Self::default();
        if !(0.01..0.99).contains(&self.left_fraction) {
            self.left_fraction = default.left_fraction;
        }
        for (weight, fallback) in self.weights.iter_mut().zip(default.weights) {
            if !weight.is_finite() || *weight <= 0. || *weight > 100. {
                *weight = fallback;
            }
        }
    }

    pub fn panes(&self, column: usize) -> &[Pane] {
        &self.columns[column]
    }

    pub fn contains(&self, pane: Pane) -> bool {
        self.columns.iter().any(|column| column.contains(&pane))
    }

    pub fn is_empty(&self) -> bool {
        self.columns.iter().all(Vec::is_empty)
    }

    pub fn set_visible(&mut self, pane: Pane, visible: bool) {
        if visible && !self.contains(pane) {
            let column = usize::from(pane != Pane::Chart);
            self.columns[column].push(pane);
        } else if !visible {
            for column in &mut self.columns {
                column.retain(|item| *item != pane);
            }
        }
    }

    pub fn move_to(&mut self, pane: Pane, mut slot: Slot) {
        for (index, column) in self.columns.iter_mut().enumerate() {
            if let Some(from) = column.iter().position(|item| *item == pane) {
                column.remove(from);
                if index == slot.column && from < slot.before {
                    slot.before -= 1;
                }
                break;
            }
        }
        let target = &mut self.columns[slot.column];
        target.insert(slot.before.min(target.len()), pane);
    }

    pub fn column_widths(&self, window: f32) -> [f32; 2] {
        match (self.columns[0].is_empty(), self.columns[1].is_empty()) {
            (true, _) => [0., window],
            (_, true) => [window, 0.],
            _ => {
                let available = window - GRIP;
                let left =
                    (available * self.left_fraction).clamp(MIN_COLUMN, available - MIN_COLUMN);
                [left, available - left]
            }
        }
    }

    pub fn resize_columns(&mut self, width: f32, left: f32) -> bool {
        let available = width - GRIP;
        let left = left.clamp(MIN_COLUMN, available - MIN_COLUMN);
        if (self.column_widths(width)[0] - left).abs() < 0.25 {
            return false;
        }
        self.left_fraction = left / available;
        true
    }

    pub fn row_heights(&self, column: usize, height: f32) -> Vec<f32> {
        let panes = self.panes(column);
        let min = row_min(height, panes.len());
        let free =
            (height - GRIP * panes.len().saturating_sub(1) as f32 - min * panes.len() as f32)
                .max(0.);
        let total: f32 = panes.iter().map(|pane| self.weights[*pane as usize]).sum();
        panes
            .iter()
            .map(|pane| min + free * self.weights[*pane as usize] / total)
            .collect()
    }

    pub fn resize_rows(
        &mut self,
        column: usize,
        row: usize,
        height: f32,
        upper_height: f32,
    ) -> bool {
        let panes = self.panes(column);
        let [Some(&upper), Some(&lower)] = [panes.get(row), panes.get(row + 1)] else {
            return false;
        };
        let heights = self.row_heights(column, height);
        let min = row_min(height, panes.len());
        let pair = heights[row] + heights[row + 1];
        let free = pair - 2. * min;
        if free <= 0.01 {
            return false;
        }
        let share = ((upper_height - min) / free).clamp(0.001, 0.999);
        if (heights[row] - (min + free * share)).abs() < 0.25 {
            return false;
        }
        let weight = self.weights[upper as usize] + self.weights[lower as usize];
        self.weights[upper as usize] = weight * share;
        self.weights[lower as usize] = weight * (1. - share);
        true
    }

    pub fn slot_at(&self, x: f32, y: f32, width: f32, height: f32) -> Option<Slot> {
        if !(0. ..width).contains(&x) || !(0. ..height).contains(&y) {
            return None;
        }
        let [left, right] = self.column_widths(width);
        let edge = (width * 0.20).min(120.);
        let column = match (left > 0., right > 0.) {
            (false, true) => usize::from(x >= edge),
            (true, false) => usize::from(x > width - edge),
            _ => usize::from(x > left + GRIP / 2.),
        };
        let mut bottom = 0.;
        for (before, row) in self.row_heights(column, height).into_iter().enumerate() {
            if y < bottom + row / 2. {
                return Some(Slot { column, before });
            }
            bottom += row + GRIP;
        }
        Some(Slot {
            column,
            before: self.panes(column).len(),
        })
    }
}

fn row_min(height: f32, count: usize) -> f32 {
    if count == 0 {
        return 0.;
    }
    MIN_WINDOW_ROW.min(((height - GRIP * (count - 1) as f32) / count as f32).max(0.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_presets_assign_each_pane_at_most_once() {
        assert!(Preset::Focus.dock().panes(1).is_empty());
        assert!(Preset::MultiPeriod.dock().contains(Pane::Trend));
        assert!(Preset::OrderFlow.dock().contains(Pane::Depth));
        for preset in Preset::ALL {
            let dock = preset.dock();
            for pane in Pane::ALL {
                assert!(
                    dock.panes(0)
                        .iter()
                        .chain(dock.panes(1))
                        .filter(|p| **p == pane)
                        .count()
                        <= 1
                );
            }
        }
    }

    #[test]
    fn panes_move_across_columns_and_reorder() {
        let mut dock = Preset::MultiPeriod.dock();
        dock.move_to(
            Pane::Events,
            Slot {
                column: 0,
                before: 1,
            },
        );
        assert_eq!(dock.panes(0), [Pane::Chart, Pane::Events]);
        dock.move_to(
            Pane::Events,
            Slot {
                column: 0,
                before: 0,
            },
        );
        assert_eq!(dock.panes(0), [Pane::Events, Pane::Chart]);
        assert_eq!(dock.panes(1), [Pane::Trend]);
        dock.set_visible(Pane::Trend, false);
        assert_eq!(dock.column_widths(1000.), [1000., 0.]);
        let target = dock.slot_at(990., 40., 1000., 600.).unwrap();
        dock.move_to(Pane::Events, target);
        assert_eq!(dock.panes(1), [Pane::Events]);
    }

    #[test]
    fn resize_preserves_limits_and_other_rows() {
        let mut dock = Preset::MultiPeriod.dock();
        assert!(dock.resize_columns(1000., 2000.));
        assert_eq!(dock.column_widths(1000.), [814., 180.]);
        assert!(!dock.resize_columns(1000., 2500.));
        assert!(!dock.resize_columns(1000., 813.9));
        dock.move_to(
            Pane::Chart,
            Slot {
                column: 1,
                before: 2,
            },
        );
        let prior = dock.row_heights(1, 650.);
        assert!(dock.resize_rows(1, 0, 650., 160.));
        let next = dock.row_heights(1, 650.);
        assert!((next[0] - 160.).abs() < 0.01);
        assert!((next[2] - prior[2]).abs() < 0.01);
        assert!((next.iter().sum::<f32>() + GRIP * 2. - 650.).abs() < 0.01);
        assert!(!dock.resize_rows(1, 0, 650., 160.1));
        assert_eq!(next, dock.row_heights(1, 650.));
    }
}
