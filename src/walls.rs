//! The walls of a cavity at one depth, followed along the outline, and what a round cutter leaves at them (#12).
//! No host calls.
//!
//! A cutter leaves something in every corner: that alone doesn't tell a corner from a tab it can't get into. So for
//! places all along the walls the biggest circle is found that touches the wall there and no other wall. Where it is
//! smaller than the cutter, the cutter can't touch the wall, and something is left standing there. What is left counts,
//! not the shape of the walls: all of it must lie in one plain corner, between two straight lines and the cutter, with the
//! cutter standing free where it touches both ([`Loop::corner`]). If there is no such standing, the cutter is too wide.
//!
//! One side of a corner may be too short for the cutter to touch it: a low step, or a shallow tab. What is left there is
//! the same for both, so the leftover can't tell a tab too narrow for the cutter from a step. For those the sides are
//! taken to go on as far as the cutter needs, and it must still fit between them ([`Edges::wide_enough`]).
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
/// Points this near the line between their neighbours, mm, are left out.
const STRAIGHT: f64 = 0.002;
/// The most a corner turns, degrees: square, and some room for uneven walls. (Sharper ones leave too much: `cutters`
/// looks at how far the cutter stays from the tip.) And the least: a cutter leaves next to nothing in a flatter one.
const TURN: f64 = 105.0;
const LEAST: f64 = 5.0;
/// How often the cutter is moved off a wall in its way in a corner.
const TRIES: usize = 12;
/// A wall is across a place from a side if it is less than about 70 degrees from square to the way across, and turned
/// more than 100 degrees from that side: the cosines of those. (Turned less, the two make one corner.)
const FACING: f64 = 0.34;
const OPPOSITE: f64 = 0.17;
/// The turn between a side and a wall that the cutter doesn't touch, along which the place's width is measured, degrees:
/// less is the same side, and more is another corner.
const ACROSS: std::ops::RangeInclusive<f64> = 25.0..=93.0;
/// How far a wall goes on past where the cutter touches it at least, over the cutter's radius: else it touches its lip.
const GOES_ON: f64 = 0.15;
/// How far behind a round lip the width is measured at most, mm: the last flat of the round may pass for the side.
const BEHIND: f64 = 0.3;
/// Just beside a lip, mm.
const HAIR: f64 = 0.01;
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
}

/// A straight line along a wall, and the way into the cavity.
#[derive(Clone, Copy)]
struct Line {
    at: Point,
    into: Point,
}

/// A side of a corner, as it would go on past its end.
struct Side {
    /// The lip where it ends, or where the cutter touches it if there is none near.
    at: Point,
    /// How far behind the lip the width is measured; None: no lip.
    behind: Option<f64>,
    /// Whether it is too short for the cutter to touch it.
    short: bool,
    /// The way into the cavity from it, and the way it would go on.
    into: Point,
    away: Point,
    /// The ways straight across the place, along the corner's other walls, and whether the cutter touches that wall.
    over: Vec<(Point, bool)>,
}

/// One closed line of the outline: its places, and how far it turns in all.
struct Loop {
    places: Vec<Place>,
    turn: f64,
    /// Its box, from one corner to the other.
    span: [Point; 2],
    /// Whether the last cutter looked at leaves corners here.
    sides: Cell<bool>,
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

    /// The nearest point of the walls to `c`, if it is less than `r` away.
    fn within(&self, c: Point, r: f64, work: &mut usize) -> Option<Point> {
        let mut best = (r, None);
        self.each(sub(c, [r, r]), along(c, [r, r], 1.0), work, |_, &[a, b]| {
            let (d, v) = (sub(b, a), sub(c, a));
            let q = along(a, d, (dot(v, d) / dot(d, d)).clamp(0.0, 1.0));
            let gap = far(q, c);
            if gap < best.0 {
                best = (gap, Some(q));
            }
        });
        best.1
    }

    /// The first wall on the way from `a` to `b`: how much of the way it is, and the way into the cavity there.
    fn crossed(&self, a: Point, b: Point, work: &mut usize) -> Option<(f64, Point)> {
        let mut first: Option<(f64, Point)> = None;
        self.each(a, b, work, |_, e| {
            if let Some(x) = meet(a, b, *e)
                && first.is_none_or(|f| x < f.0)
            {
                let way = unit(sub(e[1], e[0]));
                first = Some((x, [-way[1], way[0]]));
            }
        });
        first
    }

