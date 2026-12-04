use gpui::{Pixels, Point, Window, point, px};

use super::{Motion, TEXT, rect, stroke, tint};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Effect {
    Touch,
    Breakout,
    Retest,
    Failed,
    Flow,
}

impl Effect {
    pub fn structure(effect: usize) -> Self {
        match effect {
            1 => Self::Breakout,
            2 => Self::Retest,
            3 => Self::Failed,
            _ => Self::Touch,
        }
    }

    pub fn priority(self) -> u8 {
        match self {
            Self::Touch => 0,
            Self::Retest | Self::Flow => 1,
            Self::Breakout => 2,
            Self::Failed => 3,
        }
    }

    pub fn leads_workbench(self) -> bool {
        matches!(self, Self::Breakout | Self::Failed)
    }
}

pub(super) fn supporting_motion(motion: Motion, primary: Option<Effect>) -> Motion {
    motion.limited(primary.is_some_and(Effect::leads_workbench))
}

#[test]
fn supporting_panels_keep_local_motion_during_confirmed_structure_effects() {
    for effect in [Effect::Breakout, Effect::Failed] {
        assert_eq!(
            supporting_motion(Motion::Full, Some(effect)),
            Motion::Reduced
        );
        assert_eq!(
            supporting_motion(Motion::Reduced, Some(effect)),
            Motion::Reduced
        );
        assert_eq!(supporting_motion(Motion::Off, Some(effect)), Motion::Off);
    }
    for effect in [
        Some(Effect::Touch),
        Some(Effect::Retest),
        Some(Effect::Flow),
        None,
    ] {
        assert_eq!(supporting_motion(Motion::Full, effect), Motion::Full);
    }
}

pub(super) struct Cue {
    pub effect: Effect,
    pub boundary: Point<Pixels>,
    pub event: Point<Pixels>,
    pub related: Option<Point<Pixels>>,
    pub color: u32,
    pub downward: bool,
}

fn ease(phase: f32) -> f32 {
    1. - (1. - phase).powi(3)
}

fn travel(direction: f32, boundary: f32, event: f32, reach: f32, progress: f32) -> f32 {
    let distance = ((event - boundary) * direction)
        .max(reach * 0.45)
        .min(reach);
    direction * distance * progress
}

