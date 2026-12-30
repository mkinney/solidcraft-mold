//! The walls of a cavity at one depth, followed along the outline, and what a round cutter leaves at them (#12).
//! No host calls.
//!
//! A cutter leaves something in every corner: that alone doesn't tell a corner from a tab it can't get into. So for
//! places all along the walls the biggest circle is found that touches the wall there and no other wall. Where it is
//! smaller than the cutter, the cutter can't touch the wall, and that stretch of wall must be a real corner:
//! - no two walls face each other across less than the cutter, however short they are (a tab, a neck);
//! - the wall turns by no more than a square corner on the stretch (the round end of a slot turns by half a circle);
//! - the stretch begins or ends on a wall that the cutter runs along. Where it goes out past both, it is a tooth or a
//!   bump that the cutter passes by.
//!
//! The walls are measured from the mesh itself, not on squares, so a tab counts however small it is, down to
//! [`SLIGHT`].

use std::collections::HashMap;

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
/// looks at how far the cutter stays from the tip.)
const TURN: f64 = 100.0;
/// Walls within this of parallel, degrees, face each other.
const FACING: f64 = 10.0;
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
    /// How wide it is here, where two walls face each other or hold the circle between them.
    wide: f64,
    /// Whether it is on a flat of a round wall ([`FLAT`]), or between two. Those lie a little inside the true round, so
    /// there `wide` counts only if the cutter leaves something. All other places count in [`Walls::narrow`].
    flat: bool,
}

/// One closed line of the outline: its places, and how far it turns in all.
struct Loop {
    places: Vec<Place>,
    turn: f64,
}

pub struct Walls {
    loops: Vec<Loop>,
    /// The least way across between two walls that face each other.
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
        let mut out = Edges { edges, first: lo, size, n, boxes: vec![Vec::new(); n[0] * n[1]], most };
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
    fn each(&self, a: Point, b: Point, work: &mut usize, mut f: impl FnMut(&Edge)) {
        let [us, vs] = self.span(a, b);
        for v in vs {
            for u in us.clone() {
                let some = &self.boxes[v * self.n[0] + u];
                *work += 1 + 4 * some.len();
                some.iter().for_each(|&k| f(&self.edges[k as usize]));
            }
        }
    }

    /// The biggest circle that touches the wall at `q`, with the cavity in the way `into`, and where from `q` it
    /// touches another wall (nowhere: it is as big as asked for).
    fn circle(&self, q: Point, into: Point, work: &mut usize) -> (f64, Option<Point>) {
        let mut best = (self.most, None);
        // What is near first: it makes the circle small, and then there is little left to look at.
        let near = [self.size, self.size];
        self.each(sub(q, near), along(q, near, 1.0), work, |e| touch(q, into, e, &mut best));
        let r = best.0;
        let c = along(q, into, r);
        self.each(sub(c, [r, r]), along(c, [r, r], 1.0), work, |e| {
            // Only what comes into the circle found so far.
            if (0..2).all(|i| e[0][i].min(e[1][i]) <= c[i] + r && e[0][i].max(e[1][i]) >= c[i] - r) {
                touch(q, into, e, &mut best);
            }
        });
        best
    }

    /// How far it is straight across from `q` to a wall that faces it. None: the first wall there lies aslant, or it
    /// is further than asked for.
    fn across(&self, q: Point, into: Point, work: &mut usize) -> Option<f64> {
        let far = 2.0 * self.most;
        let mut best: (f64, Option<Point>) = (far, None);
        let mut from = 0.0;
        while from < best.0 {
            let to = from + self.size;
            self.each(along(q, into, from), along(q, into, to), work, |&[a, b]| {
                let (v, d) = (sub(a, q), sub(b, a));
                let det = cross(into, d);
                if det.abs() < 1e-12 {
                    return;
                }
                let (s, x) = (cross(v, d) / det, cross(v, into) / det);
                if s > 1e-7 && s < best.0 && (-1e-9..=1.0 + 1e-9).contains(&x) {
                    best = (s, Some(unit([-d[1], d[0]])));
                }
            });
            from = to;
        }
        best.1.filter(|&w| dot(w, into) <= -FACING.to_radians().cos()).map(|_| best.0)
    }
}