    /// Whether each place with a short side is as wide as the cutter. Such a side doesn't hold the cutter back, however
    /// narrow the place is, so every side is taken to go on for as long as the cutter's radius.
    fn wide_enough(&self, sides: &[Side], r: f64, work: &mut usize, limit: usize) -> bool {
        // The lips in order along x, to find those near one.
        let mut order: Vec<usize> = (0..sides.len()).collect();
        order.sort_by(|&x, &y| sides[x].at[0].total_cmp(&sides[y].at[0]));
        let reach = 4.0 * r;
        order.iter().enumerate().all(|(n, &k)| {
            let s = &sides[k];
            let Some(behind) = s.behind.filter(|_| *work <= limit) else { return true };
            let near = |x: &&usize| (sides[**x].at[0] - s.at[0]).abs() <= reach;
            let beside: Vec<&Side> = order[..n].iter().rev().take_while(near).chain(order[n + 1..].iter().take_while(near)).map(|&x| &sides[x]).collect();
            *work += 4 * beside.len();
            let opposite = |into: Point| dot(into, s.into) < -OPPOSITE;
            // The cutter touches both sides: then it is known to fit between them.
            if !s.short && !beside.iter().any(|o| o.short && opposite(o.into)) {
                return true;
            }
            s.over.iter().all(|&(over, touched)| {
                // Past a wall that the cutter touches comes the place's other side, or nothing. Past one that it doesn't
                // (a corner's cut off tip) that wall comes too.
                let across = |into: Point| (touched || opposite(into)) && dot(into, over) < -FACING;
                // Behind the lip, and just past it, for the lip on the other side may be as high as this one.
                [-behind, HAIR].iter().all(|&x| {
                    let a = along(along(s.at, s.away, x), over, HAIR);
                    let b = along(a, over, 2.0 * r + FIT / 10.0 - HAIR);
                    !self.crossed(a, b, work).is_some_and(|x| across(x.1)) && !beside.iter().any(|o| across(o.into) && meet(a, b, [o.at, along(o.at, o.away, r)]).is_some())
                })
            })
        })
    }

    /// A number for all that is looked at for circles up to `most` in radius from a wall in this box: what they can touch,
    /// and with corners in it (`sides`) also the sides across a place, as they would go on.
    fn round(&self, [lo, hi]: [Point; 2], most: f64, sides: bool, work: &mut usize) -> u64 {
        let reach = [if sides { 3.0 * most } else { 2.0 * most }; 2];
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
            if !known.0.is_empty() && [false, true].into_iter().any(|x| known.0.contains(&edges.round(span, most, x, work))) {
                continue;
            }
            let (places, turn) = out.walk(l, &edges, step, work, limit);
            out.loops.push(Loop { places, turn, span, sides: Cell::new(true) });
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
                stretch(&mut places, edges, n, (work, limit), |x| {
                    let (s, c) = (bend * x).sin_cos();
                    (b, [c * into[0] - s * into[1], s * into[0] + c * into[1]], turn + bend * x)
                });
            } else {
                // Nothing round touches the tip of an inner one.
                places.push(Place { at: b, into, turn: turn + bend / 2.0, radius: 0.0, wide: f64::INFINITY, flat: bend < FLAT.to_radians() });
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
            known.0.extend(self.loops.iter().map(|l| edges.round(l.span, cutter / 2.0, l.sides.get(), work)));
        }
    }

    /// The second look: whether this cutter leaves nothing at these walls but plain corners. Past the `limit` of the work
    /// a yes counts for nothing.
    pub fn take(&self, cutter: f64, work: &mut usize, limit: usize) -> bool {
        let r = cutter / 2.0 - FIT;
        let Some(edges) = &self.edges else { return true };
        let mut sides = Vec::new();
        2.0 * r <= self.narrow && self.loops.iter().all(|l| l.takes(r, edges, &mut sides, work)) && edges.wide_enough(&sides, r, work, limit)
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
    (Place { at, into, turn, radius, wide, flat: false }, other.map_or(0.0, |v| ahead(v, into)))
}

/// How far `v` goes along the wall, the way it is walked, with the cavity on the left.
fn ahead(v: Point, into: Point) -> f64 {
    dot(v, [into[1], -into[0]])
}

impl Loop {
    /// The place `k`, counted on past the line's end.
    fn place(&self, k: usize) -> Place {
        let n = self.places.len();
        let p = self.places[k % n];
        Place { turn: p.turn + self.turn * (k / n) as f64, ..p }
    }

