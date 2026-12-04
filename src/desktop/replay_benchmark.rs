use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Instant,
};

use gpui::{
    Context, Div, MouseButton, MouseDownEvent, MouseMoveEvent, canvas, div, prelude::*, px,
};

use super::{EDGE, ICE, MUTED, PANEL, Terminal, rgb, workbench_replay::Replay};

fn panel_names() -> [&'static str; 4] {
    [
        tr!("价格图", "Price chart"),
        tr!("成交足迹", "Footprint"),
        tr!("盘口热力图", "Order book heatmap"),
        tr!("强平时间轴", "Liquidation timeline"),
    ]
}

struct FrameTiming {
    started: Instant,
    painting: Option<Instant>,
    dragging: bool,
}

#[derive(Default)]
struct Timings {
    frame: Option<FrameTiming>,
    previous: Option<(Instant, bool)>,
    intervals: Vec<f64>,
    phase_intervals: [Vec<f64>; 2],
    preparation: Vec<f64>,
    paint: Vec<f64>,
    panes: [Vec<f64>; 4],
    live: bool,
}

impl Timings {
    fn finish_frame(&mut self, now: Instant) {
        let Some(FrameTiming {
            started,
            painting: Some(painting),
            dragging,
        }) = self.frame.take()
        else {
            return;
        };
        self.preparation.push(milliseconds(painting, started));
        self.paint.push(milliseconds(now, painting));
        if let Some((previous, was_dragging)) = self.previous.replace((painting, dragging)) {
            let interval = milliseconds(painting, previous);
            self.intervals.push(interval);
            self.phase_intervals[usize::from(dragging || was_dragging)].push(interval);
        }
    }
}

fn milliseconds(later: Instant, earlier: Instant) -> f64 {
    later.duration_since(earlier).as_secs_f64() * 1000.
}

#[derive(Clone, Default)]
pub(super) struct Meter(Rc<RefCell<Timings>>);

impl Meter {
    pub fn start(&self) {
        *self.0.borrow_mut() = Timings {
            live: true,
            ..Default::default()
        };
    }

    pub fn stop(&self) {
        self.0.borrow_mut().live = false;
    }

    pub fn begin_frame(&self, started: Instant, dragging: bool) {
        let mut data = self.0.borrow_mut();
        if data.live {
            data.frame = Some(FrameTiming {
                started,
                painting: None,
                dragging,
            });
        }
    }

    pub fn frame_probe(&self, end: bool) -> Div {
        let meter = self.clone();
        div().absolute().top_0().left_0().w(px(1.)).h(px(1.)).child(
            canvas(
                |_, _, _| (),
                move |_, (), _, _| {
                    let mut data = meter.0.borrow_mut();
                    if end {
                        data.finish_frame(Instant::now());
                    } else if let Some(frame) = &mut data.frame {
                        frame.painting = Some(Instant::now());
                    }
                },
            )
            .size_full(),
        )
    }

    pub fn report(&self) -> Option<String> {
        let data = self.0.borrow();
        if data.live || data.intervals.is_empty() {
            return None;
        }
        let samples = &data.intervals;
        let fps = samples.len() as f64 * 1000. / samples.iter().sum::<f64>();
        let p95 = percentile(samples);
        let long = samples.iter().filter(|&&ms| ms > 25.).count();
        let panels = panel_names()
            .into_iter()
            .zip(&data.panes)
            .map(|(name, values)| format!("{name} {:.2} ms", percentile(values)))
            .collect::<Vec<_>>()
            .join("  ·  ");
        let phase = |index: usize| {
            let values = &data.phase_intervals[index];
            if values.is_empty() {
                return "—".to_owned();
            }
            format!("{:.1} ms", percentile(values))
        };
        Some(tr_format!(
            "{fps:.1} FPS · 帧间隔 P95 {p95:.1} ms · 超过 25 ms {long}/{} 帧\n帧间隔 P95 · 拖动 {} · 无拖动 {}\n主线程 P95 · 构建与布局 {:.2} ms · 绘制 {:.2} ms\n面板绘制 P95 · {panels}",
            "{fps:.1} FPS · frame P95 {p95:.1} ms · {long}/{} frames above 25 ms\nFrame P95 · dragging {} · stationary {}\nMain thread P95 · layout {:.2} ms · paint {:.2} ms\nPanel rendering P95 · {panels}",
            samples.len(),
            phase(1),
            phase(0),
            percentile(&data.preparation),
            percentile(&data.paint),
        ))
    }

