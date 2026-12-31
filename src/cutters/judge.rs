//! Tests of the cutters against a judge of their own (#12): tabs, necks and slots whose sides lean each on its own.
//!
//! The judge shares no code with `walls`, and knows nothing of walls that face each other. It works out where the
//! cutter can stand from the shape itself, and measures what is left standing at points all along the place's walls:
//! - a cutter no wider than the place's mouth may leave there what it leaves where the place has that one corner only;
//! - a wider one may leave only what it leaves in a plain corner of that angle, with both walls long enough for it.
//!   That corner can be one of the place's own, or the one that its two sides make, with its tip cut off.

use std::ops::Range;

use super::TRIED;
use super::tests::{need, prism, widest};

type P = [f64; 2];

/// What a cutter may be too wide on the radius, as the sheet allows, and what the judge lets pass, mm.
const LOOSE: f64 = 0.01;
const PASS: f64 = 0.06;

fn gap(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn off_edge(p: P, [a, b]: [P; 2]) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let x = ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]);
    let x = x.clamp(0.0, 1.0);
    gap(p, [a[0] + d[0] * x, a[1] + d[1] * x])
}

/// Where a cutter of the radius `r` can stand near `about`.
struct Stands {
    edges: Vec<[P; 2]>,
    all: Vec<[P; 2]>,
    r: f64,
    /// Where it touches two things at once.
    held: Vec<P>,
}

impl Stands {
    fn new(loops: &[Vec<P>], r: f64, about: P, reach: f64) -> Stands {
        let all: Vec<[P; 2]> = loops.iter().flat_map(|l| (0..l.len()).map(|k| [l[k], l[(k + 1) % l.len()]])).filter(|e| gap(e[0], e[1]) > 1e-9).collect();
        let edges = all.iter().copied().filter(|&e| off_edge(about, e) < reach + 2.0 * r).collect();
        let mut out = Stands { edges, all, r, held: Vec::new() };
        // The cutter's middle is on a line beside each edge, either side, or on a circle round each point.
        let lines: Vec<[P; 2]> = out.edges.iter().flat_map(|&e| [1.0, -1.0].map(|s| Self::beside(e, s * r))).collect();
        let points: Vec<P> = out.edges.iter().map(|e| e[0]).collect();
        let mut found = Vec::new();
        for (k, &[a, b]) in lines.iter().enumerate() {
            let d = [b[0] - a[0], b[1] - a[1]];
            for &[p, q] in &lines[..k] {
                let e = [q[0] - p[0], q[1] - p[1]];
                let det = d[0] * e[1] - d[1] * e[0];
                if det.abs() > 1e-9 {
                    let x = ((p[0] - a[0]) * e[1] - (p[1] - a[1]) * e[0]) / det;
                    found.push([a[0] + d[0] * x, a[1] + d[1] * x]);
                }
            }
            let long = gap(a, b);
            for &c in &points {
                let x = ((c[0] - a[0]) * d[0] + (c[1] - a[1]) * d[1]) / long;
                let near = [a[0] + d[0] / long * x, a[1] + d[1] / long * x];
                let h = r * r - gap(near, c).powi(2);
                if h >= 0.0 {
                    found.extend([1.0, -1.0].map(|s| [0, 1].map(|i| near[i] + s * h.sqrt() * d[i] / long)));
                }
            }
        }
        for (k, &a) in points.iter().enumerate() {
            for &b in &points[..k] {
                let far = gap(a, b);
                if far > 1e-9 && far < 2.0 * r {
                    let h = (r * r - far * far / 4.0).sqrt() / far;
                    let d = [b[0] - a[0], b[1] - a[1]];
                    found.extend([h, -h].map(|h| [(a[0] + b[0]) / 2.0 - h * d[1], (a[1] + b[1]) / 2.0 + h * d[0]]));
                }
            }
        }
        out.held = found.into_iter().filter(|&c| out.free(c)).collect();
        out
    }

    fn beside([a, b]: [P; 2], by: f64) -> [P; 2] {
        let long = gap(a, b);
        let n = [-(b[1] - a[1]) / long * by, (b[0] - a[0]) / long * by];
        [[a[0] + n[0], a[1] + n[1]], [b[0] + n[0], b[1] + n[1]]]
    }