/// Makes the circle that touches the wall at `q` (its radius, and where from `q` it touches another wall) small enough
/// to stay off this edge.
fn touch(q: Point, into: Point, &[a, b]: &Edge, best: &mut (f64, Option<Point>)) {
    let (va, vb) = (sub(a, q), sub(b, q));
    let (ha, hb) = (dot(va, into), dot(vb, into));
    // This wall itself, or all behind it.
    if ha.max(hb) <= 1e-9 {
        return;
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
    /// to `most` in radius. No more than `limit` is worked in all.
    pub fn new(edges: &[Edge], [lo, hi]: [Point; 2], step: f64, most: f64, work: &mut usize, limit: usize) -> Walls {
        let (lines, mut whole) = close(edges);
        *work += edges.len();
        let lines: Vec<Vec<Point>> = lines.iter().map(|l| straightened(l)).filter(|l| l.len() > 2).collect();
        let all: Vec<Edge> = lines.iter().flat_map(|l| (0..l.len()).map(|k| [l[k], l[(k + 1) % l.len()]])).collect();
        let mut out = Walls { loops: Vec::new(), narrow: f64::INFINITY, whole };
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
            let (places, turn) = out.walk(l, &edges, step, work, limit);
            out.loops.push(Loop { places, turn });
        }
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
            stretch(&mut places, edges, n, (work, limit), true, |x| (along(a, d, x), into, turn));
            let radius = places[first..].iter().fold(0.0, |x: f64, p| x.max(p.radius));
            let flat = [bent, bend].iter().all(|&x| x > 0.0 && x < FLAT.to_radians()) && long <= 1.3 * radius;
            places[first..].iter_mut().for_each(|p| p.flat = flat);
            if bend < 0.0 {
                // Round an outer corner the circle rolls.
                let n = (-bend.to_degrees() / ROLL).ceil() as usize;
                stretch(&mut places, edges, n, (work, limit), false, |x| {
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

    /// Whether a cutter leaves nothing at these walls but round corners.
    pub fn take(&self, cutter: f64) -> bool {
        let r = cutter / 2.0;
        r <= self.narrow / 2.0 + FIT && self.loops.iter().all(|l| l.takes(r))
    }
}

/// `n` places on one straight wall, or round one corner, and between them those where the circle is biggest or
/// smallest: there the other wall it touches changes from behind to ahead, or back.
fn stretch(places: &mut Vec<Place>, edges: &Edges, n: usize, (work, limit): (&mut usize, usize), straight: bool, pose: impl Fn(f64) -> (Point, Point, f64)) {
    let mut last: Option<(f64, f64)> = None;
    for k in 0..n {
        if *work > limit {
            return;
        }
        let x = (k as f64 + 0.5) / n as f64;
        let (here, side) = place(edges, pose(x), straight, work);
        if let Some((x0, s0)) = last.filter(|l| l.1 * side < 0.0) {
            let (mut from, mut to) = (x0, x);
            for _ in 0..12 {
                let mid = (from + to) / 2.0;
                let (at, into, _) = pose(mid);
                let s = edges.circle(at, into, work).1.map_or(0.0, |v| ahead(v, into));
                if s * s0 > 0.0 { from = mid } else { to = mid }
            }
            places.push(place(edges, pose((from + to) / 2.0), straight, work).0);
        }
        places.push(here);
        last = Some((x, side));
    }
}

/// One place on a straight wall or a corner, and how far ahead of it its circle touches another wall.
fn place(edges: &Edges, (at, into, turn): (Point, Point, f64), straight: bool, work: &mut usize) -> (Place, f64) {
    let (radius, other) = edges.circle(at, into, work);
    let held = other.map(|v| v[0].hypot(v[1])).is_some_and(|far| far > SLIGHT && far > 2.0 * radius * (TURN / 2.0).to_radians().sin());
    let across = if straight { edges.across(at, into, work) } else { None };
    let wide = across.unwrap_or(f64::INFINITY).min(if held { 2.0 * radius } else { f64::INFINITY });
    (Place { at, into, turn, radius, wide, flat: false }, other.map_or(0.0, |v| ahead(v, into)))
}

/// How far `v` goes along the wall, the way it is walked, with the cavity on the left.
fn ahead(v: Point, into: Point) -> f64 {
    dot(v, [into[1], -into[0]])
}

impl Loop {
    fn takes(&self, r: f64) -> bool {
        let n = self.places.len();
        let touched = |k: usize| self.places[k % n].radius >= r - FIT;
        let Some(first) = (0..n).find(|&k| touched(k)) else { return n == 0 };
        let place = |k: usize| Place { turn: self.places[k % n].turn + if k >= n { self.turn } else { 0.0 }, ..self.places[k % n] };
        let mut a = first;
        for b in first + 1..=first + n {
            if !touched(b) {
                continue;
            }
            if b > a + 1 && !corner(place(a), place(b), &(a + 1..b).map(place).collect::<Vec<_>>(), r) {
                return false;
            }
            a = b;
        }
        true
    }
}

/// Whether the stretch of wall between two places that the cutter touches is a corner, or hardly there.
fn corner(a: Place, b: Place, between: &[Place], r: f64) -> bool {
    // How far the wall goes out past the line of the wall at either end.
    let past = |e: Place| between.iter().map(|p| -dot(sub(p.at, e.at), e.into)).fold(0.0, f64::max);
    if past(a).min(past(b)) > SLIGHT {
        return false;
    }
    // What is left behind the cutter, standing at one end or the other.
    let [ca, cb] = [a, b].map(|e| along(e.at, e.into, r));
    let off = |p: Point, c: Point| (p[0] - c[0]).hypot(p[1] - c[1]) - r;
    let left = |p: &Place| off(p.at, ca).min(off(p.at, cb)) > if p.flat { ROUND * r.min(1.0) } else { SLIGHT };
    if between.iter().any(|p| p.wide < 2.0 * (r - FIT) && left(p)) {
        return false;
    }
    let (lo, hi) = between.iter().chain([&a, &b]).fold((f64::INFINITY, f64::NEG_INFINITY), |x, p| (x.0.min(p.turn), x.1.max(p.turn)));
    hi - lo <= TURN.to_radians() || !between.iter().any(left)
}
