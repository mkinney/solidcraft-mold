//! The part as triangles (from `model.mesh`), and what the molds need to know from them, worked
//! out here instead of by asking SolidCraft point by point: where each column through the part
//! goes in and out, how far out the part reaches in each direction and at what height, and how
//! much of its surface has too little draft. No host calls: tested natively.

use crate::plan::Frame;
use serde_json::Value;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug)]
pub struct Mesh {
    pub points: Vec<[f64; 3]>,
    pub triangles: Vec<[usize; 3]>,
    /// Uniform shift `host::part_mesh` applied to bring the tessellation's bounding box in line
    /// with the body's exact box; true model coordinates are `points - shift`.
    pub shift: [f64; 3],
}

impl Mesh {
    pub fn from_reply(m: &Value) -> Option<Mesh> {
        let points: Vec<[f64; 3]> = m["positions"]
            .as_array()?
            .iter()
            .map(|p| Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?, p.get(2)?.as_f64()?]))
            .collect::<Option<_>>()?;
        let triangles: Vec<[usize; 3]> = m["triangles"]
            .as_array()?
            .iter()
            .map(|t| {
                let a = [t.get(0)?.as_u64()? as usize, t.get(1)?.as_u64()? as usize, t.get(2)?.as_u64()? as usize];
                a.iter().all(|&i| i < points.len()).then_some(a)
            })
            .collect::<Option<_>>()?;
        (!triangles.is_empty()).then_some(Mesh { points, triangles, shift: [0.0; 3] })
    }

    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let mut a = [f64::INFINITY; 3];
        let mut b = [f64::NEG_INFINITY; 3];
        for p in &self.points {
            for i in 0..3 {
                a[i] = a[i].min(p[i]);
                b[i] = b[i].max(p[i]);
            }
        }
        (a, b)
    }

    pub fn translate(&mut self, by: [f64; 3]) {
        for p in &mut self.points {
            for i in 0..3 {
                p[i] += by[i];
            }
        }
        for i in 0..3 {
            self.shift[i] += by[i];
        }
    }

    /// Turns and moves the mesh by a placement: three rows of four, the move last. The points are
    /// then the true ones, so this is no `shift`.
    pub fn place(&mut self, by: &[[f64; 4]; 3]) {
        for p in &mut self.points {
            *p = by.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]);
        }
    }

    /// The mesh grown by `factor` about `centre` (the shrink allowance).
    pub fn scaled(&self, centre: [f64; 3], factor: f64) -> Mesh {
        Mesh {
            points: self.points.iter().map(|p| [0, 1, 2].map(|i| centre[i] + (p[i] - centre[i]) * factor)).collect(),
            triangles: self.triangles.clone(),
            shift: [0.0; 3],
        }
    }

    /// Several meshes as one (several parts in one mold).
    pub fn merged(meshes: &[Mesh]) -> Mesh {
        let mut out = Mesh { points: Vec::new(), triangles: Vec::new(), shift: [0.0; 3] };
        for m in meshes {
            let base = out.points.len();
            out.points.extend_from_slice(&m.points);
            out.triangles.extend(m.triangles.iter().map(|t| t.map(|i| i + base)));
        }
        out
    }

    /// The separate pieces of material, each as a mesh of its own: one body can hold several. The
    /// skin of a closed hollow is no piece.
    pub fn solids(&self) -> Vec<Mesh> {
        let whole = self.signed_volume();
        self.skins().into_iter().filter(|m| m.signed_volume() * whole > 0.0).collect()
    }

    /// How many separate solid pieces it bounds: the connected material pieces, not a hollow
    /// cavity's inward skin (two separate solids in one body count two).
    pub fn solid_pieces(&self) -> usize {
        self.solids().len()
    }

    /// The skins of the closed hollows, each as a mesh of its own: in a mold not yet split, its
    /// cavities. Those that run into each other are one.
    pub fn hollows(&self) -> Vec<Mesh> {
        let whole = self.signed_volume();
        self.skins().into_iter().filter(|m| m.signed_volume() * whole < 0.0).collect()
    }

    /// The connected surfaces, each as a mesh of its own.
    fn skins(&self) -> Vec<Mesh> {
        fn root(up: &mut [usize], mut i: usize) -> usize {
            while up[i] != i {
                up[i] = up[up[i]];
                i = up[i];
            }
            i
        }
        // Points at the same place are one (adding 0.0 makes -0.0 the same as 0.0).
        let mut first = HashMap::new();
        let mut up: Vec<usize> = self.points.iter().enumerate().map(|(i, p)| *first.entry(p.map(|x| (x + 0.0).to_bits())).or_insert(i)).collect();
        for &[a, b, c] in &self.triangles {
            let r = root(&mut up, a);
            for x in [b, c] {
                let s = root(&mut up, x);
                up[s] = r;
            }
        }
        let mut groups: BTreeMap<usize, Vec<[usize; 3]>> = BTreeMap::new();
        for t in &self.triangles {
            groups.entry(root(&mut up, t[0])).or_default().push(*t);
        }
        groups
            .into_values()
            .map(|group| {
                let mut points = Vec::new();
                let mut at = HashMap::new();
                let mut place = |i: usize| {
                    *at.entry(i).or_insert_with(|| {
                        points.push(self.points[i]);
                        points.len() - 1
                    })
                };
                let triangles = group.iter().map(|t| t.map(&mut place)).collect();
                Mesh { points, triangles, shift: self.shift }
            })
            .collect()
    }

    /// The volume inside, less than 0 when the triangles face inward (the skin of a hollow).
    pub fn signed_volume(&self) -> f64 {
        let o = self.points[0];
        self.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| sub(self.points[i], o));
                dot(a, cross(b, c)) / 6.0
            })
            .sum()
    }

    /// How many separate surfaces it has: triangles belong together across an edge that just two of
    /// them share, so surfaces that only touch at a corner or along an edge count apart.
    pub fn pieces(&self) -> usize {
        let whole: Vec<[usize; 3]> = self.triangles.iter().copied().filter(|&[a, b, c]| a != b && b != c && c != a).collect();
        let mut edges: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        for (k, t) in whole.iter().enumerate() {
            for i in 0..3 {
                let (a, b) = (t[i], t[(i + 1) % 3]);
                edges.entry((a.min(b), a.max(b))).or_default().push(k);
            }
        }
        let mut next: Vec<Vec<usize>> = vec![Vec::new(); whole.len()];
        for sharing in edges.values() {
            if let [a, b] = sharing[..] {
                next[a].push(b);
                next[b].push(a);
            }
        }
        let mut seen = vec![false; whole.len()];
        let mut pieces = 0;
        for first in 0..whole.len() {
            if seen[first] {
                continue;
            }
            pieces += 1;
            seen[first] = true;
            let mut todo = vec![first];
            while let Some(k) = todo.pop() {
                for &n in &next[k] {
                    if !seen[n] {
                        seen[n] = true;
                        todo.push(n);
                    }
                }
            }
        }
        pieces
    }

    /// The mesh seen in a frame: (u, v, w) points.
    pub fn local(&self, frame: Frame) -> Mesh {
        Mesh { points: self.points.iter().map(|&p| frame.local(p)).collect(), triangles: self.triangles.clone(), shift: [0.0; 3] }
    }

    /// Area of the faces whose slope to the pull direction is less than `angle` degrees (walls
    /// with too little draft), and the whole area.
    pub fn draft(&self, frame: Frame, angle: f64) -> (f64, f64) {
        let pull = frame.normal();
        let limit = angle.to_radians().sin();
        let (mut low, mut all) = (0.0, 0.0);
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| self.points[i]);
            let n = cross(sub(b, a), sub(c, a));
            let len = dot(n, n).sqrt();
            if len == 0.0 {
                continue;
            }
            let area = len / 2.0;
            all += area;
            if (dot(n, pull) / len).abs() < limit {
                low += area;
            }
        }
        (low, all)
    }
}