    fn free(&self, c: P) -> bool {
        self.edges.iter().all(|&e| off_edge(c, e) >= self.r - 1e-7)
            && self.all.iter().filter(|[a, b]| (a[1] > c[1]) != (b[1] > c[1]) && a[0] + (b[0] - a[0]) * (c[1] - a[1]) / (b[1] - a[1]) > c[0]).count() % 2 == 1
    }

    /// How much is left standing in front of `p` when the cutter has been everywhere that it can.
    fn left(&self, p: P) -> f64 {
        if self.free(p) {
            return -self.r;
        }
        let near = |[a, b]: [P; 2]| {
            let d = [b[0] - a[0], b[1] - a[1]];
            let x = ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]);
            [a[0] + d[0] * x, a[1] + d[1] * x]
        };
        let lines = self.edges.iter().flat_map(|&e| [1.0, -1.0].map(|s| near(Self::beside(e, s * self.r))));
        let round = self.edges.iter().filter(|e| gap(e[0], p) > 1e-9).map(|e| [0, 1].map(|i| e[0][i] + (p[i] - e[0][i]) / gap(e[0], p) * self.r));
        let least = lines.chain(round).filter(|&c| self.free(c)).chain(self.held.iter().copied()).map(|c| gap(p, c)).fold(f64::INFINITY, f64::min);
        least - self.r
    }
}

/// A tab or slot, foot on y = 0 and the end at `high`, or a neck, with how far each side leans in, degrees. The right
/// side comes first.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    foot: f64,
    high: f64,
    lean: [f64; 2],
    /// How round each lip is (its radius), and how much lower it is than y = 0: the side runs on that far.
    round: [f64; 2],
    drop: [f64; 2],
    /// The left side is the plate's own end wall: it has no lip.
    end: bool,
}

impl Place {
    /// Right foot, right and left end, left foot.
    fn walls(&self) -> [P; 4] {
        let [a, b] = self.lean.map(|x| self.high * x.to_radians().tan());
        let h = self.foot / 2.0;
        [[h, 0.0], [h - a, self.high], [b - h, self.high], [-h, 0.0]]
    }

    /// One side with its lip, from the plate's side to the tip.
    fn side(&self, k: usize) -> Vec<P> {
        let out = if k == 0 { 1.0 } else { -1.0 };
        let at = |y: f64| [out * (self.foot / 2.0 - y * self.lean[k].to_radians().tan()), y];
        let tip = at(self.high);
        if self.end && k == 1 {
            // Down to 12 mm below the lip, and then a little in, so that the plate's lower corner is not a sharp one.
            let bend = at(-12.0);
            return vec![[bend[0] + 3.0, -30.0], bend, tip];
        }
        let foot = at(-self.drop[k]);
        let long = gap(foot, tip);
        let way = [(tip[0] - foot[0]) / long, (tip[1] - foot[1]) / long];
        // The wall between the plate's side and this one is rounded off, at most over 9 tenths of the side.
        let half = (out * way[0]).acos() / 2.0;
        let r = self.round[k].min(0.9 * long * half.tan());
        if r < 1e-6 {
            return vec![foot, tip];
        }
        let t = r / half.tan();
        let middle = [foot[0] + out * t, foot[1] - r];
        // Its middle is on the wall's side of both: above the plate's side, for the cavity is below that.
        let middle = [middle[0], middle[1] + 2.0 * r];
        let (from, to) = ([foot[0] + out * t, foot[1]], [foot[0] + way[0] * t, foot[1] + way[1] * t]);
        let angle = |p: P| (p[1] - middle[1]).atan2(p[0] - middle[0]);
        let mut by = angle(to) - angle(from);
        if by.abs() > std::f64::consts::PI {
            by -= std::f64::consts::TAU * by.signum();
        }
        let arc = (1..12).map(|n| angle(from) + by * f64::from(n) / 12.0).map(|x| [middle[0] + r * x.cos(), middle[1] + r * x.sin()]);
        std::iter::once(from).chain(arc).chain([to, tip]).collect()
    }

    /// How wide it is where both of its sides have begun, behind the lips.
    fn mouth(&self) -> f64 {
        let begins = |k: usize| if self.end && k == 1 { f64::NEG_INFINITY } else { self.back(k)[1][1] };
        self.foot - begins(0).max(begins(1)) * self.lean.iter().map(|x| x.to_radians().tan()).sum::<f64>()
    }

