//! The walls of a cavity at one depth, followed along the outline, and what a round cutter leaves at them (#12).
//! No host calls.
//!
//! A cutter leaves something in every corner: that alone doesn't tell a corner from a tab it can't get into. So for
//! places all along the walls the biggest circle is found that touches the wall there and no other wall. Where it is
//! smaller than the cutter, the cutter can't touch the wall. What it leaves on that stretch must be what it leaves in
//! one plain corner, whatever way the walls lean:
//! - the cutter touches both ends of the stretch from one standing (else it can't get through: a neck);
//! - the wall between turns one way only, and by no more than a square corner (else there is a place inside it);
//! - the cutter runs along the wall at one end at least. Where the wall goes on past the cutter at both ends, it is a
//!   tooth or a bump that the cutter passes by;
//! - where it goes on past the cutter at one end, that end is a lip. The cutter may reach over it and leave the corner
//!   behind it (a step), but not where another lip is less than the cutter's width away: that is a place with a mouth
//!   too narrow for the cutter (a tab), even if the cutter dips in as far as its end.
//!
//! The walls are measured from the mesh itself, not on squares, so a tab counts however small it is, down to
//! [`SLIGHT`].

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

pub type Point = [f64; 2];
/// One edge of an outline, with the cavity on its left.
pub type Edge = [Point; 2];

/// How much too wide a cutter may be for a place, on the radius, mm: a round wall's triangles fall a little short of it.
pub const FIT: f64 = 0.01;
/// What sticks out less than this, mm, is taken for the mesh's own unevenness.
pub const SLIGHT: f64 = 0.05;
/// How far a lip stands in from the walls on both its sides at least, mm: half of that, for next to it a step as high
/// as [`SLIGHT`] shows only in part.
const LIP: f64 = SLIGHT / 2.0;
/// Points this near the line between their neighbours, mm, are left out.
const STRAIGHT: f64 = 0.002;
/// The most a corner turns, degrees: square, and some room for uneven walls. (Sharper ones leave too much: `cutters`
/// looks at how far the cutter stays from the tip.)
const TURN: f64 = 105.0;
/// How far a wall is followed past the cutter's width from a lip, and past the place it touches, mm: enough to see
/// that it bends there.
const BEYOND: f64 = 1.0;
/// A circle that touches two walls this far apart round it, degrees, is held between them.
const HELD: f64 = 100.0;
/// A wall that bends less than this at both its ends, degrees, and is hardly longer than the radius of its biggest
/// circle, is one of the flats that the mesh makes of a round wall.
const FLAT: f64 = 60.0;
/// What a cutter may leave at the flats of a round end, mm, and the most over its radius. They lie a little inside the
/// true round, and the first of them holds a cutter that just fits back by some times that. A half round place that is
/// too narrow by x keeps about the root of 2 r x: 0.15 mm is 0.02 mm too narrow for a 2 mm cutter, and less for a wider.
const ROUND: f64 = 0.15;
/// How finely the circle is rolled round an outer corner, degrees.
const ROLL: f64 = 5.0;
/// The most boxes along each side that the edges are sorted into.
const BOXES: usize = 64;

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn along(a: Point, b: Point, x: f64) -> Point {
    [a[0] + b[0] * x, a[1] + b[1] * x]
}
fn unit(a: Point) -> Point {
    let long = a[0].hypot(a[1]);
    [a[0] / long, a[1] / long]
}

/// A place on the wall.
#[derive(Clone, Copy, Debug)]
struct Place {
    at: Point,
    /// The way into the cavity, square to the wall.
    into: Point,
    /// How far the wall has turned since the loop's first edge, radians.
    turn: f64,
    /// The biggest circle that touches the wall here and no other: its radius, or the most that was asked for.
    radius: f64,
    /// How wide it is here, where the walls hold the circle between them.
    wide: f64,
    /// Whether it is on a flat of a round wall ([`FLAT`]), or between two. Those lie a little inside the true round, so
    /// there `wide` counts only if the cutter leaves something. All other places count in [`Walls::narrow`].
    flat: bool,
    /// Whether the cutter rolls round an outer corner here.
    outer: bool,
}

