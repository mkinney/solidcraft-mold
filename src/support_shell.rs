//! The support shell: a rigid cradle that holds a cured silicone mold on its own, after the
//! mother mold comes off.
//!
//! The shell is built around the silicone body (and any attached inserts picked with it) in the
//! pour-side frame: `u`, `v` across and `w` toward the pour side. The floor is opposite the pour
//! side, the walls stop open at the pour side, and the pocket follows the silicone's real outer
//! shape (interior holes filled) with a clearance.
//!
//! `fit: auto` tries the steps in order: a one-piece tight pocket when the silicone drops straight
//! into it; a one-piece silhouette cradle (straight walls from the largest outline) when that
//! would lock; and a two-piece split shell when the silhouette would be too loose. The split
//! plane is the most balanced flat plane square to X, Y or Z that lets both halves slide off,
//! each part of the pocket clear of all the silicone it passes on the way (off-centre when that
//! is what lets a tapered or rounded shape release). That is checked on the pocket's own holes
//! (`Pocket::planes`).
//!
//! The pocket grows on a fine clearance-tied grid and all grids mark cells that mesh edges pass
//! through, so thin fins are kept and the side gap stays close to the asked clearance (the reply
//! reports the grid and a conservative gap bound, noting a coarse one). A silhouette cradle
//! checks that its bottom contact patch is broad and centred under the centre of mass, noting when
//! the straight walls cannot hold a rounded or narrow base level. Every shell piece is built as
//! one body over a floor (never by an offset cut that could leave a loose plug) and is checked
//! with `inspect.measure` to have exactly one closed shell.
//!
//! All geometry is worked out from the combined mesh and the options before the first edit, so an
//! over-budget or impossible request is refused without changing the design.

use crate::casting::{flag, num};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::Mesh;
use crate::outline;
use crate::plan::{self, Bounds, Frame};
use crate::ports::Direction;
use crate::silicone_mold::OutlineDensity;
use serde_json::{Value, json};
use std::collections::VecDeque;

const CHECK_SLICES: usize = 24;
const SHELL_COLOUR: &str = "#6fa8dc";
const SHELL_A_COLOUR: &str = "#5b8def";
const SHELL_B_COLOUR: &str = "#e8a33d";
const PART_MM3_PER_ML: f64 = 1000.0;
const PLA_G_CM3: f64 = 1.24;
/// A tight pocket must rise at least this share of the assembly's height to be useful.
const MIN_TIGHT_FRACTION: f64 = 0.25;
/// For `fit: auto`: a silhouette cradle is "too loose" when some slice fills less than this
/// share of the silhouette outline; then the split shell is tried instead. Ninety percent keeps
/// one-piece silhouettes only when they nearly match the form (for example a prism with a small
/// cap rounding); more than a tenth of a slice left empty asks for a form-fit split.
const LOOSE_SHARE: f64 = 0.90;
const NOTCH_DIAMETER: f64 = 8.0;
/// Rows along the rim in which a place for the notches is sought, and steps to each side of one.
const NOTCH_ROWS: usize = 400;
const NOTCH_STEPS: usize = 8;
/// Places along the rim that are compared for them, at most.
const NOTCH_PLACES: usize = 60;
const RIB_THICKNESS: f64 = 2.5;
const RIB_SPACING: f64 = 35.0;
const HEAVY_VOLUME_MM3: f64 = 150_000.0;
const HEAVY_SPAN_MM: f64 = 120.0;
/// A silhouette cradle holds a shape level only if its bottom has a broad, centred contact
/// patch at least this share of the silhouette footprint (and the centre of mass sits over it).
const SEAT_SHARE: f64 = 0.15;
/// How close to the base counts as touching the cradle floor, mm.
const SEAT_TOL_MM: f64 = 0.5;
/// Above this extra side gap over the asked clearance, the reply notes the grid coarseness.
const GAP_NOTE_EXTRA_MM: f64 = 0.75;
/// Grid cell ceiling for the support shell's fine inner growth (thinner grid than the silicone
/// layer's 160,000 cells so the clearance stays close to the asked value on large bodies).
const SUPPORT_GRID_CELLS: f64 = 360_000.0;

/// How the pocket is fitted to the silicone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// Tight when it drops in; silhouette when that locks; split when silhouette is too loose.
    Auto,
    /// One-piece form-fit pocket; refuses a locked shape.
    Form,
    /// One-piece straight-walled cradle from the largest outline.
    Silhouette,
    /// Two-piece form-fit shell split along a pull axis.
    Split,
}

