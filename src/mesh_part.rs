//! Parts that are mesh bodies (an STL, OBJ or 3MF inserted in the design). SolidCraft's booleans
//! need a solid, so the casting mold and the silicone mold make their *copy* of such a part into one (Convert Mesh);
//! the picked mesh stays as it is. A mesh that can't go through is refused, with what gets it ready.

use crate::craft::plugin::types::PluginError;
use crate::host::{self, MESH_LIMIT, run};
use crate::mesh::{Columns, Mesh, cross, dot, sub};
use crate::plan;
use crate::printbed::PRINTER;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The most corners SolidCraft's `model.mesh` gives a plugin (its documentation; [`MESH_LIMIT`]
/// is the same for triangles).
const POINT_LIMIT: u64 = 8192;

/// What a mesh over the limits should be reduced to. Our choice: about half the limit, so the
/// solid made from it is under the limit too (SolidCraft reads a converted solid back with 1-3%
/// more triangles than the mesh had, measured), and a run takes about 10 s.
const REDUCE_TO: u64 = 8000;

/// How far Convert Mesh may move a face off the triangles (mm): the least it takes. At its own
/// 0.05 mm a run of facets near enough to an arc becomes a cylinder, and the cavity is not the mesh
/// any more (a 32-sided prism 20 mm across gained 40 mm³).
const FACET_TOLERANCE: f64 = 0.000001;

/// A mesh thinner than this (mm) all over has no inside. Our choice, far below what can be cast.
const THIN: f64 = 0.001;

/// The units a mesh file is made in besides mm, and how many mm each is.
const UNITS: [(&str, f64); 3] = [("cm", 10.0), ("inches", 25.4), ("meters", 1000.0)];

/// A mold longer than this (mm) is doubted: four times the height of the small printer the dialogs
/// start with. Our choice, as is doubting a part that is shorter than its mold's wall is thick.
const LONG: f64 = 4.0 * PRINTER[2];

/// A picked part that is a mesh.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshPart {
    pub part: String,
    pub triangles: u64,
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// What it holds, mm³ (0 where SolidCraft gives none).
    pub volume: f64,
}

impl MeshPart {
    fn size(&self) -> [f64; 3] {
        [0, 1, 2].map(|i| self.max[i] - self.min[i])
    }

    /// When a mold with so much beside the part (its wall, mm) would make no sense at the mesh's size, as when its file was read in
    /// the wrong unit: what to put in the reply, and the note. The size itself is never changed: only
    /// the user knows the unit.
    pub fn unit_doubt(&self, beside: f64) -> Option<(Value, String)> {
        let size = self.size();
        let long = size.into_iter().fold(0.0, f64::max);
        let small = long < beside;
        let fits = |long: f64| long >= beside && long + 2.0 * beside <= LONG;
        if !small && long + 2.0 * beside <= LONG {
            return None;
        }
        let r = plan::round;
        // Too small: a file in a bigger unit, read as mm. Too large: a file in mm, read as the bigger one.
        let read: Vec<(&str, f64)> =
            UNITS.into_iter().map(|(unit, mm)| (unit, if small { mm } else { 1.0 / mm })).filter(|u| fits(long * u.1)).collect();
        let sizes = read.iter().map(|&(unit, k)| {
            let s = size.map(|x| r(x * k));
            let as_read = if small { format!("made in {unit}") } else { format!("made in mm and read as {unit}") };
            format!("if it was {as_read}, the part is {} x {} x {} mm and takes {} to fill", s[0], s[1], s[2], fill(self.volume * k.powi(3)))
        });
        let sizes = sizes.collect::<Vec<_>>().join("; ");
        let why = if small {
            format!("its longest side is {} mm, less than the {} mm of mold beside it", r(long), r(beside))
        } else {
            format!("its longest side is {} mm, so the mold is {} mm long, over {} mm", r(long), r(long + 2.0 * beside), r(LONG))
        };
        let part = &self.part;
        let note = format!(
            "check the unit of `{part}`: {why}, and it takes {} to fill. A file can be read in the wrong unit: {}. The size was not changed. If it is wrong, insert the file again in its own unit (`units` of file.insert_mesh) and pick that; if it is right, leave this",
            fill(self.volume),
            if sizes.is_empty() { "but not in cm, inches or meters either would it be a usual size".into() } else { sizes }
        );
        let could_be = read.iter().map(|&(unit, k)| json!({"unit": unit, "size_mm": size.map(|x| r(x * k))})).collect::<Vec<_>>();
        Some((json!({"too": if small { "small" } else { "large" }, "could_be": could_be}), note))
    }
}