/// One closed line of the outline: its places, and how far it turns in all.
struct Loop {
    places: Vec<Place>,
    turn: f64,
    /// Its box, from one corner to the other.
    span: [Point; 2],
}

/// The walls that a cutter gets along, each with all that stands near it: a hole through the part is the same at every
/// depth, and is followed only once.
#[derive(Default)]
pub struct Known(HashSet<u64>);

pub struct Walls {
    loops: Vec<Loop>,
    edges: Option<Edges>,
    /// The narrowest place that holds a circle between its walls.
    narrow: f64,
    /// Whether all the walls were followed: they close, and the work was enough.
    pub whole: bool,
}

/// What the walls are measured with.
struct Edges {
    edges: Vec<Edge>,
    first: Point,
    size: f64,
    n: [usize; 2],
    boxes: Vec<Vec<u32>>,
    /// The biggest circle asked for.
    most: f64,
    /// The edge that the last circle touched: the next one mostly touches it too.
    last: Cell<usize>,
    /// A number for each edge, the same at every depth where it is the same, and which search met it last.
    marks: Vec<(u64, Cell<u32>)>,
    searches: Cell<u32>,
}

impl Edges {
    fn new(edges: Vec<Edge>, most: f64) -> Self {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in edges.iter().flatten() {
            for i in 0..2 {
                (lo[i], hi[i]) = (lo[i].min(p[i]), hi[i].max(p[i]));
            }
        }
        let side = ((edges.len() as f64).sqrt() * 2.0).clamp(4.0, BOXES as f64);
        let size = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / side).max(1e-3);
        let n = [0, 1].map(|i| ((hi[i] - lo[i]) / size) as usize + 1);
        let marks = edges.iter().map(|e| (mark(e.iter().flatten().map(|x| (x + 0.0).to_bits())), Cell::new(0))).collect();
        let boxes = vec![Vec::new(); n[0] * n[1]];
        let mut out = Edges { edges, first: lo, size, n, boxes, most, last: Cell::new(0), marks, searches: Cell::new(0) };
        for k in 0..out.edges.len() {
            let [a, b] = out.edges[k];
            let [us, vs] = out.span(a, b);
            for v in vs {
                for u in us.clone() {
                    out.boxes[v * n[0] + u].push(k as u32);
                }
            }
        }
        out
    }

    /// The boxes from one corner to the other.
    fn span(&self, a: Point, b: Point) -> [std::ops::RangeInclusive<usize>; 2] {
        [0, 1].map(|i| {
            let at = |x: f64| (((x - self.first[i]) / self.size).max(0.0) as usize).min(self.n[i] - 1);
            at(a[i].min(b[i]))..=at(a[i].max(b[i]))
        })
    }

    /// Every edge in the boxes from one corner to the other, some of them more than once.
    fn each(&self, a: Point, b: Point, work: &mut usize, mut f: impl FnMut(usize, &Edge)) {
        let [us, vs] = self.span(a, b);
        for v in vs {
            for u in us.clone() {
                let some = &self.boxes[v * self.n[0] + u];
                *work += 1 + 4 * some.len();
                some.iter().for_each(|&k| f(k as usize, &self.edges[k as usize]));
            }
        }
    }

    /// The biggest circle that touches the wall at `q`, with the cavity in the way `into`, and where from `q` it
    /// touches another wall (nowhere: it is as big as asked for).
    fn circle(&self, q: Point, into: Point, work: &mut usize) -> (f64, Option<Point>) {
        let mut best = (self.most, None);
        let mut last = self.last.get();
        // What the circle beside it touched first: it makes this one small, and then there is little left to look at.
        touch(q, into, &self.edges[last], &mut best);
        if best.1.is_none() {
            let near = [self.size, self.size];
            self.each(sub(q, near), along(q, near, 1.0), work, |k, e| {
                if touch(q, into, e, &mut best) {
                    last = k;
                }
            });
        }
        let r = best.0;
        let c = along(q, into, r);
        self.each(sub(c, [r, r]), along(c, [r, r], 1.0), work, |k, e| {
            // Only what comes into the circle found so far.
            if (0..2).all(|i| e[0][i].min(e[1][i]) <= c[i] + r && e[0][i].max(e[1][i]) >= c[i] - r) && touch(q, into, e, &mut best) {
                last = k;
            }
        });
        self.last.set(last);
        best
    }

    /// A number for all that circles up to `most` in radius can touch from a wall in this box.
    fn round(&self, [lo, hi]: [Point; 2], most: f64, work: &mut usize) -> u64 {
        let reach = [2.0 * most, 2.0 * most];
        let (lo, hi) = (sub(lo, reach), along(hi, reach, 1.0));
        let search = self.searches.get() + 1;
        self.searches.set(search);
        let mut sum = mark([lo[0], lo[1], hi[0], hi[1]].map(f64::to_bits));
        let [us, vs] = self.span(lo, hi);
        for v in vs {
            for u in us.clone() {
                let some = &self.boxes[v * self.n[0] + u];
                *work += 1 + some.len();
                for &k in some {
                    let (e, (mark, met)) = (&self.edges[k as usize], &self.marks[k as usize]);
                    if met.replace(search) != search && (0..2).all(|i| e[0][i].min(e[1][i]) <= hi[i] && e[0][i].max(e[1][i]) >= lo[i]) {
                        sum = sum.wrapping_add(*mark);
                    }
                }
            }
        }
        sum
    }
}

