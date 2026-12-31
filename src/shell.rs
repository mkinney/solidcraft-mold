//! The shell mold for cold rotocasting: two thin halves round the outside of a part, that a
//! measured charge of resin is turned in by hand or machine until it has set on their walls. Only
//! the outside of the part counts, so there is no core, spout or runner.
//!
//! 1. fill the part's closed hollow, if it has one, and refuse a part open to the outside (a cup);
//! 2. find the parting plane (the widest section, or a height) and the undercuts;
//! 3. grow the part by the wall, join the flange plate at the parting plane, cut the part out;
//! 4. cut the bolt holes, split on the parting plane, refuse a half with the cavity still closed
//!    inside it, add the keys;
//! 5. say how much resin to pour in for the wall asked for (measured in `shell_charge`).
//!
//! The growing is `solid.combine`'s own tool offset: the part, grown by the wall, is cut from a
//! block, which leaves the outside of the shell as a hole; a second block, cut by the first, is
//! that hole as a solid. `solid.shell` and `solid.offset_face` refuse many rounded parts.

use crate::casting::{self, flag, num, positive};
use crate::check::{self, Asked, Check, Kind, Own};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh_part;
use crate::mesh::{Columns, Mesh};
use crate::plan::{self, Bounds, Frame, MIN_MATERIAL, Parting, Side};
use crate::shell_charge::{self, MIN_WALL, Refusal, TOLERANCE, Thicker};
use crate::survey::Survey;
use serde_json::{Value, json};
use std::f64::consts::PI;

/// Columns each way when looking for the widest section and undercuts.
const GRID: usize = 32;
/// Points each way when looking for a hollow open to the outside.
const OPEN_GRID: usize = 24;
/// A part is open when its enclosed air is more than this share of itself and that air.
const OPEN_SHARE: f64 = 1.0 / 3.0;
/// Smooth-Cast 65D's specific gravity (g/cc), from Smooth-On's Technical Reference Chart, Urethane
/// Plastic. Smooth-On's Smooth-Cast 300 Series bulletin refers roto casting to that resin.
const DENSITY: f64 = 1.05;
/// An opening smaller than this share of the halves' area is none: only the rounding of the areas it
/// is the difference of. A plane that touches the part at a point came out under 1e-14 of it, and
/// one 0.0001 mm into a 30 mm ball at 4e-7.
const NO_OPENING: f64 = 1e-8;
const TOP_COLOUR: &str = "#5b8def";
const BOTTOM_COLOUR: &str = "#e8a33d";

/// The most faces a mesh may have as a solid. Measured with SolidCraft 0.68.0: a turned bottle of 146 was grown
/// in about a minute; a figure of 382 was refused after 24 s, with round and with sharp edges.
const MOST_MESH_FACES: u64 = 200;

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    /// How far a mesh too fine to read may be moved to reduce it, mm; 0 reduces none.
    pub reduce_within: f64,
    pub frame: Frame,
    pub parting: Parting,
    pub wall: f64,
    pub flange: f64,
    pub keys: Option<(f64, f64)>,
    pub bolts: Option<f64>,
    pub part_wall: f64,
    pub density: f64,
    pub draft: f64,
    /// Ask Moldability about the part (#16).
    pub check_first: bool,
    pub show_draft: bool,
    pub hide_part: bool,
    pub lay_out: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let parting = match p.get("parting").and_then(Value::as_str).unwrap_or("widest") {
            choice @ ("widest" | "height") => casting::flat_parting(p, choice)?.0,
            other => {
                return Err(invalid(
                    "parting",
                    format!("`{other}` is not widest or height"),
                ));
            }
        };
        Ok(Options {
            body: host::picked_bodies(p, "body")?,
            reduce_within: casting::reduce_within(p)?,
            frame: casting::frame(p)?,
            parting,
            wall: positive(p, "wall", 4.0)?,
            flange: positive(p, "flange", 12.0)?,
            keys: casting::keys(p, true, 6.0, 0.2)?,
            bolts: if flag(p, "bolts", true) {
                Some(positive(p, "bolt_diameter", 3.4)?)
            } else {
                None
            },
            part_wall: positive(p, "part_wall", 2.0)?,
            density: positive(p, "density", DENSITY)?,
            draft: num(p, "draft_angle", 1.0).clamp(0.0, 30.0),
            check_first: flag(p, "check_first", true),
            show_draft: flag(p, "show_draft", false),
            hide_part: flag(p, "hide_part", true),
            lay_out: flag(p, "lay_out", false),
        })
    }
}

/// How thick each half's flange is: the shell's wall, or more where the keys' sockets need it.
fn flange_thickness(wall: f64, keys: Option<(f64, f64)>) -> f64 {
    wall.max(keys.map_or(0.0, |(d, clearance)| d / 2.0 + clearance + MIN_MATERIAL))
}

