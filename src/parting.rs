//! A parting surface that follows the part's outline instead of a flat plane: the core and cavity
//! split of an injection mold (the SolidWorks Mold Tools kind).
//!
//! The surface is a height over the (u, v) plane, read along rays out from the middle of the part:
//! - out along each ray, the part's farthest point is on its outline (its silhouette seen along
//!   the pull direction), and the parting line passes there, halfway up any vertical wall;
//! - beyond the outline the surface runs straight out at that height to the edge of the mold;
//! - inside the outline it runs through the part, halfway between where each column enters the
//!   part and where it leaves. Through a hole it bridges across: a shut-off.
//!
//! Every column is then cut once, so each half pulls straight off along the pull direction
//! wherever the part allows it ([`undercut`] says where it doesn't).
//!
//! SolidCraft builds it as the solid above the surface: a loft through flat sections, one in each
//! ray's vertical plane ([`Outline::section`]), then the mold block is split by intersecting with
//! that solid and cutting it away.

use crate::mesh::{Columns, Mesh, reach};
use std::f64::consts::TAU;

/// Where a vertical wall (or a column through the part) is split: the parting line runs along
/// its middle, or round its bottom or top edge (a lid's rim: no line across its side).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Walls {
    Middle,
    Bottom,
    Top,
}

impl Walls {
    /// The height to split a wall from `lo` to `hi`: at an edge, 0.25 mm in from it, so the
    /// parting surface never lies on the part's own face (SolidCraft's booleans refuse faces
    /// that lie on each other).
    pub fn pick(self, lo: f64, hi: f64) -> f64 {
        let inset = (0.25f64).min((hi - lo) / 4.0);
        match self {
            Walls::Middle => (lo + hi) / 2.0,
            Walls::Bottom => lo + inset,
            Walls::Top => hi - inset,
        }
    }
}

/// The parting height where a ray leaves the part, from the heights `lo`..`hi` the part reaches
/// out to there. A wall is split as `walls` says. A sharp edge at the part's very bottom or top
/// (a side sloping out to its base, #59) is split 0.25 mm in from it, not on it: there the
/// surface beyond would lie on the part's bottom or top face, which SolidCraft's booleans refuse.
pub fn rim_height(walls: Walls, lo: f64, hi: f64, bottom: f64, top: f64) -> f64 {
    let inset = (0.25f64).min((top - bottom) / 4.0);
    if hi - lo < 2.0 * inset {
        if lo - bottom < 0.01 {
            return bottom + inset;
        }
        if top - hi < 0.01 {
            return top - inset;
        }
    }
    walls.pick(lo, hi)
}

/// How far out along a ray the surface reaches the parting height: just inside the outline.
const STEP_IN: f64 = 0.985;

/// One ray: its angle, how far out the part reaches, the parting height there, and the parting
/// surface's (radius, height) points inside the part.
#[derive(Clone, Debug)]
pub struct Section {
    pub angle: f64,
    pub reach: f64,
    pub height: f64,
    pub inside: Vec<(f64, f64)>,
}

#[derive(Clone, Debug)]
pub struct Outline {
    pub centre: (f64, f64),
    /// The innermost radius sampled; inside it a pin (a thin cylinder) carries the surface.
    pub r0: f64,
    pub sections: Vec<Section>,
}