/// One number for some others, mixed well.
fn mark(some: impl IntoIterator<Item = u64>) -> u64 {
    some.into_iter().fold(0x9E37_79B9_7F4A_7C15, |h: u64, x| {
        let h = (h ^ x).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        let h = (h ^ (h >> 32)).wrapping_mul(0xC4CE_B9FE_1A85_EC53);
        h ^ (h >> 29)
    })
}

/// Makes the circle that touches the wall at `q` (its radius, and where from `q` it touches another wall) small enough
/// to stay off this edge. Whether it had to.
fn touch(q: Point, into: Point, &[a, b]: &Edge, best: &mut (f64, Option<Point>)) -> bool {
    let before = best.0;
    let (va, vb) = (sub(a, q), sub(b, q));
    let (ha, hb) = (dot(va, into), dot(vb, into));
    // This wall itself, or all behind it.
    if ha.max(hb) <= 1e-9 {
        return false;
    }
    for (v, h) in [(va, ha), (vb, hb)] {
        if h > 1e-9 && dot(v, v) < 2.0 * h * best.0 {
            *best = (dot(v, v) / (2.0 * h), Some(v));
        }
    }
    let d = sub(b, a);
    let mut u = unit([-d[1], d[0]]);
    let mut off = dot(va, u);
    if off < 0.0 {
        (u, off) = ([-u[0], -u[1]], -off);
    }
    let slant = 1.0 + dot(into, u);
    if off > 1e-9 && slant > 1e-9 && off / slant < best.0 {
        let t = off / slant;
        let v = [t * (into[0] + u[0]), t * (into[1] + u[1])];
        if (0.0..=dot(d, d)).contains(&dot(sub(v, va), d)) {
            *best = (t, Some(v));
        }
    }
    best.0 < before
}