    /// The same from the tip to the plate's side.
    fn back(&self, k: usize) -> Vec<P> {
        self.side(k).into_iter().rev().collect()
    }

    /// Points along the wall from `a` to `b`.
    fn along(a: P, b: P) -> impl Iterator<Item = P> {
        (0..=60).map(move |k| [0, 1].map(|i| a[i] + (b[i] - a[i]) * f64::from(k) / 60.0))
    }

    /// How much more than it may a cutter leaves in this tab or slot of the part `loops`.
    fn too_much(&self, loops: &[Vec<P>], cutter: f64) -> f64 {
        let r = cutter / 2.0 - LOOSE;
        let [_, c, d, _] = self.walls();
        let real = Stands::new(loops, r, [0.0, 0.0], self.high + self.foot);
        // Where each side's straight wall begins.
        let [v, w] = [0, 1].map(|k| self.back(k)[1]);
        // The same place with one of its corners only, the end running on for ever.
        let left = if self.end { vec![[60.0, -30.0]] } else { vec![[-60.0, -self.drop[1]], [-60.0, -60.0], [60.0, -60.0]] };
        let one = [
            [&[[-60.0, -60.0], [60.0, -60.0], [60.0, -self.drop[0]]], &self.side(0)[..], &[[-60.0, self.high]]].concat(),
            [&[[60.0, self.high]], &self.back(1)[..], &left].concat(),
        ]
        .map(|l| Stands::new(&[l], r, [0.0, 0.0], self.high + self.foot));
        let plain = |k: usize, p: P| {
            let (tip, foot) = if k == 0 { (c, v) } else { (d, w) };
            let t = r / ((90.0 + self.lean[k]) / 2.0).to_radians().tan();
            if gap(tip, foot).min(gap(c, d)) >= t - 0.02 && gap(tip, p) < t { r.hypot(t - gap(tip, p)) - r } else { 0.0 }
        };
        // The two sides alone can be one plain corner too, no sharper than 75 degrees, with its tip cut off: the cutter's
        // middle where it touches both, if they are long enough.
        let [a, b] = self.lean.map(|x| x.to_radians().sin_cos());
        let square = self.lean[0] + self.lean[1];
        let middle = {
            // Where both are the radius off: x a.1 + y a.0 = h a.1 - r, and the same for the left one.
            let (e, f) = (self.foot / 2.0 * a.1 - r, self.foot / 2.0 * b.1 - r);
            let det = a.1 * b.0 + a.0 * b.1;
            [(e * b.0 - f * a.0) / det, (a.1 * f + b.1 * e) / det]
        };
        let on = |tip: P, foot: P| off_edge(middle, [tip, foot]) <= r + 0.001 && gap(middle, foot) > r && gap(middle, tip) > r;
        // On a round part the end can also make one plain corner with the round beside the lip, if the cutter touches both.
        let beside = [1.0, -1.0].map(|out: f64| {
            let own = |p: P| self.side(0).iter().chain(&self.side(1)).any(|q| gap(p, *q) < 1e-9);
            real.edges.iter().filter(|e| !(own(e[0]) && own(e[1])) && e.iter().all(|p| out * p[0] > 0.0 && p[1] < 1e-9 && p[1] > -r)).find_map(|&e| {
                // The middle is the radius off the end, and off this edge on one side or the other.
                [r, -r].iter().find_map(|&by| {
                    let [a, b] = Stands::beside(e, by);
                    let y = self.high - r;
                    let x = a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]);
                    let m = [x, y];
                    (x < c[0] && x > d[0] && off_edge(m, e) <= r + 0.001 && real.free(m)).then_some(m)
                })
            })
        });
        // From 80 degrees on one of them may be short, as the side of a step may.
        let both = (square >= 75.0 && on(c, v) && on(d, w) || square >= 80.0 && (on(c, v) || on(d, w))).then_some(middle);
        let may = |k: usize, p: P| {
            let one = if 2.0 * r <= self.mouth() { one[k].left(p) } else { plain(k, p) };
            both.into_iter().chain(beside[k]).map(|m| gap(p, m) - r).fold(one, f64::max)
        };
        let mut walls = [0, 1].map(|k| self.side(k));
        if self.end {
            // Not down to the plate's lower corner: that is none of the place's own.
            walls[1] = [w, d].map(|p| if p == w { [w[0] + (d[0] - w[0]) * 0.2, w[1] + (d[1] - w[1]) * 0.2] } else { p }).to_vec();
        }
        let sides = walls.iter().enumerate().flat_map(|(k, l)| l.windows(2).flat_map(|x| Self::along(x[0], x[1])).map(move |p| (k, p))).map(|(k, p)| (p, may(k, p)));
        let end = Self::along(c, d).map(|p| (p, may(0, p).max(may(1, p))));
        sides.chain(end).map(|(p, may)| real.left(p) - may.max(0.0)).fold(0.0, f64::max)
    }

    /// The same for a neck: nothing may be left anywhere in it.
    fn blocked(&self, loops: &[Vec<P>], cutter: f64) -> f64 {
        let real = Stands::new(loops, cutter / 2.0 - LOOSE, [0.0, 0.0], self.high + self.foot);
        let [v, c, d, w] = self.walls();
        (0..=8).flat_map(|k| Self::along([0, 1].map(|i| v[i] + (w[i] - v[i]) * f64::from(k) / 8.0), [0, 1].map(|i| c[i] + (d[i] - c[i]) * f64::from(k) / 8.0))).map(|p| real.left(p)).fold(0.0, f64::max)
    }
}

