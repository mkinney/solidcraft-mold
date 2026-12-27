//! An injection mold's layout from numbers alone: where several cavities go, the runners that
//! feed them, how much plastic a shot takes and the force to hold the mold shut, and the side
//! actions that free undercuts. No host calls: tested natively.
//!
//! All in the mold's frame (u, v across, w the pull).

use crate::plan::{Bounds, Grid, Undercut};
use std::f64::consts::PI;

/// The cavities' arrangement: one, a pair side by side along u, or two columns of 2, 3 or 4.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub cols: usize,
    pub rows: usize,
    /// Each cavity's offset (u, v) from the part's own place, row by row from -v.
    pub offsets: Vec<(f64, f64)>,
}

impl Layout {
    /// `count` cavities of a part `size` (u, v) across, `gap` apart.
    #[cfg(test)]
    pub fn new(count: usize, size: (f64, f64), gap: f64) -> Result<Layout, String> {
        if ![1, 2, 4, 6, 8].contains(&count) {
            return Err(format!("{count} cavities: choose 1, 2, 4, 6 or 8"));
        }
        Ok(Layout::sized(&vec![size; count], gap))
    }

    /// Cavities of their own sizes (u, v) across, `gap` apart: one, or two columns filled row by
    /// row from -v, each column as wide as its widest cavity and each row as deep as its deepest.
    /// The offsets are each cavity's middle, from the layout's middle.
    pub fn sized(sizes: &[(f64, f64)], gap: f64) -> Layout {
        let n = sizes.len().max(1);
        let cols = if n == 1 { 1 } else { 2 };
        let rows = n.div_ceil(cols);
        let mut widths = vec![0.0f64; cols];
        let mut depths = vec![0.0f64; rows];
        for (k, s) in sizes.iter().enumerate() {
            widths[k % cols] = widths[k % cols].max(s.0);
            depths[k / cols] = depths[k / cols].max(s.1);
        }
        let middles = |sizes: &[f64]| -> Vec<f64> {
            let total: f64 = sizes.iter().sum::<f64>() + gap * (sizes.len() as f64 - 1.0);
            let mut at = -total / 2.0;
            sizes
                .iter()
                .map(|s| {
                    let m = at + s / 2.0;
                    at += s + gap;
                    m
                })
                .collect()
        };
        let (us, vs) = (middles(&widths), middles(&depths));
        let offsets = (0..sizes.len()).map(|k| (us[k % cols], vs[k / cols])).collect();
        Layout { cols, rows, offsets }
    }

    pub fn count(&self) -> usize {
        self.offsets.len()
    }
}

/// A straight run of the feed, from `from` to `to` (u, v) at the parting height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub from: (f64, f64),
    pub to: (f64, f64),
}

impl Run {
    pub fn length(&self) -> f64 {
        ((self.to.0 - self.from.0).powi(2) + (self.to.1 - self.from.1).powi(2)).sqrt()
    }
}

/// The feed of a mold of several cavities, gated on their -v sides: a main runner along u under
/// each row, a cross runner along v between the two columns joining them, and the sprue on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Feed {
    pub sprue: (f64, f64),
    /// The main and cross runners.
    pub runners: Vec<Run>,
    /// From each main runner up to each cavity's gate: one per cavity, in layout order.
    pub branches: Vec<Run>,
    /// Each cavity's flow length from the sprue to its gate.
    pub flow: Vec<f64>,
}

/// The feed for cavities whose -v gate (its outer end) is at `gates[i]` (u, v), each in a
/// pocket reaching `pocket` below the cavity's -v side (`low[i]` is that side's v).
pub fn feed(layout: &Layout, gates: &[(f64, f64)], low: &[f64], pocket: f64, runner: f64) -> Feed {
    let centre_u = gates.iter().map(|g| g.0).sum::<f64>() / gates.len() as f64;
    let row = |j: usize| (0..gates.len()).filter(move |k| k / layout.cols == j);
    // Each row's main runner, clear below its pockets.
    let mains: Vec<f64> = (0..layout.rows).map(|j| row(j).map(|k| low[k]).fold(f64::INFINITY, f64::min) - pocket - runner / 2.0 - 1.5).collect();
    let mut runners = Vec::new();
    for (j, &v) in mains.iter().enumerate() {
        let (a, b) = row(j).fold((centre_u, centre_u), |(a, b), k| (a.min(gates[k].0), b.max(gates[k].0)));
        if b > a {
            runners.push(Run { from: (a, v), to: (b, v) });
        }
    }
    let sprue = (centre_u, (mains[0] + mains[mains.len() - 1]) / 2.0);
    if mains.len() > 1 {
        runners.push(Run { from: (centre_u, mains[0]), to: (centre_u, mains[mains.len() - 1]) });
    }
    let mut branches = Vec::new();
    let mut flow = Vec::new();
    for (k, g) in gates.iter().enumerate() {
        let v = mains[k / layout.cols];
        let branch = Run { from: (g.0, v), to: *g };
        flow.push((sprue.1 - v).abs() + (sprue.0 - g.0).abs() + branch.length());
        branches.push(branch);
    }
    Feed { sprue, runners, branches, flow }
}

/// A frustum's volume (a tapered sprue).
pub fn frustum(r1: f64, r2: f64, h: f64) -> f64 {
    PI * h / 3.0 * (r1 * r1 + r1 * r2 + r2 * r2)
}

/// A round runner's volume.
pub fn rod(d: f64, length: f64) -> f64 {
    PI * d * d / 4.0 * length
}

/// The plastic in the sprue on through the plate above the inserts (a holder's back, a mold
/// base's top clamp plate), `thick` mm, `d` across, mm³: below the deepest of the press's seats
/// (diameter, depth) cut in that plate, where the nozzle meets it.
pub fn sprue_below_seats_mm3(thick: f64, d: f64, seats: &[(f64, f64)]) -> f64 {
    let deepest = seats.iter().map(|x| x.1).fold(0.0, f64::max);
    rod(d, (thick - deepest).max(0.0))
}

/// The shot and the press it needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub parts_mm3: f64,
    pub feed_mm3: f64,
    pub projected_mm2: f64,
    /// N.
    pub clamp: f64,
}

impl Shot {
    pub fn total_mm3(&self) -> f64 {
        self.parts_mm3 + self.feed_mm3
    }
    /// The force to keep the mold shut against `pressure` MPa (N/mm²) over the projected area.
    pub fn new(parts_mm3: f64, feed_mm3: f64, projected_mm2: f64, pressure: f64) -> Shot {
        Shot { parts_mm3, feed_mm3, projected_mm2, clamp: projected_mm2 * pressure }
    }
}

