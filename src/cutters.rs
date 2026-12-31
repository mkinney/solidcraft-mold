//! The widest cutter that gets into every place of a cavity in two plain blocks (#12), worked out from
//! the part's triangles on a fine grid. No host calls.
//!
//! A round cutter can stand where its whole circle is inside the cavity, and clears all that the circle
//! covers from there. It is looked at on the parting (the outline) and just above each flat floor. A corner
//! always comes out round, with the cutter's radius, so what a square corner keeps is allowed ([`CORNER`]);
//! a place the cutter can't get into keeps more. That only proposes a cutter. A second look, at the walls themselves and
//! not on squares, decides ([`Walls::take`]): what this cutter leaves standing must be plain corners, or the next narrower
//! one is looked at. Curved floors are not judged: they need a ball end and many steps.
//!
//! Every flat floor counts, the smallest first: a narrow rib is a small floor, and only the squares round it are
//! worked on. What is left when the work is used up ([`SQUARES`]) is counted, and the sheet says so.

use crate::mesh::{Mesh, cross};
use crate::walls::{Edge, FIT, Known, Walls};

/// The cutters tried, mm: our own steps, not a maker's list.
const TRIED: [f64; 14] = [0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0];
/// What a cutter may leave, over its radius: a square corner keeps √2 - 1 = 0.414.
const CORNER: f64 = 0.45;
/// The most squares of the grid, and the fewest across a cutter that is judged on it.
const CELLS: f64 = 100_000.0;
const ACROSS: f64 = 8.0;
/// How near a floor's height counts as on it, mm, and the least floor that is looked at, mm²: a smaller one may be
/// the tip of a curve in the mesh. They are counted.
const LEVEL: f64 = 0.02;
pub const FLOOR: f64 = 0.5;
/// The most squares worked through for the floors, of both blocks together (a run's fuel is bounded: measured, a plate
/// with 171 holes and 20 floors in each block takes 9.5 of the 20 billion for all of its mold): some 40 floors as big
/// as the part, and hundreds of small ones.
const SQUARES: usize = 9_000_000;
/// A triangle looked at for an outline takes less than a square: this many are one.
const TRIANGLES: usize = 8;

/// What one block's cavity needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Need {
    /// The widest of the cutters tried that gets everywhere; None: not even the narrowest did. Not to be named where it is
    /// not [`Need::sure`].
    pub widest: Option<f64>,
    /// The narrowest that the grid could judge.
    pub narrowest_tried: f64,
    /// How deep the cavity is, from the parting: how far a cutter must reach.
    pub deep: f64,
    /// The depths looked at: the outline (0) and the flat floors.
    pub depths: Vec<f64>,
    /// Flat floors not looked at: past the most work or a ledge too narrow for the grid, and smaller than
    /// [`FLOOR`]. None where no cutter tried gets everywhere: more floors can't change that.
    pub left_out: usize,
    pub small: usize,
    /// At how many of the depths the walls could not all be followed: a short tab or neck there may be missed.
    pub unfollowed: usize,
}

impl Need {
    /// Whether every depth was looked at, twice.
    pub fn sure(&self) -> bool {
        self.widest.is_none() || self.left_out + self.unfollowed == 0
    }
}

/// The most boxes along each side of [`Near`], and the most edges measured in one block (a run's fuel is bounded):
/// past that the squares alone decide, on the safe side.
const BOXES: usize = 96;
const WORK: usize = 100_000_000;
/// The most that is worked on following the walls, of both blocks together: past that they are not followed, and the
/// sheet says so. (Measured: 100 round holes take about one million at each depth where they are not the same as before.)
const WALLS: usize = 12_000_000;

/// A flat triangle of the cavity's floors: how deep, its area and its middle.
struct Flat {
    deep: f64,
    area: f64,
    at: [f64; 2],
}

/// A flat floor: how deep, its area, and which of the flat triangles are on it.
struct Floor {
    deep: f64,
    area: f64,
    flat: std::ops::Range<usize>,
}

/// A grid of squares over the cavity, with a rim of two squares round it.
struct Grid {
    nu: usize,
    nv: usize,
    cell: f64,
    /// The first square's middle.
    first: [f64; 2],
}

/// The outline of the mesh at the height `w`, each edge with the part on its left.
fn outline(mesh: &Mesh, w: f64) -> Vec<Edge> {
    let mut out = Vec::new();
    for t in &mesh.triangles {
        let ps = t.map(|i| mesh.points[i]);
        let above = ps.map(|p| p[2] >= w);
        if above[0] == above[1] && above[1] == above[2] {
            continue;
        }
        let mut ends = Vec::with_capacity(2);
        for k in 0..3 {
            // The same way round in both triangles that share the side, so that they cross at the very same place.
            let (a, b) = (ps[k], ps[(k + 1) % 3]);
            let (a, b) = if a < b { (a, b) } else { (b, a) };
            if (a[2] >= w) != (b[2] >= w) {
                let x = (w - a[2]) / (b[2] - a[2]);
                ends.push([a[0] + (b[0] - a[0]) * x, a[1] + (b[1] - a[1]) * x]);
            }
        }
        if let [a, b] = ends[..]
            && a != b
        {
            let n = cross([0, 1, 2].map(|i| ps[1][i] - ps[0][i]), [0, 1, 2].map(|i| ps[2][i] - ps[0][i]));
            let right = (b[1] - a[1]) * n[0] - (b[0] - a[0]) * n[1];
            out.push(if right >= 0.0 { [a, b] } else { [b, a] });
        }
    }
    out
}

