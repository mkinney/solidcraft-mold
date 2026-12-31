//! The blow mold: two halves round a bottle, split along its axis, for extrusion blow molding.
//!
//! A tube of hot plastic (the parison) hangs between the open halves; they close, pinching it
//! shut at the bottom, and air blown in through the neck puts it against the cavity. So the mold
//! has the bottle's outside only, and no core: a bottle drawn hollow (shelled, open at the neck)
//! leaves the steel inside it as bodies of their own when it is cut out, and those are taken out;
//! their volume is the bottle's capacity.
//!
//! The halves meet on a plane through the bottle's axis, square to the opening direction (by
//! default the bottle's narrower way across, so a flat bottle parts along its wide sides). The
//! neck runs out through the top for the blow pin. Under the bottle's base, a pinch land of the
//! given height and a flash pocket either side of the parting below it, open at the bottom, take
//! the pinched-off tail. Shallow vents cross the parting face of one half; cooling lines run
//! along the bottle behind it in each half; keys (one way only) and bolt holes as in the casting
//! mold.
//!
//! The reply gives the capacity, the plastic in the bottle as drawn, the neck's size and the
//! blow-up ratio (the bottle's widest across over its neck), with no limit claimed for it.

use crate::casting::{flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh_part;
use crate::plan::{self, Bounds, Frame};
use crate::survey::Survey;
use serde_json::{Value, json};

const A_COLOUR: &str = "#5b8def";
const B_COLOUR: &str = "#e8a33d";

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    /// How far a mesh too fine to read may be moved to reduce it, mm; 0 reduces none.
    pub reduce_within: f64,
    /// The bottle's axis (world 0 X, 1 Y, 2 Z), its neck toward +.
    pub axis: usize,
    /// The opening direction, across the axis; None: the bottle's narrower way.
    pub pull: Option<usize>,
    pub wall: f64,
    /// Mold under the bottle's base, for the pinch land and the flash pocket.
    pub base: f64,
    pub land: f64,
    /// The flash pocket's depth into each half.
    pub flash: f64,
    pub shrink: f64,
    pub vents: Option<f64>,
    pub cooling: Option<f64>,
    pub keys: Option<(f64, f64)>,
    pub bolts: Option<f64>,
    pub hide_part: bool,
}

fn axis(p: &Value, key: &str, default: &str) -> Result<Option<usize>, PluginError> {
    match p.get(key).and_then(Value::as_str).unwrap_or(default) {
        "auto" => Ok(None),
        "X" => Ok(Some(0)),
        "Y" => Ok(Some(1)),
        "Z" => Ok(Some(2)),
        other => Err(invalid(key, format!("`{other}` is not X, Y or Z"))),
    }
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let axis_ = axis(p, "axis", "Z")?.ok_or_else(|| invalid("axis", "give the bottle's axis: X, Y or Z"))?;
        let pull = axis(p, "pull", "auto")?;
        if pull == Some(axis_) {
            return Err(invalid("pull", "the halves open across the bottle: pick a direction other than its axis"));
        }
        let o = Options {
            body: host::picked_bodies(p, "body")?,
            reduce_within: crate::casting::reduce_within(p)?,
            axis: axis_,
            pull,
            wall: positive(p, "wall", 15.0)?,
            base: positive(p, "base_wall", 20.0)?,
            land: positive(p, "pinch_land", 1.0)?,
            flash: positive(p, "flash_depth", 2.0)?,
            shrink: crate::casting::shrink(p, 2.0)?,
            vents: if flag(p, "vents", true) { Some(positive(p, "vent_depth", 0.05)?) } else { None },
            cooling: if flag(p, "cooling", true) { Some(positive(p, "cooling_diameter", 6.0)?) } else { None },
            keys: if flag(p, "keys", true) { Some((positive(p, "key_diameter", 8.0)?, num(p, "key_clearance", 0.1).max(0.0))) } else { None },
            bolts: if flag(p, "bolts", true) { Some(positive(p, "bolt_diameter", 5.5)?) } else { None },
            hide_part: flag(p, "hide_part", true),
        };
        if o.land + 3.0 > o.base {
            return Err(invalid("base_wall", format!("the mold under the bottle must be more than the pinch land and 3 mm: at least {} mm", plan::round(o.land + 3.0))));
        }
        check_base(o.base, o.bolts).map_err(|e| invalid("base_wall", e))?;
        if 2.0 * o.flash >= o.wall {
            return Err(invalid("flash_depth", format!("the flash pocket must be less than half the wall: under {} mm", plan::round(o.wall / 2.0))));
        }
        plan::check_wall(o.wall, o.keys, o.bolts).map_err(|e| invalid("wall", e))?;
        Ok(o)
    }
}

