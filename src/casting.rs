//! The two-part casting mold: a block around the part (or parts), split on a flat parting plane,
//! to pour resin, plaster or wax into.
//!
//! 1. copy each part (grown by the shrink allowance) as its cavity, made into a solid if it is a
//!    mesh ([`mesh_part`]);
//! 2. read the parts' triangles and find the parting plane (the widest section, halfway, a height,
//!    or a face picked), and where the halves would lock on the casting (undercuts);
//! 3. box the cavities in with the wall all round;
//! 4. pour from the top (world Z, whichever way the mold opens): a spout down to each part's
//!    highest point, or one sprue and runners along the parting plane to every part; vents up
//!    from the other high points; clamp bolt holes at the corners; then the cavities are cut out;
//! 5. split on the parting plane into a top and a bottom half. Where the triangles can't tell that
//!    the plane opens every cavity, the cavities are cut out and the mold is split before step 4,
//!    and neither half may have a cavity closed inside it: a spout or a vent would hide one;
//! 6. registration keys: bumps on the bottom half, matching sockets in the top.

use crate::check::{self, Asked, Check, Kind, Own};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::{Columns, Mesh};
use crate::mesh_part::{self, MeshPart};
use crate::plan::{self, Bounds, Frame, Parting, Side};
use crate::survey::Survey;
use serde_json::{Value, json};

const GRID: usize = 32;
/// Slices to look for the widest section in.
pub const HEIGHTS: usize = 48;
/// Columns per part when looking for where to pour and vent.
const POUR_GRID: usize = 20;
/// How far below a high point the spout and vents start, so they open into the cavity.
const OVERLAP: f64 = 0.2;
const MAX_PARTS: usize = 8;
/// The most triangles the parts may have together for the block with their cavities to be read
/// back: well under `host::MESH_LIMIT`, as faces that cross are cut into more.
const CAVITY_TRIANGLES: usize = 12000;
const TOP_COLOUR: &str = "#5b8def";
const BOTTOM_COLOUR: &str = "#e8a33d";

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
    /// How far a mesh too fine to read may be moved to reduce it, mm; 0 reduces none.
    pub reduce_within: f64,
    pub keys: Option<(f64, f64)>,
    pub pour: Pour,
    pub spout: Option<f64>,
    pub runner: f64,
    pub vents: usize,
    pub vent_diameter: f64,
    pub bolts: Option<f64>,
    pub draft: f64,
    /// Ask Moldability about the part (#16).
    pub check_first: bool,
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
/// How far a mesh too fine to read may be moved to reduce it.
pub fn reduce_within(p: &Value) -> Result<f64, PluginError> {
    let within = num(p, "reduce_within", mesh_part::REDUCE_WITHIN);
    let most = mesh_part::REDUCE_WITHIN_MOST;
    if (0.0..=most).contains(&within) { Ok(within) } else { Err(invalid("reduce_within", format!("must be between 0 and {most} mm"))) }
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
            reduce_within: reduce_within(p)?,
            keys: keys(p, true, 6.0, 0.2)?,
            pour,
            spout: if flag(p, "spout", true) { Some(positive(p, "spout_diameter", 8.0)?) } else { None },
            runner: positive(p, "runner_diameter", 5.0)?,
            vents: vents as usize,
            vent_diameter: positive(p, "vent_diameter", 2.0)?,
            bolts: if flag(p, "bolts", true) { Some(positive(p, "bolt_diameter", 3.4)?) } else { None },
            draft: num(p, "draft_angle", 1.0).clamp(0.0, 30.0),
            check_first: flag(p, "check_first", true),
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
    // Every part measured first, so a mesh is refused before anything is made.
    let bodies = parts.iter().map(|part| host::measured(part)).collect::<Result<Vec<_>, _>>()?;
    for (part, body) in parts.iter().zip(&bodies) {
        host::refuse_mesh(part, body)?;
    }
    parts.iter().zip(&bodies).map(|(part, body)| prepare_solid(part, body, shrink)).collect()
}

