use super::chart_settings::{ChartSettings, PriceRange};
use crate::market_data::{Bar, HISTORY_PAGE, Interval, RECENT_BARS};

const MIN_BARS: usize = 8;
const MAX_BARS: usize = 480;

#[derive(Clone, Copy, Debug, Default)]
pub struct ChartView {
    pub end: Option<u64>,
    pub count: Option<usize>,
    event_pinned: bool,
    evidence_count: Option<usize>,
}

#[derive(Clone, Copy)]
pub(super) struct EvidenceView {
    view: ChartView,
    interval: Interval,
    range: Option<PriceRange>,
    auto_scale: bool,
}

impl EvidenceView {
    pub fn capture(view: ChartView, chart: ChartSettings) -> Self {
        Self {
            view,
            interval: chart.interval,
            range: chart.market_range,
            auto_scale: chart.auto_scale,
        }
    }

    pub fn restore_settings(self, chart: &mut ChartSettings) {
        chart.interval = self.interval;
        chart.market_range = self.range;
        chart.auto_scale = self.auto_scale;
    }

    pub fn restore(self, chart: &mut ChartSettings, view: &mut ChartView) {
        self.restore_settings(chart);
        *view = self.view;
    }
}

#[test]
fn clearing_evidence_restores_period_scale_and_zoom_without_overwriting_other_settings() {
    use super::chart_settings::ChartType;

    let mut chart = ChartSettings {
        interval: Interval::H1,
        auto_scale: false,
        market_range: Some(PriceRange {
            min: 100.,
            max: 110.,
        }),
        ..Default::default()
    };
    let mut view = ChartView {
        count: Some(40),
        ..Default::default()
    };
    let saved = EvidenceView::capture(view, chart);
    let before = chart;
    chart.interval = Interval::M5;
    chart.auto_scale = true;
    chart.market_range = None;
    chart.kind = ChartType::Line;
    view = ChartView::default();
    view.pin_event(600_000);
    saved.restore(&mut chart, &mut view);

    assert_eq!(chart.interval, before.interval);
    assert_eq!(chart.market_range, before.market_range);
    assert!(!chart.auto_scale);
    assert_eq!(chart.kind, ChartType::Line);
    assert_eq!(view.count, Some(40));
    assert_eq!(view.end, None);
    assert!(!view.is_event_pinned());
}

#[derive(Clone, Copy)]
pub struct Visible {
    pub first: usize,
    pub last: usize,
}

impl Visible {
    pub fn count(self) -> usize {
        self.last - self.first + 1
    }
}

#[derive(Clone, Copy)]
pub struct PanAnchor {
    pub end: u64,
    pub count: usize,
    pub following: bool,
}

pub fn bar_spacing(width: f32, count: usize) -> f32 {
    ((width - 16.) / (count + 2) as f32).max(0.1)
}

impl ChartView {
    pub fn pin_event(&mut self, end: u64) {
        self.end = Some(end);
        self.event_pinned = true;
        self.evidence_count = None;
    }

    pub fn pin_evidence(
        &mut self,
        bars: &[Bar],
        event: usize,
        earliest: usize,
        preset: Option<usize>,
    ) {
        let count = self.visible(bars, preset).count();
        let end = (event + count / 2).min(bars.len() - 1);
        let desired_count = (end - earliest + 3).clamp(count, MAX_BARS);
        self.pin_event(bars[end].time);
        self.evidence_count = Some(desired_count);
    }

    pub fn is_event_pinned(self) -> bool {
        self.event_pinned
    }

    pub fn follow_latest(&mut self) -> bool {
        self.end = None;
        std::mem::take(&mut self.event_pinned)
    }

    pub fn release_event_pin(&mut self) {
        if self.event_pinned {
            self.follow_latest();
        }
    }

    pub fn visible(self, bars: &[Bar], preset: Option<usize>) -> Visible {
        let evidence_count = self.evidence_count.filter(|_| self.event_pinned);
        let count = evidence_count
            .or(self.count)
            .or(preset)
            .unwrap_or(RECENT_BARS)
            .clamp(MIN_BARS, MAX_BARS)
            .min(bars.len());
        let end = self.end.map_or(bars.len(), |time| {
            bars.partition_point(|bar| bar.time <= time)
        });
        let end = end.max(count);
        Visible {
            first: end - count,
            last: end - 1,
        }
    }