/// Points on a circle about `at`, between two points on it, the left way round.
fn round(at: P, r: f64, from: P, to: P, n: usize) -> Vec<P> {
    let angle = |p: P| (p[1] - at[1]).atan2(p[0] - at[0]);
    let (a, mut b) = (angle(from), angle(to));
    if b <= a {
        b += std::f64::consts::TAU;
    }
    (1..n).map(|k| a + (b - a) * k as f64 / n as f64).map(|x| [at[0] + r * x.cos(), at[1] + r * x.sin()]).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Tab,
    Neck,
    Slot,
}

/// The outlines of a part with this place: straight, or round (then the foot is a chord of the round).
fn part(kind: Kind, p: &Place, curved: bool) -> Vec<Vec<P>> {
    let walls = p.walls();
    let [v, c, d, w] = walls;
    let h = p.foot / 2.0;
    match (kind, curved) {
        (Kind::Tab, false) => vec![[&[[-20.0, -40.0], [20.0, -40.0], [20.0, 0.0]][..], &walls, &[[-20.0, 0.0]]].concat()],
        (Kind::Tab, true) => {
            let at = [0.0, -(400.0 - h * h).sqrt()];
            vec![[walls.to_vec(), round(at, 20.0, w, v, 90)].concat()]
        }
        // Into a post that stands in the cavity.
        (Kind::Slot, false) => vec![vec![[-32.0, -44.0], [32.0, -44.0], [32.0, 46.0], [-32.0, 46.0]], [&walls[..], &[[-12.0, 0.0], [-12.0, 24.0], [12.0, 24.0], [12.0, 0.0]]].concat()],
        (Kind::Slot, true) => {
            let at = [0.0, (144.0 - h * h).sqrt()];
            let mut post = round(at, 12.0, v, w, 60);
            post.reverse();
            vec![vec![[-32.0, -44.0], [32.0, -44.0], [32.0, 36.0], [-32.0, 36.0]], [walls.to_vec(), post].concat()]
        }
        (Kind::Neck, false) => vec![vec![[-15.0, -25.0], [15.0, -25.0], [15.0, 0.0], v, c, [15.0, p.high], [15.0, p.high + 25.0], [-15.0, p.high + 25.0], [-15.0, p.high], d, w, [-15.0, 0.0]]],
        (Kind::Neck, true) => {
            let low = [0.0, -(225.0 - h * h).sqrt()];
            // Both upper feet on the other round: it leans a little where they are not even.
            let m = (c[0] + d[0]) / 2.0;
            let up = [m, p.high + (225.0 - (c[0] - m).powi(2)).sqrt()];
            vec![[&[v, c][..], &round(up, 15.0, c, d, 60), &[d, w], &round(low, 15.0, w, v, 60)].concat()]
        }
    }
}

/// Turned, so that no wall lies along the grid's squares by chance.
fn turned(loops: &[Vec<P>], deg: f64) -> Vec<Vec<P>> {
    let (s, c) = deg.to_radians().sin_cos();
    loops.iter().map(|l| l.iter().map(|p| [50.0 + c * p[0] - s * p[1], 50.0 + s * p[0] + c * p[1]]).collect()).collect()
}