impl Outline {
    /// The outline of a mesh in a frame's coordinates, on `rays` rays, with `samples` points
    /// inside the part on each.
    pub fn follow(local: &Mesh, rays: usize, samples: usize, walls: Walls) -> Result<Outline, String> {
        let (a, b) = local.bounds();
        let centre = ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0);
        let size = (b[0] - a[0]).max(b[1] - a[1]);
        let eps = 0.005 * size;
        let columns = Columns::new(local);
        let mut sections = Vec::with_capacity(rays);
        let mut nearest = f64::INFINITY;
        for k in 0..rays {
            let angle = TAU * k as f64 / rays as f64;
            let (reach, lo, hi) = reach(local, centre, angle, eps).ok_or("the part is too thin to see from this direction")?;
            nearest = nearest.min(reach);
            sections.push(Section { angle, reach, height: rim_height(walls, lo, hi, a[2], b[2]), inside: Vec::new() });
        }
        let r0 = (0.02 * size).min(0.25 * nearest).max(1e-3);
        for s in &mut sections {
            s.inside = inside_heights(&columns, centre, s, r0, samples);
        }
        // Where a curved side turns edge-on to the pull, the height its outline is found at
        // jitters from ray to ray by the mesh's facets (some tenths of a millimetre): a loft
        // through that zigzag folds. A real step at the rim changes smoothly round the outline, so
        // each ray's step (rim height less the surface just inside) is taken as the median of its
        // own and its two neighbours' either side, where that moves it less than noise.
        // (Measured on the pawn lying down: jitter of ±0.6 mm; a tilted tube's real steps change
        // smoothly from 0.1 to 5 mm.)
        let noise = (0.025 * size).max(0.5);
        let n = sections.len();
        let steps: Vec<f64> = sections.iter().map(|s| s.height - s.inside[s.inside.len() - 2].1).collect();
        for k in 0..n {
            let mut around: Vec<f64> = (0..5).map(|j| steps[(k + n + j - 2) % n]).collect();
            around.sort_by(f64::total_cmp);
            let median = around[2];
            if (median - steps[k]).abs() < noise {
                // Under a tenth of a millimetre a step is no rim at all (and the little kinks
                // left alternating from ray to ray fold a loft too): none.
                let step = if median.abs() < 0.1 { 0.0 } else { median };
                let s = &mut sections[k];
                let m = s.inside.len();
                let h = s.inside[m - 2].1 + step;
                s.height = h;
                s.inside[m - 1].1 = h;
            }
        }
        Ok(Outline { centre, r0, sections })
    }

    /// The parting height at (u, v): between the two rays either side, along each ray through
    /// its points, and level beyond the outline.
    pub fn height_at(&self, u: f64, v: f64) -> f64 {
        let (du, dv) = (u - self.centre.0, v - self.centre.1);
        let r = (du * du + dv * dv).sqrt();
        let n = self.sections.len();
        let t = (dv.atan2(du).rem_euclid(TAU)) / TAU * n as f64;
        let k = (t.floor() as usize) % n;
        let f = t - t.floor();
        // Through the rays either side and the next ones out, smoothly (Catmull-Rom), as the
        // loft through the sections curves between them: a straight line between two rays can
        // cut into a part the loft passes by.
        let at = |j: usize| self.along(&self.sections[(k + n + j - 1) % n], r);
        let (p0, p1, p2, p3) = (at(0), at(1), at(2), at(3));
        let h = 0.5 * (2.0 * p1 + (p2 - p0) * f + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * f * f + (3.0 * p1 - p0 - 3.0 * p2 + p3) * f * f * f);
        // Never past the two rays' own heights by more than the curve can honestly bend.
        let (lo, hi) = (p1.min(p2), p1.max(p2));
        let slack = 0.5 * (hi - lo);
        h.clamp(lo - slack, hi + slack)
    }

    /// [`Outline::height_at`], and the lowest and highest it can be there: it is known on the rays, and
    /// worked out between them from the four nearest.
    pub fn range_at(&self, u: f64, v: f64) -> (f64, f64, f64) {
        let h = self.height_at(u, v);
        let (du, dv) = (u - self.centre.0, v - self.centre.1);
        let n = self.sections.len();
        let k = (dv.atan2(du).rem_euclid(TAU) / TAU * n as f64).floor() as usize % n;
        let r = (du * du + dv * dv).sqrt();
        (0..4).map(|j| self.along(&self.sections[(k + n + j - 1) % n], r)).fold((h, h, h), |(h, low, high), w| (h, low.min(w), high.max(w)))
    }

    fn along(&self, s: &Section, r: f64) -> f64 {
        let mut last = s.inside[0];
        if r <= last.0 {
            return last.1;
        }
        for &next in s.inside[1..].iter().chain([&(s.reach, s.height)]) {
            if r <= next.0 {
                let f = (r - last.0) / (next.0 - last.0).max(1e-12);
                return last.1 + (next.1 - last.1) * f;
            }
            last = next;
        }
        s.height
    }

    /// Ray `k`'s section of the solid above the surface, as (radius, height) points in its
    /// vertical plane, closed: along the surface out to `far`, up to `top`, back in.
    pub fn section(&self, k: usize, far: f64, top: f64) -> Vec<[f64; 2]> {
        let s = &self.sections[k];
        let mut pts: Vec<[f64; 2]> = s.inside.iter().map(|&(r, h)| [r, h]).collect();
        pts.push([far, s.height]);
        pts.push([far, top]);
        pts.push([self.r0, top]);
        pts
    }

    /// The height the centre pin starts at: the mean of the innermost points.
    pub fn centre_height(&self) -> f64 {
        self.sections.iter().map(|s| s.inside[0].1).sum::<f64>() / self.sections.len() as f64
    }

    /// The lowest and highest the parting surface goes.
    pub fn span(&self) -> (f64, f64) {
        let hs = self.sections.iter().flat_map(|s| s.inside.iter().map(|p| p.1).chain([s.height]));
        hs.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), h| (a.min(h), b.max(h)))
    }
}