/// The area a part covers seen along the pull: columns with material on a fine grid.
pub fn projected_area(columns_with_material: usize, grid: &Grid) -> f64 {
    let cell = grid.bounds.size(0) / grid.n as f64 * grid.bounds.size(1) / grid.n as f64;
    columns_with_material as f64 * cell
}

/// A block of mold that holds the part where the inserts can't pull straight off, and how to
/// take it out sideways.
#[derive(Clone, Debug, PartialEq)]
pub struct Trapped {
    /// The mold it is in: the top (cavity) insert or the bottom (core).
    pub top: bool,
    pub bounds: Bounds,
    pub columns: usize,
    /// The mold it traps, mm³ (each column's cell times the heights it traps).
    pub volume: f64,
    /// Which of `locked` it holds.
    pub members: Vec<usize>,
}

/// Less mold than this trapped (mm³) is a sliver, not an undercut: where the parting surface,
/// straight between its rays, dips a fraction of a millimetre past a rim. Real undercuts trap
/// tens to thousands (a 4 mm side hole 23, a snap bead 143).
pub const SLIVER_MM3: f64 = 2.0;

/// A piece of a split smaller than this (mm³) is kernel debris where cut faces meet, not a sliver
/// worth reshaping the parting surface for: it is removed. Real slivers are tenths to units of a
/// cubic millimetre; debris seen in tests is under 0.1.
pub const DEBRIS_MM3: f64 = 0.1;

/// Groups locked columns (with the mold heights each traps, `w0..w1`) into blocks: columns next
/// to each other (diagonals too) in the same insert go together; slivers left out. At most
/// `most`, largest first.
pub fn trapped(grid: &Grid, locked: &[(Undercut, f64, f64)], most: usize) -> Vec<Trapped> {
    let mut seen = vec![false; locked.len()];
    let mut out = Vec::new();
    let cell = (grid.bounds.size(0) / grid.n as f64, grid.bounds.size(1) / grid.n as f64);
    for s in 0..locked.len() {
        if seen[s] {
            continue;
        }
        seen[s] = true;
        let mut group = vec![s];
        let mut k = 0;
        while k < group.len() {
            let (a, _, _) = locked[group[k]];
            let (ai, aj) = (a.column / grid.n, a.column % grid.n);
            for t in 0..locked.len() {
                if seen[t] || locked[t].0.top != a.top {
                    continue;
                }
                let (bi, bj) = (locked[t].0.column / grid.n, locked[t].0.column % grid.n);
                if ai.abs_diff(bi) <= 1 && aj.abs_diff(bj) <= 1 {
                    seen[t] = true;
                    group.push(t);
                }
            }
            k += 1;
        }
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for &g in &group {
            let (x, w0, w1) = locked[g];
            let (u, v) = grid.column(x.column);
            min = [min[0].min(u - cell.0 / 2.0), min[1].min(v - cell.1 / 2.0), min[2].min(w0)];
            max = [max[0].max(u + cell.0 / 2.0), max[1].max(v + cell.1 / 2.0), max[2].max(w1)];
        }
        let volume = group.iter().map(|&g| (locked[g].2 - locked[g].1).max(0.0)).sum::<f64>() * cell.0 * cell.1;
        if volume >= SLIVER_MM3 {
            out.push(Trapped { top: locked[s].0.top, bounds: Bounds { min, max }, columns: group.len(), volume, members: group });
        }
    }
    out.sort_by(|a, b| b.columns.cmp(&a.columns));
    out.truncate(most);
    out
}

/// Puts the regions that are one opening together: a parting surface that winds up and down through a
/// hole gives some of its columns to the top insert and some to the bottom. Largest first.
pub fn one_opening_each(grid: &Grid, locked: &[(Undercut, f64, f64)], mut regions: Vec<Trapped>) -> Vec<Trapped> {
    let joined = |x: &Trapped, y: &Trapped| {
        x.members.iter().any(|&i| {
            y.members.iter().any(|&j| {
                let ((a, a0, a1), (b, b0, b1)) = (locked[i], locked[j]);
                near(grid, a.column, b.column) && a0 <= b1 + 0.01 && b0 <= a1 + 0.01
            })
        })
    };
    let mut i = 0;
    while i < regions.len() {
        match (i + 1..regions.len()).find(|&j| joined(&regions[i], &regions[j])) {
            None => i += 1,
            Some(j) => {
                let other = regions.remove(j);
                let x = &mut regions[i];
                x.top |= other.top;
                for k in 0..3 {
                    x.bounds.min[k] = x.bounds.min[k].min(other.bounds.min[k]);
                    x.bounds.max[k] = x.bounds.max[k].max(other.bounds.max[k]);
                }
                x.columns += other.columns;
                x.volume += other.volume;
                x.members.extend(other.members);
                i = 0;
            }
        }
    }
    regions.sort_by(|a, b| b.columns.cmp(&a.columns));
    regions
}

/// Whether two of the grid's columns are next to each other (diagonals too), or the same.
pub fn near(grid: &Grid, a: usize, b: usize) -> bool {
    (a / grid.n).abs_diff(b / grid.n) <= 1 && (a % grid.n).abs_diff(b % grid.n) <= 1
}

/// One of the four ways a side action can pull, across the pull: along +u, -u, +v or -v.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    /// 0 for u, 1 for v.
    pub axis: usize,
    pub sign: f64,
}

impl Way {
    pub const ALL: [Way; 4] = [Way { axis: 0, sign: -1.0 }, Way { axis: 0, sign: 1.0 }, Way { axis: 1, sign: -1.0 }, Way { axis: 1, sign: 1.0 }];
}

/// The ways a side action of cavity `k` may pull without running into another cavity or the
/// feed. One cavity: any way but the gate's side. Several: only out of the layout's outer sides,
/// and never to -v, where the runners are.
pub fn outward(layout: &Layout, k: usize, gate: Way) -> Vec<Way> {
    if layout.count() == 1 {
        return Way::ALL.into_iter().filter(|w| *w != gate).collect();
    }
    let (i, j) = (k % layout.cols, k / layout.cols);
    Way::ALL
        .into_iter()
        .filter(|w| match (w.axis, w.sign > 0.0) {
            (0, false) => i == 0,
            (0, true) => i + 1 == layout.cols,
            (_, true) => j + 1 == layout.rows,
            _ => false,
        })
        .collect()
}

/// Whether a side action's box (u, v from `min` to `max`) comes within `r` of any of `points`
/// (the alignment keys), which it would cut in two.
pub fn hits(min: [f64; 3], max: [f64; 3], points: &[(f64, f64)], r: f64) -> bool {
    points.iter().any(|&(u, v)| u > min[0] - r && u < max[0] + r && v > min[1] - r && v < max[1] + r)
}

