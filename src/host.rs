//! Calls into SolidCraft, and the small pieces every mold uses: the part's body and size, its
//! mesh, progress, renaming.

use crate::craft::plugin::types::PluginError;
use crate::craft::plugin::{commands, control, user_storage};
use crate::invalid;
use crate::mesh::Mesh;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};

thread_local! {
    /// Host commands called so far this run, against the 256 a run may make.
    static CALLS: Cell<usize> = const { Cell::new(0) };
    /// Times this run read or wrote the plugin's own settings, which SolidCraft counts as well.
    static SETTINGS: Cell<usize> = const { Cell::new(0) };
    /// Those of [`CALLS`] that asked where a part's component stands (none for a part at the top).
    static PLACING: Cell<usize> = const { Cell::new(0) };
    /// What a run that set a limit says instead of making one call too many ([`limit_calls`]).
    static LIMIT: RefCell<Option<PluginError>> = const { RefCell::new(None) };
    /// The coarsest mesh [`part_mesh`] asked for in this run, mm.
    static SAG: Cell<f64> = const { Cell::new(0.0) };
    /// What [`part_mesh`] read in this run, by body.
    static READ: RefCell<Vec<(String, Detail)>> = const { RefCell::new(Vec::new()) };
    /// Whether [`part_mesh`] looks first how fine a mesh the body can have ([`look_before_meshing`]).
    static LOOK: Cell<bool> = const { Cell::new(false) };
    /// Whether [`part_mesh`] looks first at a part with many doubly curved faces ([`look_when_curved`]).
    static LOOK_CURVED: Cell<bool> = const { Cell::new(false) };
}

/// How detailed a body is, as SolidCraft measured and meshed it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    pub faces: u64,
    pub area_mm2: f64,
    pub triangles: u64,
    /// The fineness of that mesh, mm.
    pub tolerance: f64,
    /// A mesh body, not a solid.
    pub mesh: bool,
}

impl Detail {
    /// From a reply of `inspect.measure` for one body, with a mesh still to come.
    pub fn measured(reply: &Value) -> Detail {
        let b = &reply["bodies"][0];
        Detail {
            faces: b["faces"].as_u64().unwrap_or(0),
            area_mm2: b["area_mm2"].as_f64().unwrap_or(f64::INFINITY),
            triangles: 0,
            tolerance: 0.0,
            mesh: b["measured_by"] == "mesh",
        }
    }
}

/// The bodies [`part_mesh`] has read in this run.
pub fn details() -> Vec<(String, Detail)> {
    READ.with(|r| r.borrow().clone())
}

/// The most host calls a run may make.
pub const MAX_CALLS: usize = 256;

/// Starts the count of a run.
pub fn start_run() {
    CALLS.with(|c| c.set(0));
    SETTINGS.with(|c| c.set(0));
    PLACING.with(|c| c.set(0));
    LIMIT.with(|l| l.replace(None));
    SAG.with(|c| c.set(0.0));
    READ.with(|r| r.borrow_mut().clear());
    LOOK.with(|l| l.set(false));
    LOOK_CURVED.with(|l| l.set(false));
}

/// From here on [`part_mesh`] reads a body coarsely first, and then only as fine as fits in what SolidCraft hands
/// over: one or two more calls for each body.
pub fn look_before_meshing() {
    LOOK.with(|l| l.set(true));
}

/// From here on [`part_mesh`] looks first, as [`look_before_meshing`] does, only at a part with more
/// than [`MANY_CURVED`] doubly curved faces (balls, rounded corners, swept surfaces): its face count
/// doesn't show how many triangles they take. Those calls are counted in [`placing_calls`].
pub fn look_when_curved() {
    LOOK_CURVED.with(|l| l.set(true));
}

/// More doubly curved faces than this, and [`look_when_curved`] looks first.
const MANY_CURVED: u64 = 24;

/// From here on the run ends with `refusal` instead of making a call past [`MAX_CALLS`], where
/// SolidCraft would stop it with a message that is no use to the person using the dialog.
pub fn limit_calls(refusal: PluginError) {
    LIMIT.with(|l| l.replace(Some(refusal)));
}