/// Checks the keys' sockets stay clear of the bolt holes at the corners; the error says how wide
/// the flange must be. Along each side of `shell` the two are half that side and half the flange
/// apart.
fn check_keys_clear_bolts(
    shell: &Bounds,
    flange: f64,
    keys: Option<(f64, f64)>,
    bolts: Option<f64>,
) -> Result<(), String> {
    let (Some((d, clearance)), Some(bolt)) = (keys, bolts) else {
        return Ok(());
    };
    let apart = d / 2.0 + clearance + bolt / 2.0 + MIN_MATERIAL;
    let need = 2.0 * apart - shell.size(0).min(shell.size(1));
    if flange + 1e-9 < need {
        return Err(format!(
            "on a {} mm flange the alignment keys run into the bolt holes: make the flange at least {} mm, or make them smaller",
            plan::round(flange),
            plan::round(need)
        ));
    }
    Ok(())
}

/// An amount of resin as people read it: to a tenth, and a small one to three figures, so that
/// rounding adds next to nothing to [`TOLERANCE`]. It is always less than `most`, what the cavity
/// holds, as a full cavity leaves no hollow: where rounding would reach that, more figures are
/// given, and at last it is rounded down.
fn amount(x: f64, most: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let figures = (2 - x.log10().floor() as i32).max(1);
    let to = |n: i32, round: fn(f64) -> f64| round(x * 10f64.powi(n)) / 10f64.powi(n);
    // A cavity's volume is measured: one a hair over 6 cm³ is 6 cm³.
    let most = most * (1.0 - 1e-6);
    (figures..figures + 3)
        .map(|n| to(n, f64::round))
        .find(|&rounded| rounded < most)
        .unwrap_or_else(|| to(figures + 2, f64::floor))
}

/// The share of enclosed air in what a part and that air fill together. Air is enclosed when at
/// least 4 of the 6 ways out along the axes run into the part: inside a cup 5 do, in a tube 4, in
/// a corner or a channel at most 3.
fn open_share(mesh: &Mesh, min: [f64; 3], max: [f64; 3]) -> f64 {
    let n = OPEN_GRID;
    let at = |i: usize, k: usize| min[i] + (k as f64 + 0.5) / n as f64 * (max[i] - min[i]);
    // Per point: ways blocked, and how many of the 3 lines through it find it in material.
    let mut blocked = vec![0u8; n * n * n];
    let mut inside = vec![0u8; n * n * n];
    for w in 0..3 {
        let f = Frame::new(w);
        let local = mesh.local(f);
        let columns = Columns::new(&local);
        let (iu, iv) = ((w + 1) % 3, (w + 2) % 3);
        for a in 0..n {
            for b in 0..n {
                let runs = columns.runs(at(iu, a), at(iv, b));
                for c in 0..n {
                    let h = at(w, c);
                    let mut k = [0; 3];
                    (k[iu], k[iv], k[w]) = (a, b, c);
                    let i = (k[0] * n + k[1]) * n + k[2];
                    if runs.iter().any(|r| r.0 <= h && h <= r.1) {
                        inside[i] += 1;
                    } else {
                        blocked[i] += u8::from(runs.iter().any(|r| r.1 < h))
                            + u8::from(runs.iter().any(|r| r.0 > h));
                    }
                }
            }
        }
    }
    let material = inside.iter().filter(|&&x| x >= 2).count();
    let enclosed = inside
        .iter()
        .zip(&blocked)
        .filter(|&(&i, &b)| i < 2 && b >= 4)
        .count();
    enclosed as f64 / (material + enclosed).max(1) as f64
}

/// The wall SolidCraft's offset says a face's curve allows ("... the wall must be thinner than
/// 2.75 mm"), as it says it.
fn must_be_thinner(why: &str) -> Option<String> {
    let at = why.find("must be thinner than ")? + "must be thinner than ".len();
    let rest = &why[at..];
    let end = rest.find(" mm").map(|i| i + 3)?;
    Some(rest[..end].to_string())
}

