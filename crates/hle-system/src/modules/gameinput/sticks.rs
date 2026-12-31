//! The shape of a pad's sticks, chosen in the settings menu (Controls): how fast each one answers,
//! the curve of the way from the middle to the edge, and a dead zone on top of the title's own. The
//! menu gives them ([`set`]) as it finds them in its file and at every change; the pads are read
//! with them from the next read on ([`shaped`]).
//!
//! The first fifth of the way ([`REST`]) is the title's: its dead zone ends a little past it, and
//! what is shaped is the way beyond. Shaped from the middle on, a curve would only have made that
//! dead zone larger. With nothing chosen a stick goes to the title untouched, to the last bit.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::PadState;

/// The part of a stick's way that is left to the title's own dead zone.
const REST: f32 = 0.2;

/// The way from the title's dead zone to the edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Curve {
    /// As the pad has it.
    #[default]
    Even = 0,
    /// Finer near the middle.
    Fine,
    Finer,
    /// Quicker near the middle.
    Quick,
}

impl Curve {
    /// The curve the menu's file names.
    fn named(name: &str) -> Curve {
        match name {
            "fine" => Curve::Fine,
            "finer" => Curve::Finer,
            "quick" => Curve::Quick,
            _ => Curve::Even,
        }
    }

    /// Where `way` (0 to 1) ends up; both ends stay.
    fn of(self, way: f32) -> f32 {
        match self {
            Curve::Even => way,
            Curve::Fine => way.powf(1.5),
            Curve::Finer => way * way,
            Curve::Quick => way.sqrt(),
        }
    }
}

/// What the menu chose. The speeds and the dead zone are in percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    left: u16,
    right: u16,
    curve: Curve,
    dead: u16,
}

/// Nothing chosen.
const AS_IT_IS: Shape = Shape { left: 100, right: 100, curve: Curve::Even, dead: 0 };

impl Shape {
    /// All of it in one word, so that a read never has half of a change.
    fn packed(self) -> u64 {
        [self.left, self.right, self.curve as u16, self.dead].into_iter().fold(0, |all, v| all << 16 | u64::from(v))
    }

    fn unpacked(all: u64) -> Shape {
        let [left, right, curve, dead] = [48, 32, 16, 0].map(|at| (all >> at) as u16);
        let curve = match curve {
            1 => Curve::Fine,
            2 => Curve::Finer,
            3 => Curve::Quick,
            _ => Curve::Even,
        };
        Shape { left, right, curve, dead }
    }

    /// A stick at `at`, in this shape with its own `speed`: the direction stays, the way changes.
    fn stick(self, at: [f32; 2], speed: u16) -> [f32; 2] {
        if speed == AS_IT_IS.left && self.curve == AS_IT_IS.curve && self.dead == AS_IT_IS.dead {
            return at;
        }
        let way = at[0].hypot(at[1]);
        if way.is_nan() || way == 0.0 {
            return at;
        }
        let edge = REST + f32::from(self.dead) / 100.0;
        let to = if way <= edge {
            REST * way / edge
        } else {
            let beyond = self.curve.of(((way - edge) / (1.0 - edge)).min(1.0));
            REST + (1.0 - REST) * (beyond * f32::from(speed) / 100.0).min(1.0)
        };
        at.map(|v| v * (to / way))
    }

    fn pad(self, pad: PadState) -> PadState {
        let [left_x, left_y] = self.stick([pad.left_x, pad.left_y], self.left);
        let [right_x, right_y] = self.stick([pad.right_x, pad.right_y], self.right);
        PadState { left_x, left_y, right_x, right_y, ..pad }
    }
}

/// [`Shape::packed`]; 0 while nothing is chosen.
static SHAPE: AtomicU64 = AtomicU64::new(0);

/// The menu's choice, as its file has it: the speeds and the dead zone in percent, the curve by its
/// name. What is no number is as nothing chosen.
pub(crate) fn set(left: &str, right: &str, curve: &str, dead: &str) {
    let speed = |v: &str| v.parse::<u16>().map_or(100, |v| v.clamp(10, 300));
    let shape = Shape {
        left: speed(left),
        right: speed(right),
        curve: Curve::named(curve),
        dead: dead.parse::<u16>().map_or(0, |v| v.min(60)),
    };
    SHAPE.store(if shape == AS_IT_IS { 0 } else { shape.packed() }, Relaxed);
}

