//! Whether two slides of an injection mold can both work: the mold opened in steps, from numbers
//! alone. No host calls: tested natively.
//!
//! All in the mold's frame (u, v across, w the pull). The slides stay on the core as the cavity
//! insert lifts off with the angle pins in it, and each pin drives its slide out along its way.

use crate::layout::Way;

/// A box in the mold: its lowest and highest corners.
pub type Box3 = ([f64; 3], [f64; 3]);

/// Overlaps up to this (mm) are two faces on each other.
const TOUCH: f64 = 0.02;
/// How far the mold opens, and how high a slice of a slide or a pin is, from one look to the next.
const STEP: f64 = 0.5;

/// The face of a slide's heel: from the height `from` up, the slide ends at `at` along its way's
/// axis, and `lean` mm sooner for each mm further up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heel {
    pub at: f64,
    pub from: f64,
    pub lean: f64,
}

/// An angle pin: its middle line goes through `at` (along the way's axis) at the height `level`, and
/// leans back from the way by `tan` going up; `across` is where it is on the other axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub diameter: f64,
    pub at: f64,
    pub level: f64,
    pub across: f64,
    pub tan: f64,
    /// The heights it runs from and to.
    pub from: f64,
    pub to: f64,
}

/// A slide as it is made: its boxes (tip and way out, body, foot), and how it moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Slide {
    pub number: usize,
    pub way: Way,
    pub boxes: Vec<Box3>,
    pub heel: Option<Heel>,
    pub pin: Option<Pin>,
    pub travel: f64,
    /// How far it comes out for each mm the mold opens.
    pub tan: f64,
}

/// A rectangle (u, v): lowest and highest corners.
type Rect = ([f64; 2], [f64; 2]);

impl Slide {
    /// What it covers at the height `w`, shut.
    fn section(&self, w: f64) -> Vec<Rect> {
        let a = self.way.axis;
        self.boxes
            .iter()
            .filter(|(min, max)| min[2] < w && w < max[2])
            .filter_map(|(min, max)| {
                let (mut lo, mut hi) = ([min[0], min[1]], [max[0], max[1]]);
                if let Some(h) = self.heel.filter(|h| w > h.from) {
                    let face = h.at - self.way.sign * (w - h.from) * h.lean;
                    if self.way.sign > 0.0 { hi[a] = hi[a].min(face) } else { lo[a] = lo[a].max(face) }
                }
                (lo[0] < hi[0] && lo[1] < hi[1]).then_some((lo, hi))
            })
            .collect()
    }

    /// How far it is moved (u, v) once it is `out` mm out, or as far as it goes.
    fn moved(&self, out: f64) -> [f64; 2] {
        let mut by = [0.0; 2];
        by[self.way.axis] = self.way.sign * out.min(self.travel);
        by
    }

    fn heights(&self) -> (f64, f64) {
        self.boxes.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), b| (lo.min(b.0[2]), hi.max(b.1[2])))
    }
}

fn shifted(r: &Rect, by: [f64; 2]) -> Rect {
    ([r.0[0] + by[0], r.0[1] + by[1]], [r.1[0] + by[0], r.1[1] + by[1]])
}

/// What two rectangles share, if more than faces touching.
fn shared(a: &Rect, b: &Rect) -> Option<Rect> {
    let lo = [a.0[0].max(b.0[0]), a.0[1].max(b.0[1])];
    let hi = [a.1[0].min(b.1[0]), a.1[1].min(b.1[1])];
    (hi[0] - lo[0] > TOUCH && hi[1] - lo[1] > TOUCH).then_some((lo, hi))
}

/// `of` without `less`, in rectangles.
fn without(of: &[Rect], less: &[Rect]) -> Vec<Rect> {
    let cuts = |i: usize| {
        let mut c: Vec<f64> = of.iter().chain(less).flat_map(|r| [r.0[i], r.1[i]]).collect();
        c.sort_by(f64::total_cmp);
        c.dedup();
        c
    };
    let (us, vs) = (cuts(0), cuts(1));
    let holds = |rects: &[Rect], u: f64, v: f64| rects.iter().any(|r| r.0[0] < u && u < r.1[0] && r.0[1] < v && v < r.1[1]);
    let mut out = Vec::new();
    for u in us.windows(2) {
        for v in vs.windows(2) {
            let (mu, mv) = ((u[0] + u[1]) / 2.0, (v[0] + v[1]) / 2.0);
            if holds(of, mu, mv) && !holds(less, mu, mv) {
                out.push(([u[0], v[0]], [u[1], v[1]]));
            }
        }
    }
    out
}