/// The outline's edges sorted into boxes over the grid, each edge in every box that it comes within `reach` of.
struct Near<'a> {
    /// The boxes along each side.
    side: usize,
    edges: &'a [Edge],
    first: [f64; 2],
    size: [f64; 2],
    boxes: Vec<Vec<u32>>,
}

impl<'a> Near<'a> {
    fn new(edges: &'a [Edge], grid: &Grid, reach: f64) -> Self {
        // Boxes much smaller than the reach would only repeat every edge.
        let side = ((2.0 * grid.nu.max(grid.nv) as f64 * grid.cell / reach).ceil() as usize).clamp(1, BOXES);
        let size = [grid.nu, grid.nv].map(|n| n as f64 * grid.cell / side as f64);
        let mut boxes = vec![Vec::new(); side * side];
        for (k, [a, b]) in edges.iter().enumerate() {
            let span = |i: usize| {
                let at = |x: f64| (((x - grid.first[i]) / size[i]).max(0.0) as usize).min(side - 1);
                at(a[i].min(b[i]) - reach)..=at(a[i].max(b[i]) + reach)
            };
            for j in span(1) {
                for i in span(0) {
                    boxes[j * side + i].push(k as u32);
                }
            }
        }
        Near { side, edges, first: grid.first, size, boxes }
    }