/// External stiffening ribs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ribs {
    Auto,
    On,
    Off,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub body: Vec<String>,
    pub inserts: Vec<String>,
    pub pour_from: Direction,
    pub fit: Fit,
    pub outline_density: OutlineDensity,
    pub clearance: f64,
    pub shell_wall: f64,
    pub base_thickness: f64,
    pub foot_margin: f64,
    pub notch: bool,
    pub ribs: Ribs,
    pub split_pull: Option<usize>,
    pub keys: bool,
    pub key_diameter: f64,
    pub key_clearance: f64,
    pub bolts: bool,
    pub bolt_diameter: f64,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let fit = match p.get("fit").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => Fit::Auto,
            "form" => Fit::Form,
            "silhouette" => Fit::Silhouette,
            "split" => Fit::Split,
            other => return Err(invalid("fit", format!("`{other}` is not auto, form, silhouette or split"))),
        };
        let outline_density = match p.get("outline_density").and_then(Value::as_str).unwrap_or("standard") {
            "standard" => OutlineDensity::Standard,
            "high" => OutlineDensity::High,
            other => return Err(invalid("outline_density", format!("`{other}` is not standard or high"))),
        };
        let pour_from = match p.get("pour_from").and_then(Value::as_str) {
            None => Direction::TOP,
            Some(s) => Direction::parse(s).ok_or_else(|| invalid("pour_from", format!("`{s}` is not one of -X, +X, -Y, +Y, -Z, +Z")))?,
        };
        let clearance = num(p, "clearance", 0.3);
        if !(clearance.is_finite() && (0.1..=1.0).contains(&clearance)) {
            return Err(invalid("clearance", "must be between 0.1 and 1 mm"));
        }
        let shell_wall = num(p, "shell_wall", 3.0);
        if !(shell_wall.is_finite() && (2.0..=6.0).contains(&shell_wall)) {
            return Err(invalid("shell_wall", "must be between 2 and 6 mm"));
        }
        let base_thickness = num(p, "base_thickness", 3.0);
        if !(base_thickness.is_finite() && (2.0..=6.0).contains(&base_thickness)) {
            return Err(invalid("base_thickness", "must be between 2 and 6 mm"));
        }
        let foot_margin = num(p, "foot_margin", 4.0);
        if !(foot_margin.is_finite() && (0.0..=20.0).contains(&foot_margin)) {
            return Err(invalid("foot_margin", "must be between 0 and 20 mm"));
        }
        let ribs = match p.get("ribs").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => Ribs::Auto,
            "on" => Ribs::On,
            "off" => Ribs::Off,
            other => return Err(invalid("ribs", format!("`{other}` is not auto, on or off"))),
        };
        let split_pull = match p.get("split_pull").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => None,
            "X" => Some(0),
            "Y" => Some(1),
            "Z" => Some(2),
            other => return Err(invalid("split_pull", format!("`{other}` is not auto, X, Y or Z"))),
        };
        let key_diameter = num(p, "key_diameter", 5.0);
        if !(key_diameter.is_finite() && (2.0..=10.0).contains(&key_diameter)) {
            return Err(invalid("key_diameter", "must be between 2 and 10 mm"));
        }
        let key_clearance = num(p, "key_clearance", 0.2);
        if !(key_clearance.is_finite() && (0.05..=1.0).contains(&key_clearance)) {
            return Err(invalid("key_clearance", "must be between 0.05 and 1 mm"));
        }
        let bolt_diameter = num(p, "bolt_diameter", 4.5);
        if !(bolt_diameter.is_finite() && (2.0..=10.0).contains(&bolt_diameter)) {
            return Err(invalid("bolt_diameter", "must be between 2 and 10 mm"));
        }
        let body = host::picked_bodies(p, "body")?;
        if body.len() > 1 {
            return Err(invalid("body", "pick one finished silicone body"));
        }
        let inserts = host::picked_bodies(p, "inserts")?;
        if inserts.len() > 8 {
            return Err(invalid("inserts", "at most 8 attached inserts"));
        }
        if inserts.iter().any(|n| body.contains(n)) {
            return Err(invalid("inserts", "pick only the attached inserts, not the silicone body itself"));
        }
        let mut seen = Vec::new();
        for n in &inserts {
            if seen.contains(n) {
                return Err(invalid("inserts", format!("`{n}` is picked more than once")));
            }
            seen.push(n.clone());
        }
        Ok(Options {
            body,
            inserts,
            pour_from,
            fit,
            outline_density,
            clearance,
            shell_wall,
            base_thickness,
            foot_margin,
            notch: flag(p, "finger_notches", true),
            ribs,
            split_pull,
            keys: flag(p, "keys", true),
            key_diameter,
            key_clearance,
            bolts: flag(p, "bolt_ears", true),
            bolt_diameter,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Small grid-shape model: filled horizontal slices of the assembly, the silhouette outline and
// the checks that decide the fit.

#[derive(Clone, Debug)]
struct ShapeGrid {
    bounds: Bounds,
    dw: f64,
    counts: Vec<usize>,
    sil_count: usize,
    rmax: f64,
    bottom_count: usize,
    /// The convex hull of the bottom contact patch, counter-clockwise.
    seat: Vec<(f64, f64)>,
}

fn fill_holes(raw: &[bool], nx: usize, ny: usize) -> Vec<bool> {
    let mut filled = raw.to_vec();
    let mut outside = vec![false; nx * ny];
    let mut queue = VecDeque::new();
    let push = |i: usize, j: usize, outside: &mut Vec<bool>, queue: &mut VecDeque<(usize, usize)>| {
        let k = i * ny + j;
        if !raw[k] && !outside[k] {
            outside[k] = true;
            queue.push_back((i, j));
        }
    };
    for i in 0..nx {
        push(i, 0, &mut outside, &mut queue);
        push(i, ny - 1, &mut outside, &mut queue);
    }
    for j in 0..ny {
        push(0, j, &mut outside, &mut queue);
        push(nx - 1, j, &mut outside, &mut queue);
    }
    while let Some((i, j)) = queue.pop_front() {
        let go = |a: usize, b: usize, outside: &mut Vec<bool>, queue: &mut VecDeque<(usize, usize)>| {
            let k = a * ny + b;
            if !raw[k] && !outside[k] {
                outside[k] = true;
                queue.push_back((a, b));
            }
        };
        if i > 0 {
            go(i - 1, j, &mut outside, &mut queue);
        }
        if i + 1 < nx {
            go(i + 1, j, &mut outside, &mut queue);
        }
        if j > 0 {
            go(i, j - 1, &mut outside, &mut queue);
        }
        if j + 1 < ny {
            go(i, j + 1, &mut outside, &mut queue);
        }
    }
    for k in 0..nx * ny {
        if !raw[k] && !outside[k] {
            filled[k] = true;
        }
    }
    filled
}

impl ShapeGrid {
    fn build(local: &Mesh, bounds: Bounds, nw: usize) -> ShapeGrid {
        let span = bounds.size(0).max(bounds.size(1)).max(1.0);
        // About 160 cells across the largest horizontal span, never under 0.22 mm: large bodies
        // stay cheap to check while small ones keep good contact and looseness resolution.
        let cell = (span / 160.0).max(0.22);
        let nx = ((bounds.size(0).max(cell)) / cell).ceil() as usize;
        let ny = ((bounds.size(1).max(cell)) / cell).ceil() as usize;
        let (u0, v0) = (bounds.min[0], bounds.min[1]);
        // Mark every cell a mesh edge passes through as well as centre columns, so thin fins are
        // kept in the fit decisions (as in the outline layer).
        let runs = outline::material_runs(local, u0, v0, cell, nx, ny);
        let nw = nw.max(2);
        let w0 = bounds.min[2];
        let dw = ((bounds.max[2] - bounds.min[2]).max(1e-6)) / nw as f64;
        let mut occ = vec![false; nw * nx * ny];
        let mut sil = vec![false; nx * ny];
        let mut counts = vec![0usize; nw];
        for k in 0..nw {
            let lo = w0 + k as f64 * dw;
            let hi = lo + dw;
            let mut raw = vec![false; nx * ny];
            for (c, r) in runs.iter().enumerate() {
                if r.iter().any(|&(a, b)| a <= hi && b >= lo) {
                    raw[c] = true;
                }
            }
            let filled = fill_holes(&raw, nx, ny);
            let base = k * nx * ny;
            for c in 0..nx * ny {
                if filled[c] {
                    occ[base + c] = true;
                    sil[c] = true;
                    counts[k] += 1;
                }
            }
        }
        let sil_count = sil.iter().filter(|&&x| x).count();
        let mut rmax = f64::INFINITY;
        for c in 0..nx * ny {
            let mut k = 0;
            while k < nw && !occ[k * nx * ny + c] {
                k += 1;
            }
            if k == nw {
                continue;
            }
            let mut e = k;
            while e + 1 < nw && occ[(e + 1) * nx * ny + c] {
                e += 1;
            }
            rmax = rmax.min(w0 + (e + 1) as f64 * dw);
        }
        if !rmax.is_finite() {
            rmax = w0;
        }
        // Bottom contact cells: columns with material within SEAT_TOL_MM of the assembly's base.
        let mut bottom_count = 0usize;
        for run in &runs {
            bottom_count += usize::from(run.iter().any(|&(lo, _)| lo <= bounds.min[2] + SEAT_TOL_MM));
        }
        // The patch's hull comes from the mesh itself, as the grid's cells are up to several mm.
        let top = bounds.min[2] + SEAT_TOL_MM;
        let mut touching: Vec<(f64, f64)> = Vec::new();
        for t in &local.triangles {
            for k in 0..3 {
                let (p, q) = (local.points[t[k]], local.points[t[(k + 1) % 3]]);
                if p[2] <= top {
                    touching.push((p[0], p[1]));
                }
                if (p[2] <= top) != (q[2] <= top) {
                    let f = (top - p[2]) / (q[2] - p[2]);
                    touching.push((p[0] + f * (q[0] - p[0]), p[1] + f * (q[1] - p[1])));
                }
            }
        }
        let seat = outline::convex_hull(&touching);
        ShapeGrid { bounds, dw, counts, sil_count, rmax, bottom_count, seat }
    }

    fn seat_share(&self) -> f64 {
        if self.sil_count == 0 {
            1.0
        } else {
            self.bottom_count as f64 / self.sil_count as f64
        }
    }

    /// Whether the bottom contact patch is broad enough and lies under the centre of mass, so a
    /// straight-walled silhouette cradle holds the assembly level on its floor.
    fn seat_stable(&self, com: [f64; 2]) -> bool {
        if self.bottom_count == 0 || self.seat_share() < SEAT_SHARE {
            return false;
        }
        // Inside, or on, every side of the hull: between separate feet the assembly stands too.
        (0..self.seat.len()).all(|k| {
            let (a, b) = (self.seat[k], self.seat[(k + 1) % self.seat.len()]);
            (b.0 - a.0) * (com[1] - a.1) - (b.1 - a.1) * (com[0] - a.0) >= -1e-9
        })
    }

    /// Highest rim a one-piece tight pocket can rise to (None when the tight pocket would be too
    /// shallow to hold the assembly).
    fn tight_rim(&self) -> Option<f64> {
        let rim = self.rmax - 0.5 * self.dw;
        self.deep_enough(rim).then_some(rim)
    }

    fn deep_enough(&self, rim: f64) -> bool {
        let depth = rim - self.bounds.min[2];
        depth >= (self.bounds.size(2) * MIN_TIGHT_FRACTION).max(1.0) && depth > self.dw
    }

    /// The one-piece tight pocket the silicone lifts out of, and its rim. `tight_rim` is only as
    /// exact as the height slices, so the rim can end up above a step in the silicone, and the
    /// ring there would close over the step: the rim then comes down to below that ring.
    fn tight_pocket(&self, pocket_to: impl Fn(f64) -> Pocket) -> Option<(f64, Pocket)> {
        let mut rim = self.tight_rim()?;
        loop {
            let pocket = pocket_to(rim);
            let Some(ring) = pocket.first_ring_over_the_silicone() else { return Some((rim, pocket)) };
            rim = pocket.bands[ring].0;
            if !self.deep_enough(rim) {
                return None;
            }
        }
    }

    /// Smallest share of the silhouette outline that any horizontal slice fills.
    fn min_fill_share(&self) -> f64 {
        if self.sil_count == 0 {
            return 1.0;
        }
        let least = self.counts.iter().copied().min().unwrap_or(0);
        least as f64 / self.sil_count as f64
    }

}

fn bounds_in_direction(world: Bounds, dir: Direction) -> Bounds {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for k in 0..8 {
        let p = [0, 1, 2].map(|i| if k >> i & 1 == 0 { world.min[i] } else { world.max[i] });
        let q = dir.local(p);
        for i in 0..3 {
            lo[i] = lo[i].min(q[i]);
            hi[i] = hi[i].max(q[i]);
        }
    }
    Bounds { min: lo, max: hi }
}

/// How far each ring slab but the last reaches up into the next one, so the rings join.
const RING_OVERLAP_MM: f64 = 0.2;

/// Each ring slab's (bottom, top).
fn ring_bands(floor_top: f64, rim: f64, count: usize) -> Vec<(f64, f64)> {
    let count = count.max(2);
    let dz = (rim - floor_top) / count as f64;
    (0..count).map(|k| (floor_top + k as f64 * dz, floor_top + (k + 1) as f64 * dz)).collect()
}

/// The pocket as it is built: per ring slab, the hole its ring leaves on the pocket grid. The
/// split check runs on these holes, not on a model of its own, so what it accepts is what the
/// halves really do. Tests of a half sliding off use each hole filled and drawn in by one cell
/// (`open`), which covers what `outline::trace` may cut off a corner (`SIMPLIFY_CELLS`) and the
/// mesh's own tolerance; the growth reaches at least two cells past the material, so a slice
/// that is a cell wider than its neighbour by rounding alone still passes.
struct Pocket {
    grid: GrowGrid,
    bounds: Bounds,
    /// Each slab's (bottom, top).
    bands: Vec<(f64, f64)>,
    holes: Vec<Vec<bool>>,
}

impl Pocket {
    fn build(mesh: &Mesh, bounds: Bounds, clearance: f64, count: usize, floor_top: f64, rim: f64) -> Pocket {
        let grid = GrowGrid::build(mesh, bounds, clearance, inner_cell(&bounds, clearance));
        let bands = ring_bands(floor_top, rim, count);
        let holes = bands.iter().map(|&(a, b)| grid.grown(a, b)).collect();
        Pocket { grid, bounds, bands, holes }
    }

    /// A hole filled and drawn in by one cell: where the silicone may pass.
    fn open(&self, hole: &[bool]) -> Vec<bool> {
        let (nx, ny) = (self.grid.nx, self.grid.ny);
        let filled = fill_holes(hole, nx, ny);
        let mut open = vec![false; nx * ny];
        for i in 1..nx.saturating_sub(1) {
            for j in 1..ny.saturating_sub(1) {
                let c = i * ny + j;
                open[c] = filled[c] && filled[c - 1] && filled[c + 1] && filled[c - ny] && filled[c + ny];
            }
        }
        open
    }

    /// The silicone in each slab, over the height its ring really has.
    fn solid(&self) -> Vec<Vec<bool>> {
        self.bands.iter().map(|&(a, b)| self.grid.material(a, b + RING_OVERLAP_MM)).collect()
    }

    /// The first ring in `order` that the silicone of the slabs up to and with it can't pass.
    fn first_held(order: impl Iterator<Item = usize>, solid: &[Vec<bool>], open: &[Vec<bool>]) -> Option<usize> {
        let mut passed = vec![false; solid.first().map_or(0, Vec::len)];
        for k in order {
            passed.iter_mut().zip(&solid[k]).for_each(|(p, &s)| *p |= s);
            if passed.iter().zip(&open[k]).any(|(&p, &o)| p && !o) {
                return Some(k);
            }
        }
        None
    }

    /// The lowest ring that holds the silicone in a one-piece shell when it is lifted out.
    fn first_ring_over_the_silicone(&self) -> Option<usize> {
        let open: Vec<Vec<bool>> = self.holes.iter().map(|h| self.open(h)).collect();
        Self::first_held(0..self.bands.len(), &self.solid(), &open)
    }

    /// Between which coordinates along local axis 0 (u), 1 (v) and 2 (w) a flat split plane lets
    /// both halves slide off, or `None` where the silicone locks.
    ///
    /// Along w, the upper half's ring j passes all the silicone above ring j's bottom, so that
    /// silicone's outline must fit ring j's hole; the lower half's rings pass what is below their
    /// tops. Along u or v each ring only passes silicone at its own height, so in every grid row
    /// the cells from the silicone to the plane must all be open: that leaves one interval per
    /// row, and the plane must lie in all of them.
    fn planes(&self) -> [Option<(f64, f64)>; 3] {
        let (nx, ny) = (self.grid.nx, self.grid.ny);
        let n = self.bands.len();
        let solid = self.solid();
        // Straight walls give the same slab again and again: its interval is already counted.
        let same = |k: usize| k > 0 && self.holes[k] == self.holes[k - 1];
        let mut across = [(0usize, nx - 1), (0usize, ny - 1)];
        let mut open: Vec<Vec<bool>> = Vec::with_capacity(n);
        for k in 0..n {
            open.push(if same(k) { open[k - 1].clone() } else { self.open(&self.holes[k]) });
            if same(k) && solid[k] == solid[k - 1] {
                continue;
            }
            for (axis, span) in across.iter_mut().enumerate() {
                let (len, rows, step, stride) = if axis == 0 { (nx, ny, ny, 1) } else { (ny, nx, 1, ny) };
                for row in 0..rows {
                    let at = |i: usize| row * stride + i * step;
                    let Some(first) = (0..len).find(|&i| solid[k][at(i)]) else { continue };
                    let last = (first..len).rev().find(|&i| solid[k][at(i)]).unwrap_or(first);
                    // Open from the last silicone cell down to `lo`, and from the first up to `hi`.
                    let lo = (0..=last).rev().find(|&i| !open[k][at(i)]).map_or(0, |i| i + 1);
                    let hi = (first..len).find(|&i| !open[k][at(i)]).map_or(len, |i| i);
                    span.0 = span.0.max(lo);
                    span.1 = if hi == 0 { 0 } else { span.1.min(hi - 1) };
                }
            }
        }
        let cell = self.grid.cell;
        let coords = |axis: usize, origin: f64| {
            let (lo, hi) = across[axis];
            (lo <= hi).then(|| (origin + lo as f64 * cell, origin + (hi + 1) as f64 * cell))
        };
        // The plane must lie above every ring the upper half can't have, and below every ring the
        // lower half can't.
        let up_lo = Self::first_held((0..n).rev(), &solid, &open).map_or(f64::NEG_INFINITY, |k| self.bands[k].1 + RING_OVERLAP_MM);
        let up_hi = Self::first_held(0..n, &solid, &open).map_or(f64::INFINITY, |k| self.bands[k].0);
        [coords(0, self.grid.u0), coords(1, self.grid.v0), (up_lo <= up_hi).then_some((up_lo, up_hi))]
    }

    /// The most balanced flat split plane (local coordinate along the axis, and its distance from
    /// the middle as a fraction of the extent) between the coordinates `free`, in 8-92% of the axis.
    fn axis_plane(&self, local_axis: usize, free: (f64, f64)) -> Option<(f64, f64)> {
        let size = self.bounds.size(local_axis).max(1e-6);
        let from = self.bounds.min[local_axis];
        let (lo, hi) = (free.0.max(from + 0.08 * size), free.1.min(from + 0.92 * size));
        if lo > hi {
            return None;
        }
        let cell = (self.bounds.size(0).max(self.bounds.size(1)) / 240.0).clamp(0.22, 0.60);
        let mut n = (size / cell).ceil() as usize;
        let mut step = cell;
        if local_axis == 2 {
            n = n.clamp(24, 96);
            step = size / n as f64;
        }
        let middle = (lo + hi) / 2.0;
        (0..n)
            .map(|p| (from + (p as f64 + 0.5) * step, ((p as f64 + 0.5) / n as f64 - 0.5).abs()))
            .filter(|&(x, _)| x >= lo && x <= hi)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            // The room can be narrower than a step, with no step in it.
            .or(Some((middle, ((middle - from) / size - 0.5).abs())))
    }
}

#[derive(Clone, Copy, Debug)]
struct SplitChoice {
    local_axis: usize,
    world_axis: usize,
    plane: f64,
    balance: f64,
}

fn pad_dims(o: &Options) -> (f64, f64, f64) {
    let pad_half = (o.key_diameter / 2.0 + o.key_clearance + 1.5)
        .max(o.bolt_diameter / 2.0 + 1.5)
        .max(6.0);
    let pad_depth = (o.key_diameter + 2.0 * o.key_clearance + 3.0)
        .max(o.bolt_diameter + 3.0)
        .max(8.0);
    let pad_h = (o.key_diameter + 2.0 * o.key_clearance + 3.0)
        .max(o.bolt_diameter + 3.0)
        .max(9.0);
    (pad_half, pad_depth, pad_h)
}

/// Why no flat split plane square to an axis will do.
#[derive(Clone, Copy, Debug, PartialEq)]
enum NoSplit {
    /// The silicone locks at least one half, wherever the plane is.
    Locks,
    /// Planes free both halves, but only outside 8-92% of the axis.
    NearEnd,
    /// Planes free both halves, but the key and bolt pads do not fit. `thicker_base` helps if so.
    Pads { thicker_base: bool },
}

/// The shell height the enabled key and bolt pads take up in a split along a local axis: one row
/// round a plane across the height, else a row of keys below the rim and one of bolts at the base.
fn pads_height(o: &Options, local_axis: usize) -> f64 {
    let pad_h = pad_dims(o).2;
    match (local_axis, o.keys, o.bolts) {
        (_, false, false) => 0.0,
        (2, _, _) => pad_h + 0.4,
        (_, true, true) => 2.0 * pad_h + 2.0,
        // Keys keep 0.5 mm below the rim, bolts 0.2 mm.
        (_, true, false) => pad_h + 0.5,
        (_, false, true) => pad_h + 0.2,
    }
}

fn too_short(o: &Options, local_axis: usize, height: f64) -> PluginError {
    invalid(
        "fit",
        format!(
            "the shell is only {} mm tall, too short for the split's keys and bolt ears (need at least {} mm): thicken the base, turn Registration keys or Bolt ears off, or use fit: silhouette",
            plan::round(height),
            plan::round(pads_height(o, local_axis))
        ),
    )
}

/// The best split plane, or why each of the local axes has none.
fn choose_split(o: &Options, pocket: &Pocket, dir: Direction, bottom: f64, rim: f64) -> Result<Result<SplitChoice, [NoSplit; 3]>, PluginError> {
    let planes = pocket.planes();
    // A plane across the height has to leave room for the key and bolt pads on both sides.
    let half_pad = 0.5 * pad_dims(o).2;
    let has_pads = o.keys || o.bolts;
    let world_axis = |l: usize| if l == 2 { dir.axis } else if l == 0 { dir.u_axis() } else { dir.v_axis() };
    let split_along = |l: usize| -> Result<SplitChoice, NoSplit> {
        let free = planes[l].ok_or(NoSplit::Locks)?;
        let mut best = pocket.axis_plane(l, free).ok_or(NoSplit::NearEnd)?;
        if l == 2 && has_pads {
            let (low, high) = (bottom + 0.2 + half_pad, rim - 0.2 - half_pad);
            best = pocket.axis_plane(l, (free.0.max(low), free.1.min(high))).ok_or(NoSplit::Pads { thicker_base: free.0 <= high })?;
        } else if rim - bottom < pads_height(o, l) {
            return Err(NoSplit::Pads { thicker_base: true });
        }
        Ok(SplitChoice { local_axis: l, world_axis: world_axis(l), plane: best.0, balance: best.1 })
    };
    if let Some(ax) = o.split_pull {
        let local_axis = (0..3).find(|&l| world_axis(l) == ax).unwrap_or(1);
        let name = axis_name(ax);
        return match split_along(local_axis) {
            Ok(choice) => Ok(Ok(choice)),
            Err(NoSplit::Pads { .. }) if local_axis < 2 => Err(too_short(o, local_axis, rim - bottom)),
            Err(NoSplit::Pads { thicker_base }) => Err(invalid(
                "split_pull",
                format!(
                    "the split planes along {name} that let both halves pull apart are too close to an end for the key and bolt pads (they need {} mm on each side of the plane): try another split_pull{}, or turn Registration keys and Bolt ears off",
                    plan::round(half_pad),
                    if thicker_base { ", thicken the base" } else { "" }
                ),
            )),
            Err(NoSplit::NearEnd) => Err(invalid(
                "split_pull",
                format!("the split planes along {name} that let both halves pull apart are all within 8% of an end, which leaves one half next to nothing: try another split_pull, or set Fit to Silhouette"),
            )),
            Err(NoSplit::Locks) => Err(invalid(
                "split_pull",
                format!(
                    "the silicone locks along {name}: no flat split plane square to {name} lets both halves pull apart within the {} mm clearance (try another split_pull, or set Fit to Silhouette)",
                    plan::round(o.clearance)
                ),
            )),
        };
    }
    let mut best: Option<SplitChoice> = None;
    let mut why = [NoSplit::Locks; 3];
    for local_axis in 0..3 {
        match split_along(local_axis) {
            Ok(cand) if best.is_none_or(|b| cand.balance + 0.05 < b.balance) => best = Some(cand),
            Ok(_) => {}
            Err(reason) => why[local_axis] = reason,
        }
    }
    Ok(best.ok_or(why))
}

/// What stops a two-piece split, by world axis, when not all of them simply lock.
fn no_split_reasons(dir: Direction, why: [NoSplit; 3]) -> Option<String> {
    if why == [NoSplit::Locks; 3] {
        return None;
    }
    let mut parts: Vec<(usize, &str)> = vec![(dir.u_axis(), ""), (dir.v_axis(), ""), (dir.axis, "")];
    for (part, reason) in parts.iter_mut().zip(why) {
        part.1 = match reason {
            NoSplit::Locks => "the silicone locks",
            NoSplit::NearEnd => "only planes within 8% of an end free the halves",
            NoSplit::Pads { .. } => "there is no room for the key and bolt pads",
        };
    }
    parts.sort_by_key(|p| p.0);
    Some(parts.iter().map(|&(axis, text)| format!("along {} {text}", axis_name(axis))).collect::<Vec<_>>().join(", "))
}

fn split_fraction(bounds: Bounds, choice: SplitChoice) -> f64 {
    let size = bounds.size(choice.local_axis).max(1e-6);
    ((choice.plane - bounds.min[choice.local_axis]) / size * 100.0).clamp(0.0, 100.0)
}

/// The split plane in world coordinates: a point on it and its outward normal.
fn split_plane_reply(dir: Direction, bounds: Bounds, choice: SplitChoice) -> Value {
    let mut q = [0.0; 3];
    for i in 0..3 {
        q[i] = if i == choice.local_axis { choice.plane } else { bounds.mid(i) };
    }
    let origin = dir.world(q[0], q[1], q[2]);
    let normal = match choice.local_axis {
        0 => unit_axis(dir.u_axis()),
        1 => unit_axis(dir.v_axis()),
        _ => dir.outward(),
    };
    json!({"origin": origin.map(plan::round), "normal": normal})
}

// ---------------------------------------------------------------------------------------------
// 2D helpers

fn signed_area(p: &[(f64, f64)]) -> f64 {
    let n = p.len();
    (0..n).map(|k| p[k].0 * p[(k + 1) % n].1 - p[(k + 1) % n].0 * p[k].1).sum::<f64>() / 2.0
}

fn point_in_poly(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for k in 0..n {
        let a = poly[k];
        let b = poly[(k + 1) % n];
        if (a.1 > p.1) != (b.1 > p.1) {
            let x = a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0);
            if p.0 < x {
                inside = !inside;
            }
        }
    }
    inside
}

type Loop = Vec<(f64, f64)>;

/// The loops that lie in no other. A traced loop is filled, so what stands in a hollow of the
/// silicone (a post in a tray, a crumb) is already inside one; drawn as well, it would turn solid.
fn outermost(loops: Vec<Loop>) -> Vec<Loop> {
    let inside = |a: &Loop, b: &Loop| a.iter().all(|&p| point_in_poly(p, b));
    let keep: Vec<bool> = (0..loops.len()).map(|i| !(0..loops.len()).any(|j| j != i && inside(&loops[i], &loops[j]))).collect();
    loops.into_iter().zip(keep).filter_map(|(l, k)| k.then_some(l)).collect()
}

/// Each outer loop with the inner loops in it, the largest first: a wall and its holes. Two
/// prongs side by side share one outer loop and have a hole each.
fn pair_loops(outer: Vec<Loop>, inner: Vec<Loop>) -> Vec<(Loop, Vec<Loop>)> {
    let mut left = outermost(inner);
    let mut out = Vec::new();
    for o in outermost(outer) {
        let (mut holes, rest): (Vec<Loop>, Vec<Loop>) = left.into_iter().partition(|hole| hole.first().is_some_and(|&p| point_in_poly(p, &o)));
        left = rest;
        holes.sort_by(|a, b| signed_area(b).abs().total_cmp(&signed_area(a).abs()));
        out.push((o, holes));
    }
    out
}

fn orient(ring: &[(f64, f64)], ccw: bool) -> Vec<(f64, f64)> {
    let mut v = ring.to_vec();
    if (signed_area(&v) > 0.0) != ccw {
        v.reverse();
    }
    v
}

// ---------------------------------------------------------------------------------------------
// Geometry: plane bases, prisms, grown shadow outlines, ring slabs and envelopes.

struct PlaneBasis {
    origin: [f64; 3],
    x_dir: [f64; 3],
    y_dir: [f64; 3],
    flip: f64,
}

/// A sketch plane normal to local +w at height `w`, whose (x, y) are local (u, v) (u mirrored
/// when the pour direction is negative so the plane's normal stays local +w).
fn plane_basis(dir: Direction, w: f64) -> PlaneBasis {
    let origin = dir.world(0.0, 0.0, w);
    let mut x_dir = dir.world(1.0, 0.0, 0.0);
    let y_dir = dir.world(0.0, 1.0, 0.0);
    let flip = if dir.sign > 0.0 {
        1.0
    } else {
        x_dir = x_dir.map(|x| -x);
        -1.0
    };
    PlaneBasis { origin, x_dir, y_dir, flip }
}

fn to_sketch(ring: &[(f64, f64)], flip: f64, ccw: bool) -> Vec<[f64; 2]> {
    let mapped: Vec<(f64, f64)> = ring.iter().map(|&(u, v)| (flip * u, v)).collect();
    orient(&mapped, ccw).into_iter().map(|(x, y)| [x, y]).collect()
}

/// Local-box to world box.
fn local_box_world(dir: Direction, lo: [f64; 3], hi: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let mut a = [f64::INFINITY; 3];
    let mut b = [f64::NEG_INFINITY; 3];
    for k in 0..8 {
        let q = [0, 1, 2].map(|i| if k >> i & 1 == 0 { lo[i] } else { hi[i] });
        let p = dir.world(q[0], q[1], q[2]);
        for i in 0..3 {
            a[i] = a[i].min(p[i]);
            b[i] = b[i].max(p[i]);
        }
    }
    (a, b)
}

fn add_box_local(target: &str, dir: Direction, lo: [f64; 3], hi: [f64; 3]) -> Result<(), PluginError> {
    let (a, b) = local_box_world(dir, lo, hi);
    let center = [0, 1, 2].map(|i| (a[i] + b[i]) / 2.0);
    let size = [0, 1, 2].map(|i| (b[i] - a[i]).max(1e-6));
    run("solid.box", json!({
        "length": size[0], "width": size[1], "height": size[2],
        "center": center, "operation": "join", "targets": [target]
    }))?;
    Ok(())
}

/// Fine grid cell for growing the pocket by the clearance: half the clearance or 0.25 mm,
/// whichever is more, and down to 0.22 mm on a body under 25 mm across, coarsened only when the grid would pass SUPPORT_GRID_CELLS cells.
fn inner_cell(bounds: &Bounds, clearance: f64) -> f64 {
    let size = bounds.size(0).max(bounds.size(1));
    let target = (clearance * 0.5).max(0.25);
    let mut c = (size / 100.0).max(clearance / 8.0).min(target).max(0.22);
    for _ in 0..4 {
        let e = clearance + (outline::LAYER_PAD_CELLS + 2.5) * c;
        let cells = |c: f64| ((bounds.size(0) + 2.0 * e) / c + 2.0) * ((bounds.size(1) + 2.0 * e) / c + 2.0);
        let n = cells(c);
        if n > SUPPORT_GRID_CELLS {
            c *= (n / SUPPORT_GRID_CELLS).sqrt();
        } else {
            break;
        }
    }
    c
}

fn outer_cell(bounds: &Bounds, clearance: f64, wall: f64) -> f64 {
    outline::cell(bounds, clearance + wall)
}

/// Radial offsets from the assembly's real edge for attaching pads and ribs to the shell wall:
/// the inner offset stays outside the pocket and inside the wall; the outer offset clears the
/// wall's grid overshoot so a pad or rib reaches well outside it.
fn pad_offsets(bounds: Bounds, o: &Options) -> (f64, f64) {
    let ic = inner_cell(&bounds, o.clearance);
    let oc = outer_cell(&bounds, o.clearance, o.shell_wall);
    let pad_in = o.clearance + ((outline::LAYER_PAD_CELLS + 2.7) * ic + 0.05).clamp(0.35 * o.shell_wall, 0.8 * o.shell_wall);
    let pad_out = o.clearance + o.shell_wall + (outline::LAYER_PAD_CELLS + 3.2) * oc + 0.05;
    (pad_in, pad_out)
}

/// One footprint growth grid (runs marked by centre columns and mesh edges, so thin fins count)
/// that gives the grown footprint at any height band, and traces its outlines.
struct GrowGrid {
    u0: f64,
    v0: f64,
    cell: f64,
    nx: usize,
    ny: usize,
    runs: Vec<Vec<(f64, f64)>>,
    near: Vec<(i64, i64, f64)>,
    reach: f64,
}

impl GrowGrid {
    fn build(mesh: &Mesh, bounds: Bounds, radius: f64, cell: f64) -> GrowGrid {
        let extent = radius + (outline::LAYER_PAD_CELLS + 2.5) * cell;
        let u0 = bounds.min[0] - extent;
        let v0 = bounds.min[1] - extent;
        let nx = ((bounds.size(0) + 2.0 * extent) / cell).ceil() as usize + 1;
        let ny = ((bounds.size(1) + 2.0 * extent) / cell).ceil() as usize + 1;
        let runs = outline::material_runs(mesh, u0, v0, cell, nx, ny);
        let reach = radius + outline::LAYER_PAD_CELLS * cell;
        let mut near = outline::near_offsets(reach, cell);
        // Try the cell itself and its nearest neighbours first: interior cells hit immediately,
        // which cuts the growth scan (and guest fuel) on large, mostly solid bodies.
        near.sort_by_key(|&(di, dj, _)| (di * di + dj * dj, di, dj));
        GrowGrid { u0, v0, cell, nx, ny, runs, near, reach }
    }

    /// The cells with material between the two heights.
    fn material(&self, w_lo: f64, w_hi: f64) -> Vec<bool> {
        self.runs.iter().map(|r| r.iter().any(|&(lo, hi)| lo <= w_hi && hi >= w_lo)).collect()
    }

    fn trace(&self, occupied: &[bool]) -> Vec<Vec<(f64, f64)>> {
        outline::trace(occupied, self.nx, self.ny, (self.u0, self.v0), self.cell)
    }

    /// The cells within the grown reach of material between the two heights.
    fn grown(&self, w_lo: f64, w_hi: f64) -> Vec<bool> {
        self.grown_by(&self.near, self.reach, w_lo, w_hi)
    }

    /// As `grown`, for a reach of its own (no more than the grid's).
    fn grown_by(&self, near: &[(i64, i64, f64)], reach: f64, w_lo: f64, w_hi: f64) -> Vec<bool> {
        let cells = self.nx * self.ny;
        // Material columns that can reach this slab band at all (within the largest vertical
        // reach). When they are a minority (a hollow or ring-like shape), stamp out from them;
        // when nearly the whole grid is material (a solid body), scan cells instead.
        let mut cand: Vec<u32> = Vec::new();
        for c in 0..cells {
            let r = &self.runs[c];
            if !r.is_empty()
                && r.iter()
                    .any(|&(lo, hi)| lo <= w_hi + reach && hi >= w_lo - reach)
            {
                cand.push(c as u32);
            }
        }
        let mut occupied = vec![false; cells];
        if cand.len() * 3 < cells {
            for &cu in &cand {
                let c = cu as usize;
                let i = (c / self.ny) as i64;
                let j = (c % self.ny) as i64;
                let r = &self.runs[c];
                for &(di, dj, h) in near {
                    if r.iter().any(|&(lo, hi)| lo <= w_hi + h && hi >= w_lo - h) {
                        let x = i + di;
                        let y = j + dj;
                        if x >= 0 && y >= 0 && (x as usize) < self.nx && (y as usize) < self.ny {
                            occupied[x as usize * self.ny + y as usize] = true;
                        }
                    }
                }
            }
        } else {
            for i in 0..self.nx as i64 {
                for j in 0..self.ny as i64 {
                    let hit = near.iter().any(|&(di, dj, h)| {
                        let (x, y) = (i + di, j + dj);
                        x >= 0
                            && y >= 0
                            && (x as usize) < self.nx
                            && (y as usize) < self.ny
                            && self.runs[x as usize * self.ny + y as usize]
                                .iter()
                                .any(|&(lo, hi)| lo <= w_hi + h && hi >= w_lo - h)
                    });
                    if hit {
                        occupied[i as usize * self.ny + j as usize] = true;
                    }
                }
            }
        }
        occupied
    }
}

/// The outer outline(s) of the assembly grown `radius` horizontally (holes filled), using the
/// same fine prism growth and edge-marked cells as the outline layer, so thin fins are kept.
fn grown_shadow_loops(mesh: &Mesh, bounds: Bounds, radius: f64) -> Vec<Vec<(f64, f64)>> {
    outermost(outline::prism(mesh, &bounds, radius))
}

struct RingSlab {
    w0: f64,
    w1: f64,
    rings: Vec<(Loop, Vec<Loop>)>,
}

/// Stacked ring slabs for the outline shell: per height band, the outer outline grown by
/// `clearance + wall` and the pocket's hole, grown by `clearance`. The pocket uses a fine grid
/// tied to the clearance; the outer wall uses the standard outline grid. Both mark mesh edges in
/// cells so thin fins are never left out.
///
/// Where the silicone's side lies nearly flat (a ball near its poles) the outline grows by more
/// than the wall from one slab to the next, and the two rings would not touch. So each ring also
/// reaches half a wall past the holes above and below it. That adds nothing to a steep side.
fn ring_slabs(mesh: &Mesh, clearance: f64, wall: f64, pocket: &Pocket) -> Vec<RingSlab> {
    let bounds = pocket.bounds;
    let outer = GrowGrid::build(mesh, bounds, clearance + wall, outer_cell(&bounds, clearance, wall));
    let lap_reach = clearance + wall / 2.0 + outline::LAYER_PAD_CELLS * outer.cell;
    let lap_near = outline::near_offsets(lap_reach, outer.cell);
    let laps: Vec<Vec<bool>> = pocket.bands.iter().map(|&(a, b)| outer.grown_by(&lap_near, lap_reach, a, b)).collect();
    let mut slabs = Vec::with_capacity(pocket.bands.len());
    for (k, (&(a, b), hole)) in pocket.bands.iter().zip(&pocket.holes).enumerate() {
        let mut ring = outer.grown(a, b);
        for lap in [k.checked_sub(1), Some(k + 1)].into_iter().flatten().filter_map(|n| laps.get(n)) {
            ring.iter_mut().zip(lap).for_each(|(r, &l)| *r |= l);
        }
        slabs.push(RingSlab { w0: a, w1: b, rings: pair_loops(outer.trace(&ring), pocket.grid.trace(hole)) });
    }
    slabs
}

/// The extent of the assembly's material along `ext_axis` inside the rectangular window
/// `[a.0, a.1]` on `a_axis` and `[b.0, b.1]` on `b_axis`: exact on the mesh. Moving along
/// `ext_axis` stays in the window, so the solid's farthest point in it lies on its surface, and
/// the surface in the window is each triangle clipped to it. (A grid seen along `ext_axis` counts
/// faces lying along that way, such as a flat top, at their full width, not the part in the window.)
fn material_extent(mesh: &Mesh, a_axis: usize, b_axis: usize, ext_axis: usize, a: (f64, f64), b: (f64, f64)) -> Option<(f64, f64)> {
    if a.1 <= a.0 || b.1 <= b.0 {
        return None;
    }
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut piece: Vec<[f64; 3]> = Vec::with_capacity(8);
    let mut next: Vec<[f64; 3]> = Vec::with_capacity(8);
    for t in &mesh.triangles {
        piece.clear();
        piece.extend(t.iter().map(|&i| mesh.points[i]));
        for (axis, limit, sign) in [(a_axis, a.0, 1.0), (a_axis, a.1, -1.0), (b_axis, b.0, 1.0), (b_axis, b.1, -1.0)] {
            let inside = |p: &[f64; 3]| sign * (p[axis] - limit);
            if piece.iter().all(|p| inside(p) >= 0.0) {
                continue;
            }
            next.clear();
            for k in 0..piece.len() {
                let (p, q) = (piece[k], piece[(k + 1) % piece.len()]);
                let (dp, dq) = (inside(&p), inside(&q));
                if dp >= 0.0 {
                    next.push(p);
                }
                if (dp >= 0.0) != (dq >= 0.0) {
                    let f = dp / (dp - dq);
                    next.push([0, 1, 2].map(|i| p[i] + (q[i] - p[i]) * f));
                }
            }
            std::mem::swap(&mut piece, &mut next);
        }
        for p in &piece {
            lo = lo.min(p[ext_axis]);
            hi = hi.max(p[ext_axis]);
        }
    }
    lo.is_finite().then_some((lo, hi))
}

fn merge_created(target: &str, reply: &Value) -> Result<(), PluginError> {
    let created: Vec<String> = reply["created_bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    if created.is_empty() {
        return Ok(());
    }
    let tools: Vec<&str> = created.iter().map(String::as_str).collect();
    run("solid.combine", json!({"target": target, "tools": tools, "operation": "join", "touching": "one_body"}))?;
    Ok(())
}

fn combine_merge(target: &str, args: Value) -> Result<Value, PluginError> {
    let reply = run("solid.combine", args)?;
    merge_created(target, &reply)?;
    Ok(reply)
}

/// A sketch with several closed loops (outer rings and optional holes) extruded: a body for each
/// outline that stands apart, such as the two legs of an arch.
fn extrude_profiles(dir: Direction, profiles: &[(Loop, Vec<Loop>)], z0: f64, height: f64, name: &str) -> Result<Vec<String>, PluginError> {
    let basis = plane_basis(dir, z0);
    let reply = run("sketch.create", json!({
        "plane": {"origin": basis.origin, "x_dir": basis.x_dir, "y_dir": basis.y_dir},
        "name": format!("{name} sketch")
    }))?;
    let id = reply["sketch"].clone();
    for (outer, inner) in profiles {
        let points = to_sketch(outer, basis.flip, true);
        if points.len() >= 3 {
            run("sketch.line", json!({"points": points, "closed": true}))?;
        }
        for hole in inner {
            let points = to_sketch(hole, basis.flip, false);
            if points.len() >= 3 {
                run("sketch.line", json!({"points": points, "closed": true}))?;
            }
        }
    }
    run("sketch.finish", json!({}))?;
    let made = run("solid.extrude", json!({"sketch": id, "distance": height, "operation": "new", "body_name": name}))?;
    let first = host::created(&made, "solid.extrude")?;
    let rest = made["created_bodies"].as_array().into_iter().flatten().skip(1).filter_map(|v| v.as_str().map(str::to_string));
    Ok(std::iter::once(first).chain(rest).collect())
}

fn join_bodies(target: &str, tools: &[String], history: bool) -> Result<(), PluginError> {
    if !tools.is_empty() {
        let refs: Vec<&str> = tools.iter().map(String::as_str).collect();
        combine_merge(target, json!({"target": target, "tools": refs, "operation": "join", "touching": "one_body"}))?;
    }
    if history {
        run("body.remove_history", json!({"body": target}))?;
    }
    Ok(())
}

struct ShellBuild {
    body: String,
    rim: f64,
    floor_top: f64,
    bottom: f64,
}

fn build_outline_shell(dir: Direction, slabs: &[RingSlab], floor_loops: &[Vec<(f64, f64)>], bottom: f64, floor_top: f64, rim: f64) -> Result<ShellBuild, PluginError> {
    let mut bodies: Vec<String> = Vec::new();
    let floor_profiles: Vec<(Loop, Vec<Loop>)> = floor_loops.iter().cloned().map(|l| (l, Vec::new())).collect();
    if floor_profiles.is_empty() {
        return Err(PluginError::Unsupported("the silicone has no outline to build a floor from".into()));
    }
    bodies.extend(extrude_profiles(dir, &floor_profiles, bottom, floor_top - bottom, "Shell floor")?);
    for (k, s) in slabs.iter().enumerate() {
        if s.rings.is_empty() {
            continue;
        }
        let z0 = if k == 0 { floor_top - 0.2 } else { s.w0 };
        let extra = if k + 1 < slabs.len() { RING_OVERLAP_MM } else { 0.0 };
        let height = s.w1 + extra - z0;
        if height <= 0.01 {
            continue;
        }
        bodies.extend(extrude_profiles(dir, &s.rings, z0, height, &format!("Shell ring {}", k + 1))?);
    }
    let first = bodies[0].clone();
    join_bodies(&first, &bodies[1..], true)?;
    Ok(ShellBuild { body: first, rim, floor_top, bottom })
}

fn build_silhouette_shell(dir: Direction, base_loops: &[Vec<(f64, f64)>], pairs: &[(Loop, Vec<Loop>)], bottom: f64, floor_top: f64, rim: f64) -> Result<ShellBuild, PluginError> {
    if base_loops.is_empty() || pairs.is_empty() {
        return Err(PluginError::Unsupported("the silicone has no outline to build a silhouette cradle from".into()));
    }
    let base_profiles: Vec<(Loop, Vec<Loop>)> = base_loops.iter().cloned().map(|l| (l, Vec::new())).collect();
    let mut bodies = extrude_profiles(dir, &base_profiles, bottom, floor_top - bottom, "Shell base")?;
    bodies.extend(extrude_profiles(dir, pairs, floor_top - 0.2, rim - floor_top + 0.2, "Shell wall")?);
    let first = bodies[0].clone();
    join_bodies(&first, &bodies[1..], true)?;
    Ok(ShellBuild { body: first, rim, floor_top, bottom })
}

fn rib_centers(lo: f64, hi: f64) -> Vec<f64> {
    let span = hi - lo;
    if span < 16.0 {
        return Vec::new();
    }
    let k = ((span / RIB_SPACING).ceil() as usize).clamp(1, 6);
    (0..k)
        .map(|i| lo + span * (i as f64 + 0.5) / k as f64)
        .filter(|c| *c - lo > 4.5 && hi - *c > 4.5)
        .collect()
}

fn ribs_on(mode: Ribs, volume: f64, bounds: Bounds) -> bool {
    let heavy = volume >= HEAVY_VOLUME_MM3 || bounds.size(0) >= HEAVY_SPAN_MM || bounds.size(1) >= HEAVY_SPAN_MM;
    match mode {
        Ribs::On => true,
        Ribs::Off => false,
        Ribs::Auto => heavy,
    }
}

/// The closed lines a sketch of these walls and holes takes, one host call each.
fn sketch_lines(rings: &[(Loop, Vec<Loop>)]) -> usize {
    rings.iter().map(|(_, holes)| 1 + holes.len()).sum()
}

fn rib_count(bounds: Bounds, enabled: bool) -> usize {
    if !enabled {
        return 0;
    }
    (rib_centers(bounds.min[0], bounds.max[0]).len() + rib_centers(bounds.min[1], bounds.max[1]).len()) * 2
}

fn add_ribs(dir: Direction, shell: &str, bounds: Bounds, o: &Options, local_mesh: &Mesh, bottom: f64, rim: f64) -> Result<usize, PluginError> {
    let (pad_in, pad_out) = pad_offsets(bounds, o);
    let zb = bottom + 0.3;
    let zt = (rim - 0.2).max(zb + 0.5);
    let half = RIB_THICKNESS / 2.0;
    // Only what the ribs stand beside: silicone above a low rim has no wall to join.
    let w_band = (zb, zt);
    let mut n = 0usize;
    // Each rib sits on the real wall at its own tangential position, measured from the mesh
    // there, so a round or tapered shape gets ribs on its wall instead of floating on the box.
    for normal in 0..2usize {
        let tangent = 1 - normal;
        let centers = rib_centers(bounds.min[tangent], bounds.max[tangent]);
        for c in centers {
            let Some((edge_lo, edge_hi)) = material_extent(
                local_mesh,
                2,
                tangent,
                normal,
                w_band,
                (c - half, c + half),
            ) else {
                continue;
            };
            for (sign, edge) in [(-1.0_f64, edge_lo), (1.0_f64, edge_hi)] {
                let (inner, outer) = if sign < 0.0 {
                    (edge - pad_in, edge - pad_out - o.shell_wall)
                } else {
                    (edge + pad_in, edge + pad_out + o.shell_wall)
                };
                let (a, b) = if inner <= outer { (inner, outer) } else { (outer, inner) };
                let mut lo = [0.0; 3];
                let mut hi = [0.0; 3];
                lo[tangent] = c - half;
                hi[tangent] = c + half;
                lo[normal] = a;
                hi[normal] = b;
                lo[2] = zb;
                hi[2] = zt;
                add_box_local(shell, dir, lo, hi)?;
                n += 1;
            }
        }
    }
    Ok(n)
}

/// A finger notch: a round cut across the wall, from `start` to `end` along the wall's normal.
struct Notch {
    radius: f64,
    along: f64,
    start: f64,
    end: f64,
}

/// A height band of the wall as it is built: bottom, top, and its outlines with their holes.
type Wall<'a> = (f64, f64, &'a [(Loop, Vec<Loop>)]);