/// The lower bolt holes sit in the middle of the mold under the bottle's base: it must hold the
/// hole and `plan::MIN_MATERIAL` either side of it, as the wall check asks of the side walls.
fn check_base(base: f64, bolt: Option<f64>) -> Result<(), String> {
    let Some(d) = bolt else { return Ok(()) };
    let need = d + 2.0 * plan::MIN_MATERIAL;
    if base + 1e-9 < need {
        return Err(format!(
            "a {} mm base is too thin for the {} mm bolt holes under the bottle: they sit in its middle and need {} mm of metal either side, or they break out at the bottom; make it at least {} mm, or the bolts smaller",
            plan::round(base),
            plan::round(d),
            plan::MIN_MATERIAL,
            // Rounded up, so the value named is itself enough.
            (need * 1000.0 - 1e-6).ceil() / 1000.0
        ));
    }
    Ok(())
}

/// How far the flash pocket reaches past the bottle each side across the mold: 5 mm, but short
/// of the lower bolt holes (in the wall's middle) by `plan::MIN_MATERIAL`, so flash can't run
/// into a hole (#51), and never past the bottle's edge inwards.
fn pocket_reach(wall: f64, bolt: Option<f64>) -> f64 {
    let mut reach = POCKET_REACH;
    if let Some(d) = bolt {
        reach = reach.min(wall / 2.0 - d / 2.0 - plan::MIN_MATERIAL);
    }
    reach.max(0.0)
}

/// How far the flash pocket reaches past the bottle each side when nothing is in the way.
const POCKET_REACH: f64 = 5.0;

