use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{Context, Div, Task, canvas, div, point, prelude::*, px};

use super::{EDGE, ICE, MUTED, Terminal, ToolHint, axis_label, rgb};

const SAMPLE_WINDOW: Duration = Duration::from_secs(1);
const REPORT_INTERVAL: Duration = Duration::from_millis(250);
const MIN_SPAN: Duration = Duration::from_millis(120);
const MAX_PAINTS: usize = 512;

#[derive(Clone, Copy, Debug)]
struct Reading {
    fps: f64,
    p95_ms: f64,
}

#[derive(Default)]
struct PaintMeter {
    frames: VecDeque<Instant>,
    reading: Option<Reading>,
    last_report: Option<Instant>,
    skip_next: bool,
}

impl PaintMeter {
    fn expire(&mut self, now: Instant) -> bool {
        if self.reading.is_some()
            && self
                .frames
                .back()
                .is_some_and(|last| now.duration_since(*last) >= SAMPLE_WINDOW)
        {
            self.frames.clear();
            self.reading = None;
            self.last_report = None;
            // The single repaint that clears the readout is not a workload sample.
            self.skip_next = true;
            return true;
        }
        false
    }

    fn record(&mut self, now: Instant) -> Option<Reading> {
        if std::mem::take(&mut self.skip_next) {
            return self.reading;
        }
        if self
            .frames
            .back()
            .is_some_and(|last| now.duration_since(*last) >= SAMPLE_WINDOW)
        {
            self.reading = None;
            self.last_report = None;
        }
        self.frames.push_back(now);
        while self.frames.len() > MAX_PAINTS
            || self
                .frames
                .front()
                .is_some_and(|first| now.duration_since(*first) > SAMPLE_WINDOW)
        {
            self.frames.pop_front();
        }
        if self
            .last_report
            .is_none_or(|last| now.duration_since(last) >= REPORT_INTERVAL)
            && self.frames.len() >= 3
            && let Some(first) = self.frames.front()
            && now.duration_since(*first) >= MIN_SPAN
        {
            let span = now.duration_since(*first).as_secs_f64();
            let mut intervals: Vec<_> = self
                .frames
                .iter()
                .zip(self.frames.iter().skip(1))
                .map(|(a, b)| b.duration_since(*a).as_secs_f64() * 1000.)
                .collect();
            let count = intervals.len();
            let rank = (count * 95).div_ceil(100) - 1;
            let (_, p95, _) = intervals.select_nth_unstable_by(rank, f64::total_cmp);
            self.reading = Some(Reading {
                fps: count as f64 / span,
                p95_ms: *p95,
            });
            self.last_report = Some(now);
        }
        self.reading
    }
}

pub(super) struct Performance {
    samples: Rc<RefCell<PaintMeter>>,
    _idle: Task<()>,
}

impl Performance {
    pub fn new(cx: &mut Context<Terminal>) -> Self {
        let samples = Rc::new(RefCell::new(PaintMeter::default()));
        let check = Rc::clone(&samples);
        let idle = cx.spawn(async move |terminal, cx| {
            loop {
                cx.background_executor().timer(SAMPLE_WINDOW / 2).await;
                if check.borrow_mut().expire(Instant::now())
                    && terminal.update(cx, |_, cx| cx.notify()).is_err()
                {
                    break;
                }
            }
        });
        Self {
            samples,
            _idle: idle,
        }
    }

    pub fn label(&self, compact: bool) -> Div {
        let samples = Rc::clone(&self.samples);
        div()
            .w(px(if compact { 67. } else { 156. }))
            .h(px(26.))
            .flex_shrink_0()
            .border_l(px(1.))
            .border_color(rgb(EDGE))
            .child(
                div()
                    .id("frame-readout")
                    .size_full()
                    .tooltip(|_, cx| {
                        cx.new(|_| ToolHint(tr!("当前窗口近 1 秒的绘制频率与 P95 帧间隔", "This window’s render FPS and P95 frame interval over the last second")))
                            .into()
                    })
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, cx| {
                                let report = samples.borrow_mut().record(Instant::now());
                                let label = match (report, compact) {
                                    (Some(reading), true) => format!("{:.0} FPS", reading.fps),
                                    (Some(reading), false) => format!(
                                        "{:.0} FPS · P95 {:.1} ms",
                                        reading.fps, reading.p95_ms
                                    ),
                                    (None, true) => "— FPS".into(),
                                    (None, false) => tr!("— FPS · 等待绘制", "— FPS · waiting for render").into(),
                                };
                                axis_label(
                                    window,
                                    cx,
                                    bounds.origin + point(px(8.), px(6.)),
                                    label.into(),
                                    if report.is_some() { ICE } else { MUTED },
                                );
                            },
                        )
                        .size_full(),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_paint_cadence_and_expires_on_idle_without_counting_its_repaint() {
        let mut meter = PaintMeter::default();
        let start = Instant::now();
        for frame in 0..=70 {
            meter.record(start + Duration::from_secs_f64(frame as f64 / 60.));
        }
        let report = meter.reading.unwrap();
        assert!((report.fps - 60.).abs() < 0.01);
        assert!((report.p95_ms - 16.67).abs() < 0.02);
        assert!(meter.expire(start + Duration::from_secs(3)));
        assert!(!meter.expire(start + Duration::from_secs(4)));
        assert!(meter.record(start + Duration::from_secs(4)).is_none());
        assert!(meter.frames.is_empty());
    }

    #[test]
    fn percentile_exposes_long_frame_intervals_during_activity() {
        let mut meter = PaintMeter::default();
        let start = Instant::now();
        for at in [0, 20, 40, 60, 80, 100, 120, 140, 215] {
            meter.record(start + Duration::from_millis(at));
        }
        meter.record(start + Duration::from_millis(400));
        let report = meter.reading.unwrap();
        assert!(report.fps < 45.);
        assert!(report.p95_ms >= 75.);
    }
}
