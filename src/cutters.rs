//! The widest cutter that gets into every place of a cavity in two plain blocks (#12), worked out from
//! the part's triangles on a fine grid. No host calls.
//!
//! A round cutter can stand where its whole circle is inside the cavity, and clears all that the circle
//! covers from there. It is looked at on the parting (the outline) and just above each flat floor. A corner
//! always comes out round, with the cutter's radius, so what a square corner keeps is allowed ([`CORNER`]);
//! a place the cutter can't get into keeps more. Curved floors are not judged: they need a ball end and
//! many steps.

use crate::mesh::{Mesh, cross};

/// The cutters tried, mm: our own steps, not a maker's list.
const TRIED: [f64; 14] = [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0];
/// What a cutter may leave, over its radius: a square corner keeps √2 - 1 = 0.414.
const CORNER: f64 = 0.45;
/// The most squares of the grid, and the fewest across a cutter that is judged on it.
const CELLS: f64 = 100_000.0;
const ACROSS: f64 = 8.0;
/// How near a floor's height counts as on it, mm, and the least floor that counts, mm².
const LEVEL: f64 = 0.02;
const FLOOR: f64 = 0.5;
/// The most floors looked at, the biggest first.
const FLOORS: usize = 8;

/// What one block's cavity needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Need {
    /// The widest of the cutters tried that gets everywhere; None: not even the narrowest did.
    pub widest: Option<f64>,
    /// The narrowest that the grid could judge.
    pub narrowest_tried: f64,
    /// How deep the cavity is, from the parting: how far a cutter must reach.
    pub deep: f64,
    /// The depths looked at: the outline (0) and the flat floors.
    pub depths: Vec<f64>,
}

/// How much too wide a cutter may be for a place, mm: a round wall's triangles fall a little short of it.
const FIT: f64 = 0.01;

/// The boxes along each side of [`Near`], and the most edges measured in one block (a run's fuel is bounded):
/// past that the squares alone decide, on the safe side.
const BOXES: usize = 48;
const WORK: usize = 100_000_000;

/// A grid of squares over the cavity, with a rim of two squares round it.
struct Grid {
    nu: usize,
    nv: usize,
    cell: f64,
    /// The first square's middle.
    first: [f64; 2],
}

/// One edge of the cavity's outline at some depth.
type Edge = [[f64; 2]; 2];

/// The outline of the mesh at the height `w`.
fn outline(mesh: &Mesh, w: f64) -> Vec<Edge> {
    let mut out = Vec::new();
    for t in &mesh.triangles {
        let ps = t.map(|i| mesh.points[i]);
        let mut ends = Vec::with_capacity(2);
        for k in 0..3 {
            let (a, b) = (ps[k], ps[(k + 1) % 3]);
            if (a[2] >= w) != (b[2] >= w) {
                let x = (w - a[2]) / (b[2] - a[2]);
                ends.push([a[0] + (b[0] - a[0]) * x, a[1] + (b[1] - a[1]) * x]);
            }
        }
        if let [a, b] = ends[..] {
            out.push([a, b]);
        }
    }
    out
}

/// The outline's edges sorted into [`BOXES`] x [`BOXES`] boxes over the grid, each edge in every box that it
/// comes within `reach` of.
struct Near<'a> {
    edges: &'a [Edge],
    first: [f64; 2],
    size: [f64; 2],
    boxes: Vec<Vec<u32>>,
}

impl<'a> Near<'a> {
    fn new(edges: &'a [Edge], grid: &Grid, reach: f64) -> Self {
        let size = [grid.nu, grid.nv].map(|n| n as f64 * grid.cell / BOXES as f64);
        let mut boxes = vec![Vec::new(); BOXES * BOXES];
        for (k, [a, b]) in edges.iter().enumerate() {
            let span = |i: usize| {
                let at = |x: f64| (((x - grid.first[i]) / size[i]).max(0.0) as usize).min(BOXES - 1);
                at(a[i].min(b[i]) - reach)..=at(a[i].max(b[i]) + reach)
            };
            for j in span(1) {
                for i in span(0) {
                    boxes[j * BOXES + i].push(k as u32);
                }
            }
        }
        Near { edges, first: grid.first, size, boxes }
    }

    fn at(&self, p: [f64; 2]) -> &[u32] {
        let [i, j] = [0, 1].map(|i| (((p[i] - self.first[i]) / self.size[i]).max(0.0) as usize).min(BOXES - 1));
        &self.boxes[j * BOXES + i]
    }
}