/// A block round `min`..`max` less `tool` grown by `grow`: what is outside the tool. Pieces the
/// cut leaves inside (a closed hollow's plug) are removed. The tool stays. `part` is the picked
/// body, for the refusal when something lies loose in its hollow.
fn outside(
    part: &str,
    tool: &str,
    grow: f64,
    min: [f64; 3],
    max: [f64; 3],
) -> Result<(String, bool), PluginError> {
    let m = grow + 2.0;
    let around = host::block(min.map(|x| x - m), max.map(|x| x + m), "Shell surround")?;
    let mut pieces = vec![around.clone()];
    let mut sharp = false;
    if grow > 0.0 {
        // SolidCraft's offset can refuse a shape with round edges where it accepts sharp ones (the
        // wall is then thicker at the part's outer corners, never thinner), so a refused round
        // offset is tried again sharp, as timeline steps that give their error back.
        let before = host::names()?;
        let mut made = false;
        let mut thinner: Option<String> = None;
        for edges in ["round", "sharp"] {
            let feature = json!({"type": "combine", "target": around, "tools": [tool], "operation": "cut", "keep_tools": true, "offset": format!("{grow}"), "offset_edges": edges});
            match host::attempt(feature)? {
                Ok(_) => {
                    made = true;
                    sharp = edges == "sharp";
                    break;
                }
                // Where a face curves tighter than the wall, SolidCraft says how thin the wall
                // must be there: that is the fix, and sharp edges don't change it.
                Err(why) => {
                    if let Some(most) = must_be_thinner(&why) {
                        thinner = Some(most);
                        break;
                    }
                }
            }
        }
        if let Some(most) = thinner {
            return Err(invalid("wall", format!("`{part}` curves too tightly for a {grow} mm wall: grown by it, a face would fold over itself. Make the wall thinner than {most}")));
        }
        if !made {
            return Err(PluginError::Unsupported(format!(
                "SolidCraft can't grow `{part}` by the {grow} mm wall: its offset refuses this shape, with round or sharp edges. Try another wall, or simplify the part where small faces meet"
            )));
        }
        pieces.extend(host::names()?.into_iter().filter(|n| !before.contains(n) && *n != around));
    } else {
        let reply = run("solid.combine", json!({"target": around, "tools": [tool], "operation": "cut", "keep_tools": true}))?;
        pieces.extend(
            reply["created_bodies"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string),
        );
    }
    if pieces.len() == 1 {
        return Ok((pieces.remove(0), sharp));
    }
    // The outer piece is as big as the block; the rest lie inside the tool.
    let sizes = host::boxes(&pieces.iter().map(String::as_str).collect::<Vec<_>>())?;
    let width = |k: usize| sizes[k].1[0] - sizes[k].0[0];
    let outer = (0..pieces.len())
        .max_by(|&a, &b| width(a).total_cmp(&width(b)))
        .unwrap_or(0);
    let outer = pieces.remove(outer);
    // A hollow's plug is a plain solid, unless something lies loose in the hollow.
    if surfaces(&pieces)? > 1 {
        return Err(PluginError::Unsupported(format!(
            "`{part}` has a separate piece loose inside its closed hollow, and a shell mold makes one hollow part: take that piece out, or mold it on its own"
        )));
    }
    run("solid.remove", json!({"bodies": pieces}))?;
    Ok((outer, sharp))
}