/// Counts a call about to be made, or gives the refusal when the run set a limit and is at it.
fn count_call() -> Result<(), PluginError> {
    if calls() >= MAX_CALLS && let Some(refusal) = LIMIT.with(|l| l.borrow().clone()) {
        return Err(refusal);
    }
    CALLS.with(|c| c.set(c.get() + 1));
    Ok(())
}

/// Says that a mesh of this run can be this far off its part, mm.
pub fn also_off(mm: f64) {
    SAG.with(|c| c.set(c.get().max(mm)));
}

/// How far this run's meshes can be off their parts, mm: off their curved faces, or a reduced one off the picked mesh.
pub fn meshed_within() -> f64 {
    SAG.with(Cell::get)
}

/// How many host commands and progress steps this run has made.
pub fn calls() -> usize {
    CALLS.with(Cell::get)
}

/// How many of them asked where a part's component stands, or looked at a curved part first
/// ([`look_when_curved`]): what a run's estimate of its calls has to add for such parts.
pub fn placing_calls() -> usize {
    PLACING.with(Cell::get)
}

/// Counts reading or writing the plugin's own settings.
pub fn count_setting() {
    SETTINGS.with(|c| c.set(c.get() + 1));
}

/// One of the plugin's own settings; `None` too if it can't be read.
pub fn setting(key: &str) -> Option<String> {
    count_setting();
    #[cfg(test)]
    if let Some(reply) = stand_in::answer("setting", &json!(key)) {
        return reply.ok()?.as_str().map(str::to_string);
    }
    user_storage::get(key).ok().flatten()
}

/// Keeps a setting, if it can be written.
pub fn keep_setting(key: &str, text: &str) {
    count_setting();
    #[cfg(test)]
    if stand_in::answer("keep_setting", &json!([key, text])).is_some() {
        return;
    }
    let _ = user_storage::set(key, text);
}

/// Answers in SolidCraft's place in a unit test, where there is no SolidCraft.
#[cfg(test)]
pub mod stand_in {
    use super::*;

    type Answers = Box<dyn FnMut(&str, &Value) -> Result<Value, PluginError>>;

    thread_local! {
        static ANSWERS: RefCell<Option<Answers>> = const { RefCell::new(None) };
    }

    /// From here on `answers` is asked for each command, by its name and parameters, and for the settings
    /// (`setting` and `keep_setting`), in this test's thread.
    pub fn set(answers: impl FnMut(&str, &Value) -> Result<Value, PluginError> + 'static) {
        ANSWERS.with(|a| a.replace(Some(Box::new(answers))));
    }

    pub fn clear() {
        ANSWERS.with(|a| a.replace(None));
    }

    pub fn answer(command: &str, args: &Value) -> Option<Result<Value, PluginError>> {
        ANSWERS.with(|a| a.borrow_mut().as_mut().map(|f| f(command, args)))
    }
}

/// All that SolidCraft counts against the 256 a run may make: [`calls`], and the settings.
pub fn spent() -> usize {
    calls() + SETTINGS.with(Cell::get)
}

pub fn run(command: &str, args: Value) -> Result<Value, PluginError> {
    count_call()?;
    #[cfg(test)]
    if let Some(reply) = stand_in::answer(command, &args) {
        return reply;
    }
    let reply = commands::run(command, &args.to_string())?;
    serde_json::from_str(&reply).map_err(|e| PluginError::Trap(format!("{command} replied with something that is not JSON: {e}")))
}

/// A step that SolidCraft made ([`attempt`]): its place in the timeline, and what SolidCraft remarks on it.
#[derive(Clone, Debug)]
pub struct Made {
    pub feature: u64,
    pub warning: Option<String>,
}