/// [`prepare`] for parts that can be meshes too: all of them ready to mold, and which are meshes.
/// Every part is measured first, so a mesh that is not closed is refused before anything is made. One
/// over the limits is reduced, if that moves its surface no more than `reduce_within` mm.
fn prepare_any(parts: &[String], shrink: f64, reduce_within: f64) -> Result<(Vec<Prepared>, Vec<MeshPart>), PluginError> {
    let bodies = parts.iter().map(|part| host::measured(part)).collect::<Result<Vec<_>, _>>()?;
    let mut found = parts.iter().zip(&bodies).map(|(part, body)| mesh_part::find_or_reduce(part, body, reduce_within)).collect::<Result<Vec<_>, _>>()?;
    let prepared: Vec<Prepared> = parts
        .iter()
        .zip(&bodies)
        .zip(&found)
        .map(|((part, body), mesh)| match mesh {
            Some(m) => {
                let (cavity, mesh) = mesh_part::solid_copy(m, "Mold cavity")?;
                let size = host::solid_box(&cavity)?;
                grown(part, cavity, mesh, size, shrink)
            }
            None => prepare_solid(part, body, shrink),
        })
        .collect::<Result<_, _>>()?;
    // The solid's volume: the mesh's own is wrong when some of its triangles are turned. (A reduced one's is
    // compared with it.)
    for (m, p) in found.iter_mut().zip(&prepared).filter_map(|(m, p)| Some((m.as_mut().filter(|m| m.reduced.is_none())?, p))) {
        m.volume = p.volume / (1.0 + shrink / 100.0).powi(3);
    }
    Ok((prepared, found.into_iter().flatten().collect()))
}

/// The mold between two corners, for judging the size of the meshes in it.
pub fn around(prepared: &[Prepared], (min, max): ([f64; 3], [f64; 3]), beside: f64) -> mesh_part::Around {
    let long = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| b[i] - a[i]).fold(0.0, f64::max);
    mesh_part::Around { beside, mold: long(min, max), part: prepared.iter().map(|p| long(p.min, p.max)).fold(0.0, f64::max) }
}

fn prepare_solid(part: &str, body: &Value, shrink: f64) -> Result<Prepared, PluginError> {
    let size = host::solid_box_of(part, body)?;
    let mesh = host::part_mesh(part, size.0, size.1)?;
    let cavity = host::copy(part, "Mold cavity")?;
    grown(part, cavity, mesh, size, shrink)
}

/// A part's cavity and mesh, both the part's size, grown by the shrink allowance.
fn grown(part: &str, cavity: String, mesh: Mesh, (min, max, volume): ([f64; 3], [f64; 3], f64), shrink: f64) -> Result<Prepared, PluginError> {
    let factor = 1.0 + shrink / 100.0;
    let centre = [0, 1, 2].map(|i| (min[i] + max[i]) / 2.0);
    if shrink > 0.0 {
        run("solid.scale", json!({"bodies": [cavity], "factor": factor, "origin": centre}))?;
    }
    let grow = |p: [f64; 3]| [0, 1, 2].map(|i| centre[i] + (p[i] - centre[i]) * factor);
    Ok(Prepared { part: part.to_string(), cavity, mesh: mesh.scaled(centre, factor), min: grow(min), max: grow(max), volume: volume * factor.powi(3) })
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
    if o_parting == Parting::Widest {
        return Ok(survey.widest(HEIGHTS));
    }
    plan::parting_height(o_parting, &survey.grid.bounds, &[], &[], |h| h, |h| h).map_err(|e| invalid("parting_height", e))
}

/// A separate piece of a part, or several whose cavities run into each other ([`joined`]): its
/// cavity has to open at the parting plane on its own.
#[derive(Clone)]
struct Piece<'a> {
    /// The part it is of (or parts), and whether that has other pieces.
    of: Vec<(&'a str, bool)>,
    /// In the mold's frame.
    mesh: Mesh,
    bounds: Bounds,
    /// How closely the heights in `bounds` and `mesh` are known.
    slack: f64,
    /// How much further than `bounds` says a curved face can reach.
    sag: f64,
}

/// A piece whose cavity the parting plane doesn't open by itself.
struct Closed<'a> {
    piece: &'a Piece<'a>,
    fails: &'static str,
    /// The plane is at the piece's very end, or too near it to tell. SolidCraft counts a cavity
    /// that the plane touches at a spot as open, so the split halves can't settle this one.
    at_end: bool,
}

fn pieces(prepared: &[Prepared], f: Frame) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    for p in prepared {
        let exact = local_bounds(std::slice::from_ref(p), f);
        let local = p.mesh.local(f);
        let meshes = local.solids();
        if meshes.len() < 2 {
            out.push(Piece { of: vec![(&p.part, false)], mesh: local, bounds: exact, slack: plan::LEVEL, sag: 0.0 });
            continue;
        }
        // Only the whole part's box is exact. The mesh was moved to meet its low corner, by no
        // more than the two differ in height.
        let (a, b) = local.bounds();
        let slack = plan::LEVEL + (exact.size(2) - (b[2] - a[2])).abs();
        let sag = host::mesh_sag((0..3).map(|i| exact.size(i)).fold(0.0, f64::max));
        out.extend(meshes.into_iter().map(|mesh| {
            let (min, max) = mesh.bounds();
            Piece { of: vec![(&p.part, true)], mesh, bounds: Bounds { min, max }, slack, sag }
        }));
    }
    out
}

