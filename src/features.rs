//! Pieces more than one kind of mold uses: the pour spout and vents, bolt holes, registration
//! keys, laying the halves out, and the draft and undercut reports.

use crate::craft::plugin::types::PluginError;
use crate::host::run;
use crate::mesh::Mesh;
use crate::plan::{self, Bounds, Frame, Grid, Undercut};
use serde_json::{Value, json};

/// A pour spout: a cylinder from `start` (just below the part's surface) straight up the frame's
/// w to past the block's top, with a funnel twice as wide at the top, no deeper than 60% of the
/// material above `start`.
pub fn spout(targets: &[&str], f: Frame, u: f64, v: f64, start: f64, top: f64, d: f64) -> Result<(), PluginError> {
    run("solid.cylinder", json!({
        "diameter": d, "height": top + 1.0 - start, "base": f.world(u, v, start), "axis": f.axis_name(),
        "operation": "cut", "targets": targets
    }))?;
    let depth = d.min(0.6 * (top - start));
    let r = d / 2.0;
    run("solid.cone", json!({
        "radius": r, "top_radius": r + r * (depth + 1.0) / depth, "height": depth + 1.0,
        "base": f.world(u, v, top - depth), "axis": f.axis_name(), "operation": "cut", "targets": targets
    }))?;
    Ok(())
}

/// A straight hole along the frame's w from `start` to past `top`.
pub fn hole(target: &str, f: Frame, u: f64, v: f64, start: f64, top: f64, d: f64) -> Result<(), PluginError> {
    hole_in(&[target], f, u, v, start, top, d)
}

/// [`hole`] in several bodies at once. One the hole misses is left as it is.
pub fn hole_in(targets: &[&str], f: Frame, u: f64, v: f64, start: f64, top: f64, d: f64) -> Result<(), PluginError> {
    run("solid.cylinder", json!({
        "diameter": d, "height": top + 1.0 - start, "base": f.world(u, v, start), "axis": f.axis_name(),
        "operation": "cut", "targets": targets
    }))?;
    Ok(())
}

/// Clamp bolt holes at the corners, right through the block.
pub fn bolts(targets: &[&str], f: Frame, cavity: &Bounds, blk: &Bounds, wall: f64, d: f64) -> Result<usize, PluginError> {
    let at = plan::bolt_positions(cavity, wall);
    for &(u, v) in &at {
        hole_in(targets, f, u, v, blk.min[2] - 1.0, blk.max[2], d)?;
    }
    Ok(at.len())
}

/// Registration keys: the first key is a tetragonal (square) block, so the halves can go together
/// in one orientation only, and the rest are round balls. Each sits on the parting surface, joined
/// to the bottom half (half stands proud) and cut from the top with the clearance.
pub fn keys(top: &str, bottom: &str, f: Frame, at: &[(f64, f64)], height: impl Fn(f64, f64) -> f64, d: f64, clearance: f64) -> Result<(), PluginError> {
    for (k, &(u, v)) in at.iter().enumerate() {
        let c = f.world(u, v, height(u, v));
        if k == 0 {
            let across = d + 2.0 * clearance;
            run("solid.box", json!({"length": d, "width": d, "height": d, "center": c, "operation": "join", "targets": [bottom]}))?;
            run("solid.box", json!({"length": across, "width": across, "height": across, "center": c, "operation": "cut", "targets": [top]}))?;
        } else {
            run("solid.sphere", json!({"diameter": d, "center": c, "operation": "join", "targets": [bottom]}))?;
            run("solid.sphere", json!({"diameter": d + 2.0 * clearance, "center": c, "operation": "cut", "targets": [top]}))?;
        }
    }
    Ok(())
}

/// Turns the top half and anything cut from it (its doors) over about a line along u at height
/// `pivot`, so their parting faces are up, and sets them beside the bottom half on the same base.
pub fn lay_out_bodies(bodies: &[&str], f: Frame, blk: &Bounds, pivot: f64) -> Result<(), PluginError> {
    let (uc, vc) = (blk.mid(0), blk.mid(1));
    let beside = beside(blk, pivot);
    run("solid.move", json!({
        "bodies": bodies, "axis": f.u_axis(), "angle": "180 deg", "origin": f.world(uc, vc, pivot),
        "translate": f.world(beside[0], beside[1], beside[2])
    }))?;
    Ok(())
}