#[test]
fn the_judge_is_right_where_it_can_be_worked_out_by_hand() {
    // A 20 mm cutter in an 8 x 0.8 mm tab leaves 0.74 mm in its corners, and an 8 mm one 0.66.
    let p = Place { foot: 8.0, high: 0.8, lean: [0.0; 2], ..Place::default() };
    let loops = part(Kind::Tab, &p, false);
    for (cutter, want) in [20.0, 8.0].map(|c: f64| (c, c / 2.0 - LOOSE)).map(|(c, r)| (c, (r * r + 1.6 * r - 0.64).sqrt() - r)) {
        // On the parting of the tab's side and end, by Pythagoras from the lip and the end.
        let left = Stands::new(&loops, cutter / 2.0 - LOOSE, [0.0; 2], 9.0).left([4.0, 0.8]);
        assert!((left - want).abs() < 1e-6, "{cutter}: {left}, not {want}");
    }
    assert!(p.too_much(&loops, 8.0) < 1e-6 && p.too_much(&loops, 10.0) > 0.6 && p.too_much(&loops, 20.0) > 0.7);
    // One 10 mm deep with square corners: a 6 mm cutter in 6 mm leaves plain corners, an 8 mm one the whole tab.
    let p = Place { foot: 6.0, high: 10.0, lean: [0.0; 2], ..Place::default() };
    let loops = part(Kind::Tab, &p, false);
    assert!(p.too_much(&loops, 6.0) < 1e-6 && p.too_much(&loops, 8.0) > 5.0);
    // Its sides at 30 degrees from the plate's side, a wider one than the foot touches all three walls.
    let p = Place { foot: 10.0, high: 2.0, lean: [60.0; 2], ..Place::default() };
    assert!(p.too_much(&part(Kind::Tab, &p, false), 10.0) < 0.01);
    // A 90 degree corner with its tip cut off: 6 mm touches both sides, and 20 mm only the feet.
    let p = Place { foot: 10.0, high: 4.0, lean: [45.0; 2], ..Place::default() };
    let loops = part(Kind::Tab, &p, false);
    assert!(p.too_much(&loops, 6.0) < 1e-6 && p.too_much(&loops, 20.0) > 1.0);
    // A 4 mm neck takes 4 mm.
    let p = Place { foot: 4.0, high: 3.0, lean: [0.0; 2], ..Place::default() };
    let loops = part(Kind::Neck, &p, false);
    assert!(p.blocked(&loops, 4.0) < 1e-6 && p.blocked(&loops, 5.0) > 0.5);
}

#[test]
fn a_tab_with_leaning_sides_gets_no_cutter_wider_than_its_foot() {
    // The review's table: foot, depth, how far each side leans, and the widest cutter that is right.
    for (foot, high, lean, want) in [(8.0, 0.8, 0.0, 8.0), (8.0, 0.8, 6.0, 8.0), (6.0, 0.5, 10.0, 6.0), (3.0, 0.2, 3.0, 3.0), (6.35, 1.0, 10.0, 6.0), (4.0, 1.0, 6.0, 4.0), (15.0, 3.0, 5.0, 12.0)] {
        let p = Place { foot, high, lean: [lean; 2], ..Place::default() };
        for curved in [false, true] {
            assert_eq!(widest(&prism(&turned(&part(Kind::Tab, &p, curved), 0.0), [0.0, 3.0]), 0.0, true), Some(want), "{p:?}, round: {curved}");
        }
        // The other way, wider at the end: its corners are sharp, so it may be less.
        let p = Place { lean: [-lean; 2], ..p };
        assert!(widest(&prism(&turned(&part(Kind::Tab, &p, false), 0.0), [0.0, 3.0]), 0.0, true) <= Some(want), "{p:?}");
    }
}

/// The first of these, to print.
fn few(some: &[String]) -> String {
    some[..some.len().min(12)].join("\n")
}

/// Parts spread evenly over all sizes, each side leaning on its own from `lean[0]` to `lean[1]` degrees: those that get
/// a cutter that leaves too much, those that get one much too narrow, and how many could.
fn judged(some: Range<usize>, lean: [f64; 2]) -> (Vec<String>, Vec<String>, usize) {
    let parts = four(some, |x| judged_some(x, lean));
    let fair = parts.iter().map(|x| x.2).sum();
    let (wide, narrow): (Vec<_>, Vec<_>) = parts.into_iter().map(|x| (x.0, x.1)).unzip();
    (wide.concat(), narrow.concat(), fair)
}