/// Whether the boxes of any two pieces meet, so that their cavities may be one.
fn any_meet(pieces: &[Piece]) -> bool {
    pieces.iter().enumerate().any(|(i, p)| {
        pieces[i + 1..].iter().any(|q| {
            let room = p.slack + p.sag + q.slack + q.sag;
            (0..3).all(|k| p.bounds.min[k] <= q.bounds.max[k] + room && q.bounds.min[k] <= p.bounds.max[k] + room)
        })
    })
}

/// The pieces, with those whose cavities are one in the mold put together. `cavities` are the
/// hollows of the block they were cut from, so SolidCraft has decided which run into each other.
fn joined<'a>(pieces: &[Piece<'a>], cavities: &[Mesh]) -> Vec<Piece<'a>> {
    let columns: Vec<Columns> = cavities.iter().map(Columns::new).collect();
    let mut out: Vec<(Option<usize>, Piece)> = Vec::new();
    for p in pieces {
        // The cavity round a point well inside the piece: the middle of its longest column.
        let s = Survey::new(&p.mesh, p.bounds, GRID);
        let longest = (0..s.grid.columns())
            .flat_map(|c| s.runs[c].iter().map(move |&(a, b)| (c, a, b)))
            .max_by(|x, y| (x.2 - x.1).total_cmp(&(y.2 - y.1)));
        let cavity = longest.and_then(|(c, a, b)| {
            let ((u, v), w) = (s.grid.column(c), (a + b) / 2.0);
            (0..cavities.len())
                .filter(|&i| columns[i].runs(u, v).iter().any(|&(lo, hi)| lo <= w && w <= hi))
                .min_by(|&x, &y| cavities[x].signed_volume().abs().total_cmp(&cavities[y].signed_volume().abs()))
        });
        match out.iter_mut().find(|(c, _)| c.is_some() && *c == cavity) {
            Some((_, q)) => {
                q.of.extend(&p.of);
                q.mesh = Mesh::merged(&[q.mesh.clone(), p.mesh.clone()]);
                for i in 0..3 {
                    q.bounds.min[i] = q.bounds.min[i].min(p.bounds.min[i]);
                    q.bounds.max[i] = q.bounds.max[i].max(p.bounds.max[i]);
                }
                q.slack = q.slack.max(p.slack);
                q.sag = q.sag.max(p.sag);
            }
            None => out.push((cavity, p.clone())),
        }
    }
    out.into_iter().map(|(_, p)| p).collect()
}