/// A measured body as a mesh part; `None` for a solid. Refuses a mesh this tool can't use.
fn read(body: &Value) -> Result<Option<MeshPart>, String> {
    if body["measured_by"] != "mesh" {
        return Ok(None);
    }
    let part = body["name"].as_str().unwrap_or_default().to_string();
    let (triangles, points) = (body["faces"].as_u64().unwrap_or(0), body["vertices"].as_u64().unwrap_or(0));
    if triangles > MESH_LIMIT || points > POINT_LIMIT {
        return Err(format!(
            "`{part}` is a mesh of {triangles} triangles and {points} corners, and this tool can read at most {MESH_LIMIT} and {POINT_LIMIT}. Two commands fix it: 1. Reduce Mesh (mesh.reduce) on `{part}` with a triangle count of {REDUCE_TO}, which makes a new body, `{part} Reduced`; 2. Convert Mesh (mesh.convert) on `{part} Reduced`, which makes it a solid. Then pick `{part} Reduced`; `{part}` stays as it is"
        ));
    }
    if body["closed"] != true {
        return Err(format!(
            "`{part}` is a mesh of {triangles} triangles that is not closed, so it has no inside to cast. Convert Mesh (mesh.convert) with Repair on fills its holes and makes it a solid (copy `{part}` first to keep the mesh): then pick the solid. A sheet with no thickness has to be thickened in a mesh editor instead"
        ));
    }
    let corner = |k: &str| host::triple(&body["bbox"][k]).ok_or_else(|| format!("`{part}` has no size"));
    let volume = body["volume_mm3"].as_f64().unwrap_or(0.0).abs();
    Ok(Some(MeshPart { triangles, min: corner("min")?, max: corner("max")?, volume, part }))
}

/// Whether a measured body is a mesh that [`read`] refuses only because it is not closed, so its
/// triangles can be read to say why.
fn open_mesh(body: &Value) -> bool {
    body["measured_by"] == "mesh"
        && body["closed"] != true
        && body["faces"].as_u64().unwrap_or(0) <= MESH_LIMIT
        && body["vertices"].as_u64().unwrap_or(0) <= POINT_LIMIT
}

/// Refuses a mesh whose parts only touch along an edge. SolidCraft calls it not closed, but Convert
/// Mesh with Repair is the wrong advice for it: that can lose part of its volume (two 20 mm cubes
/// on one edge came out at 14,667 mm³, not 16,000).
fn no_touching_edges(part: &str, mesh: &Mesh) -> Result<(), String> {
    match crowded_edges(mesh) {
        0 => Ok(()),
        n => Err(format!(
            "`{part}` is a mesh whose parts touch along an edge ({n} of its edges have more than two triangles), so it has no clear inside to cast. Don't use Convert Mesh with Repair on it: that can lose part of its volume. In a mesh editor, make parts that belong together overlap and join them into one; move the others apart and save each as its own file, to insert and pick as a part of its own"
        )),
    }
}

/// How many edges have more than two triangles. A triangle with no width, or there twice, does not
/// count: it is a flaw in the file, not a part that touches another.
fn crowded_edges(mesh: &Mesh) -> usize {
    let mut seen = HashSet::new();
    let mut edges: HashMap<(usize, usize), usize> = HashMap::new();
    for t in &mesh.triangles {
        let mut t = *t;
        t.sort_unstable();
        let [a, b, c] = t;
        if a == b || b == c || !seen.insert(t) {
            continue;
        }
        for edge in [(a, b), (b, c), (a, c)] {
            *edges.entry(edge).or_default() += 1;
        }
    }
    edges.values().filter(|&&n| n > 2).count()
}

/// A measured part as a mesh, `None` if it is a solid, refusing a mesh that can't be molded.
pub fn find(part: &str, body: &Value) -> Result<Option<MeshPart>, PluginError> {
    if open_mesh(body) {
        // Only which triangles share an edge counts here, not where the body's component is.
        let reply = run("model.mesh", json!({"body": part, "tolerance": 0.05}))?;
        if let Some(mesh) = Mesh::from_reply(&reply) {
            no_touching_edges(part, &mesh).map_err(PluginError::Unsupported)?;
        }
    }
    read(body).map_err(PluginError::Unsupported)
}