/// The edges put end to end into closed lines. False: some don't close, and are left out.
fn close(edges: &[Edge]) -> (Vec<Vec<Point>>, bool) {
    // Two triangles that share a side cross the height at the same place, to the last digit.
    let key = |p: Point| p.map(|x| (x + 0.0).to_bits());
    let mut starts: HashMap<[u64; 2], Vec<usize>> = HashMap::new();
    for (k, e) in edges.iter().enumerate() {
        starts.entry(key(e[0])).or_default().push(k);
    }
    let mut used = vec![false; edges.len()];
    let (mut out, mut whole) = (Vec::new(), true);
    for k in 0..edges.len() {
        if used[k] {
            continue;
        }
        let mut points = Vec::new();
        let mut now = k;
        loop {
            used[now] = true;
            points.push(edges[now][0]);
            let end = key(edges[now][1]);
            if end == key(edges[k][0]) {
                out.push(points);
                break;
            }
            match starts.get(&end).and_then(|s| s.iter().find(|&&n| !used[n])) {
                Some(&n) => now = n,
                None => {
                    whole = false;
                    break;
                }
            }
        }
    }
    (out, whole)
}

/// A closed line without the points that lie on it anyway.
fn straightened(points: &[Point]) -> Vec<Point> {
    // Begun at the point furthest from the first one: a real corner.
    let far = |p: &Point| dot(sub(*p, points[0]), sub(*p, points[0]));
    let begin = (0..points.len()).max_by(|&a, &b| far(&points[a]).total_cmp(&far(&points[b]))).unwrap_or(0);
    let mut out = vec![points[begin]];
    let mut passed: Vec<Point> = Vec::new();
    for k in 1..=points.len() {
        let p = points[(begin + k) % points.len()];
        let a = out[out.len() - 1];
        let d = sub(p, a);
        let long = dot(d, d);
        let on = |q: &Point| {
            let v = sub(*q, a);
            let x = if long > 0.0 { (dot(v, d) / long).clamp(0.0, 1.0) } else { 0.0 };
            let off = sub(v, [d[0] * x, d[1] * x]);
            dot(off, off) <= STRAIGHT * STRAIGHT
        };
        // A long run of points on one line is cut up, so that this stays quick.
        if passed.len() > 60 || !passed.iter().all(on) {
            out.push(passed[passed.len() - 1]);
            passed.clear();
        }
        passed.push(p);
    }
    out
}