/// Whether the part's runs fill more than half of `lo` to `hi` along their line.
pub fn mostly_filled(runs: &[(f64, f64)], lo: f64, hi: f64) -> bool {
    let filled: f64 = runs.iter().map(|&(a, b)| (b.min(hi) - a.max(lo)).max(0.0)).sum();
    filled > (hi - lo) / 2.0
}

/// Whether a side action can pull along `way`: on a line along it, the part's runs (along the
/// line, increasing) from where the block starts (`start`, the block's back face) out: the
/// action is blocked if mold lies before any of the part's material, or between two pieces of
/// it. `runs` are along the axis, increasing; for a negative way they are mirrored here.
pub fn clear(runs: &[(f64, f64)], start: f64, way: Way, tol: f64) -> bool {
    let along: Vec<(f64, f64)> = if way.sign > 0.0 {
        runs.iter().filter(|r| r.1 > start + tol).map(|&(a, b)| (a.max(start), b)).collect()
    } else {
        let mut m: Vec<(f64, f64)> = runs.iter().filter(|r| r.0 < start - tol).map(|&(a, b)| (-b.min(start), -a)).collect();
        m.sort_by(|x, y| x.0.total_cmp(&y.0));
        m
    };
    let from = if way.sign > 0.0 { start } else { -start };
    match along.as_slice() {
        [] => true,
        [only] => only.0 <= from + tol,
        _ => false,
    }
}

/// Whether a block from the region `b` out along `way` leads through another wall of the part: `line`
/// gives the part's runs along the way's axis at (across, height), `grow` how far the block reaches
/// past the region across and up and down, `part` the part's box. Either the block would catch on
/// that wall, or the wall lies round its way out (a larger window opposite): that window needs a
/// block of its own, and the mold between the two is the core's.
pub fn through_a_wall(line: &dyn Fn(f64, f64) -> Vec<(f64, f64)>, b: &Bounds, way: Way, grow: (f64, f64), part: &Bounds) -> bool {
    // Less mold than this (mm) before a wall is a wall that leans or curves.
    const GAP: f64 = 0.5;
    const LOOKS: usize = 24;
    let (a, c) = (way.axis, 1 - way.axis);
    let (start, far) = if way.sign > 0.0 { (b.min[a], b.max[a]) } else { (-b.max[a], -b.min[a]) };
    let wall = |x: f64, w: f64| {
        let mut runs = line(x, w);
        if way.sign < 0.0 {
            runs = runs.into_iter().rev().map(|r| (-r.1, -r.0)).collect();
        }
        let mut last = start;
        runs.iter().filter(|r| r.1 > start).any(|r| {
            let gap = r.0 - last;
            last = last.max(r.1);
            r.0 > far + GAP && gap > GAP
        })
    };
    let between = |lo: f64, hi: f64, i: usize, n: usize| lo + (hi - lo) * i as f64 / (n - 1) as f64;
    // (Not on the block's very edges, which can lie in a face.)
    let (gc, gw) = (0.98 * grow.0, 0.98 * grow.1);
    if (0..9).any(|i| (0..9).any(|j| wall(between(b.min[c] - gc, b.max[c] + gc, i, 9), between(b.min[2] - gw, b.max[2] + gw, j, 9)))) {
        return true;
    }
    let beside = |edge: f64, end: f64| (0..LOOKS).any(|k| (0..3).any(|j| wall(between(edge, end, k, LOOKS + 1), between(b.min[2], b.max[2], j, 3))));
    let over = |edge: f64, end: f64| (0..LOOKS).any(|k| (0..3).any(|i| wall(between(b.min[c], b.max[c], i, 3), between(edge, end, k, LOOKS + 1))));
    beside(b.min[c], part.min[c]) && beside(b.max[c], part.max[c]) && (over(b.min[2], part.min[2]) || over(b.max[2], part.max[2]))
}

/// The region `b` as wide as its opening really is, for a slide along `axis`. A slide's tip reaches half
/// a `cell` past the region on each side; where the opening gets shallow toward its side (a blind hole
/// in a round wall), the grid's columns can miss more of it than that, and the mold there would stay
/// locked in the part. `column` gives the part's runs along the pull at (u, v). Less than
/// [`DEBRIS_MM3`] missed on a side is left as it is.
pub fn whole_width(column: &dyn Fn(f64, f64) -> Vec<(f64, f64)>, b: &Bounds, axis: usize, cell: (f64, f64)) -> Bounds {
    const STEP: f64 = 0.05;
    const ALONG: usize = 40;
    let c = 1 - axis;
    let (long, across) = if axis == 0 { cell } else { (cell.1, cell.0) };
    let (from, to) = (b.min[axis] - long, b.max[axis] + long);
    let dx = (to - from) / ALONG as f64;
    // The mold shut in between two pieces of the part at the region's heights, all along, mm².
    let shut = |x: f64| -> f64 {
        (0..ALONG)
            .map(|i| {
                let t = from + dx * (i as f64 + 0.5);
                let runs = if axis == 0 { column(t, x) } else { column(x, t) };
                runs.windows(2).map(|r| (r[0].1, r[1].0)).filter(|g| g.0 < b.max[2] && g.1 > b.min[2]).map(|g| (g.1 - g.0).max(0.0)).sum::<f64>() * dx
            })
            .sum()
    };
    let missed = |edge: f64, sign: f64| {
        let (mut reach, mut volume) = (0.0, 0.0);
        // (Two cells at most: columns further off than that would have seen it.)
        for i in 0..(2.0 * across / STEP).ceil() as usize {
            let area = shut(edge + sign * STEP * (i as f64 + 0.5));
            if area <= 1e-6 {
                break;
            }
            (reach, volume) = (STEP * (i + 1) as f64, volume + area * STEP);
        }
        // (One that ends in the first step is as good as reached.)
        if reach > 1.5 * STEP && volume > DEBRIS_MM3 { reach } else { 0.0 }
    };
    let mut out = *b;
    out.min[c] -= missed(b.min[c] - across / 2.0, -1.0);
    out.max[c] += missed(b.max[c] + across / 2.0, 1.0);
    out
}