/// Makes a step that SolidCraft may refuse. A refused command ends the run with SolidCraft's own message, which
/// the plugin never sees. A step added to the timeline (`timeline.add`, written as `timeline.inspect` shows it)
/// gives its error back instead. Then it is taken out again, the design is as before, and the inner error is
/// SolidCraft's reason: to decide by, not to show. Lengths and angles are texts with their unit, as a bare number
/// there counts in the design's own unit.
pub fn attempt(feature: Value) -> Result<Result<Made, String>, PluginError> {
    let reply = run("timeline.add", json!({"feature": feature}))?;
    let id = reply["feature"].as_u64().ok_or_else(|| PluginError::Trap("timeline.add did not say which step it made".into()))?;
    match reply["error"].as_str() {
        None => Ok(Ok(Made { feature: id, warning: reply["warning"].as_str().map(str::to_string) })),
        Some(why) => {
            take_back(&[id])?;
            Ok(Err(why.to_string()))
        }
    }
}

/// Takes steps made by [`attempt`] out of the timeline again.
pub fn take_back(features: &[u64]) -> Result<(), PluginError> {
    if !features.is_empty() {
        run("timeline.delete", json!({"features": features}))?;
    }
    Ok(())
}

pub fn step(fraction: f32, message: &str) -> Result<(), PluginError> {
    // The host counts a progress call against the same budget as a command call.
    count_call()?;
    #[cfg(test)]
    if stand_in::answer("step", &json!(message)).is_some() {
        return Ok(());
    }
    if control::cancelled() {
        return Err(PluginError::Cancelled);
    }
    control::progress(fraction, message);
    Ok(())
}

/// The body the command made, by the name its reply gives it.
pub fn created(reply: &Value, command: &str) -> Result<String, PluginError> {
    reply["created_bodies"][0]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| PluginError::Trap(format!("{command} made no new body")))
}

pub fn triple(v: &Value) -> Option<[f64; 3]> {
    Some([v.get(0)?.as_f64()?, v.get(1)?.as_f64()?, v.get(2)?.as_f64()?])
}

/// The world box of each named body.
pub fn boxes(bodies: &[&str]) -> Result<Vec<([f64; 3], [f64; 3])>, PluginError> {
    boxes_in(&run("inspect.measure", json!({"bodies": bodies}))?, bodies)
}

/// [`boxes`], from a reply of `inspect.measure`.
pub fn boxes_in(m: &Value, bodies: &[&str]) -> Result<Vec<([f64; 3], [f64; 3])>, PluginError> {
    each_in(m, bodies, |b| Some((triple(&b["bbox"]["min"])?, triple(&b["bbox"]["max"])?)))
}

/// The world box of each named body, and how many closed shells bound it: one, and one more for
/// every space closed inside it.
pub fn boxes_and_shells(bodies: &[&str]) -> Result<Vec<([f64; 3], [f64; 3], u64)>, PluginError> {
    let m = run("inspect.measure", json!({"bodies": bodies}))?;
    each_in(&m, bodies, |b| Some((triple(&b["bbox"]["min"])?, triple(&b["bbox"]["max"])?, b["kernel"]["shells"].as_u64()?)))
}

/// What `read` takes from each named body in a reply of `inspect.measure`.
fn each_in<T>(m: &Value, bodies: &[&str], read: impl Fn(&Value) -> Option<T>) -> Result<Vec<T>, PluginError> {
    bodies
        .iter()
        .map(|name| {
            let b = m["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == *name);
            b.and_then(&read).ok_or_else(|| PluginError::Trap(format!("`{name}` could not be measured")))
        })
        .collect()
}

/// Body names from a selection field: picked bodies, or names as text.
pub fn picked_bodies(p: &Value, field: &str) -> Result<Vec<String>, PluginError> {
    match p.get(field) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) => Ok(vec![s.clone()]),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.get("name")
                    .and_then(Value::as_str)
                    .or_else(|| item.as_str())
                    .map(str::to_string)
                    .ok_or_else(|| invalid(field, "pick bodies"))
            })
            .collect(),
        Some(_) => Err(invalid(field, "pick bodies")),
    }
}