/// The parting surface's heights along a ray, inside the part: `samples` points from `r0` out to
/// just inside the outline, the last at the parting height.
///
/// Inside the part the surface must lie in the part's material (the cavity, empty in the mold)
/// wherever there is any, or it leaves pieces of one insert under the part. So, from the middle
/// outward, it keeps its height while each column holds material there, and moves to the
/// nearest height that does where one doesn't (over a hole it carries straight across: a
/// shut-off). Then it steps to the parting height between the last two points, the same two on
/// every ray, a fraction of a millimetre inside the outline (in the part's outer wall): the loft
/// through the rays' sections then stays smooth, and the surface crosses the outer wall square
/// instead of sliding down along it. Anything this misses, the injection mold repairs.
fn inside_heights(columns: &Columns, centre: (f64, f64), s: &Section, r0: f64, samples: usize) -> Vec<(f64, f64)> {
    let (dx, dy) = (s.angle.cos(), s.angle.sin());
    let n = samples.max(3);
    let outer = (s.reach * STEP_IN).max(r0 * 1.02);
    let step = (0.02 * s.reach).min(0.6).min(0.5 * (outer - r0));
    let rs: Vec<f64> = (0..n - 1).map(|i| r0 + (outer - step - r0) * i as f64 / (n - 2) as f64).chain(std::iter::once(outer)).collect();
    let holds = |runs: &[(f64, f64)], h: f64| runs.iter().any(|&(a, b)| a < h && h < b);
    let runs: Vec<Vec<(f64, f64)>> = rs.iter().map(|&r| columns.runs(centre.0 + r * dx, centre.1 + r * dy)).collect();
    // Start in the middle of the first column with material, or at the parting height.
    let mut h = runs.iter().find(|r| !r.is_empty()).map_or(s.height, |r| (r[0].0 + r[r.len() - 1].1) / 2.0);
    let mut out = Vec::with_capacity(n);
    for (i, &r) in rs.iter().enumerate() {
        if i == n - 1 {
            out.push((r, s.height));
            break;
        }
        if !runs[i].is_empty() && !holds(&runs[i], h) {
            h = runs[i]
                .iter()
                .map(|&(a, b)| {
                    let inset = (0.25f64).min((b - a) / 4.0);
                    h.clamp(a + inset, b - inset)
                })
                .min_by(|x, y| (x - h).abs().total_cmp(&(y - h).abs()))
                .unwrap_or(h);
        }
        out.push((r, h));
    }
    out
}