/// The tool of [`outside`] as one solid without hollows, grown: a smaller block less what is
/// outside, and whether its grown edges are sharp ([`outside`]). `part` is the picked body, for
/// the refusal when it is in several pieces.
fn solid_of(
    part: &str,
    tool: &str,
    grow: f64,
    min: [f64; 3],
    max: [f64; 3],
    name: &str,
) -> Result<(String, bool), PluginError> {
    let (around, sharp) = outside(part, tool, grow, min, max)?;
    let m = grow + 1.0;
    let solid = host::block(min.map(|x| x - m), max.map(|x| x + m), name)?;
    let reply = run(
        "solid.combine",
        json!({"target": solid, "tools": [around], "operation": "cut"}),
    )?;
    if reply["created_bodies"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
    {
        return Err(PluginError::Unsupported(format!(
            "`{part}` is in separate pieces, and a shell mold makes one hollow part: join them, or mold one piece at a time"
        )));
    }
    Ok((solid, sharp))
}

/// The most closed surfaces that bound any of these bodies: 1 for a plain solid, 2 for one with a
/// closed hollow (or in two pieces).
fn surfaces(bodies: &[String]) -> Result<u64, PluginError> {
    Ok(surfaces_in(&run("inspect.measure", json!({"bodies": bodies}))?))
}

/// [`surfaces`], from a reply of `inspect.measure`.
fn surfaces_in(measured: &Value) -> u64 {
    let bodies = measured["bodies"].as_array().into_iter().flatten();
    bodies
        .filter_map(|b| b["kernel"]["shells"].as_u64())
        .max()
        .unwrap_or(1)
}

/// The whole surface area of the bodies in a reply of `inspect.measure`.
fn area_in(measured: &Value) -> Result<f64, PluginError> {
    measured["bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|b| b["area_mm2"].as_f64())
        .sum::<Option<f64>>()
        .ok_or_else(|| PluginError::Trap("the shell's area could not be measured".into()))
}

/// How much of the cavity a split opens (mm²), from the finished halves: the flange's outline on
/// the parting plane, less the bolt holes and the halves' own section there. The split gave each
/// half that section as a new face, so it is half of what the area grew by.
fn opening(plate: &Bounds, holes: usize, hole: f64, before: f64, after: f64) -> f64 {
    plate.size(0) * plate.size(1)
        - holes as f64 * PI * hole * hole / 4.0
        - (after - before) / 2.0
}

/// Why there is no charge for a finished wall, in the user's words. The only walls it names were
/// measured in this run: one that works, or the dialog's thinnest when that does not.
fn refusal(wall: f64, why: &Refusal) -> String {
    let asked = plan::round(wall);
    let fills = format!("a {asked} mm finished wall leaves no hollow in this part, or next to none");
    let coarse = format!(
        "the resin for a {asked} mm finished wall is too thin a layer to measure on a part this large or this detailed"
    );
    match why {
        Refusal::Fills(Some(works)) => format!("{fills}: make it {works} mm, which leaves one"),
        Refusal::Fills(None) => format!("{fills}: try a thinner wall"),
        Refusal::TooThin if wall <= MIN_WALL => {
            format!("{fills}, and it is the thinnest this tool takes: the part is too thin for a hollow casting")
        }
        Refusal::TooThin => format!(
            "{fills}, and neither does {MIN_WALL} mm, the thinnest this tool takes: the part is too thin for a hollow casting"
        ),
        Refusal::TooCoarse(Thicker::Works(works)) => {
            format!("{coarse}: make it {works} mm, which can be measured and leaves a hollow")
        }
        Refusal::TooCoarse(Thicker::Unknown) => format!("{coarse}: try a thicker wall"),
        Refusal::TooCoarse(Thicker::Fills) => format!(
            "{coarse}, and a thicker one that can be measured leaves no hollow, or next to none: make the part thicker, or simplify its smallest details"
        ),
    }
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let f = o.frame;
    let r = plan::round;
    plan::check_wall(o.flange, o.keys, o.bolts).map_err(|e| {
        invalid(
            "flange",
            e.replace("thin", "narrow").replace("wall", "flange"),
        )
    })?;
    let parts = host::parts(&o.body, false)?;
    let part = &parts[0];

    step(0.0, "Reading the part")?;
    mesh_part::watch(o.wall + o.flange);
    let ready = mesh_part::Ready::read(part, "Shell cavity", o.reduce_within, false)?;
    let (min, max) = (ready.min, ready.max);
    let faces = ready.body["faces"].as_u64().unwrap_or(0);
    if ready.is_mesh() && faces > MOST_MESH_FACES {
        return Err(PluginError::Unsupported(format!(
            "`{part}` is a mesh, and as a solid it has {faces} faces: growing it by the wall takes {MOST_MESH_FACES} at most on a mesh, where SolidCraft gets slow or refuses. Reduce the mesh (Reduce Mesh, mesh.reduce) to about {} triangles if it can spare the detail, or use Casting Mold, which takes finer meshes",
            2 * MOST_MESH_FACES
        )));
    }
    let bounds = Bounds {
        min: f.local(min),
        max: f.local(max),
    };
    let shell = bounds.grown(o.wall);
    check_keys_clear_bolts(&shell, o.flange, o.keys, o.bolts).map_err(|e| invalid("flange", e))?;
    // (A mesh with a closed hollow has been refused: it is two surfaces.)
    let hollow = !ready.is_mesh() && surfaces(&parts)? > 1;
    let cavity = if hollow {
        solid_of(part, part, 0.0, min, max, "Shell cavity")?.0
    } else {
        ready.copy()?
    };
    let (_, _, volume) = host::solid_box(&cavity)?;
    let mesh = ready.mesh.clone().map_or_else(|| host::part_mesh(&cavity, min, max), Ok)?;
    if open_share(&mesh, min, max) > OPEN_SHARE {
        return Err(PluginError::Unsupported(format!(
            "`{part}` is open: its inside reaches the outside, like a cup or a tube. Rotocasting forms only the outside of a closed part, so close the opening first, or fill the inside"
        )));
    }
    let resin = shell_charge::charge(&mesh, volume, o.part_wall)
        .map_err(|e| invalid("part_wall", refusal(o.part_wall, &e)))?
        / 1000.0;

    step(0.2, "Finding the parting plane")?;
    let local = mesh.local(f);
    let survey = Survey::new(&local, bounds, GRID);
    let parting = casting::flat_height(o.parting, &None, f, &survey)?;
    // The casting mold's height, so both tools split a part at the same one. A base tilted by less than
    // `plan::LEVEL` counts as flat there, and the plane at its lowest point would open next to
    // nothing: then the widest of the heights it looks at is taken. This only chooses a height;
    // whether the split opens the cavity is measured on the finished halves. The 90 % is a judgement,
    // not from a standard, and is counted in columns of the grid, so it is coarse.
    let heights = survey.heights(casting::HEIGHTS);
    let counts = survey.counts(&heights);
    let most = counts.iter().copied().max().unwrap_or(0);
    // The columns open just over the plane or just under it, whichever is more.
    let e = 1e-5 * bounds.size(2);
    let open = survey.counts(&[parting - e, parting + e]).into_iter().max().unwrap_or(0);
    let parting = if o.parting == Parting::Widest && 10 * open < 9 * most {
        // Not a flat face as wide as the part: the nearest of the widest heights.
        (0..heights.len())
            .filter(|&k| counts[k] == most)
            .map(|k| heights[k])
            .min_by(|a, b| (a - parting).abs().total_cmp(&(b - parting).abs()))
            .unwrap_or(parting)
    } else {
        parting
    };
    let undercuts = survey.undercuts(|_, _| parting);
    let at = check::on_part(parting, bounds.min[2], bounds.max[2], 0.0);
    let mut first = Check::new(o.check_first, Asked { parts: vec![(part.clone(), at)], solid_copy: None, frame: f, kind: Kind::Poured, own: if hollow { Own::HollowFilled } else { Own::AsAsked }, draft: Some(o.draft) }, |_, at, _| {
        check::seen_flat(&local, &bounds, parting, (f, 0.0), 1, at)
    });
    first.run(0.25, 100)?;

    step(0.3, "Growing the part by the wall")?;
    let (mold, sharp_edges) = solid_of(part, &cavity, o.wall, min, max, "Shell mold")?;

    step(0.5, "Adding the flange")?;
    let thick = flange_thickness(o.wall, o.keys);
    let plate = Bounds {
        min: [
            shell.min[0] - o.flange,
            shell.min[1] - o.flange,
            parting - thick,
        ],
        max: [
            shell.max[0] + o.flange,
            shell.max[1] + o.flange,
            parting + thick,
        ],
    };
    let corner = |b: &[f64; 3]| f.world(b[0], b[1], b[2]);
    let flange = host::block(corner(&plate.min), corner(&plate.max), "Shell flange")?;
    run(
        "solid.combine",
        json!({"target": mold, "tools": [flange], "operation": "join"}),
    )?;
    host::cut(&mold, &[&cavity])?;
    let all = Bounds {
        min: [plate.min[0], plate.min[1], plate.min[2].min(shell.min[2])],
        max: [plate.max[0], plate.max[1], plate.max[2].max(shell.max[2])],
    };

    step(0.65, "Cutting the bolt holes")?;
    let bolt_holes = match o.bolts {
        Some(d) => features::bolts(&[&mold], f, &shell, &all, o.flange, d)?,
        None => 0,
    };

    step(0.75, "Splitting the shell")?;
    let origin = f.world(bounds.mid(0), bounds.mid(1), parting);
    let before = area_in(&run("inspect.measure", json!({"bodies": [mold]}))?)?;
    let reply = run(
        "solid.split_body",
        json!({"body": mold, "plane": {"origin": origin, "normal": f.normal()}}),
    )?;
    let other = host::created(&reply, "solid.split_body")?;
    if reply["created_bodies"]
        .as_array()
        .is_some_and(|a| a.len() > 1)
    {
        return Err(PluginError::Unsupported(format!(
            "the shell round `{part}` does not come apart in two halves on this plane: try another parting height or Opens along"
        )));
    }
    // Only the finished halves say whether the cavity is open. A cavity still closed inside a half is
    // a second closed shell of it, but not where it meets the parting plane at a single point (a
    // ball's or a turned rod's lowest): there the kernel joins the hollow and the outside in one
    // shell. So the opening's area is worked out too, from the same reply.
    let measured = run("inspect.measure", json!({"bodies": [mold, other]}))?;
    let after = area_in(&measured)?;
    let opened = opening(
        &plate,
        bolt_holes,
        o.bolts.unwrap_or(0.0),
        before,
        after,
    );
    if surfaces_in(&measured) > 1 || opened <= NO_OPENING * after {
        return Err(PluginError::Unsupported(format!(
            "the split does not open the cavity: it stays closed inside one half of the shell round `{part}`, so no resin could go in and no casting come out. Choose another parting height, further into the part, or the widest section"
        )));
    }
    let b = host::boxes_in(&measured, &[&mold, &other])?;
    let (top, bottom) = if f.local(b[0].0)[2] > f.local(b[1].0)[2] {
        (mold, other)
    } else {
        (other, mold)
    };
    let top = host::rename(&top, "Shell top")?;
    let bottom = host::rename(&bottom, "Shell bottom")?;

    let mut keys = 0;
    if let Some((d, clearance)) = o.keys {
        step(0.85, "Adding the alignment keys")?;
        let at = plan::key_positions(&shell, o.flange, Side::High);
        features::keys(&top, &bottom, f, &at, |_, _| parting, d, clearance)?;
        keys = at.len();
    }

    host::colour(&top, TOP_COLOUR)?;
    host::colour(&bottom, BOTTOM_COLOUR)?;
    if o.hide_part {
        host::hide(&[part])?;
    }
    if o.show_draft {
        features::show_draft(f, o.draft)?;
    }
    if o.lay_out {
        features::lay_out(&top, f, &all, parting)?;
    }
    step(1.0, "Done")?;
    host::reveal(&[&top, &bottom])?;

    let holds = volume / 1000.0;
    let volume_cm3 = amount(resin, holds);
    let weight_g = amount(resin * o.density, holds * o.density);
    let (undercut_reply, undercut_note) = features::undercut_report(&survey.grid, f, &undercuts);
    let (draft_reply, draft_note) = features::draft_report(&mesh, f, o.draft);
    let mut notes = vec![format!(
        "the charge is measured from the part's shape: about {} cm³ ({} g) for an even {} mm wall, give or take about {} %. Places thinner than two walls come out solid, and that is counted. What stays in the cup or leaks at the flange is not, and the wall comes out uneven. Try one part and weigh it",
        volume_cm3,
        weight_g,
        r(o.part_wall),
        TOLERANCE
    )];
    notes.extend(undercut_note);
    notes.extend(draft_note);
    if sharp_edges {
        notes.push(format!("SolidCraft refused to grow `{part}` with round edges, so the shell's outer corners are sharp: the wall is {} mm or more, thicker at those corners", r(o.wall)));
    }
    let size = corner(&all.max);
    let base = corner(&all.min);
    let size = [0, 1, 2].map(|i| r(size[i] - base[i]));
    let mut reply = json!({
        "summary": format!(
            "Made {top} and {bottom}, a {} mm shell round {part}, {} x {} x {} mm with its flange, opening along {}. Charge about {} cm³ ({} g) of resin (an estimate, give or take about {} %).",
            r(o.wall), size[0], size[1], size[2], f.axis_name(), volume_cm3, weight_g, TOLERANCE
        ),
        "part": part,
        "halves": {"top": top, "bottom": bottom},
        "opens_along": f.axis_name(),
        "parting_plane": {"origin": origin.map(r), "normal": f.normal()},
        "hollow_filled": hollow,
        "size_mm": size,
        "wall_mm": r(o.wall),
        "flange_mm": {"width": r(o.flange), "thickness_each_half": r(thick)},
        "keys": keys,
        "bolt_holes": bolt_holes,
        "charge": {
            "estimate": true, "tolerance_percent": TOLERANCE, "wall_mm": r(o.part_wall), "density_g_cm3": o.density,
            "volume_cm3": volume_cm3, "weight_g": weight_g
        },
        "undercuts": undercut_reply,
        "draft": draft_reply,
        "host_calls": host::calls(),
        "notes": notes,
    });
    ready.tell(&mut reply, o.wall + o.flange, size.into_iter().fold(0.0, f64::max));
    first.tell(&mut reply, &check::none_taken);
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wall_solidcraft_allows_is_read_from_its_reason() {
        let why = "offset: the wall is thicker than the face curves, so the face's offset would fold there; on that side the wall must be thinner than 2.75 mm";
        assert_eq!(must_be_thinner(why).as_deref(), Some("2.75 mm"));
        assert_eq!(must_be_thinner("SMLib offset: the body built is not a manifold solid"), None);
    }
    use crate::mesh::tests::cuboid;

    fn near(a: f64, b: f64, tolerance: f64) {
        assert!((a - b).abs() <= tolerance, "{a} is not {b}");
    }

    /// A box with walls `t` thick round a hollow open at the top: floor and four walls.
    fn cup(t: f64) -> Mesh {
        let b = |a, b| cuboid(a, b);
        Mesh::merged(&[
            b([0.0, 0.0, 0.0], [40.0, 40.0, t]),
            b([0.0, 0.0, t], [t, 40.0, 30.0]),
            b([40.0 - t, 0.0, t], [40.0, 40.0, 30.0]),
            b([t, 0.0, t], [40.0 - t, t, 30.0]),
            b([t, 40.0 - t, t], [40.0 - t, 40.0, 30.0]),
        ])
    }

    #[test]
    fn a_cup_and_a_tube_are_open_and_a_box_or_an_l_is_not() {
        let share = |m: &Mesh| {
            let (a, b) = m.bounds();
            open_share(m, a, b)
        };
        assert!(share(&cup(2.0)) > 0.7);
        // The tube: the cup without its floor.
        let whole = cup(2.0);
        let tube = Mesh {
            points: whole.points[8..].to_vec(),
            triangles: whole.triangles[12..]
                .iter()
                .map(|t| t.map(|i| i - 8))
                .collect(),
            shift: [0.0; 3],
        };
        assert!(share(&tube) > 0.7);
        assert_eq!(share(&cuboid([0.0; 3], [40.0, 40.0, 30.0])), 0.0);
        let l = Mesh::merged(&[
            cuboid([0.0; 3], [40.0, 40.0, 5.0]),
            cuboid([0.0, 0.0, 5.0], [5.0, 40.0, 30.0]),
        ]);
        assert_eq!(share(&l), 0.0);
        // A shallow pocket in a thick block is part of its outside.
        assert!(share(&cup(12.0)) < OPEN_SHARE);
    }

    #[test]
    fn the_opening_is_what_the_halves_own_section_leaves_of_the_flange() {
        // A 60 x 50 x 10 plate with four 4 mm holes round a 30 x 20 x 6 hollow, split at its middle.
        let plate = Bounds {
            min: [0.0, 0.0, 0.0],
            max: [60.0, 50.0, 10.0],
        };
        let holes = 4.0 * PI * 4.0;
        let outside = 2.0 * (3000.0 - holes) + 220.0 * 10.0 + 4.0 * PI * 4.0 * 10.0;
        let before = outside + 2.0 * 600.0 + 100.0 * 6.0;
        let section = 3000.0 - holes - 600.0;
        near(
            opening(&plate, 4, 4.0, before, before + 2.0 * section),
            600.0,
            1e-9,
        );
        // Split where the hollow is not met, the section is the whole plate less its holes.
        let section = 3000.0 - holes;
        near(
            opening(&plate, 4, 4.0, before, before + 2.0 * section),
            0.0,
            1e-9,
        );
    }

    #[test]
    fn the_flange_holds_the_keys_sockets() {
        assert_eq!(flange_thickness(4.0, None), 4.0);
        near(flange_thickness(4.0, Some((6.0, 0.2))), 4.7, 1e-9);
        assert_eq!(flange_thickness(8.0, Some((6.0, 0.2))), 8.0);
    }

    #[test]
    fn keys_that_would_run_into_the_bolt_holes_are_refused() {
        // The 30 x 20 x 10 block along X with a 1 mm wall: 22 x 12 mm across.
        let shell = Bounds {
            min: [-1.0; 3],
            max: [21.0, 11.0, 31.0],
        };
        let check = |flange, keys, bolts| check_keys_clear_bolts(&shell, flange, keys, bolts);
        // A 9.5 mm socket, a 9.5 mm hole and 1.5 mm between: 20.5 mm apart, so (12 + 29) / 2.
        let (keys, bolts) = (Some((18.6, 0.2)), Some(19.0));
        let e = check(22.0, keys, bolts).unwrap_err();
        assert!(e.contains("make the flange at least 29 mm"), "{e}");
        assert!(check(28.9, keys, bolts).is_err());
        assert!(check(29.0, keys, bolts).is_ok());
        assert!(check(22.0, None, bolts).is_ok() && check(22.0, keys, None).is_ok());
        // The layout agrees: at that width the nearest key and hole are 20.5 mm apart.
        let nearest = plan::key_positions(&shell, 29.0, Side::High)
            .iter()
            .flat_map(|k| {
                plan::bolt_positions(&shell, 29.0)
                    .into_iter()
                    .map(move |b| (k.0 - b.0).hypot(k.1 - b.1))
            })
            .fold(f64::INFINITY, f64::min);
        near(nearest, 20.5, 1e-9);
    }

    #[test]
    fn a_small_charge_does_not_read_zero() {
        let amount = |x| amount(x, f64::INFINITY);
        assert_eq!(amount(0.02815), 0.0282);
        assert_eq!(amount(0.0296), 0.0296);
        assert_eq!(amount(0.4494), 0.449);
        assert_eq!(amount(1.264), 1.26);
        assert_eq!(amount(12.34), 12.3);
        assert_eq!(amount(123.44), 123.4);
        assert_eq!(amount(0.0), 0.0);
    }

    #[test]
    fn a_rounded_charge_is_near_and_always_less_than_the_cavity_holds() {
        assert_eq!(amount(1.0564, 1.0601), 1.06);
        assert_eq!(amount(1.0564, 1.06), 1.056);
        assert_eq!(amount(1.0564, 1.0595), 1.056);
        // However the volume of 6 cm³ is measured.
        for most in [5.9999999, 6.0, 6.0000001] {
            assert_eq!(amount(5.9964, most), 5.996);
        }
        for k in 0..4000 {
            let x = 0.001 * 1.004f64.powi(k);
            for most in [x * 1.0005, x * 1.05, x * 2.0] {
                let shown = amount(x, most);
                assert!(shown > 0.0 && shown < most, "{shown} of {most}");
                assert!((shown / x - 1.0).abs() < 0.0051, "{shown} for {x}");
            }
        }
    }

    #[test]
    fn a_refusal_names_only_what_was_measured() {
        let e = refusal(5.0, &Refusal::Fills(Some(4.4)));
        assert!(e.contains("5 mm finished wall leaves no hollow") && e.contains("make it 4.4 mm, which"), "{e}");
        // Nothing found: no number but the wall asked for, and no claim that nothing works.
        let e = refusal(5.0, &Refusal::Fills(None));
        assert!(e.ends_with("or next to none: try a thinner wall") && !e.contains("too thin"), "{e}");
        let e = refusal(0.5, &Refusal::TooCoarse(Thicker::Unknown));
        assert!(e.ends_with("detailed: try a thicker wall"), "{e}");
        assert!(refusal(0.5, &Refusal::TooCoarse(Thicker::Works(1.13))).contains("make it 1.13 mm, which"));
        assert!(!refusal(0.5, &Refusal::TooCoarse(Thicker::Fills)).contains("make it"));
        let e = refusal(5.0, &Refusal::TooThin);
        assert!(e.contains("neither does 0.2 mm") && e.contains("too thin for a hollow casting"), "{e}");
        let e = refusal(0.2, &Refusal::TooThin);
        assert!(!e.contains("neither") && e.contains("too thin for a hollow casting"), "{e}");
    }

    #[test]
    fn a_refusal_never_recommends_a_size_the_dialog_refuses() {
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let entries = manifest["runtime"]["entries"].as_array().unwrap();
        let shell = entries.iter().find(|e| e["name"] == "shell-mold").unwrap();
        let least = |field: &str| shell["input_schema"]["properties"][field]["minimum"].as_f64().unwrap();
        assert_eq!(MIN_WALL, least("part_wall"));
        // The flange widths named are for keys and holes as small as the dialog takes, or bigger.
        let (key, bolt) = (least("key_diameter"), least("bolt_diameter"));
        for (keys, bolts) in [(Some((key, 0.0)), None), (None, Some(bolt))] {
            assert!(plan::check_wall(least("flange"), keys, bolts).unwrap_err().contains("at least 4 mm"));
        }
    }

    /// The bodies' whole volume a case in tests/ expects.
    fn expected(case: &str) -> f64 {
        let case: Value = serde_json::from_str(case).unwrap();
        case["expect"]["model"]["total"]["volume_mm3"]
            .as_f64()
            .unwrap()
    }

    /// The two cases without keys and holes, worked out by hand: the part, the layer round it
    /// (grown with round edges), and the flange outside that.
    #[test]
    fn the_cases_volumes_are_the_ones_worked_out_by_hand() {
        // The 30 x 20 x 10 block, 4 mm all round: six slabs, twelve quarter rounds, eight eighths of a ball.
        let layer = 2200.0 * 4.0 + PI * 16.0 * (30.0 + 20.0 + 10.0) + 4.0 / 3.0 * PI * 64.0;
        // The flange: 62 x 52, 4 mm each way from the middle, less the shell's 38 x 28 section with 4 mm corners.
        let flange = 8.0 * (62.0 * 52.0 - (38.0 * 28.0 - (4.0 - PI) * 16.0));
        near(
            expected(include_str!("../tests/shell-block-plain.json")),
            6000.0 + layer + flange,
            0.5,
        );
        // Parted at its bottom or top face, the flange's half past the face goes round the rounded
        // layer there: a 4 mm slab, four quarter rounds and four eighths of a ball.
        let section = 38.0 * 28.0 - (4.0 - PI) * 16.0;
        let past = 600.0 * 4.0 + 100.0 * PI * 4.0 + 2.0 / 3.0 * PI * 64.0;
        let flange = 8.0 * 62.0 * 52.0 - 4.0 * section - past;
        for case in [
            include_str!("../tests/shell-block-at-its-bottom-face.json"),
            include_str!("../tests/shell-block-at-its-top-face.json"),
        ] {
            near(expected(case), 6000.0 + layer + flange, 0.5);
        }

        // The float: a 25 mm radius, 80 mm long, its ends rounded by 18 mm. A rounded end is a disc
        // of 7 mm growing by a quarter circle: pi (7² x 18 + 2 x 7 x pi 18²/4 + 2/3 x 18³).
        let ended = |disc: f64, round: f64, radius: f64, straight: f64| {
            2.0 * PI
                * (disc * disc * round
                    + 2.0 * disc * PI * round * round / 4.0
                    + 2.0 / 3.0 * round.powi(3))
                + PI * radius * radius * straight
        };
        let part = ended(7.0, 18.0, 25.0, 44.0);
        near(part, 138750.0, 5.0);
        // Grown by 4 mm it is the same shape, 29 mm in radius with 22 mm rounds; its flange is 82 mm square.
        let grown = ended(7.0, 22.0, 29.0, 44.0);
        let flange = 8.0 * (82.0 * 82.0 - PI * 29.0 * 29.0);
        // The part itself stays in the design, and the shell is the grown shape less the part.
        near(
            expected(include_str!("../tests/shell-float-plain.json")),
            part + (grown - part) + flange,
            0.5,
        );
    }
}