/// Finds where vertical lines (along w) cross a mesh already in a frame's (u, v, w) coordinates,
/// with the triangles sorted into a grid of cells across (u, v) so each line only tests the few
/// triangles over it.
pub struct Columns<'a> {
    mesh: &'a Mesh,
    min: [f64; 2],
    cell: [f64; 2],
    n: usize,
    cells: Vec<Vec<u32>>,
    /// The last look round a place ([`Columns::near`]) that met each triangle, and that look's number.
    met: Vec<Cell<u32>>,
    look: Cell<u32>,
    /// The work done looking for level places: a triangle passed over is 1, one worked out is [`WORKED_OUT`].
    work: Cell<usize>,
}

impl<'a> Columns<'a> {
    pub fn new(mesh: &'a Mesh) -> Self {
        let (a, b) = mesh.bounds();
        let n = ((mesh.triangles.len() as f64).sqrt().ceil() as usize).clamp(4, 256);
        let size = [(b[0] - a[0]).max(1e-9), (b[1] - a[1]).max(1e-9)];
        let cell = [size[0] / n as f64, size[1] / n as f64];
        let mut cells = vec![Vec::new(); n * n];
        for (k, t) in mesh.triangles.iter().enumerate() {
            let ps = t.map(|i| mesh.points[i]);
            let lo = [0, 1].map(|j| ps.iter().map(|p| p[j]).fold(f64::INFINITY, f64::min));
            let hi = [0, 1].map(|j| ps.iter().map(|p| p[j]).fold(f64::NEG_INFINITY, f64::max));
            let i0 = (((lo[0] - a[0]) / cell[0]).floor().max(0.0) as usize).min(n - 1);
            let i1 = (((hi[0] - a[0]) / cell[0]).floor().max(0.0) as usize).min(n - 1);
            let j0 = (((lo[1] - a[1]) / cell[1]).floor().max(0.0) as usize).min(n - 1);
            let j1 = (((hi[1] - a[1]) / cell[1]).floor().max(0.0) as usize).min(n - 1);
            for i in i0..=i1 {
                for j in j0..=j1 {
                    cells[i * n + j].push(k as u32);
                }
            }
        }
        let met = vec![Cell::new(0); mesh.triangles.len()];
        Columns { mesh, min: [a[0], a[1]], cell, n, cells, met, look: Cell::new(0), work: Cell::new(0) }
    }