    pub fn pane(&self, index: usize, height: f32, chart: Div) -> Div {
        let start = Rc::new(Cell::new(None));
        let end = Rc::clone(&start);
        let running = self.clone();
        let meter = self.clone();
        div()
            .relative()
            .h(px(height))
            .min_h(px(0.))
            .overflow_hidden()
            .flex()
            .flex_col()
            .border_b(px(1.))
            .border_color(rgb(EDGE))
            .child(
                div().absolute().top_0().left_0().w(px(1.)).h(px(1.)).child(
                    canvas(
                        |_, _, _| (),
                        move |_, (), _, _| {
                            start.set(running.0.borrow().live.then(Instant::now));
                        },
                    )
                    .size_full(),
                ),
            )
            .child(
                div()
                    .px_2()
                    .h(px(20.))
                    .flex_shrink_0()
                    .bg(rgb(PANEL))
                    .text_color(rgb(MUTED))
                    .text_size(px(10.))
                    .child(panel_names()[index]),
            )
            .child(div().flex_1().min_h(px(0.)).child(chart))
            .child(
                div().absolute().top_0().left_0().w(px(1.)).h(px(1.)).child(
                    canvas(
                        |_, _, _| (),
                        move |_, (), _, _| {
                            if let Some(start) = end.take() {
                                meter.0.borrow_mut().panes[index]
                                    .push(start.elapsed().as_secs_f64() * 1000.);
                            }
                        },
                    )
                    .size_full(),
                ),
            )
    }
}

fn percentile(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.;
    }
    let mut sorted = values.to_vec();
    let index = (sorted.len() * 95).div_ceil(100) - 1;
    *sorted.select_nth_unstable_by(index, f64::total_cmp).1
}

pub(super) struct Workbench {
    pub meter: Meter,
    pub replay: Replay,
    divider: f32,
    drag: Option<(f32, f32)>,
}

impl Workbench {
    pub fn new(through: u8) -> Self {
        Self {
            meter: Meter::default(),
            replay: Replay::new(through),
            divider: 0.53,
            drag: None,
        }
    }

    pub fn widths(&self, width: f32) -> [f32; 2] {
        let available = (width - 6.).max(2.);
        let left = (available * self.divider).round();
        [left, available - left]
    }

    pub fn begin_frame(&self, started: Instant) {
        self.meter.begin_frame(started, self.drag.is_some());
    }

    pub fn divider(&self, width: f32, cx: &mut Context<Terminal>) -> Div {
        div()
            .w(px(6.))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(EDGE))
            .cursor_ew_resize()
            .when(self.drag.is_some(), |handle| handle.bg(rgb(ICE)))
            .hover(|handle| handle.bg(rgb(ICE)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if let Some(bench) = this
                        .preview
                        .as_mut()
                        .and_then(|preview| preview.bench.as_mut())
                    {
                        bench.drag = Some((event.position.x.into(), bench.widths(width)[0]));
                        cx.notify();
                    }
                }),
            )
    }

    pub fn move_divider(&mut self, event: &MouseMoveEvent, width: f32) -> bool {
        let Some((start, offset)) = self.drag else {
            return false;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return true;
        }
        let previous = self.widths(width)[0];
        self.resize(f32::from(event.position.x), width, start, offset);
        previous != self.widths(width)[0]
    }

    pub fn finish_drag(&mut self, x: f32, width: f32) -> bool {
        let Some((start, offset)) = self.drag.take() else {
            return false;
        };
        self.resize(x, width, start, offset);
        true
    }

    fn resize(&mut self, x: f32, width: f32, start: f32, offset: f32) {
        self.divider = ((offset + x - start) / (width - 6.).max(2.)).clamp(0.30, 0.70);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn report_uses_nearest_rank_and_preserves_long_frames() {
        let mut values = vec![16.7; 20];
        values[18] = 40.;
        values[19] = 91.;
        assert_eq!(percentile(&values), 40.);
    }

    #[test]
    fn frame_timings_record_drag_transitions_and_main_thread_phases() {
        let meter = Meter::default();
        meter.start();
        let origin = Instant::now();
        for (offset, dragging) in [(0, false), (16, false), (47, true), (63, false)] {
            let started = origin + Duration::from_millis(offset);
            meter.begin_frame(started, dragging);
            let mut data = meter.0.borrow_mut();
            data.frame.as_mut().unwrap().painting = Some(started + Duration::from_millis(2));
            data.finish_frame(started + Duration::from_millis(5));
        }
        meter.stop();
        let data = meter.0.borrow();
        assert_eq!(data.phase_intervals, [vec![16.], vec![31., 16.]]);
        assert_eq!(data.preparation, [2.; 4]);
        assert_eq!(data.paint, [3.; 4]);
    }
}