/// The region `b` as high as its opening really is. A slide's tip reaches `grown` past the region up and
/// down; between two of the grid's columns a round hole can go further than that (a small hole in a long
/// part), and the mold in its crown would stay locked in the part. `gaps` gives the mold locked at
/// (u, v), as heights. More than `most` past the tip is not the same opening's, and less than
/// [`DEBRIS_MM3`] missed over and under it is left as it is.
pub fn whole_height(gaps: &dyn Fn(f64, f64) -> Vec<(f64, f64)>, b: &Bounds, grown: f64, most: f64) -> Bounds {
    const N: usize = 40;
    let (du, dv) = (b.size(0) / N as f64, b.size(1) / N as f64);
    // How far past the tip the opening goes, under it and over it, and the mold missed there, mm³.
    let mut missed = [(0.0f64, 0.0f64); 2];
    for i in 0..N * N {
        let (u, v) = (b.min[0] + du * ((i / N) as f64 + 0.5), b.min[1] + dv * ((i % N) as f64 + 0.5));
        for (w0, w1) in gaps(u, v).into_iter().filter(|g| g.0 < b.max[2] && g.1 > b.min[2]) {
            for (x, past) in missed.iter_mut().zip([b.min[2] - grown - w0, w1 - b.max[2] - grown]) {
                if past > 0.0 && past <= most {
                    *x = (x.0.max(past), x.1 + past * du * dv);
                }
            }
        }
    }
    let mut out = *b;
    if missed[0].1 + missed[1].1 > DEBRIS_MM3 {
        // (A little more: the mesh's facets cut a round hole's crown off.)
        let [under, over] = missed.map(|(reach, _)| if reach > 0.0 { reach + 0.05 } else { 0.0 });
        out.min[2] -= under;
        out.max[2] += over;
    }
    out
}

/// A side action's tip in the wall its opening goes through: places along the way's axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tip {
    /// Where it starts, and where the wall ends on its far side.
    pub from: f64,
    pub wall_to: f64,
    /// How far the core insert, left in the opening behind the tip, stands out past the wall's face
    /// under the opening, which has to pass it as the part is pushed off, mm: the face curves or
    /// leans. (With draft the wall is further out down there, and passes.)
    pub curve: f64,
}

/// Where a side action's tip starts in the wall its opening `b` goes through, pulled along `way`: at
/// the wall's face behind the opening, which `b` (made of a grid's columns, `cell` long along the way)
/// has only to half a cell. Further back, the tip would be wider than the opening behind the wall and
/// catch on it; further out, the insert's steel left in the opening would. `line` and `grow` are as
/// for [`through_a_wall`]. That place along the way's axis, and where the wall ends on its far side.
/// A hole that ends in the part has no face behind it: just past its end, if that is further back than
/// `b` has it (what is left there would stay in the part), else None. Err: that face curves or leans so
/// much round the opening, in mm, that no straight tip fits it (see [`Tip::curve`]), or as much as the
/// wall is thick.
pub fn tip_in_wall(line: &dyn Fn(f64, f64) -> Vec<(f64, f64)>, b: &Bounds, way: Way, grow: (f64, f64), cell: f64) -> Result<Option<Tip>, f64> {
    // More than this (mm) is no slide's.
    const MOST: f64 = 0.5;
    // Into the wall, off its face.
    const IN: f64 = 0.02;
    const N: usize = 13;
    let (a, c) = (way.axis, 1 - way.axis);
    let (start, far) = if way.sign > 0.0 { (b.min[a], b.max[a]) } else { (-b.max[a], -b.min[a]) };
    let between = |lo: f64, hi: f64, i: usize| lo + (hi - lo) * i as f64 / (N - 1) as f64;
    let (c0, c1) = (b.min[c] - 0.98 * grow.0, b.max[c] + 0.98 * grow.0);
    let (w0, w1) = (b.min[2] - 0.98 * grow.1, b.max[2] + 0.98 * grow.1);
    let (mut lo, mut hi, mut out) = (f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    // The wall's far side where it is furthest in.
    let mut thin = f64::INFINITY;
    // The face at each height, where it is furthest in and out.
    let mut level = [(f64::INFINITY, f64::NEG_INFINITY); N];
    for (x, w, j) in (0..N).flat_map(|i| {
        let (x, w) = (between(c0, c1, i), between(w0, w1, i));
        [(x, w0, 0), (x, w1, N - 1), (c0, w, i), (c1, w, i)]
    }) {
        let runs = line(x, w).into_iter().map(|r| if way.sign > 0.0 { r } else { (-r.1, -r.0) });
        // The first of the part there from the opening's back on: a face behind it, if it is one.
        let Some(r) = runs.filter(|r| r.1 > start + 0.1).min_by(|x, y| x.0.total_cmp(&y.0)) else { continue };
        if r.0 > start - cell && r.0 < far - 0.1 {
            (lo, hi, out, thin) = (lo.min(r.0), hi.max(r.0), out.max(r.1), thin.min(r.1));
            level[j] = (level[j].0.min(r.0), level[j].1.max(r.0));
        }
    }
    if hi < lo {
        let (mut end, mut outside) = (f64::INFINITY, f64::NEG_INFINITY);
        for (x, w) in (0..N).flat_map(|i| (0..N).map(move |j| (between(c0, c1, i), between(w0, w1, j)))) {
            for r in line(x, w).into_iter().map(|r| if way.sign > 0.0 { r } else { (-r.1, -r.0) }) {
                if r.0 < start - cell && r.1 > start - cell && r.1 < far - 0.1 {
                    end = end.min(r.1);
                }
                if r.0 < far {
                    outside = outside.max(r.1);
                }
            }
        }
        return Ok((end < start && outside > end).then_some(Tip { from: (end - IN) * way.sign, wall_to: outside * way.sign, curve: 0.0 }));
    }
    let curve = (hi - level[0].0).max(0.0);
    let uneven = level.iter().any(|(lo, hi)| hi - lo > MOST);
    if curve > MOST || uneven || hi - lo > MOST && hi > thin - MOST {
        return Err(hi - lo);
    }
    // (Near enough already.)
    let at = if (0.0..=2.0 * IN).contains(&(start - hi)) { start } else { hi + IN };
    Ok(Some(Tip { from: at * way.sign, wall_to: out * way.sign, curve }))
}

/// Whether the boxes together hold all of the column at (u, v) from `w0` to `w1`.
pub fn covered(boxes: &[([f64; 3], [f64; 3])], at: (f64, f64), w0: f64, w1: f64) -> bool {
    let mut here: Vec<(f64, f64)> = boxes
        .iter()
        .filter(|(min, max)| (min[0]..=max[0]).contains(&at.0) && (min[1]..=max[1]).contains(&at.1))
        .map(|(min, max)| (min[2], max[2]))
        .collect();
    here.sort_by(|x, y| x.0.total_cmp(&y.0));
    let up = here.iter().fold(w0, |up, r| if r.0 <= up + 0.01 { up.max(r.1) } else { up });
    up >= w1 - 0.01
}

/// What a slide above the parting has under its tip, down to the parting. The slide stays on the
/// core as the cavity insert lifts off, so mold of the cavity insert left under it would catch it.
#[derive(Clone, Debug, PartialEq)]
pub struct Foot {
    /// Boxes one on the other from the lowest up: heights from and to, and where along the way's
    /// axis each starts: inside the part's wall, so it takes no mold from behind the wall.
    pub slabs: Vec<(f64, f64, f64)>,
    /// How far out along the way's axis the part's wall reaches at those heights.
    pub reach: f64,
}

/// The part and the parting as [`foot`] reads them, all in the mold.
pub struct Around<'a> {
    /// The part's runs along the way's axis, at (across, height).
    pub line: &'a dyn Fn(f64, f64) -> Vec<(f64, f64)>,
    /// The part's runs along the pull, at (u, v).
    pub column: &'a dyn Fn(f64, f64) -> Vec<(f64, f64)>,
    /// The parting's height at (u, v).
    pub parting: &'a dyn Fn(f64, f64) -> f64,
}

