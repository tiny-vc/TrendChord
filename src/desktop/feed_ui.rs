use std::time::{Duration, Instant};

use gpui::{Context, Div, div, prelude::*, px};

use super::market_data::Status;
use super::{EDGE, Icon, MUTED, PANEL, UP, display_clock, rgb, status_label, zone_label};

pub const PLACEHOLDER_DELAY: Duration = Duration::from_millis(180);
const RECOVERY_LIFETIME: Duration = Duration::from_millis(850);

pub(super) fn status_style(status: Status) -> (Icon, u32) {
    match status {
        Status::Live => (Icon::Live, UP),
        Status::Loading => (Icon::Pending, MUTED),
        Status::Connecting => (Icon::Link, MUTED),
        Status::Resyncing => (Icon::Sync, 0xffcb79),
        Status::Retrying => (Icon::Retry, 0xffcb79),
        Status::Restricted => (Icon::Restricted, 0xffcb79),
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Recovery {
    seen_live: bool,
    began: Option<Instant>,
}

impl Recovery {
    pub fn frame(&mut self, previous: Status, now: Instant) {
        if previous != Status::Live {
            self.began = (self.seen_live
                && matches!(previous, Status::Retrying | Status::Resyncing))
            .then_some(now);
        }
        self.seen_live = true;
    }

    pub fn phase(self, now: Instant) -> Option<f32> {
        let age = now.checked_duration_since(self.began?)?;
        (age < RECOVERY_LIFETIME).then(|| age.as_secs_f32() / RECOVERY_LIFETIME.as_secs_f32())
    }
}

#[derive(Clone, Copy)]
pub enum Stage {
    Loading,
    Connecting,
    Waiting,
    Resyncing,
    Retrying,
    Restricted,
}

impl From<Status> for Stage {
    fn from(status: Status) -> Self {
        match status {
            Status::Loading => Self::Loading,
            Status::Connecting => Self::Connecting,
            Status::Live => Self::Waiting,
            Status::Resyncing => Self::Resyncing,
            Status::Retrying => Self::Retrying,
            Status::Restricted => Self::Restricted,
        }
    }
}

impl Stage {
    fn style(self) -> (Icon, u32) {
        match self {
            Self::Loading | Self::Waiting => status_style(Status::Loading),
            Self::Connecting => status_style(Status::Connecting),
            Self::Resyncing => status_style(Status::Resyncing),
            Self::Retrying => status_style(Status::Retrying),
            Self::Restricted => status_style(Status::Restricted),
        }
    }
}

pub fn delayed(since: Instant) -> bool {
    since.elapsed() >= PLACEHOLDER_DELAY
}

pub fn reveal_later<T: 'static>(cx: &mut Context<T>) {
    cx.spawn(async move |weak, cx| {
        cx.background_executor().timer(PLACEHOLDER_DELAY).await;
        let _ = weak.update(cx, |_, cx| cx.notify());
    })
    .detach();
}

pub fn line(stage: Stage, label: impl Into<gpui::SharedString>) -> Div {
    let (icon, color) = stage.style();
    div()
        .flex_shrink_0()
        .min_w(px(0.))
        .bg(rgb(PANEL))
        .px_2()
        .py_1()
        .text_size(px(10.))
        .child(status_label(icon, color, label))
}

pub fn last_observation(time: u64) -> String {
    tr_format!(
        "上次观测 {} {}",
        "Last observed {} {}",
        display_clock(time, true),
        zone_label()
    )
}

pub fn empty(
    stage: Stage,
    headline: &'static str,
    detail: &'static str,
    show_skeleton: bool,
) -> Div {
    div()
        .flex_1()
        .min_h(px(0.))
        .overflow_hidden()
        .px_3()
        .py_2()
        .flex()
        .flex_col()
        .gap_2()
        .child({
            let (icon, color) = stage.style();
            status_label(icon, color, headline)
        })
        .child(
            div()
                .text_size(px(10.))
                .text_color(rgb(MUTED))
                .child(detail),
        )
        .when(
            show_skeleton && matches!(stage, Stage::Loading | Stage::Connecting | Stage::Resyncing),
            |panel| {
                panel.child(
                    div()
                        .mt_2()
                        .flex_1()
                        .min_h(px(0.))
                        .overflow_hidden()
                        .px_3()
                        .py_2()
                        .border(px(1.))
                        .border_color(rgb(EDGE))
                        .bg(rgb(PANEL))
                        .child(div().h(px(7.)).w(px(89.)).bg(rgb(EDGE)))
                        .child(div().mt_3().h(px(5.)).w(px(53.)).bg(rgb(EDGE)))
                        .child(div().mt_4().w_full().h(px(1.)).bg(rgb(EDGE)))
                        .child(div().mt_4().w_full().h(px(1.)).bg(rgb(EDGE))),
                )
            },
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_requires_prior_live_data_and_ordinary_frames_do_not_restart_it() {
        let start = Instant::now();
        let mut recovery = Recovery::default();
        recovery.frame(Status::Retrying, start);
        assert_eq!(recovery.phase(start), None);

        let resumed = start + Duration::from_secs(1);
        recovery.frame(Status::Resyncing, resumed);
        assert_eq!(recovery.phase(resumed), Some(0.));
        recovery.frame(Status::Live, resumed + Duration::from_millis(20));
        assert!(recovery.phase(resumed + Duration::from_millis(20)).unwrap() > 0.);
        assert_eq!(recovery.phase(resumed + RECOVERY_LIFETIME), None);
    }

    #[test]
    fn retry_sync_and_restriction_remain_distinct_in_compact_views() {
        let icons =
            [Stage::Retrying, Stage::Resyncing, Stage::Restricted].map(|stage| stage.style().0);
        assert_eq!(icons, [Icon::Retry, Icon::Sync, Icon::Restricted]);
    }
}