/// Whether the slide `first`, and `second` cut from what it left, run into each other on their way
/// out. `steel` says whether a point (shut) is mold and not part.
pub fn meet(first: &Slide, second: &Slide, steel: &dyn Fn([f64; 3]) -> bool) -> bool {
    if first.way == second.way && (first.travel - second.travel).abs() < TOUCH && first.tan == second.tan {
        return false;
    }
    let ((lo1, hi1), (lo2, hi2)) = (first.heights(), second.heights());
    let (lo, hi) = (lo1.max(lo2), hi1.min(hi2));
    let mut levels: Vec<f64> = [first, second].iter().flat_map(|s| s.boxes.iter().flat_map(|b| [b.0[2], b.1[2]])).filter(|w| (lo..=hi).contains(w)).collect();
    levels.sort_by(f64::total_cmp);
    // The two move at the same time as the mold opens, each at its own rate, to its own end.
    let opening = [first, second].iter().map(|s| s.travel / s.tan).fold(0.0, f64::max);
    let steps = ((opening / STEP).ceil() as usize).clamp(8, 100);
    for pair in levels.windows(2).filter(|p| p[1] - p[0] > TOUCH) {
        let slices = ((pair[1] - pair[0]) / STEP).ceil() as usize;
        for i in 0..slices {
            let w = pair[0] + (pair[1] - pair[0]) * (i as f64 + 0.5) / slices as f64;
            let a = first.section(w);
            let b = without(&second.section(w), &a);
            if a.is_empty() || b.is_empty() {
                continue;
            }
            for k in 1..=steps {
                let open = opening * k as f64 / steps as f64;
                let (by_a, by_b) = (first.moved(open * first.tan), second.moved(open * second.tan));
                for (x, y) in a.iter().flat_map(|x| b.iter().map(move |y| (x, y))) {
                    let Some((lo, hi)) = shared(&shifted(x, by_a), &shifted(y, by_b)) else { continue };
                    let hit = (0..9).any(|j| {
                        let p = [lo[0] + (hi[0] - lo[0]) * (0.1 + 0.4 * (j % 3) as f64), lo[1] + (hi[1] - lo[1]) * (0.1 + 0.4 * (j / 3) as f64)];
                        steel([p[0] - by_a[0], p[1] - by_a[1], w]) && steel([p[0] - by_b[0], p[1] - by_b[1], w])
                    });
                    if hit {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Whether the angle pin of the slide `of` runs into the slide `other`, with the mold shut or as it
/// opens: the pin rises with the cavity insert, `other` moves out on the core.
pub fn pin_meets(of: &Slide, other: &Slide) -> bool {
    let Some(pin) = of.pin else { return false };
    let (a, c, sign) = (of.way.axis, 1 - of.way.axis, of.way.sign);
    let r = pin.diameter / 2.0;
    // (Seen level, the leaning pin is longer along its way.)
    let along = r * (1.0 + pin.tan * pin.tan).sqrt();
    let (low, high) = other.heights();
    let slices = (((pin.to - pin.from) / STEP).ceil() as usize).max(1);
    let steps = (((high - pin.from) / STEP).ceil().max(0.0) as usize).min(400);
    for i in 0..slices {
        let w = pin.from + (pin.to - pin.from) * (i as f64 + 0.5) / slices as f64;
        let mid = pin.at - sign * (w - pin.level) * pin.tan;
        let mut rect: Rect = ([0.0; 2], [0.0; 2]);
        (rect.0[a], rect.1[a]) = (mid - along, mid + along);
        (rect.0[c], rect.1[c]) = (pin.across - r, pin.across + r);
        for k in 0..=steps {
            let open = STEP * k as f64;
            let at = w + open;
            if at < low || at > high {
                continue;
            }
            let by = other.moved(open * other.tan);
            if other.section(at).iter().any(|x| shared(&shifted(x, by), &rect).is_some()) {
                return true;
            }
        }
    }
    false
}

/// Whether two slides can't both work: they or their angle pins run into each other.
pub fn clash(first: &Slide, second: &Slide, steel: &dyn Fn([f64; 3]) -> bool) -> bool {
    pin_meets(first, second) || pin_meets(second, first) || meet(first, second, steel)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT_V: Way = Way { axis: 1, sign: 1.0 };
    const OUT_U: Way = Way { axis: 0, sign: 1.0 };

    /// A slide to +v from 16 to 45, 12 wide round `u`, between two heights, its pin in its middle and
    /// up 12 mm past it.
    fn to_v(number: usize, u: f64, w0: f64, w1: f64) -> Slide {
        let tan = 15f64.to_radians().tan();
        Slide {
            number,
            way: OUT_V,
            boxes: vec![([u - 6.0, 16.0, w0], [u + 6.0, 45.0, w1])],
            heel: None,
            pin: Some(Pin { diameter: 4.0, at: 30.0, level: (w0 + w1) / 2.0, across: u, tan, from: w0 - 1.0, to: w1 + 12.0 }),
            travel: 3.0,
            tan,
        }
    }

    #[test]
    fn a_pin_can_not_go_up_through_a_slide_over_it() {
        // A hole at 25 and one at 65, the upper slide down to the parting at 40.
        let (low, high) = (to_v(2, 0.0, 19.0, 31.0), to_v(1, 0.0, 40.0, 71.0));
        assert!(pin_meets(&low, &high) && !pin_meets(&high, &low));
        assert!(clash(&high, &low, &|_| true));
        // Not lowered, it is out of the pin's reach with the mold shut, and in its way as it opens.
        assert!(pin_meets(&low, &to_v(1, 0.0, 59.0, 71.0)));
        // Far enough beside it, or with no pin, all is well.
        assert!(!clash(&to_v(1, 8.5, 40.0, 71.0), &low, &|_| true));
        assert!(!clash(&high, &Slide { pin: None, ..low }, &|_| true));
    }

    #[test]
    fn two_slides_out_of_one_wall_go_together_unless_one_stops_behind_the_other() {
        // The bodies share 3 mm of their widths: the second is cut from what the first leaves.
        let (a, b) = (to_v(1, -4.5, 20.0, 32.0), to_v(2, 4.5, 26.0, 38.0));
        assert!(!meet(&a, &b, &|_| true));
        assert!(!meet(&a, &Slide { travel: 9.0, ..b.clone() }, &|_| true));
        // With a heel only on the first, the second has steel behind it, which it would run into.
        let heel = Some(Heel { at: 36.0, from: 21.0, lean: 0.3 });
        let far = Slide { heel, travel: 9.0, ..a };
        assert!(meet(&far, &b, &|_| true));
        assert!(!meet(&Slide { travel: 3.0, ..far }, &b, &|_| true));
    }

    #[test]
    fn slides_out_of_two_walls_meet_only_where_one_is_across_the_others_way() {
        let a = to_v(1, 20.0, 20.0, 32.0);
        // Out to +u, clear of the first; and one that starts behind it and must go through it.
        let to_u = |v0: f64, v1: f64, from: f64| Slide { number: 2, way: OUT_U, boxes: vec![([from, v0, 20.0], [60.0, v1, 32.0])], pin: None, ..a.clone() };
        assert!(!meet(&a, &to_u(-6.0, 6.0, 26.0), &|_| true));
        assert!(meet(&a, &to_u(18.0, 30.0, 5.0), &|_| true));
        // What lies in the part is no steel.
        assert!(!meet(&a, &to_u(18.0, 30.0, 5.0), &|p| p[0] > 14.0));
    }

    #[test]
    fn what_is_left_of_a_rectangle_adds_up() {
        let left = without(&[([0.0, 0.0], [4.0, 4.0])], &[([1.0, 1.0], [2.0, 2.0]), ([3.0, -1.0], [5.0, 5.0])]);
        let area: f64 = left.iter().map(|r| (r.1[0] - r.0[0]) * (r.1[1] - r.0[1])).sum();
        assert!((area - 11.0).abs() < 1e-9);
    }
}