/// The pieces whose cavity a parting at `h` leaves closed inside one half, where the casting could
/// never come out (#27, #31), unless it runs into another part's. A piece has to reach both sides
/// of the plane (a narrow neck will do), or lie on it with a flat face: one that a good share of
/// its outline stands on.
fn closed_at<'a>(pieces: &'a [Piece<'a>], h: f64) -> Vec<Closed<'a>> {
    pieces
        .iter()
        .filter_map(|p| {
            let gap = (p.bounds.min[2] - h).max(h - p.bounds.max[2]);
            if gap < -p.slack {
                return None;
            }
            if gap > p.slack {
                return Some(Closed { piece: p, fails: "misses", at_end: gap <= p.slack + p.sag });
            }
            let s = Survey::new(&p.mesh, p.bounds, GRID);
            let on_face = s.runs.iter().filter(|r| r.iter().any(|&(a, b)| (a - h).abs() <= p.slack || (b - h).abs() <= p.slack)).count();
            let outline = s.runs.iter().filter(|r| !r.is_empty()).count();
            (on_face * 20 < outline).then_some(Closed { piece: p, fails: "only touches", at_end: true })
        })
        .collect()
}

/// The refusal of a parting at `h` that leaves `closed` inside one half, with a height that opens
/// every piece, if there is one.
fn closed_inside(pieces: &[Piece], closed: &[Closed], survey: &Survey, h: f64) -> PluginError {
    let bounds = &survey.grid.bounds;
    let above = |w: f64| plan::round(w - bounds.min[2]);
    let widest = survey.widest(HEIGHTS);
    if pieces.len() == 1 {
        let fails = closed.first().map_or("does not open", |c| c.fails);
        return invalid(
            "parting_height",
            format!(
                "a parting {} mm above the part's base {fails} it, so the cavity would be closed inside one half: give a height that cuts through the part, such as {} mm (its widest section)",
                above(h),
                above(widest)
            ),
        );
    }
    let one_part = pieces.iter().flat_map(|p| &p.of).all(|o| o.0 == pieces[0].of[0].0);
    let (base, each) = if one_part { ("the part's", "piece") } else { ("the lowest part's", "part") };
    // The middle of the heights where every piece has material, or where they meet.
    let lo = pieces.iter().map(|p| p.bounds.min[2]).fold(f64::NEG_INFINITY, f64::max);
    let hi = pieces.iter().map(|p| p.bounds.max[2]).fold(f64::INFINITY, f64::min);
    let fix = match [widest, (lo + hi) / 2.0].into_iter().find(|&x| x != h && closed_at(pieces, x).is_empty()) {
        Some(x) => format!("give a height that opens every {each}, such as {} mm", above(x)),
        None if one_part => "no height cuts through every piece, so make each piece a body of its own, and a mold for each".into(),
        None => "no height cuts through every part, so set the parts level with each other, or make a mold for each".into(),
    };
    // The worst of them: those the plane misses, else those it only touches.
    let fails = closed.iter().map(|c| c.fails).find(|&x| x == "misses").unwrap_or("only touches");
    let mut at: Vec<String> = Vec::new();
    for &(part, one_of_several) in closed.iter().filter(|c| c.fails == fails).flat_map(|c| &c.piece.of) {
        let name = match (one_part, one_of_several) {
            (true, _) => "a piece of it".to_string(),
            (false, true) => format!("a piece of `{part}`"),
            (false, false) => format!("`{part}`"),
        };
        if !at.contains(&name) {
            at.push(name);
        }
    }
    let what = if at.is_empty() { "does not open every cavity".to_string() } else { format!("{fails} {}", at.join(", ")) };
    invalid("parting_height", format!("a parting {} mm above {base} base {what}, so the cavity there would be closed inside one half: {fix}", above(h)))
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    host::look_when_curved();
    let f = o.frame;
    plan::check_wall(o.wall, o.keys, o.bolts).map_err(|e| invalid("wall", e))?;
    if o.pour == Pour::Runners && f.w != 2 {
        return Err(invalid("pour", "runners run along the parting plane, so they need the mold to open along Z: pour from the top instead"));
    }
    let parts = host::parts(&o.bodies, true)?;
    step(0.0, "Reading the parts")?;
    mesh_part::watch(o.wall);
    let (prepared, meshes) = prepare_any(&parts, o.shrink, o.reduce_within)?;
    let all = Mesh::merged(&prepared.iter().map(|p| p.mesh.clone()).collect::<Vec<_>>());
    let local = all.local(f);
    let bounds = local_bounds(&prepared, f);

    step(0.2, "Finding the parting plane")?;
    let survey = Survey::new(&local, bounds, GRID);
    let parting = flat_height(o.parting, &o.parting_face, f, &survey)?;
    let mut pieces = pieces(&prepared, f);
    let alone = closed_at(&pieces, parting);
    // A piece the plane doesn't open may still open through another's cavity, if the two are one.
    let may_join = !alone.is_empty() && any_meet(&pieces);
    if !alone.is_empty() && !may_join {
        return Err(closed_inside(&pieces, &alone, &survey, parting));
    }
    let undercuts = survey.undercuts(|_, _| parting);
    // The parts themselves, with the plane where it is on each: a cavity is grown about its middle.
    let on = |p: &Prepared| check::on_part(parting, f.local(p.min)[2], f.local(p.max)[2], o.shrink);
    let asked = prepared.iter().map(|p| (p.part.clone(), on(p))).collect();
    let mut first = Check::new(o.check_first, Asked { parts: asked, solid_copy: None, frame: f, kind: Kind::Poured, own: Own::AsAsked, draft: Some(o.draft) }, |k, at, _| {
        // Among all the cavities: what looks open on one part may be another's cavity.
        let own = local_bounds(std::slice::from_ref(&prepared[k]), f);
        check::seen_flat(&local, &own, parting, (f, o.shrink), prepared.len(), at)
    });
    // At most what is still to come: a runner or spout and the vents of each part, and the rest.
    first.run(0.3, prepared.len() * (4 + o.vents) + 70)?;

    step(0.4, "Making the block")?;
    let blk = plan::block(&bounds, o.wall);
    let (bmin, bmax) = (f.world(blk.min[0], blk.min[1], blk.min[2]), f.world(blk.max[0], blk.max[1], blk.max[2]));
    let (wmin, wmax) = ([0, 1, 2].map(|i| bmin[i].min(bmax[i])), [0, 1, 2].map(|i| bmin[i].max(bmax[i])));
    let mold = host::block(wmin, wmax, "Mold")?;
    let cavities: Vec<&str> = prepared.iter().map(|p| p.cavity.as_str()).collect();
    let (uc, vc) = (bounds.mid(0), bounds.mid(1));
    // Splits the mold: its halves, the top one first, and the most closed shells either has.
    let split = |mold: &str| -> Result<([String; 2], u64), PluginError> {
        let reply = run("solid.split_body", json!({"body": mold, "plane": {"origin": f.world(uc, vc, parting), "normal": f.normal()}}))?;
        let other = host::created(&reply, "solid.split_body")?;
        let b = host::boxes_and_shells(&[mold, &other])?;
        let mut halves = [mold.to_string(), other];
        if f.local(b[0].0)[2] <= f.local(b[1].0)[2] {
            halves.reverse();
        }
        Ok((halves, b[0].2.max(b[1].2)))
    };
    // The halves, when they had to be checked before the holes are cut.
    let mut checked = None;
    if may_join {
        // Slower on a detailed part (see below), so only where a cavity may be closed.
        host::cut(&mold, &cavities)?;
        // A mesh over SolidCraft's limit would end the run. The block's is no finer than the parts'.
        let readable = all.triangles.len() <= CAVITY_TRIANGLES;
        if readable {
            pieces = joined(&pieces, &host::part_mesh(&mold, wmin, wmax)?.local(f).hollows());
        }
        let mut closed = closed_at(&pieces, parting);
        if closed.len() == pieces.len() || closed.iter().any(|c| c.at_end) {
            if !readable && closed.len() < pieces.len() {
                // The others may still open into another part's cavity: name only the sure ones.
                closed.retain(|c| c.at_end);
            }
            return Err(closed_inside(&pieces, &closed, &survey, parting));
        }
        step(0.5, "Splitting the mold")?;
        let (halves, shells) = split(&mold)?;
        // A piece the plane misses is sealed in, unless its cavity runs into another part's.
        if shells > 1 {
            return Err(closed_inside(&pieces, &closed, &survey, parting));
        }
        checked = Some(halves);
    }
    let targets: Vec<&str> = match &checked {
        Some([top, bottom]) => vec![top, bottom],
        None => vec![&mold],
    };

    // Pouring is by gravity: always down world Z.
    step(0.55, "Cutting the spouts, vents, bolt holes and cavity")?;
    let pour = Frame::new(2);
    let top_z = wmax[2];
    let (mesh_reply, mut notes) = mesh_part::report_for(&meshes, around(&prepared, (wmin, wmax), o.wall));
    let mut spouts: Vec<Value> = Vec::new();
    let mut vents = 0;
    let hub = if o.pour == Pour::Runners { Some(sprue_hub(&all, &bounds, parting, o)?) } else { None };
    if let (Some(d), Some(h)) = (o.spout, hub) {
        // The sprue: from the top down to the runners on the parting plane.
        features::spout(&targets, pour, h.0, h.1, parting - o.runner / 2.0, top_z, d)?;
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
                                "operation": "cut", "targets": targets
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
                    features::spout(&targets, pour, u, v, top.unwrap_or(pb[2]) - OVERLAP, top_z, d)?;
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
            features::hole_in(&targets, pour, u, v, tops[c].unwrap_or(pb[2]) - OVERLAP, top_z, o.vent_diameter)?;
        }
        vents += vent_cols.len();
        if vent_cols.len() < o.vents {
            notes.push(format!("{} of {} vents on `{}`: it has no more high points far enough apart", vent_cols.len(), o.vents, p.part));
        }
    }
    let bolt_holes = match o.bolts {
        Some(d) => features::bolts(&targets, f, &bounds, &blk, o.wall, d)?,
        None => 0,
    };

    // The cavities after the holes: each hole cut later would work through all of a detailed
    // part's faces again (measured with a mesh of 5,000 triangles: 22 s that way, 6 s this way).
    let [top, bottom] = match checked {
        Some(halves) => halves,
        None => {
            host::cut(&mold, &cavities)?;
            step(0.75, "Splitting the mold")?;
            split(&mold)?.0
        }
    };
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
    let mut reply = json!({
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
    });
    if !mesh_reply.is_empty() {
        reply["meshes"] = mesh_reply.into();
    }
    first.tell(&mut reply, &check::none_taken);
    Ok(reply)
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