impl Walls {
    /// The walls of this outline that come into the box from `lo` to `hi`, looked at every `step` mm for circles up
    /// to `most` in radius, but for those that are `known`. No more than `limit` is worked in all.
    pub fn new(edges: &[Edge], [lo, hi]: [Point; 2], step: f64, most: f64, known: &Known, work: &mut usize, limit: usize) -> Walls {
        if *work > limit {
            return Walls { loops: Vec::new(), edges: None, narrow: f64::INFINITY, whole: false };
        }
        let (lines, mut whole) = close(edges);
        *work += edges.len();
        let lines: Vec<Vec<Point>> = lines.iter().map(|l| straightened(l)).filter(|l| l.len() > 2).collect();
        let all: Vec<Edge> = lines.iter().flat_map(|l| (0..l.len()).map(|k| [l[k], l[(k + 1) % l.len()]])).collect();
        let mut out = Walls { loops: Vec::new(), edges: None, narrow: f64::INFINITY, whole };
        if all.is_empty() {
            return out;
        }
        let edges = Edges::new(all, most);
        for l in &lines {
            let span = [0, 1].map(|i| l.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |x, p| (x.0.min(p[i]), x.1.max(p[i]))));
            let inside = (0..2).all(|i| span[i].1 >= lo[i] && span[i].0 <= hi[i]);
            if !inside || span.iter().all(|x| x.1 - x.0 < SLIGHT) {
                continue;
            }
            if *work > limit {
                whole = false;
                break;
            }
            let span = [[span[0].0, span[1].0], [span[0].1, span[1].1]];
            if !known.0.is_empty() && known.0.contains(&edges.round(span, most, work)) {
                continue;
            }
            let (places, turn) = out.walk(l, &edges, step, work, limit);
            out.loops.push(Loop { places, turn, span });
        }
        out.edges = Some(edges);
        out.whole = whole && *work <= limit;
        out
    }

    /// The places along one closed line.
    fn walk(&mut self, l: &[Point], edges: &Edges, step: f64, work: &mut usize, limit: usize) -> (Vec<Place>, f64) {
        let mut places = Vec::new();
        let mut turn = 0.0;
        for k in 0..l.len() {
            let [a, b, c] = [0, 1, 2].map(|i| l[(k + i) % l.len()]);
            let (d, next) = (sub(b, a), sub(c, b));
            let long = d[0].hypot(d[1]);
            let way = unit(d);
            let into = [-way[1], way[0]];
            let n = ((long / step).ceil() as usize).max(2);
            let before = sub(a, l[(k + l.len() - 1) % l.len()]);
            let [bent, bend] = [(before, d), (d, next)].map(|(x, y)| cross(x, y).atan2(dot(x, y)));
            let first = places.len();
            stretch(&mut places, edges, n, (work, limit), |x| (along(a, d, x), into, turn));
            let radius = places[first..].iter().fold(0.0, |x: f64, p| x.max(p.radius));
            let flat = [bent, bend].iter().all(|&x| x > 0.0 && x < FLAT.to_radians()) && long <= 1.3 * radius;
            places[first..].iter_mut().for_each(|p| p.flat = flat);
            if bend < 0.0 {
                // Round an outer corner the circle rolls.
                let n = (-bend.to_degrees() / ROLL).ceil() as usize;
                let after = places.len();
                stretch(&mut places, edges, n, (work, limit), |x| {
                    let (s, c) = (bend * x).sin_cos();
                    (b, [c * into[0] - s * into[1], s * into[0] + c * into[1]], turn + bend * x)
                });
                places[after..].iter_mut().for_each(|p| p.outer = true);
            } else {
                // Nothing round touches the tip of an inner one.
                places.push(Place { at: b, into, turn: turn + bend / 2.0, radius: 0.0, wide: f64::INFINITY, flat: bend < FLAT.to_radians(), outer: false });
            }
            turn += bend;
        }
        for p in places.iter().filter(|p| !p.flat) {
            self.narrow = self.narrow.min(p.wide);
        }
        (places, turn)
    }

    /// Keeps the walls, which this cutter gets along, for the next depths.
    pub fn keep(&self, cutter: f64, known: &mut Known, work: &mut usize) {
        if let Some(edges) = &self.edges {
            known.0.extend(self.loops.iter().map(|l| edges.round(l.span, cutter / 2.0, work)));
        }
    }

    /// Whether a cutter leaves nothing at these walls but round corners.
    pub fn take(&self, cutter: f64) -> bool {
        let r = cutter / 2.0;
        r <= self.narrow / 2.0 + FIT && self.loops.iter().all(|l| l.takes(r))
    }
}

/// `n` places on one straight wall, or round one corner, and between them those where the circle is biggest or
/// smallest: there the other wall it touches changes from behind to ahead, or back.
fn stretch(places: &mut Vec<Place>, edges: &Edges, n: usize, (work, limit): (&mut usize, usize), pose: impl Fn(f64) -> (Point, Point, f64)) {
    let mut last: Option<(f64, f64)> = None;
    for k in 0..n {
        if *work > limit {
            return;
        }
        let x = (k as f64 + 0.5) / n as f64;
        let (here, side) = place(edges, pose(x), work);
        if let Some((x0, s0)) = last.filter(|l| l.1 * side < 0.0) {
            let (mut from, mut to) = (x0, x);
            for _ in 0..12 {
                let mid = (from + to) / 2.0;
                let (at, into, _) = pose(mid);
                let s = edges.circle(at, into, work).1.map_or(0.0, |v| ahead(v, into));
                if s * s0 > 0.0 { from = mid } else { to = mid }
            }
            places.push(place(edges, pose((from + to) / 2.0), work).0);
        }
        places.push(here);
        last = Some((x, side));
    }
}