pub(super) fn mark_secondary(
    window: &mut Window,
    cue: Effect,
    at: Point<Pixels>,
    downward: bool,
    color: u32,
    phase: f32,
) {
    let direction = if downward { 1. } else { -1. };
    let p = |x, y| at + point(px(x), px(y));
    let ink = tint(color, (220. * (1. - phase * 0.55)) as u8);
    // Cross the boundary line so the marker stays readable above an existing level.
    match cue {
        Effect::Breakout => {
            stroke(
                window,
                [p(0., -4. * direction), p(0., 6. * direction)],
                1.25,
                ink,
            );
            stroke(
                window,
                [
                    p(-3.5, 2. * direction),
                    p(0., 6. * direction),
                    p(3.5, 2. * direction),
                ],
                1.3,
                ink,
            );
        }
        Effect::Retest => stroke(
            window,
            [
                p(0., -4.5),
                p(4.5, 0.),
                p(0., 4.5),
                p(-4.5, 0.),
                p(0., -4.5),
            ],
            1.3,
            ink,
        ),
        Effect::Failed => {
            stroke(window, [p(-3.5, -3.5), p(3.5, 3.5)], 1.25, ink);
            stroke(window, [p(3.5, -3.5), p(-3.5, 3.5)], 1.25, ink);
        }
        Effect::Touch | Effect::Flow => stroke(window, [p(0., -3.), p(0., 3.)], 1.25, ink),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flash_travel_follows_price_direction_and_respects_its_reach() {
        assert_eq!(travel(-1., 100., 75., 50., 0.), 0.);
        assert_eq!(travel(-1., 100., 75., 50., 1.), -25.);
        assert_eq!(travel(1., 100., 180., 50., 1.), 50.);
        // An event too close to the boundary still has a legible direction cue.
        assert!(travel(1., 100., 100., 50., 1.) > 0.);
    }
}

pub(super) fn paint(window: &mut Window, cue: Cue, phase: f32, motion: Motion, price_height: f32) {
    if !motion.enabled() || !(0. ..1.).contains(&phase) {
        return;
    }
    let progress = ease(phase);
    let fade = 1. - phase.powf(1.3);
    let full = motion == Motion::Full;
    let scale = if full {
        (price_height / 260.).clamp(0.65, 1.15)
    } else {
        0.53
    };
    let accent = tint(cue.color, (245. * fade) as u8);
    let glow = tint(cue.color, ((if full { 91. } else { 55. }) * fade) as u8);
    let direction = if cue.downward { 1. } else { -1. };
    let boundary = |x, y| cue.boundary + point(px(x), px(y));
    let event = |x, y| cue.event + point(px(x), px(y));
    let rail = |window: &mut Window, start, end| {
        stroke(window, [start, end], 8. * scale, glow);
        stroke(window, [start, end], 1.55, accent);
    };
    match cue.effect {
        Effect::Touch => {
            let length = (7. + 27. * progress) * scale;
            rail(window, boundary(-length, 0.), boundary(length, 0.));
            rect(window, event(-1.5, -1.5), 3., 3., accent);
        }
        Effect::Breakout => {
            let reach = 84. * scale;
            let y = travel(
                direction,
                cue.boundary.y.into(),
                cue.event.y.into(),
                reach,
                progress,
            );
            let length = (17. + 27. * progress) * scale;
            rail(window, boundary(-length, 0.), boundary(length, 0.));
            rail(window, boundary(0., 0.), boundary(0., y));
            let wing = (7. + 13. * progress) * scale;
            for n in 0..if full { 3 } else { 1 } {
                let tip = y - direction * 9. * scale * n as f32;
                stroke(
                    window,
                    [
                        boundary(-wing, tip - direction * 7. * scale),
                        boundary(0., tip),
                        boundary(wing, tip - direction * 7. * scale),
                    ],
                    3.3 * scale,
                    glow,
                );
                stroke(
                    window,
                    [
                        boundary(-wing, tip - direction * 7. * scale),
                        boundary(0., tip),
                        boundary(wing, tip - direction * 7. * scale),
                    ],
                    1.5,
                    accent,
                );
            }
            if full {
                for n in 0..10 {
                    let side = if n % 2 == 0 { -1. } else { 1. };
                    let x = side * (6. + progress * (12. + (n / 2) as f32 * 8.)) * scale;
                    let spark_y = y * (0.26 + n as f32 * 0.08);
                    stroke(
                        window,
                        [
                            boundary(x, spark_y - direction * 5. * scale),
                            boundary(x + side * 2., spark_y),
                        ],
                        1.4,
                        accent,
                    );
                }
            }
        }
        Effect::Retest => {
            let distance = cue
                .related
                .map_or(-90., |point| f32::from(point.x - cue.boundary.x));
            let from = distance.clamp(-208. * scale, 0.);
            let tip = from * (1. - progress);
            rail(
                window,
                boundary((tip - 34. * scale).max(from), 0.),
                boundary(tip, 0.),
            );
            let aperture = (5. + 32. * (1. - progress)) * scale;
            for side in [-1., 1.] {
                let x = aperture * side;
                stroke(
                    window,
                    [
                        boundary(x + side * 6. * scale, -9. * scale),
                        boundary(x, -9. * scale),
                        boundary(x, 9. * scale),
                        boundary(x + side * 6. * scale, 9. * scale),
                    ],
                    1.6,
                    accent,
                );
            }
            rect(
                window,
                event(-2., -2.),
                4.,
                4.,
                tint(TEXT, (210. * fade) as u8),
            );
        }
        Effect::Failed => {
            let reach = 70. * scale;
            let y = travel(
                direction,
                cue.boundary.y.into(),
                cue.event.y.into(),
                reach,
                progress,
            );
            let width = (30. + progress * 30.) * scale;
            let half = width / 2.;
            rect(
                window,
                boundary(-half, y.min(0.)),
                width,
                y.abs(),
                tint(cue.color, (35. * fade) as u8),
            );
            rail(window, boundary(-half, y), boundary(half, y));
            for n in 0..if full { 3 } else { 1 } {
                let x = (n as f32 - if full { 1. } else { 0. }) * 12. * scale;
                let rise = 9. * scale * direction;
                stroke(
                    window,
                    [
                        boundary(x - 4. * scale, y - rise),
                        boundary(x, y),
                        boundary(x + 4. * scale, y - rise),
                    ],
                    1.6,
                    accent,
                );
            }
            let cross = 5. * scale;
            stroke(
                window,
                [boundary(-cross, -cross), boundary(cross, cross)],
                1.45,
                accent,
            );
            stroke(
                window,
                [boundary(cross, -cross), boundary(-cross, cross)],
                1.45,
                accent,
            );
        }
        Effect::Flow => {
            let radius = (5. + 21. * progress) * scale;
            let corners = [
                event(0., -radius),
                event(radius, 0.),
                event(0., radius),
                event(-radius, 0.),
                event(0., -radius),
            ];
            stroke(window, corners, 6. * scale, glow);
            stroke(window, corners, 1.6, accent);
        }
    }
}
