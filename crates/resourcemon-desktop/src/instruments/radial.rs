use std::f32::consts::{FRAC_PI_4, TAU};

use eframe::egui::{Pos2, vec2};

const START: f32 = 3.0 * FRAC_PI_4;
pub(super) const SWEEP: f32 = 6.0 * FRAC_PI_4;

pub(super) fn point(center: Pos2, radius: f32, fraction: f32) -> Pos2 {
    let (sin, cos) = (START + SWEEP * fraction).sin_cos();
    center + vec2(cos, sin) * radius
}

pub(super) fn position(center: Pos2, radius: f32, point: Pos2) -> Option<f32> {
    let delta = point - center;
    if !(radius * 0.48..=radius * 1.05).contains(&delta.length()) {
        return None;
    }
    // Small tolerance keeps the inverse of the first tick on the scale.
    let at = (delta.angle() - START + 0.0001).rem_euclid(TAU) - 0.0001;
    (at <= SWEEP + 0.0001).then_some((at / SWEEP).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_around_the_dial_round_trip_and_stay_on_the_scale() {
        let center = Pos2::new(100.0, 100.0);
        for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let at = position(center, 80.0, point(center, 71.0, fraction)).unwrap();
            assert!((at - fraction).abs() < 0.001);
        }
        assert_eq!(position(center, 80.0, center), None);
        assert_eq!(position(center, 80.0, center + vec2(0.0, 80.0)), None);
    }
}