/// Where, in a local frame, world axis `a` is (0 u, 1 v, 2 w).
fn local_index(f: Frame, a: usize) -> usize {
    let mut e = [0.0; 3];
    e[a] = 1.0;
    let l = f.local(e);
    (0..3).find(|&i| l[i] == 1.0).unwrap_or(2)
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let names = host::parts(&o.body, false)?;
    let part = &names[0];
    let axis_name = ["X", "Y", "Z"][o.axis];
    step(0.0, "Reading the bottle")?;
    mesh_part::watch(o.wall);
    let ready = mesh_part::Ready::read(part, "Blow cavity", o.reduce_within, true)?;
    let (min, max, volume) = (ready.min, ready.max, ready.volume);
    let mesh = ready.mesh.as_ref().ok_or_else(|| PluginError::Trap(format!("`{part}` has no triangles")))?;

    // Along the bottle's axis: its middle column must have a base at the low end.
    let g = Frame::new(o.axis);
    let gb = Bounds { min: g.local(min), max: g.local(max) };
    let fine = 32;
    let along = Survey::new(&mesh.local(g), gb, fine);
    let top = gb.max[2];
    let centre = (fine / 2) * fine + fine / 2;
    let runs = &along.runs[centre];
    let Some(&(_, first_top)) = runs.first() else {
        return Err(invalid("body", format!("`{part}` is open through its middle along its axis: a blown bottle has a closed bottom (give its axis, neck up)")));
    };
    let _ = first_top;
    if runs.first().is_some_and(|r| r.0 > gb.min[2] + 0.5 * gb.size(2)) {
        return Err(invalid("axis", format!("`{part}`'s base is not at the low end of its {} axis: give the axis with the neck at its high end", ["X", "Y", "Z"][o.axis])));
    }
    // The neck: the part's points within 0.3 mm of its top.
    let neck: Vec<[f64; 3]> = mesh.local(g).points.into_iter().filter(|p| p[2] > top - 0.3).collect();
    let (nu0, nu1) = neck.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, p| (a.0.min(p[0]), a.1.max(p[0])));
    let (nv0, nv1) = neck.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |a, p| (a.0.min(p[1]), a.1.max(p[1])));
    let neck_d = if neck.is_empty() { 0.0 } else { (nu1 - nu0).max(nv1 - nv0) };

    step(0.2, "Reading the bottle's outside")?;
    let cavity = ready.copy()?;
    let k = 1.0 + o.shrink / 100.0;
    let mid = [0, 1, 2].map(|i| (min[i] + max[i]) / 2.0);
    if o.shrink > 0.0 {
        run("solid.scale", json!({"bodies": [cavity], "factor": k, "origin": mid}))?;
    }
    let grow = |p: [f64; 3]| [0, 1, 2].map(|i| mid[i] + (p[i] - mid[i]) * k);
    let (min, max) = (grow(min), grow(max));

    // The mold's frame: open across the bottle, by default its narrower way.
    let across: Vec<usize> = (0..3).filter(|&i| i != o.axis).collect();
    let pull = o.pull.unwrap_or(if max[across[0]] - min[across[0]] <= max[across[1]] - min[across[1]] { across[0] } else { across[1] });
    let f = Frame::new(pull);
    let (la, lc) = (local_index(f, o.axis), 1 - local_index(f, o.axis));
    let lb = Bounds { min: f.local(min), max: f.local(max) };
    let height = lb.size(la);
    let parting = lb.mid(2);
    let mut blk = lb.grown(o.wall);
    blk.min[la] = lb.min[la] - o.base;
    blk.max[la] = lb.max[la];
    let world_box = |b: &Bounds| {
        let (c0, c1) = (f.world(b.min[0], b.min[1], b.min[2]), f.world(b.max[0], b.max[1], b.max[2]));
        ([0, 1, 2].map(|i| c0[i].min(c1[i])), [0, 1, 2].map(|i| c0[i].max(c1[i])))
    };
    let at = |a: f64, c: f64| {
        let mut p = [0.0; 2];
        p[la] = a;
        p[lc] = c;
        (p[0], p[1])
    };

    step(0.4, "Cutting the cavity")?;
    let (b0, b1) = world_box(&blk);
    let mold = host::block(b0, b1, "Blow mold")?;
    // The neck reaches the block's top, so it runs out there for the blow pin. A hollow bottle
    // leaves the steel inside it as bodies of their own (inside its outline): taken out, and
    // their volume is what the bottle holds.
    let reply = run("solid.combine", json!({"target": mold, "tools": [cavity], "operation": "cut"}))?;
    let pieces: Vec<String> = reply["created_bodies"].as_array().into_iter().flatten().filter_map(|b| b.as_str().map(str::to_string)).collect();
    let inner = lb.grown(0.01);
    let mut capacity = None;
    if !pieces.is_empty() {
        let mut held = 0.0;
        let mut cores = Vec::new();
        for piece in &pieces {
            let (lo, hi, v) = host::solid_box(piece)?;
            let (l, h) = (f.local(lo), f.local(hi));
            if (0..3).all(|i| l[i] >= inner.min[i] && h[i] <= inner.max[i]) {
                held += v;
                cores.push(piece.clone());
            }
        }
        if cores.len() < pieces.len() {
            return Err(PluginError::Trap(format!("cutting the bottle out left {} pieces outside it", pieces.len() - cores.len())));
        }
        capacity = Some(held);
        run("solid.remove", json!({"bodies": cores}))?;
    }
    let hollow = capacity.is_some();
    // The pinch land and the flash pocket under the base.
    let mut pocket = Bounds { min: [0.0; 3], max: [0.0; 3] };
    pocket.min[la] = blk.min[la] - 1.0;
    pocket.max[la] = lb.min[la] - o.land;
    let reach = pocket_reach(o.wall, o.bolts);
    pocket.min[lc] = (lb.min[lc] - reach).max(blk.min[lc] + 3.0);
    pocket.max[lc] = (lb.max[lc] + reach).min(blk.max[lc] - 3.0);
    pocket.min[2] = parting - o.flash;
    pocket.max[2] = parting + o.flash;
    let (p0, p1) = world_box(&pocket);
    let flash = host::block(p0, p1, "Blow flash pocket")?;
    host::cut(&mold, &[&flash])?;

    // Cooling lines along the bottle, behind it in each half.
    let mut notes: Vec<String> = Vec::new();
    let mut lines = 0;
    if let Some(d) = o.cooling {
        let gap = d.max(8.0);
        if o.wall < gap + d / 2.0 + 2.0 {
            notes.push(format!("no cooling lines: the wall leaves no room behind the bottle; make it at least {} mm", plan::round((gap + d / 2.0 + 2.0).ceil())));
        } else {
            for w in [lb.min[2] - gap, lb.max[2] + gap] {
                let mut base = [0.0; 3];
                base[la] = blk.min[la] - 1.0;
                base[lc] = lb.mid(lc);
                base[2] = w;
                run("solid.cylinder", json!({
                    "diameter": d, "height": blk.size(la) + 2.0, "base": f.world(base[0], base[1], base[2]), "axis": axis_name,
                    "operation": "cut", "targets": [mold]
                }))?;
                lines += 1;
            }
        }
    }
    // Bolts: two below the base, two near the top, in the wall's middle each side.
    let mut bolts = 0;
    if let Some(d) = o.bolts {
        for a in [blk.min[la] + o.base / 2.0, lb.max[la] - o.wall / 2.0] {
            for c in [lb.min[lc] - o.wall / 2.0, lb.max[lc] + o.wall / 2.0] {
                let (u, v) = at(a, c);
                features::hole(&mold, f, u, v, blk.min[2] - 1.0, blk.max[2], d)?;
                bolts += 1;
            }
        }
    }

    step(0.7, "Splitting the halves")?;
    let mid_uv = (blk.mid(0), blk.mid(1));
    // A timeline step, so a split SolidCraft's boolean refuses (faces of the part a hair off the
    // block's, as on a part turned a few hundredths of a degree) is refused in our words.
    let other = "Blow mold other half".to_string();
    let split = json!({"type": "split", "body": mold, "body_names": [other], "plane": {"type": "custom", "plane": {
        "origin": f.world(mid_uv.0, mid_uv.1, parting), "x_dir": f.world(1.0, 0.0, 0.0), "y_dir": f.world(0.0, 1.0, 0.0)
    }}});
    if host::attempt(split)?.is_err() {
        return Err(PluginError::Unsupported(format!(
            "SolidCraft can't split this mold into its halves. A part turned a few hundredths of a degree off its axis can do this: square `{part}` to its axis, or turn it clearly off it"
        )));
    }
    let b = host::boxes(&[&mold, &other])?;
    let (a_half, b_half) = if f.local(b[0].0)[2] < f.local(b[1].0)[2] { (mold, other) } else { (other, mold) };
    let a_half = host::rename(&a_half, "Blow mold half A")?;
    let b_half = host::rename(&b_half, "Blow mold half B")?;

    // Keys: one on one side, two on the other, so the halves close one way only.
    let mut key_at = Vec::new();
    if let Some((d, clearance)) = o.keys {
        let (c0, c1) = (lb.min[lc] - o.wall / 2.0, lb.max[lc] + o.wall / 2.0);
        key_at = vec![at(lb.min[la] + 0.5 * height, c0), at(lb.min[la] + 0.3 * height, c1), at(lb.min[la] + 0.7 * height, c1)];
        features::keys(&b_half, &a_half, f, &key_at, |_, _| parting, d, clearance)?;
    }
    // Vents: shallow grooves across half B's parting face, a third and two thirds up the bottle.
    let mut vents = 0;
    if let Some(depth) = o.vents {
        for t in [1.0 / 3.0, 2.0 / 3.0] {
            let mut v = Bounds { min: [0.0; 3], max: [0.0; 3] };
            let a = lb.min[la] + t * height;
            v.min[la] = a - 3.0;
            v.max[la] = a + 3.0;
            v.min[lc] = blk.min[lc] - 1.0;
            v.max[lc] = blk.max[lc] + 1.0;
            v.min[2] = parting - 0.5;
            v.max[2] = parting + depth;
            let (v0, v1) = world_box(&v);
            let groove = host::block(v0, v1, "Blow vent")?;
            host::cut(&b_half, &[&groove])?;
            vents += 1;
        }
    }

    host::colour(&a_half, A_COLOUR)?;
    host::colour(&b_half, B_COLOUR)?;
    if o.hide_part {
        host::hide(&[part])?;
    }
    let widest = lb.size(lc).max(lb.size(2));
    let ratio = if neck_d > 0.0 { widest / (neck_d * k) } else { 0.0 };
    notes.push(format!(
        "blow-up ratio {}: the bottle's widest across ({} mm) over its neck ({} mm); a parison stretched further has a thinner wall there, so check it against your plastic and parison",
        plan::round(ratio),
        plan::round(widest),
        plan::round(neck_d * k)
    ));
    if let Some(c) = capacity {
        notes.push(format!("it holds {} ml to the top of its neck, as drawn", plan::round(c / k.powi(3) / 1000.0)));
    }
    if hollow {
        notes.push("the bottle was drawn hollow: the steel that would fill it is taken out, so the mold has its outside only; the parison and the air make its wall".into());
    }
    host::reveal(&[&a_half, &b_half])?;
    let r = plan::round;
    let mut reply = json!({
        "summary": format!(
            "Made Blow mold half A and B for {part}, a {} x {} x {} mm block, opening along {}.",
            r(b1[0] - b0[0]), r(b1[1] - b0[1]), r(b1[2] - b0[2]), f.axis_name()
        ),
        "part": part,
        "halves": [a_half, b_half],
        "opens_along": f.axis_name(),
        "axis": axis_name,
        "parting": {"origin": f.world(mid_uv.0, mid_uv.1, parting), "normal": f.normal()},
        "hollow": hollow,
        "capacity_ml": capacity.map(|c| r(c / k.powi(3) / 1000.0)),
        "plastic_cm3": r(volume / 1000.0),
        "neck_diameter_mm": r(neck_d),
        "blow_up_ratio": r(ratio),
        "pinch_land_mm": o.land,
        "flash_pocket_depth_mm": o.flash,
        "flash_pocket_width_mm": r(pocket.size(lc)),
        "shrink_percent": o.shrink,
        "keys": key_at.len(),
        "bolt_holes": bolts,
        "vents": vents,
        "cooling_lines": lines,
        "notes": notes,
        "host_calls": host::calls(),
    });
    ready.tell(&mut reply, o.wall, (0..3).map(|i| b1[i] - b0[i]).fold(0.0, f64::max));
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flash_pocket_stops_short_of_the_lower_bolt_holes() {
        // Defaults: a 15 mm wall, 5.5 mm bolts in its middle: the hole starts 4.75 mm out, so
        // the pocket stops at 3.25, leaving 1.5 mm of metal (#51).
        assert!((pocket_reach(15.0, Some(5.5)) - 3.25).abs() < 1e-9);
        // A thin wall: the pocket keeps to the bottle's edge rather than run into the holes.
        assert!((pocket_reach(8.5, Some(5.5)) - 0.0).abs() < 1e-9);
        // A thick wall or no bolts: the full 5 mm.
        assert!((pocket_reach(30.0, Some(5.5)) - 5.0).abs() < 1e-9);
        assert!((pocket_reach(15.0, None) - 5.0).abs() < 1e-9);
        // Every reach keeps the metal between pocket and hole.
        for wall in [8.5, 10.0, 15.0, 20.0] {
            let hole_edge = wall / 2.0 - 5.5 / 2.0;
            assert!(hole_edge - pocket_reach(wall, Some(5.5)) >= plan::MIN_MATERIAL - 1e-9);
        }
    }

    #[test]
    fn the_base_holds_the_lower_bolt_holes_with_metal_either_side() {
        let e = check_base(8.4, Some(5.5)).unwrap_err();
        assert!(e.contains("at least 8.5 mm"), "{e}");
        assert!(check_base(8.5, Some(5.5)).is_ok());
        assert!(check_base(20.0, Some(5.5)).is_ok());
        assert!(check_base(4.0, None).is_ok());
    }
}