    pub fn pan(
        &mut self,
        bars: &[Bar],
        interval: Interval,
        anchor: PanAnchor,
        steps: i64,
        can_load: bool,
    ) {
        let newest = bars[bars.len() - 1].time;
        let earliest = bars[anchor.count.min(bars.len()) - 1].time;
        let prefetch_span = if can_load {
            interval.duration() * HISTORY_PAGE as u64
        } else {
            0
        };
        let desired = anchor
            .end
            .saturating_add_signed(steps.saturating_mul(interval.duration() as i64));
        let end = if anchor.following && (steps >= 0 || desired >= newest) {
            None
        } else {
            Some(desired.clamp(earliest.saturating_sub(prefetch_span), newest))
        };
        if self.end != end {
            self.end = end;
            self.event_pinned = false;
        }
    }

    pub fn zoom(
        &mut self,
        bars: &[Bar],
        interval: Interval,
        visible: Visible,
        cursor: f32,
        wheel: f32,
        can_load: bool,
    ) {
        let count = visible.count();
        let factor = (-wheel.clamp(-200., 200.) / 300.).exp();
        let step = ((count as f32 * (factor - 1.)).round() as i32).abs().max(1)
            * if wheel > 0. { -1 } else { 1 };
        let next = count
            .saturating_add_signed(step as isize)
            .clamp(MIN_BARS, MAX_BARS);
        if next == count || (next > bars.len() && !can_load) {
            return;
        }
        let was_following = self.end.is_none();
        let end_shift = ((next as f32 - count as f32) * (1. - cursor.clamp(0., 1.))).round() as i64;
        self.count = Some(next);
        self.event_pinned = false;
        let newest = bars[bars.len() - 1].time;
        let earliest = bars[next.min(bars.len()) - 1].time;
        let anchor = bars[visible.last].time;
        let prefetch_span = if can_load {
            interval.duration() * HISTORY_PAGE as u64
        } else {
            0
        };
        let desired = anchor
            .saturating_add_signed(end_shift.saturating_mul(interval.duration() as i64))
            .clamp(earliest.saturating_sub(prefetch_span), newest);
        self.end = if was_following && desired == newest {
            None
        } else {
            Some(desired)
        };
    }
}

pub fn plot_width(full: f32) -> f32 {
    full - if full >= 260. { 64. } else { 53. }
}

pub fn bar_at_time(opens: &[u64], interval: Interval, time: u64) -> Option<usize> {
    let index = opens.partition_point(|&open| open <= time).checked_sub(1)?;
    (time - opens[index] < interval.duration()).then_some(index)
}

pub struct PlotLayout {
    pub width: f32,
    pub time_axis: f32,
    pub regime_height: f32,
    pub study_height: f32,
    pub volume_height: f32,
    pub price_bottom: f32,
    pub spacing: f32,
    count: usize,
}

impl PlotLayout {
    pub fn new(
        full_width: f32,
        height: f32,
        count: usize,
        regime: bool,
        study: bool,
        volume: bool,
    ) -> Option<Self> {
        let width = plot_width(full_width);
        if height < 41. || width <= 24. || count == 0 {
            return None;
        }
        let time_axis = height - 22.;
        let regime_height = if !regime {
            0.
        } else if time_axis >= 106. {
            17.
        } else {
            5.
        };
        let plot = time_axis - regime_height;
        let study_height = if study && plot >= if volume { 205. } else { 150. } {
            (plot * 0.24).clamp(57., 134.)
        } else {
            0.
        };
        let volume_height = if volume && plot >= 85. {
            (plot * 0.16).clamp(26., 83.)
        } else {
            0.
        };
        Some(Self {
            width,
            time_axis,
            regime_height,
            study_height,
            volume_height,
            price_bottom: plot - study_height - volume_height,
            spacing: bar_spacing(width, count),
            count,
        })
    }

    pub fn hovered_bar(&self, x: f32, y: f32) -> Option<usize> {
        let last_edge = 8. + self.count as f32 * self.spacing;
        ((8. ..last_edge).contains(&x) && (1. ..self.price_bottom).contains(&y))
            .then(|| (((x - 8.) / self.spacing) as usize).min(self.count - 1))
    }
}

