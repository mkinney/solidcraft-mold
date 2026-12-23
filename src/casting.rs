//! The two-part casting mold: a block around the part (or parts), split on a flat parting plane,
//! to pour resin, plaster or wax into.
//!
//! 1. copy each part (grown by the shrink allowance) as its cavity;
//! 2. read the parts' triangles and find the parting plane (the widest section, halfway, a height,
//!    or a face picked), and where the halves would lock on the casting (undercuts);
//! 3. box the cavities in with the wall all round and cut them out;
//! 4. pour from the top (world Z, whichever way the mold opens): a spout down to each part's
//!    highest point, or one sprue and runners along the parting plane to every part; vents up
//!    from the other high points; clamp bolt holes at the corners;
//! 5. split on the parting plane into a top and a bottom half;
//! 6. registration keys: bumps on the bottom half, matching sockets in the top.

use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::{Columns, Mesh};
use crate::plan::{self, Bounds, Frame, Parting, Side};
use crate::survey::Survey;
use serde_json::{Value, json};

const GRID: usize = 32;
const HEIGHTS: usize = 48;
/// Columns per part when looking for where to pour and vent.
const POUR_GRID: usize = 20;
/// How far below a high point the spout and vents start, so they open into the cavity.
const OVERLAP: f64 = 0.2;
const MAX_PARTS: usize = 8;
pub const TOP_COLOUR: &str = "#5b8def";
pub const BOTTOM_COLOUR: &str = "#e8a33d";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pour {
    /// A spout down to each part's highest point.
    Top,
    /// One sprue and runners along the parting plane to each part.
    Runners,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub bodies: Vec<String>,
    pub frame: Frame,
    pub parting: Parting,
    pub parting_face: Option<(String, [f64; 3])>,
    pub wall: f64,
    pub shrink: f64,
    pub keys: Option<(f64, f64)>,
    pub pour: Pour,
    pub spout: Option<f64>,
    pub runner: f64,
    pub vents: usize,
    pub vent_diameter: f64,
    pub bolts: Option<f64>,
    pub draft: f64,
    pub show_draft: bool,
    pub hide_part: bool,
    pub lay_out: bool,
}