    /// Where the line at (u, v) crosses the surface, lowest first, as in/out pairs: the part's
    /// material along the line. A line through an edge or corner, met twice, counts once; an odd
    /// count (a graze) closes as one run from the first to the last.
    pub fn runs(&self, u: f64, v: f64) -> Vec<(f64, f64)> {
        let i = ((u - self.min[0]) / self.cell[0]).floor();
        let j = ((v - self.min[1]) / self.cell[1]).floor();
        if i < 0.0 || j < 0.0 || i >= self.n as f64 || j >= self.n as f64 {
            return Vec::new();
        }
        let mut hits = Vec::new();
        for &k in &self.cells[i as usize * self.n + j as usize] {
            let [a, b, c] = self.mesh.triangles[k as usize].map(|i| self.mesh.points[i]);
            if let Some(w) = vertical_hit(a, b, c, u, v) {
                hits.push(w);
            }
        }
        hits.sort_by(f64::total_cmp);
        hits.dedup_by(|x, y| (*x - *y).abs() < 1e-7);
        if hits.len() % 2 == 1 {
            return vec![(hits[0], hits[hits.len() - 1])];
        }
        hits.chunks(2).map(|p| (p[0], p[1])).collect()
    }

    /// How many triangles [`Columns::runs`] tries at (u, v).
    pub fn crowd(&self, u: f64, v: f64) -> usize {
        let cell = |x: f64, j: usize| (((x - self.min[j]) / self.cell[j]).max(0.0) as usize).min(self.n - 1);
        self.cells[cell(u, 0) * self.n + cell(v, 1)].len()
    }

    /// The work done so far looking for level places.
    pub fn work(&self) -> usize {
        self.work.get()
    }

    fn worked(&self, by: usize) {
        self.work.set(self.work.get() + by);
    }