/// The same work on four parts of a range at a time, for it takes long.
fn four<T: Send>(some: Range<usize>, f: impl Fn(Range<usize>) -> T + Sync) -> Vec<T> {
    let part = some.len().div_ceil(4);
    std::thread::scope(|s| {
        let all: Vec<_> = (0..4).map(|i| some.start + i * part).map(|a| a..(a + part).min(some.end)).map(|x| s.spawn(|| f(x))).collect();
        all.into_iter().map(|x| x.join().unwrap()).collect()
    })
}

fn judged_some(some: Range<usize>, lean: [f64; 2]) -> (Vec<String>, Vec<String>, usize) {
    let (mut wide, mut narrow, mut fair) = (Vec::new(), Vec::new(), 0);
    for k in some {
        // The same in every run.
        let at = |by: f64| ((k + 1) as f64 * by).fract();
        let kind = [Kind::Tab, Kind::Neck, Kind::Slot][k % 3];
        let curved = k / 3 % 2 == 1;
        let mut p = Place { foot: 2.0 + 10.0 * at(0.618_034), high: 0.1 + 5.9 * at(0.414_214).powi(2), lean: [0.732_051, 0.236_068].map(|x| lean[0] + (lean[1] - lean[0]) * at(x)), ..Place::default() };
        // Sides that lean in may not meet, and those that lean out stay inside the post.
        let close = p.lean.iter().map(|x| x.to_radians().tan()).sum::<f64>();
        if p.high * close > p.foot - 0.3 {
            p.high = (p.foot - 0.3) / close;
        }
        let loops = part(kind, &p, curved);
        let too_much = |cutter: f64| if kind == Kind::Neck { p.blocked(&loops, cutter) } else { p.too_much(&loops, cutter) };
        let deg = if k % 4 == 0 { 0.0 } else { 360.0 * at(0.302_776) };
        // In the top block, and in the bottom one.
        let found = if k % 5 == 0 { need(&prism(&turned(&loops, deg), [-3.0, 0.0]), 0.0, false) } else { need(&prism(&turned(&loops, deg), [0.0, 3.0]), 0.0, true) }.unwrap();
        assert_eq!((found.unfollowed, found.left_out), (0, 0), "{k}: {kind:?}, round {curved}, {p:?}");
        let what = |x: f64| format!("{k}: {kind:?}, round {curved}, {p:.2?}: {:?} leaves {x:.2}", found.widest);
        if let Some(d) = found.widest
            && too_much(d) > PASS
        {
            wide.push(what(too_much(d)));
        }
        // Sharp corners get none on purpose. Elsewhere it should not be much too narrow either.
        if kind == Kind::Neck || p.lean.iter().all(|&x| x >= 0.0) {
            fair += 1;
            // Only looked for where it is much narrower than the foot, and among those that the grid can judge.
            let best = TRIED.into_iter().filter(|&d| d >= found.narrowest_tried && d <= p.foot && found.widest.unwrap_or(0.0) < d / 2.0).rfind(|&d| too_much(d) <= PASS);
            if best.is_some() {
                narrow.push(format!("{}, and {best:?} would do", what(0.0)));
            }
        }
    }
    (wide, narrow, fair)
}

#[test]
fn what_is_left_in_leaning_tabs_necks_and_slots_is_a_plain_corner() {
    let (wide, narrow, fair) = judged(0..1500, [-30.0, 30.0]);
    assert!(wide.is_empty(), "{} too wide:\n{}", wide.len(), few(&wide));
    assert!(narrow.len() * 50 <= fair, "{} of {fair} much too narrow:\n{}", narrow.len(), few(&narrow));
}

