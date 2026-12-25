//! The silicone layer without the kernel's offset, for parts the offset refuses (a part made from a
//! mesh, or with curves tighter than the layer).
//!
//! The layer is the part grown by `r` or more in every direction. It is built from the part's
//! mesh: the part is cut into slabs along w, and for each slab the cells across (u, v) whose
//! squares lie within the reach of the part's material cells in that slab are found, their outer
//! boundary traced and simplified to a polygon. Each polygon is extruded over its slab, and the
//! slabs, which overlap a little, are joined. Vertical faces and mesh edges mark the cells they
//! pass through (so fins thinner than a cell are kept), and the reach is padded by the
//! simplification tolerance (plus the loft-chord tolerance only for layer slabs that will be
//! lofted), so the grown polygon never comes closer to the part than `r`. Stepped outlines built
//! without smoothing and the prism skip the loft reserve; the prism traces up to about twice as
//! fine (never under 0.25 mm, never coarser than the slabs), so its contour stays close to the
//! requested thickness. Because cells are whole grid blocks, layers can still be up to a couple
//! of cells thicker. Slab cells are about r/8 (at least 0.3 mm), capped at r/3 for large parts and
//! coarser only when the grid limit forces it. It does not depend on the part's faces being clean.
//!
//! Holes through the part are filled: only the outer boundary of each slab is kept.
//!
//! For a smoother layer, [`smooth_tracks`] follows each loop up through the slabs, from where it
//! begins (the bottom, or a height where the outline splits or joins) to where it ends. Its
//! sections stand at the heights where slabs meet, and each is the outline of both slabs there
//! together, so a loft between two of them stays outside the slab they enclose. Each section is
//! sampled at equal angles round the part's middle (convex loops), one middle inside all the track's
//! loops, or its own centroid, or at equal arc length round its perimeter as the last resort; every
//! vertex and chord is checked against its outline, the surface between two sections against the
//! slab there, and the pairing against the section below, the rings are lightly smoothed (1-2-1
//! filter, kept only while the checks pass), and `silicone_mold` lofts them in short runs. A loop
//! that cannot be sampled without cutting into the layer keeps the whole layer stepped.

use crate::mesh::{Columns, Mesh};
use crate::plan::Bounds;
use std::collections::HashMap;

/// One slab of the grown part: from `w0` to `w1`, its outer outlines (u, v), counter-clockwise.
#[derive(Clone, Debug)]
pub struct Slab {
    pub w0: f64,
    pub w1: f64,
    pub loops: Vec<Vec<(f64, f64)>>,
}

/// The cell size across (u, v) for the outline grid: about r/8 (at least 0.3 mm) for small and
/// middle parts, never more than r/3 across (so a large part keeps the layer's accuracy), and
/// coarsened beyond that only when the grid would pass about 160,000 cells, to stay inside the
/// guest limits.
pub fn cell(bounds: &Bounds, r: f64) -> f64 {
    let size = bounds.size(0).max(bounds.size(1));
    let mut c = (size / 100.0).max(r / 8.0).min((r / 3.0).max(0.3)).max(0.3);
    let cells = |c: f64| ((bounds.size(0) + 4.0 * r) / c + 2.0) * ((bounds.size(1) + 4.0 * r) / c + 2.0);
    if cells(c) > 160_000.0 {
        c *= (cells(c) / 160_000.0).sqrt();
    }
    c
}

/// Extra reach beyond `r` for a **lofted** layer, in cells: the simplification tolerance (`0.75`),
/// the loft chord tolerance (`1.0`) and a small safety margin, so a grid cell's guaranteed
/// clearance minus both still leaves the layer at least `r` thick.
const REACH_CELLS: f64 = 1.8;

/// Extra reach beyond `r` for a **stepped outline or prism** layer, in cells: these are extruded
/// from the simplified trace without lofting, so only the simplification tolerance (`0.75`) and a
/// small margin are needed. Padding them for a loft chord made simple shapes about a cell thicker
/// than necessary (17% more silicone on a plain block).
pub(crate) const LAYER_PAD_CELLS: f64 = 0.95;

/// Douglas-Peucker tolerance for the traced outlines, in cells: collapses grid staircases along
/// curves and corners to straight runs while keeping the layer outside `r` (see `REACH_CELLS`
/// and `LAYER_PAD_CELLS`).
const SIMPLIFY_CELLS: f64 = 0.75;

/// Extra reach beyond `wall` for the prism box's outer outline, in cells: both the inside and
/// outside outlines may move inward by up to the simplification tolerance, so the outer mask is
/// grown by two tolerances to keep the wall at least `wall` thick after simplification.
const WALL_PAD_CELLS: f64 = 2.0 * SIMPLIFY_CELLS;

/// The most a loft chord may cut inside its raw slab loop, in cells.
const CHORD_CELLS: f64 = 1.0;

/// The most area a ring sampled round a shared centre may have, against its loop's.
const SHARED_EXTRA: f64 = 1.05;

/// The farthest the grown outline reaches across (u, v) beyond the part's bounds: the material
/// cell edge, the sampling reach, and the occupied cell edge.
pub fn extent(bounds: &Bounds, r: f64) -> f64 {
    let c = cell(bounds, r);
    r + REACH_CELLS * c + 2.0 * c
}

/// Whether the outline grid is fine enough for a layer that keeps its accuracy: cells no larger
/// than half the layer thickness. Larger parts can still use the exact offset or a thicker layer.
pub fn resolution_ok(bounds: &Bounds, r: f64) -> bool {
    cell(bounds, r) <= 0.5 * r + 1e-9
}

/// The prism uses a grid up to about twice as fine as the slabs: its shadow is one flat
/// extrusion, so a finer contour is cheap (only boundary material cells are stamped) and keeps
/// the conservative padding and whole-cell footprint overshoot small on simple shapes. Never finer
/// than 0.25 mm or coarser than the slab grid, and coarsened only when the grid would pass about
/// 160,000 cells.
pub fn prism_cell(bounds: &Bounds, r: f64) -> f64 {
    let mut c = (cell(bounds, r) * 0.5).max(0.25);
    let e = extent(bounds, r);
    let cells = |c: f64| ((bounds.size(0) + 2.0 * e) / c + 2.0) * ((bounds.size(1) + 2.0 * e) / c + 2.0);
    if cells(c) > 160_000.0 {
        c *= (cells(c) / 160_000.0).sqrt();
    }
    c.min(cell(bounds, r))
}

/// A helper: the offsets (in cells) of grid cells whose square is within `reach` of the material
/// cell's square, with the vertical reach left at that horizontal separation. Distance is between
/// the cell squares, not their centres, so a cell next to a material cell covers its full reach
/// (no half-cell or diagonal slip at corners).
pub(crate) fn near_offsets(reach: f64, c: f64) -> Vec<(i64, i64, f64)> {
    let lim = (reach / c).floor() as i64 + 1;
    let mut near: Vec<(i64, i64, f64)> = Vec::new();
    for di in -lim..=lim {
        for dj in -lim..=lim {
            let gx = (di.abs() - 1).max(0) as f64 * c;
            let gy = (dj.abs() - 1).max(0) as f64 * c;
            let d2 = gx * gx + gy * gy;
            if d2 <= reach * reach + 1e-12 {
                near.push((di, dj, (reach * reach - d2).max(0.0).sqrt()));
            }
        }
    }
    near
}

/// The grown part in `count` slabs from `r` below the part to `r` above it, padded for a lofted
/// layer (simplification + loft chord). `mesh` is in the frame's (u, v, w) coordinates.
pub fn slabs(mesh: &Mesh, bounds: &Bounds, r: f64, count: usize) -> Vec<Slab> {
    slabs_with_pad(mesh, bounds, r, count, REACH_CELLS)
}

/// The grown part in `count` stepped slabs, padded only for the trace simplification (no loft
/// chord reserve): the smaller conservative layer for Stacked outlines without smoothing. Steps
/// kept when a smooth sampling is refused keep the loft-padded [`slabs`] (so the fallback is the
/// same thickness as before the request, not thinner). When the trimmed trace would need more
/// host calls than the run allows, `silicone_mold` falls back to [`slabs`] if that merges loops.
pub fn layer_slabs(mesh: &Mesh, bounds: &Bounds, r: f64, count: usize) -> Vec<Slab> {
    slabs_with_pad(mesh, bounds, r, count, LAYER_PAD_CELLS)
}

/// The slabs of a layer to loft, with the outlines of each two neighbours taken together.
pub struct Layers {
    pub slabs: Vec<Slab>,
    /// `seams[k]`: the outer outlines of slabs `k` and `k + 1` as one.
    seams: Vec<Vec<Vec<(f64, f64)>>>,
}

/// [`slabs`] with their seams, for [`smooth_tracks`].
pub fn loft_layers(mesh: &Mesh, bounds: &Bounds, r: f64, count: usize) -> Layers {
    layers_with_pad(mesh, bounds, r, count, REACH_CELLS, true)
}

fn slabs_with_pad(mesh: &Mesh, bounds: &Bounds, r: f64, count: usize, pad: f64) -> Vec<Slab> {
    layers_with_pad(mesh, bounds, r, count, pad, false).slabs
}

fn layers_with_pad(mesh: &Mesh, bounds: &Bounds, r: f64, count: usize, pad: f64, with_seams: bool) -> Layers {
    let c = cell(bounds, r);
    let reach = r + pad * c;
    let (u0, v0) = (bounds.min[0] - extent(bounds, r), bounds.min[1] - extent(bounds, r));
    let nx = ((bounds.size(0) + 2.0 * extent(bounds, r)) / c).ceil() as usize + 1;
    let ny = ((bounds.size(1) + 2.0 * extent(bounds, r)) / c).ceil() as usize + 1;
    let runs = material_runs(mesh, u0, v0, c, nx, ny);
    let near = near_offsets(reach, c);
    let (w_lo, w_hi) = (bounds.min[2] - r, bounds.max[2] + r);
    let dz = (w_hi - w_lo) / count.max(1) as f64;
    let any_material = runs.iter().any(|r| !r.is_empty());
    let mut out = Layers { slabs: Vec::with_capacity(count), seams: Vec::new() };
    let mut below: Vec<bool> = Vec::new();
    for k in 0..count {
        let (z0, z1) = (w_lo + k as f64 * dz, w_lo + (k + 1) as f64 * dz);
        let mut occupied = vec![false; nx * ny];
        if any_material {
            for i in 0..nx as i64 {
                for j in 0..ny as i64 {
                    occupied[i as usize * ny + j as usize] = near.iter().any(|&(di, dj, h)| {
                        let (a, b) = (i + di, j + dj);
                        a >= 0 && b >= 0 && (a as usize) < nx && (b as usize) < ny && runs[a as usize * ny + b as usize].iter().any(|&(lo, hi)| lo <= z1 + h && hi >= z0 - h)
                    });
                }
            }
        }
        out.slabs.push(Slab { w0: z0, w1: z1, loops: outer_only(trace(&occupied, nx, ny, (u0, v0), c)) });
        if with_seams {
            if k > 0 {
                let both: Vec<bool> = below.iter().zip(&occupied).map(|(a, b)| *a || *b).collect();
                out.seams.push(outer_only(trace(&both, nx, ny, (u0, v0), c)));
            }
            below = occupied;
        }
    }
    out
}

/// The part's shadow across (u, v), grown by `r` all round, as its outer outlines: the prism
/// method's one-piece layer. A cell is occupied when its square is within `reach` of a material
/// cell's square; the same cell marking and trace as [`slabs`], taken over the whole height at
/// once instead of slab by slab, on the finer [`prism_cell`] grid and with the smaller
/// stepped-layer pad (no loft chord). Holes are filled, and the prism runs from `r` below the part
/// to `r` above it, so the layer keeps at least `r` at the widest silhouette and uses more
/// silicone where the part narrows.
pub fn prism(mesh: &Mesh, bounds: &Bounds, r: f64) -> Vec<Vec<(f64, f64)>> {
    let c = prism_cell(bounds, r);
    let reach = r + LAYER_PAD_CELLS * c;
    let (u0, v0) = (bounds.min[0] - extent(bounds, r), bounds.min[1] - extent(bounds, r));
    let nx = ((bounds.size(0) + 2.0 * extent(bounds, r)) / c).ceil() as usize + 1;
    let ny = ((bounds.size(1) + 2.0 * extent(bounds, r)) / c).ceil() as usize + 1;
    let runs = material_runs(mesh, u0, v0, c, nx, ny);
    let material: Vec<bool> = runs.iter().map(|r| !r.is_empty()).collect();
    let occupied = occupied_within(&material, nx, ny, &near_offsets(reach, c));
    trace(&occupied, nx, ny, (u0, v0), c)
}