/// One place on a straight wall or a corner, and how far ahead of it its circle touches another wall.
fn place(edges: &Edges, (at, into, turn): (Point, Point, f64), work: &mut usize) -> (Place, f64) {
    let (radius, other) = edges.circle(at, into, work);
    let held = other.map(|v| v[0].hypot(v[1])).is_some_and(|far| far > SLIGHT && far > 2.0 * radius * (HELD / 2.0).to_radians().sin());
    let wide = if held { 2.0 * radius } else { f64::INFINITY };
    (Place { at, into, turn, radius, wide, flat: false, outer: false }, other.map_or(0.0, |v| ahead(v, into)))
}

/// How far `v` goes along the wall, the way it is walked, with the cavity on the left.
fn ahead(v: Point, into: Point) -> f64 {
    dot(v, [into[1], -into[0]])
}

impl Loop {
    /// The place `k`, counted on past the line's end, or back past its beginning.
    fn place(&self, k: isize) -> Place {
        let n = self.places.len() as isize;
        let p = self.places[k.rem_euclid(n) as usize];
        Place { turn: p.turn + self.turn * k.div_euclid(n) as f64, ..p }
    }

    fn takes(&self, r: f64) -> bool {
        let n = self.places.len();
        let touched = |k: usize| self.places[k % n].radius >= r - FIT;
        let Some(first) = (0..n).find(|&k| touched(k)) else { return n == 0 };
        let mut a = first;
        for b in first + 1..=first + n {
            if !touched(b) {
                continue;
            }
            if b > a + 1 && !self.corner(a as isize, b as isize, r) {
                return false;
            }
            a = b;
        }
        true
    }

    /// Whether the cutter leaves no more than one plain corner between two places that it touches, or hardly anything.
    fn corner(&self, from: isize, to: isize, r: f64) -> bool {
        let all: Vec<Place> = (from..=to).map(|k| self.place(k)).collect();
        let (a, b, between) = (all[0], all[all.len() - 1], &all[1..all.len() - 1]);
        // How far the wall goes out past the line of the wall at either end.
        let past = |e: Place| between.iter().map(|p| -dot(sub(p.at, e.at), e.into)).fold(0.0, f64::max);
        let mut lips = [(a, from), (b, to)].map(|(e, k)| (past(e) > SLIGHT).then_some(k));
        if lips.iter().all(Option::is_some) {
            return false;
        }
        // What is left behind the cutter, standing at one end or the other.
        let stand = |e: Place| along(e.at, e.into, r);
        let off = |p: Point, c: Point| (p[0] - c[0]).hypot(p[1] - c[1]) - r;
        let left = |p: &Place| off(p.at, stand(a)).min(off(p.at, stand(b))) > if p.flat { ROUND * r.min(1.0) } else { SLIGHT };
        if between.iter().any(left) {
            if between.iter().any(|p| p.wide < 2.0 * (r - FIT) && left(p)) {
                return false;
            }
            // The cutter stops touching somewhere between the last place that it touches and the next one.
            let next = |e: Place, p: Place| if p.radius > 0.0 { far(stand(e), stand(p)) } else { far(e.at, p.at) };
            if far(stand(a), stand(b)) > next(a, between[0]) + next(b, between[between.len() - 1]) + SLIGHT {
                return false;
            }
            // It turns the other way only round a lip: before the least turn, and after the most.
            let (mut least, mut most) = (0, all.len() - 1);
            for (k, p) in all.iter().enumerate() {
                if p.turn < all[least].turn - 1e-9 {
                    least = k;
                }
                if p.turn >= all[most].turn - 1e-9 {
                    most = k;
                }
            }
            // How far it turns where something is left: a round wall bends a little more before the cutter touches it.
            let (lo, hi) = between.iter().filter(|p| left(p)).fold((f64::INFINITY, f64::NEG_INFINITY), |x, p| (x.0.min(p.turn), x.1.max(p.turn)));
            if least > most || hi - lo > TURN.to_radians() {
                return false;
            }
            let at: Vec<Point> = all.iter().map(|p| p.at).collect();
            let uneven = |some: &[Point], way: f64| hull(some, way).iter().any(|x| x.1 > SLIGHT);
            if uneven(&at[least..=most], 1.0) || uneven(&at[..=least], -1.0) || uneven(&at[most..], -1.0) {
                return false;
            }
            // The lip itself can lie beside the place that the cutter touches, and be low: seen from a little along the
            // cutter's own line there, it stands in.
            let on = |e: Place, by: f64| along(e.at, [e.into[1], -e.into[0]], by);
            let longer = [&[on(a, -BEYOND)], &at[..], &[on(b, BEYOND)]].concat();
            let mut seen = [lips[0].is_some() && a.outer, lips[1].is_some() && b.outer];
            for (k, deep) in hull(&longer, 1.0) {
                let k = k - 1;
                if k >= all.len() {
                    continue;
                }
                let end = usize::from(k >= most);
                if deep > LIP && all[k].outer && (k <= least || k >= most) && !seen[end] {
                    (lips[end], seen[end]) = (Some(from + k as isize), true);
                }
            }
        }
        !(lips[0].is_some_and(|k| self.mouth(k, 1, r)) || lips[1].is_some_and(|k| self.mouth(k, -1, r)))
    }