/// The outlines of a plate with this place, its lips round or uneven, or at the plate's end.
fn shape(kind: Kind, p: &Place) -> Vec<Vec<P>> {
    let h = p.foot / 2.0;
    let [low, up] = [0, 1].map(|k| -p.drop[k]);
    let (right, left) = (p.side(0), p.back(1));
    match kind {
        Kind::Tab if p.end => vec![[&[[h + 26.0, -30.0], [h + 26.0, low]], &right[..], &left].concat()],
        Kind::Tab => vec![[&[[-h - 14.0, -34.0], [h + 14.0, -34.0], [h + 14.0, low]], &right[..], &left, &[[-h - 14.0, up]]].concat()],
        Kind::Neck => {
            let (x, y) = (h + 12.0, p.high);
            vec![[&[[-x, -25.0], [x, -25.0], [x, low]], &right[..], &[[x, y], [x, y + 25.0], [-x, y + 25.0], [-x, y]], &left, &[[-x, up]]].concat()]
        }
        Kind::Slot => {
            let (x, y) = (h + 8.0, p.high + 4.0);
            let post = [&right[..], &left, &[[-x, up], [-x, y], [x, y], [x, low]]].concat();
            vec![vec![[-x - 22.0, -26.0], [x + 22.0, -26.0], [x + 22.0, y + 22.0], [-x - 22.0, y + 22.0]], post]
        }
    }
}

/// The widest cutter in a plate with this place, and whether all of it was looked at.
fn found(kind: Kind, p: &Place, deg: f64) -> super::Need {
    need(&prism(&turned(&shape(kind, p), deg), [0.0, 3.0]), 0.0, true).unwrap()
}

#[test]
fn a_tab_at_the_plates_end_gets_no_cutter_wider_than_itself() {
    // The review's table: wide, deep, and how far the end wall leans.
    for (foot, high, lean, want) in [(12.0, 0.3, 0.0, 12.0), (12.0, 0.3, 3.0, 12.0), (15.0, 1.0, 6.0, 12.0), (8.0, 0.8, 6.0, 8.0), (4.0, 0.3, 10.0, 4.0), (12.0, 1.0, 20.0, 12.0)] {
        let p = Place { foot, high, lean: [0.0, lean], end: true, ..Place::default() };
        for deg in [0.0, 33.0] {
            let got = found(Kind::Tab, &p, deg);
            assert_eq!((got.widest, got.unfollowed), (Some(want), 0), "{p:?} turned {deg}");
        }
    }
    // And its outline: 11.99 mm from the lip to the wall.
    let l = vec![[-0.629, -12.0], [2.0, -30.0], [45.0, -30.0], [45.0, 0.0], [12.0, 0.0], [12.0, 0.3], [0.016, 0.3]];
    assert_eq!(widest(&prism(&[l], [0.0, 3.0]), 0.0, true), Some(12.0));
}

/// The part `k` of all the shapes together: tabs in the middle and at the end, necks and slots, with sharp, round and
/// uneven lips, spread evenly over all sizes and the same in every run.
fn mixed(k: usize, lean: [f64; 2]) -> (Kind, Place) {
    let at = |by: f64| ((k + 1) as f64 * by).fract();
    let kind = [Kind::Tab, Kind::Tab, Kind::Neck, Kind::Slot][k % 4];
    let lips = k / 4 % 4;
    let mut p = Place { foot: 2.0 + 13.0 * at(0.618_034), high: 0.1 + 5.9 * at(0.414_214).powi(2), lean: [0.732_051, 0.236_068].map(|x| lean[0] + (lean[1] - lean[0]) * at(x)), end: k % 4 == 1, ..Place::default() };
    if lips % 2 == 1 {
        p.round = [0.302_776, 0.645_751].map(|x| 0.2 + 2.3 * at(x));
    }
    if lips >= 2 {
        p.drop[k / 16 % 2] = 0.1 + 2.0 * at(0.162_278);
    }
    let close = p.lean.iter().map(|x| x.to_radians().tan()).sum::<f64>();
    if p.high * close > p.foot - 0.3 {
        p.high = (p.foot - 0.3) / close;
    }
    (kind, p)
}

/// What was found for these parts: too wide a cutter, one less than half of what would do, "not sure", and how many could
/// have got a fair one (a corner sharper than square gets a narrow one or none on purpose).
#[derive(Default)]
struct Tally {
    wide: Vec<String>,
    narrow: Vec<String>,
    unsure: usize,
    fair: usize,
    all: usize,
}