pub fn num(p: &Value, k: &str, d: f64) -> f64 {
    p.get(k).and_then(Value::as_f64).unwrap_or(d)
}
pub fn flag(p: &Value, k: &str, d: bool) -> bool {
    p.get(k).and_then(Value::as_bool).unwrap_or(d)
}
pub fn positive(p: &Value, k: &str, d: f64) -> Result<f64, PluginError> {
    let x = num(p, k, d);
    if x.is_finite() && x > 0.0 { Ok(x) } else { Err(invalid(k, "must be more than 0")) }
}
pub fn frame(p: &Value) -> Result<Frame, PluginError> {
    match p.get("pull").and_then(Value::as_str).unwrap_or("Z") {
        "X" => Ok(Frame::new(0)),
        "Y" => Ok(Frame::new(1)),
        "Z" => Ok(Frame::new(2)),
        other => Err(invalid("pull", format!("`{other}` is not X, Y or Z"))),
    }
}
/// The flat parting choices; `face` reads the picked face.
pub fn flat_parting(p: &Value, choice: &str) -> Result<(Parting, Option<(String, [f64; 3])>), PluginError> {
    Ok(match choice {
        "widest" => (Parting::Widest, None),
        "middle" => (Parting::Middle, None),
        "height" => (Parting::Height(num(p, "parting_height", 10.0)), None),
        "face" => {
            let point = host::picked_face_point(p, "parting_face")?.ok_or_else(|| invalid("parting_face", "pick the flat face to part at"))?;
            let body = p["parting_face"][0]["body"].as_str().unwrap_or_default().to_string();
            (Parting::Widest, Some((body, point)))
        }
        other => return Err(invalid("parting", format!("`{other}` is not a parting choice"))),
    })
}
pub fn shrink(p: &Value, d: f64) -> Result<f64, PluginError> {
    let s = num(p, "shrink", d);
    if (0.0..=10.0).contains(&s) { Ok(s) } else { Err(invalid("shrink", "must be between 0 and 10 %")) }
}
/// The registration keys: their diameter and clearance, `None` when switched off. The defaults are
/// the entry's own (the casting mold's keys are 6 mm with 0.2 mm clearance, the injection mold's
/// 8 mm with 0.1 mm), the same as in plugin.json.
pub fn keys(p: &Value, d: bool, diameter: f64, clearance: f64) -> Result<Option<(f64, f64)>, PluginError> {
    if !flag(p, "keys", d) {
        return Ok(None);
    }
    let clearance = num(p, "key_clearance", clearance);
    if !(0.0..=2.0).contains(&clearance) {
        return Err(invalid("key_clearance", "must be between 0 and 2 mm"));
    }
    Ok(Some((positive(p, "key_diameter", diameter)?, clearance)))
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let bodies = host::picked_bodies(p, "body")?;
        if bodies.len() > MAX_PARTS {
            return Err(invalid("body", format!("at most {MAX_PARTS} parts in one mold")));
        }
        let (parting, parting_face) = flat_parting(p, p.get("parting").and_then(Value::as_str).unwrap_or("widest"))?;
        let pour = match p.get("pour").and_then(Value::as_str).unwrap_or("top") {
            "top" => Pour::Top,
            "runners" => Pour::Runners,
            other => return Err(invalid("pour", format!("`{other}` is not top or runners"))),
        };
        let vents = p.get("vents").and_then(Value::as_u64).unwrap_or(2);
        if vents > 8 {
            return Err(invalid("vents", "at most 8"));
        }
        Ok(Options {
            bodies,
            frame: frame(p)?,
            parting,
            parting_face,
            wall: positive(p, "wall", 12.0)?,
            shrink: shrink(p, 0.0)?,
            keys: keys(p, true, 6.0, 0.2)?,
            pour,
            spout: if flag(p, "spout", true) { Some(positive(p, "spout_diameter", 8.0)?) } else { None },
            runner: positive(p, "runner_diameter", 5.0)?,
            vents: vents as usize,
            vent_diameter: positive(p, "vent_diameter", 2.0)?,
            bolts: if flag(p, "bolts", true) { Some(positive(p, "bolt_diameter", 3.4)?) } else { None },
            draft: num(p, "draft_angle", 1.0).clamp(0.0, 30.0),
            show_draft: flag(p, "show_draft", false),
            hide_part: flag(p, "hide_part", true),
            lay_out: flag(p, "lay_out", false),
        })
    }
}

/// A part ready to mold: its name, cavity body, and grown mesh (world).
pub struct Prepared {
    pub part: String,
    pub cavity: String,
    pub mesh: Mesh,
    /// The cavity's exact world box (the mesh's corners can fall short of a curved face's).
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// The cavity's volume (the part's, grown by the shrink allowance), mm³.
    pub volume: f64,
}

/// The exact box round all the cavities, in a frame.
pub fn local_bounds(prepared: &[Prepared], f: Frame) -> Bounds {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in prepared {
        let (a, b) = (f.local(p.min), f.local(p.max));
        for i in 0..3 {
            lo[i] = lo[i].min(a[i].min(b[i]));
            hi[i] = hi[i].max(a[i].max(b[i]));
        }
    }
    Bounds { min: lo, max: hi }
}

/// Copies each part as its cavity, grown by the shrink allowance about the part's middle, with
/// its mesh grown the same.
pub fn prepare(parts: &[String], shrink: f64) -> Result<Vec<Prepared>, PluginError> {
    let factor = 1.0 + shrink / 100.0;
    parts
        .iter()
        .map(|part| {
            let (min, max, volume) = host::solid_box(part)?;
            let mesh = host::part_mesh(part, min, max)?;
            let cavity = host::copy(part, "Mold cavity")?;
            let centre = [0, 1, 2].map(|i| (min[i] + max[i]) / 2.0);
            if shrink > 0.0 {
                run("solid.scale", json!({"bodies": [cavity], "factor": factor, "origin": centre}))?;
            }
            let grow = |p: [f64; 3]| [0, 1, 2].map(|i| centre[i] + (p[i] - centre[i]) * factor);
            Ok(Prepared { part: part.clone(), cavity, mesh: mesh.scaled(centre, factor), min: grow(min), max: grow(max), volume: volume * factor.powi(3) })
        })
        .collect()
}