/// A point on a picked face, from a selection field holding one face.
pub fn picked_face_point(p: &Value, field: &str) -> Result<Option<[f64; 3]>, PluginError> {
    match p.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) if items.is_empty() => Ok(None),
        Some(Value::Array(items)) => items[0]
            .get("point")
            .and_then(triple)
            .map(Some)
            .ok_or_else(|| invalid(field, "pick a flat face")),
        Some(_) => Err(invalid(field, "pick a flat face")),
    }
}

/// The parts: the bodies picked, else the design's only body.
pub fn parts(picked: &[String], several: bool) -> Result<Vec<String>, PluginError> {
    if !picked.is_empty() {
        if picked.len() > 1 && !several {
            return Err(invalid("body", "pick one body"));
        }
        return Ok(picked.to_vec());
    }
    let m = run("inspect.measure", json!({"names_only": true}))?;
    let names: Vec<String> =
        m["bodies"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str().or_else(|| b.as_str()).map(str::to_string)).collect();
    match names.as_slice() {
        [one] => Ok(vec![one.clone()]),
        [] => Err(PluginError::Unsupported("the design has no body to make a mold of".into())),
        _ => {
            let shown: Vec<String> = names.iter().take(6).map(|n| format!("`{n}`")).collect();
            let more = if names.len() > 6 { format!(" and {} more", names.len() - 6) } else { String::new() };
            Err(invalid("body", format!("the design has several bodies ({}{more}): pick the part to make a mold of", shown.join(", "))))
        }
    }
}

/// What SolidCraft measures of a body.
pub fn measured(part: &str) -> Result<Value, PluginError> {
    let mut measured = run("inspect.measure", json!({"bodies": [part]}))?;
    measured["bodies"].get_mut(0).map(Value::take).ok_or_else(|| invalid("body", format!("there is no body `{part}`")))
}

/// A part's world box and volume, refusing a body that is not a closed solid.
pub fn solid_box(part: &str) -> Result<([f64; 3], [f64; 3], f64), PluginError> {
    solid_box_of(part, &measured(part)?)
}

/// [`solid_box`] of a part for a tool that needs a solid: a mesh is refused ([`refuse_mesh`]).
pub fn solid_part(part: &str) -> Result<([f64; 3], [f64; 3], f64), PluginError> {
    let body = measured(part)?;
    refuse_mesh(part, &body)?;
    solid_box_of(part, &body)
}

/// [`solid_box`] of a body already [`measured`].
pub fn solid_box_of(part: &str, body: &Value) -> Result<([f64; 3], [f64; 3], f64), PluginError> {
    let volume = body["volume_mm3"].as_f64().unwrap_or(0.0);
    if body["closed"] != true || volume <= 0.0 {
        return Err(PluginError::Unsupported(format!(
            "`{part}` is not a closed solid, so it has no inside to cast: close it up (or thicken it) first"
        )));
    }
    match (triple(&body["bbox"]["min"]), triple(&body["bbox"]["max"])) {
        (Some(a), Some(b)) => Ok((a, b, volume)),
        _ => Err(PluginError::Trap(format!("`{part}` has no size"))),
    }
}

/// Refuses a mesh: SolidCraft's booleans need solids, and stop the run with an error of their own.
pub fn refuse_mesh(name: &str, body: &Value) -> Result<(), PluginError> {
    if body["measured_by"] != "mesh" {
        return Ok(());
    }
    Err(PluginError::Unsupported(format!(
        "`{name}` is a mesh, and this tool needs a solid: run Convert Mesh (mesh.convert) on it first (copy it first to keep the mesh)"
    )))
}

/// The placements from the design down to a component, by id, from a compact `component.list`. Of a
/// component placed several times it is the first: the one whose bodies have their plain names, and
/// the only one `model.mesh` reads.
fn path_to(list: &Value, component: u64) -> Option<Vec<u64>> {
    let components = list["components"].as_array()?;
    let mut path = Vec::new();
    let mut at = component;
    while at != 0 {
        let first = &components.iter().find(|c| c["id"] == at)?["occurrences"][0];
        path.insert(0, first["id"].as_u64()?);
        at = first["parent"].as_u64()?;
        if path.len() > components.len() {
            return None;
        }
    }
    Some(path)
}