/// The part's shadow grown twice for a projected-prism pour box: the inside, grown by `r`, and the
/// outside, grown from the closed inside by `wall`, returned as (inside loops, outside loops, cell
/// size in mm). Both share one grid, so the outside always encloses the inside. The cell starts
/// at `prism_cell` capped by `r / 32` and `wall / 2.5` (at least 0.2 mm); if the grid would pass
/// 160,000 cells, the smallest coarser cell that fits is found by binary search (doubling an upper
/// bound and then bisecting), so no oversized grid is ever built.
///
/// The inside mask is the part's shadow grown by `r` (plus the stepped-layer pad), then closed
/// with a binary morphological closing of radius `wall / (2 c) + 0.5` cells using an exact squared
/// Euclidean distance transform: narrow gaps between cavities are filled before tracing, so no
/// solid web between two inside cavities is thinner than about `wall`. The closing is extensive
/// (every occupied cell stays occupied). The outside mask is grown from the closed inside mask by
/// `wall` plus the simplification margin (`2 * SIMPLIFY_CELLS` cells), not from the part, so the box
/// wall stays at least `wall` thick after both outlines are simplified. Holes are filled as in
/// [`prism`], and any island outline traced inside a filled hole is dropped from both outlines
/// ([`outer_only`]).
pub fn prism_box(mesh: &Mesh, bounds: &Bounds, r: f64, wall: f64) -> (Vec<Vec<(f64, f64)>>, Vec<Vec<(f64, f64)>>, f64) {
    let c0 = prism_cell(bounds, r).min(r / 32.0).min(wall / 2.5).max(0.2);
    let grid = |c: f64| {
        let e = r + wall + (LAYER_PAD_CELLS + 4.0) * c;
        let nx = ((bounds.size(0) + 2.0 * e) / c).ceil() as usize + 1;
        let ny = ((bounds.size(1) + 2.0 * e) / c).ceil() as usize + 1;
        (e, nx, ny)
    };
    let fits = |c: f64| {
        let (_, nx, ny) = grid(c);
        (nx as f64) * (ny as f64) <= 160_000.0
    };
    let mut c = c0;
    if !fits(c) {
        let mut lo = c0;
        let mut hi = (bounds.size(0).max(bounds.size(1)).max(1.0) + r + wall).max(c0 * 2.0);
        while !fits(hi) {
            hi *= 2.0;
        }
        for _ in 0..64 {
            let mid = 0.5 * (lo + hi);
            if fits(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        c = hi;
    }
    let (e, nx, ny) = grid(c);
    let (u0, v0) = (bounds.min[0] - e, bounds.min[1] - e);
    let runs = material_runs(mesh, u0, v0, c, nx, ny);
    let material: Vec<bool> = runs.iter().map(|r| !r.is_empty()).collect();
    let inside_raw = occupied_within(&material, nx, ny, &near_offsets(r + LAYER_PAD_CELLS * c, c));
    let closed = close_gaps(&inside_raw, nx, ny, wall / (2.0 * c) + 0.5);
    let inside = outer_only(trace(&closed, nx, ny, (u0, v0), c));
    let outer_mask = occupied_within(&closed, nx, ny, &near_offsets(wall + WALL_PAD_CELLS * c, c));
    let outside = outer_only(trace(&outer_mask, nx, ny, (u0, v0), c));
    (inside, outside, c)
}

/// Drops any loop whose first vertex lies inside another loop: the trace fills published holes but
/// can also return an island outline inside a filled hole, which would double-count area.
fn outer_only(loops: Vec<Vec<(f64, f64)>>) -> Vec<Vec<(f64, f64)>> {
    let keep: Vec<bool> = (0..loops.len())
        .map(|i| {
            let Some(&p) = loops[i].first() else {
                return false;
            };
            !loops.iter().enumerate().any(|(j, other)| j != i && point_in_polygon(p, other))
        })
        .collect();
    loops.into_iter().zip(keep).filter_map(|(loop_, keep)| keep.then_some(loop_)).collect()
}

/// Binary morphological closing of a grid mask with radius `radius` cells (disk structuring
/// element): dilate by the radius, then erode by the radius, both with exact squared Euclidean
/// distance. No occupied cell is lost (closing is extensive); gaps narrower than about `2 * radius`
/// cells are filled and small enclosed holes narrower than the radius are closed. Cells outside the
/// grid are not treated as features, so the grid border neither dilates nor erodes the mask.
fn close_gaps(occupied: &[bool], nx: usize, ny: usize, radius: f64) -> Vec<bool> {
    let r2 = radius * radius;
    let d_in = squared_distance(occupied, nx, ny);
    let dilated: Vec<bool> = d_in.iter().map(|&d| d <= r2).collect();
    let complement: Vec<bool> = dilated.iter().map(|&v| !v).collect();
    let d_out = squared_distance(&complement, nx, ny);
    (0..nx * ny).map(|k| occupied[k] || d_out[k] > r2).collect()
}

/// Exact squared Euclidean distance from each grid cell to the nearest `occupied` cell, in cell
/// units: a 1D distance transform along each row, then along each column, O(nx * ny). Cells with
/// no occupied cell get infinity. The grid border is not treated as an occupied feature.
fn squared_distance(occupied: &[bool], nx: usize, ny: usize) -> Vec<f64> {
    let n = nx * ny;
    if n == 0 || !occupied.iter().any(|&v| v) {
        return vec![f64::INFINITY; n];
    }
    let mut rows = vec![f64::INFINITY; n];
    let mut line = vec![f64::INFINITY; ny.max(nx)];
    for i in 0..nx {
        for j in 0..ny {
            line[j] = if occupied[i * ny + j] { 0.0 } else { f64::INFINITY };
        }
        let out = edt_1d(&line[..ny]);
        rows[i * ny..(i + 1) * ny].copy_from_slice(&out);
    }
    let mut result = vec![f64::INFINITY; n];
    for j in 0..ny {
        for i in 0..nx {
            line[i] = rows[i * ny + j];
        }
        let out = edt_1d(&line[..nx]);
        for i in 0..nx {
            result[i * ny + j] = out[i];
        }
    }
    result
}

/// Felzenszwalb-Huttenlocher 1D squared Euclidean distance transform: `d[q] = min_p ((q - p)^2 +
/// f[p])` over the finite sites `p`, in O(n). Non-finite sites are skipped; if none are finite,
/// every `d[q]` is infinity.
fn edt_1d(f: &[f64]) -> Vec<f64> {
    let n = f.len();
    let mut d = vec![f64::INFINITY; n];
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f64; n + 1];
    let mut k: isize = -1;
    let intersect = |p: usize, q: usize| {
        let (pf, qf) = (p as f64, q as f64);
        ((f[q] + qf * qf) - (f[p] + pf * pf)) / (2.0 * (qf - pf))
    };
    for q in 0..n {
        if !f[q].is_finite() {
            continue;
        }
        if k < 0 {
            k = 0;
            v[0] = q;
            z[0] = f64::NEG_INFINITY;
            z[1] = f64::INFINITY;
            continue;
        }
        let mut s = intersect(v[k as usize], q);
        while k > 0 && s <= z[k as usize] {
            k -= 1;
            s = intersect(v[k as usize], q);
        }
        k += 1;
        v[k as usize] = q;
        z[k as usize] = s;
        z[k as usize + 1] = f64::INFINITY;
    }
    if k >= 0 {
        let last = k as usize;
        let mut j = 0usize;
        for (q, out) in d.iter_mut().enumerate() {
            let qf = q as f64;
            while j < last && z[j + 1] < qf {
                j += 1;
            }
            let p = v[j];
            let dx = qf - p as f64;
            *out = dx * dx + f[p];
        }
    }
    d
}

/// Total area enclosed by outer counter-clockwise loops (holes already filled), mm².
pub fn loops_area(loops: &[Vec<(f64, f64)>]) -> f64 {
    loops.iter().map(|ring| signed_area(ring).abs()).sum()
}

/// Every material cell is occupied; a cell outside gets marked by the nearest material cells, which
/// sit on the material boundary, so only boundary material cells need to stamp their offsets.
fn occupied_within(material: &[bool], nx: usize, ny: usize, near: &[(i64, i64, f64)]) -> Vec<bool> {
    let at = |i: i64, j: i64| i >= 0 && j >= 0 && (i as usize) < nx && (j as usize) < ny && material[i as usize * ny + j as usize];
    let mut occupied = material.to_vec();
    if material.iter().any(|&m| m) {
        for i in 0..nx as i64 {
            for j in 0..ny as i64 {
                if !at(i, j) || (at(i - 1, j) && at(i + 1, j) && at(i, j - 1) && at(i, j + 1)) {
                    continue;
                }
                for &(di, dj, _) in near {
                    let (a, b) = (i + di, j + dj);
                    if a >= 0 && b >= 0 && (a as usize) < nx && (b as usize) < ny {
                        occupied[a as usize * ny + b as usize] = true;
                    }
                }
            }
        }
    }
    occupied
}

/// The part's material along w in every grid cell: a vertical column at each cell's centre gives
/// exact runs, and every cell a mesh edge touches (even where no centre column hits it, as for a
/// fin thinner than a cell) gets that edge's w range; vertical triangles give their full w span.
/// Runs are sorted and overlapping ones merged.
pub(crate) fn material_runs(mesh: &Mesh, u0: f64, v0: f64, c: f64, nx: usize, ny: usize) -> Vec<Vec<(f64, f64)>> {
    let columns = Columns::new(mesh);
    let mut runs: Vec<Vec<(f64, f64)>> = (0..nx * ny).map(|k| columns.runs(u0 + ((k / ny) as f64 + 0.5) * c, v0 + ((k % ny) as f64 + 0.5) * c)).collect();
    for t in &mesh.triangles {
        let [a, b, d] = t.map(|i| mesh.points[i]);
        mark_triangle(&mut runs, u0, v0, c, nx, ny, a, b, d);
    }
    for cell_runs in &mut runs {
        if cell_runs.len() > 1 {
            cell_runs.sort_by(|p, q| p.0.total_cmp(&q.0).then(p.1.total_cmp(&q.1)));
            let mut merged: Vec<(f64, f64)> = Vec::with_capacity(cell_runs.len());
            for &(lo, hi) in cell_runs.iter() {
                if let Some(last) = merged.last_mut() && lo <= last.1 + 1e-9 {
                    last.1 = last.1.max(hi);
                } else {
                    merged.push((lo, hi));
                }
            }
            *cell_runs = merged;
        }
    }
    runs
}

/// How far a wall may lean and still be marked as one: the sine of its angle to w (about 6 degrees).
const STEEP: f64 = 0.1;

/// Marks the grid cells a triangle's edges pass through. A wall, upright or with a slight draft, is
/// marked with the w range it has inside each cell: one thinner than a cell is never skipped, and
/// one with a slanted top is no higher than it is. Any other triangle marks each edge's own range:
/// the columns through the cells' centres meet it too often to miss what it bounds.
fn mark_triangle(runs: &mut [Vec<(f64, f64)>], u0: f64, v0: f64, c: f64, nx: usize, ny: usize, a: [f64; 3], b: [f64; 3], d: [f64; 3]) {
    let area2 = (b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0]);
    let mut marks = Vec::new();
    for (p, q) in [(a, b), (b, d), (d, a)] {
        mark_segment(&mut marks, u0, v0, c, nx, ny, p, q);
    }
    // Its slope: the normal's share along w.
    let (e, g) = ([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| d[i] - a[i]));
    let normal = [e[1] * g[2] - e[2] * g[1], e[2] * g[0] - e[0] * g[2], area2];
    if area2.abs() > STEEP * normal.iter().map(|x| x * x).sum::<f64>().sqrt() {
        for (cell, range) in marks {
            runs[cell].push(range);
        }
        return;
    }
    marks.sort_by_key(|m| m.0);
    marks.dedup_by(|m, kept| {
        let same = m.0 == kept.0;
        if same {
            kept.1 = (kept.1.0.min(m.1.0), kept.1.1.max(m.1.1));
        }
        same
    });
    for (cell, (mut lo, mut hi)) in marks {
        // The highest and lowest points in a cell are on an edge, or at a corner of the cell.
        if area2.abs() > 1e-12 {
            for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (u, v) = (u0 + (cell / ny + i) as f64 * c, v0 + (cell % ny + j) as f64 * c);
                let s = ((u - a[0]) * (d[1] - a[1]) - (v - a[1]) * (d[0] - a[0])) / area2;
                let t = ((b[0] - a[0]) * (v - a[1]) - (b[1] - a[1]) * (u - a[0])) / area2;
                if s >= 0.0 && t >= 0.0 && s + t <= 1.0 {
                    let w = a[2] + s * (b[2] - a[2]) + t * (d[2] - a[2]);
                    (lo, hi) = (lo.min(w), hi.max(w));
                }
            }
        }
        runs[cell].push((lo, hi));
    }
}