/// The foot a slide needs under its `path` (the box from its tip out along `way`), as far out as
/// `body`, where the slide's body begins (that reaches down by itself). None when no mold is under
/// the path above the parting. It ends `below` under the parting's lowest point there, in at most
/// `most` slabs: more, the more the wall leans. Err when the part is in the way: mold under the
/// path is shut in behind a rim, or the wall leans too much for the slabs.
pub fn foot(path: ([f64; 3], [f64; 3]), way: Way, body: f64, around: &Around, below: f64, most: usize) -> Result<Option<Foot>, ()> {
    const ACROSS: usize = 9;
    const HEIGHTS: usize = 6;
    const TOL: f64 = 0.01;
    // The least of the wall's thickness a slab's start needs, all heights of it seen together.
    const IN_WALL: f64 = 0.1;
    let (a, c) = (way.axis, 1 - way.axis);
    // Along the way, increasing outward (and back).
    let out = |x: f64| x * way.sign;
    let (tip, body) = (out(if way.sign > 0.0 { path.0[a] } else { path.1[a] }), out(body));
    let under = path.0[2];
    let across = |i: usize| path.0[c] + (path.1[c] - path.0[c]) * (0.02 + 0.96 * i as f64 / (ACROSS - 1) as f64);
    // The mold open to the path from below, down to the part or the parting: (across, along, from).
    let along = (((body - tip) / 0.25).ceil() as usize).clamp(8, 200);
    let step = (body - tip) / along as f64;
    let mut open: Vec<(usize, f64, f64)> = Vec::new();
    let mut low = f64::INFINITY;
    for i in 0..ACROSS {
        for j in 0..along {
            let t = tip + step * (j as f64 + 0.5);
            let (u, v) = if a == 0 { (out(t), across(i)) } else { (across(i), out(t)) };
            let runs = (around.column)(u, v);
            if runs.iter().any(|r| r.0 < under && r.1 > under) {
                continue;
            }
            let parting = (around.parting)(u, v);
            let part = runs.iter().map(|r| r.1).filter(|&top| top <= under).fold(f64::NEG_INFINITY, f64::max);
            if parting.max(part) < under - TOL {
                open.push((i, t, parting.max(part)));
                low = low.min(parting);
            }
        }
    }
    if open.is_empty() {
        return Ok(None);
    }
    let low = low - below;
    'slabs: for n in 1..=most {
        let mut slabs = Vec::with_capacity(n);
        let mut reach = tip;
        for k in 0..n {
            let at = |q: f64| low + (under - low) * (k as f64 + q) / n as f64;
            // It starts past any mold behind the wall (`lo`) and short of the wall's outside (`hi`).
            let (mut lo, mut hi) = (tip, body);
            for i in 0..ACROSS {
                for q in 0..HEIGHTS {
                    let w = at(0.01 + 0.98 * q as f64 / (HEIGHTS - 1) as f64);
                    let ahead: Vec<(f64, f64)> =
                        (around.line)(across(i), w).into_iter().map(|r| if way.sign > 0.0 { r } else { (-r.1, -r.0) }).filter(|r| r.1 > tip + TOL).collect();
                    match ahead.iter().copied().max_by(|x, y| x.0.total_cmp(&y.0)) {
                        Some((from, to)) => {
                            if from > tip + TOL {
                                lo = lo.max(from);
                            }
                            hi = hi.min(to);
                            reach = reach.max(to);
                        }
                        // No wall at this height: from the tip on, if there is mold to take there.
                        None if open.iter().any(|&(j, t, from)| j == i && from < w && t < tip + 2.0 * step) => hi = tip,
                        None => {}
                    }
                }
            }
            let from = (lo + hi) / 2.0;
            // Too little wall to start in, or mold open to the path that the slab would leave.
            if (lo > tip && hi - lo < IN_WALL) || open.iter().any(|&(_, t, w)| t < from && w < at(1.0) - TOL) {
                continue 'slabs;
            }
            slabs.push((at(0.0), at(1.0), out(from)));
        }
        return Ok(Some(Foot { slabs, reach: out(reach) }));
    }
    Err(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_mostly_in_the_wall_is_mostly_filled() {
        assert!(mostly_filled(&[(17.73, 20.09)], 17.59, 20.1));
        assert!(!mostly_filled(&[(-20.0, -17.5)], 17.59, 20.1));
        assert!(!mostly_filled(&[(17.6, 18.5)], 17.59, 20.1));
    }

    #[test]
    fn the_sprue_past_the_inserts_is_counted_below_the_seats() {
        // 4.5 mm across, 30 mm long (a holder's back): 477.1 mm³; a 8 mm deep seat leaves 22 mm.
        assert!((sprue_below_seats_mm3(30.0, 4.5, &[]) - 477.129).abs() < 0.01);
        assert!((sprue_below_seats_mm3(30.0, 4.5, &[(40.0, 5.0), (12.0, 8.0)]) - 349.895).abs() < 0.01);
        // A mold base's 15 mm top clamp plate: 238.56 mm³, the hole measured in its plate; with a
        // 10 mm bushing seat, 5 mm of it; a seat as deep as the plate leaves none.
        assert!((sprue_below_seats_mm3(15.0, 4.5, &[]) - 238.565).abs() < 0.01);
        assert!((sprue_below_seats_mm3(15.0, 4.5, &[(12.0, 10.0)]) - 79.522).abs() < 0.01);
        assert_eq!(sprue_below_seats_mm3(15.0, 4.5, &[(12.0, 15.0)]), 0.0);
    }

    #[test]
    fn layouts_are_two_columns_centred_on_the_part() {
        let l = Layout::new(4, (20.0, 10.0), 10.0).unwrap();
        assert_eq!(l.offsets, vec![(-15.0, -10.0), (15.0, -10.0), (-15.0, 10.0), (15.0, 10.0)]);
        assert_eq!(Layout::new(1, (20.0, 10.0), 10.0).unwrap().offsets, vec![(0.0, 0.0)]);
        assert_eq!(Layout::new(6, (1.0, 1.0), 1.0).unwrap().rows, 3);
        assert!(Layout::new(3, (1.0, 1.0), 1.0).is_err());
    }

    #[test]
    fn a_pair_is_fed_from_between_them_evenly() {
        let l = Layout::new(2, (20.0, 10.0), 10.0).unwrap();
        // Gates at the -v side of each, v = -6 (outer end); the cavities' -v sides at -5.
        let f = feed(&l, &[(-15.0, -6.0), (15.0, -6.0)], &[-5.0, -5.0], 2.0, 4.0);
        assert_eq!(f.sprue, (0.0, -5.0 - 2.0 - 2.0 - 1.5));
        assert_eq!(f.runners.len(), 1);
        assert!((f.flow[0] - f.flow[1]).abs() < 1e-9);
        assert!((f.branches[0].length() - 4.5).abs() < 1e-9);
    }

    #[test]
    fn four_cavities_have_a_cross_runner_and_the_far_row_flows_farther() {
        let l = Layout::new(4, (20.0, 10.0), 12.0).unwrap();
        let gates = [(-16.0, -17.0), (16.0, -17.0), (-16.0, 5.0), (16.0, 5.0)];
        let low = [-16.0, -16.0, 6.0, 6.0];
        let f = feed(&l, &gates, &low, 2.0, 4.0);
        assert_eq!(f.runners.len(), 3);
        assert_eq!(f.sprue.0, 0.0);
        // Symmetric about u: each row's two cavities fill alike.
        assert!((f.flow[0] - f.flow[1]).abs() < 1e-9 && (f.flow[2] - f.flow[3]).abs() < 1e-9);
    }

    #[test]
    fn shot_and_clamp_add_up() {
        assert!((frustum(1.0, 1.0, 2.0) - rod(2.0, 2.0)).abs() < 1e-9);
        let s = Shot::new(1000.0, 200.0, 400.0, 30.0);
        assert_eq!(s.total_mm3(), 1200.0);
        assert_eq!(s.clamp, 12_000.0);
        let g = Grid { n: 10, bounds: Bounds { min: [0.0; 3], max: [10.0, 20.0, 1.0] } };
        assert_eq!(projected_area(50, &g), 100.0);
    }

    #[test]
    fn neighbouring_locked_columns_make_one_block_per_insert() {
        let g = Grid { n: 10, bounds: Bounds { min: [0.0; 3], max: [10.0, 10.0, 10.0] } };
        let u = |c: usize, top: bool| Undercut { column: c, height: 0.0, top };
        // 1 mm cells: the blocks trap 4, 2.5 and 2 mm³; column 55 only 0.5, a sliver.
        let locked = vec![(u(11, true), 2.0, 4.0), (u(12, true), 3.0, 5.0), (u(88, true), 1.0, 3.5), (u(13, false), 6.0, 8.0), (u(55, true), 1.0, 1.5)];
        let t = trapped(&g, &locked, 4);
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].volume, 4.0);
        assert!(t.iter().all(|x| !x.members.contains(&4)));
        assert_eq!(t[0].columns, 2);
        assert_eq!(t[0].bounds.min, [1.0, 1.0, 2.0]);
        assert_eq!(t[0].bounds.max, [2.0, 3.0, 5.0]);
    }

    #[test]
    fn a_hole_the_parting_winds_through_is_one_opening() {
        let g = Grid { n: 10, bounds: Bounds { min: [0.0; 3], max: [10.0, 10.0, 10.0] } };
        let u = |c: usize, top: bool| (Undercut { column: c, height: 0.0, top }, 2.0, 6.0);
        // Three columns of one hole, the middle one the bottom insert's; and another hole further on.
        let locked = vec![u(11, true), u(12, false), u(13, true), u(16, true)];
        let apart = trapped(&g, &locked, 9);
        assert_eq!(apart.len(), 4);
        let t = one_opening_each(&g, &locked, apart);
        assert_eq!(t.iter().map(|x| x.columns).collect::<Vec<_>>(), vec![3, 1]);
        assert_eq!((t[0].bounds.min, t[0].bounds.max), ([1.0, 1.0, 2.0], [2.0, 4.0, 6.0]));
        // One hole over another in the next column is not the same.
        let over = vec![u(11, true), (Undercut { column: 12, height: 0.0, top: false }, 7.0, 9.0)];
        assert_eq!(one_opening_each(&g, &over, trapped(&g, &over, 9)).len(), 2);
    }

    #[test]
    fn a_side_action_is_clear_unless_mold_lies_behind_part_along_its_way() {
        let plus = Way { axis: 0, sign: 1.0 };
        let minus = Way { axis: 0, sign: -1.0 };
        // A hole along u from 0 to 5 in a wall from 5 to 8: starting in the hole (at 0) the line
        // meets the wall: blocked out along +u; along -u, nothing: clear.
        assert!(!clear(&[(5.0, 8.0)], 0.0, plus, 1e-6));
        assert!(clear(&[(5.0, 8.0)], 0.0, minus, 1e-6));
        // Starting inside the wall, out along +u: clear.
        assert!(clear(&[(5.0, 8.0)], 6.0, plus, 1e-6));
        // Two walls ahead: blocked.
        assert!(!clear(&[(-4.0, -3.0), (-2.0, -1.0)], 0.0, minus, 1e-6));
    }

    #[test]
    fn a_way_through_the_inside_and_another_wall_is_none() {
        let part = Bounds { min: [-20.0, -15.0, 0.0], max: [20.0, 15.0, 40.0] };
        // A box's two walls across u, with a window at each: 6 x 4 at -u, `other` (half sizes) at +u.
        let line = |other: (f64, f64)| {
            move |v: f64, w: f64| {
                let mut runs = Vec::new();
                if !(v.abs() < 3.0 && (w - 10.0).abs() < 2.0) {
                    runs.push((-20.0, -18.0));
                }
                if !(v.abs() < other.0 && (w - 10.0).abs() < other.1) {
                    runs.push((18.0, 20.0));
                }
                runs
            }
        };
        let b = Bounds { min: [-20.0, -3.0, 8.0], max: [-18.0, 3.0, 12.0] };
        let (plus, minus) = (Way { axis: 0, sign: 1.0 }, Way { axis: 0, sign: -1.0 });
        for other in [(3.0, 2.0), (3.5, 2.5), (8.0, 6.0)] {
            assert!(through_a_wall(&line(other), &b, plus, (0.6, 0.8), &part), "{other:?}");
            assert!(!through_a_wall(&line(other), &b, minus, (0.6, 0.8), &part));
        }
        // No wall over there at all, or one lower than the window: free.
        assert!(!through_a_wall(&|v, w| line((9.0, 9.0))(v, w).into_iter().filter(|r| r.0 < 0.0).collect(), &b, plus, (0.6, 0.8), &part));
        assert!(!through_a_wall(&|_, w| if w < 6.0 { vec![(-20.0, -18.0), (18.0, 20.0)] } else { vec![(-20.0, -18.0)] }, &b, plus, (0.6, 0.8), &part));
    }

    #[test]
    fn a_shallow_side_of_an_opening_is_part_of_it() {
        // A round bar along w, 22.9 mm in radius, with a hole along v at u 7 to 13 and 25 to 31 high, in to v 18.
        let column = |u: f64, v: f64| {
            if u.hypot(v) > 22.9 {
                return vec![];
            }
            let half = (9.0 - (u - 10.0).powi(2)).max(0.0).sqrt();
            if v < 18.0 || half == 0.0 { vec![(0.0, 40.0)] } else { vec![(0.0, 28.0 - half), (28.0 + half, 40.0)] }
        };
        let b = |u1: f64| Bounds { min: [7.0, 18.0, 25.0], max: [u1, 21.0, 31.0] };
        let cell = (1.25, 1.25);
        // The columns stopped at 11.1, so the tip would end at 11.725: it takes in the rest, to 13.
        let wide = whole_width(&column, &b(11.1), 1, cell);
        assert!((wide.max[0] + 0.625 - 13.0).abs() <= 0.06, "{wide:?}");
        assert_eq!((wide.min, wide.max[1], wide.max[2]), (b(11.1).min, 21.0, 31.0));
        // Wide enough already: the same.
        assert_eq!(whole_width(&column, &b(12.5), 1, cell), b(12.5));
    }

    #[test]
    fn the_crown_of_a_round_hole_between_two_columns_is_part_of_it() {
        // A hole 5 mm across along v, its middle at u 0 and 4 high, 3 mm deep.
        let gaps = |u: f64, v: f64| {
            let half = (6.25 - u * u).max(0.0).sqrt();
            if half == 0.0 || v < 8.0 { vec![(0.0, 0.0)] } else { vec![(4.0 - half, 4.0 + half)] }
        };
        // The grid's columns 1.56 to either side saw it from 2.05 to 5.95.
        let b = |low: f64, high: f64| Bounds { min: [-3.1, 8.0, low], max: [3.1, 11.0, high] };
        let high = whole_height(&gaps, &b(2.05, 5.95), 0.1, 3.1);
        assert!((high.min[2] - 0.1 - 1.45).abs() < 0.02 && (high.max[2] + 0.1 - 6.55).abs() < 0.02, "{high:?}");
        assert_eq!((high.min[0], high.max[1]), (-3.1, 11.0));
        // High enough with what the tip is grown by: the same.
        assert_eq!(whole_height(&gaps, &b(2.05, 5.95), 0.6, 3.1), b(2.05, 5.95));
        // What goes on much further is no crown.
        assert_eq!(whole_height(&|_, _| vec![(-9.0, 20.0)], &b(2.05, 5.95), 0.1, 3.1), b(2.05, 5.95));
    }

    #[test]
    fn a_tip_starts_at_the_face_behind_its_opening() {
        let (plus, minus) = (Way { axis: 1, sign: 1.0 }, Way { axis: 1, sign: -1.0 });
        // A 2 mm wall from 18 to 20; the grid has the opening's back 0.6 too deep, or 0.3 too far out.
        let wall = |_: f64, _: f64| vec![(-20.0, -18.0), (18.0, 20.0)];
        let b = |v0: f64, v1: f64| Bounds { min: [-3.0, v0, 8.0], max: [3.0, v1, 12.0] };
        let tip = |from: f64, wall_to: f64| Tip { from, wall_to, curve: 0.0 };
        for back in [17.4, 18.3] {
            assert_eq!(tip_in_wall(&wall, &b(back, 20.0), plus, (0.6, 0.8), 1.25), Ok(Some(tip(18.02, 20.0))));
            assert_eq!(tip_in_wall(&wall, &b(-20.0, -back), minus, (0.6, 0.8), 1.25), Ok(Some(tip(-18.02, -20.0))));
        }
        assert_eq!(tip_in_wall(&wall, &b(18.03, 20.0), plus, (0.6, 0.8), 1.25), Ok(Some(tip(18.03, 20.0))));
        // A hole that ends in the part has no face behind it.
        assert_eq!(tip_in_wall(&|_, _| vec![(-20.0, 20.0)], &b(12.0, 20.0), plus, (0.6, 0.8), 1.25), Ok(None));
        // Unless it ends further back than the grid has it: 11.6 here, in a wall out to 20.
        let blind = |u: f64, w: f64| vec![(-20.0, if u.abs() < 3.0 && (8.0..12.0).contains(&w) { 11.6 } else { 20.0 })];
        let t = tip_in_wall(&blind, &b(12.0, 20.0), plus, (0.6, 0.8), 1.25).unwrap().unwrap();
        assert!((t.from - 11.58).abs() < 1e-9 && t.wall_to == 20.0 && t.curve == 0.0, "{t:?}");
        assert_eq!(tip_in_wall(&blind, &b(11.2, 20.0), plus, (0.6, 0.8), 1.25), Ok(None));
        // A round wall, 20 inside: 3.6 out from the middle it is 0.32 further back, 5.6 out 0.8.
        let round = |u: f64, _: f64| vec![((400.0 - u * u).sqrt(), 23.0)];
        let t = tip_in_wall(&round, &b(19.4, 23.0), plus, (0.6, 0.8), 1.25).unwrap().unwrap();
        assert!((t.curve - 0.32).abs() < 0.01 && (t.from - 20.02).abs() < 0.01, "{t:?}");
        let wide = Bounds { min: [-5.0, 19.0, 8.0], max: [5.0, 23.0, 12.0] };
        assert!(tip_in_wall(&round, &wide, plus, (0.6, 0.8), 1.25).is_err_and(|e| (e - 0.8).abs() < 0.03));
        // A flat wall with draft, further in going up: what the core leaves in the opening passes the
        // wall under it. Leaning the other way it would catch, and leaning by all its thickness no
        // straight tip is in it.
        let leaning = |by: f64| move |_: f64, w: f64| vec![(18.0 - by * (w - 10.0), 20.0 - by * (w - 10.0))];
        let t = tip_in_wall(&leaning(0.04), &b(17.8, 20.2), plus, (0.6, 0.8), 1.25).unwrap().unwrap();
        assert!(t.curve == 0.0 && (t.from - 18.13).abs() < 0.01, "{t:?}");
        let t = tip_in_wall(&leaning(-0.04), &b(17.8, 20.2), plus, (0.6, 0.8), 1.25).unwrap().unwrap();
        assert!((t.curve - 0.22).abs() < 0.01, "{t:?}");
        assert!(tip_in_wall(&leaning(0.15), &b(17.8, 20.2), plus, (0.6, 0.8), 1.25).is_ok());
        assert!(tip_in_wall(&leaning(-0.15), &b(17.8, 20.2), plus, (0.6, 0.8), 1.25).is_err());
        assert!(tip_in_wall(&leaning(0.35), &b(17.8, 20.2), plus, (0.6, 0.8), 1.25).is_err());
        // Beside a corner, where the opening in the next wall ends 1 mm before the face.
        let corner = |u: f64, w: f64| vec![(if u > 3.2 && (8.0..12.0).contains(&w) { 17.0 } else { 18.0 }, 20.0)];
        assert!(tip_in_wall(&corner, &b(17.8, 20.2), plus, (0.6, 0.8), 1.25).is_err_and(|e| (e - 1.0).abs() < 0.01));
    }

    #[test]
    fn side_actions_leave_by_the_outer_sides() {
        let gate = Way { axis: 0, sign: -1.0 };
        let one = Layout::new(1, (10.0, 10.0), 5.0).unwrap();
        assert_eq!(outward(&one, 0, gate).len(), 3);
        assert!(!outward(&one, 0, gate).contains(&gate));
        let four = Layout::new(4, (10.0, 10.0), 5.0).unwrap();
        // Bottom row: only out to the sides; top row: the sides and up.
        assert_eq!(outward(&four, 0, gate), vec![Way { axis: 0, sign: -1.0 }]);
        assert_eq!(outward(&four, 1, gate), vec![Way { axis: 0, sign: 1.0 }]);
        assert_eq!(outward(&four, 3, gate), vec![Way { axis: 0, sign: 1.0 }, Way { axis: 1, sign: 1.0 }]);
        let six = Layout::new(6, (10.0, 10.0), 5.0).unwrap();
        assert_eq!(outward(&six, 2, gate), vec![Way { axis: 0, sign: -1.0 }]);
        assert!(hits([0.0, 0.0, 0.0], [10.0, 4.0, 1.0], &[(12.0, 2.0)], 3.0));
        assert!(!hits([0.0, 0.0, 0.0], [10.0, 4.0, 1.0], &[(12.0, 9.0)], 3.0));
    }

    /// The foot under a tip in a wall (runs along +v at height w given by `wall`), its opening's
    /// lower edge at 10, the parting at 0, the slide's body from 24.
    fn foot_in(wall: &dyn Fn(f64) -> Vec<(f64, f64)>, sign: f64, most: usize) -> Result<Option<Foot>, ()> {
        let line = |_: f64, w: f64| -> Vec<(f64, f64)> {
            let runs = if (0.0..10.0).contains(&w) || (14.0..20.0).contains(&w) { wall(w) } else { Vec::new() };
            if sign > 0.0 { runs } else { runs.into_iter().rev().map(|(a, b)| (-b, -a)).collect() }
        };
        // The same part read along the pull, in steps.
        let column = |_: f64, v: f64| -> Vec<(f64, f64)> {
            let mut runs: Vec<(f64, f64)> = Vec::new();
            for i in 0..2000 {
                let (w0, w1) = (i as f64 * 0.01, (i + 1) as f64 * 0.01);
                if line(0.0, (w0 + w1) / 2.0).iter().any(|r| r.0 <= v && v <= r.1) {
                    match runs.last_mut() {
                        Some(r) if (r.1 - w0).abs() < 1e-9 => r.1 = w1,
                        _ => runs.push((w0, w1)),
                    }
                }
            }
            runs
        };
        let (tip, side) = (18.1 * sign, 40.0 * sign);
        let path = ([-3.0, tip.min(side), 9.5], [3.0, tip.max(side), 14.5]);
        foot(path, Way { axis: 1, sign }, 24.0 * sign, &Around { line: &line, column: &column, parting: &|_, _| 0.0 }, 0.0, most)
    }

    #[test]
    fn a_slide_above_the_parting_gets_a_foot_down_to_it() {
        for sign in [1.0, -1.0] {
            let f = foot_in(&|_| vec![(18.0, 20.0)], sign, 1).unwrap().unwrap();
            assert_eq!(f.slabs.len(), 1);
            let (from, to, start) = f.slabs[0];
            assert_eq!((from, to), (0.0, 9.5));
            // In the wall, whichever way it pulls.
            assert!((18.1..20.0).contains(&(start * sign)), "{start}");
            assert!((f.reach * sign - 20.0).abs() < 1e-9);
        }
    }

    #[test]
    fn a_leaning_wall_takes_more_slabs_or_is_refused() {
        // 2 mm of wall that leans out by 3 mm going down to the parting.
        let wall = |w: f64| vec![(18.0 + 0.3 * (10.0 - w), 20.0 + 0.3 * (10.0 - w))];
        assert_eq!(foot_in(&wall, 1.0, 1), Err(()));
        let f = foot_in(&wall, 1.0, 3).unwrap().unwrap();
        assert!(f.slabs.len() > 1);
        assert!((f.reach - 23.0).abs() < 0.05, "the wall's widest, at the parting: {}", f.reach);
        for (from, to, start) in f.slabs {
            for w in [from + 0.01, to - 0.01] {
                let (a, b) = wall(w)[0];
                assert!(start > a && start < b, "{start} at {w}: {a}..{b}");
            }
        }
    }

    #[test]
    fn a_rim_in_front_of_the_wall_leaves_no_way_for_a_foot() {
        // A gutter round the wall: its floor up to 2, its rim up to 6.
        let wall = |w: f64| {
            if w < 2.0 {
                vec![(18.0, 20.8)]
            } else if w < 6.0 {
                vec![(18.0, 19.0), (20.3, 20.8)]
            } else {
                vec![(18.0, 19.0)]
            }
        };
        assert_eq!(foot_in(&wall, 1.0, 4), Err(()));
    }

    #[test]
    fn boxes_one_on_the_other_hold_a_column_together() {
        let (top, under) = (([0.0, 0.0, 5.0], [4.0, 4.0, 9.0]), ([0.0, 2.0, 0.0], [4.0, 4.0, 5.0]));
        assert!(covered(&[top, under], (1.0, 3.0), 1.0, 8.0));
        // Beside the lower one, over the top, and with a gap between them.
        assert!(!covered(&[top, under], (1.0, 1.0), 1.0, 8.0));
        assert!(!covered(&[top, under], (1.0, 3.0), 1.0, 9.5));
        assert!(!covered(&[top, ([0.0; 3], [4.0; 3])], (1.0, 3.0), 1.0, 8.0));
    }
}