pub struct PriceRail {
    pixels: f32,
    claimed: Vec<f32>,
}

pub struct TimeRail {
    width: f32,
    claimed: Vec<(f32, f32)>,
}

impl TimeRail {
    pub fn new(width: f32) -> Self {
        Self {
            width,
            claimed: Vec::new(),
        }
    }

    /// Reserve more important ticks first. Leave room between the measured glyphs.
    pub fn place(&mut self, center: f32, label_width: f32) -> Option<f32> {
        const INSET: f32 = 3.;
        const GAP: f32 = 6.;
        let limit = self.width - label_width - INSET;
        if limit < INSET {
            return None;
        }
        let left = (center - label_width / 2.).clamp(INSET, limit);
        let right = left + label_width;
        if self
            .claimed
            .iter()
            .any(|&(start, end)| right + GAP > start && left < end + GAP)
        {
            return None;
        }
        self.claimed.push((left, right));
        Some(left)
    }
}

impl PriceRail {
    const LABEL_HEIGHT: f32 = 17.;
    const SPACING: f32 = 19.;

    pub fn new(pixels: f32) -> Self {
        Self {
            pixels,
            claimed: Vec::with_capacity(12),
        }
    }

    /// Returns the top of a label, trying nearby positions only for priority readouts.
    pub fn place(&mut self, center: f32, priority: bool) -> Option<f32> {
        let limit = self.pixels - Self::LABEL_HEIGHT;
        if limit < 0. {
            return None;
        }
        let preferred = (center - Self::LABEL_HEIGHT * 0.5).clamp(0., limit);
        let offsets: &[f32] = if priority {
            &[0., -19., 19., -38., 38.]
        } else {
            &[0.]
        };
        let top = offsets.iter().find_map(|offset| {
            let top = preferred + offset;
            ((0. ..=limit).contains(&top)
                && self
                    .claimed
                    .iter()
                    .all(|other| (*other - top).abs() >= Self::SPACING))
            .then_some(top)
        })?;
        self.claimed.push(top);
        Some(top)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use price_action::indicators::Candle;

    #[test]
    fn time_ticks_keep_the_latest_label_when_older_ticks_crowd_the_edge() {
        let mut rail = TimeRail::new(100.);
        assert_eq!(rail.place(97., 45.), Some(52.));
        assert_eq!(rail.place(62., 32.), None);
        assert_eq!(rail.place(3., 39.), Some(3.));
        assert_eq!(rail.place(50., 98.), None);
    }

    fn bars(first: u64, last: u64) -> Vec<Bar> {
        (first..=last)
            .map(|i| Bar {
                time: i * Interval::M1.duration(),
                closed: true,
                candle: Candle {
                    open: 1.,
                    high: 1.,
                    low: 1.,
                    close: 1.,
                    volume: 1.,
                },
            })
            .collect()
    }

    #[test]
    fn price_rail_protects_crosshair_and_live_price_from_dense_grid_labels() {
        let mut rail = PriceRail::new(74.);
        let cursor = rail.place(36., true).unwrap();
        let live_price = rail.place(37., true).unwrap();
        assert!((cursor - live_price).abs() >= 19.);
        assert!(rail.place(36., false).is_none());
        assert!(rail.place(9., false).is_some());
        assert!(PriceRail::new(15.).place(10., true).is_none());
    }

    #[test]
    fn follow_mode_survives_forward_drag_and_return_to_original_position() {
        let mut view = ChartView::default();
        let initial = bars(100, 300);
        let anchor = PanAnchor {
            end: 300 * 60_000,
            count: 60,
            following: true,
        };
        view.pan(&initial, Interval::M1, anchor, 20, true);
        assert_eq!(view.end, None);
        let updated = bars(100, 301);
        view.pan(&updated, Interval::M1, anchor, -4, true);
        assert_eq!(view.end, Some(296 * 60_000));
        view.pan(&updated, Interval::M1, anchor, 0, true);
        assert_eq!(view.end, None);
    }

    #[test]
    fn links_only_to_a_candle_covering_the_source_timestamp() {
        let hour = Interval::H1.duration();
        let opens = [hour, 2 * hour, 4 * hour];
        assert_eq!(
            bar_at_time(&opens, Interval::H1, hour + Interval::M5.duration()),
            Some(0)
        );
        assert_eq!(bar_at_time(&opens, Interval::H1, 2 * hour), Some(1));
        assert_eq!(bar_at_time(&opens, Interval::H1, 3 * hour), None);
        assert_eq!(bar_at_time(&opens, Interval::H1, hour - 1), None);
        assert_eq!(bar_at_time(&opens, Interval::H1, 5 * hour), None);
        assert_eq!(bar_at_time(&[], Interval::H1, hour), None);
    }

    #[test]
    fn volume_uses_its_own_lane_without_replacing_the_study() {
        let tall = PlotLayout::new(500., 340., 30, true, true, true).unwrap();
        assert!(tall.volume_height > 0. && tall.study_height > 0.);
        assert_eq!(
            tall.price_bottom + tall.study_height + tall.volume_height,
            tall.time_axis - tall.regime_height
        );
        let short = PlotLayout::new(220., 155., 30, true, true, true).unwrap();
        assert!(short.volume_height > 0.);
        assert_eq!(short.study_height, 0.);
    }

    #[test]
    fn crosshair_only_hits_visible_price_columns() {
        let layout = PlotLayout::new(400., 240., 10, true, true, false).unwrap();
        assert_eq!(layout.hovered_bar(8., 5.), Some(0));
        assert_eq!(layout.hovered_bar(8. + layout.spacing * 9.5, 5.), Some(9));
        assert_eq!(layout.hovered_bar(8. + layout.spacing * 10.5, 5.), None);
        assert_eq!(layout.hovered_bar(8., layout.price_bottom + 1.), None);
    }

    #[test]
    fn pins_times_through_prepends_and_live_appends() {
        let mut view = ChartView {
            count: Some(20),
            ..ChartView::default()
        };
        let initial = bars(200, 299);
        view.pan(
            &initial,
            Interval::M1,
            PanAnchor {
                end: initial.last().unwrap().time,
                count: 20,
                following: true,
            },
            -85,
            true,
        );
        let expanded = bars(100, 300);
        assert_eq!(
            expanded[view.visible(&expanded, None).last].time,
            214 * 60_000
        );
        let later = bars(100, 301);
        assert_eq!(later[view.visible(&later, None).last].time, 214 * 60_000);
        view.follow_latest();
        assert_eq!(later[view.visible(&later, None).last].time, 301 * 60_000);
    }

    #[test]
    fn returning_to_latest_events_only_releases_event_owned_chart_pins() {
        let data = bars(0, 299);
        let mut view = ChartView::default();
        view.pin_event(220 * 60_000);
        view.release_event_pin();
        assert_eq!(view.end, None);

        view.pin_event(220 * 60_000);
        view.pan(
            &data,
            Interval::M1,
            PanAnchor {
                end: 220 * 60_000,
                count: 60,
                following: false,
            },
            -5,
            true,
        );
        view.release_event_pin();
        assert_eq!(view.end, Some(215 * 60_000));

        view.pin_event(220 * 60_000);
        let visible = view.visible(&data, Some(60));
        view.zoom(&data, Interval::M1, visible, 1., 120., true);
        view.release_event_pin();
        assert_eq!(view.end, Some(220 * 60_000));
    }

    #[test]
    fn distant_pinned_evidence_temporarily_widens_the_chart() {
        let data = bars(0, 299);
        let mut view = ChartView::default();
        view.pin_evidence(&data, 200, 150, Some(30));
        let visible = view.visible(&data, Some(30));
        assert!(visible.first <= 150 && visible.last >= 200);
        view.release_event_pin();
        assert_eq!(view.visible(&data, Some(30)).count(), 30);
    }

    #[test]
    fn zoom_keeps_cursor_time_to_within_one_bar() {
        let data = bars(0, 299);
        let mut view = ChartView {
            end: Some(260 * 60_000),
            count: Some(100),
            ..ChartView::default()
        };
        let before = view.visible(&data, None);
        view.zoom(&data, Interval::M1, before, 0.25, 120., false);
        let after = view.visible(&data, None);
        let cursor = |visible: Visible| visible.first as f32 + 0.25 * (visible.count() + 2) as f32;
        assert!((cursor(before) - cursor(after)).abs() <= 1.);
        assert!(after.count() < before.count());
    }
}
