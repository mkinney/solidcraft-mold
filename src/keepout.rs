//! Keeps the flat support contact plane off the silicone round what rises from a supported face.
//!
//! The stacked-outline layer over a flat supported face is trimmed and filled to one plane. Part
//! geometry rising above the face (a boss, a wall) and its silicone collar must be left alone, so
//! the face's footprint loses everything within the layer's thickness of that geometry, seen
//! square to the face. All of it is worked out in the face's (u, v), with no host calls.

use crate::mesh::Mesh;
use std::collections::BTreeMap;

type Point = (f64, f64);
type Triangle = [Point; 3];
type Loops = Vec<Vec<Point>>;

/// Added to the protected distance so simplifying, welding and nudging the edge never bring it
/// short: Douglas-Peucker moves an edge at most 0.02, welding drops corners up to `SHORT` (0.04)
/// inside it, and the tiny nudge below is under 0.0002.
const MARGIN: f64 = 0.08;
/// Edges shorter than this are welded away, within the margin.
const SHORT: f64 = 0.04;
/// The closest a corner of the masked footprint may come to an edge it is not part of: nearer,
/// and the sketch would have loops that touch. Under `SHORT`, so a short edge is not one.
const CLEAR: f64 = 0.02;
/// How much wider the protected area is made at each try to get clear.
const WIDER: f64 = 0.15;
const TRIES: usize = 8;
/// Outer loops under this area (mm²) are not worth flattening.
const LEAST_AREA: f64 = 1.0;
/// The most cells across the sampled grid. A face much wider than the layer is sampled coarser
/// and its contour is widened by the error bound that goes with that cell size.
const MOST_CELLS: f64 = 1000.0;
/// Blocks of grid points up to this many each way are worked out point by point.
const LEAF: usize = 4;
/// About the fuel it takes to work out the distance to one triangle, to trace the contour past one
/// grid point, and to compare a point or an edge with one other edge (measured on a plate with 20
/// domes).
const DISTANCE_FUEL: u64 = 700;
const NODE_FUEL: u64 = 800;
const PAIR_FUEL: u64 = 200;

/// How much working out the masks of one run may still take, all its faces together, in about the
/// plugin's fuel: SolidCraft ends a run that uses up its fuel, with a message that gives the user
/// nothing to change, so a part too detailed for the masks is refused before that.
pub struct Work {
    left: u64,
}

impl Work {
    /// Of the 20 billion a run has: the silicone layer and the holes of a detailed part take their
    /// share too.
    pub const PER_RUN: u64 = 8_000_000_000;

    pub fn new(left: u64) -> Self {
        Work { left }
    }

    /// Takes `n` steps of `each` fuel, or `None` when that is more than is left.
    fn spend(&mut self, n: usize, each: u64) -> Option<()> {
        self.left = self.left.checked_sub((n as u64).saturating_mul(each))?;
        Some(())
    }
}

/// What the keep-out leaves of a footprint.
#[derive(Debug)]
pub enum Mask {
    /// The loops to flatten: the footprint itself, bit for bit, when nothing raised reaches it.
    Keep(Loops),
    /// Nothing of the footprint is left outside the protected band: skip flattening this face.
    Protected,
    /// No clean outline could be found in `TRIES` tries. The caller refuses with a reason and a
    /// fix; this is not the same as a face with nothing left to flatten.
    Unbuildable,
    /// What rises from the face is too detailed to work out within the run's `Work`. The caller
    /// refuses with a reason and a fix.
    TooDetailed,
}

/// What of the mesh rises more than `tol` above the plane through `c` with normal `n`, as
/// triangles in the plane's (u, v) from `c`.
pub fn above(mesh: &Mesh, c: [f64; 3], n: [f64; 3], e1: [f64; 3], e2: [f64; 3], tol: f64) -> Vec<Triangle> {
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut out = Vec::new();
    for t in &mesh.triangles {
        let ps = t.map(|i| [0, 1, 2].map(|k| mesh.points[i][k] - mesh.shift[k] - c[k]));
        let h = ps.map(|p| dot(p, n));
        // The part of the triangle past the plane at `tol`.
        let mut cut: Vec<Point> = Vec::with_capacity(4);
        for a in 0..3 {
            let b = (a + 1) % 3;
            if h[a] > tol {
                cut.push((dot(ps[a], e1), dot(ps[a], e2)));
            }
            if (h[a] > tol) != (h[b] > tol) {
                let f = (tol - h[a]) / (h[b] - h[a]);
                let q = [0, 1, 2].map(|k| ps[a][k] + f * (ps[b][k] - ps[a][k]));
                cut.push((dot(q, e1), dot(q, e2)));
            }
        }
        for k in 1..cut.len().saturating_sub(1) {
            out.push([cut[0], cut[k], cut[k + 1]]);
        }
    }
    out
}

/// The grid spacing for a footprint `span` wide and a keep-out radius `r`: fine against the layer
/// where the grid fits, never coarser than `MOST_CELLS` across the footprint (so the grid fits in
/// memory on a huge face). The interpolation error of a coarser grid is added to the contour's
/// protected distance by `contour_error`.
fn cell_size(span: f64, r: f64) -> f64 {
    (r / 32.0).max(span / MOST_CELLS)
}

/// The most linear interpolation on the distance grid (spacing `cell`) can overstate the true
/// distance of a point on the contour: along a cell edge at most `cell / 2` (a 1-Lipschitz
/// distance's chord rises at most that far above it), and from the nearer chord end to any point of
/// the chord at most half its length, `cell * sqrt(2) / 2`.
fn contour_error(cell: f64) -> f64 {
    cell * (0.5 + std::f64::consts::FRAC_1_SQRT_2)
}

/// The footprint (outer loops and holes) less everything within `r` of the raised triangles.
/// `Keep` gives the footprint exactly as given when nothing raised reaches it; `Protected` means
/// nothing is left to flatten; `Unbuildable` means no clean, valid outline was found in `TRIES`
/// tries; `TooDetailed` means `work` ran out first.
pub fn mask(footprint: &[Vec<Point>], raised: &[Triangle], r: f64, work: &mut Work) -> Mask {
    if footprint.is_empty() {
        return Mask::Keep(Vec::new());
    }
    if raised.is_empty() {
        return Mask::Keep(footprint.to_vec());
    }
    masked(footprint, raised, r, work).unwrap_or(Mask::TooDetailed)
}