    fn at(&self, p: [f64; 2]) -> &[u32] {
        let [i, j] = [0, 1].map(|i| (((p[i] - self.first[i]) / self.size[i]).max(0.0) as usize).min(self.side - 1));
        &self.boxes[j * self.side + i]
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
    // Along each row: how far back the last one is, and then the same from the other end.
    let mut d = Vec::with_capacity(on.len());
    for row in on.chunks_exact(nu) {
        let from = d.len();
        let mut gap = FAR;
        d.extend(row.iter().map(|&x| {
            gap = if x { 0.0 } else { gap + 1.0 };
            gap
        }));
        gap = FAR;
        for x in d[from..].iter_mut().rev() {
            gap = if *x == 0.0 { 0.0 } else { gap + 1.0 };
            let least = x.min(gap);
            *x = if least >= FAR { FAR } else { least * least };
        }
    }
    let (mut line, mut at, mut from) = (vec![0f32; nv], vec![0usize; nv], vec![0f32; nv + 1]);
    // Then the lower envelope of parabolas along each column.
    let mut pass = |d: &mut [f32], start: usize, step: usize, n: usize| {
        for (x, y) in line.iter_mut().zip(d[start..].iter().step_by(step)) {
            *x = *y;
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
        for (q, x) in d[start..].iter_mut().step_by(step).enumerate() {
            while from[k + 1] < q as f32 {
                k += 1;
            }
            let gap = q as f32 - at[k] as f32;
            *x = gap * gap + line[at[k]];
        }
    };
    for i in 0..nu {
        pass(&mut d, i, nu, nv);
    }
    d.iter().map(|x| x.sqrt()).collect()
}

impl Grid {
    /// Whether a cutter gets everywhere in `room`, given each square's distance to the outside and the outline.
    fn clears(&self, room: &[bool], outside: &[f32], edges: &[Edge], cutter: f64, work: &mut usize) -> bool {
        let radius = cutter / 2.0;
        // No square is far enough from the outside for it to stand on.
        if outside.iter().all(|&x| f64::from(x) * self.cell < radius - 1.5 * self.cell) {
            return false;
        }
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

    /// This grid cut down to the box round `cells`, and which of its squares they are.
    fn round(&self, cells: &[usize]) -> (Grid, Vec<bool>) {
        let (mut lo, mut hi) = ([usize::MAX; 2], [0; 2]);
        for &k in cells {
            for (i, x) in [k % self.nu, k / self.nu].into_iter().enumerate() {
                (lo[i], hi[i]) = (lo[i].min(x), hi[i].max(x));
            }
        }
        // Room is never in the rim, so there are two squares to spare on every side.
        let (u, v) = (lo[0] - 2, lo[1] - 2);
        let (nu, nv) = (hi[0] + 3 - u, hi[1] + 3 - v);
        let mut room = vec![false; nu * nv];
        for &k in cells {
            room[(k / self.nu - v) * nu + k % self.nu - u] = true;
        }
        let first = [self.first[0] + u as f64 * self.cell, self.first[1] + v as f64 * self.cell];
        (Grid { nu, nv, cell: self.cell, first }, room)
    }

    /// Whether an edge comes within `reach` of the grid.
    fn meets(&self, e: &Edge, reach: f64) -> bool {
        [self.nu, self.nv].into_iter().enumerate().all(|(i, n)| {
            let (p, q) = (e[0][i].min(e[1][i]), e[0][i].max(e[1][i]));
            q >= self.first[i] - reach && p <= self.first[i] + n as f64 * self.cell + reach
        })
    }
}

/// What both blocks have used of the work so far, and the walls they know.
#[derive(Default)]
struct Used {
    squares: usize,
    walked: usize,
    known: Known,
}

/// What the cavity of `local` (in the frame) needs in the block above the parting `h`, and in the one below it.
/// None: that block has no cavity.
pub fn needs(local: &Mesh, h: f64) -> [Option<Need>; 2] {
    let mut used = Used::default();
    [true, false].map(|top| need(local, h, top, &mut used))
}

fn need(local: &Mesh, h: f64, top: bool, used: &mut Used) -> Option<Need> {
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

    // How deep the cavity is over each square, and the flat floors.
    let mut depth = vec![0f32; nu * nv];
    let mut flat: Vec<Flat> = Vec::new();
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
            flat.push(Flat { deep: deepest, area: size / 2.0, at: [0, 1].map(|i| (a[i] + b[i] + c[i]) / 3.0) });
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
    // With a cavity in the other block too, that one gets half of the work, and what this one leaves.
    let share = if top && h - lo[2] > LEVEL && hi[2] - h > LEVEL { 2 } else { 1 };
    let Used { squares, walked, known } = used;
    let deep = [lo, hi].map(|p| sign * (p[2] - h)).into_iter().fold(0.0, f64::max);
    if deep <= LEVEL || !depth.iter().any(|&d| f64::from(d) > LEVEL) {
        return None;
    }
    // The flat pieces within a level of each other are one floor.
    flat.sort_by(|x, y| x.deep.total_cmp(&y.deep));
    let mut floors: Vec<Floor> = Vec::new();
    for (k, f) in flat.iter().enumerate() {
        match floors.last_mut() {
            Some(x) if f.deep - x.deep <= LEVEL => (x.area, x.flat.end) = (x.area + f.area, k + 1),
            _ => floors.push(Floor { deep: f.deep, area: f.area, flat: k..k + 1 }),
        }
    }
    let all = floors.len();
    floors.retain(|x| x.area >= FLOOR);
    let mut small = all - floors.len();
    floors.sort_by(|x, y| x.area.total_cmp(&y.area));

    let judged: Vec<f64> = TRIED.into_iter().filter(|&d| d >= ACROSS * cell).collect();
    let narrowest_tried = *judged.first()?;
    let reach = judged[judged.len() - 1] / 2.0 + 2.5 * cell;
    let at = |k: usize| f64::from(depth[k]);
    // The cavity's squares from the shallowest down, to find a floor's own.
    let mut order: Vec<usize> = (0..depth.len()).filter(|&k| at(k) > LEVEL).collect();
    order.sort_by(|&x, &y| depth[x].total_cmp(&depth[y]));
    let mut seen = vec![usize::MAX; depth.len()];
    // How many of the cutters, from the narrowest, still get everywhere.
    let mut good = judged.len();
    let (mut work, mut left_out, mut unfollowed) = (0, 0, 0);
    let mut depths = Vec::new();
    for (turn, floor) in std::iter::once(None).chain(floors.iter().map(Some)).enumerate() {
        if good == 0 {
            // Settled: no floor can make it narrower still.
            break;
        }
        if *squares > SQUARES / share {
            left_out += 1;
            continue;
        }
        let level = floor.map_or(0.0, |x| x.deep);
        let just = (level - LEVEL).max(LEVEL);
        // A rib narrower than the squares can fall between them: no cutter gets into it.
        let missed = |f: &Flat| {
            let [i, j] = [(0, nu), (1, nv)].map(|(i, n)| (((f.at[i] - grid.first[i]) / cell).round().max(1.0) as usize).min(n - 2));
            !(j - 1..=j + 1).any(|j| (i - 1..=i + 1).any(|i| at(j * nu + i) > just))
        };
        if floor.is_some_and(|x| flat[x.flat.clone()].iter().any(missed)) {
            depths.push(level);
            good = 0;
            break;
        }
        // The room at that depth: all of it on the parting, and what is joined to the floor below it.
        let from = order.partition_point(|&k| at(k) <= just);
        let to = if level > 0.0 { order.partition_point(|&k| at(k) <= level + LEVEL) } else { order.len() };
        let mut cells: Vec<usize> = order[from..to].to_vec();
        for &k in &cells {
            seen[k] = turn;
        }
        let mut next = 0;
        while let Some(&k) = cells.get(next) {
            next += 1;
            // The rim is never room, so the neighbours are all on the grid.
            for n in [k - 1, k + 1, k - nu, k + nu] {
                if seen[n] != turn && at(n) > just {
                    seen[n] = turn;
                    cells.push(n);
                }
            }
        }
        *squares += local.triangles.len() / TRIANGLES;
        if cells.is_empty() {
            // A ledge narrower than the squares, beside a deeper place: it can't be judged.
            left_out += 1;
            continue;
        }
        depths.push(level);
        let (part, room) = grid.round(&cells);
        let mut edges = outline(local, h + sign * just);
        let far = [part.nu, part.nv].map(|n| n as f64 * cell);
        let window = [part.first, [0, 1].map(|i| part.first[i] + far[i])];
        let all = edges.clone();
        edges.retain(|e| part.meets(e, reach));
        let outside: Vec<bool> = room.iter().map(|x| !x).collect();
        let outside = distance(&outside, part.nu, part.nv);
        *squares += room.len();
        let mut clear = |good: &mut usize| {
            while *good > 0 {
                *squares += room.len();
                if part.clears(&room, &outside, &edges, judged[*good - 1], &mut work) {
                    break;
                }
                *good -= 1;
            }
        };
        // The squares first: the walls are followed only for the cutters that are still good, which keeps that quick.
        clear(&mut good);
        if good > 0 {
            let limit = WALLS / share;
            let walls = Walls::new(&all, window, cell, judged[good - 1] / 2.0, known, walked, limit);
            let before = good;
            // Walls that were not all followed can't refuse a cutter either.
            while good > 0 && walls.whole && *walked <= limit && !walls.take(judged[good - 1], walked, limit) {
                good -= 1;
            }
            let whole = walls.whole && *walked <= limit;
            unfollowed += usize::from(!whole);
            if good < before {
                clear(&mut good);
            }
            if good > 0 && whole {
                walls.keep(judged[good - 1], known, walked);
            }
        }
    }
    if good == 0 {
        (left_out, small, unfollowed) = (0, 0, 0);
    }
    depths.sort_by(f64::total_cmp);
    Some(Need { widest: good.checked_sub(1).map(|k| judged[k]), narrowest_tried, deep, depths, left_out, small, unfollowed })
}

#[cfg(test)]
mod judge;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    /// One block alone.
    pub fn need(m: &Mesh, h: f64, top: bool) -> Option<Need> {
        super::need(m, h, top, &mut Used::default())
    }

    pub fn widest(m: &Mesh, h: f64, top: bool) -> Option<f64> {
        let n = need(m, h, top).unwrap();
        assert_eq!(n.unfollowed, 0);
        n.widest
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

    /// A 100 x 40 x 3 mm plate with a rib this wide, and `more` ribs 5 mm wide, each of another height.
    fn ribs(wide: f64, more: usize) -> Mesh {
        let mut all = vec![cuboid([0.0; 3], [100.0, 40.0, 3.0]), cuboid([3.0, 5.0, 3.0], [3.0 + wide, 35.0, 9.0])];
        all.extend((0..more).map(|k| {
            let u = 10.0 + 10.0 * k as f64;
            cuboid([u, 5.0, 3.0], [u + 5.0, 35.0, 4.0 + 0.5 * k as f64])
        }));
        Mesh::merged(&all)
    }

    #[test]
    fn a_narrow_rib_counts_however_many_floors_there_are() {
        for more in [0, 7, 8, 9] {
            let n = need(&ribs(1.1, more), 0.0, true).unwrap();
            // The grid's squares are 0.2 mm, so 2 mm is the narrowest that can be judged: it doesn't get in.
            assert_eq!((n.widest, n.narrowest_tried, n.deep), (None, 2.0, 9.0), "{more} more");
        }
        // Thinner than the grid's squares, or between two of them, it still counts.
        assert_eq!(need(&ribs(0.05, 9), 0.0, true).unwrap().widest, None);
        // Also at the same height as a wide one, 5.5 mm.
        let m = Mesh::merged(&[ribs(5.0, 9), cuboid([98.5, 5.0, 3.0], [98.55, 35.0, 5.5])]);
        assert_eq!((need(&ribs(5.0, 9), 0.0, true).unwrap().widest, need(&m, 0.0, true).unwrap().widest), (Some(5.0), None));
        // A 2.2 mm one takes the 2 mm cutter, and all twelve depths are looked at.
        let n = need(&ribs(2.2, 9), 0.0, true).unwrap();
        assert_eq!((n.widest, n.depths.len(), n.left_out, n.small), (Some(2.0), 12, 0, 0));
    }

    #[test]
    fn many_small_floors_are_all_looked_at() {
        // 300 bosses of 4 x 2.2 mm, each 0.03 mm higher than the last.
        let mut all = vec![cuboid([0.0; 3], [120.0, 60.0, 3.0])];
        all.extend((0..300).map(|k| {
            let (u, v) = (2.0 + 5.8 * (k % 20) as f64, 2.0 + 3.8 * (k / 20) as f64);
            cuboid([u, v, 3.0], [u + 4.0, v + 2.2, 4.0 + 0.03 * k as f64])
        }));
        let n = need(&Mesh::merged(&all), 0.0, true).unwrap();
        // The grid's squares are 0.27 mm: 2.5 mm is the narrowest it can judge.
        assert_eq!((n.widest, n.narrowest_tried, n.left_out), (None, 2.5, 0));
        // 3.2 mm wide instead: every one is looked at, and the plate and the outline.
        for (k, c) in all.iter_mut().enumerate().skip(1) {
            let v = 2.0 + 3.8 * ((k - 1) / 20) as f64;
            c.points.iter_mut().filter(|p| p[1] > v + 1.0).for_each(|p| p[1] = v + 3.2);
        }
        let n = need(&Mesh::merged(&all), 0.0, true).unwrap();
        assert_eq!((n.widest, n.depths.len(), n.left_out, n.small), (Some(3.0), 302, 0, 0));
    }

    #[test]
    fn floors_past_the_most_work_are_counted_and_so_are_specks() {
        // Stairs with 300 steps 0.1 mm high: too much work to look at them all.
        let stairs = |deep: f64| Mesh::merged(&(0..300).map(|k| (deep * k as f64, 0.1 * k as f64)).map(|(u, w)| cuboid([u, 0.0, w], [260.0, 200.0, w + 0.1])).collect::<Vec<_>>());
        let n = need(&stairs(0.75), 0.0, true).unwrap();
        assert!(n.left_out > 50 && n.depths.len() > 90 && n.left_out + n.depths.len() == 301, "{} {}", n.left_out, n.depths.len());
        assert_eq!((n.widest, n.small), (Some(20.0), 0));
        // Steps narrower than the grid's squares are open on one side: no reason to say that nothing gets in.
        let n = need(&stairs(0.1), 0.0, true).unwrap();
        assert!(n.left_out > 50 && n.left_out + n.depths.len() == 301, "{} {}", n.left_out, n.depths.len());
        assert_eq!((n.widest, n.small), (Some(20.0), 0));
        // A 0.6 mm square post is under 0.5 mm²: not looked at, and counted.
        let n = need(&Mesh::merged(&[cuboid([0.0; 3], [30.0, 20.0, 3.0]), cuboid([9.0, 9.0, 3.0], [9.6, 9.6, 5.0])]), 0.0, true).unwrap();
        assert_eq!((n.widest, n.left_out, n.small), (Some(20.0), 0, 1));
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

    type Loop = Vec<[f64; 2]>;

    /// A plate from the height `z[0]` to `z[1]` with these outlines, holes among them, whichever way round.
    pub fn prism(loops: &[Loop], z: [f64; 2]) -> Mesh {
        let edges: Vec<Edge> = loops.iter().flat_map(|l| (0..l.len()).map(|k| [l[k], l[(k + 1) % l.len()]])).filter(|e| e[0] != e[1]).collect();
        let mut m = Mesh { points: Vec::new(), triangles: Vec::new(), shift: [0.0; 3] };
        let mut quad = |ps: [[f64; 3]; 4]| {
            let n = m.points.len();
            m.points.extend(ps);
            m.triangles.extend([[n, n + 1, n + 2], [n, n + 2, n + 3]]);
        };
        let at = |e: &Edge, v: f64| e[0][0] + (e[1][0] - e[0][0]) * (v - e[0][1]) / (e[1][1] - e[0][1]);
        let crossing = |v: f64| {
            let mut c: Vec<&Edge> = edges.iter().filter(|e| (e[0][1] > v) != (e[1][1] > v)).collect();
            c.sort_by(|x, y| at(x, v).total_cmp(&at(y, v)));
            c
        };
        // The flat faces, in bands from corner to corner.
        let mut vs: Vec<f64> = edges.iter().map(|e| e[0][1]).collect();
        vs.sort_by(f64::total_cmp);
        vs.dedup();
        for w in vs.windows(2).filter(|w| w[1] - w[0] > 1e-9) {
            for c in crossing((w[0] + w[1]) / 2.0).chunks(2) {
                let ps = [(c[0], w[0]), (c[1], w[0]), (c[1], w[1]), (c[0], w[1])].map(|(e, v)| [at(e, v), v]);
                quad(ps.map(|p| [p[0], p[1], z[1]]));
                quad([ps[3], ps[2], ps[1], ps[0]].map(|p| [p[0], p[1], z[0]]));
            }
        }
        // The walls, with the plate on the left as each one is walked along.
        for &[a, b] in &edges {
            let long = (b[0] - a[0]).hypot(b[1] - a[1]);
            let left = [(a[0] + b[0]) / 2.0 - (b[1] - a[1]) / long * 1e-4, (a[1] + b[1]) / 2.0 + (b[0] - a[0]) / long * 1e-4];
            let inside = crossing(left[1]).iter().filter(|e| at(e, left[1]) < left[0]).count() % 2 == 1;
            let (a, b) = if inside { (a, b) } else { (b, a) };
            quad([[a[0], a[1], z[0]], [b[0], b[1], z[0]], [b[0], b[1], z[1]], [a[0], a[1], z[1]]]);
        }
        m
    }

    fn turned(l: &[[f64; 2]], deg: f64) -> Loop {
        let (s, c) = deg.to_radians().sin_cos();
        l.iter().map(|p| [c * p[0] - s * p[1], s * p[0] + c * p[1]]).collect()
    }

    /// An arc about `at` from one angle to another, in `n` steps.
    fn arc(at: [f64; 2], r: f64, from: f64, to: f64, n: usize) -> Loop {
        (0..=n).map(|k| (from + (to - from) * k as f64 / n as f64).to_radians()).map(|a| [at[0] + r * a.cos(), at[1] + r * a.sin()]).collect()
    }

    /// A plate `wide` x `long` with these points along its far side, from the right to the left.
    fn plate(wide: f64, long: f64, far: &[[f64; 2]]) -> Loop {
        [&[[0.0, 0.0], [wide, 0.0], [wide, long]], far, &[[0.0, long]]].concat()
    }

    /// A tab from `u` on, `wide` and `deep`, on a side at `v`.
    fn tab(u: f64, v: f64, wide: f64, deep: f64) -> Loop {
        vec![[u + wide, v], [u + wide, v + deep], [u, v + deep], [u, v]]
    }

    /// The widest cutter in a 3 mm plate of these outlines, the same however it lies and in either block.
    fn fits(loops: &[Loop]) -> Option<f64> {
        let want = widest(&prism(loops, [0.0, 3.0]), 0.0, true);
        for deg in [90.0, 33.0] {
            let l: Vec<Loop> = loops.iter().map(|l| turned(l, deg)).collect();
            assert_eq!(widest(&prism(&l, [0.0, 3.0]), 0.0, true), want, "turned {deg}");
            assert_eq!(widest(&prism(&l, [-3.0, 0.0]), 0.0, false), want, "turned {deg}, in the bottom block");
        }
        want
    }

    #[test]
    fn a_short_tab_is_no_corner() {
        assert_eq!(fits(&[plate(40.0, 40.0, &tab(18.0, 40.0, 3.0, 3.0))]), Some(3.0));
        assert_eq!(fits(&[plate(60.0, 60.0, &tab(28.0, 60.0, 4.0, 4.0))]), Some(4.0));
        // However short, also at the plate's end, and in inches: 1/8 and 1/4.
        for (wide, deep, want) in [(3.0, 1.0, 3.0), (3.0, 0.2, 3.0), (4.0, 1.0, 4.0), (15.0, 2.0, 12.0), (3.175, 3.175, 3.0), (6.35, 3.175, 6.0), (4.0, 12.0, 4.0)] {
            assert_eq!(fits(&[plate(40.0, 40.0, &tab(18.0, 40.0, wide, deep))]), Some(want), "{wide} x {deep}");
            assert_eq!(fits(&[plate(40.0, 40.0, &tab(0.0, 40.0, wide, deep)[..3])]), Some(want), "{wide} x {deep} at the end");
        }
    }

    #[test]
    fn a_short_neck_is_no_corner() {
        let neck = |wide: f64, long: f64| {
            let (a, b, v) = (30.0 - long / 2.0, 30.0 + long / 2.0, 15.0 - wide / 2.0);
            let w = v + wide;
            vec![[0.0, 0.0], [a, 0.0], [a, v], [b, v], [b, 0.0], [60.0, 0.0], [60.0, 30.0], [b, 30.0], [b, w], [a, w], [a, 30.0], [0.0, 30.0]]
        };
        for (wide, long, want) in [(4.0, 1.0, 4.0), (4.0, 0.1, 4.0), (2.2, 3.0, 2.0), (9.0, 1.0, 8.0)] {
            assert_eq!(fits(&[neck(wide, long)]), Some(want), "{wide} x {long}");
        }
        // Between two points, and between a round post and the wall.
        let points = vec![[0.0, 0.0], [27.0, 0.0], [30.0, 13.0], [33.0, 0.0], [60.0, 0.0], [60.0, 30.0], [33.0, 30.0], [30.0, 17.0], [27.0, 30.0], [0.0, 30.0]];
        assert_eq!(fits(&[points]), Some(4.0));
        assert_eq!(fits(&[plate(60.0, 40.0, &[]), arc([30.0, 28.0], 9.0, 0.0, 354.0, 59)]), Some(3.0));
    }

    #[test]
    fn tabs_of_every_kind_count() {
        // 4 mm wide, leaning 30 degrees: its sides meet the plate's side at 40 mm.
        let (s, c) = 30f64.to_radians().sin_cos();
        let side = |across: f64, v: f64| [20.0 + across / c + (v - 40.0) * s / c, v];
        let lean = vec![side(2.0, 40.0), [20.0 + 2.0 * c + 6.0 * s, 40.0 - 2.0 * s + 6.0 * c], [20.0 - 2.0 * c + 6.0 * s, 40.0 + 2.0 * s + 6.0 * c], side(-2.0, 40.0)];
        assert_eq!(fits(&[plate(40.0, 40.0, &lean)]), Some(4.0));
        // On a round part 40 mm across.
        let a = (1.5f64 / 20.0).asin().to_degrees();
        assert_eq!(fits(&[[arc([0.0; 2], 20.0, 90.0 + a, 450.0 - a, 120), vec![[1.5, 23.0], [-1.5, 23.0]]].concat()]), Some(3.0));
        // Two side by side: the narrower one counts, however near.
        assert_eq!(fits(&[plate(40.0, 40.0, &[tab(22.0, 40.0, 5.0, 4.0), tab(17.0, 40.0, 4.0, 4.0)].concat())]), Some(4.0));
        assert_eq!(fits(&[plate(40.0, 40.0, &[tab(21.5, 40.0, 4.0, 4.0), tab(17.0, 40.0, 4.0, 4.0)].concat())]), Some(4.0));
        // In a post that stands in the cavity: a hole in the part.
        let hole = vec![[20.0, 20.0], [40.0, 20.0], [40.0, 40.0], [31.0, 40.0], [31.0, 37.0], [28.0, 37.0], [28.0, 40.0], [20.0, 40.0]];
        assert_eq!(fits(&[plate(60.0, 60.0, &[]), hole]), Some(3.0));
        // With a round end; and half round, 4 mm across.
        let end = [vec![[21.5, 40.0]], arc([20.0, 42.0], 1.5, 0.0, 180.0, 24), vec![[18.5, 40.0]]].concat();
        assert_eq!(fits(&[plate(40.0, 40.0, &end)]), Some(3.0));
        assert_eq!(fits(&[plate(40.0, 40.0, &arc([20.0, 40.0], 2.0, 0.0, 180.0, 24))]), Some(4.0));
        // A square point: a cutter touches both its sides, 2.12 mm long, only up to that radius.
        assert_eq!(fits(&[plate(40.0, 40.0, &[[21.5, 40.0], [20.0, 41.5], [18.5, 40.0]])]), Some(4.0));
    }

    #[test]
    fn a_tab_with_round_lips_counts() {
        // 1 mm round at its foot, then 8 mm wide.
        for (deep, want) in [(1.5, 8.0), (3.0, 8.0), (9.0, 8.0)] {
            let l = [arc([25.0, 41.0], 1.0, 270.0, 180.0, 12), vec![[24.0, 40.0 + deep], [16.0, 40.0 + deep]], arc([15.0, 41.0], 1.0, 0.0, -90.0, 12)].concat();
            assert_eq!(fits(&[plate(40.0, 40.0, &l)]), Some(want), "{deep}");
        }
    }

    #[test]
    fn the_flats_of_a_round_end_are_no_narrow_place() {
        // A coarse mesh makes few flats of a round end: a 2.01 mm slot still takes 2 mm, and a 1.95 mm one doesn't.
        for (wide, want) in [(2.01, 2.0), (1.95, 1.5)] {
            for n in 5..=9 {
                let r = wide / 2.0;
                let slot = [arc([20.0, 4.0], r, 0.0, 180.0, n), arc([20.0, -4.0], r, 180.0, 360.0, n)].concat();
                assert_eq!(fits(&[slot]), Some(want), "{wide} in {n}");
            }
        }
    }

    #[test]
    fn no_tab_gets_a_cutter_wider_than_itself() {
        let mut narrower = Vec::new();
        for k in 0..600usize {
            // Spread evenly, and the same in every run.
            let part = |by: f64| (k as f64 * by).fract();
            let (wide, deep, lean) = (2.0 + 10.0 * part(0.618034), 0.1 + 8.0 * part(0.414214).powi(2), -40.0 + 80.0 * part(0.732051));
            let (s, c) = f64::to_radians(lean).sin_cos();
            let at = |across: f64, out: f64| [20.0 + across * c + out * s, 40.0 - across * s + out * c];
            // Its sides begin on the plate's side, and it is `deep` where it is shallowest.
            let foot = |across: f64| [20.0 + across / c, 40.0];
            let (h, out) = (wide / 2.0, deep + wide / 2.0 * (s / c).abs());
            let end = match k % 3 {
                0 => vec![at(h, out), at(-h, out)],
                1 => vec![at(h, out), at(h * 0.7, out + h * 0.3), at(-h * 0.7, out + h * 0.3), at(-h, out)],
                _ => arc([0.0; 2], h, 0.0, 180.0, 40).iter().map(|p| at(p[0], out + p[1])).collect(),
            };
            let got = widest(&prism(&[plate(40.0, 40.0, &[vec![foot(h)], end, vec![foot(-h)]].concat())], [0.0, 3.0]), 0.0, true);
            let want = TRIED.into_iter().rfind(|&d| d <= wide + 2.0 * FIT);
            let what = format!("{k}: {wide:.3} x {deep:.3} leaning {lean:.1}, end {}: {got:?}, not {want:?}", k % 3);
            assert!(got <= want, "{what}");
            if got < want {
                narrower.push(what);
            }
        }
        // Where the width is a hair from a cutter's, the flats of a round end may make it the next one down.
        assert!(narrower.len() <= 3, "{}: {}", narrower.len(), narrower[..narrower.len().min(12)].join("\n"));
    }

    /// Stairs beside round holes of 3.2 mm with 3 mm between them, all through: the holes are the same at every depth.
    fn holes(n: [usize; 2], steps: usize) -> Mesh {
        let at = |k: usize| 5.6 + 6.2 * k as f64;
        let mut loops: Vec<Loop> = (0..n[0] * n[1]).map(|k| arc([at(k % n[0]), at(k / n[0])], 1.6, 1.0, 1.0 + 360.0 * 31.0 / 32.0, 31)).collect();
        loops.push(Vec::new());
        let last = loops.len() - 1;
        let (u, v) = (at(n[0] - 1) + 5.6, at(n[1] - 1) + 5.6);
        let step = |k: usize| {
            let end = u + 2.0 * (steps - 1 - k) as f64;
            loops[last] = vec![[0.0, 0.0], [end, 0.0], [end, v], [0.0, v]];
            prism(&loops, [0.5 * k as f64, 0.5 * (k + 1) as f64])
        };
        Mesh::merged(&(0..steps).map(step).collect::<Vec<_>>())
    }

    #[test]
    fn many_holes_through_the_part_are_all_followed() {
        for (n, steps) in [([5, 4], 1), ([10, 10], 11), ([19, 9], 20)] {
            let n = need(&holes(n, steps), 0.0, true).unwrap();
            assert_eq!((n.widest, n.unfollowed, n.left_out), (Some(3.0), 0, 0));
        }
        // The other block has the same holes, and does not follow them again.
        let mut m = holes([10, 10], 6);
        let mut low = m.clone();
        low.points.iter_mut().for_each(|p| p[2] = -p[2]);
        low.triangles.iter_mut().for_each(|t| t.swap(1, 2));
        m = Mesh::merged(&[m, low]);
        let [top, bottom] = needs(&m, 0.0).map(Option::unwrap);
        assert_eq!((top.widest, top.unfollowed, bottom.widest, bottom.unfollowed), (Some(3.0), 0, Some(3.0), 0));
    }

    #[test]
    fn a_thousand_teeth_too_low_to_count_are_too_much_work_and_no_refusal() {
        // 250 on each side, 0.2 mm wide and 0.008 mm high: any cutter gets along them, but there are too many to follow.
        let (h, mut l) = (37.0, Vec::new());
        for (c, s) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
            let mut put = |x: f64, y: f64| l.push([c * x - s * y, s * x + c * y]);
            put(-h, -h);
            for i in 0..250 {
                let x = 12.0 - h + 0.2 * f64::from(i);
                put(x, -h);
                put(x + 0.1, -h - 0.008);
            }
        }
        for n in needs(&prism(&[l], [-3.0, 3.0]), 0.0).map(Option::unwrap) {
            assert!(!n.sure() && n.unfollowed > 0, "{n:?}");
        }
    }

    #[test]
    fn walls_that_do_not_close_are_counted() {
        let mut m = cuboid([0.0; 3], [30.0, 20.0, 5.0]);
        assert_eq!(need(&m, 0.0, true).unwrap().unfollowed, 0);
        // Without one half of a side: open at both depths.
        m.triangles.pop();
        let n = need(&m, 0.0, true).unwrap();
        assert!(n.widest.is_some() && n.unfollowed > 0, "{n:?}");
    }

    #[test]
    fn a_tab_on_a_higher_floor_counts_in_its_own_block() {
        // Up to the parting a plain plate, and above it one with a tab.
        let m = Mesh::merged(&[prism(&[plate(40.0, 40.0, &[])], [-5.0, 0.0]), prism(&[plate(40.0, 30.0, &tab(18.0, 30.0, 3.0, 3.0))], [0.0, 4.0])]);
        assert_eq!((widest(&m, 0.0, true), widest(&m, 0.0, false)), (Some(3.0), Some(20.0)));
        // A raised pad with the tab: only the pad's own depth shows it.
        let m = Mesh::merged(&[prism(&[plate(60.0, 60.0, &[])], [0.0, 3.0]), prism(&[plate(40.0, 30.0, &tab(18.0, 30.0, 3.0, 3.0))], [3.0, 5.0])]);
        assert_eq!(widest(&m, 0.0, true), Some(3.0));
    }

    #[test]
    fn a_real_corner_still_takes_the_widest() {
        let rounded = [([37.0, 37.0], 0.0), ([3.0, 37.0], 90.0), ([3.0, 3.0], 180.0), ([37.0, 3.0], 270.0)].map(|(at, a)| arc(at, 3.0, a, a + 90.0, 8)).concat();
        for (what, l) in [
            ("square", vec![plate(40.0, 40.0, &[])]),
            ("a step", vec![plate(60.0, 40.0, &[[30.0, 40.0], [30.0, 41.0], [0.0, 41.0]])]),
            ("an L", vec![vec![[0.0, 0.0], [60.0, 0.0], [60.0, 25.0], [25.0, 25.0], [25.0, 60.0], [0.0, 60.0]]]),
            ("rounded", vec![rounded]),
            ("eight-sided", vec![arc([0.0; 2], 25.0, 0.0, 315.0, 7)]),
            ("round", vec![arc([0.0; 2], 20.0, 0.0, 357.0, 119)]),
            ("20 mm wide", vec![plate(20.0, 40.0, &[])]),
            ("a hole", vec![plate(60.0, 60.0, &[]), arc([30.0, 30.0], 5.0, 0.0, 350.0, 35)]),
            ("a cut corner", vec![vec![[0.0, 0.0], [60.0, 0.0], [60.0, 40.0], [2.0, 40.0], [0.0, 38.0]]]),
            ("a leaning step", vec![plate(60.0, 40.0, &[[30.0, 40.0], [29.5, 41.0], [0.0, 41.0]])]),
            ("a step with a round lip", vec![plate(60.0, 40.0, &[arc([30.5, 40.5], 0.5, 270.0, 180.0, 9), vec![[30.0, 42.0], [0.0, 42.0]]].concat())]),
            ("a step on a round", vec![[arc([0.0; 2], 20.0, 10.0, 190.0, 60), arc([0.0; 2], 21.0, 190.0, 370.0, 60)].concat()]),
        ] {
            assert_eq!(fits(&l), Some(20.0), "{what}");
        }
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