/// Where a component stands in the design, turned and moved: three rows of four, the move last.
fn placement(component: u64) -> Result<[[f64; 4]; 3], PluginError> {
    let lost = || PluginError::Trap(format!("SolidCraft did not say where component {component} is"));
    let before = calls();
    let path = path_to(&run("component.list", json!({"compact": true}))?, component).ok_or_else(lost)?;
    let reply = run("occurrence.properties", json!({"occurrence": path.last(), "path": path, "descendants": false}))?;
    PLACING.with(|c| c.set(c.get() + calls() - before));
    serde_json::from_value(reply["placement"]["world"]["matrix"].clone()).map_err(|_| lost())
}

/// The coarsest mesh [`part_mesh`] asks for, mm, before [`coarser`].
const COARSEST: f64 = 0.6;

/// How much coarser the mesh of a big part is.
fn coarser(size: f64) -> f64 {
    (size / 50.0).clamp(1.0, 4.0)
}

/// The most the mesh of a part of this size can fall short of its curved faces, mm.
pub fn mesh_sag(size: f64) -> f64 {
    COARSEST * coarser(size)
}

/// The tolerance [`part_mesh`] asks for, mm: how far a curved face of a part with this many faces and
/// of this size can stand off its triangles.
pub fn mesh_tolerance(faces: u64, size: f64) -> f64 {
    (match faces {
        0..=60 => 0.05,
        61..=250 => 0.12,
        251..=800 => 0.3,
        _ => COARSEST,
    }) * coarser(size)
}

/// The part's triangles in world coordinates. The mesh comes in the body's component's own
/// coordinates, so for a part in a component SolidCraft is asked how that is turned and moved: its
/// box can't tell (half a turn keeps the size), nor can a copy (it is made in the active component,
/// which may be the same one).
///
/// A refused command ends a plugin's run, so the mesh's fineness is chosen up front, by how many
/// faces the part has, to stay under the transfer limit (16384 triangles).
pub fn part_mesh(part: &str, min: [f64; 3], max: [f64; 3]) -> Result<Mesh, PluginError> {
    let measured = run("inspect.measure", json!({"bodies": [part], "summary": true}))?;
    let detail = Detail::measured(&measured);
    let faces = detail.faces;
    // SolidCraft hands a plugin at most 16,384 triangles of a body and a body has at least one per
    // face, so a bigger one can only fail, and failing ends the run: refuse it here, before any edit.
    if faces > MESH_LIMIT {
        return Err(PluginError::Unsupported(format!(
            "`{part}` has {faces} faces, and this tool can read at most {MESH_LIMIT} triangles: use a simpler body, or make a reduced mesh copy first (Surface > Mesh > Reduce Mesh, to under {} triangles) and pick that",
            MESH_LIMIT - 384
        )));
    }
    // Two triangles for each corner at the least, however coarse the mesh: a part with more corners
    // than that allows (a plate with hundreds of small pockets) can only fail.
    let corners = measured["bodies"][0]["vertices"].as_u64().unwrap_or(0);
    let least = least_triangles(corners, 0);
    // (A run that looks first says it its own way, in [`fine_enough`].)
    if !detail.mesh && !LOOK.with(Cell::get) && least > MESH_LIMIT - 20 {
        return Err(PluginError::Unsupported(format!(
            "`{part}` has too much detail: its {corners} corners take about {least} triangles, and this tool can read at most {MESH_LIMIT}. Use a simpler body: take off lettering, texture and small holes or pockets first, and drill or cut those afterwards"
        )));
    }
    let size = (0..3).map(|i| max[i] - min[i]).fold(0.0f64, f64::max);
    let tolerance = mesh_tolerance(faces, size);
    let curved: u64 = ["sphere", "torus", "other"].iter().filter_map(|k| measured["bodies"][0]["face_types"][*k].as_u64()).sum();
    let tolerance = if LOOK.with(Cell::get) && !detail.mesh {
        fine_enough(part, &measured["bodies"][0], tolerance)?
    } else if LOOK_CURVED.with(Cell::get) && !detail.mesh && curved > MANY_CURVED {
        let before = calls();
        let fine = fine_enough(part, &measured["bodies"][0], tolerance)?;
        PLACING.with(|c| c.set(c.get() + calls() - before));
        fine
    } else {
        tolerance
    };
    // (A mesh has no curved faces to be off of.)
    if !detail.mesh {
        also_off(tolerance);
    }
    let m = run("model.mesh", json!({"body": part, "tolerance": tolerance}))?;
    let mut mesh = Mesh::from_reply(&m).ok_or_else(|| PluginError::Trap(format!("model.mesh gave no triangles for `{part}`")))?;
    READ.with(|r| r.borrow_mut().push((part.to_string(), Detail { triangles: mesh.triangles.len() as u64, tolerance, ..detail })));
    match m["component"].as_u64() {
        Some(0) => {}
        Some(component) => mesh.place(&placement(component)?),
        None => return Err(PluginError::Trap(format!("model.mesh did not say which component `{part}` is in"))),
    }
    let (a, b) = mesh.bounds();
    let fits = (0..3).all(|i| {
        let size = max[i] - min[i];
        let most = 0.02 * size.max(1.0);
        ((b[i] - a[i]) - size).abs() <= most && (a[i] - min[i]).abs() <= most
    });
    if !fits {
        return Err(PluginError::Unsupported(format!(
            "this tool can't tell how the component of `{part}` is turned and moved: move the part to the top of the design (or make a copy there) to mold it"
        )));
    }
    let shift = [0, 1, 2].map(|i| min[i] - a[i]);
    if shift.iter().any(|s| s.abs() > 1e-6) {
        mesh.translate(shift);
    }
    Ok(mesh)
}