/// `mask` round raised geometry; `None` when `work` runs out.
fn masked(footprint: &[Vec<Point>], raised: &[Triangle], r: f64, work: &mut Work) -> Option<Mask> {
    let count = |loops: &[Vec<Point>]| loops.iter().map(Vec::len).sum::<usize>();
    let edge = count(footprint);
    work.spend(footprint.len() * edge, PAIR_FUEL)?;
    let subject = oriented(footprint);
    let near = bounds(footprint.iter().flatten());
    let span = (near.1.0 - near.0.0).max(near.1.1 - near.0.1);
    let cell = cell_size(span, r);
    // The contour's level is raised by the most the sampled field can overstate the true distance,
    // so the kept area never comes within `r` (plus the margin) of the raised geometry.
    let level = r + MARGIN + contour_error(cell);
    for attempt in 0..TRIES {
        let keep = within(raised, near, level + attempt as f64 * WIDER, cell, work)?;
        let round = count(&keep);
        work.spend(keep.len() * round + 4 * edge * round, PAIR_FUEL)?;
        let mut keep = oriented(&keep);
        // A hair off, so a corner lying exactly on a footprint edge (a wall ending flush with the
        // face) falls on one side of it.
        for p in keep.iter_mut().flatten() {
            *p = (p.0 + 7.3e-5, p.1 + 11.9e-5);
        }
        if apart(&subject, &keep) {
            return Some(Mask::Keep(footprint.to_vec()));
        }
        let Some(left) = subtract(&subject, &keep) else { continue };
        let mut left: Loops = left.iter().map(|l| welded(l)).filter(|l| l.len() >= 3).collect();
        work.spend(2 * count(&left) * count(&left), PAIR_FUEL)?;
        if pinched(&left, &subject) {
            continue;
        }
        left.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
        let specks: Loops = left.iter().filter(|l| area(l) > 0.0 && area(l) < LEAST_AREA).cloned().collect();
        left.retain(|l| !specks.iter().any(|s| s == l || inside(std::slice::from_ref(s), l[0])));
        return Some(if left.is_empty() { Mask::Protected } else { Mask::Keep(left) });
    }
    Some(Mask::Unbuildable)
}

fn bounds<'a>(points: impl Iterator<Item = &'a Point>) -> (Point, Point) {
    points.fold(((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY)), |(a, b), &p| {
        ((a.0.min(p.0), a.1.min(p.1)), (b.0.max(p.0), b.1.max(p.1)))
    })
}

fn edges(l: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    (0..l.len()).map(|k| (l[k], l[(k + 1) % l.len()]))
}

/// Whether p is inside one loop, by the even-odd rule a sketch's profiles use.
fn inside_loop(l: &[Point], p: Point) -> bool {
    let mut odd = false;
    for (a, b) in edges(l) {
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            odd = !odd;
        }
    }
    odd
}

/// Whether p is inside the loops, by the even-odd rule a sketch's profiles use.
fn inside(loops: &[Vec<Point>], p: Point) -> bool {
    let mut odd = false;
    for l in loops {
        if inside_loop(l, p) {
            odd = !odd;
        }
    }
    odd
}

/// The loops with outer ones counter-clockwise and holes clockwise, by how deep they are nested.
fn oriented(loops: &[Vec<Point>]) -> Loops {
    loops
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let depth = loops.iter().enumerate().filter(|(j, o)| *j != i && inside(std::slice::from_ref(*o), l[0])).count();
            let mut l = l.clone();
            if (area(&l) > 0.0) != (depth % 2 == 0) {
                l.reverse();
            }
            l
        })
        .collect()
}

fn to_segment(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-18)).clamp(0.0, 1.0);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

fn to_triangle(p: Point, t: &Triangle) -> f64 {
    let side = |a: Point, b: Point| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
    // A wall seen edge-on has no inside: only its edges count.
    if area(t).abs() > 1e-9 && (s.iter().all(|&x| x >= 0.0) || s.iter().all(|&x| x <= 0.0)) {
        return 0.0;
    }
    edges(t).map(|(a, b)| to_segment(p, a, b)).fold(f64::INFINITY, f64::min)
}

/// The square of `to_segment`, to within rounding: where `hypot` is a function of its own this is
/// far cheaper, and enough to tell which distances are worth working out.
fn square_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-18)).clamp(0.0, 1.0);
    let (x, y) = (p.0 - a.0 - t * dx, p.1 - a.1 - t * dy);
    x * x + y * y
}

/// The square of `to_triangle`, to within rounding.
fn square_to_triangle(p: Point, t: &Triangle) -> f64 {
    let side = |a: Point, b: Point| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let [a, b, c] = *t;
    let (r, s, q) = (side(a, b), side(b, c), side(c, a));
    // The three add up to twice the triangle's area.
    if (r + s + q).abs() > 2e-9 && ((r >= 0.0 && s >= 0.0 && q >= 0.0) || (r <= 0.0 && s <= 0.0 && q <= 0.0)) {
        return 0.0;
    }
    square_to_segment(p, a, b).min(square_to_segment(p, b, c)).min(square_to_segment(p, c, a))
}

/// Room for the rounding between a square and the distance itself.
const ROUNDING: f64 = 1e-9;