/// Where the line at `t` on local axis `t_axis` crosses the outlines `loops`, in order.
fn crossings<'a>(loops: impl Iterator<Item = &'a Loop>, t_axis: usize, t: f64) -> Vec<f64> {
    let mut hits = Vec::new();
    for ring in loops {
        for (k, &p) in ring.iter().enumerate() {
            let q = ring[(k + 1) % ring.len()];
            let ((pt, pn), (qt, qn)) = if t_axis == 0 { (p, q) } else { ((p.1, p.0), (q.1, q.0)) };
            if (pt <= t) != (qt <= t) {
                hits.push(pn + (t - pt) / (qt - pt) * (qn - pn));
            }
        }
    }
    hits.sort_by(f64::total_cmp);
    hits
}

/// Along the line at `t` on local axis `t_axis`: the wall's outer and inner side on the low end,
/// and its inner and outer side on the high end. `None` where the line meets no hole.
fn wall_row(rings: &[(Loop, Vec<Loop>)], t_axis: usize, t: f64) -> Option<[f64; 4]> {
    let outer = crossings(rings.iter().map(|r| &r.0), t_axis, t);
    let inner = crossings(rings.iter().flat_map(|r| &r.1), t_axis, t);
    Some([*outer.first()?, *inner.first()?, *inner.last()?, *outer.last()?])
}

/// How much wall lies between `start` and `end` on that line.
fn wall_between(rings: &[(Loop, Vec<Loop>)], t_axis: usize, t: f64, start: f64, end: f64) -> f64 {
    let sides = crossings(rings.iter().flat_map(|r| std::iter::once(&r.0).chain(&r.1)), t_axis, t);
    sides.chunks_exact(2).map(|w| (w[1].min(end) - w[0].max(start)).max(0.0)).sum()
}