/// The nearest point of these edges to `p`, and how far it is.
fn nearest(edges: &[Edge], some: &[u32], p: [f64; 2]) -> ([f64; 2], f64) {
    let mut best = (p, f64::INFINITY);
    for &k in some {
        let [a, b] = edges[k as usize];
        let (d, e) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        let long = d[0] * d[0] + d[1] * d[1];
        let x = if long > 0.0 { ((d[0] * e[0] + d[1] * e[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
        let q = [a[0] + d[0] * x, a[1] + d[1] * x];
        let gap = (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2);
        if gap < best.1 {
            best = (q, gap);
        }
    }
    (best.0, best.1.sqrt())
}

/// For every square the distance (in squares) to the nearest one that is `on`, middle to middle.
fn distance(on: &[bool], nu: usize, nv: usize) -> Vec<f32> {
    const FAR: f32 = 1e12;
    let mut d: Vec<f32> = on.iter().map(|&x| if x { 0.0 } else { FAR }).collect();
    let most = nu.max(nv);
    let (mut line, mut at, mut from) = (vec![0f32; most], vec![0usize; most], vec![0f32; most + 1]);
    // The lower envelope of parabolas, first along each row and then along each column.
    let mut pass = |d: &mut [f32], start: usize, step: usize, n: usize| {
        for (k, x) in line.iter_mut().take(n).enumerate() {
            *x = d[start + k * step];
        }
        let mut last = 0;
        (at[0], from[0], from[1]) = (0, f32::NEG_INFINITY, f32::INFINITY);
        for q in 1..n {
            let meet = |p: usize| ((line[q] - line[p]) + (q * q) as f32 - (p * p) as f32) / (2 * (q - p)) as f32;
            let mut s = meet(at[last]);
            while s <= from[last] {
                last -= 1;
                s = meet(at[last]);
            }
            last += 1;
            (at[last], from[last], from[last + 1]) = (q, s, f32::INFINITY);
        }
        let mut k = 0;
        for q in 0..n {
            while from[k + 1] < q as f32 {
                k += 1;
            }
            let gap = q as f32 - at[k] as f32;
            d[start + q * step] = gap * gap + line[at[k]];
        }
    };
    for j in 0..nv {
        pass(&mut d, j * nu, 1, nu);
    }
    for i in 0..nu {
        pass(&mut d, i, nu, nv);
    }
    d.iter().map(|x| x.sqrt()).collect()
}

impl Grid {
    /// Whether a cutter gets everywhere in `room`, given each square's distance to the outside and the outline.
    fn clears(&self, room: &[bool], outside: &[f32], edges: &[Edge], cutter: f64, work: &mut usize) -> bool {
        let radius = cutter / 2.0;
        let near = Near::new(edges, self, radius + 2.5 * self.cell);
        // The squares tell a place well inside or outside the limit; near it the outline itself is measured,
        // from the place in the square that is the cutter's radius off the nearest edge, if there is one.
        let mut stands = |k: usize| {
            let rough = f64::from(outside[k]) * self.cell;
            if (rough - radius).abs() > 1.5 * self.cell {
                return rough > radius;
            }
            let p = [self.first[0] + (k % self.nu) as f64 * self.cell, self.first[1] + (k / self.nu) as f64 * self.cell];
            let some = near.at(p);
            *work += 2 * some.len();
            if *work > WORK {
                return rough - self.cell >= radius;
            }
            let (q, d) = nearest(near.edges, some, p);
            if d >= radius - FIT {
                return true;
            }
            let push = radius - d;
            d > 1e-9 && push <= self.cell && nearest(near.edges, some, [0, 1].map(|i| p[i] + (p[i] - q[i]) / d * push)).1 >= radius - FIT
        };
        let stand: Vec<bool> = (0..room.len()).map(|k| room[k] && stands(k)).collect();
        if !stand.contains(&true) {
            return false;
        }
        let left = radius * (1.0 + CORNER) + self.cell;
        distance(&stand, self.nu, self.nv).iter().zip(room).all(|(&x, &r)| !r || f64::from(x) * self.cell <= left)
    }

    /// The part of `room` joined to a square that is `on`.
    fn joined(&self, room: &[bool], on: impl Fn(usize) -> bool) -> Vec<bool> {
        let mut out = vec![false; room.len()];
        let mut next: Vec<usize> = (0..room.len()).filter(|&k| room[k] && on(k)).collect();
        while let Some(k) = next.pop() {
            if room[k] && !out[k] {
                out[k] = true;
                // The rim is never room, so the neighbours are all on the grid.
                next.extend([k - 1, k + 1, k - self.nu, k + self.nu]);
            }
        }
        out
    }
}

/// What the cavity of `local` (in the frame) needs in the block above the parting `h`, or the one below it.
/// None: that block has no cavity.
pub fn need(local: &Mesh, h: f64, top: bool) -> Option<Need> {
    let sign = if top { 1.0 } else { -1.0 };
    let (lo, hi) = local.bounds();
    let (wide, long) = (hi[0] - lo[0], hi[1] - lo[1]);
    let cell = (wide * long / CELLS).sqrt().max(0.02);
    let (nu, nv) = ((wide / cell).ceil() as usize + 4, (long / cell).ceil() as usize + 4);
    // A long thin part: the rim must not make the grid big.
    if (nu * nv) as f64 > 2.0 * CELLS {
        return None;
    }
    let middle = |i: usize, from: f64| from + (i as f64 - 1.5) * cell;
    let grid = Grid { nu, nv, cell, first: [middle(0, lo[0]), middle(0, lo[1])] };

    // How deep the cavity is over each square, and the flat floors: depth, area.
    let mut depth = vec![0f32; nu * nv];
    let mut floors: Vec<(f64, f64)> = Vec::new();
    for t in &local.triangles {
        let [a, b, c] = t.map(|i| local.points[i]);
        let n = cross([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
        let size = n.iter().map(|x| x * x).sum::<f64>().sqrt();
        if n[2].abs() <= 1e-6 * size {
            continue;
        }
        let deepest = [a, b, c].map(|p| sign * (p[2] - h)).into_iter().fold(f64::NEG_INFINITY, f64::max);
        if deepest <= 0.0 {
            continue;
        }
        if sign * n[2] > (1.0 - 1e-6) * size && deepest > LEVEL {
            match floors.iter_mut().find(|x| (x.0 - deepest).abs() <= LEVEL) {
                Some(x) => x.1 += size / 2.0,
                None => floors.push((deepest, size / 2.0)),
            }
        }
        let span = |k: usize, most: usize| {
            let (p, q) = ([a, b, c].map(|x| x[k]).into_iter().fold(f64::INFINITY, f64::min), [a, b, c].map(|x| x[k]).into_iter().fold(f64::NEG_INFINITY, f64::max));
            let first = ((p - lo[k]) / cell + 1.5).ceil().max(2.0) as usize;
            first..=(((q - lo[k]) / cell + 1.5).floor().max(0.0) as usize).min(most - 3)
        };
        for j in span(1, nv) {
            for i in span(0, nu) {
                let (u, v) = (middle(i, lo[0]), middle(j, lo[1]));
                // Inside the triangle, or a hair past it, so that no square falls between two.
                let side = |p: [f64; 3], q: [f64; 3]| ((q[0] - p[0]) * (v - p[1]) - (q[1] - p[1]) * (u - p[0])) * n[2].signum();
                if [side(a, b), side(b, c), side(c, a)].iter().all(|&x| x >= -1e-9) {
                    let w = a[2] - (n[0] * (u - a[0]) + n[1] * (v - a[1])) / n[2];
                    let d = (sign * (w - h)) as f32;
                    let at = &mut depth[j * nu + i];
                    *at = at.max(d);
                }
            }
        }
    }
    let deep = [lo, hi].map(|p| sign * (p[2] - h)).into_iter().fold(0.0, f64::max);
    if deep <= LEVEL || !depth.iter().any(|&d| f64::from(d) > LEVEL) {
        return None;
    }
    floors.retain(|x| x.1 >= FLOOR);
    floors.sort_by(|x, y| y.1.total_cmp(&x.1));
    floors.truncate(FLOORS);
    let mut depths: Vec<f64> = std::iter::once(0.0).chain(floors.iter().map(|x| x.0)).collect();
    depths.sort_by(f64::total_cmp);

    let judged: Vec<f64> = TRIED.into_iter().filter(|&d| d >= ACROSS * cell).collect();
    let narrowest_tried = *judged.first()?;
    // How many of the cutters, from the narrowest, still get everywhere.
    let mut good = judged.len();
    let mut work = 0;
    for &level in &depths {
        let at = |k: usize| f64::from(depth[k]);
        let just = (level - LEVEL).max(LEVEL);
        let room: Vec<bool> = (0..depth.len()).map(|k| at(k) > just).collect();
        let edges = outline(local, h + sign * just);
        let room = if level > 0.0 { grid.joined(&room, |k| (at(k) - level).abs() <= LEVEL) } else { room };
        let outside: Vec<bool> = room.iter().map(|x| !x).collect();
        let outside = distance(&outside, nu, nv);
        while good > 0 && !grid.clears(&room, &outside, &edges, judged[good - 1], &mut work) {
            good -= 1;
        }
    }
    Some(Need { widest: good.checked_sub(1).map(|k| judged[k]), narrowest_tried, deep, depths })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    fn widest(m: &Mesh, h: f64, top: bool) -> Option<f64> {
        need(m, h, top).unwrap().widest
    }

    #[test]
    fn a_plain_pocket_takes_a_cutter_as_wide_as_it_is() {
        // 30 x 9 x 5 mm: a 9 mm slot takes 8, not 10. The square corners come out round.
        let n = need(&cuboid([0.0; 3], [30.0, 9.0, 5.0]), 0.0, true).unwrap();
        assert_eq!((n.widest, n.deep, n.depths), (Some(8.0), 5.0, vec![0.0, 5.0]));
        // Every width between two of the steps gives the lower one.
        for (wide, want) in [(1.1, 1.0), (1.97, 1.5), (2.0, 2.0), (2.45, 2.0), (3.9, 3.0), (5.9, 5.0), (19.0, 16.0)] {
            assert_eq!(widest(&cuboid([0.0; 3], [30.0, wide, 5.0]), 0.0, true), Some(want), "{wide}");
        }
        assert_eq!(widest(&cuboid([0.0; 3], [60.0, 60.0, 5.0]), 0.0, true), Some(20.0));
        // Turned 30 degrees, so that the squares don't lie along it.
        for (wide, want) in [(1.97, 1.5), (2.0, 2.0), (3.95, 3.0), (4.0, 4.0)] {
            let mut m = cuboid([0.0; 3], [30.0, wide, 5.0]);
            let (s, c) = 30f64.to_radians().sin_cos();
            for p in &mut m.points {
                *p = [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]];
            }
            assert_eq!(widest(&m, 0.0, true), Some(want), "{wide} turned");
        }
    }

    #[test]
    fn each_block_is_judged_by_its_own_side_of_the_parting() {
        // A 30 x 20 mm slab up to the parting, and a 2.2 mm rib 3 mm high on it.
        let m = Mesh::merged(&[cuboid([0.0, 0.0, -6.0], [30.0, 20.0, 0.0]), cuboid([5.0, 9.0, 0.0], [25.0, 11.2, 3.0])]);
        let top = need(&m, 0.0, true).unwrap();
        assert_eq!((top.widest, top.deep), (Some(2.0), 3.0));
        let bottom = need(&m, 0.0, false).unwrap();
        assert_eq!((bottom.widest, bottom.deep), (Some(20.0), 6.0));
        // Parted on its base the slab leaves the other block flat.
        assert_eq!(need(&cuboid([0.0; 3], [30.0, 20.0, 5.0]), 0.0, false), None);
    }

    #[test]
    fn a_narrow_place_deep_in_the_cavity_counts() {
        // Letters: a 3 mm plate with a 1.6 mm stroke raised 1 mm more, to 4 mm.
        let m = Mesh::merged(&[cuboid([0.0; 3], [40.0, 20.0, 3.0]), cuboid([10.0, 9.0, 3.0], [30.0, 10.6, 4.0])]);
        let n = need(&m, 0.0, true).unwrap();
        assert_eq!((n.widest, n.deep, n.depths), (Some(1.5), 4.0, vec![0.0, 3.0, 4.0]));
    }

    #[test]
    fn a_narrow_way_between_two_pockets_counts() {
        // Two 10 mm pockets joined by a 1.2 mm neck.
        let m = Mesh::merged(&[cuboid([0.0; 3], [10.0, 10.0, 4.0]), cuboid([10.0, 4.4, 0.0], [20.0, 5.6, 4.0]), cuboid([20.0, 0.0, 0.0], [30.0, 10.0, 4.0])]);
        assert_eq!(widest(&m, 0.0, true), Some(1.0));
    }

    #[test]
    fn what_is_too_narrow_for_any_says_so() {
        let n = need(&cuboid([0.0; 3], [30.0, 0.3, 5.0]), 0.0, true).unwrap();
        assert_eq!((n.widest, n.narrowest_tried), (None, 0.5));
    }

    #[test]
    fn distances_are_right() {
        // One square on, in the corner of 5 x 4: every distance by hand.
        let mut on = vec![false; 20];
        on[0] = true;
        let d = distance(&on, 5, 4);
        for j in 0..4 {
            for i in 0..5 {
                assert!((d[j * 5 + i] - ((i * i + j * j) as f32).sqrt()).abs() < 1e-4, "{i} {j}");
            }
        }
    }
}