/// The outlines of everything within `level` of the triangles, as far as it matters to a
/// footprint in `near`: the distance is sampled on a grid of `cell` and its contour traced
/// (marching squares), so the loops never cross or share a point. `None` when `work` runs out.
fn within(raised: &[Triangle], near: (Point, Point), level: f64, cell: f64, work: &mut Work) -> Option<Loops> {
    let (lo, hi) = bounds(raised.iter().flatten());
    let pad = level + 2.0 * cell;
    let x0 = (near.0.0 - 1.0 - cell).max(lo.0 - pad);
    let y0 = (near.0.1 - 1.0 - cell).max(lo.1 - pad);
    let x1 = (near.1.0 + 1.0 + cell).min(hi.0 + pad);
    let y1 = (near.1.1 + 1.0 + cell).min(hi.1 + pad);
    if x1 <= x0 || y1 <= y0 {
        return Some(Vec::new());
    }
    // Off the round numbers parts are drawn to, so no sample falls on the contour.
    let origin = (x0 - 0.317 * cell, y0 - 0.317 * cell);
    let nx = ((x1 - origin.0) / cell).ceil() as usize + 2;
    let ny = ((y1 - origin.1) / cell).ceil() as usize + 2;
    let grid = Grid { origin, cell, nx, ny, far: level + cell, deep: level - 2.0 * cell };
    let (at, far) = (|i: usize, j: usize| grid.at(i, j), grid.far);
    work.spend(nx * ny, NODE_FUEL)?;
    let mut d = vec![far; nx * ny];
    let all: Vec<usize> = (0..raised.len()).collect();
    grid.measure(&mut d, (0, nx), (0, ny), raised, &all, work)?;
    // The grid's border counts as outside, so every contour closes.
    for i in 0..nx {
        for j in 0..ny {
            if i == 0 || j == 0 || i == nx - 1 || j == ny - 1 {
                d[i * ny + j] = d[i * ny + j].max(far);
            }
        }
    }
    // Segments from one grid edge to another, with the inside on their left. A grid edge is its
    // lower node and its direction.
    let mut next: BTreeMap<usize, usize> = BTreeMap::new();
    for i in 0..nx - 1 {
        for j in 0..ny - 1 {
            let k = i * ny + j;
            let corner = [k, k + ny, k + ny + 1, k + 1];
            let edge = [2 * k, 2 * (k + ny) + 1, 2 * (k + 1), 2 * k + 1];
            let is_in = corner.map(|c| d[c] <= level);
            let exits: Vec<usize> = (0..4).filter(|&s| is_in[s] && !is_in[(s + 1) % 4]).collect();
            // Two opposite corners inside: joined when the middle of the cell is inside too.
            let turn = if exits.len() == 2 && corner.iter().map(|&c| d[c]).sum::<f64>() / 4.0 > level { 3 } else { 1 };
            for s in exits {
                let entry = (1..4).map(|step| (s + step * turn) % 4).find(|&e| !is_in[e] && is_in[(e + 1) % 4]);
                if let Some(e) = entry {
                    next.insert(edge[s], edge[e]);
                }
            }
        }
    }
    let crossing = |id: usize| -> Point {
        let (k, up) = (id / 2, id % 2 == 1);
        let other = if up { k + 1 } else { k + ny };
        let (a, b) = (at(k / ny, k % ny), at(other / ny, other % ny));
        let f = (level - d[k]) / (d[other] - d[k]);
        (a.0 + f * (b.0 - a.0), a.1 + f * (b.1 - a.1))
    };
    let mut loops = Vec::new();
    while let Some((&start, _)) = next.first_key_value() {
        let mut ring = Vec::new();
        let mut id = start;
        while let Some(to) = next.remove(&id) {
            ring.push(crossing(id));
            id = to;
        }
        let ring = simplified(&ring, 0.02, work)?;
        if ring.len() >= 3 && area(&ring).abs() > 1e-6 {
            loops.push(ring);
        }
    }
    Some(loops)
}

/// The points the distance to the raised triangles is sampled at.
struct Grid {
    origin: Point,
    cell: f64,
    /// Points along u, and along v; point (i, j) is number `i * ny + j`.
    nx: usize,
    ny: usize,
    /// Distances from here on are all the same: no contour passes there.
    far: f64,
    /// Points nearer than this are well inside, where no contour passes either.
    deep: f64,
}

impl Grid {
    fn at(&self, i: usize, j: usize) -> Point {
        (self.origin.0 + i as f64 * self.cell, self.origin.1 + j as f64 * self.cell)
    }

    /// Lowers `d` to the distance from the nearest triangle at each point of the block `is` by `js`
    /// (from, up to) where that is between `deep` and `far`; under `deep` it is only some distance
    /// under it. Beside the grid's border, where a contour is closed off, that distance shapes the
    /// contour: there it is the one to the first of the triangles that near. `close` are the
    /// triangles that can be the nearest to a point of the block, in order. The block is quartered,
    /// and each quarter keeps only those that can still be the nearest in it, so a detailed part
    /// costs little more than the length of its contour. `None` when `work` runs out.
    fn measure(&self, d: &mut [f64], is: (usize, usize), js: (usize, usize), raised: &[Triangle], close: &[usize], work: &mut Work) -> Option<()> {
        let (ni, nj) = (is.1 - is.0, js.1 - js.0);
        if ni == 0 || nj == 0 {
            return Some(());
        }
        let (a, b) = (self.at(is.0, js.0), self.at(is.1 - 1, js.1 - 1));
        let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        // No point of the block is farther than this from its middle.
        let reach = (b.0 - a.0).hypot(b.1 - a.1) / 2.0 + 1e-9;
        work.spend(close.len(), DISTANCE_FUEL)?;
        let from: Vec<f64> = close.iter().map(|&t| square_to_triangle(middle, &raised[t]).sqrt()).collect();
        let nearest = from.iter().copied().fold(f64::INFINITY, f64::min);
        if nearest - reach > self.far {
            return Some(());
        }
        let border = is.0 <= 1 || js.0 <= 1 || is.1 + 1 >= self.nx || js.1 + 1 >= self.ny;
        let first_deep = border && nearest - reach < self.deep;
        if nearest + reach < self.deep && !first_deep {
            for i in is.0..is.1 {
                d[i * self.ny + js.0..i * self.ny + js.1].fill(0.0);
            }
            return Some(());
        }
        let most = (nearest + 2.0 * reach).max(if first_deep { self.deep + reach } else { 0.0 }).min(self.far + reach);
        let close: Vec<usize> = close.iter().zip(&from).filter(|&(_, &f)| f <= most).map(|(&t, _)| t).collect();
        if ni <= LEAF && nj <= LEAF {
            for i in is.0..is.1 {
                for j in js.0..js.1 {
                    let (p, k) = (self.at(i, j), i * self.ny + j);
                    for &t in &close {
                        if d[k] < self.deep {
                            break;
                        }
                        work.spend(1, DISTANCE_FUEL)?;
                        if square_to_triangle(p, &raised[t]) > d[k] * d[k] * (1.0 + ROUNDING) {
                            continue;
                        }
                        d[k] = d[k].min(to_triangle(p, &raised[t]));
                    }
                }
            }
            return Some(());
        }
        let (i, j) = (is.0 + ni.div_ceil(2), js.0 + nj.div_ceil(2));
        for is in [(is.0, i), (i, is.1)] {
            for js in [(js.0, j), (j, js.1)] {
                self.measure(d, is, js, raised, &close, work)?;
            }
        }
        Some(())
    }
}