    /// The part's lowest triangle over (u, v), and its height there.
    fn lowest(&self, u: f64, v: f64) -> Option<(f64, [[f64; 3]; 3])> {
        let cell = |x: f64, j: usize| Some(((x - self.min[j]) / self.cell[j]).floor()).filter(|&i| i >= 0.0 && i < self.n as f64);
        let over = &self.cells[cell(u, 0)? as usize * self.n + cell(v, 1)? as usize];
        self.worked(over.len());
        over.iter()
            .map(|&k| self.mesh.triangles[k as usize].map(|i| self.mesh.points[i]))
            .filter_map(|t| vertical_hit(t[0], t[1], t[2], u, v).map(|h| (h, t)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// The height of the part's lowest face over (u, v), if all of the circle of `radius` round
    /// there is under that face, level to within `tol`: no wall, step, hole or edge of the part
    /// in the circle, however thin. Worked out on the triangles, not sampled.
    pub fn level_under(&self, u: f64, v: f64, radius: f64, tol: f64) -> Option<f64> {
        let (h, over) = self.lowest(u, v)?;
        // All of a triangle above the face is behind it. One that reaches the face and leaves it is
        // where the face ends: the part's skin goes on up or down from there.
        let level = |t: [[f64; 3]; 3]| {
            let (lo, hi) = heights(&t);
            if lo > h + tol || (lo >= h - tol && hi <= h + tol) || beside(&t, u, v) > radius + 1e-9 {
                return true;
            }
            self.worked(WORKED_OUT);
            heights_in_circle(t, u, v, radius).is_none_or(|(lo, hi)| lo > h + tol || (lo >= h - tol && hi <= h + tol))
        };
        // The one over the middle first, then those close to it: mostly they tell, and cost little.
        (level(over) && [radius / 4.0, radius].iter().all(|&reach| self.near(u, v, reach).all(level))).then_some(h)
    }

    /// The triangles in the cells that the square of half-side `radius` round (u, v) meets, each once.
    fn near(&self, u: f64, v: f64, radius: f64) -> impl Iterator<Item = [[f64; 3]; 3]> + '_ {
        let cell = |x: f64, j: usize| (((x - self.min[j]) / self.cell[j]).floor().max(0.0) as usize).min(self.n - 1);
        let (i0, i1) = (cell(u - radius, 0), cell(u + radius, 0));
        let (j0, j1) = (cell(v - radius, 1), cell(v + radius, 1));
        let look = self.look.get() + 1;
        self.look.set(look);
        (i0..=i1)
            .flat_map(move |i| (j0..=j1).map(move |j| (i, j)))
            .flat_map(|(i, j)| {
                let here = &self.cells[i * self.n + j];
                self.worked(1 + here.len());
                here
            })
            .filter(move |&&k| self.met[k as usize].replace(look) != look)
            .map(|&k| self.mesh.triangles[k as usize].map(|i| self.mesh.points[i]))
    }

    /// A level place ([`Columns::level_under`]) at (u, v), or beside it: away from the nearest end of
    /// the face over (u, v) until the circle is clear of it, a few times over (a corner has two
    /// sides). So a band hardly wider than the circle is found from anywhere under it. None at once
    /// where that face itself slopes. Where, and the face's height.
    pub fn level_near(&self, u: f64, v: f64, radius: f64, tol: f64) -> Option<(f64, f64, f64)> {
        let (mut u, mut v) = (u, v);
        for _ in 0..4 {
            if let Some(h) = self.level_under(u, v, radius, tol) {
                return Some((u, v, h));
            }
            let (h, over) = self.lowest(u, v)?;
            let n = cross(sub(over[1], over[0]), sub(over[2], over[0]));
            if radius * (n[0] * n[0] + n[1] * n[1]).sqrt() > tol * n[2].abs() {
                return None;
            }
            // The way to the nearest edge of a triangle that ends the face, and how far it is: looked
            // for close by first, where none further off can be nearer.
            let mut end = (0.0, 0.0, f64::INFINITY);
            let close = radius / 4.0;
            let further = std::iter::once_with(|| self.near(u, v, radius)).flatten();
            for (t, far) in self.near(u, v, close).map(|t| (t, false)).chain(further.map(|t| (t, true))) {
                if far && end.2 <= close {
                    break;
                }
                let (lo, hi) = heights(&t);
                if lo > h + tol || (lo >= h - tol && hi <= h + tol) || beside(&t, u, v) > end.2.min(radius) {
                    continue;
                }
                self.worked(WORKED_OUT);
                for (p, q) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    let (x, y, dx, dy) = (u - p[0], v - p[1], q[0] - p[0], q[1] - p[1]);
                    let s = ((x * dx + y * dy) / (dx * dx + dy * dy).max(1e-18)).clamp(0.0, 1.0);
                    let (x, y) = (x - s * dx, y - s * dy);
                    let dist = (x * x + y * y).sqrt();
                    if dist < end.2 {
                        end = (x, y, dist);
                    }
                }
            }
            let (du, dv, dist) = end;
            if dist < 1e-6 || dist >= radius {
                return None;
            }
            let by = (radius + 1e-6 - dist) / dist;
            (u, v) = (u + by * du, v + by * dv);
        }
        None
    }

    /// Level places all over the part, looked for from the middles of a grid over it, `step` apart
    /// (more on a part so large that it would be over [`PLACES`] each way), until [`Columns::work`]
    /// reaches `most`. The places are tried far apart from each other, so those found by then are
    /// from all over the part too. With whether every place was tried.
    pub fn level_places(&self, step: f64, radius: f64, tol: f64, most: usize) -> (Vec<(f64, f64, f64)>, bool) {
        let size = self.cell.map(|c| c * self.n as f64);
        let n = size.map(|s| ((s / step).ceil() as usize).clamp(1, PLACES));
        let at = |i: usize, j: usize| self.min[j] + (i as f64 + 0.5) * size[j] / n[j] as f64;
        let all = n[0] * n[1];
        // A prime number of places on each time (more than `all`, so each comes once), about 0.62 of
        // the way round when there are 100 each way.
        let mut found = Vec::new();
        for k in 0..all {
            if self.work() >= most {
                found.sort_by_key(|f: &(usize, _)| f.0);
                return (found.into_iter().map(|f| f.1).collect(), false);
            }
            let place = k * HOP % all;
            found.extend(self.level_near(at(place / n[1], 0), at(place % n[1], 1), radius, tol).map(|p| (place, p)));
        }
        found.sort_by_key(|f| f.0);
        (found.into_iter().map(|f| f.1).collect(), true)
    }
}

/// The most places [`Columns::level_places`] starts from each way.
const PLACES: usize = 100;
/// How many places on it goes each time: a prime over `PLACES` squared.
const HOP: usize = 16_183;
/// What it costs to work out a triangle's heights in a circle, or how near its edges are, against
/// passing it over.
const WORKED_OUT: usize = 10;

/// A triangle's lowest and highest w.
fn heights(t: &[[f64; 3]; 3]) -> (f64, f64) {
    (t[0][2].min(t[1][2]).min(t[2][2]), t[0][2].max(t[1][2]).max(t[2][2]))
}

/// How far (u, v) is from the upright box round a triangle: no part of the triangle is nearer.
fn beside(t: &[[f64; 3]; 3], u: f64, v: f64) -> f64 {
    let off = |x: f64, j: usize| (t[0][j].min(t[1][j]).min(t[2][j]) - x).max(x - t[0][j].max(t[1][j]).max(t[2][j])).max(0.0);
    let (x, y) = (off(u, 0), off(v, 1));
    (x * x + y * y).sqrt()
}

/// The lowest and highest w of the piece of a triangle inside the upright cylinder of `radius`
/// round (u, v); None if none of it is.
fn heights_in_circle(t: [[f64; 3]; 3], u: f64, v: f64, radius: f64) -> Option<(f64, f64)> {
    let mut at: Vec<f64> = Vec::new();
    // The ends of the pieces of its edges inside the circle.
    for i in 0..3 {
        let (p, q) = (t[i], t[(i + 1) % 3]);
        let (x, y) = (p[0] - u, p[1] - v);
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let (a, b, c) = (dx * dx + dy * dy, x * dx + y * dy, x * x + y * y - radius * radius);
        let (from, to) = if a < 1e-18 {
            if c < 0.0 { (0.0, 1.0) } else { continue }
        } else {
            let root = (b * b - a * c).max(0.0).sqrt();
            (((-b - root) / a).max(0.0), ((-b + root) / a).min(1.0))
        };
        if from < to {
            at.extend([from, to].map(|s| p[2] + s * (q[2] - p[2])));
        }
    }
    // Where the triangle covers them: the circle's middle, and its lowest and highest points on
    // the triangle's slope.
    let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
    let slope = (n[0] * n[0] + n[1] * n[1]).sqrt();
    let (ku, kv) = if slope > 0.0 { (radius * n[0] / slope, radius * n[1] / slope) } else { (0.0, 0.0) };
    at.extend([-1.0, 0.0, 1.0].iter().filter_map(|s| vertical_hit(t[0], t[1], t[2], u + s * ku, v + s * kv)));
    let lo = at.iter().copied().reduce(f64::min)?;
    Some((lo, at.iter().copied().fold(lo, f64::max)))
}

/// Where the vertical line at (u, v) meets triangle abc, if it does (edges included).
fn vertical_hit(a: [f64; 3], b: [f64; 3], c: [f64; 3], u: f64, v: f64) -> Option<f64> {
    let d = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    if d.abs() < 1e-14 {
        return None;
    }
    let l1 = ((u - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (v - a[1])) / d;
    let l2 = ((b[0] - a[0]) * (v - a[1]) - (u - a[0]) * (b[1] - a[1])) / d;
    let e = -1e-12;
    (l1 >= e && l2 >= e && l1 + l2 <= 1.0 - e).then(|| a[2] + l1 * (b[2] - a[2]) + l2 * (c[2] - a[2]))
}

/// How far out the part reaches from `centre` (in u, v) in the direction `angle` (radians from +u
/// toward +v), and the w heights where it does: the lowest and highest, within `eps` of that
/// reach (a vertical wall there gives its whole height). None if nothing lies that way.
pub fn reach(local: &Mesh, centre: (f64, f64), angle: f64, eps: f64) -> Option<(f64, f64, f64)> {
    let (dx, dy) = (angle.cos(), angle.sin());
    let (nx, ny) = (-dy, dx);
    let mut hits: Vec<(f64, f64)> = Vec::new();
    for t in &local.triangles {
        let ps = t.map(|i| local.points[i]);
        let s = ps.map(|p| (p[0] - centre.0) * nx + (p[1] - centre.1) * ny);
        for a in 0..3 {
            let b = (a + 1) % 3;
            let (sa, sb) = (s[a], s[b]);
            let point = if sa == 0.0 {
                Some(ps[a])
            } else if (sa < 0.0) != (sb < 0.0) && sb != 0.0 {
                let f = sa / (sa - sb);
                Some([0, 1, 2].map(|i| ps[a][i] + f * (ps[b][i] - ps[a][i])))
            } else {
                None
            };
            if let Some(q) = point {
                let r = (q[0] - centre.0) * dx + (q[1] - centre.1) * dy;
                if r > 0.0 {
                    hits.push((r, q[2]));
                }
            }
        }
    }
    let far = hits.iter().map(|h| h.0).fold(f64::NEG_INFINITY, f64::max);
    if !far.is_finite() {
        return None;
    }
    let near: Vec<f64> = hits.iter().filter(|h| h.0 >= far - eps).map(|h| h.1).collect();
    Some((far, near.iter().copied().fold(f64::INFINITY, f64::min), near.iter().copied().fold(f64::NEG_INFINITY, f64::max)))
}

pub fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A closed box from `a` to `b`, as 12 triangles.
    pub fn cuboid(a: [f64; 3], b: [f64; 3]) -> Mesh {
        let p = |i: usize| [if i & 1 == 0 { a[0] } else { b[0] }, if i & 2 == 0 { a[1] } else { b[1] }, if i & 4 == 0 { a[2] } else { b[2] }];
        let points = (0..8).map(p).collect();
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let triangles = quads.iter().flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]]).collect();
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    #[test]
    fn columns_find_the_runs_through_a_box_and_miss_beside_it() {
        let m = cuboid([0.0, 0.0, 2.0], [10.0, 4.0, 7.0]);
        let c = Columns::new(&m);
        assert_eq!(c.runs(3.3, 1.7), vec![(2.0, 7.0)]);
        // Through an edge of the triangulation (the diagonal of a face): still one run.
        assert_eq!(c.runs(5.0, 2.0), vec![(2.0, 7.0)]);
        assert!(c.runs(11.0, 1.0).is_empty());
        // Two boxes stacked with a gap: two runs.
        let two = Mesh::merged(&[m.clone(), cuboid([0.0, 0.0, 9.0], [10.0, 4.0, 10.0])]);
        assert_eq!(Columns::new(&two).runs(1.0, 1.0), vec![(2.0, 7.0), (9.0, 10.0)]);
    }

    #[test]
    fn a_level_place_is_clear_of_walls_steps_gaps_and_slopes_however_thin() {
        let at = |m: &Mesh, u: f64, v: f64| Columns::new(m).level_under(u, v, 2.5, 0.1);
        // A roof at 8 with a wall down from it at u 0-2.
        let roof = cuboid([0.0, 0.0, 8.0], [40.0, 20.0, 10.0]);
        let wall = cuboid([0.0, 0.0, 0.0], [2.0, 20.0, 9.0]);
        let lid = Mesh::merged(&[roof.clone(), wall]);
        assert_eq!(at(&lid, 4.6, 10.0), Some(8.0));
        assert_eq!(at(&lid, 4.4, 10.0), None);
        // Under the wall's rim (2 mm), at the roof's edge, and beside the part.
        assert_eq!(at(&lid, 1.0, 10.0), None);
        assert_eq!(at(&lid, 37.6, 10.0), None);
        assert_eq!(at(&lid, 41.0, 10.0), None);
        // A rib and a gap 0.02 mm wide, off the middle; a rib on top of the roof is no matter.
        let with = |a, b| Mesh::merged(&[roof.clone(), cuboid(a, b)]);
        assert_eq!(at(&with([21.0, 0.0, 5.0], [21.02, 20.0, 9.0]), 20.0, 10.0), None);
        assert_eq!(at(&with([21.0, 0.0, 9.0], [21.02, 20.0, 15.0]), 20.0, 10.0), Some(8.0));
        let split = Mesh::merged(&[cuboid([0.0, 0.0, 8.0], [21.0, 20.0, 10.0]), cuboid([21.02, 0.0, 8.0], [40.0, 20.0, 10.0])]);
        assert_eq!(at(&split, 20.0, 10.0), None);
        // A pip smaller than the circle, all inside it.
        assert_eq!(at(&with([20.5, 10.5, 7.0], [21.0, 11.0, 9.0]), 20.0, 10.0), None);
        // A slope that leaves the height by 0.25 at the circle, and one by 0.025.
        let sloped = |by: f64| Mesh { points: roof.points.iter().map(|p| [p[0], p[1], p[2] + by * p[0]]).collect(), ..roof.clone() };
        assert_eq!(at(&sloped(0.1), 20.0, 10.0), None);
        assert!(at(&sloped(0.01), 20.0, 10.0).is_some_and(|h| (h - 8.2).abs() < 1e-9));
    }

    #[test]
    fn level_places_are_found_in_a_band_hardly_wider_than_the_circle() {
        // A frame of four walls 100 long, for a circle 5 across.
        let frame = |wall: f64| {
            let i = 100.0 - wall;
            Mesh::merged(&[
                cuboid([0.0, 0.0, 0.0], [100.0, wall, 10.0]),
                cuboid([0.0, i, 0.0], [100.0, 100.0, 10.0]),
                cuboid([0.0, 0.0, 0.0], [wall, 100.0, 10.0]),
                cuboid([i, 0.0, 0.0], [100.0, 100.0, 10.0]),
            ])
        };
        // One wall alone, 0.01 wider than the circle, from places all across it.
        let wall = cuboid([0.0, 0.0, 3.0], [100.0, 5.01, 10.0]);
        let c = Columns::new(&wall);
        for v in [0.3, 2.0, 2.5, 4.9] {
            let (u, v, h) = c.level_near(1.0, v, 2.5, 0.1).unwrap();
            assert!((2.5..2.6).contains(&u) && (2.5..=2.51).contains(&v) && h == 3.0, "{u} {v} {h}");
        }
        assert!(Columns::new(&cuboid([0.0; 3], [100.0, 4.99, 10.0])).level_places(1.0, 2.5, 0.1, usize::MAX).0.is_empty());
        // All four walls of the frame have places, each good.
        let m = frame(6.0);
        let c = Columns::new(&m);
        let places = c.level_places(1.0, 2.5, 0.1, usize::MAX).0;
        assert!(places.iter().all(|&(u, v, _)| c.level_under(u, v, 2.5, 0.1).is_some()));
        for side in [|p: &(f64, f64, f64)| p.0 < 6.0, |p: &(f64, f64, f64)| p.0 > 94.0, |p: &(f64, f64, f64)| p.1 < 6.0, |p: &(f64, f64, f64)| p.1 > 94.0] {
            assert!(places.iter().any(side));
        }
        // Beside the part there is none.
        assert_eq!(c.level_near(50.0, 50.0, 2.5, 0.1), None);
    }

    /// A closed half ball of `radius` about the origin, open side down, `wall` thick, in `n` steps
    /// from rim to top.
    fn cap(radius: f64, wall: f64, n: usize) -> Mesh {
        let mut m = Mesh { points: Vec::new(), triangles: Vec::new(), shift: [0.0; 3] };
        let round = 4 * n;
        for r in [radius, radius - wall] {
            for i in 0..=n {
                let a = i as f64 / n as f64 * std::f64::consts::FRAC_PI_2;
                m.points.extend((0..round).map(|j| {
                    let b = j as f64 / round as f64 * std::f64::consts::TAU;
                    [r * a.cos() * b.cos(), r * a.cos() * b.sin(), r * a.sin()]
                }));
            }
        }
        let mut quad = |a: usize, b: usize| {
            for j in 0..round {
                let k = (j + 1) % round;
                m.triangles.extend([[a + j, a + k, b + k], [a + j, b + k, b + j]]);
            }
        };
        for skin in 0..2 {
            (0..n).for_each(|i| quad((skin * (n + 1) + i) * round, (skin * (n + 1) + i + 1) * round));
        }
        quad(0, (n + 1) * round);
        m
    }

    #[test]
    fn looking_for_level_places_under_a_round_part_takes_little_work() {
        // Each place fails, on 16000 triangles, with circles up to a third of the part across.
        let m = cap(30.0, 2.5, 45);
        assert!(m.triangles.len() > 16_000);
        for radius in [1.5, 2.5, 6.0, 11.0] {
            let c = Columns::new(&m);
            let (_, whole) = c.level_places(1.0, radius, 0.05, usize::MAX);
            assert!(whole && c.work() < 8_000_000, "{radius}: {}", c.work());
        }
    }

    #[test]
    fn a_search_cut_short_has_places_from_all_over_the_part() {
        let m = cuboid([0.0; 3], [100.0, 100.0, 5.0]);
        let c = Columns::new(&m);
        let (every, whole) = c.level_places(1.0, 2.5, 0.1, usize::MAX);
        assert!(whole && every.len() == 10_000);
        let all = c.work();
        let c = Columns::new(&m);
        let (some, whole) = c.level_places(1.0, 2.5, 0.1, all / 50);
        assert!(!whole && some.len() < 1000 && c.work() < all / 40);
        for (u, v) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            assert!(some.iter().any(|p| (p.0 > 50.0) == (u == 1) && (p.1 > 50.0) == (v == 1)));
        }
        assert!(some.iter().all(|p| every.contains(p)));
    }

    #[test]
    fn solids_are_the_separate_pieces_without_a_hollows_skin() {
        let mut hollow = cuboid([2.0, 2.0, 2.0], [4.0, 4.0, 4.0]);
        for t in &mut hollow.triangles {
            t.swap(1, 2);
        }
        let m = Mesh::merged(&[cuboid([0.0; 3], [10.0; 3]), hollow, cuboid([20.0, 0.0, 14.0], [25.0, 5.0, 19.0])]);
        let boxes: Vec<_> = m.solids().iter().map(Mesh::bounds).collect();
        assert_eq!(boxes, vec![([0.0; 3], [10.0; 3]), ([20.0, 0.0, 14.0], [25.0, 5.0, 19.0])]);
        let hollows: Vec<_> = m.hollows().iter().map(Mesh::bounds).collect();
        assert_eq!(hollows, vec![([2.0; 3], [4.0; 3])]);
        // Triangles that share places but not points still make one piece.
        let b = cuboid([0.0; 3], [10.0; 3]);
        let points = b.triangles.iter().flatten().map(|&i| b.points[i]).collect();
        let loose = Mesh { points, triangles: (0..12).map(|k| [3 * k, 3 * k + 1, 3 * k + 2]).collect(), shift: [0.0; 3] };
        assert_eq!(loose.solids().len(), 1);
    }

    #[test]
    fn pieces_counts_surfaces_apart_inside_or_only_touching() {
        let first = cuboid([0.0; 3], [20.0; 3]);
        assert_eq!(first.pieces(), 1);
        let with = |a: [f64; 3], b: [f64; 3]| Mesh::merged(&[first.clone(), cuboid(a, b)]);
        assert_eq!(with([40.0, 0.0, 0.0], [60.0, 20.0, 20.0]).pieces(), 2);
        assert_eq!(with([5.0; 3], [15.0; 3]).pieces(), 2);
        // Touching at a corner, then along an edge, the corners there shared as `model.mesh` does.
        for (b, shared) in [([40.0, 40.0, 40.0], vec![(8, 7)]), ([40.0, 40.0, 20.0], vec![(8, 3), (12, 7)])] {
            let mut two = with([20.0, 20.0, b[2] - 20.0], b);
            for (from, to) in shared {
                assert_eq!(two.points[from], two.points[to]);
                two.triangles.iter_mut().flatten().filter(|i| **i == from).for_each(|i| *i = to);
            }
            assert_eq!(two.pieces(), 2);
        }
    }

    #[test]
    fn a_triangle_with_no_width_does_not_part_a_surface() {
        let mut m = cuboid([0.0; 3], [20.0; 3]);
        m.triangles.push([0, 1, 1]);
        assert_eq!(m.pieces(), 1);
    }

    #[test]
    fn solid_pieces_ignores_an_inner_cavity_but_counts_separate_solids() {
        let first = cuboid([0.0; 3], [20.0; 3]);
        assert_eq!(first.solid_pieces(), 1);
        let two = Mesh::merged(&[first.clone(), cuboid([40.0, 0.0, 0.0], [60.0, 20.0, 20.0])]);
        assert_eq!(two.pieces(), 2);
        assert_eq!(two.solid_pieces(), 2);
        // A hollow box: the inner surface faces into the cavity, so it is part of the same solid.
        let mut inner = cuboid([5.0; 3], [15.0; 3]);
        for t in &mut inner.triangles {
            t.swap(1, 2);
        }
        let hollow = Mesh::merged(&[first.clone(), inner]);
        assert_eq!(hollow.pieces(), 2);
        assert_eq!(hollow.solid_pieces(), 1);
        // A solid island inside another solid is two solid pieces.
        let island = Mesh::merged(&[first, cuboid([5.0; 3], [15.0; 3])]);
        assert_eq!(island.solid_pieces(), 2);
        // Placed far from the origin, signed volume is measured from a vertex of the mesh.
        let mut far = cuboid([0.0; 3], [1.0; 3]);
        far.place(&[[1.0, 0.0, 0.0, 1.0e5], [0.0, 1.0, 0.0, 3.0e3], [0.0, 0.0, 1.0, 5.0e3]]);
        assert_eq!(far.solid_pieces(), 1);
    }

    #[test]
    fn placing_turns_a_mesh_then_moves_it() {
        let mut m = cuboid([0.0, 0.0, 0.0], [10.0, 4.0, 7.0]);
        // A quarter turn about Z (x to y), then 100 along x.
        m.place(&[[0.0, -1.0, 0.0, 100.0], [1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);
        assert_eq!(m.bounds(), ([96.0, 0.0, 0.0], [100.0, 10.0, 7.0]));
        assert_eq!(m.shift, [0.0; 3]);
    }

    #[test]
    fn reach_gives_the_outline_and_a_walls_height() {
        let m = cuboid([-5.0, -3.0, 0.0], [5.0, 3.0, 8.0]);
        let (r, lo, hi) = reach(&m, (0.0, 0.0), 0.0, 1e-6).unwrap();
        assert!((r - 5.0).abs() < 1e-9 && lo == 0.0 && hi == 8.0);
        let (r, ..) = reach(&m, (0.0, 0.0), std::f64::consts::FRAC_PI_2, 1e-6).unwrap();
        assert!((r - 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_boxs_sides_have_no_draft_and_its_top_and_bottom_do() {
        let m = cuboid([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        let (low, all) = m.draft(Frame::new(2), 1.0);
        assert!((all - 600.0).abs() < 1e-9 && (low - 400.0).abs() < 1e-9);
    }
}