/// The parting height (w) for the flat choices.
pub fn flat_height(o_parting: Parting, face: &Option<(String, [f64; 3])>, f: Frame, survey: &Survey) -> Result<f64, PluginError> {
    if let Some((body, point)) = face {
        let r = run("inspect.classify_points", json!({"body": body, "points": [point]}))?;
        let normal = host::triple(&r["results"][0]["normal"]);
        let square = normal.is_some_and(|n| (n[0] * f.normal()[0] + n[1] * f.normal()[1] + n[2] * f.normal()[2]).abs() > 0.999);
        if !square {
            return Err(invalid("parting_face", format!("pick a flat face square to Opens along ({})", f.axis_name())));
        }
        return Ok(f.local(*point)[2]);
    }
    let bounds = &survey.grid.bounds;
    let heights = plan::sample_heights(bounds, HEIGHTS);
    plan::parting_height(o_parting, bounds, &heights, &survey.counts(&heights), |h| survey.base_under(h), |h| survey.top_over(h)).map_err(|e| invalid("parting_height", e))
}

/// Refuses a flat parting plane that only touches the part, at a spot or an edge (the
/// lowest point of a tilted base, say): the cavity would be closed inside one half, and the
/// casting could never come out (#27). The plane has to cut through the part somewhere (a narrow
/// neck will do), or lie on a flat face of it: one that a good share of the outline stands on.
pub fn check_parting_opens(survey: &Survey, h: f64) -> Result<(), PluginError> {
    let tol = plan::LEVEL;
    let through = survey.runs.iter().flatten().any(|&(a, b)| a < h - tol && b > h + tol);
    let on_face = survey.runs.iter().filter(|r| r.iter().any(|&(a, b)| (a - h).abs() <= tol || (b - h).abs() <= tol)).count();
    let outline = survey.runs.iter().filter(|r| !r.is_empty()).count();
    if through || on_face * 20 >= outline {
        return Ok(());
    }
    let bounds = &survey.grid.bounds;
    let heights = plan::sample_heights(bounds, HEIGHTS);
    let fit = plan::parting_height(Parting::Widest, bounds, &heights, &survey.counts(&heights), |x| survey.base_under(x), |x| survey.top_over(x)).unwrap_or(bounds.mid(2));
    Err(invalid(
        "parting_height",
        format!(
            "a parting {} mm above the part's base only touches it, so the cavity would be closed inside one half: give a height that cuts through the part, such as {} mm (its widest section)",
            plan::round(h - bounds.min[2]),
            plan::round(fit - bounds.min[2])
        ),
    ))
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let f = o.frame;
    plan::check_wall(o.wall, o.keys, o.bolts).map_err(|e| invalid("wall", e))?;
    if o.pour == Pour::Runners && f.w != 2 {
        return Err(invalid("pour", "runners run along the parting plane, so they need the mold to open along Z: pour from the top instead"));
    }
    let parts = host::parts(&o.bodies, true)?;
    step(0.0, "Reading the parts")?;
    let prepared = prepare(&parts, o.shrink)?;
    let all = Mesh::merged(&prepared.iter().map(|p| p.mesh.clone()).collect::<Vec<_>>());
    let local = all.local(f);
    let bounds = local_bounds(&prepared, f);

    step(0.2, "Finding the parting plane")?;
    let survey = Survey::new(&local, bounds, GRID);
    let parting = flat_height(o.parting, &o.parting_face, f, &survey)?;
    check_parting_opens(&survey, parting)?;
    let undercuts = survey.undercuts(|_, _| parting);

    step(0.4, "Cutting the cavity")?;
    let blk = plan::block(&bounds, o.wall);
    let (bmin, bmax) = (f.world(blk.min[0], blk.min[1], blk.min[2]), f.world(blk.max[0], blk.max[1], blk.max[2]));
    let (wmin, wmax) = ([0, 1, 2].map(|i| bmin[i].min(bmax[i])), [0, 1, 2].map(|i| bmin[i].max(bmax[i])));
    let mold = host::block(wmin, wmax, "Mold")?;
    let cavities: Vec<&str> = prepared.iter().map(|p| p.cavity.as_str()).collect();
    host::cut(&mold, &cavities)?;

    // Pouring is by gravity: always down world Z.
    step(0.55, "Cutting the spouts, vents and bolt holes")?;
    let pour = Frame::new(2);
    let top_z = wmax[2];
    let mut notes: Vec<String> = Vec::new();
    let mut spouts: Vec<Value> = Vec::new();
    let mut vents = 0;
    let hub = if o.pour == Pour::Runners { Some(sprue_hub(&all, &bounds, parting, o)?) } else { None };
    if let (Some(d), Some(h)) = (o.spout, hub) {
        // The sprue: from the top down to the runners on the parting plane.
        features::spout(&mold, pour, h.0, h.1, parting - o.runner / 2.0, top_z, d)?;
        spouts.push(json!({"sprue": pour.world(h.0, h.1, top_z).map(plan::round), "diameter": d}));
    }
    for p in &prepared {
        let (pa, pb) = (p.min, p.max);
        let s = Survey::new(&p.mesh, Bounds { min: pa, max: pb }, POUR_GRID);
        let tops = s.tops();
        let middle = (s.grid.bounds.mid(0), s.grid.bounds.mid(1));
        let mut spout_at: Option<(f64, f64)> = None;
        match (o.spout, hub) {
            (Some(_), Some(h)) => {
                // A runner from the hub to the nearest of this part's columns cut by the plane.
                let target = (0..s.grid.columns())
                    .filter(|&c| s.runs[c].iter().any(|&(lo, hi)| lo <= parting && parting <= hi))
                    .min_by(|&x, &y| dist(s.grid.column(x), h).total_cmp(&dist(s.grid.column(y), h)));
                match target {
                    Some(c) => {
                        let (u, v) = s.grid.column(c);
                        let len = dist((u, v), h);
                        if len > 1e-6 {
                            let axis = [(u - h.0) / len, (v - h.1) / len, 0.0];
                            run("solid.cylinder", json!({
                                "diameter": o.runner, "height": len + o.runner / 2.0, "base": [h.0, h.1, parting], "axis": axis,
                                "operation": "cut", "targets": [mold]
                            }))?;
                        }
                    }
                    None => notes.push(format!("no runner to `{}`: the parting plane does not cross it", p.part)),
                }
            }
            (Some(d), None) => match plan::spout_column(&s.grid, &tops, middle) {
                Some(c) => {
                    let top_at = |(x, y): (f64, f64)| Columns::new(&p.mesh).runs(x, y).last().map(|r| r.1);
                    let ((u, v), top) = plan::centred_spout(s.grid.column(c), tops[c], top_at(middle), middle);
                    features::spout(&mold, pour, u, v, top.unwrap_or(pb[2]) - OVERLAP, top_z, d)?;
                    spouts.push(json!({"part": p.part, "at": pour.world(u, v, top_z).map(plan::round), "diameter": d}));
                    spout_at = Some((u, v));
                }
                None => notes.push(format!("no spout for `{}`: no high point was found", p.part)),
            },
            _ => {}
        }
        let spacing = (o.spout.unwrap_or(0.0) / 2.0 + o.vent_diameter / 2.0 + 3.0).max(o.vent_diameter + 3.0);
        let vent_cols = plan::vent_columns(&s.grid, &tops, spout_at, o.vents, spacing);
        for &c in &vent_cols {
            let (u, v) = s.grid.column(c);
            features::hole(&mold, pour, u, v, tops[c].unwrap_or(pb[2]) - OVERLAP, top_z, o.vent_diameter)?;
        }
        vents += vent_cols.len();
        if vent_cols.len() < o.vents {
            notes.push(format!("{} of {} vents on `{}`: it has no more high points far enough apart", vent_cols.len(), o.vents, p.part));
        }
    }
    let bolt_holes = match o.bolts {
        Some(d) => features::bolts(&mold, f, &bounds, &blk, o.wall, d)?,
        None => 0,
    };

    step(0.75, "Splitting the mold")?;
    let (uc, vc) = (bounds.mid(0), bounds.mid(1));
    let reply = run("solid.split_body", json!({"body": mold, "plane": {"origin": f.world(uc, vc, parting), "normal": f.normal()}}))?;
    let other = host::created(&reply, "solid.split_body")?;
    let b = host::boxes(&[&mold, &other])?;
    let (top, bottom) = if f.local(b[0].0)[2] > f.local(b[1].0)[2] { (mold, other) } else { (other, mold) };
    let top = host::rename(&top, "Mold top")?;
    let bottom = host::rename(&bottom, "Mold bottom")?;

    let mut key_at = o.keys.map(|_| plan::key_positions(&bounds, o.wall, Side::High)).unwrap_or_default();
    if let (Some(h), Some((d, _))) = (hub, o.keys) {
        // A key where the sprue comes down would cut into it: leave that one out.
        let room = (d + o.spout.unwrap_or(0.0)) / 2.0 + 2.0;
        let before = key_at.len();
        key_at.retain(|&k| dist(k, h) > room);
        if key_at.len() < before {
            notes.push("one key left out: the sprue is where it would go".into());
        }
    }
    if let Some((d, clearance)) = o.keys {
        step(0.9, "Adding the registration keys")?;
        features::keys(&top, &bottom, f, &key_at, |_, _| parting, d, clearance)?;
    }

    host::colour(&top, TOP_COLOUR)?;
    host::colour(&bottom, BOTTOM_COLOUR)?;
    if o.hide_part {
        host::hide(&parts.iter().map(String::as_str).collect::<Vec<_>>())?;
    }
    if o.show_draft {
        features::show_draft(f, o.draft)?;
    }
    if o.lay_out {
        features::lay_out(&top, f, &blk, parting)?;
    }
    step(1.0, "Done")?;
    host::reveal(&[&top, &bottom])?;

    let (undercut_reply, undercut_note) = features::undercut_report(&survey.grid, f, &undercuts);
    notes.extend(undercut_note);
    let r = plan::round;
    Ok(json!({
        "summary": format!(
            "Made {top} and {bottom}, a {} x {} x {} mm block round {}, opening along {}.",
            r(wmax[0] - wmin[0]), r(wmax[1] - wmin[1]), r(wmax[2] - wmin[2]), parts.join(", "), f.axis_name()
        ),
        "parts": parts,
        "halves": {"top": top, "bottom": bottom},
        "opens_along": f.axis_name(),
        "parting_plane": {"origin": f.world(r(uc), r(vc), r(parting)).map(r), "normal": f.normal()},
        "block_mm": [r(wmax[0] - wmin[0]), r(wmax[1] - wmin[1]), r(wmax[2] - wmin[2])],
        "shrink_percent": o.shrink,
        "keys": key_at.len(),
        "host_calls": host::calls(),
        "spout": spouts.first().cloned().unwrap_or(Value::Null),
        "spouts": spouts,
        "vents": vents,
        "bolt_holes": bolt_holes,
        "undercuts": undercut_reply,
        "notes": notes,
    }))
}

/// Where the sprue meets the runners: the middle of the parts, moved off any part (toward -v)
/// until clear of it on the parting plane by the sprue's width.
fn sprue_hub(all: &Mesh, bounds: &Bounds, parting: f64, o: &Options) -> Result<(f64, f64), PluginError> {
    let columns = Columns::new(all);
    let clear = o.spout.unwrap_or(o.runner) / 2.0 + o.runner + 2.0;
    let hit = |u: f64, v: f64| {
        (0..16).any(|k| {
            let a = std::f64::consts::TAU * k as f64 / 16.0;
            let (x, y) = (u + clear * a.cos(), v + clear * a.sin());
            columns.runs(x, y).iter().any(|&(lo, hi)| lo <= parting + clear && hi >= parting - clear)
        }) || columns.runs(u, v).iter().any(|&(lo, hi)| lo <= parting + clear && hi >= parting - clear)
    };
    let (u, mut v) = (bounds.mid(0), bounds.mid(1));
    while hit(u, v) {
        v -= 1.0;
        if v < bounds.min[1] - o.wall / 2.0 {
            return Err(invalid("pour", "no room for the sprue between the parts or beside them: make the wall thicker, or pour from the top"));
        }
    }
    Ok((u, v))
}

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}