fn tally(some: Range<usize>, lean: [f64; 2]) -> Tally {
    let mut out = Tally::default();
    for mut t in four(some, |x| tally_some(x, lean)) {
        out.wide.append(&mut t.wide);
        out.narrow.append(&mut t.narrow);
        (out.unsure, out.fair, out.all) = (out.unsure + t.unsure, out.fair + t.fair, out.all + t.all);
    }
    println!("{lean:?}: {} of {} too wide, {} not sure, {} of {} much too narrow", out.wide.len(), out.all, out.unsure, out.narrow.len(), out.fair);
    out
}

fn tally_some(some: Range<usize>, lean: [f64; 2]) -> Tally {
    let mut out = Tally::default();
    for k in some {
        let (kind, p) = mixed(k, lean);
        let loops = shape(kind, &p);
        let got = found(kind, &p, if k % 5 == 0 { 0.0 } else { 360.0 * ((k + 1) as f64 * 0.324_718).fract() });
        out.all += 1;
        if got.unfollowed + got.left_out > 0 {
            out.unsure += 1;
            continue;
        }
        let too_much = |cutter: f64| if kind == Kind::Neck { p.blocked(&loops, cutter) } else { p.too_much(&loops, cutter) };
        let what = |x: f64| format!("{k}: {kind:?}, {p:.2?}: {:?} leaves {x:.2}", got.widest);
        if let Some(d) = got.widest
            && too_much(d) > PASS
        {
            out.wide.push(what(too_much(d)));
        }
        if kind == Kind::Neck || p.lean.iter().all(|&x| x >= 0.0) {
            out.fair += 1;
            let best = TRIED.into_iter().filter(|&d| d >= got.narrowest_tried && d <= p.foot && got.widest.unwrap_or(0.0) < d / 2.0).rfind(|&d| too_much(d) <= PASS);
            if best.is_some() {
                out.narrow.push(format!("{}, and {best:?} would do", what(0.0)));
            }
        }
    }
    out
}

#[test]
fn all_shapes_together_get_no_cutter_that_is_too_wide() {
    // The last two are the only ones of 40,000 others that were once too wide, by 0.07 and 0.25 mm.
    for (some, lean) in [(0..3200, [-30.0, 30.0]), (3200..4800, [0.0, 30.0]), (63328..63329, [-4.0, 30.0]), (66460..66461, [-4.0, 30.0])] {
        let t = tally(some, lean);
        assert!(t.wide.is_empty(), "{} too wide:\n{}", t.wide.len(), few(&t.wide));
        assert!(t.unsure * 100 <= 3 * t.all, "{} of {} not sure", t.unsure, t.all);
        assert!(t.narrow.len() * 100 <= 3 * t.fair, "{} of {} much too narrow:\n{}", t.narrow.len(), t.fair, few(&t.narrow));
    }
}

/// Takes minutes: `cargo test judge -- --ignored`.
#[test]
#[ignore]
fn many_more_and_steeper_ones_too() {
    for (some, lean) in [(1500..6000, [-30.0, 30.0]), (0..3000, [0.0, 60.0]), (0..3000, [-10.0, 10.0])] {
        let (wide, narrow, fair) = judged(some, lean);
        println!("{lean:?}: {} too wide, {} of {fair} much too narrow\n{}\n{}", wide.len(), narrow.len(), few(&wide), few(&narrow));
        // Two steep sides make a corner sharper than square: none on purpose.
        assert!(wide.is_empty() && (lean[1] > 30.0 || narrow.len() * 50 <= fair));
    }
}

/// The same for all shapes together.
fn many(all: &[(Range<usize>, [f64; 2])]) {
    for (some, lean) in all {
        let t = tally(some.clone(), *lean);
        println!("{}\n{}", few(&t.wide), few(&t.narrow));
        assert!(t.wide.is_empty() && t.unsure * 100 <= 3 * t.all && t.narrow.len() * 100 <= 3 * t.fair);
    }
}

#[test]
#[ignore]
fn many_more_of_all_shapes_too() {
    many(&[(4800..14800, [-30.0, 30.0]), (4800..14800, [0.0, 30.0]), (0..6000, [-4.0, 12.0])]);
}

#[test]
#[ignore]
fn others_of_all_shapes_too() {
    many(&[(50000..60000, [-30.0, 30.0]), (60000..70000, [-4.0, 30.0])]);
}

#[test]
#[ignore]
fn and_others_again() {
    many(&[(100_000..110_000, [-30.0, 30.0]), (110_000..120_000, [0.0, 30.0])]);
}