/// The cells that a 2D segment passes through, with the w range the segment has inside each.
fn mark_segment(marks: &mut Vec<(usize, (f64, f64))>, u0: f64, v0: f64, c: f64, nx: usize, ny: usize, p: [f64; 3], q: [f64; 3]) {
    let (u_min, u_max) = (p[0].min(q[0]), p[0].max(q[0]));
    let (v_min, v_max) = (p[1].min(q[1]), p[1].max(q[1]));
    if u_max < u0 || v_max < v0 || u_min > u0 + nx as f64 * c || v_min > v0 + ny as f64 * c {
        return;
    }
    let i0 = (((u_min - u0) / c).floor() as i64).clamp(0, nx as i64 - 1);
    let i1 = (((u_max - u0) / c).floor() as i64).clamp(0, nx as i64 - 1);
    let j0 = (((v_min - v0) / c).floor() as i64).clamp(0, ny as i64 - 1);
    let j1 = (((v_max - v0) / c).floor() as i64).clamp(0, ny as i64 - 1);
    for i in i0..=i1 {
        for j in j0..=j1 {
            if let Some((t0, t1)) = clip_segment_to_cell(p, q, u0 + i as f64 * c, v0 + j as f64 * c, c) {
                let z0 = p[2] + (q[2] - p[2]) * t0;
                let z1 = p[2] + (q[2] - p[2]) * t1;
                marks.push((i as usize * ny + j as usize, (z0.min(z1), z0.max(z1))));
            }
        }
    }
}