/// How far a body turned over is moved, to lie beside the block on the same base.
fn beside(blk: &Bounds, pivot: f64) -> [f64; 3] {
    let flipped_base = 2.0 * pivot - blk.max[2];
    [blk.size(0) + 10.0, 0.0, blk.min[2] - flipped_base]
}

/// Where a point of a body is once [`lay_out`] has turned and moved it, all in the frame.
pub fn laid_out([u, v, w]: [f64; 3], blk: &Bounds, pivot: f64) -> [f64; 3] {
    let by = beside(blk, pivot);
    [u + by[0], 2.0 * blk.mid(1) - v + by[1], 2.0 * pivot - w + by[2]]
}

/// Turns the top half over about a line along u at height `pivot`, so its parting face is up, and
/// sets it beside the bottom half on the same base.
pub fn lay_out(top: &str, f: Frame, blk: &Bounds, pivot: f64) -> Result<(), PluginError> {
    lay_out_bodies(&[top], f, blk, pivot)
}

/// The undercuts as the reply gives them, one entry per half with where the first is, and the
/// note to show.
pub fn undercut_report(grid: &Grid, f: Frame, undercuts: &[Undercut]) -> (Vec<Value>, Option<String>) {
    let r = plan::round;
    let report: Vec<Value> = [false, true]
        .into_iter()
        .filter_map(|top| {
            let here: Vec<_> = undercuts.iter().filter(|x| x.top == top).collect();
            let first = here.first()?;
            let (u, v) = grid.column(first.column);
            Some(json!({"half": if top { "top" } else { "bottom" }, "near": f.world(u, v, first.height).map(r), "columns": here.len()}))
        })
        .collect();
    let note = (!report.is_empty()).then(|| {
        format!(
            "the part has undercuts ({}): a rigid casting would lock in the mold there. Cast in a flexible material, try another Opens along or parting, or split the part",
            report.iter().map(|x| format!("{} half near {}", x["half"].as_str().unwrap_or(""), x["near"])).collect::<Vec<_>>().join("; ")
        )
    });
    (report, note)
}

/// How much of the part has less draft than `angle` degrees along the pull, and a note when it
/// is enough to make the part stick.
pub fn draft_report(mesh: &Mesh, f: Frame, angle: f64) -> (Value, Option<String>) {
    let (low, all) = mesh.draft(f, angle);
    let share = if all > 0.0 { 100.0 * low / all } else { 0.0 };
    let report = json!({"angle_deg": angle, "area_below_mm2": plan::round(low), "share_percent": plan::round(share)});
    let note = (share >= 1.0).then(|| {
        format!(
            "{}% of the part's surface has less than {angle}° of draft along the pull: walls square to the parting drag and stick as the halves part. Taper them (Draft, about 1-2°), or turn on Show draft to see where",
            plan::round(share)
        )
    });
    (report, note)
}

/// Turns on SolidCraft's draft colouring for the pull direction.
pub fn show_draft(f: Frame, angle: f64) -> Result<(), PluginError> {
    run("inspect.draft", json!({"pull": f.normal(), "angle": angle}))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_laid_out_is_turned_over_beside_the_block_on_the_same_base() {
        let blk = Bounds { min: [-30.0, -10.0, 5.0], max: [50.0, 20.0, 45.0] };
        // The top half runs from 25 up: its outer face, at 45, comes down on the base, and v is mirrored.
        assert_eq!(laid_out([0.0, -10.0, 45.0], &blk, 25.0), [90.0, 20.0, 5.0]);
        assert_eq!(laid_out([50.0, 5.0, 25.0], &blk, 25.0), [140.0, 5.0, 25.0]);
        assert_eq!(laid_out([0.0, 0.0, 30.0], &blk, 25.0), [90.0, 10.0, 20.0]);
    }
}