/// Where two opposing finger notches go in the rim. `notch_axis` is the local horizontal axis of
/// the wall normal (0 = end walls normal u, 1 = side walls normal v). They are laid out on the
/// wall as it is built, `walls` from the floor up, so they open the rim on any outline: from
/// outside every wall in the notch's height into the pocket, but not into the wall across it.
/// `pads` are added after the cut and would fill a notch again, so it keeps off them. Where the
/// line across the rim runs along a wall (the inside corner of an L, the web of a U) a notch would
/// take its whole length off, so they go where they take about the least wall and, of those places, open widest.
fn plan_notches(walls: &[Wall], pads: &[Pad], o: &Options, safety: f64, notch_axis: usize) -> Vec<Notch> {
    let (Some(&(floor_top, ..)), Some(&(_, rim, rings))) = (walls.first(), walls.last()) else { return Vec::new() };
    let t_axis = 1 - notch_axis;
    let row = |t: f64| wall_row(rings, t_axis, t);
    let at = |p: &(f64, f64)| if t_axis == 0 { p.0 } else { p.1 };
    let (lo, hi) = rings.iter().flat_map(|r| &r.1).flatten().map(at).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), t| (lo.min(t), hi.max(t)));
    if lo >= hi {
        return Vec::new();
    }
    let (middle, step) = ((lo + hi) / 2.0, (hi - lo) / NOTCH_ROWS as f64);
    let full = (NOTCH_DIAMETER / 2.0).min((rim - floor_top).max(1.0) * 0.45);
    let in_way: Vec<&Pad> = pads.iter().filter(|p| p.hi[2] > rim - full).collect();
    // The stretches along the rim that have a pocket behind the wall and no pad on it.
    let mut stretches: Vec<(f64, f64)> = Vec::new();
    for k in 0..NOTCH_ROWS {
        let (a, b) = (lo + k as f64 * step, lo + (k + 1) as f64 * step);
        if in_way.iter().all(|p| p.hi[t_axis] <= a || p.lo[t_axis] >= b) && row((a + b) / 2.0).is_some() {
            match stretches.last_mut() {
                Some(s) if a - s.1 < step / 2.0 => s.1 = b,
                _ => stretches.push((a, b)),
            }
        }
    }
    // Those with room for the widest notch: two prongs have none in the middle.
    let radius_in = |s: &(f64, f64)| full.min((s.1 - s.0 - 2.0 * o.clearance - 2.0) / 2.0);
    let radius = stretches.iter().map(radius_in).fold(0.0, f64::max);
    if radius < 1.0 {
        return Vec::new();
    }
    let below: Vec<&Wall> = walls.iter().filter(|w| w.1 > rim - radius).collect();
    let past = o.clearance + safety + 2.0;
    let steps = NOTCH_STEPS as i32;
    let offset = |k: i32| radius * k as f64 / NOTCH_STEPS as f64;
    let place = |along: f64| -> Option<(f64, usize, Vec<Notch>)> {
        let centre = row(along)?;
        // One end, seen with its wall on the low side: `side` turns a row round for the other one.
        let cut = |side: &dyn Fn([f64; 4]) -> [f64; 4]| -> (f64, f64) {
            let [mut outside, mut inside, mut across, _] = side(centre);
            for way in [-1, 1] {
                // On along the wall for as long as it is the same one: its inside goes on without
                // a jump, which a slope up to 76 degrees does.
                let mut last = side(centre);
                for k in 1..=steps {
                    let t = along + offset(way * k);
                    let same = |n: &[f64; 4]| n[0] <= last[1] && n[1] >= last[0] && n[1] - last[1] <= 4.0 * offset(1);
                    let Some(next) = row(t).map(side).filter(same) else { break };
                    (inside, across) = (inside.max(next[1]), across.min(next[2]));
                    outside = below.iter().filter_map(|w| wall_row(w.2, t_axis, t).map(side)).filter(|n| n[0] <= next[1]).fold(outside, |out, n| out.min(n[0]));
                    last = next;
                }
            }
            (outside - past, (inside + 0.5).min(across).max(side(centre)[1] + 0.2))
        };
        let (low, high) = (cut(&|r| r), cut(&|r| [-r[3], -r[2], -r[1], -r[0]]));
        let notches = vec![Notch { radius, along, start: low.0, end: low.1 }, Notch { radius, along, start: -high.1, end: -high.0 }];
        let taken = |n: &Notch| (-steps..=steps).map(|k| wall_between(rings, t_axis, along + 0.95 * offset(k), n.start, n.end)).fold(0.0, f64::max);
        // On how many of those lines each end comes through into the pocket.
        let rows: Vec<[f64; 4]> = (-steps..=steps).filter_map(|k| row(along + 0.95 * offset(k))).collect();
        let open = rows.iter().filter(|r| low.1 > r[1]).count().min(rows.iter().filter(|r| -high.1 < r[2]).count());
        Some((notches.iter().map(taken).fold(0.0, f64::max), open, notches))
    };
    // In each stretch its place nearest to the middle, and others evenly along it.
    let mut places: Vec<(f64, usize, Vec<Notch>)> = Vec::new();
    let apart = ((hi - lo) / NOTCH_PLACES as f64).max(radius / 4.0);
    for (a, b) in stretches.into_iter().filter(|s| radius_in(s) > radius - 1e-9) {
        let (a, b) = (a + radius, (b - radius).max(a + radius));
        let n = ((b - a) / apart).ceil() as usize;
        places.extend(place(middle.clamp(a, b)));
        places.extend((0..=n).filter_map(|k| place(a + (b - a) * k as f64 / n.max(1) as f64)));
    }
    let least = places.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    places.retain(|p| p.0 <= 1.3 * least + 1.0);
    // A notch that ends in a corner of the wall takes little too, but opens over half its width.
    let widest = places.iter().map(|p| p.1).max().unwrap_or(0);
    let off = |p: &(f64, usize, Vec<Notch>)| (p.2[0].along - middle).abs();
    places.into_iter().filter(|p| p.1 == widest).min_by(|a, b| off(a).total_cmp(&off(b))).map_or(Vec::new(), |p| p.2)
}

/// Cuts the notches in the rim: how many of them took something off the shell.
fn cut_notches(dir: Direction, shell: &str, notches: &[Notch], rim: f64, notch_axis: usize) -> Result<usize, PluginError> {
    let axis = axis_name(if notch_axis == 0 { dir.u_axis() } else { dir.v_axis() });
    let mut n = 0usize;
    for c in notches {
        let q = if notch_axis == 0 { [c.start, c.along, rim] } else { [c.along, c.start, rim] };
        let reply = run("solid.cylinder", json!({
            "diameter": 2.0 * c.radius, "height": c.end - c.start, "base": dir.world(q[0], q[1], q[2]), "axis": axis,
            "operation": "cut", "targets": [shell]
        }))?;
        // A cut that meets nothing is no error, but it changes no body.
        n += usize::from(reply["changed_bodies"].as_array().is_some_and(|b| !b.is_empty()));
    }
    Ok(n)
}

enum BuildPlan {
    Outline { slabs: Vec<RingSlab>, floor_loops: Vec<Vec<(f64, f64)>>, bottom: f64, floor_top: f64, rim: f64 },
    Silhouette { base: Vec<Vec<(f64, f64)>>, pairs: Vec<(Loop, Vec<Loop>)>, bottom: f64, floor_top: f64, rim: f64 },
}

struct Pad {
    lo: [f64; 3],
    hi: [f64; 3],
}

struct SplitPlan {
    s_local: usize,
    s_mid: f64,
    reach: f64,
    pads: Vec<Pad>,
    key_centers: Vec<[f64; 3]>,
    bolt_centers: Vec<[f64; 3]>,
}

fn local_point(axis: usize, _other_axis: usize, a: f64, b: f64, w: f64) -> [f64; 3] {
    if axis == 0 { [a, b, w] } else { [b, a, w] }
}

/// Where the wall stands for most of the height `w`, on the low (`sign` < 0) or high side along
/// `t`: the middle one, by height, of the extents that the rings `bands` there are built round.
/// One ring can be higher than a pad, and it leaves room for the widest silicone it passes, up to
/// `reach` above and below it.
fn wall_side(mesh: &Mesh, bands: &[(f64, f64)], reach: f64, w: (f64, f64), s_axis: usize, t: usize, s_win: (f64, f64), sign: f64) -> Option<f64> {
    let mut sides: Vec<(f64, f64)> = bands
        .iter()
        .map(|&(a, b)| (b.min(w.1) - a.max(w.0), (a, b)))
        .filter(|&(share, _)| share > 1e-9)
        .filter_map(|(share, band)| {
            let (lo, hi) = material_extent(mesh, s_axis, 2, t, s_win, (band.0 - reach, band.1 + reach))?;
            Some((sign * if sign < 0.0 { lo } else { hi }, share))
        })
        .collect();
    sides.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = sides.iter().map(|s| s.1).sum::<f64>() / 2.0;
    let mut below = 0.0;
    sides.iter().find(|s| { below += s.1; below >= half - 1e-9 }).map(|s| sign * s.0)
}

/// Pads, keys and bolt ears for a two-piece split. Pure: nothing is built here. Pad positions
/// follow the assembly's real extent where the pad is (not the whole-body box), so a pad on a
/// tapering shape stays joined to the shell wall instead of floating in the air.
fn plan_split(bounds: Bounds, o: &Options, dir: Direction, split_axis: usize, plane: f64, bottom: f64, rim: f64, mesh: &Mesh) -> Result<SplitPlan, PluginError> {
    let s_local = if split_axis == dir.axis {
        2
    } else if split_axis == dir.u_axis() {
        0
    } else {
        1
    };
    let s_mid = plane;
    let (pad_half, pad_depth, pad_h) = pad_dims(o);
    let height = rim - bottom;
    let mut pads = Vec::new();
    let mut key_centers = Vec::new();
    let mut bolt_centers = Vec::new();
    let reach;
    let (pad_in, pad_out) = pad_offsets(bounds, o);
    let edge_span = |t_lo: f64, t_hi: f64, sign: f64| -> (f64, f64) {
        if sign < 0.0 {
            (t_lo - pad_out - pad_depth, t_lo - pad_in)
        } else {
            (t_hi + pad_in, t_hi + pad_out + pad_depth)
        }
    };
    if s_local < 2 {
        if height < pads_height(o, s_local) {
            return Err(too_short(o, s_local, height));
        }
        let s_axis = s_local;
        let t = 1 - s_local;
        let s_win = (s_mid - pad_half, s_mid + pad_half);
        let bands = ring_bands(bottom + o.base_thickness, rim, o.outline_density.slabs());
        let pocket_reach = o.clearance + outline::LAYER_PAD_CELLS * inner_cell(&bounds, o.clearance);
        let mut key_w = [rim - 0.5 - pad_h, rim - 0.5];
        let mut bolt_w = [bottom, bottom + pad_h];
        // If the rim or base is narrower than the split plane at this height, slide the pad band
        // to a height where the assembly really crosses the plane window.
        if let Some((zlo, zhi)) = material_extent(mesh, s_axis, t, 2, s_win, (bounds.min[t], bounds.max[t])) {
            if material_extent(mesh, s_axis, 2, t, s_win, (key_w[0], key_w[1])).is_none() {
                let top = (zhi + 0.3).min(rim - 0.5).max(bottom + pad_h);
                let lo = (top - pad_h).max(bottom);
                key_w = [lo, (lo + pad_h).min(rim - 0.5)];
            }
            if material_extent(mesh, s_axis, 2, t, s_win, (bolt_w[0], bolt_w[1])).is_none() {
                let lo = (zlo - 0.3).max(bottom).min(rim - 0.5 - pad_h);
                bolt_w = [lo, lo + pad_h];
            }
        }
        let zone_span = |w_band: [f64; 2], sign: f64| -> (f64, f64) {
            // The clearance counts above and below a pad too, so look that much further. And each
            // half slides past all the silicone on its side at that height, not only what is beside
            // the pad: a ring is higher than a step in it and lets that through, the pad would not.
            let along = (bounds.min[s_axis] - 1.0, bounds.max[s_axis] + 1.0);
            let w = (w_band[0] - o.clearance, w_band[1] + o.clearance);
            let (mut t_lo, mut t_hi) = material_extent(mesh, s_axis, 2, t, along, w).unwrap_or((bounds.min[t], bounds.max[t]));
            if let Some(side) = wall_side(mesh, &bands, pocket_reach, w, s_axis, t, s_win, sign) {
                if sign < 0.0 { t_lo = t_lo.min(side) } else { t_hi = t_hi.max(side) }
            }
            edge_span(t_lo, t_hi, sign)
        };
        reach = pad_half;
        for sign in [-1.0_f64, 1.0_f64] {
            if o.keys {
                let (t0, t1) = zone_span(key_w, sign);
                let t_center = (t0 + t1) / 2.0;
                let lo = local_point(s_local, t, s_mid - pad_half, t0, key_w[0]);
                let hi = local_point(s_local, t, s_mid + pad_half, t1, key_w[1]);
                pads.push(Pad { lo, hi });
                key_centers.push(local_point(s_local, t, s_mid, t_center, (key_w[0] + key_w[1]) / 2.0));
            }
            if o.bolts {
                let (t0, t1) = zone_span(bolt_w, sign);
                let t_center = (t0 + t1) / 2.0;
                let lo = local_point(s_local, t, s_mid - pad_half, t0, bolt_w[0]);
                let hi = local_point(s_local, t, s_mid + pad_half, t1, bolt_w[1]);
                pads.push(Pad { lo, hi });
                bolt_centers.push(local_point(s_local, t, s_mid, t_center, (bolt_w[0] + bolt_w[1]) / 2.0));
            }
        }
    } else {
        reach = pad_h / 2.0;
        if height < pads_height(o, s_local) {
            return Err(too_short(o, s_local, height));
        }
        let half_w = pad_h / 2.0;
        let w0 = s_mid - half_w;
        let w1 = s_mid + half_w;
        if (o.keys || o.bolts) && (w0 < bottom + 0.2 || w1 > rim - 0.2) {
            return Err(invalid(
                "fit",
                format!(
                    "the split plane is too close to an end for the key and bolt pads (they need {} mm on each side of the plane): choose another split_pull or fit, or thicken the base",
                    plan::round(half_w)
                ),
            ));
        }
        // Each half slides past all the silicone on its side of the plane, so the pads have to
        // clear that at every height, not only near the plane. The wall is there: the ring at the
        // plane has a hole that lets the silicone of both sides pass.
        let all = (bounds.min[2] - 1.0, bounds.max[2] + 1.0);
        // Keys on the walls normal to local v (1); bolts on the walls normal to local u (0).
        for (t, want_keys) in [(1usize, true), (0usize, false)] {
            if want_keys && !o.keys || !want_keys && !o.bolts {
                continue;
            }
            let r_axis = 1 - t;
            let r_ext = material_extent(mesh, 2, t, r_axis, all, (bounds.min[t], bounds.max[t]));
            let r_mid = r_ext.map(|(a, b)| (a + b) / 2.0).unwrap_or(bounds.mid(r_axis));
            // The clearance counts beside a pad too, so look that much further.
            let r_win = (r_mid - pad_half - o.clearance, r_mid + pad_half + o.clearance);
            let (t_lo, t_hi) = material_extent(mesh, 2, r_axis, t, all, r_win)
                .unwrap_or((bounds.min[t], bounds.max[t]));
            for sign in [-1.0_f64, 1.0_f64] {
                let (t0, t1) = edge_span(t_lo, t_hi, sign);
                let t_center = (t0 + t1) / 2.0;
                let lo = if t == 0 {
                    [t0, r_mid - pad_half, w0]
                } else {
                    [r_mid - pad_half, t0, w0]
                };
                let hi = if t == 0 {
                    [t1, r_mid + pad_half, w1]
                } else {
                    [r_mid + pad_half, t1, w1]
                };
                pads.push(Pad { lo, hi });
                let center = if t == 0 { [t_center, r_mid, s_mid] } else { [r_mid, t_center, s_mid] };
                if want_keys {
                    key_centers.push(center);
                } else {
                    bolt_centers.push(center);
                }
            }
        }
    }
    if !o.keys {
        key_centers.clear();
    }
    if !o.bolts {
        bolt_centers.clear();
    }
    Ok(SplitPlan { s_local, s_mid, reach, pads, key_centers, bolt_centers })
}

fn axis_name(axis: usize) -> &'static str {
    ["X", "Y", "Z"][axis]
}

fn unit_axis(axis: usize) -> [f64; 3] {
    let mut v = [0.0; 3];
    v[axis] = 1.0;
    v
}

fn world_label(v: [f64; 3]) -> String {
    let a = (0..3).max_by(|&i, &j| v[i].abs().total_cmp(&v[j].abs())).unwrap_or(2);
    format!("{}{}", if v[a] < 0.0 { "-" } else { "+" }, axis_name(a))
}

/// The two halves: the one piece there has to be on either side of the split plane.
fn one_piece_each(mut neg: Vec<String>, mut pos: Vec<String>) -> Result<(String, String), PluginError> {
    if !neg.is_empty() && !pos.is_empty() && neg.len() + pos.len() > 2 {
        let what = match neg.len() + pos.len() - 2 {
            1 => "a loose piece".to_string(),
            n => format!("{n} loose pieces"),
        };
        return Err(PluginError::Unsupported(format!(
            "the split leaves {what} beside the two halves: try another split_pull, turn Registration keys and Bolt ears off, or set Fit to Silhouette"
        )));
    }
    let a = neg.pop().ok_or_else(|| PluginError::Trap("solid.split_body left nothing on the negative side".into()))?;
    let b = pos.pop().ok_or_else(|| PluginError::Trap("solid.split_body left nothing on the positive side".into()))?;
    Ok((a, b))
}