/// A closed ring without the points within `tol` of the line between those kept (Douglas-Peucker).
/// `None` when `work` runs out.
fn simplified(ring: &[Point], tol: f64, work: &mut Work) -> Option<Vec<Point>> {
    fn split(p: &[Point], tol: f64, out: &mut Vec<Point>, work: &mut Work) -> Option<()> {
        work.spend(p.len(), NODE_FUEL)?;
        let (a, b) = (p[0], p[p.len() - 1]);
        let (mut worst, mut at) = (0.0, 0);
        for (k, &q) in p.iter().enumerate().take(p.len() - 1).skip(1) {
            if square_to_segment(q, a, b) < worst * worst * (1.0 - ROUNDING) {
                continue;
            }
            let off = to_segment(q, a, b);
            if off > worst {
                (worst, at) = (off, k);
            }
        }
        if worst > tol {
            split(&p[..=at], tol, out, work)?;
            split(&p[at..], tol, out, work)?;
        } else {
            out.push(a);
        }
        Some(())
    }
    if ring.len() < 4 {
        return Some(ring.to_vec());
    }
    let gap = |p: Point| (p.0 - ring[0].0).hypot(p.1 - ring[0].1);
    let far = (1..ring.len()).max_by(|&a, &b| gap(ring[a]).total_cmp(&gap(ring[b]))).unwrap_or(1);
    let mut out = Vec::new();
    split(&ring[..=far], tol, &mut out, work)?;
    let back: Vec<Point> = ring[far..].iter().chain(&ring[..1]).copied().collect();
    split(&back, tol, &mut out, work)?;
    Some(out)
}

/// A loop without its edges shorter than `SHORT`.
fn welded(l: &[Point]) -> Vec<Point> {
    let short = |a: Point, b: Point| (a.0 - b.0).hypot(a.1 - b.1) < SHORT;
    let mut out: Vec<Point> = Vec::with_capacity(l.len());
    for &p in l {
        if out.last().is_none_or(|&q| !short(p, q)) {
            out.push(p);
        }
    }
    while out.len() > 1 && short(out[0], out[out.len() - 1]) {
        out.pop();
    }
    out
}

/// Whether a corner comes within `CLEAR` of an edge it is not an end of. What the footprint
/// already had that close is its own.
fn pinched(loops: &[Vec<Point>], subject: &[Vec<Point>]) -> bool {
    let close = |p: Point, a: Point, b: Point| square_to_segment(p, a, b) < CLEAR * CLEAR * (1.0 + ROUNDING) && to_segment(p, a, b) < CLEAR;
    let own = |p: Point| subject.iter().flatten().any(|&q| q == p);
    loops.iter().flatten().any(|&p| {
        loops.iter().flat_map(|l| edges(l)).any(|(a, b)| p != a && p != b && close(p, a, b) && !(own(p) && own(a) && own(b)))
    })
}

/// Where segments ab and cd cross, as the share of the way along each.
fn crossing(a: Point, b: Point, c: Point, d: Point) -> Option<(f64, f64)> {
    let (r, s) = ((b.0 - a.0, b.1 - a.1), (d.0 - c.0, d.1 - c.1));
    let den = r.0 * s.1 - r.1 * s.0;
    if den.abs() < 1e-12 {
        return None;
    }
    let q = (c.0 - a.0, c.1 - a.1);
    let (t, u) = ((q.0 * s.1 - q.1 * s.0) / den, (q.0 * r.1 - q.1 * r.0) / den);
    (t > 0.0 && t < 1.0 && u > 0.0 && u < 1.0).then_some((t, u))
}

/// Whether the two sets of loops neither cross nor hold one another.
fn apart(a: &[Vec<Point>], b: &[Vec<Point>]) -> bool {
    a.iter().all(|x| !inside(b, x[0]))
        && b.iter().all(|y| !inside(a, y[0]))
        && a.iter().all(|x| b.iter().all(|y| edges(x).all(|(p, q)| edges(y).all(|(r, s)| crossing(p, q, r, s).is_none()))))
}