/// Liang-Barsky: the parameter range [t0, t1] of the 2D segment p-q inside the square
/// [x0, x0 + c] x [y0, y0 + c] (touching counts), or `None`.
fn clip_segment_to_cell(p: [f64; 3], q: [f64; 3], x0: f64, y0: f64, c: f64) -> Option<(f64, f64)> {
    let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
    let eps = 1e-12;
    let mut t0 = 0.0f64;
    let mut t1 = 1.0f64;
    let edges = [(-dx, p[0] - x0), (dx, x0 + c - p[0]), (-dy, p[1] - y0), (dy, y0 + c - p[1])];
    for (pk, qk) in edges {
        if pk.abs() < 1e-15 {
            if qk < -eps {
                return None;
            }
        } else {
            let r = qk / pk;
            if pk < 0.0 {
                if r > t1 + eps {
                    return None;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 - eps {
                    return None;
                }
                t1 = t1.min(r);
            }
        }
    }
    if t0 <= t1 + 1e-9 {
        Some((t0.clamp(0.0, 1.0), t1.clamp(0.0, 1.0)))
    } else {
        None
    }
}

/// One loop followed up through the slabs: its sections, (height, ring), lowest first, all with
/// the same number of points, paired. Lofted, they make one piece of the layer.
pub type Track = Vec<(f64, Vec<(f64, f64)>)>;

/// How far a track runs on into the slab above when the outline splits, joins or ends there, mm,
/// so that the pieces join across a face and not along one (as the steps do).
const TRACK_OVERLAP: f64 = 0.2;

/// The layer as tracks to loft. While each loop of a slab has one of its own in the slab above, a
/// track goes on; where loops split or join, all tracks end and new ones begin, a step at that
/// height. A track's sections stand at its two ends and where its slabs meet, each the outline of
/// both slabs there, so the loft between two sections encloses the slab between them. `None` when
/// a track can't be sampled ([`sample_rings`]), or its rings, halfway from one section to the next,
/// cut more than `CHORD_CELLS * cell` into the slab there: the caller keeps the steps or refuses.
pub fn smooth_tracks(layers: &Layers, bounds: &Bounds, samples: usize, cell: f64) -> Option<Vec<Track>> {
    let slabs = &layers.slabs;
    let mut out = Vec::new();
    // The tracks being followed: where each began, its outlines so far, the slabs' own loops, and
    // its loop in the slab reached.
    struct Open {
        from: usize,
        polys: Vec<Vec<(f64, f64)>>,
        raw: Vec<Vec<(f64, f64)>>,
        at: usize,
    }
    let begin = |k: usize| -> Vec<Open> { slabs[k].loops.iter().enumerate().map(|(at, l)| Open { from: k, polys: vec![oriented(l)], raw: vec![oriented(l)], at }).collect() };
    let mut open = begin(0);
    for k in 0..slabs.len() {
        let paired = (k + 1 < slabs.len()).then(|| pair_loops(&slabs[k].loops, &slabs[k + 1].loops, &layers.seams[k], cell)).flatten();
        if let Some(paired) = paired {
            for t in &mut open {
                let (seam, next) = paired[t.at];
                t.polys.push(oriented(&layers.seams[k][seam]));
                t.raw.push(oriented(&slabs[k + 1].loops[next]));
                t.at = next;
            }
            continue;
        }
        let last = k + 1 == slabs.len();
        for mut t in open {
            t.polys.push(oriented(&slabs[k].loops[t.at]));
            let rings = sample_rings(&t.polys, &t.raw, bounds, samples, cell)?;
            let top = slabs[k].w1 + if last { 0.0 } else { TRACK_OVERLAP.min((slabs[k].w1 - slabs[k].w0) / 2.0) };
            let heights = (t.from..=k).map(|j| slabs[j].w0).chain([top]);
            out.push(heights.zip(rings).collect());
        }
        open = if last { Vec::new() } else { begin(k + 1) };
    }
    (!out.is_empty()).then_some(out)
}

/// For each loop of a slab, its loop in the seam with the slab above and the one in that slab;
/// `None` when they don't go one to one (the outline splits, joins, begins or ends there).
fn pair_loops(below: &[Vec<(f64, f64)>], above: &[Vec<(f64, f64)>], seam: &[Vec<(f64, f64)>], cell: f64) -> Option<Vec<(usize, usize)>> {
    if below.is_empty() || below.len() != above.len() || below.len() != seam.len() {
        return None;
    }
    // A slab's loop lies inside its seam's loop but for the simplification of the two.
    let holder = |l: &Vec<(f64, f64)>| {
        let held = |s: &Vec<(f64, f64)>| l.iter().filter(|&&p| point_in_polygon(p, s) || distance_to_polygon(p, s) <= 2.0 * SIMPLIFY_CELLS * cell).count();
        (0..seam.len()).max_by_key(|&s| held(&seam[s]))
    };
    let above: Vec<Option<usize>> = above.iter().map(holder).collect();
    let mut taken = vec![false; seam.len()];
    below
        .iter()
        .map(|l| {
            let s = holder(l)?;
            if std::mem::replace(&mut taken[s], true) {
                return None;
            }
            Some((s, above.iter().position(|&a| a == Some(s))?))
        })
        .collect()
}

/// One track's outlines as rings of the same number of points, paired from each to the next.
/// Convex loops are sampled at `samples` equal angles round the bounds' middle first (one shared
/// centre keeps the points paired), then round the middle of one loop that lies inside them all, then round each
/// loop's own area centroid, then at equal arc length round each loop's perimeter from its lowest-x vertex; concave loops (a sweep corner,
/// tabs, notches; over 3% under their convex hull) skip the bounds middle. Each trial's rings are
/// aligned to the one below by the cyclic shift that pairs their points best, then checked against
/// the raw loop (vertices and chords; a chord that cuts into the layer by more than
/// `CHORD_CELLS * cell`, or a paired jump over 20 cells between neighbouring sections, rejects
/// that sampling). The accepted rings are passed through a 1-2-1 cyclic filter that removes grid
/// staircase ripple while the same checks still hold. `None` when no sampling passes.
fn sample_rings(polys: &[Vec<(f64, f64)>], raw: &[Vec<(f64, f64)>], bounds: &Bounds, samples: usize, cell: f64) -> Option<Vec<Vec<(f64, f64)>>> {
    if samples < 8 {
        return None;
    }
    let tol = CHORD_CELLS * cell;
    let max_jump = 20.0 * cell;
    let centre = (bounds.mid(0), bounds.mid(1));
    let concave = polys.iter().any(|p| is_concave(p));
    let validate = |mut rings: Vec<Vec<(f64, f64)>>| -> Option<Vec<Vec<(f64, f64)>>> {
        if rings.len() != polys.len() {
            return None;
        }
        let m = rings.first()?.len();
        if m < 3 || rings.iter().any(|r| r.len() != m) {
            return None;
        }
        align_rings(&mut rings);
        for (k, ring) in rings.iter().enumerate() {
            if ring_cut(ring, &polys[k]) > tol {
                return None;
            }
        }
        for k in 1..rings.len() {
            let mut far = 0.0f64;
            for j in 0..m {
                let (p, q) = (rings[k - 1][j], rings[k][j]);
                far = far.max((q.0 - p.0).hypot(q.1 - p.1));
            }
            if far > max_jump {
                return None;
            }
        }
        for (j, raw) in raw.iter().enumerate() {
            for part in [0.25, 0.5, 0.75] {
                let between: Vec<(f64, f64)> = rings[j].iter().zip(&rings[j + 1]).map(|(p, q)| (p.0 + (q.0 - p.0) * part, p.1 + (q.1 - p.1) * part)).collect();
                if ring_cut(&between, raw) > tol {
                    return None;
                }
            }
        }
        Some(rings)
    };
    let try_perimeters = || -> Option<Vec<Vec<(f64, f64)>>> {
        let mut count = samples;
        while count <= 384 {
            if let Some(rings) = resample_perimeters(polys, count).and_then(&validate) {
                return Some(rings);
            }
            count *= 2;
        }
        None
    };
    // One centre for every loop, the middle of one that lies inside them all. Points paired along
    // the same ray keep the surface between two sections outside both slabs; `validate` checks it.
    // A ray that grazes the grid's steps crosses a loop more than once: its outermost crossing is
    // taken, which can only add silicone, and `SHARED_EXTRA` keeps it from filling real hollows.
    let shared = |samples: usize| {
        let middle = polys.iter().filter_map(|p| area_centroid(p)).find(|&c| polys.iter().all(|p| point_in_polygon(c, p)))?;
        let angles = uniform_angles(samples);
        let rings = polys.iter().map(|p| resample_star_angles(p, middle, &angles, true)).collect::<Option<Vec<_>>>()?;
        rings.iter().zip(polys).all(|(r, p)| signed_area(r).abs() <= SHARED_EXTRA * signed_area(p).abs()).then_some(rings)
    };
    let raw_loops = if !concave {
        resample_around(polys, centre, samples)
            .and_then(&validate)
            .or_else(|| shared(samples).and_then(&validate)).or_else(|| shared(2 * samples).and_then(&validate))
            .or_else(|| resample_centroids(polys, samples).and_then(&validate))
            .or_else(try_perimeters)?
    } else {
        shared(samples)
            .and_then(&validate)
            .or_else(|| shared(2 * samples).and_then(&validate))
            .or_else(|| resample_centroids(polys, samples).and_then(&validate))
            .or_else(try_perimeters)?
    };
    // Laplacian smoothing of the sampled rings removes the grid staircase ripple. Keep the most
    // smoothing that still passes the inward-cut and paired-jump checks against the raw loops.
    let mut loops = raw_loops;
    for passes in [2usize, 1] {
        let smoothed: Vec<Vec<(f64, f64)>> = loops.iter().map(|r| smooth_ring(r, passes)).collect();
        if let Some(ok) = validate(smoothed.clone()) {
            loops = ok;
            break;
        }
    }
    Some(loops)
}

/// Rotates every ring to the cyclic shift that pairs its points best with the ring before it, so a
/// sampling start that jumps between slabs (a tab moving the lowest-x vertex) cannot twist the loft.
fn align_rings(rings: &mut [Vec<(f64, f64)>]) {
    let m = rings.first().map_or(0, Vec::len);
    if m < 3 || rings.iter().any(|r| r.len() != m) {
        return;
    }
    for k in 1..rings.len() {
        let (head, tail) = rings.split_at_mut(k);
        let prev = &head[k - 1];
        let cur = &mut tail[0];
        let mut best = 0usize;
        let mut far = f64::INFINITY;
        for s in 0..m {
            let mut d = 0.0f64;
            for j in 0..m {
                let q = cur[(j + s) % m];
                let p = prev[j];
                d += (q.0 - p.0).powi(2) + (q.1 - p.1).powi(2);
            }
            if d < far {
                far = d;
                best = s;
            }
        }
        cur.rotate_left(best);
    }
}

/// The deepest a ring cuts inside the raw loop `poly`: its chords and its own vertices (0 when
/// they stay outside or on the raw loop).
fn ring_cut(ring: &[(f64, f64)], poly: &[(f64, f64)]) -> f64 {
    let mut worst = chord_cut(ring, poly);
    for &p in ring {
        if point_in_polygon(p, poly) {
            worst = worst.max(distance_to_polygon(p, poly));
        }
    }
    worst
}

/// One closed ring smoothed by `passes` cycles of a 1-2-1 (binomial) filter, which removes the
/// high-frequency grid staircase while keeping the ring clockwise/anticlockwise and its points
/// paired around the loop.
fn smooth_ring(ring: &[(f64, f64)], passes: usize) -> Vec<(f64, f64)> {
    let m = ring.len();
    if m < 3 {
        return ring.to_vec();
    }
    let mut cur = ring.to_vec();
    for _ in 0..passes {
        let mut next = Vec::with_capacity(m);
        for j in 0..m {
            let a = cur[(j + m - 1) % m];
            let b = cur[j];
            let c = cur[(j + 1) % m];
            next.push(((a.0 + 2.0 * b.0 + c.0) * 0.25, (a.1 + 2.0 * b.1 + c.1) * 0.25));
        }
        cur = next;
    }
    cur
}

/// The deepest a chord of `ring` cuts inside the raw loop `poly` (0 when every chord stays outside
/// or on the raw loop).
fn chord_cut(ring: &[(f64, f64)], poly: &[(f64, f64)]) -> f64 {
    let m = ring.len();
    let mut worst = 0.0f64;
    for j in 0..m {
        let (a, b) = (ring[j], ring[(j + 1) % m]);
        // Quarters of a short chord, and every half millimetre or so of a long one.
        let parts = (2.0 * (b.0 - a.0).hypot(b.1 - a.1)).ceil().clamp(4.0, 32.0) as usize;
        for i in 1..parts {
            let t = i as f64 / parts as f64;
            let p = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            if point_in_polygon(p, poly) {
                worst = worst.max(distance_to_polygon(p, poly));
            }
        }
    }
    worst
}

/// Ray casting: is `p` inside the closed polygon `poly`?
fn point_in_polygon(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Distance from `p` to the nearest edge of the polygon `poly`.
fn distance_to_polygon(p: (f64, f64), poly: &[(f64, f64)]) -> f64 {
    let n = poly.len();
    let mut best = f64::INFINITY;
    for k in 0..n {
        let (a, b) = (poly[k], poly[(k + 1) % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 1e-18 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
        best = best.min((p.0 - (a.0 + dx * t)).hypot(p.1 - (a.1 + dy * t)));
    }
    best
}

/// True when the loop is meaningfully concave: its convex hull is larger than the loop by more
/// than 3% of the hull's area. Small staircase steps left by the grid trace on a convex part stay
/// under that, so only real notches, corners and arcs count.
fn is_concave(poly: &[(f64, f64)]) -> bool {
    let hull = convex_hull(poly);
    if hull.len() < 3 {
        return false;
    }
    let hull_area = signed_area(&hull).abs();
    let area = signed_area(poly).abs();
    hull_area > 1e-12 && hull_area - area > 0.03 * hull_area
}

/// Andrew's monotone chain: the convex hull of a set of points, counter-clockwise.
pub(crate) fn convex_hull(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    pts.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-12 && (a.1 - b.1).abs() < 1e-12);
    if pts.len() < 3 {
        return pts;
    }
    let mut lower: Vec<(f64, f64)> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 {
            let (a, b) = (lower[lower.len() - 2], lower[lower.len() - 1]);
            if (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) <= 0.0 {
                lower.pop();
            } else {
                break;
            }
        }
        lower.push(p);
    }
    let mut upper: Vec<(f64, f64)> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 {
            let (a, b) = (upper[upper.len() - 2], upper[upper.len() - 1]);
            if (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) <= 0.0 {
                upper.pop();
            } else {
                break;
            }
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// A loop made counter-clockwise.
fn oriented(ring: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut poly = ring.to_vec();
    if signed_area(&poly) < 0.0 {
        poly.reverse();
    }
    poly
}

/// The equal-angle and equal-arc-length sampling directions.
fn uniform_angles(samples: usize) -> Vec<f64> {
    let tau = 2.0 * std::f64::consts::PI;
    (0..samples).map(|j| tau * j as f64 / samples as f64).collect()
}

/// Every loop resampled around one shared `centre` at equal angles.
fn resample_around(polys: &[Vec<(f64, f64)>], centre: (f64, f64), samples: usize) -> Option<Vec<Vec<(f64, f64)>>> {
    let angles = uniform_angles(samples);
    polys.iter().map(|poly| resample_star_angles(poly, centre, &angles, false)).collect()
}

/// Every loop resampled around its own area centroid (moving with the shape) at
/// equal angles: for concave loops the part's middle lies outside of (a sweep corner).
fn resample_centroids(polys: &[Vec<(f64, f64)>], samples: usize) -> Option<Vec<Vec<(f64, f64)>>> {
    let angles = uniform_angles(samples);
    let mut out: Vec<Vec<(f64, f64)>> = Vec::with_capacity(polys.len());
    for poly in polys {
        let c = area_centroid(poly)?;
        out.push(resample_star_angles(poly, c, &angles, false)?);
    }
    Some(out)
}

/// Every loop resampled at equal arc length from its lowest-x (then lowest-y) vertex,
/// counter-clockwise: the last fallback for loops with notches or tabs that no single centre sees
/// whole. Consecutive loops keep their points in perimeter order.
fn resample_perimeters(polys: &[Vec<(f64, f64)>], samples: usize) -> Option<Vec<Vec<(f64, f64)>>> {
    let mut out: Vec<Vec<(f64, f64)>> = Vec::with_capacity(polys.len());
    for poly in polys {
        out.push(resample_loop(poly, samples, loop_start(poly))?);
    }
    Some(out)
}

/// Index of the loop vertex with the lowest x, then the lowest y: the same start for every slab
/// while the outline keeps its left side, so the sections stay paired in perimeter order.
fn loop_start(poly: &[(f64, f64)]) -> usize {
    let mut start = 0usize;
    for k in 1..poly.len() {
        let (a, b) = (poly[k], poly[start]);
        if a.0 < b.0 - 1e-12 || ((a.0 - b.0).abs() <= 1e-12 && a.1 < b.1 - 1e-12) {
            start = k;
        }
    }
    start
}

/// Samples a closed counter-clockwise loop at `samples` equal arc-length steps from vertex `start`.
fn resample_loop(poly: &[(f64, f64)], samples: usize, start: usize) -> Option<Vec<(f64, f64)>> {
    let n = poly.len();
    if n < 3 || samples < 3 {
        return None;
    }
    let start = start % n;
    let mut seg: Vec<f64> = Vec::with_capacity(n);
    let mut per = 0.0;
    for k in 0..n {
        let a = poly[(start + k) % n];
        let b = poly[(start + k + 1) % n];
        let l = (b.0 - a.0).hypot(b.1 - a.1);
        seg.push(l);
        per += l;
    }
    if per <= 1e-9 {
        return None;
    }
    let mut out = Vec::with_capacity(samples);
    let mut k = 0usize;
    let mut acc = 0.0f64;
    for j in 0..samples {
        let target = per * j as f64 / samples as f64;
        while k + 1 < n && acc + seg[k] < target {
            acc += seg[k];
            k += 1;
        }
        let a = poly[(start + k) % n];
        let b = poly[(start + k + 1) % n];
        let t = if seg[k] > 1e-12 { ((target - acc) / seg[k]).clamp(0.0, 1.0) } else { 0.0 };
        out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
    }
    Some(out)
}

/// The area centroid of a counter-clockwise simple polygon; `None` when its area is zero.
fn area_centroid(poly: &[(f64, f64)]) -> Option<(f64, f64)> {
    let n = poly.len();
    let mut a = 0.0;
    let mut cx = 0.0;
    let mut cy = 0.0;
    for k in 0..n {
        let p = poly[k];
        let q = poly[(k + 1) % n];
        let cross = p.0 * q.1 - q.0 * p.1;
        a += cross;
        cx += (p.0 + q.0) * cross;
        cy += (p.1 + q.1) * cross;
    }
    if a.abs() < 1e-12 {
        return None;
    }
    Some((cx / (3.0 * a), cy / (3.0 * a)))
}

fn signed_area(p: &[(f64, f64)]) -> f64 {
    let n = p.len();
    (0..n).map(|k| p[k].0 * p[(k + 1) % n].1 - p[(k + 1) % n].0 * p[k].1).sum::<f64>() / 2.0
}

fn cross2(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

/// Samples a simple polygon star-shaped around `centre` at the given directions (ascending),
/// starting from +u. A ray that misses the boundary, or meets it at two different distances,
/// gives `None`.
fn resample_star_angles(poly: &[(f64, f64)], centre: (f64, f64), angles: &[f64], outermost: bool) -> Option<Vec<(f64, f64)>> {
    let n = poly.len();
    if n < 3 || angles.len() < 3 {
        return None;
    }
    let mut out = Vec::with_capacity(angles.len());
    for &angle in angles {
        let dir = (angle.cos(), angle.sin());
        let mut hits: Vec<f64> = Vec::new();
        for k in 0..n {
            let a = (poly[k].0 - centre.0, poly[k].1 - centre.1);
            let b = (poly[(k + 1) % n].0 - centre.0, poly[(k + 1) % n].1 - centre.1);
            let e = (b.0 - a.0, b.1 - a.1);
            let den = cross2(dir, e);
            if den.abs() < 1e-12 {
                continue;
            }
            let t = cross2(a, e) / den;
            let u = cross2(a, dir) / den;
            let edge = -1e-9..=1.0 + 1e-9;
            if t > 1e-9 && edge.contains(&u) {
                hits.push(t);
            }
        }
        hits.sort_by(f64::total_cmp);
        hits.dedup_by(|x, y| (*x - *y).abs() <= 1e-7 * x.abs().max(y.abs()).max(1.0));
        if hits.is_empty() || (hits.len() > 1 && !outermost) {
            return None;
        }
        let r = hits[hits.len() - 1];
        out.push((centre.0 + r * dir.0, centre.1 + r * dir.1));
    }
    Some(out)
}

/// Samples a simple polygon star-shaped around `centre` at `samples` equal angles (starting from
/// +u); used by the unit tests and the simple checks.
#[cfg(test)]
fn resample_star(poly: &[(f64, f64)], centre: (f64, f64), samples: usize) -> Option<Vec<(f64, f64)>> {
    let angles: Vec<f64> = (0..samples)
        .map(|j| 2.0 * std::f64::consts::PI * j as f64 / samples as f64)
        .collect();
    resample_star_angles(poly, centre, &angles, false)
}

type Vertex = (i64, i64);

/// The outer boundaries of the occupied cells, simplified.
pub(crate) fn trace(occupied: &[bool], nx: usize, ny: usize, origin: (f64, f64), c: f64) -> Vec<Vec<(f64, f64)>> {
    let at = |i: i64, j: i64| i >= 0 && j >= 0 && (i as usize) < nx && (j as usize) < ny && occupied[i as usize * ny + j as usize];
    // Each occupied cell's edge against an empty cell, directed so the cell is on its left.
    let mut edges: Vec<(Vertex, Vertex)> = Vec::new();
    for i in 0..nx as i64 {
        for j in 0..ny as i64 {
            if !at(i, j) {
                continue;
            }
            if !at(i, j - 1) {
                edges.push(((i, j), (i + 1, j)));
            }
            if !at(i + 1, j) {
                edges.push(((i + 1, j), (i + 1, j + 1)));
            }
            if !at(i, j + 1) {
                edges.push(((i + 1, j + 1), (i, j + 1)));
            }
            if !at(i - 1, j) {
                edges.push(((i, j + 1), (i, j)));
            }
        }
    }
    let mut leaving: HashMap<Vertex, Vec<usize>> = HashMap::new();
    for (k, e) in edges.iter().enumerate() {
        leaving.entry(e.0).or_default().push(k);
    }
    let mut used = vec![false; edges.len()];
    let mut out = Vec::new();
    for s in 0..edges.len() {
        if used[s] {
            continue;
        }
        let mut ring: Vec<Vertex> = Vec::new();
        let mut k = s;
        let closed = loop {
            used[k] = true;
            ring.push(edges[k].0);
            let end = edges[k].1;
            if end == edges[s].0 {
                break true;
            }
            match leaving.get(&end).and_then(|v| v.iter().copied().find(|&n| !used[n])) {
                Some(n) => k = n,
                None => break false,
            }
        };
        // Counter-clockwise rings are outlines; clockwise ones are holes, which are filled.
        if closed && ring.len() >= 4 && area(&ring) > 0.0 {
            let pts = simplify(&ring, SIMPLIFY_CELLS);
            if pts.len() >= 3 {
                out.push(pts.iter().map(|&(x, y)| (origin.0 + x as f64 * c, origin.1 + y as f64 * c)).collect());
            }
        }
    }
    out
}

/// The area, positive counter-clockwise.
fn area(ring: &[Vertex]) -> f64 {
    let n = ring.len();
    (0..n).map(|k| (ring[k].0 * ring[(k + 1) % n].1 - ring[(k + 1) % n].0 * ring[k].1) as f64).sum::<f64>() / 2.0
}

/// A closed ring with the points on straight runs dropped and then the ones within `tol` cells of
/// the line between their neighbours (Douglas-Peucker), kept as they are on the grid.
fn simplify(ring: &[Vertex], tol: f64) -> Vec<Vertex> {
    let n = ring.len();
    let mut corners: Vec<Vertex> = Vec::new();
    for k in 0..n {
        let (a, b, c) = (ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]);
        if (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0) != 0 {
            corners.push(b);
        }
    }
    let m = corners.len();
    if m <= 4 {
        return corners;
    }
    // Split at the point farthest from the first, so each half is an open chain.
    let far = (1..m).max_by_key(|&k| (corners[k].0 - corners[0].0).pow(2) + (corners[k].1 - corners[0].1).pow(2)).unwrap_or(1);
    let mut keep = vec![false; m];
    keep[0] = true;
    keep[far] = true;
    dp(&corners, 0, far, tol, &mut keep);
    let mut wrapped: Vec<Vertex> = corners[far..].to_vec();
    wrapped.extend_from_slice(&corners[..1]);
    let mut keep2 = vec![false; wrapped.len()];
    keep2[0] = true;
    let last = wrapped.len() - 1;
    keep2[last] = true;
    dp(&wrapped, 0, last, tol, &mut keep2);
    let mut out: Vec<Vertex> = (0..=far).filter(|&k| keep[k]).map(|k| corners[k]).collect();
    out.extend((1..last).filter(|&k| keep2[k]).map(|k| wrapped[k]));
    out
}

fn dp(p: &[Vertex], a: usize, b: usize, tol: f64, keep: &mut [bool]) {
    if b <= a + 1 {
        return;
    }
    let (ax, ay, bx, by) = (p[a].0 as f64, p[a].1 as f64, p[b].0 as f64, p[b].1 as f64);
    let len = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt().max(1e-9);
    let (mut worst, mut at) = (0.0f64, a);
    for (k, q) in p.iter().enumerate().take(b).skip(a + 1) {
        let d = ((bx - ax) * (ay - q.1 as f64) - (ax - q.0 as f64) * (by - ay)).abs() / len;
        if d > worst {
            (worst, at) = (d, k);
        }
    }
    if worst > tol {
        keep[at] = true;
        dp(p, a, at, tol, keep);
        dp(p, at, b, tol, keep);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    fn polygon_area(l: &[(f64, f64)]) -> f64 {
        let n = l.len();
        (0..n).map(|k| l[k].0 * l[(k + 1) % n].1 - l[(k + 1) % n].0 * l[k].1).sum::<f64>() / 2.0
    }

    /// Distance from a point to a rectangle (footprint or section) in (u, v).
    fn dist2_to_rect(p: (f64, f64), min: [f64; 2], max: [f64; 2]) -> f64 {
        let dx = (min[0] - p.0).max(0.0).max(p.0 - max[0]);
        let dy = (min[1] - p.1).max(0.0).max(p.1 - max[1]);
        dx.hypot(dy)
    }

    /// Smallest distance from a closed root polygon's boundary to a rectangle, sampled along each
    /// edge (the polygons here are straight-edged, so this catches a chord cutting a corner).
    fn boundary_distance(ring: &[(f64, f64)], min: [f64; 2], max: [f64; 2]) -> f64 {
        let n = ring.len();
        let mut best = f64::INFINITY;
        for k in 0..n {
            let (a, b) = (ring[k], ring[(k + 1) % n]);
            for j in 0..=16 {
                let t = j as f64 / 16.0;
                let p = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                best = best.min(dist2_to_rect(p, min, max));
            }
        }
        best
    }

    /// Smallest distance from a closed ring's boundary to a union of rectangles (min over them,
    /// valid outside both; the boxes overlap here).
    fn boundary_distance_to_rects(ring: &[(f64, f64)], rects: &[([f64; 2], [f64; 2])]) -> f64 {
        let n = ring.len();
        let mut best = f64::INFINITY;
        for k in 0..n {
            let (a, b) = (ring[k], ring[(k + 1) % n]);
            for j in 0..=16 {
                let t = j as f64 / 16.0;
                let p = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                for &(min, max) in rects {
                    best = best.min(dist2_to_rect(p, min, max));
                }
            }
        }
        best
    }

    /// Smallest 3D distance from the boundary of a slab's outline (at either end of its w span) to
    /// the part's bounds.
    fn slab_clearance(slab: &Slab, bounds: &Bounds) -> f64 {
        let min2 = [bounds.min[0], bounds.min[1]];
        let max2 = [bounds.max[0], bounds.max[1]];
        let mut best = f64::INFINITY;
        for w in [slab.w0, slab.w1] {
            let dz = (bounds.min[2] - w).max(0.0).max(w - bounds.max[2]);
            for ring in &slab.loops {
                let d2 = boundary_distance(ring, min2, max2);
                best = best.min(d2.hypot(dz));
            }
        }
        best
    }

    #[test]
    fn a_box_grows_to_a_rounded_box_within_a_cell_of_the_layer() {
        let mesh = cuboid([0.0, 0.0, 0.0], [20.0, 10.0, 6.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 10.0, 6.0] };
        let r = 3.0;
        let s = slabs(&mesh, &bounds, r, 6);
        assert_eq!(s.len(), 6);
        assert!((s[0].w0 + 3.0).abs() < 1e-9 && (s[5].w1 - 9.0).abs() < 1e-9);
        // A slab level with the middle of the box: the box's footprint grown by at least r, with
        // square grid corners and the padding kept on the safe side.
        let mid = &s[2];
        assert_eq!(mid.loops.len(), 1);
        let a = polygon_area(&mid.loops[0]);
        let e = extent(&bounds, r);
        assert!(a >= 26.0 * 16.0 && a < (20.0 + 2.0 * e) * (10.0 + 2.0 * e), "area {a}");
        let (lo, hi) = mid.loops[0].iter().fold((f64::INFINITY, f64::NEG_INFINITY), |acc, p| (acc.0.min(p.0), acc.1.max(p.0)));
        assert!(lo <= -r + 1e-9 && lo >= -extent(&bounds, r) - 1e-9 && hi >= 20.0 + r - 1e-9 && hi <= 20.0 + extent(&bounds, r) + 1e-9, "u from {lo} to {hi}");
        // Every slab's grown outline stays at least r from the box, bottom and top caps included.
        for slab in &s {
            let d = slab_clearance(slab, &bounds);
            assert!(d >= r - 1e-6, "slab clearance {d} < {r}");
        }
        // The slab below the box (inside the layer's reach) is smaller than the middle ones, and
        // the one at the very bottom still exists.
        let bottom = polygon_area(&s[0].loops[0]);
        assert!(bottom < a && bottom > 0.0);
    }

    #[test]
    fn a_hole_through_the_part_is_filled() {
        // A frame: four boxes round a 4 x 4 hole.
        let m = Mesh::merged(&[
            cuboid([0.0, 0.0, 0.0], [12.0, 4.0, 4.0]),
            cuboid([0.0, 8.0, 0.0], [12.0, 12.0, 4.0]),
            cuboid([0.0, 4.0, 0.0], [4.0, 8.0, 4.0]),
            cuboid([8.0, 4.0, 0.0], [12.0, 8.0, 4.0]),
        ]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [12.0, 12.0, 4.0] };
        let s = slabs(&m, &bounds, 3.0, 3);
        assert_eq!(s[1].loops.len(), 1);
    }

    #[test]
    fn two_parts_apart_make_two_outlines() {
        let m = Mesh::merged(&[cuboid([0.0, 0.0, 0.0], [5.0, 5.0, 5.0]), cuboid([40.0, 0.0, 0.0], [45.0, 5.0, 5.0])]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [45.0, 5.0, 5.0] };
        let layers = loft_layers(&m, &bounds, 3.0, 3);
        assert_eq!(layers.slabs[1].loops.len(), 2);
        // Each is lofted by itself.
        assert_eq!(smooth_tracks(&layers, &bounds, 96, cell(&bounds, 3.0)).map(|t| t.len()), Some(2));
    }

    #[test]
    fn a_thin_fin_is_kept_in_the_prism_and_falls_back_to_steps_when_lofting_cannot_pair() {
        // A 21 x 0.2 x 6 fin from x = 19 to 40 on a 20 x 20 x 10 block: thinner than a cell, so the
        // old centre-column shadow missed it. Its grown shadow keeps the fin, while a loft would
        // have to introduce a long thin tongue in a single slab (perimeter pairing jumps far past
        // the tolerance), so smooth sections are refused and the outline stays stepped.
        let mesh = Mesh::merged(&[cuboid([0.0, 0.0, 0.0], [20.0, 20.0, 10.0]), cuboid([19.0, 5.3, 2.0], [40.0, 5.5, 8.0])]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [40.0, 20.0, 10.0] };
        let r = 4.0;
        let p = prism(&mesh, &bounds, r);
        assert_eq!(p.len(), 1);
        let d = boundary_distance_to_rects(&p[0], &[([0.0, 0.0], [20.0, 20.0]), ([19.0, 5.3], [40.0, 5.5])]);
        assert!(d >= r - 1e-6, "prism clearance round the fin {d} < {r}");
        let hi = p[0].iter().map(|q| q.0).fold(f64::NEG_INFINITY, f64::max);
        assert!(hi >= 40.0 + r - 1e-6, "fin tip reaches past 44 mm, got {hi}");
        let cell = cell(&bounds, r);
        let layers = loft_layers(&mesh, &bounds, r, 32);
        assert!(layers.slabs.iter().all(|slab| slab.loops.len() == 1));
        assert!(smooth_tracks(&layers, &bounds, 96, cell).is_none());
    }

    /// Smallest distance between two non-crossing closed polygons: the closest pair of boundary
    /// points is a vertex of one and the nearest point on an edge of the other.
    fn polygon_ring_distance(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
        let mut best = f64::INFINITY;
        for &p in a {
            best = best.min(distance_to_polygon(p, b));
        }
        for &p in b {
            best = best.min(distance_to_polygon(p, a));
        }
        best
    }

    #[test]
    fn projected_prism_box_keeps_the_silicone_and_wall_round_an_l_shape() {
        // An L-shaped footprint: the projection should keep the notch, grow by the silicone
        // thickness, and leave at least the box wall between inside and outside all round.
        let mesh = Mesh::merged(&[cuboid([0.0, 0.0, 0.0], [30.0, 10.0, 6.0]), cuboid([0.0, 0.0, 0.0], [10.0, 30.0, 6.0])]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [30.0, 30.0, 6.0] };
        let (r, wall) = (4.0, 2.5);
        let (inside, outside, cell) = prism_box(&mesh, &bounds, r, wall);
        assert_eq!(inside.len(), 1);
        assert_eq!(outside.len(), 1);
        let arms = [([0.0, 0.0], [30.0, 10.0]), ([0.0, 0.0], [10.0, 30.0])];
        let clearance = boundary_distance_to_rects(&inside[0], &arms);
        assert!(clearance >= r - 1e-6, "inside clearance {clearance} < {r}");
        assert!(inside[0].iter().all(|&p| point_in_polygon(p, &outside[0])), "outside does not enclose inside");
        let thickness = polygon_ring_distance(&outside[0], &inside[0]);
        assert!(thickness >= wall - 1e-6, "prism wall {thickness} < {wall}");
        let outside_clearance = boundary_distance_to_rects(&outside[0], &arms);
        assert!(outside_clearance >= r + wall - 1e-6, "outside clearance {outside_clearance} < {}", r + wall);
        // The notch is followed, not boxed in: the outline is much smaller than the grown box.
        assert!(loops_area(&inside) < 0.85 * (30.0 + 2.0 * r) * (30.0 + 2.0 * r), "the L notch was boxed in");
        assert!(loops_area(&outside) > loops_area(&inside));
        // The wall carries at most about a couple of grid cells of conservative overshoot beyond the requested wall.
        assert!(thickness <= wall + 2.0 * cell, "prism wall {thickness} > {wall} + 2 cells of {cell}");
    }

    #[test]
    fn the_prism_box_wall_scales_with_the_requested_wall_and_keeps_the_inside() {
        let mesh = cuboid([0.0, 0.0, 0.0], [20.0, 20.0, 10.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 20.0, 10.0] };
        let r = 4.0;
        let (thin_in, thin_out, thin_cell) = prism_box(&mesh, &bounds, r, 1.0);
        let (thick_in, thick_out, thick_cell) = prism_box(&mesh, &bounds, r, 6.0);
        for (inside, outside) in [(&thin_in, &thin_out), (&thick_in, &thick_out)] {
            assert_eq!(inside.len(), 1);
            assert_eq!(outside.len(), 1);
            let clearance = boundary_distance(&inside[0], [0.0, 0.0], [20.0, 20.0]);
            assert!(clearance >= r - 1e-6, "inside clearance {clearance} < {r}");
            assert!(inside[0].iter().all(|&p| point_in_polygon(p, &outside[0])), "outside does not enclose inside");
        }
        let thin = polygon_ring_distance(&thin_out[0], &thin_in[0]);
        let thick = polygon_ring_distance(&thick_out[0], &thick_in[0]);
        assert!(thin >= 1.0 - 1e-6 && thin <= 1.0 + 2.0 * thin_cell, "wall 1.0 gave thickness {thin} (cell {thin_cell})");
        assert!(thick >= 6.0 - 1e-6 && thick <= 6.0 + 2.0 * thick_cell, "wall 6.0 gave thickness {thick} (cell {thick_cell})");
        // The thickness follows the requested wall instead of a hard-coded wall.
        assert!((thick - thin - 5.0).abs() <= 2.0 * (thin_cell + thick_cell), "wall difference {} for 5 mm change", thick - thin);
        let thin_area = loops_area(&thin_in);
        let thick_area = loops_area(&thick_in);
        assert!(
            (thin_area - thick_area).abs() <= 0.05 * thin_area.max(thick_area),
            "inside area changed with the wall: {thin_area} vs {thick_area}"
        );
    }

    #[test]
    fn a_narrow_gap_between_two_cavities_is_closed_and_keeps_the_wall_thickness() {
        // Two 20 mm blocks with a 20 mm gap: grown by r = 9 the cavities leave only a 2 mm web,
        // narrower than the 2.5 mm wall, so closing merges them into one inside outline and the
        // outside is grown from that filled shape, leaving no fragile web and at least the wall.
        let mesh = Mesh::merged(&[cuboid([0.0, 0.0, 0.0], [20.0, 20.0, 10.0]), cuboid([40.0, 0.0, 0.0], [60.0, 20.0, 10.0])]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [60.0, 20.0, 10.0] };
        let (r, wall) = (9.0, 2.5);
        let (inside, outside, cell) = prism_box(&mesh, &bounds, r, wall);
        assert_eq!(inside.len(), 1, "the narrow web was not closed");
        assert_eq!(outside.len(), 1);
        let thickness = polygon_ring_distance(&outside[0], &inside[0]);
        assert!(thickness >= wall - 1e-6, "prism wall {thickness} < {wall}");
        assert!(thickness <= wall + 2.0 * cell, "prism wall {thickness} > {wall} + 2 cells of {cell}");
        // The inside is the merged grown rectangle, not two blocks joined by a thin web.
        let area = loops_area(&inside);
        assert!(area > 0.9 * (60.0 + 2.0 * r) * (20.0 + 2.0 * r), "merged inside area {area} is too small");
        assert!(loops_area(&outside) > area);
    }

    #[test]
    fn islands_inside_a_filled_hole_are_dropped_from_both_prism_box_outlines() {
        // An 80 x 80 frame with 10 mm walls and a loose 10 x 10 block in its 60 x 60 hole: the trace
        // fills the hole, which leaves a spurious island outline for the loose block; only the big
        // filled grown square should remain.
        let ring = Mesh::merged(&[
            cuboid([0.0, 0.0, 0.0], [80.0, 10.0, 10.0]),
            cuboid([0.0, 70.0, 0.0], [80.0, 80.0, 10.0]),
            cuboid([0.0, 10.0, 0.0], [10.0, 70.0, 10.0]),
            cuboid([70.0, 10.0, 0.0], [80.0, 70.0, 10.0]),
        ]);
        let mesh = Mesh::merged(&[ring, cuboid([35.0, 35.0, 0.0], [45.0, 45.0, 10.0])]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [80.0, 80.0, 10.0] };
        let r = 3.0;
        let (inside, outside, cell) = prism_box(&mesh, &bounds, r, 2.5);
        assert_eq!(inside.len(), 1, "island not dropped from inside");
        assert_eq!(outside.len(), 1, "island not dropped from outside");
        let area = loops_area(&inside);
        assert!(area > 0.9 * 86.0 * 86.0 && area < 1.1 * 86.0 * 86.0, "inside area {area} is not near the filled 86 mm square");
        let (lo, hi) = loops_bounds_for_test(&inside[0]);
        // A square fills its bounding box; adding the loose island would push the total area past it.
        assert!(area < (hi.0 - lo.0) * (hi.1 - lo.1), "island area was double-counted: {area}");
        assert!(loops_area(&outside) > area);
        let thickness = polygon_ring_distance(&outside[0], &inside[0]);
        assert!(thickness >= 2.5 - 1e-6, "prism wall {thickness} < 2.5");
        assert!(thickness <= 2.5 + 2.0 * cell, "prism wall {thickness} > 2.5 + 2 cells of {cell}");
    }

    fn loops_bounds_for_test(ring: &[(f64, f64)]) -> ((f64, f64), (f64, f64)) {
        let lo = ring.iter().fold((f64::INFINITY, f64::INFINITY), |a, p| (a.0.min(p.0), a.1.min(p.1)));
        let hi = ring.iter().fold((f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| (a.0.max(p.0), a.1.max(p.1)));
        (lo, hi)
    }

    #[test]
    fn a_long_thin_part_gets_a_coarse_finite_prism_box_grid_within_the_cell_cap() {
        // A 100 m x 1 m x 1 m bar: the old four-pass coarsening could leave > 160,000 cells; the
        // binary search must find a cell that fits and the outline must still be traced.
        let mesh = cuboid([0.0, 0.0, 0.0], [100000.0, 1.0, 1.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [100000.0, 1.0, 1.0] };
        let (inside, outside, cell) = prism_box(&mesh, &bounds, 1.0, 1.0);
        assert!(cell > 1.0, "expected a coarsened cell, got {cell}");
        assert!(!inside.is_empty(), "inside outline is empty");
        assert!(!outside.is_empty(), "outside outline is empty");
        assert!(inside.iter().flatten().all(|&(x, y)| x.is_finite() && y.is_finite()), "non-finite inside coordinate");
        assert!(outside.iter().flatten().all(|&(x, y)| x.is_finite() && y.is_finite()), "non-finite outside coordinate");
        let x_hi = inside.iter().flatten().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        assert!(x_hi >= 100000.0, "inside outline does not span the bar: {x_hi}");
    }

    #[test]
    fn a_small_part_with_large_silicone_keeps_the_prism_box_cell_within_the_guard() {
        // A 10 mm cube with r = 40: the cell is capped by wall / 2.5 (1.0 mm), not wall / 2, so the
        // prism box is not refused by the pour box's resolution guard.
        let mesh = cuboid([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [10.0, 10.0, 10.0] };
        let (inside, outside, cell) = prism_box(&mesh, &bounds, 40.0, 2.5);
        assert!(!inside.is_empty() && !outside.is_empty());
        assert!(cell <= 1.0 + 1e-9, "cell {cell} exceeds wall / 2.5");
        assert!(cell >= 0.2 - 1e-9, "cell {cell} is below the 0.2 mm floor");
    }

    #[test]
    fn a_rotated_part_keeps_at_least_the_requested_wall_after_simplification() {
        // These angles are where the unpadded outer wall actually came out thin in review probes
        // (1.044 mm for 1.2 mm and 2.263 mm for 2.5 mm); 45 degrees happened to hide the bug.
        for (x, y, z, r, wall, angle) in [(40.0, 15.0, 10.0, 10.0, 1.2, 2.37_f64), (200.0, 150.0, 40.0, 10.0, 2.5, 24.37)] {
            let a = angle.to_radians();
            let (s, c) = (a.sin(), a.cos());
            let mut mesh = cuboid([0.0, 0.0, 0.0], [x, y, z]);
            mesh.place(&[[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]);
            let (min, max) = mesh.bounds();
            let bounds = Bounds { min, max };
            let (inside, outside, cell) = prism_box(&mesh, &bounds, r, wall);
            assert_eq!(inside.len(), 1, "{x}x{y} at {angle} deg inside loops");
            assert_eq!(outside.len(), 1, "{x}x{y} at {angle} deg outside loops");
            let thickness = polygon_ring_distance(&outside[0], &inside[0]);
            assert!(thickness >= wall - 1e-6, "rotated {x}x{y} at {angle} deg prism wall {thickness} < {wall}");
            assert!(thickness <= wall + 2.0 * cell + 1e-6, "rotated {x}x{y} at {angle} deg prism wall {thickness} > {wall} + 2 cells of {cell}");
        }
    }

    fn rings_of(s: &[Slab], bounds: &Bounds, samples: usize) -> Option<Vec<Vec<(f64, f64)>>> {
        sample_rings(&s.iter().map(|s| oriented(&s.loops[0])).collect::<Vec<_>>(), &[], bounds, samples, 0.5)
    }

    /// The nearest a track's loft (straight between sections) comes to boxes of material.
    fn track_clearance(tracks: &[Track], boxes: &[([f64; 3], [f64; 3])]) -> f64 {
        let mut best = f64::INFINITY;
        for t in tracks {
            for pair in t.windows(2) {
                for k in 0..=8 {
                    let f = k as f64 / 8.0;
                    let w = pair[0].0 + (pair[1].0 - pair[0].0) * f;
                    for (p, q) in pair[0].1.iter().zip(&pair[1].1) {
                        let at = [p.0 + (q.0 - p.0) * f, p.1 + (q.1 - p.1) * f, w];
                        for (a, b) in boxes {
                            let d = [0, 1, 2].map(|i| (a[i] - at[i]).max(at[i] - b[i]).max(0.0));
                            best = best.min((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt());
                        }
                    }
                }
            }
        }
        best
    }

    #[test]
    fn legs_that_split_from_a_base_each_get_a_track() {
        let boxes = [([0.0, 0.0, 0.0], [30.0, 10.0, 4.0]), ([0.0, 0.0, 3.0], [6.0, 10.0, 18.0]), ([24.0, 0.0, 3.0], [30.0, 10.0, 18.0])];
        let mesh = Mesh::merged(&boxes.map(|(a, b)| cuboid(a, b)));
        let bounds = Bounds { min: [0.0; 3], max: [30.0, 10.0, 18.0] };
        let r = 4.0;
        let layers = loft_layers(&mesh, &bounds, r, 20);
        let tracks = smooth_tracks(&layers, &bounds, 96, cell(&bounds, r)).expect("both legs loft");
        assert_eq!(tracks.len(), 3, "the base and two legs");
        let (base, legs) = (&tracks[0], &tracks[1..]);
        let split = base.last().unwrap().0;
        for leg in legs {
            assert!((split - leg[0].0 - 0.2).abs() < 1e-9, "the base runs on into the legs");
            assert!((leg.last().unwrap().0 - 22.0).abs() < 1e-9);
        }
        // One leg on each side, all the way up.
        assert!(legs[0].iter().all(|(_, l)| l.iter().all(|p| p.0 < 15.0)) != legs[1].iter().all(|(_, l)| l.iter().all(|p| p.0 < 15.0)));
        let d = track_clearance(&tracks, &boxes);
        assert!(d >= r - 1e-6, "clearance {d}");
    }

    /// A round bar standing on z, 96 sides.
    fn bar(radius: f64, z0: f64, z1: f64) -> Mesh {
        let n = 96;
        let mut points = vec![[0.0, 0.0, z0], [0.0, 0.0, z1]];
        for z in [z0, z1] {
            points.extend((0..n).map(|k| {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                [radius * a.cos(), radius * a.sin(), z]
            }));
        }
        let triangles = (0..n).flat_map(|k| {
            let (a, b) = (2 + k, 2 + (k + 1) % n);
            [[a, b, b + n], [a, b + n, a + n], [0, b, a], [1, a + n, b + n]]
        });
        Mesh { triangles: triangles.collect(), points, shift: [0.0; 3] }
    }

    #[test]
    fn a_thin_wall_with_a_draft_is_in_every_slab() {
        // 0.4 mm at the foot, 0.3 at the top: no column through a cell's middle need meet it.
        for (foot, top, r) in [(0.4, 0.3, 4.0), (0.7, 0.5, 3.0), (0.3, 0.1, 5.0)] {
            let side = |y: f64, t: f64, z: f64| [[0.0, y - t / 2.0, z], [60.0, y - t / 2.0, z], [60.0, y + t / 2.0, z], [0.0, y + t / 2.0, z]];
            let mut points = side(0.13, foot, 0.0).to_vec();
            points.extend(side(0.13, top, 40.0));
            let mut triangles = vec![[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7]];
            for k in 0..4 {
                let n = (k + 1) % 4;
                triangles.extend([[k, n, n + 4], [k, n + 4, k + 4]]);
            }
            let mesh = Mesh { points, triangles, shift: [0.0; 3] };
            let bounds = Bounds { min: [0.0, 0.13 - foot / 2.0, 0.0], max: [60.0, 0.13 + foot / 2.0, 40.0] };
            for s in layer_slabs(&mesh, &bounds, r, 20).iter().chain(&loft_layers(&mesh, &bounds, r, 20).slabs) {
                if s.w1 < 0.0 || s.w0 > 40.0 {
                    continue;
                }
                assert_eq!(s.loops.len(), 1, "slab at {}", s.w0);
                for (u, v) in (0..=120).map(|k| k as f64 / 2.0).flat_map(|u| [(u, 0.13 - r + 0.01), (u, 0.13 + r - 0.01)]) {
                    assert!(point_in_polygon((u, v), &s.loops[0]), "({u}, {v}) at {} with a {r} mm layer", s.w0);
                }
            }
        }
    }

    #[test]
    fn an_island_in_a_filled_hole_is_not_lofted() {
        // A frame with a post in its hole, held by a bar at the top (the hole is filled anyway).
        let boxes = [
            ([0.0, 0.0, 0.0], [80.0, 10.0, 10.0]),
            ([0.0, 70.0, 0.0], [80.0, 80.0, 10.0]),
            ([0.0, 9.0, 0.0], [10.0, 71.0, 10.0]),
            ([70.0, 9.0, 0.0], [80.0, 71.0, 10.0]),
            ([35.0, 35.0, 0.0], [45.0, 45.0, 10.0]),
            ([9.0, 38.0, 8.0], [71.0, 42.0, 10.0]),
        ];
        let mesh = Mesh::merged(&boxes.map(|(a, b)| cuboid(a, b)));
        let bounds = Bounds { min: [0.0; 3], max: [80.0, 80.0, 10.0] };
        let layers = loft_layers(&mesh, &bounds, 3.0, 20);
        assert!(layers.slabs.iter().all(|s| s.loops.len() == 1), "{:?}", layers.slabs.iter().map(|s| s.loops.len()).collect::<Vec<_>>());
        assert_eq!(smooth_tracks(&layers, &bounds, 96, cell(&bounds, 3.0)).map(|t| t.len()), Some(1));
    }

    #[test]
    fn a_shared_middle_takes_grazing_rays_but_fills_no_real_hollow() {
        // An L whose middle sees every corner is sampled round it; a U's hollow would be filled, so
        // it is not, and its rings go down into the hollow.
        let u = vec![(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (20.0, 30.0), (20.0, 14.0), (10.0, 14.0), (10.0, 30.0), (0.0, 30.0)];
        let bounds = Bounds { min: [0.0; 3], max: [30.0, 30.0, 10.0] };
        let rings = sample_rings(&[u.clone(), u.clone()], &[u.clone()], &bounds, 192, 0.5).expect("samples");
        assert!(signed_area(&rings[0]).abs() < SHARED_EXTRA * signed_area(&u).abs(), "the hollow is kept");
        // A step of one cell on a long side, seen at a grazing angle from the middle.
        let step = vec![(0.0, 0.0), (60.0, 0.0), (60.0, 6.0), (31.0, 6.0), (31.0, 6.5), (0.0, 6.5)];
        let far = [step.clone(), vec![(40.0, 0.0), (60.0, 0.0), (60.0, 6.0), (40.0, 6.0)]];
        assert!(resample_star_angles(&step, (50.0, 3.0), &uniform_angles(720), false).is_none(), "some ray meets it twice or more");
        assert!(resample_star_angles(&far[0], (50.0, 3.0), &uniform_angles(720), true).is_some());
    }

    #[test]
    fn the_surface_between_sections_is_checked_against_the_slab() {
        // Two sections that each clear a small square, but whose loft would cross a wider slab.
        let square = |a: f64| vec![(-a, -a), (a, -a), (a, a), (-a, a)];
        let bounds = Bounds { min: [-20.0, -20.0, 0.0], max: [20.0, 20.0, 1.0] };
        let polys = [square(8.0), square(8.0)];
        assert!(sample_rings(&polys, &[square(8.0)], &bounds, 96, 0.5).is_some());
        assert!(sample_rings(&polys, &[square(10.0)], &bounds, 96, 0.5).is_none());
    }

    #[test]
    fn a_long_chord_is_checked_all_along() {
        // A chord over a corner is deepest between its quarters: 1.2 where they see 0.98.
        let corner = [(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)];
        assert!(chord_cut(&[(16.0, 0.0), (0.0, 1.3), (-5.0, -5.0)], &corner) > 1.15);
    }

    #[test]
    fn wedges_loft_up_to_their_edge() {
        for (l, w, h) in [(30.0, 20.0, 10.0), (30.0, 20.0, 6.0), (30.0, 20.0, 16.0), (60.0, 15.0, 20.0), (20.0, 20.0, 30.0)] {
            let mesh = Mesh {
                points: vec![[0.0, 0.0, 0.0], [l, 0.0, 0.0], [l, 0.0, h], [0.0, w, 0.0], [l, w, 0.0], [l, w, h]],
                triangles: vec![[0, 1, 2], [3, 5, 4], [0, 3, 4], [0, 4, 1], [1, 4, 5], [1, 5, 2], [0, 2, 5], [0, 5, 3]],
                shift: [0.0; 3],
            };
            let bounds = Bounds { min: [0.0; 3], max: [l, w, h] };
            for count in [20, 32] {
                let layers = loft_layers(&mesh, &bounds, 4.0, count);
                let tracks = smooth_tracks(&layers, &bounds, 96, cell(&bounds, 4.0));
                assert_eq!(tracks.map(|t| t.len()), Some(1), "{l} x {w} x {h}, {count} slabs");
                // The sides are as high as the slope, so the top outline is short, not a frame.
                let top = &layers.slabs[count - 1].loops[0];
                assert!(top.iter().all(|p| p.0 > 0.4 * l), "{l} x {w} x {h}, {count} slabs");
                // And the loft keeps its distance from the slope's planes and the box round the wedge.
                let long = l.hypot(h);
                for pair in smooth_tracks(&layers, &bounds, 96, cell(&bounds, 4.0)).unwrap()[0].windows(2) {
                    for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
                        let z = pair[0].0 + (pair[1].0 - pair[0].0) * f;
                        for (p, q) in pair[0].1.iter().zip(&pair[1].1) {
                            let (x, y) = (p.0 + (q.0 - p.0) * f, p.1 + (q.1 - p.1) * f);
                            // The triangle's nearest point to (x, z), and the distance out along y.
                            let above = (z * l - x * h) / long;
                            let along = ((x * l + z * h) / long).clamp(0.0, long);
                            let flat = if above > 0.0 {
                                (x - along * l / long).hypot(z - along * h / long)
                            } else {
                                (x - x.clamp(0.0, l)).hypot(z - z.clamp(0.0, h))
                            };
                            let gap = flat.hypot((-y).max(y - w).max(0.0));
                            assert!(gap >= 4.0 - 1e-6, "{l} x {w} x {h}, {count} slabs: {gap} at {x} {y} {z}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_plain_shoulder_keeps_the_whole_layer_between_sections() {
        // A 38 x 11 mm flange on a 20 x 190 mm shaft (#39, item 6): with sections in the middle of
        // the slabs the loft left 3.79 of 4 mm at the flange's top rim.
        let bars = [(10.0, 2.0, 192.0), (19.0, 0.0, 11.0)];
        let mesh = Mesh::merged(&bars.map(|(r, a, b)| bar(r, a, b)));
        let bounds = Bounds { min: [-19.0, -19.0, 0.0], max: [19.0, 19.0, 192.0] };
        for count in [20, 32] {
            let layers = loft_layers(&mesh, &bounds, 4.0, count);
            let tracks = smooth_tracks(&layers, &bounds, 96, cell(&bounds, 4.0)).expect("lofts");
            let mut best = f64::INFINITY;
            for pair in tracks[0].windows(2) {
                for k in 0..=16 {
                    let f = k as f64 / 16.0;
                    let w = pair[0].0 + (pair[1].0 - pair[0].0) * f;
                    for (p, q) in pair[0].1.iter().zip(&pair[1].1) {
                        let out = (p.0 + (q.0 - p.0) * f).hypot(p.1 + (q.1 - p.1) * f);
                        for (r, a, b) in bars {
                            best = best.min((out - r).max(0.0).hypot((a - w).max(w - b).max(0.0)));
                        }
                    }
                }
            }
            assert!(best >= 4.0 - 1e-6, "clearance {best} at {count} slabs");
        }
    }

    #[test]
    fn a_box_gives_smooth_sections_from_bottom_to_top_at_equal_angles() {
        let mesh = cuboid([0.0, 0.0, 0.0], [20.0, 10.0, 6.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 10.0, 6.0] };
        let layers = loft_layers(&mesh, &bounds, 3.0, 6);
        let tracks = smooth_tracks(&layers, &bounds, 32, 0.5).unwrap();
        assert_eq!(tracks.len(), 1);
        let (s, sec) = (&layers.slabs, &tracks[0]);
        assert_eq!(sec.len(), s.len() + 1);
        assert!((sec[0].0 - s[0].w0).abs() < 1e-12 && (sec[sec.len() - 1].0 - s[5].w1).abs() < 1e-12);
        for (_, loop_) in sec {
            assert!(loop_.len() >= 32, "smooth ring has {} points", loop_.len());
            // Counter-clockwise around the middle, every point outside the part's footprint.
            assert!(signed_area(loop_) > 0.0);
            let c = (bounds.mid(0), bounds.mid(1));
            for &(x, y) in loop_ {
                assert!((x - c.0).hypot(y - c.1) > 2.5);
            }
        }
    }

    #[test]
    fn a_c_shaped_loop_gets_sections_by_perimeter() {
        // A C-shaped loop: rays from the middle and round its centroid meet it more than once, so
        // it is sampled at equal arc length instead (finer than 24 points to meet the chord check).
        let loop_ = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 2.0), (2.0, 2.0), (2.0, 8.0), (10.0, 8.0), (10.0, 10.0), (0.0, 10.0)];
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [10.0, 10.0, 9.0] };
        let poly = oriented(&loop_);
        assert!(resample_star(&poly, (5.0, 5.0), 24).is_none());
        let centroid = area_centroid(&poly).expect("centroid");
        assert!(resample_star(&poly, centroid, 24).is_none(), "centroid rays meet the C twice");
        let s: Vec<Slab> = (0..5).map(|k| Slab { w0: k as f64, w1: k as f64 + 1.0, loops: vec![loop_.clone()] }).collect();
        let sec = rings_of(&s, &bounds, 24).expect("perimeter sampling gives sections");
        assert_eq!(sec.len(), s.len());
        for ring in &sec {
            assert!((24..=96).contains(&ring.len()), "perimeter ring of {} points", ring.len());
            assert!(signed_area(ring) > 0.0);
            assert!(ring.iter().any(|&p| p.0.hypot(p.1) < 1e-9), "the lowest-left corner is sampled");
        }
    }

    #[test]
    fn a_concave_loop_off_the_bounds_middle_samples_round_its_own_centroid() {
        // A sweep-corner-like wedge at the top-right of its bounds, its hypotenuse bowed toward the
        // corner: the bounds' middle lies outside it, but the loop is star-shaped round its centroid.
        let loop_ = vec![(-5.0, 10.0), (10.0, 10.0), (10.0, -5.0), (7.0, 0.0), (4.0, 4.0), (0.0, 7.0)];
        let bounds = Bounds { min: [-5.0, -5.0, 0.0], max: [10.0, 10.0, 4.0] };
        let mid = (bounds.mid(0), bounds.mid(1));
        assert!(resample_star(&oriented(&loop_), mid, 16).is_none());
        let s: Vec<Slab> = (0..4).map(|k| Slab { w0: k as f64, w1: k as f64 + 1.0, loops: vec![loop_.clone()] }).collect();
        let sec = rings_of(&s, &bounds, 24).expect("centroid fallback gives sections");
        assert_eq!(sec.len(), s.len());
        for ring in &sec {
            assert!((24..=96).contains(&ring.len()));
            assert!(signed_area(ring) > 0.0);
        }
    }

    #[test]
    fn a_concave_loop_star_shaped_round_the_middle_still_samples_round_its_centroid() {
        // An L shape (square minus its top-right 3 x 3 corner): star-shaped round the bounds'
        // middle (5, 5) and 4.7% under its hull, so it counts as concave and is enforced round its
        // area centroid (423.5 / 91 = 4.6538).
        let loop_ = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 7.0), (7.0, 7.0), (7.0, 10.0), (0.0, 10.0)];
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [10.0, 10.0, 4.0] };
        let mid = (bounds.mid(0), bounds.mid(1));
        assert!(resample_star(&oriented(&loop_), mid, 16).is_some());
        assert!(is_concave(&oriented(&loop_)));
        let s: Vec<Slab> = (0..4).map(|k| Slab { w0: k as f64, w1: k as f64 + 1.0, loops: vec![loop_.clone()] }).collect();
        let sec = rings_of(&s, &bounds, 24).expect("concave sections");
        let ring = &sec[2];
        // The +u sample sits on x = 10 at the centroid's y (4.6538), not at the middle's y (5).
        assert!(ring.iter().any(|&p| (p.0 - 10.0).abs() < 1e-6 && (p.1 - 423.5 / 91.0).abs() < 1e-6), "no centroid +u sample in {ring:?}");
        // Every sampled point lies on the raw loop's boundary (rays from the centroid), and the
        // ring stays counter-clockwise.
        for &p in ring {
            assert!(distance_to_polygon(p, &oriented(&loop_)) < 1e-6, "sample {p:?} is off the raw loop");
        }
    }

    #[test]
    fn the_concavity_threshold_is_three_percent_under_the_hull_and_ignores_grid_steps() {
        // 10 x 10 square with a 1-deep notch along the top: 2.9% of the hull is a convex staircase
        // step and stays on the shared-middle sampling; 3.1% is concave.
        let notch = |width: f64| vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (5.0 + width / 2.0, 10.0), (5.0 + width / 2.0, 9.0), (5.0 - width / 2.0, 9.0), (5.0 - width / 2.0, 10.0), (0.0, 10.0)];
        assert!(!is_concave(&notch(2.9)));
        assert!(is_concave(&notch(3.1)));
        // A square clipped by a single corner (2% under its hull) is a convex pentagon; a staircase
        // along its side (under 1% under its hull) is still convex enough for the shared middle.
        assert!(!is_concave(&[(0.0, 0.0), (10.0, 0.0), (10.0, 9.0), (9.0, 10.0), (0.0, 10.0)]));
        let mut stair = vec![(0.0, 0.0), (10.0, 0.0)];
        for k in 0..10 {
            let y = (k + 1) as f64;
            stair.push((10.0 - if k % 2 == 0 { 0.1 } else { 0.0 }, y));
        }
        stair.push((0.0, 10.0));
        assert!(!is_concave(&stair), "small staircase steps stay under 3% of the hull");
    }

    #[test]
    fn a_slender_box_keeps_its_layer_through_smooth_and_prism() {
        // A 300 x 6 x 10 bar: the layer padding keeps the end corners wide enough for equal rays
        // and the chord check accepts them only because the chords stay outside the layer; every
        // chord of the smooth sections must keep at least r from the part.
        let mesh = cuboid([0.0, 0.0, 0.0], [300.0, 6.0, 10.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [300.0, 6.0, 10.0] };
        let r = 4.0;
        let layers = loft_layers(&mesh, &bounds, r, 8);
        for slab in &layers.slabs {
            assert!(slab_clearance(slab, &bounds) >= r - 1e-6);
        }
        let cell = cell(&bounds, r);
        assert!(resolution_ok(&bounds, r), "305 mm bar uses cell {cell}");
        let tracks = smooth_tracks(&layers, &bounds, 96, cell).expect("the padded bar smooths safely");
        let min2 = [bounds.min[0], bounds.min[1]];
        let max2 = [bounds.max[0], bounds.max[1]];
        for (w, ring) in &tracks[0] {
            let dz = (bounds.min[2] - w).max(0.0).max(w - bounds.max[2]);
            let n = ring.len();
            let mut best = f64::INFINITY;
            for k in 0..n {
                let (a, b) = (ring[k], ring[(k + 1) % n]);
                for j in 0..=8 {
                    let t = j as f64 / 8.0;
                    let p = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                    best = best.min(dist2_to_rect(p, min2, max2).hypot(dz));
                }
            }
            assert!(best >= r - 1e-6, "smooth section clearance {best} at w {w}");
        }
        // The prism outline keeps the layer clear all round the bar too.
        let p = prism(&mesh, &bounds, r);
        let d = boundary_distance(&p[0], [0.0, 0.0], [300.0, 6.0]);
        assert!(d >= r - 1e-6, "prism clearance {d} < {r}");
    }

    #[test]
    fn a_left_tab_is_aligned_so_sections_never_twist() {
        // A C-shaped loop whose left side gains a tab from slab 3 on: the perimeter start jumps to
        // the new lowest-left vertex. Alignment rotates the rings back; the paired jump stays small
        // (or the sampling is refused, which falls back to steps).
        let base = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 2.0), (2.0, 2.0), (2.0, 8.0), (10.0, 8.0), (10.0, 10.0), (0.0, 10.0)];
        let tabbed = vec![(-5.0, 4.0), (0.0, 4.0), (0.0, 0.0), (10.0, 0.0), (10.0, 2.0), (2.0, 2.0), (2.0, 8.0), (10.0, 8.0), (10.0, 10.0), (0.0, 10.0), (0.0, 6.0), (-5.0, 6.0)];
        let bounds = Bounds { min: [-5.0, 0.0, 0.0], max: [10.0, 10.0, 6.0] };
        let s: Vec<Slab> = (0..6)
            .map(|k| Slab { w0: k as f64, w1: k as f64 + 1.0, loops: vec![if k < 3 { base.clone() } else { tabbed.clone() }] })
            .collect();
        let out = rings_of(&s, &bounds, 48);
        if let Some(sec) = out {
            assert_eq!(sec.len(), s.len());
            for ring in &sec {
                assert!(signed_area(ring) > 0.0);
            }
            for k in 1..sec.len() {
                let m = sec[k].len();
                let mut far = 0.0f64;
                for j in 0..m {
                    let (a, b) = (sec[k - 1][j], sec[k][j]);
                    far = far.max((a.0 - b.0).hypot(a.1 - b.1));
                }
                assert!(far <= 20.0 * 0.5 + 1e-9, "paired jump {far} > 20 cells");
            }
        }
    }

    #[test]
    fn ring_cut_checks_vertices_that_the_chords_miss() {
        let raw = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        // A small inward spike between two margin samples: the chord samples all stay outside the
        // raw loop, but the spike vertex itself is 0.01 inside it.
        let ring = vec![
            (-1.0, -1.0),
            (11.0, -1.0),
            (11.0, 11.0),
            (-1.0, 11.0),
            (-1.0, 5.1),
            (0.01, 5.0),
            (-1.0, 4.9),
        ];
        assert_eq!(chord_cut(&ring, &raw), 0.0);
        assert!((ring_cut(&ring, &raw) - 0.01).abs() < 1e-9);
        assert_eq!(ring_cut(&raw, &raw), 0.0, "the raw loop itself cuts nothing");
        assert!(!point_in_polygon((0.0, 0.0), &[]));
    }

    #[test]
    fn smooth_ring_averages_each_point_with_its_neighbours() {
        let ring = [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)];
        let once = smooth_ring(&ring, 1);
        // (2, 2) becomes (2, 0)/4 + 2*(2, 2)/4 + (0, 2)/4 = (1.5, 1.5).
        assert!((once[2].0 - 1.5).abs() < 1e-12 && (once[2].1 - 1.5).abs() < 1e-12);
        assert_eq!(smooth_ring(&ring[..2], 2), ring[..2].to_vec());
    }

    #[test]
    fn the_prism_grid_is_never_coarser_than_the_slab_grid() {
        for r in [3.0, 4.0, 5.0, 10.0] {
            for size in [20.0, 300.0, 780.0, 1500.0, 3000.0] {
                let b = Bounds { min: [0.0, 0.0, 0.0], max: [size, size, 10.0] };
                let pc = prism_cell(&b, r);
                let c = cell(&b, r);
                assert!(pc <= c * (1.0 + 1e-12), "prism cell {pc} > slab cell {c} at {size} mm, r {r}");
            }
        }
    }

    #[test]
    fn a_large_part_is_refused_when_the_grid_would_be_too_coarse() {
        let ok = Bounds { min: [0.0, 0.0, 0.0], max: [305.0, 305.0, 10.0] };
        assert!(resolution_ok(&ok, 4.0));
        let c = cell(&ok, 4.0);
        assert!(c <= 4.0 / 3.0 + 1e-9, "cell {c} should cap at r/3 for a big part");
        let huge = Bounds { min: [0.0, 0.0, 0.0], max: [3000.0, 3000.0, 10.0] };
        assert!(!resolution_ok(&huge, 4.0), "a 3 m part cannot hold a 4 mm layer on the outline grid");
    }

    #[test]
    fn a_large_square_keeps_the_layer_clear_all_round() {
        // The review's 305 mm square, r = 4: the old size/100 cell (3.05 mm) let the corners come
        // 2.2 mm from the part; the capped grid and square-distance reach keep at least r.
        let mesh = cuboid([0.0, 0.0, 0.0], [305.0, 305.0, 10.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [305.0, 305.0, 10.0] };
        let r = 4.0;
        let p = prism(&mesh, &bounds, r);
        assert_eq!(p.len(), 1);
        let d = boundary_distance(&p[0], [0.0, 0.0], [305.0, 305.0]);
        assert!(d >= r - 1e-6, "prism boundary clearance {d} < {r}");
    }

    #[test]
    fn a_tab_on_the_left_starts_at_its_lowest_left_vertex() {
        // The perimeter sampling starts every loop at its lowest-x, then lowest-y vertex: a later
        // tab further left moves the start, which is the known trade-off (see issue #39).
        let tabbed = vec![
            (-5.0, 4.0),
            (0.0, 4.0),
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
            (0.0, 6.0),
            (-5.0, 6.0),
        ];
        let slabs = vec![Slab { w0: 0.0, w1: 1.0, loops: vec![tabbed.clone()] }];
        let rings = resample_perimeters(&slabs.iter().map(|s| oriented(&s.loops[0])).collect::<Vec<_>>(), 16).expect("perimeter ring");
        assert!((rings[0][0].0 + 5.0).abs() < 1e-9 && (rings[0][0].1 - 4.0).abs() < 1e-9);
    }

    #[test]
    fn the_stepped_layer_uses_a_finer_prism_grid_and_less_padding_than_the_loft_layer() {
        let mesh = cuboid([0.0, 0.0, 0.0], [20.0, 20.0, 10.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 20.0, 10.0] };
        let r = 4.0;
        let loft = slabs(&mesh, &bounds, r, 6);
        let stepped = layer_slabs(&mesh, &bounds, r, 6);
        for slab in loft.iter().chain(&stepped) {
            let d = slab_clearance(slab, &bounds);
            assert!(d >= r - 1e-6, "slab clearance {d} < {r}");
        }
        // The stepped layout has the smaller padding: its mid-slab area is smaller, while both
        // stay outside the layer.
        let mid = 2;
        assert_eq!(loft[mid].loops.len(), 1);
        assert_eq!(stepped[mid].loops.len(), 1);
        let a_loft = polygon_area(&loft[mid].loops[0]);
        let a_step = polygon_area(&stepped[mid].loops[0]);
        assert!(a_step < a_loft, "stepped area {a_step} should be smaller than loft area {a_loft}");
        // The prism's own grid is finer (r/16 here, at least 0.25 mm) and its outline clears r.
        let pc = prism_cell(&bounds, r);
        assert!(pc < cell(&bounds, r), "prism cell {pc} should be finer than {}", cell(&bounds, r));
        let p = prism(&mesh, &bounds, r);
        assert_eq!(p.len(), 1);
        let d = boundary_distance(&p[0], [0.0, 0.0], [20.0, 20.0]);
        assert!(d >= r - 1e-6, "prism clearance {d} < {r}");
    }

    #[test]
    fn a_box_gives_one_prism_outline_grown_by_the_layer_within_a_cell() {
        let mesh = cuboid([0.0, 0.0, 0.0], [20.0, 10.0, 6.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 10.0, 6.0] };
        let r = 3.0;
        let p = prism(&mesh, &bounds, r);
        assert_eq!(p.len(), 1);
        let a = polygon_area(&p[0]);
        assert!(signed_area(&p[0]) > 0.0);
        // The box's footprint grown by at least r all round, square from the grid.
        let e = extent(&bounds, r);
        assert!(a >= 26.0 * 16.0 && a < (20.0 + 2.0 * e) * (10.0 + 2.0 * e), "area {a}");
        let (lo, hi) = p[0].iter().fold((f64::INFINITY, f64::NEG_INFINITY), |acc, q| (acc.0.min(q.0), acc.1.max(q.0)));
        assert!(lo <= -r + 1e-9 && hi >= 20.0 + r - 1e-9, "u from {lo} to {hi}");
        let (vlo, vhi) = p[0].iter().fold((f64::INFINITY, f64::NEG_INFINITY), |acc, q| (acc.0.min(q.1), acc.1.max(q.1)));
        assert!(vlo <= -r + 1e-9 && vhi >= 10.0 + r - 1e-9, "v from {vlo} to {vhi}");
        // The grown outline never comes closer to the part than the layer thickness.
        let e = extent(&bounds, r);
        assert!(lo >= -e - 1e-9 && hi <= 20.0 + e + 1e-9 && vlo >= -e - 1e-9 && vhi <= 10.0 + e + 1e-9);
        let d = boundary_distance(&p[0], [0.0, 0.0], [20.0, 10.0]);
        assert!(d >= r - 1e-6, "prism clearance {d} < {r}");
    }

    #[test]
    fn a_prism_fills_a_hole_and_keeps_two_parts_apart() {
        // A frame round a 4 x 4 hole: one outline, the hole filled.
        let frame = Mesh::merged(&[
            cuboid([0.0, 0.0, 0.0], [12.0, 4.0, 4.0]),
            cuboid([0.0, 8.0, 0.0], [12.0, 12.0, 4.0]),
            cuboid([0.0, 4.0, 0.0], [4.0, 8.0, 4.0]),
            cuboid([8.0, 4.0, 0.0], [12.0, 8.0, 4.0]),
        ]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [12.0, 12.0, 4.0] };
        let p = prism(&frame, &bounds, 3.0);
        assert_eq!(p.len(), 1);
        // Two parts further apart than twice the reach keep two prism outlines.
        let apart = Mesh::merged(&[cuboid([0.0, 0.0, 0.0], [5.0, 5.0, 5.0]), cuboid([40.0, 0.0, 0.0], [45.0, 5.0, 5.0])]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [45.0, 5.0, 5.0] };
        let p = prism(&apart, &bounds, 3.0);
        assert_eq!(p.len(), 2);
    }
}