    /// Whether there is another lip less than the cutter's width from the one at the place `from`, along the wall
    /// that goes on behind it (`way`: 1 onward, -1 back).
    fn mouth(&self, from: isize, way: isize, r: f64) -> bool {
        let lip = self.place(from).at;
        let wide = 2.0 * (r - FIT);
        let mut wall = vec![lip];
        let mut most = 0.0;
        for k in 1..=self.places.len() as isize {
            let p = self.place(from + way * k).at;
            wall.push(p);
            let long = far(p, lip);
            if long < wide && long < most - 1e-5 {
                // The wall comes nearer again: it passes the lip on the other side.
                return true;
            }
            most = f64::max(most, long);
            if long > wide + BEYOND {
                break;
            }
        }
        let side = way as f64;
        hull(&wall, side).into_iter().any(|(k, deep)| {
            let d = sub(wall[k], lip);
            let long = d[0].hypot(d[1]);
            // Behind the line from lip to lip there is some of the cavity.
            deep > LIP && self.place(from + way * k as isize).outer && long < wide && long > 0.0 && wall[1..k].iter().any(|&p| side * cross(d, sub(p, lip)) / long < -SLIGHT)
        })
    }
}

fn far(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The points of a wall that stand in from the shortest band round its outside, and how far. `way`: 1 where the wall
/// is followed with the cavity on its left, -1 where on its right.
fn hull(wall: &[Point], way: f64) -> Vec<(usize, f64)> {
    let mut band: Vec<usize> = Vec::new();
    for (k, &p) in wall.iter().enumerate() {
        while let [.., a, b] = band[..]
            && way * cross(sub(wall[b], wall[a]), sub(p, wall[b])) <= 0.0
        {
            band.pop();
        }
        band.push(k);
    }
    let mut out = Vec::new();
    for w in band.windows(2) {
        let (a, d) = (wall[w[0]], sub(wall[w[1]], wall[w[0]]));
        let long = dot(d, d);
        for (k, &p) in wall.iter().enumerate().take(w[1]).skip(w[0] + 1) {
            let x = if long > 0.0 { (dot(sub(p, a), d) / long).clamp(0.0, 1.0) } else { 0.0 };
            out.push((k, far(p, along(a, d, x))));
        }
    }
    out
}
