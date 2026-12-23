//! Calls into SolidCraft, and the small pieces every mold uses: the part's body and size, its
//! mesh, progress, renaming.

use crate::craft::plugin::types::PluginError;
use crate::craft::plugin::{commands, control};
use crate::invalid;
use crate::mesh::Mesh;
use serde_json::{Value, json};
use std::cell::Cell;

thread_local! {
    /// Host commands called so far this run, against the 256 a run may make.
    static CALLS: Cell<usize> = const { Cell::new(0) };
    /// Those of them that asked where a part's component stands (none for a part at the top).
    static PLACING: Cell<usize> = const { Cell::new(0) };
}

/// Starts the count of a run.
pub fn start_run() {
    CALLS.with(|c| c.set(0));
    PLACING.with(|c| c.set(0));
}

/// How many host commands this run has made.
pub fn calls() -> usize {
    CALLS.with(Cell::get)
}

/// How many of them asked where a part's component stands: what a run's estimate of its calls has
/// to add for parts in components.
pub fn placing_calls() -> usize {
    PLACING.with(Cell::get)
}

pub fn run(command: &str, args: Value) -> Result<Value, PluginError> {
    CALLS.with(|c| c.set(c.get() + 1));
    let reply = commands::run(command, &args.to_string())?;
    serde_json::from_str(&reply).map_err(|e| PluginError::Trap(format!("{command} replied with something that is not JSON: {e}")))
}

pub fn step(fraction: f32, message: &str) -> Result<(), PluginError> {
    // The host counts a progress call against the same budget as a command call.
    CALLS.with(|c| c.set(c.get() + 1));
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
    let m = run("inspect.measure", json!({"bodies": bodies}))?;
    bodies
        .iter()
        .map(|name| {
            let b = m["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == *name);
            b.and_then(|b| Some((triple(&b["bbox"]["min"])?, triple(&b["bbox"]["max"])?)))
                .ok_or_else(|| PluginError::Trap(format!("`{name}` could not be measured")))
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

/// A part's world box, refusing a body that is not a closed solid.
pub fn solid_box(part: &str) -> Result<([f64; 3], [f64; 3], f64), PluginError> {
    let measured = run("inspect.measure", json!({"bodies": [part]}))?;
    let body = measured["bodies"].as_array().and_then(|b| b.first()).ok_or_else(|| invalid("body", format!("there is no body `{part}`")))?;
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

/// The part's triangles in world coordinates. The mesh comes in the body's component's own
/// coordinates, so for a part in a component SolidCraft is asked how that is turned and moved: its
/// box can't tell (half a turn keeps the size), nor can a copy (it is made in the active component,
/// which may be the same one).
///
/// A refused command ends a plugin's run, so the mesh's fineness is chosen up front, by how many
/// faces the part has, to stay under the transfer limit (16384 triangles).
pub fn part_mesh(part: &str, min: [f64; 3], max: [f64; 3]) -> Result<Mesh, PluginError> {
    mesh_no_finer(part, min, max, 0.0)
}

/// [`part_mesh`], but never finer than `least` mm: for a finished block, whose cut faces can take
/// far more triangles than the part's own.
pub fn mesh_no_finer(part: &str, min: [f64; 3], max: [f64; 3], least: f64) -> Result<Mesh, PluginError> {
    let measured = run("inspect.measure", json!({"bodies": [part], "summary": true}))?;
    let faces = measured["bodies"][0]["faces"].as_u64().unwrap_or(0);
    // SolidCraft hands a plugin at most 16,384 triangles of a body and a body has at least one per
    // face, so a bigger one can only fail, and failing ends the run: refuse it here, before any edit.
    if faces > MESH_LIMIT {
        return Err(PluginError::Unsupported(format!(
            "`{part}` has {faces} faces, and this tool can read at most {MESH_LIMIT} triangles: use a simpler body, or make a reduced mesh copy first (Surface > Mesh > Reduce Mesh, to under {} triangles) and pick that",
            MESH_LIMIT - 384
        )));
    }
    let size = (0..3).map(|i| max[i] - min[i]).fold(0.0f64, f64::max);
    let tolerance = ((match faces {
        0..=60 => 0.05,
        61..=250 => 0.12,
        251..=800 => 0.3,
        _ => 0.6,
    }) * (size / 50.0).clamp(1.0, 4.0))
    .max(least);
    let m = run("model.mesh", json!({"body": part, "tolerance": tolerance}))?;
    let mut mesh = Mesh::from_reply(&m).ok_or_else(|| PluginError::Trap(format!("model.mesh gave no triangles for `{part}`")))?;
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
}
