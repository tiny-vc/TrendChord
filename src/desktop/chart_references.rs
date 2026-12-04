use super::instruments::PRICE_SCALE;
use gpui::{App, Bounds, Pixels, Point, Window, point, px};
use price_action::{market_structure::Zone, structure::Side};

use super::{
    MUTED, PANEL, TEXT, VIOLET, chart_settings::PriceRange, market_data::Interval, rect, rgb,
    shape_label, theme::POC_COLOR, tint, trade_feed::ProfileLevels,
};

pub(super) fn nearby_zones(zones: &[Zone], price: f64) -> impl Iterator<Item = &Zone> {
    [Side::High, Side::Low].into_iter().filter_map(move |side| {
        zones
            .iter()
            .filter(|zone| {
                zone.side == side
                    && match side {
                        Side::High => zone.high >= price,
                        Side::Low => zone.low <= price,
                    }
            })
            .min_by(|a, b| {
                let distance = |zone: &Zone| (zone.low - price).max(price - zone.high).max(0.);
                distance(a).total_cmp(&distance(b))
            })
    })
}

pub(super) struct ProjectedZone {
    pub low: f32,
    pub high: f32,
    pub source: Interval,
    pub side: Side,
}

impl ProjectedZone {
    fn label(&self) -> String {
        let side = if self.side == Side::High {
            tr!("阻力", "Resistance")
        } else {
            tr!("支撑", "Support")
        };
        format!("{} {side}", self.source.name())
    }
}

#[derive(Default)]
pub(super) struct ChartReferences {
    pub decimals: usize,
    pub zones: Vec<ProjectedZone>,
    pub profile: Option<ProfileLevels>,
    pub profile_stale: bool,
}

impl ChartReferences {
    fn profile_lines(&self) -> impl Iterator<Item = (&'static str, f32)> {
        self.profile.into_iter().flat_map(|levels| {
            [
                ("POC", levels.poc as f32 / PRICE_SCALE as f32),
                ("VAH", levels.vah as f32 / PRICE_SCALE as f32),
                ("VAL", levels.val as f32 / PRICE_SCALE as f32),
            ]
        })
    }

    pub fn details(&self) -> String {
        let decimals = self.decimals;
        self.zones
            .iter()
            .map(|zone| {
                format!(
                    "{} {:.decimals$}–{:.decimals$}",
                    zone.label(),
                    zone.low,
                    zone.high
                )
            })
            .chain(
                self.profile_lines()
                    .map(|(label, price)| format!("{label} {price:.decimals$}")),
            )
            .collect::<Vec<_>>()
            .join("  ·  ")
    }

    pub fn paint_lines(
        &self,
        window: &mut Window,
        origin: Point<Pixels>,
        width: f32,
        range: PriceRange,
        y: impl Fn(f32) -> f32,
    ) {
        let start = width * 0.58;
        let at = |x, y| origin + point(px(x), px(y));
        for zone in &self.zones {
            if zone.high < range.min || zone.low > range.max {
                continue;
            }
            let high = y(zone.high.min(range.max));
            let low = y(zone.low.max(range.min));
            rect(
                window,
                at(start, high),
                width - start,
                (low - high).max(1.),
                tint(VIOLET, 28),
            );
            for edge in [zone.low, zone.high]
                .into_iter()
                .filter(|edge| (range.min..=range.max).contains(edge))
            {
                rect(
                    window,
                    at(start, y(edge)),
                    width - start,
                    1.,
                    tint(VIOLET, 137),
                );
            }
        }
        for (label, price) in self
            .profile_lines()
            .filter(|(_, price)| (range.min..=range.max).contains(price))
        {
            if label == "POC" && !self.profile_stale {
                rect(
                    window,
                    at(start, y(price)),
                    width - start,
                    1.4,
                    tint(POC_COLOR, 212),
                );
            } else {
                for x in (start as usize..width as usize).step_by(9) {
                    rect(
                        window,
                        at(x as f32, y(price)),
                        (width - x as f32).min(5.),
                        1.,
                        tint(if label == "POC" { POC_COLOR } else { MUTED }, 160),
                    );
                }
            }
        }
    }

    pub fn paint_labels(
        &self,
        window: &mut Window,
        cx: &mut App,
        plot: Bounds<Pixels>,
        range: PriceRange,
        y: impl Fn(f32) -> f32,
    ) {
        let origin = plot.origin;
        let width = f32::from(plot.size.width);
        let price_bottom = f32::from(plot.size.height);
        if width < 94. || price_bottom < 48. {
            return;
        }
        let decimals = self.decimals;
        let mut rows = Vec::with_capacity(5);
        let mut profile: Vec<_> = self
            .profile_lines()
            .filter(|(_, price)| (range.min..=range.max).contains(price))
            .map(|(label, price)| (label, price, y(price)))
            .collect();
        profile.sort_by(|a, b| a.2.total_cmp(&b.2));
        let profiles = profile
            .chunk_by(|a, b| (a.2 - b.2).abs() < 14.)
            .map(|group| {
                let (name, price, _) = group[0];
                let label = if group.len() == 1 {
                    format!("{name} {price:.decimals$}")
                } else {
                    group
                        .iter()
                        .map(|&(label, _, _)| label)
                        .collect::<Vec<_>>()
                        .join(" · ")
                };
                let color = if group.iter().any(|(name, _, _)| *name == "POC") {
                    POC_COLOR
                } else {
                    MUTED
                };
                (label, group[group.len() / 2].2, color)
            });
        let labels = profiles.chain(self.zones.iter().map(|zone| {
            let midpoint = (zone.low + zone.high) * 0.5;
            let name = zone.label();
            let label = if zone.low > range.max {
                format!("{name} ↑")
            } else if zone.high < range.min {
                format!("{name} ↓")
            } else {
                name
            };
            (label, y(midpoint.clamp(range.min, range.max)), VIOLET)
        }));
        for (label, median, color) in labels {
            let line = shape_label(window, label.into(), TEXT, px(10.));
            let w = f32::from(line.width) + 10.;
            if w + 4. > width {
                continue;
            }
            let Some(top) = [-7., 8., -22., 15.]
                .into_iter()
                .map(|offset| median + offset)
                .find(|row| {
                    (18. ..price_bottom - 15.).contains(row)
                        && rows
                            .iter()
                            .all(|reserved: &f32| (*row - reserved).abs() >= 15.)
                })
            else {
                continue;
            };
            rows.push(top);
            let x = width - w - 2.;
            rect(window, origin + point(px(x), px(top)), w, 14., rgb(PANEL));
            rect(window, origin + point(px(x), px(top)), 2., 14., rgb(color));
            let _ = line.paint(origin + point(px(x + 5.), px(top)), px(14.), window, cx);
        }
    }
}