    /// Whether a cutter with this radius leaves nothing along this line but plain corners. The corners' sides that it
    /// finds on the way go to `sides`.
    fn takes(&self, r: f64, edges: &Edges, sides: &mut Vec<Side>, work: &mut usize) -> bool {
        let n = self.places.len();
        *work += n;
        let touched = |k: usize| self.places[k % n].radius >= r;
        let Some(first) = (0..n).find(|&k| touched(k)) else { return n == 0 };
        let (mut a, before) = (first, sides.len());
        for b in first + 1..=first + n {
            if !touched(b) {
                continue;
            }
            if b > a + 1 && !self.corner(a, b, r, edges, sides, work) {
                return false;
            }
            a = b;
        }
        self.sides.set(sides.len() > before);
        true
    }

    /// Whether what the cutter leaves between two places that it touches is hardly anything, or lies in one plain corner:
    /// the one between two straight lines and the cutter, standing free where it touches both.
    fn corner(&self, from: usize, to: usize, r: f64, edges: &Edges, sides: &mut Vec<Side>, work: &mut usize) -> bool {
        let between: Vec<Place> = (from + 1..to).map(|k| self.place(k)).collect();
        let ends = [self.place(from), self.place(to)];
        *work += 8 * between.len();
        let stand = ends.map(|e| along(e.at, e.into, r));
        let left = |p: &Place| far(p.at, stand[0]).min(far(p.at, stand[1])) - r > if p.flat { ROUND * r.min(1.0) } else { SLIGHT };
        if !between.iter().any(left) {
            return true;
        }
        if between.iter().any(|p| p.wide < 2.0 * r && left(p)) {
            return false;
        }
        // The corner's two lines: the walls where the cutter touches them. Where the wall goes out past one of them, the
        // cutter only touches a lip there: then it is the steepest wall behind the lip, as far out as any of it is up to
        // there. From that wall on to the lip the wall only turns away, or there would be another place in between.
        let past = |l: &Line| between.iter().map(|p| -dot(sub(p.at, l.at), l.into)).fold(0.0, f64::max);
        let mut lines = ends.map(|e| Line { at: e.at, into: e.into });
        let mut lip = None;
        for e in 0..2 {
            if past(&lines[e]) <= FIT {
                continue;
            }
            // The cutter touches no wall of the place at all, only its lips.
            if lip.is_some() {
                return false;
            }
            // How far the wall has turned, seen from the corner.
            let side = if e == 0 { -1.0 } else { 1.0 };
            let turn = |k: usize| side * between[k].turn;
            let steep = (0..between.len()).filter(|&k| between[k].radius > 0.0).max_by(|&x, &y| (turn(x), side * x as f64).partial_cmp(&(turn(y), side * y as f64)).unwrap_or(std::cmp::Ordering::Equal));
            let Some(steep) = steep else { return false };
            let on: Vec<usize> = if e == 0 { (0..=steep).rev().collect() } else { (steep..between.len()).collect() };
            let mut least = f64::INFINITY;
            for &k in &on {
                if turn(k) > least + LEAST.to_radians() {
                    return false;
                }
                least = least.min(turn(k));
            }
            // The next place is on the lip itself, where that wall ends.
            let end = on.get(1).copied().unwrap_or(steep);
            let part = if e == 0 { &between[end..] } else { &between[..=end] };
            let into = between[steep].into;
            let out = part.iter().map(|p| dot(p.at, into)).fold(f64::INFINITY, f64::min);
            lines[e] = Line { at: along(between[end].at, into, out - dot(between[end].at, into)), into };
            lip = Some((e, steep));
        }
        let turn = |a: Point, b: Point| cross(a, b).atan2(dot(a, b)).to_degrees();
        if let Some((e, steep)) = lip {
            // One standing must touch both, the lip and the other side: else something across the place holds it off. And the
            // two may not turn further than one corner, but on a round wall: else a whole wall is left between them.
            let own = lines[e].into;
            let off = |p: &Place| if e == 0 { turn(own, p.into) } else { turn(p.into, own) };
            if off(&ends[1 - e]) > TURN && !ends[1 - e].flat || !self.stands(lines[1 - e], ends[e].at, ends[1 - e], r, edges, work) {
                return false;
            }
            // And is the place as wide as the cutter?
            let inner = if e == 0 { &between[steep + 1..] } else { &between[..steep] };
            let walls = inner.iter().filter(|p| p.radius > 0.0 && ACROSS.contains(&off(p)));
            let mut across: Vec<(Point, bool)> = walls.map(|p| (p.into, false)).collect();
            across.dedup_by(|a, b| dot(a.0, b.0) > 1.0 - 1e-9);
            if (LEAST..=TURN).contains(&off(&ends[1 - e])) {
                across.push((ends[1 - e].into, true));
            }
            // The wall that it does touch must go on from there, or that is a lip as well.
            let other = self.side(lines[1 - e], 1 - e, false, Vec::new(), [from, to][1 - e], r, work);
            let some = !across.is_empty() && !(other.behind.is_some() && far(other.at, ends[1 - e].at) < r * GOES_ON);
            sides.push(self.side(lines[e], e, true, across, from + 1 + steep, r, work));
            return some;
        }
        // Where the cutter touches both lines. On a round wall that is beside the place it was seen to touch: then the wall
        // in its way there is the line.
        for _ in 0..TRIES {
            let [a, b] = lines;
            if !(LEAST..=TURN).contains(&turn(a.into, b.into)) || lines.iter().any(|l| past(l) > FIT) {
                return false;
            }
            let (x, y, det) = (dot(a.at, a.into) + r, dot(b.at, b.into) + r, cross(a.into, b.into));
            let c = [(x * b.into[1] - y * a.into[1]) / det, (y * a.into[0] - x * b.into[0]) / det];
            let Some(q) = edges.within(c, r - 1e-6, work) else {
                for (e, k) in [from, to].into_iter().enumerate() {
                    let touched = Line { at: along(c, lines[e].into, -r), ..lines[e] };
                    sides.push(self.side(touched, e, false, vec![(lines[1 - e].into, true)], k, r, work));
                }
                // And it gets there from where it was seen to stand.
                return edges.crossed(stand[0], c, work).is_none();
            };
            let into = unit(sub(c, q));
            lines[usize::from(dot(b.into, into) > dot(a.into, into))] = Line { at: q, into };
        }
        false
    }