/// `pad` with its sticks in the shape the menu chose.
pub(super) fn shaped(pad: PadState) -> PadState {
    match SHAPE.load(Relaxed) {
        0 => pad,
        all => Shape::unpacked(all).pad(pad),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CURVES: [Curve; 4] = [Curve::Even, Curve::Fine, Curve::Finer, Curve::Quick];

    fn way(shape: Shape, way: f32) -> f32 {
        let [x, y] = shape.stick([way * 0.6, way * -0.8], shape.right);
        assert!(x >= 0.0 && y <= 0.0, "the direction stays");
        x.hypot(y)
    }

    #[test]
    fn a_stick_with_nothing_chosen_is_untouched() {
        for at in [[0.0, 0.0], [0.013, -0.2], [0.708, 0.7063], [-1.0, 1.0]] {
            assert_eq!(AS_IT_IS.stick(at, 100), at);
        }
        let pad = PadState { buttons: 4, left_trigger: 0.3, left_x: 0.1, right_y: -0.9, ..Default::default() };
        assert_eq!(AS_IT_IS.pad(pad), pad);
    }

    #[test]
    fn each_stick_has_its_own_speed() {
        let shape = Shape { left: 50, right: 200, ..AS_IT_IS };
        let out = shape.pad(PadState { left_x: 1.0, right_x: 0.6, left_trigger: 0.5, ..Default::default() });
        assert!((out.left_x - 0.6).abs() < 1e-5, "half of the way beyond the title's dead zone: {}", out.left_x);
        assert!((out.right_x - 1.0).abs() < 1e-5, "at the edge halfway: {}", out.right_x);
        assert_eq!((out.left_y, out.right_y, out.left_trigger), (0.0, 0.0, 0.5));
    }

    #[test]
    fn a_curve_keeps_both_ends_and_never_goes_back() {
        for curve in CURVES {
            for dead in [0, 10, 30] {
                let shape = Shape { curve, dead, ..AS_IT_IS };
                assert_eq!(way(shape, 0.0), 0.0);
                assert!((way(shape, 1.0) - 1.0).abs() < 1e-4, "{curve:?}");
                let all: Vec<f32> = (0..=100).map(|n| way(shape, n as f32 / 100.0)).collect();
                assert!(all.windows(2).all(|w| w[0] <= w[1] + 1e-6), "{curve:?} {dead}");
            }
        }
        let half = |curve| way(Shape { curve, ..AS_IT_IS }, 0.6);
        assert!(half(Curve::Finer) < half(Curve::Fine));
        assert!(half(Curve::Fine) < half(Curve::Even));
        assert!(half(Curve::Even) < half(Curve::Quick));
    }

    #[test]
    fn a_dead_zone_adds_to_the_titles() {
        let shape = Shape { dead: 15, ..AS_IT_IS };
        // Drifting this far, the stick stays inside what the title takes for its rest.
        assert!(way(shape, 0.34) < REST);
        assert!((way(shape, 0.35) - REST).abs() < 1e-5);
        assert!(way(shape, 0.5) > REST);
    }

    #[test]
    fn a_stick_in_a_corner_goes_no_further_than_the_edge() {
        let [x, y] = Shape { right: 150, ..AS_IT_IS }.stick([1.0, 1.0], 150);
        assert!((x.hypot(y) - 1.0).abs() < 1e-5 && x == y);
    }

    #[test]
    fn a_shape_goes_through_its_word() {
        for curve in CURVES {
            let shape = Shape { left: 50, right: 150, curve, dead: 30 };
            assert_eq!(Shape::unpacked(shape.packed()), shape);
        }
        assert_ne!(AS_IT_IS.packed(), 0);
        assert_eq!(["even", "fine", "finer", "quick", ""].map(Curve::named), [CURVES[0], CURVES[1], CURVES[2], CURVES[3], CURVES[0]]);
    }
}