/// `subject` less `keep`, both oriented: every edge is split where they cross, the subject's pieces outside `keep` and `keep`'s pieces inside the subject (reversed) are
/// kept, and joined end to end. `None` if they do not close up.
fn subtract(subject: &[Vec<Point>], keep: &[Vec<Point>]) -> Option<Loops> {
    let mut points: Vec<Point> = Vec::new();
    let mut ids = |loops: &[Vec<Point>]| -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for l in loops {
            let base = points.len();
            points.extend_from_slice(l);
            out.extend((0..l.len()).map(|k| (base + k, base + (k + 1) % l.len())));
        }
        out
    };
    let (se, ke) = (ids(subject), ids(keep));
    let mut s_cuts: Vec<Vec<(f64, usize)>> = vec![Vec::new(); se.len()];
    let mut k_cuts: Vec<Vec<(f64, usize)>> = vec![Vec::new(); ke.len()];
    for (i, &(a, b)) in se.iter().enumerate() {
        for (j, &(c, d)) in ke.iter().enumerate() {
            if let Some((t, u)) = crossing(points[a], points[b], points[c], points[d]) {
                let (p, q) = (points[a], points[b]);
                points.push((p.0 + t * (q.0 - p.0), p.1 + t * (q.1 - p.1)));
                s_cuts[i].push((t, points.len() - 1));
                k_cuts[j].push((u, points.len() - 1));
            }
        }
    }
    let mut next: BTreeMap<usize, usize> = BTreeMap::new();
    for (set, cuts, other, of_keep) in [(&se, &mut s_cuts, keep, false), (&ke, &mut k_cuts, subject, true)] {
        for (&(a, b), cut) in set.iter().zip(cuts.iter_mut()) {
            cut.sort_by(|x, y| x.0.total_cmp(&y.0));
            let chain: Vec<usize> = std::iter::once(a).chain(cut.iter().map(|c| c.1)).chain(std::iter::once(b)).collect();
            for w in chain.windows(2) {
                let (p, q) = (points[w[0]], points[w[1]]);
                if inside(other, ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0)) == of_keep {
                    let (from, to) = if of_keep { (w[1], w[0]) } else { (w[0], w[1]) };
                    if next.insert(from, to).is_some() {
                        return None;
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    while let Some((&start, _)) = next.first_key_value() {
        let mut ring = Vec::new();
        let mut id = start;
        loop {
            ring.push(points[id]);
            id = next.remove(&id)?;
            if id == start {
                break;
            }
        }
        out.push(ring);
    }
    Some(out)
}

/// A loop's area, positive counter-clockwise.
pub fn area(l: &[Point]) -> f64 {
    let n = l.len();
    (0..n).map(|k| l[k].0 * l[(k + 1) % n].1 - l[(k + 1) % n].0 * l[k].1).sum::<f64>() / 2.0
}

/// How many separate regions the loops make: one per counter-clockwise (outer) loop.
#[cfg(test)]
pub fn regions(loops: &[Vec<Point>]) -> usize {
    loops.iter().filter(|l| area(l) > 0.0).count()
}

/// Splits loops into drawable regions by the even-odd nesting rule a sketch uses: each region is
/// one outer loop with its direct holes. A sketch extruded per region makes one body per region,
/// so each body's history can be removed without touching another body built by the same feature.
pub fn grouped(loops: &[Vec<Point>]) -> Vec<Loops> {
    let depth: Vec<usize> = loops
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let p = interior_point(l);
            loops.iter().enumerate().filter(|(j, o)| *j != i && inside(std::slice::from_ref(*o), p)).count()
        })
        .collect();
    let mut groups: Vec<Loops> = Vec::new();
    let mut which = vec![usize::MAX; loops.len()];
    for (i, l) in loops.iter().enumerate() {
        if depth[i].is_multiple_of(2) {
            which[i] = groups.len();
            groups.push(vec![l.clone()]);
        }
    }
    for (i, l) in loops.iter().enumerate() {
        if depth[i].is_multiple_of(2) {
            continue;
        }
        let p = interior_point(l);
        let parent = loops
            .iter()
            .enumerate()
            .filter(|(j, o)| depth[*j].is_multiple_of(2) && inside(std::slice::from_ref(*o), p))
            .min_by(|(_, a), (_, b)| area(a).abs().total_cmp(&area(b).abs()))
            .map(|(j, _)| j);
        if let Some(j) = parent {
            groups[which[j]].push(l.clone());
        }
    }
    groups
}

/// A point strictly inside a simple loop: just inside the middle of an edge, away from a vertex.
fn interior_point(l: &[Point]) -> Point {
    let (mut x0, mut x1, mut y0, mut y1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for &p in l {
        (x0, x1, y0, y1) = (x0.min(p.0), x1.max(p.0), y0.min(p.1), y1.max(p.1));
    }
    let u = if area(l) >= 0.0 { 1.0 } else { -1.0 };
    for &eps in &[1e-4, 1e-3, 1e-2] {
        let step = eps * (x1 - x0).max(y1 - y0).max(1.0);
        for (a, b) in edges(l) {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = dx.hypot(dy);
            if len == 0.0 {
                continue;
            }
            let p = ((a.0 + b.0) / 2.0 - u * dy / len * step, (a.1 + b.1) / 2.0 + u * dx / len * step);
            if inside_loop(l, p) {
                return p;
            }
        }
    }
    ((x0 + x1) / 2.0, (y0 + y1) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    const C: [f64; 3] = [0.0, 0.0, 10.0];
    const N: [f64; 3] = [0.0, 0.0, 1.0];
    const E1: [f64; 3] = [1.0, 0.0, 0.0];
    const E2: [f64; 3] = [0.0, 1.0, 0.0];

    fn rect(u0: f64, v0: f64, u1: f64, v1: f64) -> Vec<Point> {
        vec![(u0, v0), (u1, v0), (u1, v1), (u0, v1)]
    }

    /// A 60 x 40 face at z = 10 on a block, and the boxes standing on it as (u0, v0, u1, v1, height).
    fn raised(bosses: &[(f64, f64, f64, f64, f64)]) -> Vec<Triangle> {
        let mut meshes = vec![cuboid([-30.0, -20.0, 0.0], [30.0, 20.0, 10.0])];
        for &(u0, v0, u1, v1, h) in bosses {
            meshes.push(cuboid([u0, v0, 10.0], [u1, v1, 10.0 + h]));
        }
        above(&Mesh::merged(&meshes), C, N, E1, E2, 0.02)
    }

    fn face() -> Loops {
        vec![rect(-30.0, -20.0, 30.0, 20.0)]
    }

    /// The mask with all the work a run has.
    fn mask(footprint: &[Vec<Point>], raised: &[Triangle], r: f64) -> Mask {
        super::mask(footprint, raised, r, &mut Work::new(Work::PER_RUN))
    }

    /// `n` by `m` domes of the diameter `d` on a face `w` by `h`, `k` triangles round each and
    /// `k / 4` up it.
    fn domes((n, m): (usize, usize), d: f64, (w, h): (f64, f64), k: usize) -> Vec<Triangle> {
        let mut out = Vec::new();
        for (i, j) in (0..n).flat_map(|i| (0..m).map(move |j| (i, j))) {
            let c = (w * ((i as f64 + 0.5) / n as f64 - 0.5), h * ((j as f64 + 0.5) / m as f64 - 0.5));
            let at = |a: usize, b: usize| {
                let (turn, up) = (std::f64::consts::TAU * a as f64 / k as f64, std::f64::consts::FRAC_PI_2 * b as f64 / (k / 4) as f64);
                (c.0 + d / 2.0 * up.cos() * turn.cos(), c.1 + d / 2.0 * up.cos() * turn.sin())
            };
            for (a, b) in (0..k).flat_map(|a| (0..k / 4).map(move |b| (a, b))) {
                out.push([at(a, b), at(a + 1, b), at(a + 1, b + 1)]);
                out.push([at(a, b), at(a + 1, b + 1), at(a, b + 1)]);
            }
        }
        out
    }

    /// The kept loops, or a panic naming the other outcome.
    fn kept(m: Mask) -> Loops {
        match m {
            Mask::Keep(l) => l,
            other => panic!("expected kept loops, got {other:?}"),
        }
    }

    fn to_segment(p: Point, a: Point, b: Point) -> f64 {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-18)).clamp(0.0, 1.0);
        (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
    }

    /// The distance from p to a rectangle (0 inside it).
    fn to_box(p: Point, u0: f64, v0: f64, u1: f64, v1: f64) -> f64 {
        (u0 - p.0).max(p.0 - u1).max(0.0).hypot((v0 - p.1).max(p.1 - v1).max(0.0))
    }

    /// Loops a sketch can take: three points or more each, and no edge crossing or touching another
    /// except the next one at their shared point.
    fn valid(loops: &[Vec<Point>]) {
        let edges: Vec<(usize, usize, Point, Point)> =
            loops.iter().enumerate().flat_map(|(l, ring)| (0..ring.len()).map(move |k| (l, k, ring[k], ring[(k + 1) % ring.len()]))).collect();
        for ring in loops {
            assert!(ring.len() >= 3 && area(ring).abs() > 0.5, "{ring:?}");
        }
        for &(l, k, a, b) in &edges {
            for &(m, j, c, d) in &edges {
                let n = loops[l].len();
                if l == m && (j == k || j == (k + 1) % n || (j + 1) % n == k) {
                    continue;
                }
                assert!(to_segment(a, c, d) > 0.01, "vertex {a:?} touches {c:?}-{d:?}");
                let side = |p: Point, q: Point, s: Point| (q.0 - p.0) * (s.1 - p.1) - (q.1 - p.1) * (s.0 - p.0);
                assert!(!(side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0), "{a:?}-{b:?} crosses {c:?}-{d:?}");
            }
        }
    }

    fn total(loops: &[Vec<Point>]) -> f64 {
        loops.iter().map(|l| area(l)).sum()
    }

    #[test]
    fn only_what_rises_above_the_face_is_raised() {
        assert!(raised(&[]).is_empty());
        let r = raised(&[(-5.0, -5.0, 5.0, 5.0, 6.0)]);
        assert!(!r.is_empty());
        assert!(r.iter().flatten().all(|&p| to_box(p, -5.0, -5.0, 5.0, 5.0) < 1e-9), "{r:?}");
        // A mesh shifted onto the body's exact box is taken where it really is.
        let mut shifted = cuboid([-30.0, -20.0, 0.0], [30.0, 20.0, 10.0]);
        shifted.translate([0.0, 0.0, 0.3]);
        assert!(above(&shifted, C, N, E1, E2, 0.02).is_empty());
    }

    #[test]
    fn a_plain_face_keeps_its_footprint_exactly() {
        let footprint = vec![rect(-30.0, -20.0, 30.0, 20.0), vec![(-5.0, -5.0), (-5.0, 5.0), (5.0, 5.0), (5.0, -5.0)]];
        assert_eq!(kept(mask(&footprint, &raised(&[]), 4.0)), footprint);
        // Raised geometry farther from the footprint than the layer changes nothing either.
        assert_eq!(kept(mask(&footprint, &raised(&[(40.0, 0.0, 45.0, 5.0, 6.0)]), 4.0)), footprint);
    }

    #[test]
    fn a_boss_keeps_its_footprint_grown_by_the_layer_out_of_the_flat_area() {
        let got = kept(mask(&face(), &raised(&[(-5.0, -5.0, 5.0, 5.0, 6.0)]), 4.0));
        valid(&got);
        assert_eq!((got.len(), regions(&got)), (2, 1));
        assert_eq!(got[0], face()[0]);
        let reach = 4.0 + MARGIN + contour_error(cell_size(60.0, 4.0));
        for &p in &got[1] {
            let d = to_box(p, -5.0, -5.0, 5.0, 5.0);
            assert!((4.0..reach + 0.02).contains(&d), "{p:?} is {d} from the boss, reach {reach}");
        }
        for k in 0..got[1].len() {
            let (a, b) = (got[1][k], got[1][(k + 1) % got[1].len()]);
            for s in 0..=4 {
                let t = s as f64 / 4.0;
                let p = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
                let d = to_box(p, -5.0, -5.0, 5.0, 5.0);
                assert!(d >= 4.0, "edge {a:?}-{b:?} comes {d} from the boss");
            }
        }
        // 100 + 40 reach + pi reach^2 is kept back.
        let kept_back = 100.0 + 40.0 * reach + std::f64::consts::PI * reach * reach;
        assert!((total(&got) - (2400.0 - kept_back)).abs() < 8.0, "{} against {kept_back}", 2400.0 - total(&got));
    }

    #[test]
    fn the_face_outlines_own_hole_round_a_boss_gives_way_to_the_wider_one() {
        let footprint = vec![rect(-30.0, -20.0, 30.0, 20.0), vec![(-5.0, -5.0), (-5.0, 5.0), (5.0, 5.0), (5.0, -5.0)]];
        let got = kept(mask(&footprint, &raised(&[(-5.0, -5.0, 5.0, 5.0, 6.0)]), 4.0));
        valid(&got);
        assert_eq!(got.len(), 2);
        assert!(area(&got[1]) < -250.0);
    }

    #[test]
    fn a_thin_layer_on_a_big_face_is_still_kept_whole() {
        let face = vec![rect(-200.0, -150.0, 200.0, 150.0)];
        let got = kept(mask(&face, &raised(&[(-5.0, -0.1, 5.0, 0.1, 6.0)]), 1.0));
        valid(&got);
        assert_eq!(got.len(), 2);
        let reach = 1.0 + MARGIN + contour_error(cell_size(400.0, 1.0));
        for k in 0..got[1].len() {
            let (a, b) = (got[1][k], got[1][(k + 1) % got[1].len()]);
            for p in [a, ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)] {
                let d = to_box(p, -5.0, -0.1, 5.0, 0.1);
                assert!((1.0..reach + 0.02).contains(&d), "{p:?} is {d} from the wall, reach {reach}");
            }
        }
    }

    #[test]
    fn a_face_studded_with_pins_keeps_each_pin_protected() {
        let pins: Vec<_> = (0..12)
            .map(|k| (-22.0 + 14.0 * (k % 4) as f64, -12.0 + 12.0 * (k / 4) as f64))
            .map(|(u, v)| (u, v, u + 1.0, v + 1.0, 3.0))
            .collect();
        // More than the old eight-loop cap: each pin still gets its own hole, for the preflight
        // budget to count rather than silently skipping the face.
        let all = kept(mask(&face(), &raised(&pins), 4.0));
        valid(&all);
        assert_eq!((all.len(), regions(&all)), (pins.len() + 1, 1));
        let few = kept(mask(&face(), &raised(&pins[..3]), 4.0));
        valid(&few);
        assert_eq!(few.len(), 4);
    }

    #[test]
    fn the_sampled_distance_is_the_one_to_the_nearest_triangle_wherever_a_contour_can_pass() {
        let mut boxes = raised(&[(-22.0, -14.0, -8.0, -13.0, 6.0), (-3.0, -9.0, 2.5, 11.0, 3.0), (3.0, 3.0, 3.2, 3.3, 2.0), (21.0, 8.0, 29.0, 19.0, 6.0)]);
        boxes.extend(domes((3, 2), 7.0, (60.0, 40.0), 12));
        for (raised, level, cell) in [(&boxes, 4.3, 0.61), (&boxes, 1.0, 0.3), (&boxes, 9.0, 1.7), (&domes((4, 3), 9.0, (60.0, 40.0), 16), 4.2, 0.47)] {
            let (nx, ny) = ((63.0 / cell) as usize, (43.0 / cell) as usize);
            let grid = Grid { origin: (-31.3, -21.7), cell, nx, ny, far: level + cell, deep: level - 2.0 * cell };
            let mut d = vec![grid.far; nx * grid.ny];
            let all: Vec<usize> = (0..raised.len()).collect();
            grid.measure(&mut d, (0, nx), (0, grid.ny), raised, &all, &mut Work::new(Work::PER_RUN)).unwrap();
            let (mut near, mut deep) = (0, 0);
            for (k, &got) in d.iter().enumerate() {
                let p = grid.at(k / grid.ny, k % grid.ny);
                let plain = raised.iter().map(|t| to_triangle(p, t)).fold(grid.far, f64::min);
                if plain < grid.deep {
                    deep += 1;
                    assert!(got < grid.deep, "{p:?}: {got}, not under {}", grid.deep);
                    if k / ny == 1 || k / ny == nx - 2 || k % ny == 1 || k % ny == ny - 2 {
                        assert_eq!(Some(got), raised.iter().map(|t| to_triangle(p, t)).find(|&d| d < grid.deep), "{p:?}");
                    }
                } else {
                    near += usize::from(plain < grid.far);
                    assert_eq!(got, plain, "{p:?}");
                }
            }
            assert!(near > 100 && deep > 100, "{near} {deep}");
        }
    }

    #[test]
    fn twenty_domes_take_a_small_part_of_a_runs_work() {
        let face = vec![rect(-50.0, -40.0, 50.0, 40.0)];
        let mut work = Work::new(Work::PER_RUN);
        let got = kept(super::mask(&face, &domes((4, 5), 9.0, (100.0, 80.0), 48), 4.0, &mut work));
        valid(&got);
        // The domes of a row are under two layers apart: each row is one band across the face.
        assert_eq!(regions(&got), 5);
        let took = Work::PER_RUN - work.left;
        assert!(took < Work::PER_RUN / 2, "{took}");
    }

    #[test]
    fn a_mask_ends_with_its_work_and_the_faces_of_a_run_share_it() {
        let boss = raised(&[(-5.0, -5.0, 5.0, 5.0, 6.0)]);
        let mut work = Work::new(Work::PER_RUN);
        kept(super::mask(&face(), &boss, 4.0, &mut work));
        let one = Work::PER_RUN - work.left;
        // Enough for one face, and not for the next.
        let mut work = Work::new(one + one / 2);
        kept(super::mask(&face(), &boss, 4.0, &mut work));
        assert!(matches!(super::mask(&face(), &boss, 4.0, &mut work), Mask::TooDetailed));
        // Wherever it runs out, it never takes more than it was given.
        for share in 0..20 {
            let mut work = Work::new(one * share / 20);
            assert!(matches!(super::mask(&face(), &boss, 4.0, &mut work), Mask::TooDetailed), "{share}");
        }
        // A face with nothing rising from it takes none.
        assert_eq!(kept(super::mask(&face(), &[], 4.0, &mut Work::new(0))), face());
        // The same triangle over and over cannot be told apart: the run ends in a refusal, and soon.
        let many: Vec<Triangle> = boss.iter().copied().cycle().take(200_000).collect();
        assert!(matches!(mask(&face(), &many, 4.0), Mask::TooDetailed));
    }

    #[test]
    fn a_boss_lower_than_the_support_plane_is_protected_too() {
        for height in [1.0, 4.0] {
            let got = kept(mask(&face(), &raised(&[(-5.0, -5.0, 5.0, 5.0, height)]), 4.0));
            assert_eq!(got.len(), 2, "height {height}");
        }
    }

    #[test]
    fn nothing_is_left_of_a_footprint_that_is_all_protected() {
        assert!(matches!(mask(&[rect(-8.0, -8.0, 8.0, 8.0)], &raised(&[(-5.0, -5.0, 5.0, 5.0, 6.0)]), 4.0), Mask::Protected));
    }

    #[test]
    fn each_boss_has_its_own_hole_and_close_ones_share_one() {
        let apart = kept(mask(&face(), &raised(&[(-20.0, -4.0, -12.0, 4.0, 6.0), (12.0, -4.0, 20.0, 4.0, 3.0)]), 4.0));
        valid(&apart);
        assert_eq!((apart.len(), regions(&apart)), (3, 1));
        let close = kept(mask(&face(), &raised(&[(-10.0, -4.0, -2.0, 4.0, 6.0), (2.0, -4.0, 10.0, 4.0, 3.0)]), 4.0));
        valid(&close);
        assert_eq!((close.len(), regions(&close)), (2, 1));
    }

    #[test]
    fn a_wall_beside_the_face_leaves_a_protected_band_along_that_edge() {
        let got = kept(mask(&face(), &raised(&[(30.0, -20.0, 33.0, 20.0, 6.0)]), 4.0));
        valid(&got);
        assert_eq!(got.len(), 1);
        let max_u = got[0].iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        assert!((25.6..=25.8).contains(&max_u), "{max_u}");
        assert!((total(&got) - 55.77 * 40.0).abs() < 20.0, "{}", total(&got));
    }

    #[test]
    fn a_boss_near_the_edge_notches_the_boundary_and_a_wall_across_splits_it() {
        let notched = kept(mask(&face(), &raised(&[(20.0, 10.0, 28.0, 18.0, 6.0)]), 4.0));
        valid(&notched);
        assert_eq!((notched.len(), regions(&notched)), (1, 1));
        assert!(total(&notched) < 2400.0 - 150.0 && total(&notched) > 2400.0 - 260.0, "{}", total(&notched));
        let split = kept(mask(&face(), &raised(&[(-1.0, -25.0, 1.0, 25.0, 6.0)]), 4.0));
        valid(&split);
        assert_eq!((split.len(), regions(&split)), (2, 2));
        assert!(split.iter().flatten().all(|p| p.0.abs() >= 5.0));
    }

    #[test]
    fn a_ring_wall_leaves_the_floor_inside_it_as_its_own_region() {
        let ring = [(-15.0, -12.0, 15.0, -10.0, 5.0), (-15.0, 10.0, 15.0, 12.0, 5.0), (-15.0, -10.0, -13.0, 10.0, 5.0), (13.0, -10.0, 15.0, 10.0, 5.0)];
        let got = kept(mask(&face(), &raised(&ring), 4.0));
        valid(&got);
        assert_eq!((got.len(), regions(&got)), (3, 2));
        assert!(total(&got) > 0.0);
    }

    #[test]
    fn loops_group_into_even_odd_regions_for_separate_extrusions() {
        let outer = rect(0.0, 0.0, 10.0, 10.0);
        let hole = vec![(2.0, 2.0), (2.0, 4.0), (4.0, 4.0), (4.0, 2.0)];
        let island = rect(2.5, 2.5, 3.5, 3.5);
        let apart = rect(20.0, 0.0, 30.0, 10.0);
        let groups = grouped(&[outer.clone(), hole, island.clone(), apart.clone()]);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].len(), 2);
        assert_eq!(groups[0][0], outer);
        assert_eq!(groups[1], vec![island]);
        assert_eq!(groups[2], vec![apart]);
        // Winding does not matter to the sketch's even-odd nesting.
        let same_winding = vec![(2.0, 2.0), (4.0, 2.0), (4.0, 4.0), (2.0, 4.0)];
        let one = grouped(&[outer, same_winding]);
        assert_eq!((one.len(), one[0].len()), (1, 2));
    }

    #[test]
    fn a_boss_anywhere_about_the_edges_and_corners_gives_loops_a_sketch_can_take() {
        // In steps that put it flush with, just the layer from, and past the face's edges.
        let reach = 4.0 + MARGIN + contour_error(cell_size(60.0, 4.0));
        for i in 0..40 {
            let (u, v) = (14.0 + 0.5 * i as f64, -2.0 + 0.55 * i as f64);
            let got = kept(mask(&face(), &raised(&[(u, v, u + 8.0, v + 8.0, 6.0)]), 4.0));
            assert!(!got.is_empty(), "boss at ({u}, {v})");
            valid(&got);
            // Nothing kept comes nearer the boss than the layer, and no more than the grid's bound
            // is lost.
            let kept_back = 2400.0 - total(&got);
            let most = 64.0 + 32.0 * (reach + 0.1) + std::f64::consts::PI * (reach + 0.1) * (reach + 0.1);
            assert!((0.0..=most).contains(&kept_back), "boss at ({u}, {v}): {kept_back} over {most}");
            assert!(got.iter().flatten().all(|&p| to_box(p, u, v, u + 8.0, v + 8.0) >= 4.0 - 1e-6), "boss at ({u}, {v})");
        }
        for gap in [0.0, 4.0, 4.05, 4.1, 4.2] {
            let got = kept(mask(&face(), &raised(&[(30.0 - gap - 8.0, -4.0, 30.0 - gap, 4.0, 6.0)]), 4.0));
            assert!(!got.is_empty(), "gap {gap}");
            valid(&got);
        }
    }

    #[test]
    fn a_coarse_grid_contour_never_comes_closer_than_the_layer() {
        // 6000 mm across with a 3 mm layer caps the grid at 6 mm cells: a tiny square boss between
        // samples must still keep its whole 3 mm collar out of the flattened footprint.
        let footprint = vec![rect(-3000.0, -3000.0, 3000.0, 3000.0)];
        let r = 3.0;
        let boss = (10.03, -7.07, 10.13, -6.97, 6.0);
        let cell = cell_size(6000.0, r);
        assert_eq!((cell, MOST_CELLS), (6.0, 1000.0));
        let Mask::Keep(got) = mask(&footprint, &raised(&[boss]), r) else { panic!("expected kept loops") };
        valid(&got);
        assert_eq!((got.len(), regions(&got)), (2, 1));
        let far = r + MARGIN + contour_error(cell);
        let hole = got.iter().find(|l| area(l) < 0.0).expect("a hole round the boss");
        let mut nearest = f64::INFINITY;
        for k in 0..hole.len() {
            let (a, b) = (hole[k], hole[(k + 1) % hole.len()]);
            for s in 0..=8 {
                let t = s as f64 / 8.0;
                let p = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
                let d = to_box(p, boss.0, boss.1, boss.2, boss.3);
                nearest = nearest.min(d);
                assert!(d >= r, "{p:?} is {d} from the tiny boss, under {r}");
                assert!(d <= far + contour_error(cell), "{p:?} is {d} from the tiny boss, past the bound");
            }
        }
        assert!(nearest >= r && nearest < far + contour_error(cell), "{nearest}");
    }
}