fn execute_split(dir: Direction, body: &str, o: &Options, sp: &SplitPlan, split_axis: usize) -> Result<(Vec<String>, String, String), PluginError> {
    for pad in &sp.pads {
        add_box_local(body, dir, pad.lo, pad.hi)?;
    }
    let origin_local = if sp.s_local == 0 {
        [sp.s_mid, 0.0, 0.0]
    } else if sp.s_local == 1 {
        [0.0, sp.s_mid, 0.0]
    } else {
        [0.0, 0.0, sp.s_mid]
    };
    let origin = dir.world(origin_local[0], origin_local[1], origin_local[2]);
    let normal = if sp.s_local == 0 {
        unit_axis(dir.u_axis())
    } else if sp.s_local == 1 {
        unit_axis(dir.v_axis())
    } else {
        dir.outward()
    };
    let reply = run("solid.split_body", json!({"body": body, "plane": {"origin": origin, "normal": normal}}))?;
    let created: Vec<String> = reply["created_bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    let mut pieces = vec![body.to_string()];
    pieces.extend(created);
    let refs: Vec<&str> = pieces.iter().map(String::as_str).collect();
    let boxes = host::boxes(&refs)?;
    let mut neg: Vec<String> = Vec::new();
    let mut pos: Vec<String> = Vec::new();
    for (name, (lo, hi)) in pieces.into_iter().zip(boxes.into_iter()) {
        let mid = dir.local([0, 1, 2].map(|i| (lo[i] + hi[i]) / 2.0));
        if mid[sp.s_local] >= sp.s_mid {
            pos.push(name);
        } else {
            neg.push(name);
        }
    }
    let (a, b) = one_piece_each(neg, pos)?;
    let a = host::rename(&a, "Support shell A")?;
    let b = host::rename(&b, "Support shell B")?;
    if o.keys && sp.key_centers.len() >= 1 {
        let frame = Frame::new(split_axis);
        let mut at: Vec<(f64, f64)> = Vec::new();
        let mut plane_coord = 0.0;
        for (k, c) in sp.key_centers.iter().enumerate() {
            let world = dir.world(c[0], c[1], c[2]);
            let local = frame.local(world);
            at.push((local[0], local[1]));
            if k == 0 {
                plane_coord = local[2];
            }
        }
        let at: Vec<(f64, f64)> = at;
        features::keys(&a, &b, frame, &at, |_, _| plane_coord, o.key_diameter, o.key_clearance)?;
    }
    if o.bolts {
        for c in &sp.bolt_centers {
            let reach = sp.reach + 1.0;
            let mut c1 = *c;
            let mut c2 = *c;
            c1[sp.s_local] -= reach;
            c2[sp.s_local] += reach;
            let p1 = dir.world(c1[0], c1[1], c1[2]);
            let p2 = dir.world(c2[0], c2[1], c2[2]);
            let (lo, hi) = if p1[split_axis] <= p2[split_axis] { (p1, p2) } else { (p2, p1) };
            let height = hi[split_axis] - lo[split_axis] + 1.0;
            let mut base_low = lo;
            base_low[split_axis] = lo[split_axis] - 0.5;
            run("solid.cylinder", json!({
                "diameter": o.bolt_diameter, "height": height, "base": base_low,
                "axis": axis_name(split_axis), "operation": "cut", "targets": [a, b]
            }))?;
        }
    }
    host::colour(&a, SHELL_A_COLOUR)?;
    host::colour(&b, SHELL_B_COLOUR)?;
    let pos_dir = if sp.s_local == 0 {
        unit_axis(dir.u_axis())
    } else if sp.s_local == 1 {
        unit_axis(dir.v_axis())
    } else {
        dir.outward()
    };
    Ok((vec![a, b], world_label(pos_dir.map(|x| -x)), world_label(pos_dir)))
}

struct Measured {
    name: String,
    min: [f64; 3],
    max: [f64; 3],
    volume: f64,
    com: [f64; 3],
    shells: u64,
}

fn measure_bodies(names: &[String]) -> Result<Vec<Measured>, PluginError> {
    let m = run("inspect.measure", json!({"bodies": names}))?;
    let list = m["bodies"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let b = list
            .iter()
            .find(|b| b["name"].as_str() == Some(name.as_str()))
            .ok_or_else(|| invalid("body", format!("there is no body `{name}` in the design")))?;
        let volume = b["volume_mm3"].as_f64().unwrap_or(0.0);
        if b["closed"] != true || volume <= 0.0 {
            return Err(PluginError::Unsupported(format!(
                "`{name}` is not a closed solid, so it cannot be fitted with a support shell: close it up first"
            )));
        }
        let min = host::triple(&b["bbox"]["min"]).ok_or_else(|| PluginError::Trap(format!("`{name}` has no size")))?;
        let max = host::triple(&b["bbox"]["max"]).ok_or_else(|| PluginError::Trap(format!("`{name}` has no size")))?;
        let com = host::triple(&b["center_of_mass"]).unwrap_or([0, 1, 2].map(|i| (min[i] + max[i]) / 2.0));
        let shells = b["kernel"]["shells"].as_u64().unwrap_or(1);
        out.push(Measured { name: name.clone(), min, max, volume, com, shells });
    }
    Ok(out)
}

/// The note on a silhouette cradle whose narrowest slice fills `share` of its outline.
fn silhouette_note(share: f64) -> String {
    format!(
        "the silhouette cradle has straight walls from the largest outline; its narrowest slice fills {}% of its outline{}",
        plan::round(share * 100.0),
        if share < LOOSE_SHARE { ", so the silicone sits loosely there" } else { "" }
    )
}

fn resolve_body(picked: &[String]) -> Result<String, PluginError> {
    if let Some(b) = picked.first() {
        return Ok(b.clone());
    }
    let names = host::names()?;
    match names.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(PluginError::Unsupported("the design has no body to build a support shell round".into())),
        _ => {
            let shown: Vec<String> = names.iter().take(6).map(|n| format!("`{n}`")).collect();
            let more = if names.len() > 6 { format!(" and {} more", names.len() - 6) } else { String::new() };
            Err(invalid("body", format!("the design has several bodies ({}{more}): pick the finished silicone body", shown.join(", "))))
        }
    }
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let dir = o.pour_from;
    let body = resolve_body(&o.body)?;
    let mut names = vec![body.clone()];
    names.extend(o.inserts.iter().cloned());
    let measured = measure_bodies(&names)?;
    let silicone = &measured[0];
    let total_volume: f64 = measured.iter().map(|m| m.volume).sum();
    let world_com = [0, 1, 2].map(|i| {
        measured.iter().map(|m| m.com[i] * m.volume).sum::<f64>() / total_volume.max(1e-9)
    });
    let local_com = dir.local(world_com);
    let world_bounds = Bounds {
        min: [0, 1, 2].map(|i| measured.iter().map(|m| m.min[i]).fold(f64::INFINITY, f64::min)),
        max: [0, 1, 2].map(|i| measured.iter().map(|m| m.max[i]).fold(f64::NEG_INFINITY, f64::max)),
    };
    let mut world_meshes = Vec::with_capacity(measured.len());
    for m in &measured {
        world_meshes.push(host::part_mesh(&m.name, m.min, m.max)?);
    }
    let world_mesh = Mesh::merged(&world_meshes);
    let local_mesh = dir.local_mesh(&world_mesh);
    let local_bounds = bounds_in_direction(world_bounds, dir);
    let grid = ShapeGrid::build(&local_mesh, local_bounds, CHECK_SLICES);
    let bottom = local_bounds.min[2] - o.clearance - o.base_thickness;
    let floor_top = local_bounds.min[2] - o.clearance;
    let mut notes: Vec<String> = Vec::new();
    let share = grid.min_fill_share();
    let seat_share = grid.seat_share();
    let seat_stable = grid.seat_stable([local_com[0], local_com[1]]);
    let oc = outer_cell(&local_bounds, o.clearance, o.shell_wall);
    let ref_safety = (outline::LAYER_PAD_CELLS + 2.5) * oc;
    let mut chosen_split: Option<(SplitChoice, SplitPlan)> = None;
    // A split shell's pocket, kept so the rings are built from the holes the split check passed.
    let mut split_pocket: Option<Pocket> = None;
    let pocket_to = |rim: f64| Pocket::build(&local_mesh, local_bounds, o.clearance, o.outline_density.slabs(), floor_top, rim);
    let mut tight = if matches!(o.fit, Fit::Form | Fit::Auto) { grid.tight_pocket(pocket_to) } else { None };
    let tight_rim = tight.as_ref().map(|t| t.0);
    let (chosen, fit_used, rim): (&'static str, &'static str, f64) = match o.fit {
        Fit::Form => match tight_rim {
            Some(rim) => ("tight", "form", rim),
            None => {
                return Err(PluginError::Unsupported(
                    "the silicone locks in a one-piece tight pocket along the pour side: set Fit to Silhouette for a one-piece cradle, or Fit to Split for a two-piece form-fit shell".into(),
                ));
            }
        },
        Fit::Silhouette => {
            notes.push(silhouette_note(share));
            ("silhouette", "silhouette", local_bounds.max[2])
        }
        Fit::Split => match choose_split(o, split_pocket.insert(pocket_to(local_bounds.max[2])), dir, bottom, local_bounds.max[2])? {
            Ok(choice) => {
                let plan = plan_split(local_bounds, o, dir, choice.world_axis, choice.plane, bottom, local_bounds.max[2], &local_mesh)?;
                let pct = split_fraction(local_bounds, choice);
                notes.push(format!(
                    "split into two form-fit halves that pull apart along {}, with the split plane {}% along {} (fit: split)",
                    axis_name(choice.world_axis),
                    plan::round(pct),
                    axis_name(choice.world_axis)
                ));
                chosen_split = Some((choice, plan));
                ("split", "split", local_bounds.max[2])
            }
            Err(why) => {
                return Err(PluginError::Unsupported(match no_split_reasons(dir, why) {
                    None => "the silicone locks along all three pull axes, so two halves cannot free it: a cradle with more pieces or side doors is needed, or set Fit to Silhouette".into(),
                    Some(reasons) => format!(
                        "no two-piece split works here: {reasons}. {}",
                        if why.iter().any(|w| matches!(w, NoSplit::Pads { .. })) { "Turn Registration keys and Bolt ears off, or set Fit to Silhouette" } else { "Set Fit to Silhouette" }
                    ),
                }));
            }
        },
        Fit::Auto => {
            if let Some(rim) = tight_rim {
                ("tight", "form", rim)
            } else if share >= LOOSE_SHARE {
                notes.push(format!(
                    "the silicone locks a one-piece tight pocket, so the straight-walled silhouette cradle is used (its narrowest slice fills {}% of its outline; set Fit to Split for two form-fit halves)",
                    plan::round(share * 100.0)
                ));
                ("silhouette", "silhouette", local_bounds.max[2])
            } else {
                match choose_split(o, split_pocket.insert(pocket_to(local_bounds.max[2])), dir, bottom, local_bounds.max[2])? {
                    Ok(choice) => match plan_split(local_bounds, o, dir, choice.world_axis, choice.plane, bottom, local_bounds.max[2], &local_mesh) {
                        Ok(plan) => {
                            let pct = split_fraction(local_bounds, choice);
                            notes.push(format!(
                                "the silhouette cradle would be too loose (its narrowest slice fills only {}% of its outline), so the shell is split into two form-fit halves that pull apart along {}, with the split plane {}% along {}",
                                plan::round(share * 100.0),
                                axis_name(choice.world_axis),
                                plan::round(pct),
                                axis_name(choice.world_axis)
                            ));
                            chosen_split = Some((choice, plan));
                            ("split", "split", local_bounds.max[2])
                        }
                        Err(_) => {
                            notes.push(format!(
                                "the silhouette cradle would be loose (its narrowest slice fills {}% of its outline), but the shell is too short for split keys and bolt ears: the straight-walled silhouette cradle is used",
                                plan::round(share * 100.0)
                            ));
                            ("silhouette", "silhouette", local_bounds.max[2])
                        }
                    },
                    Err(why) => {
                        let reasons = no_split_reasons(dir, why).unwrap_or_else(|| "the silicone locks along all three pull axes".into());
                        notes.push(format!(
                            "{reasons}, so no two-piece split is possible: the straight-walled silhouette cradle is used (its narrowest slice fills {}% of its outline)",
                            plan::round(share * 100.0)
                        ));
                        ("silhouette", "silhouette", local_bounds.max[2])
                    }
                }
            }
        }
    };
    if chosen == "silhouette" && !seat_stable {
        notes.push(format!(
            "the silhouette cradle's straight walls do not hold the bottom level: only {}% of the outline touches the floor near the base, or its centre of mass sits outside that patch, so the silicone can rock or tilt. Set Fit to Split for two form-fit halves that follow the bottom",
            plan::round(seat_share * 100.0)
        ));
    }
    if chosen == "tight" && local_bounds.max[2] - rim > 0.1 {
        notes.push(format!(
            "the tight pocket's rim stops {} mm below the pour side, where the silicone rounds inward above its widest section: the top stays open there",
            plan::round(local_bounds.max[2] - rim)
        ));
    }
    let pocket_cell = if chosen == "silhouette" {
        outline::prism_cell(&local_bounds, o.clearance)
    } else {
        inner_cell(&local_bounds, o.clearance)
    };
    let gap_max = o.clearance + (outline::LAYER_PAD_CELLS + 2.0) * pocket_cell;
    if gap_max > o.clearance + GAP_NOTE_EXTRA_MM {
        notes.push(format!(
            "the pocket's outline grid here is {} mm across, so the side gap can be up to about {} mm rather than {} mm (the floor gap stays {} mm); a small body or a thicker clearance keeps the fit closer",
            plan::round(pocket_cell),
            plan::round(gap_max),
            plan::round(o.clearance),
            plan::round(o.clearance)
        ));
    }
    if dir.axis != 2 || dir.sign < 0.0 {
        let base_axis = ["X", "Y", "Z"][dir.axis];
        let base_sign = if (0..3).any(|i| dir.outward()[i] < 0.0) { "+" } else { "-" };
        let plane = if dir.axis == 2 { "XY" } else { "a vertical world plane" };
        notes.push(format!(
            "the pour side is {}: the cradle's base is on the {base_sign}{base_axis} side ({plane}), with the silicone left in its place; rotate the shell and silicone together to stand it on that base, or use pour_from: +Z",
            dir.label()
        ));
    }
    let method_label = "outline";
    let mut plan = if chosen == "silhouette" {
        let base = grown_shadow_loops(&local_mesh, local_bounds, o.clearance + o.shell_wall + o.foot_margin);
        let outer = grown_shadow_loops(&local_mesh, local_bounds, o.clearance + o.shell_wall);
        let inner = grown_shadow_loops(&local_mesh, local_bounds, o.clearance);
        let pairs = pair_loops(outer, inner);
        BuildPlan::Silhouette { base, pairs, bottom, floor_top, rim }
    } else {
        let pocket = split_pocket.take().or_else(|| tight.take().map(|t| t.1)).unwrap_or_else(|| pocket_to(rim));
        let slabs = ring_slabs(&local_mesh, o.clearance, o.shell_wall, &pocket);
        let floor_loops = grown_shadow_loops(&local_mesh, local_bounds, o.clearance + o.shell_wall + o.foot_margin);
        BuildPlan::Outline { slabs, floor_loops, bottom, floor_top, rim }
    };
    let ribs_on = ribs_on(o.ribs, total_volume, local_bounds);
    let mut est = 14usize; // progress, rename, colour, final measure, reveal and headroom
    match &plan {
        BuildPlan::Outline { slabs, floor_loops, .. } => {
            est += 3 + floor_loops.len() + slabs.iter().map(|s| 3 + sketch_lines(&s.rings)).sum::<usize>() + 2;
        }
        BuildPlan::Silhouette { base, pairs, .. } => {
            est += 3 + base.len() + 3 + sketch_lines(pairs) + 3;
        }
    }
    est += rib_count(local_bounds, ribs_on);
    if o.notch {
        est += 2;
    }
    if let Some((_, sp)) = &chosen_split {
        est += sp.pads.len() + 2 + 2 * sp.key_centers.len() + sp.bolt_centers.len() + 4;
    }
    est += 10;
    if host::calls() + est > 256 {
        return Err(invalid(
            "outline_density",
            format!(
                "this support shell needs about {} host calls in all, more than the 256 one run may make: use standard outline density, fewer ribs, or no split/notches",
                host::calls() + est
            ),
        ));
    }
    let notch_axis = if chosen == "split" {
        match chosen_split.as_ref().map(|(choice, _)| choice.local_axis) {
            Some(0) => 0,
            _ => 1,
        }
    } else if local_bounds.size(0) >= local_bounds.size(1) {
        1
    } else {
        0
    };
    step(0.15, "Building the support shell")?;
    let built = match &mut plan {
        BuildPlan::Outline { slabs, floor_loops, bottom, floor_top, rim } => build_outline_shell(dir, slabs, floor_loops, *bottom, *floor_top, *rim)?,
        BuildPlan::Silhouette { base, pairs, bottom, floor_top, rim } => build_silhouette_shell(dir, base, pairs, *bottom, *floor_top, *rim)?,
    };
    let shell = built.body.clone();
    let mut ribs_added = 0usize;
    if ribs_on {
        ribs_added = add_ribs(dir, &shell, local_bounds, o, &local_mesh, built.bottom, built.rim)?;
    }
    let notches_added = if o.notch {
        // A rib in front of a notch comes off with it.
        let safety = ref_safety + if ribs_on { pad_offsets(local_bounds, o).1 } else { 0.0 };
        let walls: Vec<Wall> = match &plan {
            BuildPlan::Outline { slabs, .. } => slabs.iter().map(|s| (s.w0, s.w1, &s.rings[..])).collect(),
            BuildPlan::Silhouette { pairs, .. } => vec![(built.floor_top, built.rim, &pairs[..])],
        };
        cut_notches(dir, &shell, &plan_notches(&walls, chosen_split.as_ref().map_or(&[], |(_, sp)| &sp.pads), o, safety, notch_axis), built.rim, notch_axis)?
    } else {
        0
    };
    step(0.8, "Finishing the support shell")?;
    let (final_names, piece_pulls): (Vec<String>, Vec<Option<String>>) = if let Some((choice, sp)) = &chosen_split {
        let (names, pull_a, pull_b) = execute_split(dir, &shell, o, sp, choice.world_axis)?;
        (names, vec![Some(pull_a), Some(pull_b)])
    } else {
        let name = host::rename(&shell, "Support shell")?;
        host::colour(&name, SHELL_COLOUR)?;
        (vec![name], vec![None])
    };
    let refs: Vec<&str> = final_names.iter().map(String::as_str).collect();
    host::reveal(&refs)?;
    let final_measured = measure_bodies(&final_names)?;
    for m in &final_measured {
        if m.shells != 1 {
            return Err(PluginError::Trap(format!(
                "support shell piece `{}` came out with {} closed shells instead of one solid",
                m.name, m.shells
            )));
        }
    }
    let total_shell: f64 = final_measured.iter().map(|m| m.volume).sum();
    let pieces: Vec<Value> = final_measured
        .iter()
        .zip(piece_pulls.iter())
        .map(|(m, pull)| {
            let bbox_mm = [0, 1, 2].map(|i| plan::round(m.max[i] - m.min[i]));
            let mut v = json!({
                "name": m.name,
                "volume_mm3": plan::round(m.volume),
                "shells": m.shells,
                "bbox_mm": bbox_mm,
                "bbox": {"min": m.min.map(plan::round), "max": m.max.map(plan::round)}
            });
            if let Some(p) = pull {
                v["pull"] = json!(p);
            }
            v
        })
        .collect();
    let r = plan::round;
    let name_list = final_names.join(" and ");
    let extra = if o.inserts.is_empty() { String::new() } else { format!(" and {} attached insert{}", o.inserts.len(), if o.inserts.len() == 1 { "" } else { "s" }) };
    let summary = match chosen {
        "split" => format!(
            "Made {name_list} round {body}{extra}: two form-fit halves split along {}, with {} mm clearance and a {} mm wall.",
            axis_name(chosen_split.as_ref().map(|(choice, _)| choice.world_axis).unwrap_or(2)),
            r(o.clearance), r(o.shell_wall)
        ),
        "tight" => format!(
            "Made {name_list} round {body}{extra}: a tight one-piece cradle, with {} mm clearance and a {} mm wall.",
            r(o.clearance), r(o.shell_wall)
        ),
        _ => format!(
            "Made {name_list} round {body}{extra}: a one-piece silhouette cradle, with {} mm clearance and a {} mm wall.",
            r(o.clearance), r(o.shell_wall)
        ),
    };
    let ml = total_shell / PART_MM3_PER_ML;
    Ok(json!({
        "summary": summary,
        "body": body,
        "inserts": o.inserts,
        "fit": fit_used,
        "shell_method": method_label,
        "pour_from": dir.label(),
        "base_side": world_label(dir.outward().map(|x| -x)),
        "clearance": r(o.clearance),
        "shell_wall": r(o.shell_wall),
        "base_thickness": r(o.base_thickness),
        "foot_margin": r(o.foot_margin),
        "stable_seat": if chosen == "silhouette" { json!(seat_stable) } else { Value::Null },
        "pocket_grid_mm": r(pocket_cell),
        "pocket_gap_max_mm": r(gap_max),
        "ribs": {"mode": match o.ribs { Ribs::Auto => "auto", Ribs::On => "on", Ribs::Off => "off" }, "count": ribs_added},
        "finger_notches": notches_added,
        "split_pull": chosen_split.as_ref().map(|(choice, _)| axis_name(choice.world_axis)),
        "split_plane": chosen_split.as_ref().map(|(choice, _)| split_plane_reply(dir, local_bounds, *choice)),
        "pieces": pieces,
        "filament": {
            "ml": r(ml),
            "g": r(ml * PLA_G_CM3),
            "note": "solid volume; a printed infill uses less"
        },
        "silicone_volume_mm3": r(silicone.volume),
        "notes": notes,
        "host_calls": host::calls()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_grid(lo: [f64; 3], hi: [f64; 3]) -> (Mesh, Bounds, ShapeGrid) {
        let mesh = crate::mesh::tests::cuboid(lo, hi);
        let bounds = Bounds { min: lo, max: hi };
        let grid = ShapeGrid::build(&mesh, bounds, CHECK_SLICES);
        (mesh, bounds, grid)
    }

    #[test]
    fn a_box_drops_in_and_has_a_full_height_tight_rim() {
        let (_, bounds, grid) = box_grid([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let rim = grid.tight_rim().unwrap();
        assert!((rim - bounds.max[2]).abs() <= grid.dw, "rim {rim}");
        assert!(grid.min_fill_share() > 0.95);
    }

    #[test]
    fn a_wide_base_with_a_narrow_top_locks_a_tight_pocket() {
        // A stepped shape: wide base 10 mm high, then a narrow post to 30 mm.
        let mesh = Mesh::merged(&[
            crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [30.0, 30.0, 10.0]),
            crate::mesh::tests::cuboid([10.0, 10.0, 10.0], [20.0, 20.0, 30.0]),
        ]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [30.0, 30.0, 30.0] };
        let grid = ShapeGrid::build(&mesh, bounds, CHECK_SLICES);
        let rim = grid.tight_rim().unwrap();
        assert!(rim <= 11.0 && rim >= 9.0, "rim {rim}");
        assert!(grid.min_fill_share() < LOOSE_SHARE);
    }

    #[test]
    fn a_closed_hollow_cup_keeps_its_interior_filled_for_the_checks() {
        // A closed hollow shell: outer 20 mm box with an 8 mm cavity, built from non-overlapping
        // walls so columns through the cavity see the two separate runs (bottom and top).
        let c = crate::mesh::tests::cuboid;
        let mesh = Mesh::merged(&[
            c([0.0, 0.0, 0.0], [6.0, 20.0, 20.0]),
            c([14.0, 0.0, 0.0], [20.0, 20.0, 20.0]),
            c([6.0, 0.0, 0.0], [14.0, 6.0, 20.0]),
            c([6.0, 14.0, 0.0], [14.0, 20.0, 20.0]),
            c([6.0, 6.0, 0.0], [14.0, 14.0, 6.0]),
            c([6.0, 6.0, 14.0], [14.0, 14.0, 20.0]),
        ]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 20.0, 20.0] };
        let grid = ShapeGrid::build(&mesh, bounds, CHECK_SLICES);
        assert!(grid.min_fill_share() > 0.95);
        assert!(grid.tight_rim().unwrap() > 19.0);
    }

    #[test]
    fn ring_slabs_follow_a_box_and_leave_a_pocket() {
        let mesh = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [30.0, 20.0, 10.0] };
        let slabs = ring_slabs(&mesh, 0.3, 3.0, &Pocket::build(&mesh, bounds, 0.3, 6, -0.3, 10.0));
        assert_eq!(slabs.len(), 6);
        for s in &slabs {
            assert!(!s.rings.is_empty());
            for (outer, inner) in &s.rings {
                assert!(signed_area(outer) > 0.0);
                let inner = inner.first().expect("a ring slab has an inner loop");
                assert!(signed_area(inner) > 0.0);
                assert!(signed_area(outer) > signed_area(inner));
            }
        }
        // The outer loop reaches out by about clearance + wall, the inner by about clearance.
        let mid = &slabs[3].rings[0];
        let outer_lo = mid.0.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let inner_lo = mid.1[0].iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        assert!(outer_lo < -2.5 && outer_lo > -5.0, "outer {outer_lo}");
        assert!(inner_lo <= 0.05 && inner_lo > -1.2, "inner {inner_lo}");
    }

    #[test]
    fn automatic_ribs_follow_volume_and_span_and_can_be_forced() {
        let small = Bounds { min: [0.0, 0.0, 0.0], max: [50.0, 40.0, 30.0] };
        let long = Bounds { min: [0.0, 0.0, 0.0], max: [130.0, 40.0, 30.0] };
        assert!(!ribs_on(Ribs::Auto, 40_000.0, small));
        assert!(ribs_on(Ribs::Auto, HEAVY_VOLUME_MM3, small));
        assert!(ribs_on(Ribs::Auto, 40_000.0, long));
        assert!(ribs_on(Ribs::On, 40_000.0, small));
        assert!(!ribs_on(Ribs::Off, HEAVY_VOLUME_MM3, long));
        assert_eq!(rib_count(small, true), 8);
        assert_eq!(rib_count(small, false), 0);
    }

    #[test]
    fn a_box_splits_along_the_first_clear_axis_near_its_middle() {
        // Without pads: the shell is 13.3 mm tall, and two rows of pads need 20 mm.
        let o = Options::read(&json!({"keys": false, "bolt_ears": false})).unwrap();
        let mesh = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [20.0, 16.0, 10.0]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [20.0, 16.0, 10.0] };
        let choice = choose_split(&o, &Pocket::build(&mesh, bounds, 0.3, 20, -0.3, 10.0), Direction::TOP, -3.3, 10.0).unwrap().expect("box splits");
        assert_eq!(choice.world_axis, 0);
        assert_eq!(choice.local_axis, 0);
        assert!((choice.plane - 10.0).abs() < 0.5, "plane {}", choice.plane);
        assert!(choice.balance < 0.03, "balance {}", choice.balance);
        // With them, only a split along the height has the room.
        assert_eq!(split_of(&mesh, json!({})).unwrap().unwrap().local_axis, 2);
    }

    #[test]
    fn split_pads_follow_an_off_center_plane_and_refuse_a_plane_at_the_end() {
        let o = Options::read(&json!({})).unwrap();
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [40.0, 30.0, 20.0] };
        let mesh = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [40.0, 30.0, 20.0]);
        let sp = plan_split(bounds, &o, Direction::TOP, 0, 30.0, -3.3, 20.0, &mesh).unwrap();
        assert_eq!(sp.s_local, 0);
        assert!((sp.s_mid - 30.0).abs() < 1e-9);
        assert!(sp.key_centers.iter().all(|c| (c[0] - 30.0).abs() < 1e-9));
        assert!(sp.bolt_centers.iter().all(|c| (c[0] - 30.0).abs() < 1e-9));
        assert!(sp.pads.iter().all(|p| p.lo[0] <= 30.0 && p.hi[0] >= 30.0));
        // Horizontal plane near an end: the pads would not fit on one side, so it is refused.
        let err = plan_split(bounds, &o, Direction::TOP, 2, -1.0, -3.3, 20.0, &mesh);
        assert!(err.is_err());
        let sp2 = plan_split(bounds, &o, Direction::TOP, 2, 8.0, -3.3, 20.0, &mesh).unwrap();
        assert_eq!(sp2.s_local, 2);
        assert!(sp2.key_centers.iter().all(|c| (c[2] - 8.0).abs() < 1e-9));
    }

    #[test]
    fn a_thin_fin_is_kept_in_the_pocket_and_silhouette() {
        // A 0.2 mm fin sticking 20 mm out of a 20 mm block, thinner than the old centre-column
        // grid cell: ring slabs and prisms must still reach past its tip.
        let c = crate::mesh::tests::cuboid;
        let mesh = Mesh::merged(&[c([0.0, 0.0, 0.0], [20.0, 20.0, 10.0]), c([19.0, 5.3, 2.0], [40.0, 5.5, 8.0])]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [40.0, 20.0, 10.0] };
        let slabs = ring_slabs(&mesh, 0.3, 3.0, &Pocket::build(&mesh, bounds, 0.3, 10, -0.3, 10.0));
        let mid = &slabs[5].rings[0];
        let inner_hi = mid.1[0].iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        assert!(inner_hi > 39.5, "pocket misses the fin: reaches only {inner_hi}");
        let shadow = grown_shadow_loops(&mesh, bounds, 0.3);
        let sil_hi = shadow.iter().flatten().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        assert!(sil_hi > 40.2, "silhouette misses the fin: reaches only {sil_hi}");
        let grid = ShapeGrid::build(&mesh, bounds, CHECK_SLICES);
        assert!(grid.min_fill_share() > 0.01);
    }

    #[test]
    fn a_narrow_foot_has_no_stable_silhouette_seat() {
        let c = crate::mesh::tests::cuboid;
        let (_, _, solid) = box_grid([0.0, 0.0, 0.0], [30.0, 30.0, 20.0]);
        assert!(solid.seat_stable([15.0, 15.0]));
        let mesh = Mesh::merged(&[c([12.0, 12.0, 0.0], [18.0, 18.0, 4.0]), c([0.0, 0.0, 4.0], [30.0, 30.0, 20.0])]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [30.0, 30.0, 20.0] };
        let grid = ShapeGrid::build(&mesh, bounds, CHECK_SLICES);
        assert!(!grid.seat_stable([15.0, 15.0]), "share {}", grid.seat_share());
        // A broad flat base is stable.
        let (_, _, flat) = box_grid([0.0, 0.0, 0.0], [30.0, 30.0, 10.0]);
        assert!(flat.seat_stable([15.0, 15.0]));
    }

    #[test]
    fn split_pads_anchor_to_the_shape_at_their_height() {
        // A wide base with a narrow top: key pads near the rim must sit at the top's sides, not
        // out at the whole-body box where they would float free of the shell.
        let o = Options::read(&json!({})).unwrap();
        let c = crate::mesh::tests::cuboid;
        let mesh = Mesh::merged(&[c([0.0, 0.0, 0.0], [40.0, 40.0, 10.0]), c([15.0, 15.0, 10.0], [25.0, 25.0, 20.0])]);
        let bounds = Bounds { min: [0.0, 0.0, 0.0], max: [40.0, 40.0, 20.0] };
        let sp = plan_split(bounds, &o, Direction::TOP, 0, 20.0, -3.3, 20.0, &mesh).unwrap();
        let keys: Vec<&Pad> = sp.pads.iter().filter(|p| p.lo[2] >= 10.0).collect();
        assert!(!keys.is_empty());
        for p in &keys {
            assert!(p.lo[1] > 0.0 && p.hi[1] < 40.0, "key pad y {}..{}", p.lo[1], p.hi[1]);
        }
        assert!(keys.iter().any(|p| p.lo[1] > 20.0), "positive key pad is not at the top's side");
        assert!(keys.iter().any(|p| p.hi[1] < 20.0), "negative key pad is not at the top's side");
    }

    #[test]
    fn a_large_body_keeps_a_finer_pocket_grid_and_notes_the_gap() {
        let big = Bounds { min: [0.0, 0.0, 0.0], max: [200.0, 120.0, 50.0] };
        let cell = inner_cell(&big, 0.3);
        assert!(cell <= 0.4, "inner cell {cell}");
        let gap_max = 0.3 + (outline::LAYER_PAD_CELLS + 2.0) * cell;
        assert!(gap_max < 1.3, "gap bound {gap_max}");
        let small = Bounds { min: [0.0, 0.0, 0.0], max: [30.0, 20.0, 10.0] };
        assert!(inner_cell(&small, 0.3) < 0.3);
    }

    /// A solid of revolution about z from its outline (radius, height), base first, whose first
    /// and last points lie on the axis or close the body with flat ends.
    fn turned(outline: &[(f64, f64)], sides: usize) -> Mesh {
        let mut points = Vec::new();
        for &(r, z) in outline {
            points.extend((0..sides).map(|k| {
                let a = k as f64 / sides as f64 * std::f64::consts::TAU;
                [r * a.cos(), r * a.sin(), z]
            }));
        }
        let mut triangles = Vec::new();
        for ring in 0..outline.len() - 1 {
            for k in 0..sides {
                let (a, b) = (ring * sides + k, ring * sides + (k + 1) % sides);
                triangles.extend([[a, b, b + sides], [a, b + sides, a + sides]]);
            }
        }
        let top = (outline.len() - 1) * sides;
        for k in 1..sides - 1 {
            triangles.extend([[0, k + 1, k], [top, top + k, top + k + 1]]);
        }
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    fn box_of(mesh: &Mesh) -> Bounds {
        let (min, max) = mesh.bounds();
        Bounds { min, max }
    }

    /// The split chosen for a standard shell round `mesh`.
    fn split_of(mesh: &Mesh, params: Value) -> Result<Result<SplitChoice, [NoSplit; 3]>, PluginError> {
        let o = Options::read(&params).unwrap();
        let b = box_of(mesh);
        let floor_top = b.min[2] - o.clearance;
        let pocket = Pocket::build(mesh, b, o.clearance, o.outline_density.slabs(), floor_top, b.max[2]);
        choose_split(&o, &pocket, Direction::TOP, floor_top - o.base_thickness, b.max[2])
    }

    #[test]
    fn the_extent_in_a_window_is_the_wall_there_not_a_flat_faces_far_corner() {
        // A hexagon 140 mm across corners: its right side at y is at x = 70 - |y| / sqrt(3).
        let hexagon = turned(&[(70.0, 0.0), (70.0, 40.0)], 6);
        for y in [0.0f64, 12.0, 30.0, 50.0] {
            let (lo, hi) = material_extent(&hexagon, 2, 1, 0, (-3.0, 39.8), (y - 1.25, y + 1.25)).unwrap();
            let nearest = (y - 1.25).max(0.0);
            let wall = 70.0 - nearest / 3.0f64.sqrt();
            assert!((hi - wall).abs() < 1e-9 && (lo + wall).abs() < 1e-9, "at y {y}: {lo}..{hi}, the wall is at {wall}");
        }
        assert!(material_extent(&hexagon, 2, 1, 0, (0.0, 40.0), (61.0, 63.0)).is_none(), "beside the hexagon");
    }

    #[test]
    fn the_extent_in_a_window_does_not_reach_along_a_flat_step_partway_up() {
        // The step's top at z = 15 lies inside the window's height; the narrow drum above it.
        let stepped = turned(&[(70.0, 0.0), (70.0, 15.0), (30.0, 15.0), (30.0, 45.0)], 6);
        let (_, hi) = material_extent(&stepped, 2, 1, 0, (10.0, 40.0), (28.75, 31.25)).unwrap();
        assert!((hi - (70.0 - 28.75 / 3.0f64.sqrt())).abs() < 1e-9, "{hi}");
        let (_, above) = material_extent(&stepped, 2, 1, 0, (15.5, 40.0), (-1.25, 1.25)).unwrap();
        assert!((above - 30.0).abs() < 1e-9, "{above}");
    }

    #[test]
    fn round_bottomed_pots_split_down_the_middle_at_every_size() {
        // Each ring of facets is turned a little against the one below, as in SolidCraft's own
        // meshes, so slices that should be alike differ by a cell. A check whose tolerance was
        // under one cell refused all of these from 140 mm up.
        for d in [100.0f64, 130.0, 140.0, 150.0, 160.0, 220.0] {
            let (r, sides) = (d / 2.0, 48);
            let mut outline: Vec<(f64, f64)> = (1..=16)
                .map(|k| k as f64 / 16.0 * std::f64::consts::FRAC_PI_2)
                .map(|a| (r * a.sin(), r - r * a.cos()))
                .collect();
            outline.push((r, 0.65 * d));
            let mut pot = turned(&outline, sides);
            for (k, p) in pot.points.iter_mut().enumerate() {
                let (sin, cos) = ((k / sides) as f64 * 0.37 * std::f64::consts::TAU / sides as f64).sin_cos();
                *p = [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos, p[2]];
            }
            let c = split_of(&pot, json!({})).unwrap().unwrap_or_else(|why| panic!("a {d} mm pot splits: {why:?}"));
            assert!(c.local_axis < 2 && c.balance < 0.02, "{d} mm: axis {} at {}", c.local_axis, c.plane);
        }
    }

    #[test]
    fn a_waist_locks_a_split_along_the_height_even_with_the_plane_below_it() {
        // Wide foot, waist, wide head: no flat plane lets the head out of the upper half's waist,
        // though every slice is no wider than the foot's.
        let spool = turned(&[(14.0, 0.0), (14.0, 8.0), (7.0, 16.0), (7.0, 22.0), (12.0, 28.0), (12.0, 36.0)], 40);
        assert!(split_of(&spool, json!({"split_pull": "Z"})).is_err());
        assert_eq!(split_of(&spool, json!({})).unwrap().map(|c| c.local_axis), Ok(0));
        // Two cones base to base only come apart where they are widest.
        let double = turned(&[(4.0, 0.0), (15.0, 20.0), (4.0, 40.0)], 40);
        let c = split_of(&double, json!({"split_pull": "Z"})).unwrap().unwrap();
        assert!((c.plane - 20.0).abs() < 2.5, "plane {}", c.plane);
    }

    #[test]
    fn lips_across_the_pull_lock_that_axis_and_not_the_height() {
        // A C with lips, in plan: along x the lips hold the pocket's core, whatever the plane;
        // upward nothing does.
        let c = crate::mesh::tests::cuboid;
        let u = Mesh::merged(&[
            c([0.0, 0.0, 0.0], [60.0, 12.0, 30.0]),
            c([0.0, 12.0, 0.0], [12.0, 48.0, 30.0]),
            c([0.0, 48.0, 0.0], [60.0, 60.0, 30.0]),
            c([48.0, 12.0, 0.0], [60.0, 22.0, 30.0]),
            c([48.0, 38.0, 0.0], [60.0, 48.0, 30.0]),
        ]);
        assert!(split_of(&u, json!({"split_pull": "X"})).is_err());
        assert!(split_of(&u, json!({"split_pull": "Z"})).unwrap().is_ok());
    }

    /// How far point `p` is inside the closed `ring` (negative outside).
    fn depth_in(p: (f64, f64), ring: &[(f64, f64)]) -> f64 {
        let d = (0..ring.len())
            .map(|k| {
                let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                let (u, v) = (b.0 - a.0, b.1 - a.1);
                let t = (((p.0 - a.0) * u + (p.1 - a.1) * v) / (u * u + v * v)).clamp(0.0, 1.0);
                (p.0 - a.0 - t * u).hypot(p.1 - a.1 - t * v)
            })
            .fold(f64::INFINITY, f64::min);
        if point_in_poly(p, ring) { d } else { -d }
    }

    #[test]
    fn rings_reach_their_neighbours_round_a_ball_of_any_size() {
        // Near a ball's poles the outline grows by more than the wall from one slab to the next,
        // so each ring must reach out past the holes above and below it or the shell falls apart.
        for d in [40.0f64, 100.0, 130.0, 200.0] {
            let r = d / 2.0;
            let outline: Vec<(f64, f64)> = (1..32)
                .map(|k| k as f64 / 32.0 * std::f64::consts::PI)
                .map(|a| (r * a.sin(), r - r * a.cos()))
                .collect();
            let mesh = turned(&outline, 48);
            let b = box_of(&mesh);
            let wall = if d < 50.0 { 2.0 } else { 3.0 };
            let slabs = ring_slabs(&mesh, 0.3, wall, &Pocket::build(&mesh, b, 0.3, 20, b.min[2] - 0.3, b.max[2]));
            for (k, pair) in slabs.windows(2).enumerate() {
                for (ring, next) in [(&pair[0], &pair[1]), (&pair[1], &pair[0])] {
                    let hole = &next.rings[0].1[0];
                    let least = hole.iter().map(|&p| depth_in(p, &ring.rings[0].0)).fold(f64::INFINITY, f64::min);
                    assert!(least >= 0.5, "{d} mm ball, rings {k} and {}: overlap {least:.2} mm", k + 1);
                }
            }
        }
    }

    #[test]
    fn two_prongs_in_one_wall_each_get_their_hole() {
        // Two 17.5 mm prongs 5 mm apart on a plate: their walls run into one outline.
        let c = crate::mesh::tests::cuboid;
        let mesh = Mesh::merged(&[
            c([0.0, 0.0, 0.0], [40.0, 20.0, 8.0]),
            c([0.0, 0.0, 8.0], [17.5, 20.0, 28.0]),
            c([22.5, 0.0, 8.0], [40.0, 20.0, 28.0]),
        ]);
        let slabs = ring_slabs(&mesh, 0.3, 3.0, &Pocket::build(&mesh, box_of(&mesh), 0.3, 20, -0.3, 28.0));
        let top = &slabs[19].rings;
        assert_eq!((top.len(), top[0].1.len()), (1, 2));
        for prong in [(8.75, 10.0), (31.25, 10.0)] {
            assert!(top[0].1.iter().any(|hole| point_in_poly(prong, hole)), "no hole for the prong at {prong:?}");
        }
        assert_eq!(sketch_lines(top), 3);
    }

    #[test]
    fn a_post_inside_a_tray_adds_no_wall_or_hole_of_its_own() {
        // The shell goes round the tray; what stands in its hollow is no business of the wall's.
        let c = crate::mesh::tests::cuboid;
        let mesh = Mesh::merged(&[
            c([0.0, 0.0, 0.0], [60.0, 60.0, 4.0]),
            c([0.0, 0.0, 4.0], [60.0, 4.0, 24.0]),
            c([0.0, 56.0, 4.0], [60.0, 60.0, 24.0]),
            c([0.0, 4.0, 4.0], [4.0, 56.0, 24.0]),
            c([56.0, 4.0, 4.0], [60.0, 56.0, 24.0]),
            c([28.0, 28.0, 4.0], [32.0, 32.0, 24.0]),
        ]);
        let slabs = ring_slabs(&mesh, 0.3, 3.0, &Pocket::build(&mesh, box_of(&mesh), 0.3, 20, -0.3, 24.0));
        for (k, slab) in slabs.iter().enumerate() {
            let holes: Vec<usize> = slab.rings.iter().map(|(_, holes)| holes.len()).collect();
            assert_eq!(holes, [1], "slab {k}");
        }
    }

    #[test]
    fn both_legs_of_an_arch_and_a_rod_in_a_tube_keep_the_right_holes() {
        // Under the bridge, the ring that also reaches round the bridge runs into one outline
        // for both legs; each leg must still get its own hole.
        let c = crate::mesh::tests::cuboid;
        let slabs_of = |mesh: &Mesh, rim: f64| ring_slabs(mesh, 0.3, 3.0, &Pocket::build(mesh, box_of(mesh), 0.3, 20, -0.3, rim));
        let arch = Mesh::merged(&[
            c([-20.0, 0.0, 0.0], [-12.0, 10.0, 80.0]),
            c([12.0, 0.0, 0.0], [20.0, 10.0, 80.0]),
            c([-20.0, 0.0, 80.0], [20.0, 10.0, 100.0]),
        ]);
        for (k, slab) in slabs_of(&arch, 100.0).iter().enumerate().filter(|(_, s)| s.w1 < 79.0) {
            for leg in [(-16.0, 5.0), (16.0, 5.0)] {
                let held = slab.rings.iter().any(|(_, holes)| holes.iter().any(|h| point_in_poly(leg, h)));
                assert!(held, "slab {k}: no hole for the leg at {leg:?}");
            }
        }
        // A rod in a square tube's bore, only part of the way up: one hole, the tube's, throughout.
        let tube = Mesh::merged(&[
            c([0.0, 0.0, 0.0], [40.0, 6.0, 40.0]),
            c([0.0, 34.0, 0.0], [40.0, 40.0, 40.0]),
            c([0.0, 6.0, 0.0], [6.0, 34.0, 40.0]),
            c([34.0, 6.0, 0.0], [40.0, 34.0, 40.0]),
            c([18.0, 18.0, 10.0], [22.0, 22.0, 30.0]),
        ]);
        for (k, slab) in slabs_of(&tube, 40.0).iter().enumerate() {
            assert_eq!(slab.rings.iter().map(|(_, h)| h.len()).collect::<Vec<_>>(), [1], "slab {k}");
        }
    }

    #[test]
    fn what_the_split_check_calls_open_is_inside_the_hole_that_is_cut() {
        // The hole is traced and simplified, which cuts corners; every cell the check lets the
        // silicone pass through must still lie inside it, on slopes of any angle.
        for turn in 0..24 {
            let a = turn as f64 * 0.0655;
            let mut mesh = crate::mesh::tests::cuboid([-22.0, -9.0, 0.0], [22.0, 9.0, 12.0]);
            for p in &mut mesh.points {
                *p = [p[0] * a.cos() - p[1] * a.sin(), p[0] * a.sin() + p[1] * a.cos(), p[2]];
            }
            let pocket = Pocket::build(&mesh, box_of(&mesh), 0.3, 6, -0.3, 12.0);
            let g = &pocket.grid;
            let loops = g.trace(&pocket.holes[3]);
            let open = pocket.open(&pocket.holes[3]);
            let mut worst = 0.0f64;
            for c in (0..open.len()).filter(|&c| open[c]) {
                let (i, j) = ((c / g.ny) as f64, (c % g.ny) as f64);
                for (di, dj) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    let p = (g.u0 + (i + di) * g.cell, g.v0 + (j + dj) * g.cell);
                    let d = loops.iter().map(|l| depth_in(p, l)).fold(f64::NEG_INFINITY, f64::max);
                    worst = worst.min(d);
                }
            }
            assert!(worst > -1e-6, "turned {a:.2} rad: an open cell reaches {:.3} mm past the hole", -worst);
        }
    }

    #[test]
    fn a_split_plane_is_found_in_a_gap_narrower_than_the_search_step() {
        // A wide foot 1 mm high under a drum: 8% of the height is at 1.52 mm and the foot stops
        // the lower half at 1.63 mm. The steps on either side are at 1.42 and 1.64 mm.
        let mesh = turned(&[(10.0, 0.0), (10.0, 1.0), (8.0, 1.0), (8.0, 19.0)], 48);
        let c = split_of(&mesh, json!({"split_pull": "Z"})).unwrap().unwrap();
        assert!(c.plane >= 1.52 && c.plane <= 1.63, "plane {}", c.plane);
    }

    #[test]
    fn a_split_the_pads_have_no_room_for_says_so_and_works_without_them() {
        // Only a plane right above the foot frees the halves, too near the base for large keys.
        let mesh = turned(&[(10.0, 0.0), (10.0, 1.0), (8.0, 1.0), (8.0, 19.0)], 48);
        let e = split_of(&mesh, json!({"split_pull": "Z", "key_diameter": 10.0})).unwrap_err();
        assert!(format!("{e:?}").contains("too close to an end"), "{e:?}");
        let bare = json!({"split_pull": "Z", "key_diameter": 10.0, "keys": false, "bolt_ears": false});
        assert!(split_of(&mesh, bare).unwrap().is_ok());
        // A shell too short for the pads still splits when there are none.
        let low = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [40.0, 30.0, 6.0]);
        let plan = |params: Value| {
            let o = Options::read(&params).unwrap();
            plan_split(box_of(&low), &o, Direction::TOP, 0, 20.0, -3.3, 6.0, &low).map(|p| p.pads.len())
        };
        assert!(plan(json!({})).is_err());
        assert_eq!(plan(json!({"keys": false, "bolt_ears": false})).unwrap(), 0);
    }

    #[test]
    fn a_split_across_goes_off_centre_where_only_that_frees_the_halves() {
        // A T in plan: a crossbar 12 mm deep, then a narrow stem. The half on the crossbar's side
        // can't have any of the walls beside the stem.
        let c = crate::mesh::tests::cuboid;
        let t = Mesh::merged(&[c([0.0, 0.0, 0.0], [12.0, 40.0, 30.0]), c([12.0, 10.0, 0.0], [60.0, 30.0, 30.0])]);
        let x = split_of(&t, json!({"split_pull": "X"})).unwrap().unwrap();
        assert!(x.plane > 10.0 && x.plane < 13.0, "plane {}", x.plane);
    }

    #[test]
    fn a_one_piece_rim_comes_down_below_a_ring_that_would_close_over_a_step() {
        // A base 100.05 mm high under a thin tower: the height slices put the rim 8 mm too high,
        // and the ring above the step would cover the base.
        let c = crate::mesh::tests::cuboid;
        let mesh = Mesh::merged(&[c([0.0, 0.0, 0.0], [12.0, 12.0, 100.05]), c([4.0, 4.0, 100.05], [8.0, 8.0, 400.0])]);
        let b = box_of(&mesh);
        let grid = ShapeGrid::build(&mesh, b, 24);
        let to = |rim: f64| Pocket::build(&mesh, b, 0.3, 20, -0.3, rim);
        assert!(grid.tight_rim().unwrap() > 105.0);
        assert_eq!(to(grid.tight_rim().unwrap()).first_ring_over_the_silicone(), Some(19));
        let (rim, pocket) = grid.tight_pocket(to).unwrap();
        assert!(rim > 100.0 && rim < 103.0, "rim {rim}");
        assert_eq!(pocket.first_ring_over_the_silicone(), None);
        // Straight walls keep their full height.
        let plain = c([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let grid = ShapeGrid::build(&plain, box_of(&plain), 24);
        let (rim, _) = grid.tight_pocket(|rim| Pocket::build(&plain, box_of(&plain), 0.3, 20, -0.3, rim)).unwrap();
        assert_eq!(Some(rim), grid.tight_rim());
    }

    #[test]
    fn an_axis_without_height_for_the_pads_leaves_the_split_to_another() {
        // A disc under a pin: X and Y are better balanced, but two rows of pads need 20 mm.
        let mesh = turned(&[(8.0, 0.0), (8.0, 3.0), (4.0, 3.0), (4.0, 16.0)], 48);
        assert_eq!(split_of(&mesh, json!({})).unwrap().unwrap().local_axis, 2);
        assert!(split_of(&mesh, json!({"keys": false, "bolt_ears": false})).unwrap().unwrap().local_axis < 2);
    }

    #[test]
    fn a_refused_split_names_what_is_in_the_way() {
        let c = crate::mesh::tests::cuboid;
        let lips = Mesh::merged(&[
            c([0.0, 0.0, 0.0], [60.0, 12.0, 5.0]),
            c([0.0, 12.0, 0.0], [12.0, 48.0, 5.0]),
            c([0.0, 48.0, 0.0], [60.0, 60.0, 5.0]),
            c([48.0, 12.0, 0.0], [60.0, 22.0, 5.0]),
            c([48.0, 38.0, 0.0], [60.0, 48.0, 5.0]),
        ]);
        let why = split_of(&lips, json!({})).unwrap().unwrap_err();
        assert!(why[0] == NoSplit::Locks && matches!(why[2], NoSplit::Pads { .. }), "{why:?}");
        assert!(no_split_reasons(Direction::TOP, why).unwrap().ends_with("along Z there is no room for the key and bolt pads"));
        assert!(split_of(&lips, json!({"keys": false, "bolt_ears": false})).unwrap().is_ok());
        assert_eq!(no_split_reasons(Direction::TOP, [NoSplit::Locks; 3]), None);

        // Only a plane at 1-2 mm of 40 frees the halves; in the T, only one in the 5 mm crossbar.
        let foot = turned(&[(14.0, 0.0), (14.0, 1.0), (8.0, 1.0), (8.0, 40.0)], 48);
        let e = split_of(&foot, json!({"split_pull": "Z"})).unwrap_err();
        assert!(format!("{e:?}").contains("within 8% of an end"), "{e:?}");
        let tee = Mesh::merged(&[c([0.0, 0.0, 0.0], [5.0, 40.0, 30.0]), c([5.0, 10.0, 0.0], [100.0, 30.0, 30.0])]);
        let e = split_of(&tee, json!({"split_pull": "X"})).unwrap_err();
        assert!(format!("{e:?}").contains("within 8% of an end"), "{e:?}");
    }

    #[test]
    fn a_split_asks_for_the_height_of_the_pads_it_has() {
        let c = crate::mesh::tests::cuboid;
        let pads = |size: [f64; 3], params: Value| {
            let mesh = c([0.0; 3], size);
            let o = Options::read(&params).unwrap();
            let choice = split_of(&mesh, params)?.unwrap();
            plan_split(box_of(&mesh), &o, Direction::TOP, choice.world_axis, choice.plane, -3.3, size[2], &mesh).map(|p| p.pads.len())
        };
        assert_eq!(pads([40.0, 30.0, 12.0], json!({"split_pull": "X", "bolt_ears": false})).unwrap(), 2);
        assert_eq!(pads([40.0, 30.0, 12.0], json!({"split_pull": "X", "keys": false})).unwrap(), 2);
        assert!(pads([40.0, 30.0, 12.0], json!({"split_pull": "X"})).is_err());
        assert_eq!(pads([20.0, 20.0, 7.0], json!({"split_pull": "Z"})).unwrap(), 4);
        // 9.4 mm in all: enough for a row of bolts, not for keys, which stay further from the rim.
        assert_eq!(pads([20.0, 20.0, 6.1], json!({"split_pull": "X", "keys": false})).unwrap(), 2);
        assert!(pads([20.0, 20.0, 6.1], json!({"split_pull": "X", "bolt_ears": false})).is_err());
    }

    #[test]
    fn the_extent_in_a_window_follows_the_other_outlines_of_issue_69() {
        // Each outline's right side at y, 2.5 mm wide windows, as the ribs use it.
        let octagon = turned(&[(75.0, 0.0), (75.0, 40.0)], 8);
        let square = turned(&[(80.0, 0.0), (80.0, 40.0)], 4);
        let slope = std::f64::consts::FRAC_PI_8.tan();
        for y in [0.0f64, 10.0, 20.0] {
            let nearest = (y - 1.25).max(0.0);
            let hi = |m: &Mesh| material_extent(m, 2, 1, 0, (-3.0, 39.8), (y - 1.25, y + 1.25)).unwrap().1;
            assert!((hi(&octagon) - (75.0 - nearest * slope)).abs() < 1e-9, "octagon at {y}: {}", hi(&octagon));
            assert!((hi(&square) - (80.0 - nearest)).abs() < 1e-9, "turned square at {y}: {}", hi(&square));
        }
        // A trapezoid 180 mm wide at y = 0 and 100 mm at y = 80.
        let mut trapezoid = crate::mesh::tests::cuboid([-90.0, 0.0, 0.0], [90.0, 80.0, 40.0]);
        for p in trapezoid.points.iter_mut().filter(|p| p[1] > 40.0) {
            p[0] *= 50.0 / 90.0;
        }
        let (lo, hi) = material_extent(&trapezoid, 2, 1, 0, (-3.0, 39.8), (40.0, 42.5)).unwrap();
        assert!((hi - 70.0).abs() < 1e-9 && (lo + 70.0).abs() < 1e-9, "{lo}..{hi}");
        // A round tray 250 mm across with 6 mm walls: the rim is a flat ring.
        let tray = turned(&[(125.0, 0.0), (125.0, 30.0), (119.0, 30.0), (119.0, 6.0)], 96);
        let (_, hi) = material_extent(&tray, 2, 1, 0, (-3.0, 29.8), (58.75, 61.25)).unwrap();
        let round = (125.0f64 * 125.0 - 58.75 * 58.75).sqrt();
        assert!(hi <= round + 1e-9 && hi > round - 0.1, "{hi}, the circle is at {round}");
    }

    /// Boxes, each from a corner with a size, as one mesh.
    fn boxes_of(boxes: &[([f64; 3], [f64; 3])]) -> Mesh {
        let solids: Vec<Mesh> = boxes.iter().map(|&(at, size)| crate::mesh::tests::cuboid(at, [0, 1, 2].map(|i| at[i] + size[i]))).collect();
        Mesh::merged(&solids)
    }

    /// The pads of the split a standard shell round `mesh` gets.
    fn pads_of(mesh: &Mesh, params: Value) -> Vec<Pad> {
        let choice = split_of(mesh, params.clone()).unwrap().unwrap();
        let (o, b) = (Options::read(&params).unwrap(), box_of(mesh));
        let bottom = b.min[2] - o.clearance - o.base_thickness;
        plan_split(b, &o, Direction::TOP, choice.world_axis, choice.plane, bottom, b.max[2], mesh).unwrap().pads
    }

    #[test]
    fn pads_of_a_split_along_the_height_stay_clear_of_the_wider_part_the_halves_pass() {
        // Issue #79: a ring is over 5 mm high here, so the plane lies well above the base (or
        // below the plate), where only the pins or the tower are near it.
        let four_pins = [([0.0, 0.0, 0.0], [60.0, 60.0, 10.5]), ([5.0, 26.0, 0.0], [8.0, 8.0, 110.0]), ([47.0, 26.0, 0.0], [8.0, 8.0, 110.0]), ([26.0, 5.0, 0.0], [8.0, 8.0, 110.0]), ([26.0, 47.0, 0.0], [8.0, 8.0, 110.0])];
        let two_pins = [([0.0, 0.0, 105.0], [40.0, 20.0, 5.0]), ([5.0, 7.0, 0.0], [6.0, 6.0, 110.0]), ([29.0, 7.0, 0.0], [6.0, 6.0, 110.0])];
        let tower = [([0.0, 0.0, 0.0], [20.0, 20.0, 10.5]), ([6.0, 6.0, 0.0], [8.0, 8.0, 110.0])];
        let wider = [([0.0, 0.0, 0.0], [60.0, 60.0, 10.5]), ([24.0, 24.0, 0.0], [12.0, 12.0, 110.0])];
        for (name, boxes) in [("four pins", &four_pins[..]), ("two pins", &two_pins[..]), ("tower", &tower[..]), ("wider base", &wider[..])] {
            let mesh = boxes_of(boxes);
            let b = box_of(&mesh);
            let pads = pads_of(&mesh, json!({"fit": "split", "split_pull": "Z"}));
            assert_eq!(pads.len(), 4, "{name}");
            for p in &pads {
                let beside = (0..2).any(|i| p.hi[i] < b.min[i] || p.lo[i] > b.max[i]);
                assert!(beside, "{name}: the pad {:?}..{:?} is in the way of the silicone", p.lo, p.hi);
            }
        }
    }

    #[test]
    fn pads_of_a_split_across_reach_the_wall_of_a_ring_that_also_holds_a_wider_step() {
        // The top ring is 20 mm high and holds the step at 387 mm, 3 mm under the key pads.
        let mesh = boxes_of(&[([0.0, 0.0, 0.0], [60.0, 60.0, 387.0]), ([0.0, 25.0, 0.0], [60.0, 10.0, 400.0])]);
        // At high density the step lies half a millimetre under the top ring, whose pocket is
        // grown upward too and still makes room for it.
        for density in ["standard", "high"] {
            let pads = pads_of(&mesh, json!({"fit": "split", "split_pull": "X", "outline_density": density}));
            let keys: Vec<&Pad> = pads.iter().filter(|p| p.lo[2] > 300.0).collect();
            assert_eq!(keys.len(), 2);
            for p in keys {
                // The wall is 0.3 to 3.3 mm outside the 60 mm step.
                let gap = (p.lo[1] - 60.0).max(-p.hi[1]);
                assert!(gap > 0.3 && gap < 3.3, "{density}: the key pad {:?}..{:?} does not start in the wall", p.lo, p.hi);
            }
        }
    }

    #[test]
    fn a_split_that_leaves_more_than_two_pieces_is_refused() {
        let piece = |name: &str| name.to_string();
        let halves = one_piece_each(vec![piece("a")], vec![piece("b")]).unwrap();
        assert_eq!(halves, ("a".to_string(), "b".to_string()));
        for (neg, pos) in [(vec![piece("a"), piece("c")], vec![piece("b")]), (vec![piece("a")], vec![piece("b"), piece("c")])] {
            let err = one_piece_each(neg, pos).unwrap_err().to_string();
            assert!(err.contains("a loose piece beside"), "{err}");
        }
    }

    #[test]
    fn pads_keep_the_clearance_from_silicone_beside_above_and_below_them() {
        type Boxes = Vec<([f64; 3], [f64; 3])>;
        let shapes: [(&str, Boxes, Value); 3] = [
            // A step 0.05 mm beside where the pad ends.
            ("beside", vec![([0.0; 3], [60.0, 20.0, 30.0]), ([36.05, 0.0, 0.0], [23.95, 40.0, 30.0])], json!({"fit": "split", "split_pull": "Z"})),
            ("beside, off centre", vec![([0.0; 3], [68.0, 20.0, 10.5]), ([0.0; 3], [60.0, 20.0, 110.0]), ([40.05, 0.0, 0.0], [19.95, 40.0, 110.0])], json!({"fit": "split", "split_pull": "Z", "bolt_ears": false})),
            // A step 0.05 mm under the key pad.
            ("below", vec![([0.0; 3], [60.0, 60.0, 90.45]), ([0.0, 25.0, 0.0], [60.0, 10.0, 100.0])], json!({"fit": "split", "split_pull": "X"})),
        ];
        for (name, boxes, params) in shapes {
            let mesh = boxes_of(&boxes);
            for p in pads_of(&mesh, params) {
                for (at, size) in &boxes {
                    let gap = (0..3).map(|i| (at[i] - p.hi[i]).max(p.lo[i] - at[i] - size[i]).max(0.0).powi(2)).sum::<f64>().sqrt();
                    assert!(gap >= 0.3 - 1e-9, "{name}: {gap} mm between the pad {:?}..{:?} and the silicone", p.lo, p.hi);
                }
            }
        }
    }

    #[test]
    fn pads_of_a_split_across_slide_off_past_all_the_silicone_at_their_height() {
        // The rings are 8 mm high here: the one over the 60 mm wide part lets the slightly higher
        // blocks beside the pads through, and so must the pads.
        for dip in [23.6, 20.0] {
            let mut boxes = vec![([0.0; 3], [60.0, 60.0, 150.0]), ([0.0, 25.0, 0.0], [60.0, 10.0, 160.0])];
            boxes.extend([([0.0; 3], [dip, 60.0, 151.4]), ([40.0, 0.0, 0.0], [20.0, 60.0, 151.4])]);
            let pads = pads_of(&boxes_of(&boxes), json!({"fit": "split", "split_pull": "X"}));
            assert_eq!(pads.len(), 4);
            for p in pads {
                // Both halves of a pad together sweep all of X.
                for (at, size) in &boxes {
                    let gap = (1..3).map(|i| (at[i] - p.hi[i]).max(p.lo[i] - at[i] - size[i])).fold(f64::NEG_INFINITY, f64::max);
                    assert!(gap >= 0.3 - 1e-9, "dip from {dip}: {gap} mm between the path of {:?}..{:?} and the silicone", p.lo, p.hi);
                }
            }
        }
    }

    #[test]
    fn a_pad_starts_at_the_wall_that_stands_for_most_of_its_height() {
        // 40 mm wide up to z 3, 10 mm above. The ring over the step is built round the wide part.
        let mesh = boxes_of(&[([0.0, -20.0, 0.0], [40.0, 40.0, 3.0]), ([0.0, -5.0, 0.0], [40.0, 10.0, 20.0])]);
        let side = |bands: &[(f64, f64)], sign: f64| wall_side(&mesh, bands, 0.5, (0.0, 10.0), 0, 1, (14.0, 26.0), sign).unwrap();
        for sign in [-1.0, 1.0] {
            assert_eq!(side(&[(0.0, 4.0), (4.0, 12.0)], sign), sign * 5.0);
            assert_eq!(side(&[(0.0, 6.0), (6.0, 12.0)], sign), sign * 20.0);
        }
    }

    #[test]
    fn finger_notches_keep_off_the_pads_of_the_split() {
        // A cap on a stem, split along the height just under the cap: the key pads reach up into
        // the notches' height, in the middle of the long sides.
        let mesh = boxes_of(&[([0.0, 0.0, 36.0], [60.0, 40.0, 4.0]), ([24.0, 14.0, 0.0], [12.0, 12.0, 40.0])]);
        let pads = pads_of(&mesh, json!({"fit": "split", "split_pull": "Z"}));
        assert!(pads.iter().any(|p| p.hi[2] > 37.0), "the pads do not reach the notches");
        let (o, b) = (Options::read(&json!({})).unwrap(), box_of(&mesh));
        let slabs = ring_slabs(&mesh, o.clearance, o.shell_wall, &Pocket::build(&mesh, b, o.clearance, 20, -0.3, 40.0));
        let walls: Vec<Wall> = slabs.iter().map(|s| (s.w0, s.w1, &s.rings[..])).collect();
        let cuts = plan_notches(&walls, &pads, &o, 1.0, 1);
        assert_eq!(cuts.len(), 2);
        for c in cuts {
            for p in pads.iter().filter(|p| p.lo[1] < c.end && p.hi[1] > c.start) {
                assert!(c.along + c.radius <= p.lo[0] || c.along - c.radius >= p.hi[0], "the notch at {} is on the pad {:?}..{:?}", c.along, p.lo, p.hi);
            }
        }
    }

    #[test]
    fn a_seat_on_large_feet_is_judged_to_better_than_a_grid_cell() {
        // The grid has cells of 3.75 mm here; the line between two feet is x + y = 800.
        let foot = |x: f64, y: f64| ([x, y, 0.0], [200.0, 200.0, 10.0]);
        let mesh = boxes_of(&[foot(0.0, 0.0), foot(400.0, 0.0), foot(0.0, 400.0), ([0.0, 0.0, 10.0], [600.0, 600.0, 10.0])]);
        let grid = ShapeGrid::build(&mesh, box_of(&mesh), CHECK_SLICES);
        assert!(!grid.seat_stable([401.0, 401.0]));
        assert!(grid.seat_stable([399.0, 399.0]));
    }

    #[test]
    fn a_seat_on_separate_feet_needs_the_centre_of_mass_between_them() {
        // Issue #78: a plate on three corner feet, with a block over the corner that has none.
        let mesh = boxes_of(&[([0.0, 0.0, 0.0], [20.0, 20.0, 1.0]), ([40.0, 0.0, 0.0], [20.0, 20.0, 1.0]), ([0.0, 40.0, 0.0], [20.0, 20.0, 1.0]), ([0.0, 0.0, 1.0], [60.0, 60.0, 1.0]), ([40.0, 40.0, 2.0], [20.0, 20.0, 18.0])]);
        let grid = ShapeGrid::build(&mesh, box_of(&mesh), CHECK_SLICES);
        assert!(!grid.seat_stable([41.33, 41.33]), "it tips over the line between two feet, x + y = 80");
        assert!(grid.seat_stable([35.0, 35.0]), "between the feet, over no foot");
        assert!(grid.seat_stable([10.0, 10.0]));
    }

    /// The rings a standard shell round `mesh` is built from, and the notches cut in them.
    fn notched(mesh: &Mesh, notch_axis: usize) -> (Vec<RingSlab>, Vec<Notch>) {
        let (o, b) = (Options::read(&json!({})).unwrap(), box_of(mesh));
        let slabs = ring_slabs(mesh, o.clearance, o.shell_wall, &Pocket::build(mesh, b, o.clearance, 20, b.min[2] - o.clearance, b.max[2]));
        let walls: Vec<Wall> = slabs.iter().map(|s| (s.w0, s.w1, &s.rings[..])).collect();
        let cuts = plan_notches(&walls, &[], &o, 1.0, notch_axis);
        (slabs, cuts)
    }

    /// Both notches go from outside the wall into the pocket at the rim, and not on into the wall
    /// across the pocket.
    fn assert_open(name: &str, mesh: &Mesh, notch_axis: usize) -> Vec<Notch> {
        let (slabs, cuts) = notched(mesh, notch_axis);
        assert_eq!(cuts.len(), 2, "{name}");
        let rings = &slabs.last().unwrap().rings;
        let [out_lo, in_lo, ..] = wall_row(rings, 1 - notch_axis, cuts[0].along).unwrap_or_else(|| panic!("{name}: no wall at the low notch"));
        assert!(cuts[0].start < out_lo && cuts[0].end > in_lo, "{name}: {}..{} through {out_lo}..{in_lo}", cuts[0].start, cuts[0].end);
        let [.., in_hi, out_hi] = wall_row(rings, 1 - notch_axis, cuts[1].along).unwrap();
        assert!(cuts[1].end > out_hi && cuts[1].start < in_hi, "{name}: {}..{} through {in_hi}..{out_hi}", cuts[1].start, cuts[1].end);
        for k in -3..=3 {
            let Some([_, in_lo, in_hi, _]) = wall_row(rings, 1 - notch_axis, cuts[0].along + k as f64) else { continue };
            assert!(cuts[0].end <= in_hi + 0.3 && cuts[1].start >= in_lo - 0.3, "{name}: a notch goes on into the wall across, {k} mm along");
        }
        cuts
    }

    #[test]
    fn finger_notches_open_the_rim_of_any_outline() {
        // A right-angled prism (issue #78), whose sloping side is at y = 100 - x.
        let c = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [100.0, 100.0, 10.0]);
        let points: Vec<[f64; 3]> = c.points.iter().map(|p| if p[0] > 50.0 && p[1] > 50.0 { [50.0, 50.0, p[2]] } else { *p }).collect();
        let cuts = assert_open("prism", &Mesh { points, ..c }, 1);
        // Across the notch the silicone's side is at 46 at the least. The pocket's is 0.42 further out
        // for the clearance and up to 1 for its grid; the wall's outside is at 58.7 at the most.
        assert!((cuts[1].along - 50.0).abs() < 0.5 && cuts[1].start < 47.0 && cuts[1].end > 58.7, "{}..{}", cuts[1].start, cuts[1].end);
        // A taper: the wall under the rim is further out than the one at it.
        assert_open("pyramid", &turned(&[(50.0, 0.0), (3.0, 20.0)], 40), 0);
        // A neck on a wide shoulder: the ring round the neck is solid out to the shoulder.
        assert_open("neck", &boxes_of(&[([0.0, 0.0, 0.0], [60.0, 60.0, 94.0]), ([25.0, 25.0, 0.0], [10.0, 10.0, 100.0])]), 0);
        // A post near one end: there is no wall at the middle of the body.
        let cuts = assert_open("post", &boxes_of(&[([0.0, 0.0, 0.0], [100.0, 40.0, 10.0]), ([70.0, 10.0, 10.0], [20.0, 20.0, 30.0])]), 1);
        assert!((cuts[0].along - 80.0).abs() < 0.5, "at {}", cuts[0].along);
        // Two prongs: none at the middle of the rim either.
        assert_open("prongs", &boxes_of(&[([0.0, 0.0, 0.0], [60.0, 20.0, 14.0]), ([0.0, 0.0, 0.0], [8.0, 20.0, 110.0]), ([52.0, 0.0, 0.0], [8.0, 20.0, 110.0])]), 1);
        // A thin plate at 44 degrees: the two walls lie close together across the notch.
        let (sin, cos) = 44.0f64.to_radians().sin_cos();
        let plate = crate::mesh::tests::cuboid([-10.0, -1.5, 0.0], [10.0, 1.5, 10.0]);
        let points = plate.points.iter().map(|p| [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos, p[2]]).collect();
        assert_open("plate", &Mesh { points, ..plate }, 0);
    }

    /// The most wall a notch takes along one line across it: about a wall's thickness, not its length.
    fn longest_cut(slabs: &[RingSlab], notch: &Notch, notch_axis: usize) -> f64 {
        let mut longest = 0.0f64;
        for k in -19..=19 {
            let t = notch.along + notch.radius * k as f64 / 20.0;
            let mut hits: Vec<f64> = Vec::new();
            for ring in slabs.last().unwrap().rings.iter().flat_map(|r| std::iter::once(&r.0).chain(&r.1)) {
                for (i, &p) in ring.iter().enumerate() {
                    let q = ring[(i + 1) % ring.len()];
                    let ((pt, pn), (qt, qn)) = if notch_axis == 1 { (p, q) } else { ((p.1, p.0), (q.1, q.0)) };
                    if (pt <= t) != (qt <= t) {
                        hits.push(pn + (t - pt) / (qt - pt) * (qn - pn));
                    }
                }
            }
            hits.sort_by(f64::total_cmp);
            let cut: f64 = hits.chunks_exact(2).map(|w| (w[1].min(notch.end) - w[0].max(notch.start)).max(0.0)).sum();
            longest = longest.max(cut);
        }
        longest
    }

    #[test]
    fn a_finger_notch_goes_through_a_wall_and_not_along_it() {
        type Boxes = Vec<([f64; 3], [f64; 3])>;
        // In each of these the middle of the rim, one way or the other, is in a wall beside a pocket.
        let teeth = [0.0, 10.0, 20.0, 30.0, 40.0].map(|x| ([x, 0.0, 0.0], [5.0, 40.0, 30.0]));
        let shapes: [(&str, Boxes); 6] = [
            // Every place on the teeth's side is narrower than a notch.
            ("comb", teeth.into_iter().chain([([0.0, 30.0, 0.0], [45.0, 10.0, 30.0])]).collect()),
            ("L", vec![([0.0; 3], [20.0, 42.0, 30.0]), ([0.0, 30.0, 0.0], [44.0, 12.0, 30.0])]),
            ("two posts", vec![([0.0; 3], [75.0, 60.0, 12.0]), ([5.0, 5.0, 0.0], [30.0, 20.0, 60.0]), ([30.0, 35.0, 0.0], [40.0, 20.0, 60.0])]),
            ("U, 10 mm apart", vec![([0.0; 3], [20.0, 45.0, 30.0]), ([30.0, 0.0, 0.0], [20.0, 45.0, 30.0]), ([0.0, 45.0, 0.0], [50.0, 10.0, 30.0])]),
            ("U, 8 mm apart", vec![([0.0; 3], [20.0, 45.0, 30.0]), ([28.0, 0.0, 0.0], [20.0, 45.0, 30.0]), ([0.0, 45.0, 0.0], [48.0, 10.0, 30.0])]),
            ("fins", vec![([0.0, 19.0, 0.0], [40.0, 2.0, 30.0]), ([19.0, 0.0, 0.0], [2.0, 40.0, 30.0])]),
        ];
        for (name, boxes) in shapes {
            for notch_axis in [0, 1] {
                let (slabs, cuts) = notched(&boxes_of(&boxes), notch_axis);
                assert_eq!(cuts.len(), 2, "{name}, axis {notch_axis}");
                for c in &cuts {
                    let cut = longest_cut(&slabs, c, notch_axis);
                    assert!(cut < 8.0, "{name}, axis {notch_axis}: the notch at {} takes {cut} mm of wall", c.along);
                    // And it opens into the pocket over its whole width, where that has room for one.
                    let open = (-9..=9).filter(|k| {
                        let row = wall_row(&slabs.last().unwrap().rings, 1 - notch_axis, c.along + c.radius * *k as f64 / 10.0);
                        row.is_some_and(|r| if c.start < r[0] { c.end > r[1] } else { c.start < r[2] })
                    });
                    let open = open.count();
                    assert!(open == 19 || ["comb", "fins"].contains(&name), "{name}, axis {notch_axis}: the notch at {} opens over {open} of 19 lines", c.along);
                }
            }
        }
    }

    #[test]
    fn finger_notches_start_outside_the_lower_rings_and_go_to_the_middle() {
        // The wall comes out 0.75 mm for every mm down.
        let (slabs, cuts) = notched(&turned(&[(50.0, 0.0), (3.0, 20.0)], 40), 0);
        for s in slabs.iter().filter(|s| s.w1 > 20.0 - cuts[0].radius + 1e-9) {
            let out = wall_row(&s.rings, 1, cuts[0].along).unwrap();
            assert!(cuts[0].start < out[0] && cuts[1].end > out[3], "{}..{} does not clear {out:?}", cuts[0].start, cuts[1].end);
        }
        // Three equal posts in a row: the middle one gets the notches, in its own middle.
        let post = |x: f64| ([x, 0.0, 0.0], [20.0, 20.0, 40.0]);
        let (_, cuts) = notched(&boxes_of(&[([0.0; 3], [110.0, 20.0, 10.0]), post(0.0), post(40.0), post(90.0)]), 1);
        assert!((cuts[0].along - 55.0).abs() < 1.0, "at {}", cuts[0].along);
    }

    #[test]
    fn pads_follow_the_rings_of_the_asked_density() {
        // Top band from z 379.985 at standard density and from 387.491 at high, with a pocket that
        // reaches 0.5375 further down: the step at 386.9 is out of reach of the second only.
        let mesh = boxes_of(&[([0.0; 3], [60.0, 60.0, 386.9]), ([0.0, 25.0, 0.0], [60.0, 10.0, 400.0])]);
        for (density, side) in [("standard", 60.0), ("high", 35.0)] {
            let pads = pads_of(&mesh, json!({"fit": "split", "split_pull": "X", "outline_density": density}));
            let gaps: Vec<f64> = pads.iter().filter(|p| p.lo[2] > 300.0 && p.lo[1] > 30.0).map(|p| p.lo[1] - side).collect();
            assert!(gaps.len() == 1 && gaps[0] > 0.3 && gaps[0] < 3.3, "{density}: {gaps:?}");
        }
    }

    #[test]
    fn a_finger_notch_stays_in_one_wall() {
        // Two posts side by side but set back from each other: the notch in the one must not
        // run on through the other.
        let (slabs, cuts) = notched(&boxes_of(&[([0.0, 0.0, 0.0], [80.0, 60.0, 5.0]), ([5.0, 5.0, 0.0], [10.0, 10.0, 30.0]), ([45.0, 15.0, 0.0], [10.0, 10.0, 30.0])]), 0);
        assert_eq!(slabs.last().unwrap().rings.len(), 2);
        for c in &cuts {
            assert!(c.end - c.start < 20.0, "{}..{}", c.start, c.end);
        }
    }

    #[test]
    fn a_snug_silhouette_is_not_called_loose() {
        assert!(!silhouette_note(1.0).contains("loose"));
        assert!(silhouette_note(1.0).contains("100%"));
        assert!(silhouette_note(0.114).contains("sits loosely"));
    }
}