/// The part's copy made into a solid, and its triangles in world coordinates. The triangles are
/// checked first: a conversion that fails ends the run with SolidCraft's own message.
pub fn solid_copy(m: &MeshPart, name: &str) -> Result<(String, Mesh), PluginError> {
    let part = m.part.as_str();
    let mesh = host::part_mesh(part, m.min, m.max)?;
    one_piece(part, &mesh).and_then(|()| some_inside(part, &mesh)).map_err(PluginError::Unsupported)?;
    let copy = host::copy(part, name)?;
    // `repair` turns inside-out sheets outward and joins corners a hair apart; it moves nothing.
    let reply = run("mesh.convert", json!({"body": copy, "repair": true, "tolerance": FACET_TOLERANCE}))?;
    Ok((host::created(&reply, "mesh.convert")?, mesh))
}

/// Refuses a closed mesh with no thickness, such as a sheet with two sides in one place. Its volume
/// against its area tells; where that is nothing, so do lines through it, as triangles that face
/// both ways can cancel in the volume of a mesh that has an inside.
fn some_inside(part: &str, mesh: &Mesh) -> Result<(), String> {
    let from = mesh.points[mesh.triangles[0][0]];
    let (mut volume, mut area) = (0.0, 0.0);
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|i| sub(mesh.points[i], from));
        let n = cross(sub(b, a), sub(c, a));
        volume += dot(a, cross(b, c)) / 6.0;
        area += dot(n, n).sqrt() / 2.0;
    }
    if 2.0 * volume.abs() > THIN * area {
        return Ok(());
    }
    let (min, max) = mesh.bounds();
    let columns = Columns::new(mesh);
    let at = |axis: usize, k: usize| min[axis] + (k as f64 + 0.5) / 32.0 * (max[axis] - min[axis]);
    let thick = (0..32 * 32).any(|k| columns.runs(at(0, k / 32), at(1, k % 32)).iter().any(|r| r.1 - r.0 > THIN));
    if thick {
        return Ok(());
    }
    Err(format!(
        "`{part}` is a mesh with no thickness: its triangles close up, but its two sides lie on each other, so it has no inside to cast. Thicken it in a mesh editor, insert it again and pick that"
    ))
}

/// Refuses a mesh of several closed surfaces: the mold is fed one spout (or runner) a part, so a
/// piece apart would be a sealed cavity, and one inside another a loose lump of mold. SolidCraft
/// measures any mesh as one shell, so its triangles tell.
pub fn one_piece(part: &str, mesh: &Mesh) -> Result<(), String> {
    match mesh.pieces() {
        0 | 1 => Ok(()),
        n => Err(format!(
            "`{part}` is a mesh of {n} separate closed surfaces, and this tool molds and feeds a mesh as one piece. In a mesh editor, delete a surface hidden inside another, and join pieces that belong together into one; save pieces that stay apart as a file each, to insert and pick as parts of their own"
        )),
    }
}