/// Whether a column's material (its runs, lowest first) lets each half pull straight off a
/// parting surface at height `h`: how much each half (top, bottom) would hold on to, 0 when it
/// pulls off. A half pulls off only if the material on its side is one run that reaches the
/// surface; otherwise what it holds is the mold between the surface and the material it traps.
pub fn undercut(runs: &[(f64, f64)], h: f64, tol: f64) -> (f64, f64) {
    let above: Vec<(f64, f64)> = runs.iter().filter(|r| r.1 > h + tol).map(|&(a, b)| (a.max(h), b)).collect();
    let below: Vec<(f64, f64)> = runs.iter().filter(|r| r.0 < h - tol).map(|&(a, b)| (a, b.min(h))).collect();
    // The mold trapped: each gap between the surface and the material, and between runs.
    let mut top = 0.0f64;
    let mut edge = h;
    for &(a, b) in &above {
        if a > edge + tol {
            top = top.max(a - edge);
        }
        edge = b;
    }
    let mut bottom = 0.0f64;
    let mut edge = h;
    for &(a, b) in below.iter().rev() {
        if b < edge - tol {
            bottom = bottom.max(edge - b);
        }
        edge = a;
    }
    (top, bottom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    #[test]
    fn a_sharp_edge_at_the_bottom_or_top_is_split_a_little_in_from_it() {
        // A side sloping out to its base: the part reaches out only at its bottom edge (lo = hi
        // = 0). On it, the surface beyond would lie on the part's bottom face (#59).
        for walls in [Walls::Middle, Walls::Top, Walls::Bottom] {
            assert!((rim_height(walls, 0.0, 0.0, 0.0, 25.0) - 0.25).abs() < 1e-9);
            assert!((rim_height(walls, 25.0, 25.0, 0.0, 25.0) - 24.75).abs() < 1e-9);
        }
        // A sharp edge part way up (a flange's) and a wall: as before.
        assert_eq!(rim_height(Walls::Middle, 10.0, 10.0, 0.0, 25.0), 10.0);
        assert_eq!(rim_height(Walls::Middle, 0.0, 25.0, 0.0, 25.0), 12.5);
        assert!((rim_height(Walls::Top, 0.0, 25.0, 0.0, 25.0) - 24.75).abs() < 1e-9);
        // A thin part: a quarter of its height in.
        assert!((rim_height(Walls::Middle, 0.0, 0.0, 0.0, 0.4) - 0.1).abs() < 1e-9);
    }

    #[test]
    fn a_box_parts_halfway_up_its_walls_all_round() {
        let m = cuboid([-10.0, -5.0, 0.0], [10.0, 5.0, 8.0]);
        let o = Outline::follow(&m, 8, 4, Walls::Middle).unwrap();
        for s in &o.sections {
            assert!((s.height - 4.0).abs() < 1e-9, "{s:?}");
            assert!(s.inside.iter().all(|p| (p.1 - 4.0).abs() < 1e-9));
        }
        assert!((o.sections[0].reach - 10.0).abs() < 1e-6);
        assert!((o.sections[2].reach - 5.0).abs() < 1e-6);
        assert!((o.height_at(30.0, 1.0) - 4.0).abs() < 1e-9);
        let sec = o.section(0, 50.0, 20.0);
        assert_eq!(sec.last().unwrap(), &[o.r0, 20.0]);
        assert_eq!(sec[sec.len() - 3], [50.0, 4.0]);
    }

    #[test]
    fn walls_split_at_the_edge_asked_for() {
        let m = cuboid([-10.0, -5.0, 2.0], [10.0, 5.0, 8.0]);
        let low = Outline::follow(&m, 8, 4, Walls::Bottom).unwrap();
        assert!(low.sections.iter().all(|s| (s.height - 2.25).abs() < 1e-9));
        let high = Outline::follow(&m, 8, 4, Walls::Top).unwrap();
        assert!(high.sections.iter().all(|s| (s.height - 7.75).abs() < 1e-9));
    }

    /// A lid open underneath: a 2 mm plate on top of 2 mm walls, 40 by 30 by 12.
    fn lid() -> Mesh {
        Mesh::merged(&[
            cuboid([-20.0, -15.0, 10.0], [20.0, 15.0, 12.0]),
            cuboid([-20.0, -15.0, 0.0], [-18.0, 15.0, 10.0]),
            cuboid([18.0, -15.0, 0.0], [20.0, 15.0, 10.0]),
            cuboid([-18.0, -15.0, 0.0], [18.0, -13.0, 10.0]),
            cuboid([-18.0, 13.0, 0.0], [18.0, 15.0, 10.0]),
        ])
    }

    #[test]
    fn inside_a_lid_the_surface_stays_in_the_material_whatever_the_rim_does() {
        let m = lid();
        let columns = Columns::new(&m);
        for walls in [Walls::Bottom, Walls::Middle, Walls::Top] {
            let o = Outline::follow(&m, 12, 28, walls).unwrap();
            for s in &o.sections {
                for &(r, h) in &s.inside[..s.inside.len() - 1] {
                    let runs = columns.runs(o.centre.0 + r * s.angle.cos(), o.centre.1 + r * s.angle.sin());
                    assert!(runs.is_empty() || runs.iter().any(|&(a, b)| a <= h && h <= b), "{walls:?} angle {} r {r} h {h} runs {runs:?}", s.angle);
                }
            }
            let rim = o.sections[0].height;
            match walls {
                Walls::Bottom => assert!((rim - 0.25).abs() < 1e-9),
                Walls::Middle => assert!((rim - 6.0).abs() < 1e-9),
                Walls::Top => assert!((rim - 11.75).abs() < 1e-9),
            }
            // Under the plate, in the lid's open middle, it runs through the plate.
            let h = o.height_at(0.0, 0.0);
            assert!((10.0..=12.0).contains(&h), "{walls:?}: {h}");
            // Inside the outline, the last point is at the parting height.
            assert!(o.sections.iter().all(|s| s.inside.last().unwrap().1 == s.height));
        }
    }

    #[test]
    fn a_stepped_part_parts_at_each_steps_own_height() {
        // A low wide slab with a tall narrow block on one end: along +u the outline is the tall
        // block (0..20), along -u the slab (0..4).
        let m = Mesh::merged(&[cuboid([-20.0, -5.0, 0.0], [0.0, 5.0, 4.0]), cuboid([0.0, -5.0, 0.0], [10.0, 5.0, 20.0])]);
        let o = Outline::follow(&m, 4, 5, Walls::Middle).unwrap();
        // The middle is at u = -5: +u reaches 15 out to the tall block, -u 15 to the slab.
        assert!((o.sections[0].height - 10.0).abs() < 1e-9);
        assert!((o.sections[2].height - 2.0).abs() < 1e-9);
        assert!(o.height_at(40.0, 0.0) > o.height_at(-40.0, 0.0));
    }

    #[test]
    fn undercuts_are_material_cut_off_from_the_surface() {
        assert_eq!(undercut(&[(0.0, 10.0)], 5.0, 1e-6), (0.0, 0.0));
        // Parting on the base: all above, one run from the surface.
        assert_eq!(undercut(&[(0.0, 10.0)], 0.0, 1e-6), (0.0, 0.0));
        // A ledge above with 2 mm of mold between it and the run below: the top half locks.
        assert_eq!(undercut(&[(0.0, 4.0), (6.0, 9.0)], 3.0, 1e-6), (2.0, 0.0));
        // Below the surface, 3 mm short of it: the bottom half locks.
        assert_eq!(undercut(&[(0.0, 2.0)], 5.0, 1e-6), (0.0, 3.0));
        // No material: nothing to lock.
        assert_eq!(undercut(&[], 5.0, 1e-6), (0.0, 0.0));
    }
}