/// The most triangles SolidCraft's `model.mesh` gives a plugin.
pub const MESH_LIMIT: u64 = 16384;

/// The most faces and edges that [`look_before_meshing`] lets a body have. A reply to a plugin holds at most 1 MiB,
/// and `model.faces` and `model.edges` took up to 380 and 260 bytes for each on the test parts; names get longer as
/// a body is worked on.
const MOST_FACES: u64 = 2000;
const MOST_EDGES: u64 = 3500;

/// How many times as many triangles a mesh has at the finer steps (times the tolerance), at the most, as at 8 and
/// at 4 times the tolerance: the largest growth seen on the 220 solids in tests/ (10.6, 4.7 and 3.7; 4.2 and 3.2),
/// and a little more. Those that the body's own corners need are not counted: they stay as many.
const GROWTH: [&[(f64, f64)]; 2] = [&[(1.0, 11.0), (2.0, 5.0), (4.0, 3.8)], &[(1.0, 4.3), (2.0, 3.25)]];

/// The finest of the finer steps that is sure to fit, from the triangles of a coarse mesh and the `least` of them
/// that the body's corners need.
fn finest(triangles: u64, least: u64, growth: &[(f64, f64)]) -> Option<f64> {
    let least = least.min(triangles) as f64;
    // A little under the limit: there is one on the corners too, half as many.
    growth.iter().find(|g| least + (triangles as f64 - least) * g.1 <= (MESH_LIMIT - 20) as f64).map(|g| g.0)
}

/// The least triangles a body can have: two for each corner, and eight for each edge that closes in itself, as a
/// hole's rim does, which has four corners at the least.
fn least_triangles(corners: u64, closed: u64) -> u64 {
    (2 * corners + 8 * closed).saturating_sub(4)
}