/// How much to pour, from mm³, to three figures: a doubted part can take next to nothing.
fn fill(mm3: f64) -> String {
    let (x, unit) = if mm3 < 1e6 { (mm3 / 1e3, "ml") } else { (mm3 / 1e6, "liters") };
    let digits = if x > 0.0 { (2 - x.log10().floor() as i32).clamp(0, 12) as usize } else { 0 };
    let text = format!("{x:.digits$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    format!("{text} {unit}")
}

/// [`report`], and what looks like a wrong unit in a mold with so much beside each part (its wall, mm).
pub fn report_for(meshes: &[MeshPart], beside: f64) -> (Vec<Value>, Vec<String>) {
    let (mut reply, mut notes) = report(meshes);
    for (m, entry) in meshes.iter().zip(&mut reply) {
        if let Some((doubt, note)) = m.unit_doubt(beside) {
            entry["unit_doubt"] = doubt;
            notes.push(note);
        }
    }
    (reply, notes)
}

/// The meshes as the reply gives them, and a note for each.
pub fn report(meshes: &[MeshPart]) -> (Vec<Value>, Vec<String>) {
    meshes
        .iter()
        .map(|m| {
            let size = m.size().map(plan::round);
            (
                json!({"part": m.part, "triangles": m.triangles, "size_mm": size}),
                format!(
                    "`{}` is a mesh ({} triangles, {} x {} x {} mm): the mold was cut with a copy made into a solid, and the mesh is unchanged",
                    m.part, m.triangles, size[0], size[1], size[2]
                ),
            )
        })
        .unzip()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    /// A measured mesh body: a closed one of one shell has `triangles / 2 + 2` corners (Euler).
    fn measured(triangles: u64, points: u64, closed: bool) -> Value {
        json!({
            "name": "Figure", "measured_by": "mesh", "closed": closed, "faces": triangles, "vertices": points,
            "bbox": {"min": [-15.0, -14.0, 0.0], "max": [15.0, 14.0, 37.0]}, "volume_mm3": 16000.0
        })
    }

    #[test]
    fn a_solid_is_not_a_mesh_part() {
        assert_eq!(read(&json!({"name": "Block", "measured_by": "smlib", "faces": 20000, "closed": false})), Ok(None));
    }

    #[test]
    fn a_closed_mesh_gives_its_triangles_and_size() {
        let m = read(&measured(5000, 2502, true)).unwrap().unwrap();
        assert_eq!(m, MeshPart { part: "Figure".into(), triangles: 5000, min: [-15.0, -14.0, 0.0], max: [15.0, 14.0, 37.0], volume: 16000.0 });
        let (reply, notes) = report(&[m]);
        assert_eq!(reply, vec![json!({"part": "Figure", "triangles": 5000, "size_mm": [30.0, 28.0, 37.0]})]);
        assert!(notes[0].contains("is a mesh (5000 triangles, 30 x 28 x 37 mm)"), "{}", notes[0]);
    }

    /// A box from the origin, as a mesh part.
    fn box_part(size: [f64; 3]) -> MeshPart {
        MeshPart { part: "Figure".into(), triangles: 12, min: [0.0; 3], max: size, volume: size.iter().product() }
    }

    #[test]
    fn a_size_that_makes_no_sense_as_a_mold_is_doubted_with_the_numbers() {
        // 2 x 1 x 0.5 inches read as mm. 25.4 times each side: 50.8 x 25.4 x 12.7 mm, and 1 mm³ becomes
        // 25.4³ = 16,387.064 mm³ = 16.4 ml. As cm it is 20 x 10 x 5 mm, 1 ml; as meters 2 m, a mold over 1 m.
        let (reply, note) = box_part([2.0, 1.0, 0.5]).unit_doubt(12.0).unwrap();
        assert_eq!(reply, json!({"too": "small", "could_be": [{"unit": "cm", "size_mm": [20.0, 10.0, 5.0]}, {"unit": "inches", "size_mm": [50.8, 25.4, 12.7]}]}));
        for words in ["longest side is 2 mm, less than the 12 mm of mold beside it", "takes 0.001 ml", "made in inches, the part is 50.8 x 25.4 x 12.7 mm and takes 16.4 ml", "was not changed"] {
            assert!(note.contains(words), "{note}");
        }
        assert!(!note.contains("meters"), "{note}");
        // 0.05 x 0.04 x 0.03 m read as mm: only meters make it a part, of 60 ml.
        let (reply, note) = box_part([0.05, 0.04, 0.03]).unit_doubt(12.0).unwrap();
        assert_eq!(reply["could_be"], json!([{"unit": "meters", "size_mm": [50.0, 40.0, 30.0]}]));
        assert!(note.contains("takes 60 ml"), "{note}");
    }

    #[test]
    fn a_part_in_mm_read_as_inches_is_doubted_as_too_large() {
        // 50 x 40 x 30 mm read as inches: 1,270 mm long, 60 ml x 16,387.064 = 983 liters, a mold of 1,294 mm.
        let (reply, note) = box_part([1270.0, 1016.0, 762.0]).unit_doubt(12.0).unwrap();
        assert_eq!(reply["too"], "large");
        assert_eq!(reply["could_be"], json!([{"unit": "cm", "size_mm": [127.0, 101.6, 76.2]}, {"unit": "inches", "size_mm": [50.0, 40.0, 30.0]}]));
        for words in ["the mold is 1294 mm long, over 1000 mm", "takes 983 liters", "read as inches, the part is 50 x 40 x 30 mm and takes 60 ml"] {
            assert!(note.contains(words), "{note}");
        }
    }

    #[test]
    fn a_size_is_doubted_just_past_each_limit_and_not_at_it() {
        for (long, wall, doubted) in [(12.0, 12.0, false), (11.99, 12.0, true), (976.0, 12.0, false), (976.1, 12.0, true), (5.0, 4.0, false)] {
            assert_eq!(box_part([long, 3.0, 3.0]).unit_doubt(wall).is_some(), doubted, "{long} mm with {wall} mm beside it");
        }
        // No unit helps a speck of 0.001 mm: it says so rather than offer one.
        let (reply, note) = box_part([0.001; 3]).unit_doubt(12.0).unwrap();
        assert!(reply["could_be"] == json!([]) && note.contains("not in cm, inches or meters"), "{note}");
    }

    #[test]
    fn a_fill_is_said_to_three_figures() {
        let said = [1.0, 16387.064, 60000.0, 983_223_840.0, 1.5e9, 0.00006, 0.0].map(fill);
        assert_eq!(said, ["0.001 ml", "16.4 ml", "60 ml", "983 liters", "1500 liters", "0.00000006 ml", "0 ml"]);
    }

    #[test]
    fn the_largest_closed_mesh_goes_through_and_the_next_does_not() {
        // 8192 corners on one closed shell: 2 x 8192 - 4 = 16380 triangles.
        assert!(read(&measured(16380, 8192, true)).unwrap().is_some());
        // One corner more is too many, though its 16382 triangles are not.
        let refused = read(&measured(16382, 8193, true)).unwrap_err();
        for words in ["16382 triangles", "mesh.reduce", "mesh.convert", "`Figure Reduced`"] {
            assert!(refused.contains(words), "{refused}");
        }
    }

    #[test]
    fn a_mesh_in_several_pieces_is_refused() {
        let cube = cuboid([0.0; 3], [20.0; 3]);
        assert_eq!(one_piece("Figure", &cube), Ok(()));
        let two = Mesh::merged(&[cube, cuboid([40.0, 0.0, 0.0], [60.0, 20.0, 20.0])]);
        assert!(one_piece("Figure", &two).unwrap_err().starts_with("`Figure` is a mesh of 2 separate closed surfaces"));
    }

    #[test]
    fn parts_that_touch_along_an_edge_are_not_sent_to_repair() {
        let first = cuboid([0.0; 3], [20.0; 3]);
        assert_eq!(crowded_edges(&first), 0);
        // The second cube's edge at (20, 20) is the first one's, its corners shared.
        let mut two = Mesh::merged(&[first.clone(), cuboid([20.0, 20.0, 0.0], [40.0, 40.0, 20.0])]);
        for (from, to) in [(8, 3), (12, 7)] {
            assert_eq!(two.points[from], two.points[to]);
            two.triangles.iter_mut().flatten().filter(|i| **i == from).for_each(|i| *i = to);
        }
        assert_eq!(crowded_edges(&two), 1);
        let refused = no_touching_edges("Figure", &two).unwrap_err();
        assert!(refused.contains("touch along an edge (1 of its edges") && refused.contains("Don't use Convert Mesh"), "{refused}");
        // A hole, a triangle there twice or one with no width is still one for Repair.
        let mut open = first;
        open.triangles.pop();
        let [a, b, c] = open.triangles[0];
        open.triangles.extend([[b, c, a], [a, b, b]]);
        assert_eq!(no_touching_edges("Figure", &open), Ok(()));
    }

    #[test]
    fn a_closed_mesh_with_no_thickness_is_refused() {
        // A tetrahedron with its corners on one plane: level, upright, and slanted.
        for lift in [[0.0, 0.0, 0.0], [0.0, 0.0, 10.0]] {
            let points = vec![[0.0; 3], [20.0, 0.0, lift[2]], [0.0, 20.0, 0.0], [20.0, 20.0, lift[2]]];
            let mut flat = Mesh { points, triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]], shift: [0.0; 3] };
            assert!(some_inside("Figure", &flat).unwrap_err().contains("no thickness"));
            flat.points.iter_mut().for_each(|p| p.rotate_left(1));
            assert!(some_inside("Figure", &flat).is_err());
        }
        let box_of = |h: f64| cuboid([0.0; 3], [20.0, 20.0, h]);
        assert!(some_inside("Figure", &box_of(0.0005)).is_err());
        assert_eq!(some_inside("Figure", &box_of(0.01)), Ok(()));
        // A cube with three sides inside out, so that its volume cancels, still has an inside.
        let mut mixed = cuboid([0.0; 3], [20.0; 3]);
        for t in 0..mixed.triangles.len() {
            let [a, b, c] = mixed.triangles[t];
            if [a, b, c].iter().all(|i| i & 1 == 1) || [a, b, c].iter().all(|i| i & 2 == 2) || [a, b, c].iter().all(|i| i & 4 == 4) {
                mixed.triangles[t] = [a, c, b];
            }
        }
        assert_eq!(some_inside("Figure", &mixed), Ok(()));
    }

    #[test]
    fn only_an_open_mesh_within_the_limits_has_its_edges_read() {
        assert!(open_mesh(&measured(799, 402, false)));
        assert!(!open_mesh(&measured(800, 402, true)));
        assert!(!open_mesh(&measured(20000, 10002, false)));
        assert!(!open_mesh(&json!({"name": "Block", "measured_by": "smlib", "faces": 6, "vertices": 8, "closed": false})));
    }

    #[test]
    fn an_open_mesh_is_refused_with_the_repair_that_closes_it() {
        let refused = read(&measured(799, 402, false)).unwrap_err();
        assert!(refused.contains("not closed") && refused.contains("Repair"), "{refused}");
    }
}