    /// Whether a cutter that touches this line and the lip near `lip` stands free there. `seen`: where it touches the line.
    fn stands(&self, line: Line, mut lip: Point, seen: Place, r: f64, edges: &Edges, work: &mut usize) -> bool {
        let way = [-line.into[1], line.into[0]];
        for _ in 0..TRIES {
            let v = sub(lip, line.at);
            let h = dot(v, line.into) - r;
            if h.abs() > r {
                return false;
            }
            // On the same side of the lip as it was seen.
            let side = if dot(sub(seen.at, lip), way) < 0.0 { -1.0 } else { 1.0 };
            let c = along(along(line.at, line.into, r), way, dot(v, way) + side * (r * r - h * h).sqrt());
            let Some(q) = edges.within(c, r - FIT, work) else { return true };
            // A round lip: it touches another of its flats first.
            if far(q, lip) > r / 2.0 {
                return false;
            }
            lip = q;
        }
        false
    }

    /// A corner's side `e` on this line, which the place `k` is on, with the walls to measure across along (the ways into
    /// the cavity from them). It ends in a lip if the wall turns away within `r`.
    fn side(&self, line: Line, e: usize, short: bool, across: Vec<(Point, bool)>, k: usize, r: f64, work: &mut usize) -> Side {
        let (n, sign) = (self.places.len(), if e == 0 { 1.0 } else { -1.0 });
        let here = self.place(k + n);
        // Away from the corner: how far the wall has turned away, and where.
        let mut lip: Option<(Point, f64)> = None;
        for i in 1..n {
            let p = self.place(if e == 0 { k + n - i } else { k + n + i });
            *work += 1;
            let away = sign * (p.turn - here.turn);
            if lip.is_some_and(|l| l.0 != p.at) || far(p.at, here.at) > r || away < -1e-9 {
                break;
            }
            if away > 1e-9 {
                lip = Some((p.at, away.to_degrees()));
            }
        }
        let away = [-sign * line.into[1], sign * line.into[0]];
        let at = lip.map_or(line.at, |l| l.0);
        // Not further behind it than the side is long. (A round lip turns little at a time.)
        let long = (1..n).map(|i| self.place(if e == 0 { k + n + i } else { k + n - i })).take_while(|p| (p.turn - here.turn).abs() < 1e-9 && far(p.at, at) < 2.0 * BEHIND);
        let long = far(long.last().unwrap_or(here).at, at);
        let behind = lip.map(|l| if l.1 < FLAT / 2.0 { BEHIND } else { SLIGHT });
        Side { at, behind: behind.or(short.then_some(SLIGHT)).map(|x| x.min(long)), short, into: line.into, away, over: across.iter().map(|&(x, touched)| ([sign * x[1], -sign * x[0]], touched)).collect() }
    }
}

fn far(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// How much of the way from `a` to `b` it is to this edge, if it is on the way.
fn meet(a: Point, b: Point, [p, q]: Edge) -> Option<f64> {
    let (d, e, v) = (sub(b, a), sub(q, p), sub(p, a));
    let det = cross(d, e);
    if det == 0.0 {
        return None;
    }
    let (x, y) = (cross(v, e) / det, cross(v, d) / det);
    ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)).then_some(x)
}