/// The finest mesh of a body, from `tolerance` up, that SolidCraft hands over. A finer one would end the run with
/// SolidCraft's own message, and only a mesh tells how many triangles there are: so a coarse one is read first.
fn fine_enough(part: &str, body: &Value, tolerance: f64) -> Result<f64, PluginError> {
    let corners = body["vertices"].as_u64().unwrap_or(0);
    let too_much = |what: String| PluginError::Unsupported(format!(
        "`{part}` has too much detail: it has {what}. Use a simpler body: take off lettering, texture and small holes or pockets first, and drill or cut those in the casting"
    ));
    let (faces, edges) = (body["faces"].as_u64().unwrap_or(0), body["edges"].as_u64().unwrap_or(0));
    if faces > MOST_FACES || edges > MOST_EDGES {
        return Err(too_much(format!("{faces} faces and {edges} edges, and this tool can read at most {MOST_FACES} and {MOST_EDGES}")));
    }
    // Up to that many faces, even holes only have few enough.
    let least = if faces > 800 {
        let edges = run("model.edges", json!({"body": part}))?;
        let closed = edges["edges"].as_array().into_iter().flatten().filter(|e| e["start"].is_array() && e["start"] == e["end"]).count();
        least_triangles(corners, closed as u64)
    } else {
        0
    };
    if least > MESH_LIMIT - 20 {
        return Err(too_much(format!("so many holes and corners that it takes about {least} triangles, and this tool can read at most {MESH_LIMIT}")));
    }
    let count = |times: f64| -> Result<u64, PluginError> {
        Ok(run("model.mesh", json!({"body": part, "tolerance": tolerance * times}))?["triangles"].as_array().map_or(0, |t| t.len() as u64))
    };
    let corners = least_triangles(corners, 0);
    let from_8 = finest(count(8.0)?, corners, GROWTH[0]);
    let times = match from_8 {
        Some(1.0) => 1.0,
        Some(_) => finest(count(4.0)?, corners, GROWTH[1]).unwrap_or(4.0),
        None => 8.0,
    };
    Ok(tolerance * times)
}

/// Selects what a run made and frames it: the app applies the run's last view command when the
/// run is kept, and `view.fit` frames the selection, so the result is never off screen.
pub fn reveal(bodies: &[&str]) -> Result<(), PluginError> {
    let items: Vec<Value> = bodies.iter().map(|b| json!({"type": "body", "name": b})).collect();
    run("select.set", json!({"items": items}))?;
    run("view.fit", json!({}))?;
    Ok(())
}

/// The names of the design's bodies.
pub fn names() -> Result<Vec<String>, PluginError> {
    let m = run("inspect.measure", json!({"names_only": true}))?;
    Ok(m["bodies"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str().or_else(|| b.as_str()).map(str::to_string)).collect())
}

