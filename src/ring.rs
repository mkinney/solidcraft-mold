//! Port ring candidates for a floor-capped exposed pour side.
//!
//! When a floor caps the side the pour comes from, the part's face is exposed there and the
//! silicone touches that side only in a ring beside the part. These helpers find candidate points
//! on that ring from the part mesh and the survey grid, and score/choose them deterministically.
//! They also tell which separate piece of silicone a point is in, where the part cuts the layer apart.
//! Pure Rust, no host calls: tested natively.

use crate::mesh::{Columns, Mesh, cross, dot};
use crate::plan::{Bounds, Grid};
use crate::survey::Survey;
use std::collections::HashMap;
use std::f64::consts::FRAC_1_SQRT_2;

/// The most points one `inspect.classify_points` call is given (the host allows 256).
pub const MAX_PROBES: usize = 250;
/// The most surviving ring points whose hole bottom discs are sampled for open share.
pub const MAX_SCORED: usize = 8;
/// The most ring points scored in the second look, when none of the first passes.
pub const MAX_RESCORED: usize = 10;
/// How many of those are the ones most open into silicone in all, whichever piece it is.
const MOST_OPEN: usize = 2;
/// The least share of a hole's bottom disc that must be open into silicone, in percent.
pub const MIN_OPEN_PERCENT: usize = 25;
/// How close to the exposed plane a column top must be to count as the exposed face.
pub const CROSSING_TOL: f64 = 0.05;
/// Ring points closer than this are duplicates, mm.
pub const DEDUPE_MM: f64 = 0.25;
/// Outward offsets from the silhouette crossing, as fractions of the silicone layer.
pub const RING_OFFSETS: [f64; 3] = [0.35, 0.5, 0.65];
/// Radial fallback offsets round the highest survey column, as fractions of the layer.
pub const RADIAL_OFFSETS: [f64; 2] = [0.35, 0.7];
/// One centre, eight inner-ring and sixteen outer-ring samples per hole bottom disc.
pub const DISC_SAMPLES: usize = 25;
const CROSSING_STEPS: usize = 12;
const INNER_RADIUS: f64 = 0.5;
const OUTER_RADIUS: f64 = 0.9;
const C22: f64 = 0.923_879_532_511_286_7;
const S22: f64 = 0.382_683_432_365_089_8;
const DIRECTIONS: [(f64, f64); 8] = [
    (1.0, 0.0),
    (FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (0.0, 1.0),
    (-FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (-1.0, 0.0),
    (-FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
    (0.0, -1.0),
    (FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
];
const DIRECTIONS_16: [(f64, f64); 16] = [
    (1.0, 0.0),
    (C22, S22),
    (FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (S22, C22),
    (0.0, 1.0),
    (-S22, C22),
    (-FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (-C22, S22),
    (-1.0, 0.0),
    (-C22, -S22),
    (-FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
    (-S22, -C22),
    (0.0, -1.0),
    (S22, -C22),
    (FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
    (C22, -S22),
];

fn dist2(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)
}

/// Distance-to-middle comparison key, rounded to 1e-6 mm squared so mirror-symmetric points
/// whose coordinates differ by rounding noise tie and fall through to the lexicographic rule.
fn dist_key(a: (f64, f64), middle: (f64, f64)) -> f64 {
    (dist2(a, middle) * 1_000_000.0).round()
}

/// Candidate points round the part's silhouette at the exposed face, in the pour direction's
/// (u, v) coordinates. `sv` and `tops` are the survey of the part in those coordinates (the
/// `POUR_GRID` grid); `columns` is the same mesh's column finder, built once; `exposed_w` is the
/// part's pour-side plane (max w); `layer` is the silicone thickness.
///
/// Top-face columns are those whose top reaches `exposed_w - CROSSING_TOL`. Each boundary between
/// one of them and a neighbour that is missing, outside the grid, or lower is binary-searched with
/// `columns.runs` for the silhouette crossing, and candidates are placed outward from it at
/// [`RING_OFFSETS`] times the layer. When no grid column reaches the exposed plane (a pointed or
/// rounded top), candidates fall back to a small radial ring round the highest column. The result
/// is deduplicated and ordered deterministically: nearest the part's middle, then by u, then v.
pub fn ring_candidates(sv: &Survey, tops: &[Option<f64>], columns: &Columns, exposed_w: f64, layer: f64) -> Vec<(f64, f64)> {
    let grid: &Grid = &sv.grid;
    let n = grid.n;
    let bounds = grid.bounds;
    let thresh = exposed_w - CROSSING_TOL;
    let is_top = |u: f64, v: f64| columns.runs(u, v).last().is_some_and(|r| r.1 >= thresh);
    let du = bounds.size(0) / n as f64;
    let dv = bounds.size(1) / n as f64;
    let mut raw = Vec::new();
    let mut any_top = false;
    let mut highest: Option<(usize, f64)> = None;
    for c in 0..grid.columns() {
        let Some(top) = tops.get(c).copied().flatten() else { continue };
        if highest.is_none_or(|(_, t)| top > t) {
            highest = Some((c, top));
        }
        if top < thresh {
            continue;
        }
        any_top = true;
        let (i, j) = (c / n, c % n);
        let (u0, v0) = grid.column(c);
        for (di, dj) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
            let ni = i as i64 + di;
            let nj = j as i64 + dj;
            let (u1, v1) = if ni >= 0 && nj >= 0 && ni < n as i64 && nj < n as i64 {
                let nc = ni as usize * n + nj as usize;
                if tops.get(nc).copied().flatten().is_some_and(|t| t >= thresh) {
                    continue;
                }
                grid.column(nc)
            } else {
                // One cell beyond the edge column centre, outside the part's box.
                (u0 + di as f64 * du, v0 + dj as f64 * dv)
            };
            if is_top(u1, v1) {
                continue;
            }
            // Binary search the silhouette crossing from the top-face centre to the outside point.
            let (mut lo, mut hi) = (0.0f64, 1.0f64);
            for _ in 0..CROSSING_STEPS {
                let mid = 0.5 * (lo + hi);
                if is_top(u0 + (u1 - u0) * mid, v0 + (v1 - v0) * mid) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let t = 0.5 * (lo + hi);
            let (cu, cv) = (u0 + (u1 - u0) * t, v0 + (v1 - v0) * t);
            let len = ((u1 - u0).powi(2) + (v1 - v0).powi(2)).sqrt();
            let (ou, ov) = ((u1 - u0) / len, (v1 - v0) / len);
            for frac in RING_OFFSETS {
                raw.push((cu + ou * frac * layer, cv + ov * frac * layer));
            }
        }
    }
    if !any_top && let Some((c, _)) = highest {
        let (u, v) = grid.column(c);
        for (dx, dy) in DIRECTIONS {
            for frac in RADIAL_OFFSETS {
                raw.push((u + dx * frac * layer, v + dy * frac * layer));
            }
        }
    }
    order_dedupe(raw, (bounds.mid(0), bounds.mid(1)))
}

/// Sorts candidates nearest the part's middle first (then u, then v) and drops any within
/// [`DEDUPE_MM`] of an earlier one, so the result is deterministic.
pub fn order_dedupe(mut points: Vec<(f64, f64)>, middle: (f64, f64)) -> Vec<(f64, f64)> {
    points.sort_by(|a, b| {
        dist_key(*a, middle)
            .total_cmp(&dist_key(*b, middle))
            .then(a.0.total_cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
    });
    let r2 = DEDUPE_MM * DEDUPE_MM;
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(points.len());
    for p in points {
        if out.iter().all(|q| dist2(p, *q) >= r2) {
            out.push(p);
        }
    }
    out
}

/// Whether a hole of `radius` at `at` stays inside the block's (u, v) footprint.
pub fn inside_block(at: (f64, f64), radius: f64, block: &Bounds) -> bool {
    at.0 - radius >= block.min[0] && at.0 + radius <= block.max[0] && at.1 - radius >= block.min[1] && at.1 + radius <= block.max[1]
}

/// Filters ordered candidates and keeps at most [`MAX_PROBES`] for one batched probe call.
pub fn take_probes(candidates: &[(f64, f64)], keep: impl Fn((f64, f64)) -> bool) -> Vec<(f64, f64)> {
    candidates.iter().copied().filter(|&p| keep(p)).take(MAX_PROBES).collect()
}

/// Where the silicone should be at one height beside the part, worked out from the part alone: off it
/// and within the layer of what the layer is grown from: the part, its supported faces moved where the
/// silicone over them is thicker or thinner. That is read once, on a lattice of columns, so that asking
/// about many holes stays cheap on a part of thousands of triangles.
pub struct LayerMap<'a> {
    columns: &'a Columns<'a>,
    w: f64,
    layer: f64,
    from: (f64, f64),
    step: (f64, f64),
    n: (usize, usize),
    /// How far below or above `w` what the layer is grown from is in each column, u by u; infinite
    /// where it is not.
    off: Vec<f64>,
}

impl<'a> LayerMap<'a> {
    /// The map at the height `w` beside the part's `columns`, for a layer grown from `grown_from` (the
    /// part's own columns, or those of the part with faces moved) with the given (u, v) `bounds`. The
    /// lattice runs from edge to edge of it, a hair inside, and is a twelfth of the layer or finer
    /// unless it is more than 240 of those across.
    pub fn new(columns: &'a Columns<'a>, grown_from: &Columns, bounds: &Bounds, w: f64, layer: f64) -> Self {
        const HAIR: f64 = 1e-4;
        const MOST: f64 = 240.0;
        let count = |k: usize| (bounds.size(k) * 12.0 / layer).ceil().clamp(1.0, MOST) as usize;
        let n = (count(0) + 1, count(1) + 1);
        let step = |k: usize, n: usize| (bounds.size(k) - 2.0 * HAIR).max(HAIR) / (n - 1) as f64;
        let from = (bounds.min[0] + HAIR, bounds.min[1] + HAIR);
        let step = (step(0, n.0), step(1, n.1));
        let mut off = Vec::with_capacity(n.0 * n.1);
        for i in 0..n.0 {
            for j in 0..n.1 {
                let runs = grown_from.runs(from.0 + i as f64 * step.0, from.1 + j as f64 * step.1);
                off.push(runs.iter().map(|&(lo, hi)| (lo - w).max(w - hi).max(0.0)).fold(f64::INFINITY, f64::min));
            }
        }
        LayerMap { columns, w, layer, from, step, n, off }
    }

    /// Whether the silicone should be at (u, v).
    pub fn open(&self, (u, v): (f64, f64)) -> bool {
        let range = |x: f64, from: f64, step: f64, n: usize| {
            let at = |x: f64| ((x - from) / step).clamp(0.0, n as f64) as usize;
            at(x - self.layer)..(at(x + self.layer) + 1).min(n)
        };
        let near = range(u, self.from.0, self.step.0, self.n.0).any(|i| {
            let du = self.from.0 + i as f64 * self.step.0 - u;
            range(v, self.from.1, self.step.1, self.n.1).any(|j| {
                let dv = self.from.1 + j as f64 * self.step.1 - v;
                let off = self.off[i * self.n.1 + j];
                du * du + dv * dv + off * off <= self.layer * self.layer
            })
        });
        near && !self.columns.runs(u, v).iter().any(|&(lo, hi)| lo <= self.w && self.w <= hi)
    }

    /// How many of a hole's bottom-disc `samples` round `at` should open into the silicone that
    /// `counts`.
    pub fn open_count(&self, at: (f64, f64), samples: &[(f64, f64)], counts: impl Fn((f64, f64)) -> bool) -> usize {
        samples.iter().map(|s| (at.0 + s.0, at.1 + s.1)).filter(|&p| self.open(p) && counts(p)).count()
    }
}

/// The offsets (relative to the hole centre) of a bottom-disc sample: the centre, eight points at
/// half the radius and sixteen at 0.9 of it, all within `radius`.
pub fn disc_samples(radius: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(DISC_SAMPLES);
    out.push((0.0, 0.0));
    for (dx, dy) in DIRECTIONS {
        out.push((dx * radius * INNER_RADIUS, dy * radius * INNER_RADIUS));
    }
    for (dx, dy) in DIRECTIONS_16 {
        out.push((dx * radius * OUTER_RADIUS, dy * radius * OUTER_RADIUS));
    }
    out
}

/// Whether an integer open count reaches the minimum share of `total` samples.
pub fn open_enough(count: usize, total: usize) -> bool {
    total > 0 && count * 100 >= MIN_OPEN_PERCENT * total
}

/// How many of a hole's [`disc_samples`] open into silicone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Opening {
    /// Into the piece the hole is meant for; all of it when the silicone is in one piece.
    pub wanted: usize,
    /// Into silicone at all.
    pub all: usize,
}

impl Opening {
    /// Enough of the hole opens into the piece it is meant for ([`open_enough`]).
    pub fn is_wanted(self) -> bool {
        open_enough(self.wanted, DISC_SAMPLES)
    }

    /// Enough of the hole opens into silicone, whichever piece it is.
    pub fn is_enough(self) -> bool {
        open_enough(self.all, DISC_SAMPLES)
    }

    /// The piece an automatic pour hole counts as opening into, and so where its vents go: the one it
    /// is meant for (`main`) when enough of the hole, or at least half of what is open, opens there;
    /// else the one `under` its middle.
    pub fn piece(self, main: Option<usize>, under: Option<usize>) -> Option<usize> {
        main.filter(|_| self.is_wanted() || 2 * self.wanted >= self.all).or(under)
    }

    /// The order places are preferred in, the best highest: enough into the piece the hole is meant
    /// for, then enough into silicone in all, each by how much opens into that piece; last the rest,
    /// by how much is open at all.
    fn rank(self) -> (u8, usize, usize) {
        if self.is_wanted() {
            (2, self.wanted, 0)
        } else if self.is_enough() {
            (1, self.wanted, self.all)
        } else {
            (0, self.all, self.wanted)
        }
    }
}

/// Picks the best scored candidate: the highest score, then nearest the part's middle, then
/// lexicographically by (u, v).
pub fn pick_best<K: Ord + Copy>(scored: &[((f64, f64), K)], middle: (f64, f64)) -> Option<((f64, f64), K)> {
    scored.iter().copied().min_by(|a, b| {
        b.1.cmp(&a.1)
            .then(dist_key(a.0, middle).total_cmp(&dist_key(b.0, middle)))
            .then(a.0.0.total_cmp(&b.0.0))
            .then(a.0.1.total_cmp(&b.0.1))
    })
}

/// The best `most` of the scored `points` by `rank`: the highest first, and among equals the order
/// they came in.
pub fn ranked<S: Copy, K: Ord>(points: &[((f64, f64), S)], rank: impl Fn(S) -> K, most: usize) -> Vec<(f64, f64)> {
    let mut by: Vec<&((f64, f64), S)> = points.iter().collect();
    by.sort_by_key(|&&(_, score)| std::cmp::Reverse(rank(score)));
    by.into_iter().take(most).map(|&(p, _)| p).collect()
}

/// Where a capped side's pour hole is looked for.
pub struct PourSearch<'a> {
    /// The ring points asked about first, nearest the part's middle first.
    pub first: &'a [(f64, f64)],
    /// Every ring point the hole fits at: where the second look goes.
    pub fits: &'a [(f64, f64)],
    pub radius: f64,
    pub middle: (f64, f64),
}

/// Looks for the pour hole and gives the best point found with how it opens, which may be too little
/// ([`Opening::is_enough`]); `None` when no point tried is open at all.
///
/// The first points are probed and the [`MAX_SCORED`] nearest the middle that are open are scored.
/// When none of those `allowed` opens enough into the piece it is meant for, the [`MAX_RESCORED`]
/// other points that should be the best by `estimate` are scored too, the last of them those that
/// should be the most open in all, so that a hole with room somewhere is found. `open` asks the host which of
/// up to 250 points are in the silicone, and `wanted` says which are in that piece: `open` is called
/// twice or three times when a point passes.
pub fn find_pour<E>(
    search: &PourSearch,
    allowed: impl Fn((f64, f64)) -> bool,
    estimate: impl Fn((f64, f64)) -> Opening,
    open: impl Fn(&[(f64, f64)]) -> Result<Vec<bool>, E>,
    wanted: impl Fn((f64, f64)) -> bool,
) -> Result<Option<((f64, f64), Opening)>, E> {
    let samples = disc_samples(search.radius);
    // The points open at their centre (the first sample), each with its open samples.
    let score = |points: &[(f64, f64)]| -> Result<Vec<((f64, f64), Opening)>, E> {
        let probes: Vec<(f64, f64)> = points.iter().flat_map(|p| samples.iter().map(move |s| (p.0 + s.0, p.1 + s.1))).collect();
        let inside = open(&probes)?;
        let scored = points.iter().zip(probes.chunks(samples.len()).zip(inside.chunks(samples.len())));
        Ok(scored
            .filter(|(_, (_, inside))| inside[0])
            .map(|(&p, (disc, inside))| {
                let open: Vec<(f64, f64)> = disc.iter().zip(inside).filter_map(|(&q, &x)| x.then_some(q)).collect();
                (p, Opening { wanted: open.iter().filter(|&&q| wanted(q)).count(), all: open.len() })
            })
            .collect())
    };
    let best_of = |scored: &[((f64, f64), Opening)]| {
        let by: Vec<_> = scored.iter().map(|&(p, open)| (p, (open.rank(), open))).collect();
        pick_best(&by, search.middle).map(|(p, (_, open))| (p, open))
    };
    let probes = take_probes(search.first, |_| true);
    let inside = open(&probes)?;
    let (survivors, mut tried): (Vec<_>, Vec<_>) = probes.into_iter().zip(inside).partition(|&(_, ok)| ok);
    let near: Vec<(f64, f64)> = survivors.into_iter().take(MAX_SCORED).map(|(p, _)| p).collect();
    let mut best = None;
    if !near.is_empty() {
        let mut scored = score(&near)?;
        scored.retain(|&(p, _)| allowed(p));
        best = best_of(&scored);
        if best.is_some_and(|(_, open)| open.is_wanted()) {
            return Ok(best);
        }
    }
    tried.extend(near.into_iter().map(|p| (p, true)));
    let rest: Vec<(f64, f64)> = search.fits.iter().copied().filter(|&p| allowed(p) && !tried.iter().any(|t| t.0 == p)).collect();
    let rest: Vec<((f64, f64), Opening)> = rest.into_iter().map(|p| (p, estimate(p))).collect();
    let mut again = ranked(&rest, Opening::rank, MAX_RESCORED - MOST_OPEN);
    let left: Vec<((f64, f64), Opening)> = rest.into_iter().filter(|(p, _)| !again.contains(p)).collect();
    again.extend(ranked(&left, |open| open.all, MOST_OPEN));
    if !again.is_empty() {
        let mut scored = score(&again)?;
        scored.extend(best);
        best = best_of(&scored);
    }
    Ok(best)
}

/// What stands in the way, from what turns each place down (`true` per obstacle, in one order for all
/// the places): the obstacles that alone keep a place from being used, or, when every place is turned
/// down more than once, all that turn any down.
pub fn in_the_way<const N: usize>(places: &[[bool; N]]) -> [bool; N] {
    let any = |of: &dyn Fn(&[bool; N]) -> bool, k: usize| places.iter().any(|p| p[k] && of(p));
    let alone = std::array::from_fn(|k| any(&|p| p.iter().filter(|&&x| x).count() == 1, k));
    if alone.contains(&true) { alone } else { std::array::from_fn(|k| any(&|_| true, k)) }
}

/// Greedily takes up to `most` candidates in order, each at least `spacing` from `anchor` and
/// from every candidate already taken.
pub fn spaced(candidates: &[(f64, f64)], anchor: Option<(f64, f64)>, spacing: f64, most: usize) -> Vec<(f64, f64)> {
    let mut taken: Vec<(f64, f64)> = anchor.into_iter().collect();
    let mut out = Vec::new();
    let min2 = spacing * spacing;
    for &p in candidates {
        if out.len() >= most {
            break;
        }
        if taken.iter().all(|&q| dist2(p, q) >= min2) {
            out.push(p);
            taken.push(p);
        }
    }
    out
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = dot(v, v).sqrt();
    (len > 1e-12).then(|| v.map(|x| x / len))
}

/// How far `p` is from the segment `a` to `b`.
pub fn point_segment_distance(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let ab = [0, 1, 2].map(|i| b[i] - a[i]);
    let ap = [0, 1, 2].map(|i| p[i] - a[i]);
    let den = dot(ab, ab);
    let t = if den > 1e-18 { (dot(ap, ab) / den).clamp(0.0, 1.0) } else { 0.0 };
    let q = [0, 1, 2].map(|i| a[i] + ab[i] * t);
    let d = [0, 1, 2].map(|i| p[i] - q[i]);
    dot(d, d).sqrt()
}

/// How far `p` is from a triangle: its face, or the nearest edge or corner.
pub fn triangle_distance(p: [f64; 3], &[a, b, c]: &[[f64; 3]; 3]) -> f64 {
    let sides = [(a, b), (b, c), (c, a)];
    let edge = |(from, to): ([f64; 3], [f64; 3])| [0, 1, 2].map(|i| to[i] - from[i]);
    if let Some(n) = unit(cross(edge((a, b)), edge((a, c))))
        && sides.iter().all(|&(from, to)| dot(cross(edge((from, to)), edge((from, p))), n) >= 0.0)
    {
        return dot(edge((a, p)), n).abs();
    }
    sides.iter().map(|&(from, to)| point_segment_distance(p, from, to)).fold(f64::INFINITY, f64::min)
}

/// Where silicone round the part can be without being one piece with the rest: the regions outside
/// the part that the part, with the plane of its exposed face, keeps apart (inside a cup standing on
/// its rim and round it; a closed hollow). The part is one connected solid, so each region touches
/// one connected patch of its skin, and a point is in the region whose patch is nearest to it.
pub struct Regions {
    /// The region each triangle of the part's mesh faces; `None` for those on the exposed face.
    of: Vec<Option<usize>>,
    /// The world box of each region's patch.
    boxes: Vec<([f64; 3], [f64; 3])>,
    /// What each patch encloses with the exposed face's plane, mm³: more than 0 for the region round
    /// the part, and less for one in a hollow, which holds that much.
    encloses: Vec<f64>,
    /// Whether each region reaches the exposed face. One that doesn't is closed in all round, or is
    /// the only one.
    pub at_face: Vec<bool>,
}

impl Regions {
    /// The regions round the part's `mesh` with the face on the side `exposed` (axis, sign) exposed.
    pub fn new(mesh: &Mesh, exposed: Option<(usize, f64)>) -> Self {
        fn root(up: &mut [usize], mut i: usize) -> usize {
            while up[i] != i {
                up[i] = up[up[i]];
                i = up[i];
            }
            i
        }
        let (lo, hi) = mesh.bounds();
        // Off the exposed face, and so with silicone against it.
        let covered = |p: [f64; 3]| exposed.is_none_or(|(a, s)| if s < 0.0 { p[a] > lo[a] + CROSSING_TOL } else { p[a] < hi[a] - CROSSING_TOL });
        // Points at the same place are one (adding 0.0 makes -0.0 the same as 0.0).
        let mut first = HashMap::new();
        let mut up: Vec<usize> = mesh.points.iter().enumerate().map(|(i, p)| *first.entry(p.map(|x| (x + 0.0).to_bits())).or_insert(i)).collect();
        // The covered part of a triangle is in one piece, and two that share an edge meet below the
        // face only where one of its ends is.
        let below = |t: &[usize; 3]| -> Vec<usize> { t.iter().copied().filter(|&i| covered(mesh.points[i])).collect() };
        for t in &mesh.triangles {
            for pair in below(t).windows(2) {
                let (a, b) = (root(&mut up, pair[0]), root(&mut up, pair[1]));
                up[b] = a;
            }
        }
        let mut number = HashMap::new();
        let mut out = Regions { of: Vec::with_capacity(mesh.triangles.len()), boxes: Vec::new(), encloses: Vec::new(), at_face: Vec::new() };
        // Volumes measured from a point on the exposed face's plane, so the open side adds nothing.
        let from = exposed.map_or(lo, |(_, s)| if s < 0.0 { lo } else { hi });
        let facing = mesh.signed_volume().signum();
        for t in &mesh.triangles {
            let off = below(t);
            let Some(&any) = off.first() else {
                out.of.push(None);
                continue;
            };
            let k = *number.entry(root(&mut up, any)).or_insert(out.boxes.len());
            if k == out.boxes.len() {
                out.boxes.push(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]));
                out.encloses.push(0.0);
                out.at_face.push(false);
            }
            out.at_face[k] |= off.len() < 3;
            let ps = t.map(|i| mesh.points[i]);
            let [a, b, c] = ps.map(|p| [0, 1, 2].map(|i| p[i] - from[i]));
            out.encloses[k] += facing * dot(a, cross(b, c)) / 6.0;
            for p in ps {
                for i in 0..3 {
                    out.boxes[k].0[i] = out.boxes[k].0[i].min(p[i]);
                    out.boxes[k].1[i] = out.boxes[k].1[i].max(p[i]);
                }
            }
            out.of.push(Some(k));
        }
        out
    }

    /// The region a capped side's automatic pour hole is meant for: the one round the part, however
    /// much silicone is inside it. Only where nothing tells which that is, the region of the largest
    /// piece a hole can reach, given the volume and region of each where known.
    pub fn main(&self, placed: Option<&[(f64, usize)]>) -> Option<usize> {
        let mut outer = (0..self.count()).filter(|&k| self.encloses[k] > 0.0);
        if let (Some(k), None) = (outer.next(), outer.next()) {
            return Some(k);
        }
        placed?.iter().filter(|&&(_, k)| self.at_face[k]).max_by(|a, b| a.0.total_cmp(&b.0)).map(|&(_, k)| k)
    }

    /// Whether a region is a closed hollow of the part, which no hole reaches.
    pub fn closed(&self, region: usize) -> bool {
        !self.at_face[region] && self.encloses[region] <= 0.0
    }

    pub fn count(&self) -> usize {
        self.boxes.len()
    }

    /// The region of each piece of silicone, from the pieces' `volumes` alone: a piece in a hollow is
    /// no bigger than the hollow, so a piece bigger than all of them is the one round the part. `None`
    /// when that does not tell which is which.
    pub fn of_volumes(&self, volumes: &[f64]) -> Option<Vec<usize>> {
        // The mesh of a curved hollow is a little smaller than the hollow.
        const SAG: f64 = 1.05;
        let (outer, hollows): (Vec<usize>, Vec<usize>) = (0..self.count()).partition(|&k| self.encloses[k] > 0.0);
        let largest = (0..volumes.len()).max_by(|&a, &b| volumes[a].total_cmp(&volumes[b]))?;
        // Which of several hollows a piece is in only matters where a hole can reach them.
        let alike = hollows.len() < 2 || hollows.iter().all(|&k| !self.at_face[k]);
        let sure = volumes.len() == self.count() && outer.len() == 1 && alike && hollows.iter().all(|&k| -self.encloses[k] * SAG < volumes[largest]);
        let mut rest = hollows.into_iter();
        sure.then(|| (0..volumes.len()).map(|i| if i == largest { Some(outer[0]) } else { rest.next() }).collect())?
    }

    /// The region of each piece of silicone, given the pieces' world boxes: a piece in a hollow fills
    /// its patch's box, and one round the part reaches past it. `None` when there are not as many
    /// pieces as regions.
    pub fn of_pieces(&self, pieces: &[([f64; 3], [f64; 3])]) -> Option<Vec<usize>> {
        if pieces.len() != self.count() {
            return None;
        }
        let apart = |a: &([f64; 3], [f64; 3]), b: &([f64; 3], [f64; 3])| (0..3).map(|i| (a.0[i] - b.0[i]).abs() + (a.1[i] - b.1[i]).abs()).sum::<f64>();
        let mut pairs: Vec<(f64, usize, usize)> =
            pieces.iter().enumerate().flat_map(|(p, a)| self.boxes.iter().enumerate().map(move |(r, b)| (apart(a, b), p, r))).collect();
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = vec![None; pieces.len()];
        for (_, p, r) in pairs {
            if out[p].is_none() && !out.contains(&Some(r)) {
                out[p] = Some(r);
            }
        }
        out.into_iter().collect()
    }
}

/// How far from the part there can be silicone under a hole: at its middle, and beside that.
#[derive(Clone, Copy)]
pub struct Reach {
    pub middle: f64,
    pub beside: f64,
}

/// Finds the region a point is in: the part's triangles sorted into square cells across (u, v).
pub struct RegionMap<'a> {
    mesh: &'a Mesh,
    regions: &'a Regions,
    /// 1 when the triangles face out of the part, -1 when the pour direction's coordinates mirror them.
    facing: f64,
    cell: f64,
    cells: HashMap<(i64, i64), Vec<usize>>,
}

impl<'a> RegionMap<'a> {
    /// `mesh` is the mesh the `regions` were read from, in the pour direction's coordinates.
    pub fn new(mesh: &'a Mesh, regions: &'a Regions) -> Self {
        let (lo, hi) = mesh.bounds();
        let cell = ((hi[0] - lo[0]).max(hi[1] - lo[1]) / 64.0).max(1.0);
        let mut out = RegionMap { mesh, regions, facing: mesh.signed_volume().signum(), cell, cells: HashMap::new() };
        for (k, t) in mesh.triangles.iter().enumerate().filter(|&(k, _)| regions.of[k].is_some()) {
            let ps = t.map(|i| mesh.points[i]);
            let [u, v] = [0, 1].map(|j| {
                let at = ps.map(|p| out.index(p[j]));
                at[0].min(at[1]).min(at[2])..=at[0].max(at[1]).max(at[2])
            });
            for i in u {
                for j in v.clone() {
                    out.cells.entry((i, j)).or_default().push(k);
                }
            }
        }
        out
    }

    fn index(&self, x: f64) -> i64 {
        (x / self.cell).floor() as i64
    }

    /// The region the point `p` beside the part is in, if the part is within `reach` of it.
    pub fn at(&self, p: [f64; 3], reach: f64) -> Option<usize> {
        let (i, j) = (self.index(p[0]), self.index(p[1]));
        let (lo, hi) = self.mesh.bounds();
        let far = [(i, 0), (j, 1)].iter().map(|&(at, k)| (at - self.index(lo[k])).abs().max((at - self.index(hi[k])).abs())).max().unwrap_or(0);
        let mut best = (reach, None);
        for ring in 0..=far {
            // Everything in this ring of cells and beyond is at least this far away.
            if (ring - 1) as f64 * self.cell > best.0 {
                break;
            }
            for di in -ring..=ring {
                let step = if di.abs() == ring { 1 } else { (2 * ring).max(1) };
                for dj in (-ring..=ring).step_by(step as usize) {
                    for &k in self.cells.get(&(i + di, j + dj)).into_iter().flatten() {
                        let d = triangle_distance(p, &self.mesh.triangles[k].map(|i| self.mesh.points[i]));
                        if d <= best.0 {
                            best = (d, self.regions.of[k]);
                        }
                    }
                }
            }
        }
        best.1
    }

    /// Places along the rim of the part's exposed face, at the height `exposed_w`, on the side of
    /// `region`: however thin the rim is, and only on that side. Ordered as [`ring_candidates`].
    pub fn rim_candidates(&self, region: usize, exposed_w: f64, layer: f64) -> Vec<(f64, f64)> {
        let plane = exposed_w - CROSSING_TOL;
        let mut raw = Vec::new();
        for (t, _) in self.mesh.triangles.iter().zip(&self.regions.of).filter(|&(_, &of)| of == Some(region)) {
            let ps = t.map(|i| self.mesh.points[i]);
            let ends: Vec<(f64, f64)> = [(0, 1), (1, 2), (2, 0)]
                .into_iter()
                .filter(|&(a, b)| (ps[a][2] < plane) != (ps[b][2] < plane))
                .map(|(a, b)| {
                    let s = (plane - ps[a][2]) / (ps[b][2] - ps[a][2]);
                    (ps[a][0] + (ps[b][0] - ps[a][0]) * s, ps[a][1] + (ps[b][1] - ps[a][1]) * s)
                })
                .collect();
            let [a, b] = ends[..] else { continue };
            // Out of the part, square to the rim.
            let [e, f] = [1, 2].map(|k| [0, 1, 2].map(|i| ps[k][i] - ps[0][i]));
            let (nu, nv) = (self.facing * (e[1] * f[2] - e[2] * f[1]), self.facing * (e[2] * f[0] - e[0] * f[2]));
            let len = nu.hypot(nv);
            if len < 1e-12 {
                continue;
            }
            let count = (dist2(a, b).sqrt() / layer).ceil().max(1.0) as usize;
            for k in 0..count {
                let s = (k as f64 + 0.5) / count as f64;
                for frac in RING_OFFSETS {
                    raw.push((a.0 + (b.0 - a.0) * s + nu / len * frac * layer, a.1 + (b.1 - a.1) * s + nv / len * frac * layer));
                }
            }
        }
        let (lo, hi) = self.mesh.bounds();
        order_dedupe(raw, ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0))
    }

    /// Which regions a hole of `radius` at `at` opens into, asked at each of `heights`: the one its
    /// middle is in, the one that takes the most of it, and any that takes the least share of it
    /// ([`open_enough`]). `silicone` says whether there can be silicone at a point at all.
    pub fn opened(&self, at: (f64, f64), radius: f64, heights: &[f64], reach: Reach, silicone: impl Fn([f64; 3]) -> bool) -> Vec<bool> {
        let samples = disc_samples(radius);
        let mut out = vec![false; self.regions.count()];
        for &w in heights {
            let region = |s: (f64, f64), reach: f64| Some([at.0 + s.0, at.1 + s.1, w]).filter(|&p| silicone(p)).and_then(|p| self.at(p, reach));
            let mut count = vec![0; out.len()];
            for k in samples.iter().filter_map(|&s| region(s, reach.beside)) {
                count[k] += 1;
            }
            let most = count.iter().copied().max().unwrap_or(0).max(1);
            let middle = region((0.0, 0.0), reach.middle);
            for (k, open) in out.iter_mut().enumerate() {
                *open |= middle == Some(k) || count[k] == most || open_enough(count[k], samples.len());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    fn polygon_mesh(radius: f64, height: f64, sides: usize) -> Mesh {
        let mut points = Vec::new();
        let mut triangles = Vec::new();
        for k in 0..sides {
            let a = std::f64::consts::TAU * k as f64 / sides as f64;
            points.push([radius * a.cos(), radius * a.sin(), 0.0]);
            points.push([radius * a.cos(), radius * a.sin(), height]);
        }
        points.push([0.0, 0.0, 0.0]);
        points.push([0.0, 0.0, height]);
        let (bottom, top) = (2 * sides, 2 * sides + 1);
        for k in 0..sides {
            let n = (k + 1) % sides;
            let (b0, b1, t0, t1) = (2 * k, 2 * n, 2 * k + 1, 2 * n + 1);
            triangles.push([b0, b1, t1]);
            triangles.push([b0, t1, t0]);
            triangles.push([bottom, b1, b0]);
            triangles.push([top, t0, t1]);
        }
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    fn pyramid_mesh(half: f64, height: f64) -> Mesh {
        let points = vec![
            [-half, -half, 0.0],
            [half, -half, 0.0],
            [half, half, 0.0],
            [-half, half, 0.0],
            [0.0, 0.0, height],
        ];
        let triangles = vec![
            [0, 1, 4],
            [1, 2, 4],
            [2, 3, 4],
            [3, 0, 4],
            [0, 3, 2],
            [0, 2, 1],
        ];
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    fn inside_polygon(radius: f64, sides: usize, p: (f64, f64)) -> bool {
        for k in 0..sides {
            let a = std::f64::consts::TAU * k as f64 / sides as f64;
            let b = std::f64::consts::TAU * (k + 1) as f64 / sides as f64;
            let (ax, ay, bx, by) = (radius * a.cos(), radius * a.sin(), radius * b.cos(), radius * b.sin());
            if (bx - ax) * (p.1 - ay) - (by - ay) * (p.0 - ax) < -1e-9 {
                return false;
            }
        }
        true
    }

    #[test]
    fn a_box_ring_sits_outside_the_footprint_within_the_layer_and_is_deterministic() {
        let m = cuboid([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [30.0, 20.0, 10.0] };
        let sv = Survey::new(&m, bounds, 20);
        let tops = sv.tops();
        let columns = Columns::new(&m);
        let a = ring_candidates(&sv, &tops, &columns, 10.0, 5.0);
        let b = ring_candidates(&sv, &tops, &columns, 10.0, 5.0);
        assert_eq!(a, b);
        assert!(!a.is_empty());
        for &(u, v) in &a {
            let outside = u < -1e-6 || u > 30.0 + 1e-6 || v < -1e-6 || v > 20.0 + 1e-6;
            assert!(outside, "({u}, {v}) is inside the part footprint");
            let du = (0.0 - u).max(0.0).max(u - 30.0);
            let dv = (0.0 - v).max(0.0).max(v - 20.0);
            assert!(du.hypot(dv) <= 5.0 + 0.05, "({u}, {v}) is beyond the layer");
        }
        assert!(a.iter().any(|&(u, _)| u < 0.0) && a.iter().any(|&(u, _)| u > 30.0));
        assert!(a.iter().any(|&(_, v)| v < 0.0) && a.iter().any(|&(_, v)| v > 20.0));
        // The ring order starts nearest the part's middle and stays within the probe cap.
        let middle = (15.0, 10.0);
        for w in a.windows(2) {
            let da = dist_key(w[0], middle);
            let db = dist_key(w[1], middle);
            assert!(da < db || (da == db && w[0] <= w[1]), "{w:?} is out of order");
        }
        let block = Bounds { min: [-15.0, -15.0, -15.0], max: [45.0, 35.0, 13.0] };
        let probes = take_probes(&a, |p| inside_block(p, 5.0, &block));
        assert!(!probes.is_empty() && probes.len() <= MAX_PROBES);
        let tiny = Bounds { min: [0.0, 0.0, 0.0], max: [30.0, 20.0, 13.0] };
        assert!(take_probes(&a, |p| inside_block(p, 5.0, &tiny)).is_empty());
    }

    #[test]
    fn a_disc_ring_surrounds_the_curved_silhouette() {
        let sides = 32;
        let m = polygon_mesh(15.0, 10.0, sides);
        let bounds = Bounds { min: [-15.0, -15.0, 0.0], max: [15.0, 15.0, 10.0] };
        let sv = Survey::new(&m, bounds, 20);
        let tops = sv.tops();
        let columns = Columns::new(&m);
        let a = ring_candidates(&sv, &tops, &columns, 10.0, 5.0);
        assert!(!a.is_empty());
        for &(u, v) in &a {
            assert!(!inside_polygon(15.0, sides, (u, v)), "({u}, {v}) is inside the disc");
        }
        assert!(a.iter().any(|&(u, v)| u > 15.0 && v.abs() < 10.0));
        assert!(a.iter().any(|&(u, v)| u < -15.0 && v.abs() < 10.0));
        assert!(a.iter().any(|&(u, v)| v > 15.0 && u.abs() < 10.0));
        assert!(a.iter().any(|&(u, v)| v < -15.0 && u.abs() < 10.0));
    }

    #[test]
    fn a_pointed_top_falls_back_to_a_radial_ring_round_the_highest_column() {
        let m = pyramid_mesh(5.0, 10.0);
        let bounds = Bounds { min: [-5.0, -5.0, 0.0], max: [5.0, 5.0, 10.0] };
        let sv = Survey::new(&m, bounds, 20);
        let tops = sv.tops();
        let columns = Columns::new(&m);
        let a = ring_candidates(&sv, &tops, &columns, 10.0, 5.0);
        assert_eq!(a.len(), 16);
        let (cu, cv) = sv.grid.column(189);
        for &(u, v) in &a {
            let d = ((u - cu).powi(2) + (v - cv).powi(2)).sqrt();
            assert!((d - 1.75).abs() < 1e-9 || (d - 3.5).abs() < 1e-9, "{d}");
        }
    }

    #[test]
    fn scoring_picks_the_most_open_then_nearest_middle_then_lexicographic() {
        let samples = disc_samples(5.0);
        assert_eq!(samples.len(), DISC_SAMPLES);
        assert_eq!(samples[0], (0.0, 0.0));
        assert!(samples.iter().all(|&(u, v)| u.hypot(v) <= 5.0 + 1e-9));
        let middle = (15.0, 10.0);
        let scored = [((14.25, -2.5), 12), ((15.0, 22.5), 13), ((15.75, 22.5), 13)];
        assert_eq!(pick_best(&scored, middle), Some(((15.0, 22.5), 13)));
        let tied = [((1.0, 0.0), 10), ((-1.0, 0.0), 10)];
        assert_eq!(pick_best(&tied, (0.0, 0.0)), Some(((-1.0, 0.0), 10)));
        assert!(pick_best::<usize>(&[], middle).is_none());
        assert!(!open_enough(6, 25));
        assert!(open_enough(7, 25));
        assert!(!open_enough(0, 0));
    }

    #[test]
    fn a_hole_beside_the_part_is_estimated_by_what_is_off_the_part_and_within_the_layer() {
        let bounds = Bounds { min: [0.0; 3], max: [30.0, 20.0, 10.0] };
        let part = cuboid(bounds.min, bounds.max);
        let columns = Columns::new(&part);
        let samples = disc_samples(8.0);
        let map = LayerMap::new(&columns, &columns, &bounds, 9.75, 4.0);
        let share = |at| 100 * map.open_count(at, &samples, |_| true) / samples.len();
        // Over the part and away from it nothing is open.
        assert_eq!((share((15.0, 10.0)), share((15.0, 40.0))), (0, 0));
        // Beside a long side the strip of silicone takes a fifth of a 16 mm hole, so the points
        // nearest the middle all fail; others round the ring have room for it.
        let sv = Survey::new(&part, bounds, 20);
        let points = ring_candidates(&sv, &sv.tops(), &columns, 10.0, 4.0);
        assert!(points[..MAX_SCORED].iter().all(|&p| share(p) == 20));
        let scored: Vec<_> = points.iter().map(|&p| (p, share(p))).collect();
        let best = ranked(&scored, |x| x, 1)[0];
        assert_eq!((share(best), share((14.25, 21.4))), (28, 20));
    }

    #[test]
    fn the_layer_reaches_round_a_part_that_widens_below() {
        // A pyramid 10 wide and 10 high, looked at 1 mm under its tip, where it is 1 wide: the
        // slope is 2.24 mm from (3, 0), and its own section 2.5 mm.
        let part = pyramid_mesh(5.0, 10.0);
        let columns = Columns::new(&part);
        let bounds = Bounds { min: [-5.0, -5.0, 0.0], max: [5.0, 5.0, 10.0] };
        let open = |layer: f64, at| LayerMap::new(&columns, &columns, &bounds, 9.0, layer).open(at);
        assert!(open(2.4, (3.0, 0.0)) && !open(2.0, (3.0, 0.0)));
        assert!(!open(2.4, (0.0, 0.0)));
    }

    #[test]
    fn the_layer_is_read_on_a_lattice_that_stays_small() {
        // The lattice stays small however large the part is.
        let part = cuboid([0.0; 3], [2000.0, 1000.0, 10.0]);
        let columns = Columns::new(&part);
        let map = LayerMap::new(&columns, &columns, &Bounds { min: [0.0; 3], max: [2000.0, 1000.0, 10.0] }, 9.75, 5.0);
        assert_eq!(map.off.len(), 241 * 241);
        assert!(!map.open((1000.0, 500.0)));
    }

    /// A search along the u axis on a silicone that is open where `inside` says, with the calls made.
    fn searched(first: &[(f64, f64)], fits: &[(f64, f64)], allowed: impl Fn((f64, f64)) -> bool, inside: impl Fn((f64, f64)) -> bool) -> (Option<((f64, f64), usize)>, Vec<usize>) {
        let calls = std::cell::RefCell::new(Vec::new());
        let open = |points: &[(f64, f64)]| -> Result<Vec<bool>, ()> {
            calls.borrow_mut().push(points.len());
            Ok(points.iter().map(|&p| inside(p)).collect())
        };
        let samples = disc_samples(5.0);
        let estimate = |p: (f64, f64)| {
            let all = samples.iter().filter(|s| inside((p.0 + s.0, p.1 + s.1))).count();
            Opening { wanted: all, all }
        };
        let search = PourSearch { first, fits, radius: 5.0, middle: (0.0, 0.0) };
        let found = find_pour(&search, allowed, estimate, open, |_| true).unwrap();
        (found.map(|(p, open)| (p, open.all)), calls.into_inner())
    }

    #[test]
    fn the_vents_follow_the_pour_hole_to_the_piece_that_has_most_of_it() {
        let piece = |wanted: usize, all: usize| Opening { wanted, all }.piece(Some(0), Some(1));
        // 7 of the 25 samples are enough, whatever else is open.
        assert_eq!(piece(7, 25), Some(0));
        // Enough in neither piece: half of what is open or more, and less than half.
        assert_eq!((piece(6, 12), piece(5, 10), piece(4, 8)), (Some(0), Some(0), Some(0)));
        assert_eq!((piece(6, 13), piece(5, 11), piece(0, 9)), (Some(1), Some(1), Some(1)));
        // The silicone in one piece, or no piece known there.
        assert_eq!(Opening { wanted: 25, all: 25 }.piece(None, None), None);
        assert_eq!(Opening { wanted: 0, all: 9 }.piece(Some(0), None), None);
    }

    #[test]
    fn a_pour_hole_goes_where_enough_opens_into_the_piece_it_is_meant_for() {
        // Along u: each place with how many of its samples are in the piece meant and in the other.
        // The samples are the disc's; the first is its middle.
        let search = |first: &[(usize, usize)], more: &[(usize, usize)], wrong: usize| {
            let all: Vec<(usize, usize)> = first.iter().chain(more).copied().collect();
            let at: Vec<(f64, f64)> = (0..all.len()).map(|i| (100.0 * i as f64, 0.0)).collect();
            let samples = disc_samples(5.0);
            let which = |p: (f64, f64)| {
                let i = (p.0 / 100.0).round();
                let k = samples.iter().position(|s| (i * 100.0 + s.0 - p.0).hypot(s.1 - p.1) < 1e-6).unwrap();
                (all[i as usize], k)
            };
            let calls = std::cell::Cell::new(0);
            let open = |points: &[(f64, f64)]| -> Result<Vec<bool>, ()> {
                calls.set(calls.get() + 1);
                Ok(points.iter().map(|&p| which(p)).map(|((a, b), k)| k < a + b).collect())
            };
            // The first `wrong` of the further places look better to the estimate than they are.
            let estimate = |p: (f64, f64)| {
                let i = (p.0 / 100.0).round() as usize;
                if (first.len()..first.len() + wrong).contains(&i) { Opening { wanted: 7, all: 7 } } else { Opening { wanted: all[i].0, all: all[i].0 + all[i].1 } }
            };
            let look = PourSearch { first: &at[..first.len()], fits: &at, radius: 5.0, middle: (0.0, 0.0) };
            let found = find_pour(&look, |_| true, estimate, open, |p| {
                let ((a, _), k) = which(p);
                k < a
            });
            let (p, open) = found.unwrap().unwrap();
            ((p.0 / 100.0).round() as usize, open.is_enough(), calls.get())
        };
        // Enough into the piece meant comes before more silicone in all.
        assert_eq!(search(&[(6, 19), (7, 0)], &[], 0), (1, true, 2));
        assert_eq!(search(&[(6, 19)], &[(8, 0)], 0), (1, true, 3));
        // With no such place, any that opens enough in all, the most into the piece meant first.
        assert_eq!(search(&[(6, 0), (5, 10)], &[(3, 22), (6, 1)], 0), (3, true, 3));
        assert_eq!(search(&[(5, 10), (5, 0)], &[], 0), (0, true, 2));
        assert_eq!(search(&[(6, 0)], &[(0, 9)], 0), (1, true, 3));
        // Also when the estimate is wrong about all the places it likes best.
        assert_eq!(search(&[(6, 0)], &[&[(2, 0); 12][..], &[(0, 25)]].concat(), 12), (13, true, 3));
        // Only when no place opens enough in all is there none; the most open is given.
        assert_eq!(search(&[(4, 0), (3, 3)], &[(5, 0)], 0), (1, false, 3));
    }

    #[test]
    fn a_pour_hole_the_first_points_have_no_room_for_goes_to_a_later_one() {
        // Twelve points 10 mm apart: only specks are open round the first ten, the last two are open.
        let points: Vec<(f64, f64)> = (0..12).map(|i| (i as f64 * 10.0, 0.0)).collect();
        let speck = |p: (f64, f64)| (p.0 - (p.0 / 10.0).round() * 10.0).hypot(p.1) < 1.0;
        let (found, calls) = searched(&points, &points, |_| true, |p| speck(p) || p.0 > 104.0);
        assert_eq!(found, Some(((110.0, 0.0), 25)));
        assert_eq!(calls, [12, 8 * 25, 4 * 25]);
        // One of the first eight that passes is taken as it was, with no second look.
        let (found, calls) = searched(&points, &points, |_| true, |p| speck(p) || (p.0 - 70.0).abs() < 2.0 || p.0 > 104.0);
        assert_eq!(found.unwrap().0, (70.0, 0.0));
        assert_eq!(calls, [12, 8 * 25]);
        // Nowhere passes: the best found is given with its count, for the refusal.
        let (found, calls) = searched(&points, &points, |_| true, speck);
        assert_eq!(found, Some(((0.0, 0.0), 1)));
        assert_eq!(calls.len(), 3);
        assert_eq!(searched(&points, &points, |_| true, |_| false).0, None);
    }

    #[test]
    fn the_second_look_reaches_points_the_first_probe_never_asked_about() {
        let first: Vec<(f64, f64)> = (0..300).map(|i| (i as f64 * 10.0, 0.0)).collect();
        let (found, calls) = searched(&first, &first, |_| true, |p| p.0 > 2984.0);
        assert_eq!(found, Some(((2990.0, 0.0), 25)));
        assert_eq!(calls, [MAX_PROBES, MAX_RESCORED * 25]);
    }

    #[test]
    fn a_pour_hole_is_only_moved_when_its_point_is_not_allowed() {
        let points: Vec<(f64, f64)> = (0..12).map(|i| (i as f64 * 10.0, 0.0)).collect();
        let everywhere = |_| true;
        assert_eq!(searched(&points, &points, |p| p.0 != 30.0, everywhere).0.unwrap().0, (0.0, 0.0));
        let (found, calls) = searched(&points, &points, |p| p.0 != 0.0, everywhere);
        assert_eq!((found.unwrap().0, calls.len()), ((10.0, 0.0), 2));
        let (found, calls) = searched(&points, &points, |p| p.0 > 75.0, everywhere);
        assert_eq!((found.unwrap().0, calls.len()), ((80.0, 0.0), 3));
    }

    #[test]
    fn what_is_in_the_way_is_what_alone_turns_a_place_down() {
        let (t, f) = (true, false);
        // The second alone keeps one place from being used; the first never does.
        assert_eq!(in_the_way(&[[t, t, f], [f, t, f]]), [f, t, f]);
        assert_eq!(in_the_way(&[[t, f, f], [f, t, f], [f, f, f]]), [t, t, f]);
        // Every place is turned down twice: both are named.
        assert_eq!(in_the_way(&[[t, t, f]]), [t, t, f]);
        assert_eq!(in_the_way::<3>(&[]), [f, f, f]);
    }

    #[test]
    fn spacing_keeps_vents_apart_and_probes_stay_within_the_batch_cap() {
        let candidates = [(0.0, 0.0), (5.0, 0.0), (10.0, 0.0), (0.0, 5.0), (0.0, 10.0)];
        let picked = spaced(&candidates, Some((0.0, 0.0)), 6.0, 2);
        assert_eq!(picked, vec![(10.0, 0.0), (0.0, 10.0)]);
        let many: Vec<(f64, f64)> = (0..300).map(|i| (i as f64, 0.0)).collect();
        let probes = take_probes(&many, |_| true);
        assert_eq!(probes.len(), MAX_PROBES);
        assert_eq!(probes[0], (0.0, 0.0));
        assert_eq!(probes[MAX_PROBES - 1], (MAX_PROBES as f64 - 1.0, 0.0));
    }

    #[test]
    fn a_busy_silhouette_is_trimmed_to_the_probe_cap_in_deterministic_order() {
        // A field of small towers gives many more crossings than one probe call may hold.
        let mut parts = Vec::new();
        for i in 0..10 {
            for j in 0..10 {
                let (u, v) = (i as f64 * 2.0, j as f64 * 2.0);
                parts.push(cuboid([u, v, 0.0], [u + 1.0, v + 1.0, 10.0]));
            }
        }
        let m = Mesh::merged(&parts);
        let (lo, hi) = m.bounds();
        let bounds = Bounds { min: lo, max: hi };
        let sv = Survey::new(&m, bounds, 20);
        let tops = sv.tops();
        let columns = Columns::new(&m);
        let raw = ring_candidates(&sv, &tops, &columns, 10.0, 5.0);
        assert!(raw.len() > MAX_PROBES, "raw {}", raw.len());
        let probes = take_probes(&raw, |_| true);
        assert_eq!(probes.len(), MAX_PROBES);
        assert_eq!(probes, raw[..MAX_PROBES]);
    }

    #[test]
    fn the_distance_to_a_triangle_is_to_its_face_edge_or_corner() {
        let t = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]];
        for (p, d) in [([2.0, 2.0, 3.0], 3.0), ([5.0, -4.0, 3.0], 5.0), ([13.0, -4.0, 0.0], 5.0), ([8.0, 8.0, 0.0], 18.0f64.sqrt())] {
            assert!((triangle_distance(p, &t) - d).abs() < 1e-9, "{p:?} {}", triangle_distance(p, &t));
        }
    }

    /// A 40 x 40 x 12 block, its corner at the origin, with a pocket of the given corners and depth
    /// in its top.
    fn pocketed(from: [f64; 2], to: [f64; 2], depth: f64) -> Mesh {
        let ring = |lo: [f64; 2], hi: [f64; 2], z: f64| [[lo[0], lo[1], z], [hi[0], lo[1], z], [hi[0], hi[1], z], [lo[0], hi[1], z]];
        let points = [ring([0.0; 2], [40.0; 2], 0.0), ring([0.0; 2], [40.0; 2], 12.0), ring(from, to, 12.0), ring(from, to, 12.0 - depth)].concat();
        let mut triangles = vec![[0, 2, 1], [0, 3, 2], [12, 13, 14], [12, 14, 15]];
        for k in 0..4 {
            let n = (k + 1) % 4;
            for [a, b, c, d] in [[k, n, 4 + n, 4 + k], [4 + k, 4 + n, 8 + n, 8 + k], [8 + k, 8 + n, 12 + n, 12 + k]] {
                triangles.extend([[a, b, c], [a, c, d]]);
            }
        }
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    #[test]
    fn a_pocket_in_the_exposed_face_is_a_region_of_its_own() {
        let mesh = pocketed([14.0; 2], [26.0; 2], 6.0);
        let regions = Regions::new(&mesh, Some((2, 1.0)));
        assert_eq!((regions.count(), &regions.at_face[..]), (2, &[true, true][..]));
        let map = RegionMap::new(&mesh, &regions);
        let (outside, pocket) = (map.at([20.0, -3.0, 11.75], 5.0).unwrap(), map.at([20.0, 20.0, 11.75], 10.0).unwrap());
        assert_ne!(outside, pocket);
        // The part is nearest: a point a hair inside the pocket's wall is in the pocket.
        assert_eq!(map.at([14.1, 20.0, 11.75], 5.0), Some(pocket));
        assert_eq!(map.at([-4.9, -4.9, 6.0], 7.0), Some(outside));
        assert_eq!(map.at([20.0, 45.1, 6.0], 5.0), None);
        // The pieces' boxes in either order: the pocket's plug, and the layer round the block.
        let (plug, layer) = (([14.0, 14.0, 6.0], [26.0, 26.0, 11.99]), ([-5.0; 3], [45.0, 45.0, 11.99]));
        assert_eq!(regions.of_pieces(&[plug, layer]), Some(vec![pocket, outside]));
        assert_eq!(regions.of_pieces(&[layer, plug]), Some(vec![outside, pocket]));
        assert_eq!(regions.of_pieces(&[layer]), None);
        // The pocket holds 864 mm³, so a bigger piece is round the block.
        assert!((regions.encloses[pocket] + 864.0).abs() < 1e-6, "{}", regions.encloses[pocket]);
        assert!((regions.encloses[outside] - 19_200.0).abs() < 1e-6, "{}", regions.encloses[outside]);
        assert_eq!(regions.of_volumes(&[700.0, 21_900.0]), Some(vec![pocket, outside]));
        assert_eq!(regions.of_volumes(&[21_900.0, 864.0]), Some(vec![outside, pocket]));
        assert_eq!(regions.of_volumes(&[21_900.0]), None);
        // A wide thin-walled tray can hold more silicone than there is round it.
        let tray = Regions::new(&pocketed([1.0; 2], [39.0; 2], 11.0), Some((2, 1.0)));
        assert_eq!(tray.of_volumes(&[9_000.0, 14_000.0]), None);
        // The holes are for the piece round the part, also when more silicone is inside it, and when
        // it isn't known which piece is where.
        let round = (0..2).find(|&k| tray.encloses[k] > 0.0).unwrap();
        assert_eq!(tray.main(Some(&[(9_000.0, round), (14_000.0, 1 - round)])), Some(round));
        assert_eq!(tray.main(None), Some(round));
        // Only when nothing tells which is round the part is it the largest that a hole can reach.
        let unsure = Regions { of: Vec::new(), boxes: tray.boxes, encloses: vec![1.0; 2], at_face: vec![true; 2] };
        assert_eq!(unsure.main(Some(&[(9_000.0, 0), (14_000.0, 1)])), Some(1));
        assert_eq!(unsure.main(None), None);
        let unsure = Regions { at_face: vec![true, false], ..unsure };
        assert_eq!(unsure.main(Some(&[(9_000.0, 0), (14_000.0, 1)])), Some(0));
    }

    #[test]
    fn the_silicone_is_in_one_region_unless_the_exposed_face_cuts_it() {
        let mesh = pocketed([14.0; 2], [26.0; 2], 6.0);
        for exposed in [None, Some((2, -1.0)), Some((0, 1.0))] {
            assert_eq!(Regions::new(&mesh, exposed).count(), 1, "{exposed:?}");
        }
        // A closed hollow is apart whatever is exposed, and reaches no face.
        let mut inside = cuboid([5.0; 3], [8.0; 3]);
        inside.triangles.iter_mut().for_each(|t| t.reverse());
        let hollow = Mesh::merged(&[cuboid([0.0; 3], [12.0; 3]), inside]);
        assert_eq!(Regions::new(&hollow, None).at_face, [false, false]);
        assert_eq!(Regions::new(&hollow, Some((2, 1.0))).at_face, [true, false]);
        let closed = |exposed| [0, 1].map(|k| Regions::new(&hollow, exposed).closed(k));
        assert_eq!((closed(None), closed(Some((2, 1.0)))), ([false, true], [false, true]));
        assert_eq!(Regions::new(&hollow, None).of_volumes(&[27.0, 5_000.0]), Some(vec![1, 0]));
    }

    #[test]
    fn a_hole_opens_into_the_region_of_its_middle_and_any_it_takes_enough_of() {
        let mesh = pocketed([2.0; 2], [26.0; 2], 6.0);
        let regions = Regions::new(&mesh, Some((2, 1.0)));
        let map = RegionMap::new(&mesh, &regions);
        let columns = Columns::new(&mesh);
        let off_part = |p: [f64; 3]| columns.runs(p[0], p[1]).iter().all(|r| p[2] > r.1);
        let (outside, pocket) = (map.at([20.0, -3.0, 11.75], 5.0).unwrap(), map.at([14.0, 14.0, 11.75], 20.0).unwrap());
        let open = |u: f64, radius: f64| {
            let got = map.opened((u, 14.0), radius, &[11.75], Reach { middle: f64::INFINITY, beside: f64::INFINITY }, off_part);
            (got[outside], got[pocket])
        };
        assert_eq!(open(-2.5, 1.5), (true, false));
        assert_eq!(open(5.0, 1.5), (false, true));
        // Only a sliver of the hole beside the wall reaches the pocket behind it; a wide one takes both.
        assert_eq!(open(-2.5, 5.0), (true, false));
        assert_eq!(open(1.0, 5.0), (true, true));
        // Silicone that is only a skin on the walls: the middle is in the pocket's, and more of the
        // hole, though under the least share, is outside.
        let skin = |p: [f64; 3]| off_part(p) && (p[0] < 0.0 || (p[0] - 2.5).hypot(p[1] - 14.0) < 1.0);
        let got = map.opened((2.5, 14.0), 5.0, &[11.75], Reach { middle: f64::INFINITY, beside: f64::INFINITY }, skin);
        assert_eq!((got[outside], got[pocket]), (true, true));
        // The middle counts however far the part is; what is past the layer there is mold.
        let got = map.opened((14.0, 14.0), 5.0, &[11.75], Reach { middle: f64::INFINITY, beside: 3.0 }, off_part);
        assert_eq!((got[outside], got[pocket]), (false, true));
        assert_eq!(map.opened((14.0, 14.0), 5.0, &[11.75], Reach { middle: 3.0, beside: 3.0 }, off_part), [false, false]);
    }

    #[test]
    fn a_rim_the_survey_misses_still_has_places_on_the_side_asked_for() {
        // A 0.5 mm rim round the pocket.
        let mesh = pocketed([0.5; 2], [39.5; 2], 6.0);
        let regions = Regions::new(&mesh, Some((2, 1.0)));
        let map = RegionMap::new(&mesh, &regions);
        let outside = map.at([20.0, -3.0, 11.75], 5.0).unwrap();
        let places = map.rim_candidates(outside, 12.0, 5.0);
        assert!(places.len() >= 4 * 8 * RING_OFFSETS.len(), "{}", places.len());
        for &(u, v) in &places {
            let off = (-u).max(u - 40.0).max(-v).max(v - 40.0);
            assert!((1.74..3.26).contains(&off), "{u} {v}");
            assert_eq!(map.at([u, v, 11.75], 5.0), Some(outside));
        }
        for (u, v) in map.rim_candidates(1 - outside, 12.0, 5.0) {
            assert_eq!(map.at([u, v, 11.75], 5.0), Some(1 - outside), "{u} {v}");
        }
        // Seen from a side whose coordinates mirror the part, the triangles face the other way.
        let mirrored = Mesh { points: mesh.points.iter().map(|p| [-p[0], p[1], p[2]]).collect(), triangles: mesh.triangles.clone(), shift: [0.0; 3] };
        let there = RegionMap::new(&mirrored, &regions).rim_candidates(outside, 12.0, 5.0);
        assert_eq!(there.len(), places.len());
        assert!(there.iter().all(|&(u, v)| places.iter().any(|p| dist2(*p, (-u, v)) < 1e-9)));
    }
}