/// Removes the bodies made since `before` whose volume is under `least` mm³ and which are not in
/// `keep`, and gives their names.
pub fn specks(before: &[String], least: f64, keep: &[&str]) -> Result<Vec<String>, PluginError> {
    let m = run("inspect.measure", json!({"summary": true}))?;
    let specks: Vec<String> = m["bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| Some((b["name"].as_str()?, b["volume_mm3"].as_f64()?)))
        .filter(|(n, v)| *v < least && !before.iter().any(|x| x == n) && !keep.contains(n))
        .map(|(n, _)| n.to_string())
        .collect();
    if !specks.is_empty() {
        run("solid.remove", json!({"bodies": specks}))?;
    }
    Ok(specks)
}

/// Fails, naming the bodies there are, unless each of `bodies` exists: a guard before building
/// on names an earlier step gave.
pub fn ensure(bodies: &[&str]) -> Result<(), PluginError> {
    let names = run("inspect.measure", json!({"names_only": true}))?;
    let have: Vec<&str> = names["bodies"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str()).collect();
    for b in bodies {
        if !have.contains(b) {
            return Err(PluginError::Trap(format!("lost track of `{b}` (the design has {have:?})")));
        }
    }
    Ok(())
}

/// Renames a body, and gives back the name it got (`Mold top (2)` if `Mold top` is taken).
pub fn rename(body: &str, name: &str) -> Result<String, PluginError> {
    // `bodies` (not `body`): a taken name then gets the next free one instead of being refused.
    if body == name {
        return Ok(name.to_string());
    }
    let reply = run("body.rename", json!({"bodies": [body], "name": name}))?;
    // A rename that changes nothing (the name it would get is the one it has) lists no body:
    // it keeps its own name.
    Ok(reply["renamed"]
        .as_array()
        .and_then(|r| r.iter().find(|x| x["body"] == body))
        .and_then(|x| x["name"].as_str())
        .unwrap_or(body)
        .to_string())
}

/// Copies a body; the copy's name.
pub fn copy(body: &str, name: &str) -> Result<String, PluginError> {
    let reply = run("solid.move", json!({"bodies": [body], "copy": true, "body_name": name}))?;
    created(&reply, "solid.move")
}

/// A box from world corners.
pub fn block(min: [f64; 3], max: [f64; 3], name: &str) -> Result<String, PluginError> {
    let reply = run(
        "solid.box",
        json!({"length": max[0] - min[0], "width": max[1] - min[1], "height": max[2] - min[2], "corner": min, "body_name": name}),
    )?;
    created(&reply, "solid.box")
}

pub fn cut(target: &str, tools: &[&str]) -> Result<(), PluginError> {
    run("solid.combine", json!({"target": target, "tools": tools, "operation": "cut"}))?;
    Ok(())
}

pub fn hide(bodies: &[&str]) -> Result<(), PluginError> {
    run("browser.visibility", json!({"visible": false, "items": bodies}))?;
    Ok(())
}

pub fn colour(body: &str, colour: &str) -> Result<(), PluginError> {
    run("appearance.assign", json!({"bodies": [body], "color": colour}))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_to_a_component_goes_by_its_first_placement() {
        let list = json!({"components": [
            {"id": 0, "occurrences": []},
            {"id": 1, "occurrences": [{"id": 2, "parent": 0}]},
            {"id": 3, "occurrences": [{"id": 4, "parent": 1}, {"id": 7, "parent": 0}]}
        ]});
        assert_eq!(path_to(&list, 0), Some(vec![]));
        assert_eq!(path_to(&list, 1), Some(vec![2]));
        assert_eq!(path_to(&list, 3), Some(vec![2, 4]));
        assert_eq!(path_to(&list, 9), None);
        // A reply that goes round in a circle ends too.
        let round = json!({"components": [{"id": 1, "occurrences": [{"id": 2, "parent": 1}]}]});
        assert_eq!(path_to(&round, 1), None);
    }

    /// Triangles as SolidCraft counted them: a ball, a plate with 25 balls (too fine as asked: 20,134), a plate with
    /// 1,024 square pockets (16,396 at any fineness) and one with 81 holes (1,632 at the coarsest).
    #[test]
    fn a_mesh_is_as_fine_as_fits() {
        assert_eq!(finest(384, 0, GROWTH[0]), Some(1.0));
        assert_eq!([finest(2396, 212, GROWTH[0]), finest(5112, 212, GROWTH[1])], [Some(2.0), Some(2.0)]);
        // Many small flat faces and few round ones: the flat ones stay as they are.
        assert_eq!([finest(4974, 4194, GROWTH[0]), finest(4974, 0, GROWTH[0])], [Some(1.0), None]);
        assert_eq!(finest(6000, 0, GROWTH[1]), None);
        assert_eq!(least_triangles(8200, 0), 16396);
        assert_eq!(least_triangles(8 + 2 * 81, 2 * 81), 1632);
        assert_eq!(least_triangles(1, 0), 0);
    }

    #[test]
    fn a_run_with_a_limit_is_refused_at_its_last_call_and_the_next_run_has_none() {
        start_run();
        limit_calls(invalid("vents", "too many"));
        for _ in 0..MAX_CALLS {
            count_call().unwrap();
        }
        // Neither reaches SolidCraft, which these tests don't have, and neither is counted.
        for refused in [run("view.fit", json!({})).unwrap_err(), step(1.0, "Done").unwrap_err()] {
            assert!(format!("{refused:?}").contains("too many"), "{refused:?}");
        }
        assert_eq!(calls(), MAX_CALLS);
        // Without a limit the count goes on, and SolidCraft does the stopping.
        start_run();
        for _ in 0..MAX_CALLS + 1 {
            count_call().unwrap();
        }
        assert_eq!(calls(), MAX_CALLS + 1);
    }
}
