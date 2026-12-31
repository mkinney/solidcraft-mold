//! An injection mold's core and cavity inserts: the block round the part split into the cavity
//! (A) side, which the plastic comes in through, and the core (B) side, which the part is pushed
//! off by ejector pins.
//!
//! - **Parting**: a surface that follows the part's outline (see [`crate::parting`]), or a flat
//!   plane.
//! - **Cavities**: one, or 2 to 8 copies of the part in two columns ([`crate::layout`]), each
//!   turned if that lets its side actions out ([`crate::slots`]); or a family mold, one each of
//!   up to 4 parts, each raised or lowered so their partings meet at one level. With several
//!   and a parting that follows the outline, each cavity sits in a pocket that follows its
//!   outline, and the rest of the parting is level with the gates, so the runners lie on it.
//! - **Feed**: one cavity is edge gated on its chosen side (a tapered sprue, a cold-slug well, a
//!   round runner, a thin gate), or fed by a direct sprue into its top; several are gated on
//!   their -v sides from runners along each row, joined by a cross runner to the sprue.
//! - **Ejector pins**, **cooling channels**, **alignment keys**, **bolt holes**.
//! - **Side actions**: where an insert would lock on the part, a block of it that pulls sideways
//!   instead is cut out as its own body; **lifters** for undercuts inside the part, under the
//!   core, that nothing can pull out sideways.
//! - **Mold base**: plates round the inserts ([`crate::base`]).
//! - **Press frame**: inserts of a fixed size centred on the sprue, with seats for the press's
//!   locating ring and sprue bushing.
//! - **Two plain blocks** ([`crate::two_blocks`]): only the cavity, with the feed in the parting, for
//!   a hand or bench press.
//! - **Shot**: the plastic a shot takes, the area it presses on and the force to hold the mold
//!   shut, against the press's if given.

use crate::base;
use crate::casting::{self, flag, num, positive};
use crate::check::{self, Asked, Check, Kind, Own, Undercuts};
use crate::look;
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::gates;
use crate::core_block;
use crate::holder;
use crate::insert;
use crate::host::{self, run, step};
use crate::invalid;
use crate::layout::{self, Layout, Run, Shot, Way};
use crate::mesh_part;
use crate::mesh::{Columns, Mesh, reach};
use crate::parting::{Outline, Walls};
use crate::plan::{self, Bounds, Frame, Parting};
use crate::press;
use crate::slides::{self, Box3};
use crate::slots::Slot;
use crate::survey::{self, Survey};
use crate::threads;
use crate::two_blocks;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::f64::consts::PI;

const GRID: usize = 32;
/// Rays for a parting surface that follows the outline, at most: one section each, three calls
/// each (the sketch, its outline, finishing it). Fewer when the host-call budget needs them
/// elsewhere.
const RAYS: usize = 36;
const SAMPLES: usize = 8;
const OVERLAP: f64 = 0.2;
/// How far an ejector pin keeps from the part's walls, steps and edges (#59).
const PIN_CLEAR: f64 = 1.0;
/// The thinnest ejector pin the dialog takes.
const THINNEST_PIN: f64 = 1.0;
/// The most work ([`Columns::work`]) to look for all the parts' pin places: SolidCraft stops a run
/// that takes more than the `fuel` in plugin.json, and the rest of a mold needs some too.
const PIN_WORK: usize = 40_000_000;
/// How far a cavity's pocket reaches past its outline, with several cavities.
const POCKET: f64 = 2.5;
/// The gate's land: how long its thin part is.
const LAND: f64 = 1.5;
const HOST_CALLS: usize = 256;
/// The calls still to come once the reply is written.
const AFTER_ALL: usize = 3;
/// Calls kept back for the end of a run: selecting the result and framing it (2), the checks for
/// loose pieces after the split and the side actions (a measure each, and a join or removal for
/// what they find: up to 4), and slack.
const RESERVE: usize = 17;
/// The most boxes a slide's foot is built from (`layout::foot`), a call each. They are paid from the
/// calls left when the side actions are made, so the parting gives up no rays for them.
const FOOT_SLABS: usize = 4;
/// The most calls a slide takes without its foot, and the most the run makes after the side actions
/// without a mold base: loose pieces, colours, hiding the part, the draft, laying out, the press's
/// seats, the end.
const SLIDE_CALLS: usize = 17;
const AFTER_SLIDES: usize = 17;
/// How far a slide's foot and body reach under a parting that is not flat, mm: its height is read
/// off the outline, which the loft follows only so closely. Its heel starts at least as far over the
/// slide's bottom: with its edge in that face, the cut leaves the heel on the slide.
const FOOT_BELOW: f64 = 0.2;
/// The least of a slide's body a heel leaves at its top, along the way out, mm. With less, the heel
/// would cut the slide's tip off its body.
const HEEL_LEAVES: f64 = 1.0;
/// The steepest angle pin the option takes, degrees.
const MAX_PIN_ANGLE: f64 = 25.0;

/// How far a slide's tip is grown up and down past the undercut's samples, for a part this high.
fn tip_grown(height: f64) -> f64 {
    (0.02 * height).max(0.5)
}
const CAVITY_COLOUR: &str = "#d9534f";
const CORE_COLOUR: &str = "#5bc0de";
const SLIDER_COLOUR: &str = "#f0ad4e";
const LIFTER_COLOUR: &str = "#9b59b6";
const BASE_COLOUR: &str = "#a7b0ba";
const EJECTOR_COLOUR: &str = "#6c7a89";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gate {
    Edge,
    Direct,
    /// A fan gate this wide at the part.
    Fan(f64),
    /// A tunnel gate: its tip's diameter, its angle from the opening direction (degrees), and how
    /// far under the parting it meets the part.
    Tunnel { tip: f64, angle: f64, depth: f64 },
}

/// What one gate is cut as.
enum GateCut {
    /// A slot from (u0, v0) to (u1, v1), as thick as the gate.
    Block(f64, f64, f64, f64),
    Fan(gates::Fan),
    Tunnel(gates::Tunnel),
}

/// A press frame: the inserts' size across, and the press's seats on the cavity insert's top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PressFrame {
    pub length: f64,
    pub width: f64,
    pub ring: (f64, f64),
    pub bushing: (f64, f64),
}

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    /// How far a mesh too fine to read may be moved to reduce it, mm; 0 reduces none.
    pub reduce_within: f64,
    pub frame: Frame,
    /// None: follow the outline.
    pub flat: Option<(Parting, Option<(String, [f64; 3])>)>,
    pub walls: Walls,
    pub wall: f64,
    pub shrink: f64,
    pub cavities: usize,
    pub gap: f64,
    pub gate: Gate,
    /// The side a single cavity is gated on, across the pull.
    pub gate_side: Way,
    pub sprue: f64,
    pub runner: f64,
    pub runner_length: f64,
    pub gate_width: f64,
    pub gate_thickness: f64,
    pub ejectors: usize,
    pub ejector_diameter: f64,
    pub cooling: Option<f64>,
    /// Conformal cooling for printed inserts instead of straight lines: its distance from the part.
    pub conformal: Option<f64>,
    pub side_actions: bool,
    /// Turn cavities so their side actions can leave by the layout's outer sides.
    pub turn: bool,
    /// Lifters (and their angle, degrees from the pull) for undercuts inside the part that no side
    /// action can reach.
    pub lifters: Option<f64>,
    /// The angle pins' lean from the pull (degrees), driving the side actions out as the mold opens.
    pub pin_angle: f64,
    /// A mold base round the inserts (a stroke of 0: worked out from the parts and lifters).
    pub base: Option<base::Sizes>,
    pub keys: Option<(f64, f64)>,
    pub bolts: Option<f64>,
    pub press: Option<PressFrame>,
    pub density: f64,
    pub pressure: f64,
    pub press_shot: f64,
    pub press_clamp: f64,
    /// The press chosen from the list or typed in (#12), to check the mold against.
    pub press_check: Option<press::Press>,
    pub draft: f64,
    /// Ask Moldability about the part (#16).
    pub check_first: bool,
    pub show_draft: bool,
    pub hide_part: bool,
    pub lay_out: bool,
    /// Insert molding (#24): a metal part laid in the mold, that the plastic is molded round.
    pub insert: Option<String>,
    /// A holder made once round the inserts (#43), with a press frame.
    pub holder: Option<holder::Sizes>,
    /// The holder sized to fit the press chosen (#43), not round the inserts.
    pub holder_fits_press: bool,
    /// The insert is a plastic part molded before (overmolding), not a metal one.
    pub overmold: bool,
    /// Two plain blocks for a hand or bench press (#12) instead of inserts.
    pub two_blocks: Option<two_blocks::Choice>,
    /// A changeable core (#43, step 3): its sizes, the region's body and the variants.
    pub core_block: Option<(core_block::Sizes, String, Vec<String>)>,
}

/// Options for two plain blocks: what a pair of sawn blocks can't have is refused if it was asked
/// for (off by default), or left out if it is on by default.
fn plain(p: &Value, mut o: Options) -> Result<Options, PluginError> {
    if !flag(p, "two_blocks", false) {
        return Ok(o);
    }
    for (field, asked, what) in [
        ("mold_base", o.base.is_some(), "a mold base"),
        ("press_frame", o.press.is_some(), "a press frame or a holder"),
        ("insert", o.insert.is_some(), "an insert to mold round"),
        ("core_block", o.core_block.is_some(), "a changeable core"),
        ("cooling_kind", o.conformal.is_some(), "conformal cooling (they are sawn and drilled, not printed)"),
        ("cavities", o.cavities > 1, "more than one cavity"),
        ("gate", o.gate != Gate::Edge, "a direct, fan or tunnel gate (their feed is in the parting, with an edge gate)"),
    ] {
        if asked {
            return Err(invalid(field, format!("two plain blocks can't have {what}: change that, or turn off Two plain blocks")));
        }
    }
    let vent = num(p, "block_vent_depth", 0.02);
    if !(0.0..=1.0).contains(&vent) {
        return Err(invalid("block_vent_depth", "between 0 (no vent) and 1 mm"));
    }
    o.two_blocks = Some(two_blocks::Choice { pins: o.keys, vent: (vent > 0.0).then_some(vent) });
    o.flat = o.flat.or(Some((Parting::Widest, None)));
    (o.ejectors, o.cooling, o.conformal, o.bolts, o.keys, o.side_actions, o.lifters) = (0, None, None, None, None, false, None);
    Ok(o)
}

/// The feed: down a sprue along the opening, or in the parting of two plain blocks.
enum Feeding {
    Sprue(FeedPlan),
    Blocks(two_blocks::Layout),
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let choice = p.get("parting").and_then(Value::as_str).unwrap_or("follow");
        let flat = if choice == "follow" { None } else { Some(casting::flat_parting(p, choice)?) };
        let gate = match p.get("gate").and_then(Value::as_str).unwrap_or("edge") {
            "edge" => Gate::Edge,
            "direct" => Gate::Direct,
            "fan" => Gate::Fan(positive(p, "fan_width", 12.0)?),
            "tunnel" => {
                let angle = num(p, "tunnel_angle", 45.0);
                if !(20.0..=60.0).contains(&angle) {
                    return Err(invalid("tunnel_angle", "between 20° and 60° from the opening direction"));
                }
                Gate::Tunnel { tip: positive(p, "tunnel_tip", 1.2)?, angle, depth: positive(p, "tunnel_depth", 3.0)? }
            }
            other => return Err(invalid("gate", format!("`{other}` is not edge, fan, tunnel or direct"))),
        };
        let ejectors = p.get("ejectors").and_then(Value::as_u64).unwrap_or(4);
        if ejectors > 12 {
            return Err(invalid("ejectors", "at most 12"));
        }
        let cavities = p.get("cavities").and_then(Value::as_u64).unwrap_or(1) as usize;
        if !(1..=8).contains(&cavities) {
            return Err(invalid("cavities", "1 to 8"));
        }
        if cavities > 1 && gate == Gate::Direct {
            return Err(invalid("gate", "several cavities are fed by runners: choose the edge gate"));
        }
        let frame = casting::frame(p)?;
        let gate_side = match p.get("gate_side").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => Way { axis: 0, sign: -1.0 },
            side => {
                let (sign, axis) = match side.as_bytes() {
                    [b'-', c] => (-1.0, *c),
                    [b'+', c] => (1.0, *c),
                    _ => return Err(invalid("gate_side", format!("`{side}` is not a side"))),
                };
                let world = match axis {
                    b'X' => 0,
                    b'Y' => 1,
                    b'Z' => 2,
                    _ => return Err(invalid("gate_side", format!("`{side}` is not a side"))),
                };
                if world == frame.w {
                    return Err(invalid("gate_side", format!("the gate goes in from a side across the opening direction ({}): not {side}", frame.axis_name())));
                }
                Way { axis: if world == (frame.w + 1) % 3 { 0 } else { 1 }, sign }
            }
        };
        let press = if flag(p, "press_frame", false) {
            let nonneg = |k: &str, d: f64| {
                let x = num(p, k, d);
                if x.is_finite() && x >= 0.0 { Ok(x) } else { Err(invalid(k, "can't be less than 0")) }
            };
            Some(PressFrame {
                length: positive(p, "frame_length", 100.0)?,
                width: positive(p, "frame_width", 100.0)?,
                ring: (nonneg("ring_diameter", 0.0)?, nonneg("ring_depth", 5.0)?),
                bushing: (nonneg("bushing_diameter", 0.0)?, nonneg("bushing_depth", 10.0)?),
            })
        } else {
            None
        };
        plain(p, Options {
            two_blocks: None,
            body: host::picked_bodies(p, "body")?,
            reduce_within: casting::reduce_within(p)?,
            holder_fits_press: flag(p, "holder", false) && match p.get("holder_size").and_then(Value::as_str).unwrap_or("inserts") {
                "inserts" => false,
                "press" => {
                    if press::read(p)?.is_none() {
                        return Err(invalid("press", "pick the press to fit the holder to, or size the holder round the inserts"));
                    }
                    true
                }
                other => return Err(invalid("holder_size", format!("`{other}` is not inserts or press"))),
            },
            holder: if flag(p, "holder", false) {
                if !flag(p, "press_frame", false) {
                    return Err(invalid("holder", "the holder is made round inserts of a fixed size: turn on Fit a press frame"));
                }
                if flag(p, "mold_base", false) {
                    return Err(invalid("holder", "a mold base and a holder both hold the inserts: choose one"));
                }
                if flag(p, "lay_out", false) {
                    return Err(invalid("lay_out", "the inserts stay in the holder: turn off Lay out for printing"));
                }
                Some(holder::Sizes {
                    length: num(p, "holder_length", 0.0).max(0.0),
                    width: num(p, "holder_width", 0.0).max(0.0),
                    wall: positive(p, "holder_wall", 15.0)?,
                    back: positive(p, "holder_back", 10.0)?,
                    proud: num(p, "holder_proud", 0.05).max(0.0),
                    relief: num(p, "relief_radius", 3.0).max(0.0),
                    guide: positive(p, "holder_guide_diameter", 6.0)?,
                    screw: if flag(p, "holder_screws", true) { positive(p, "holder_screw_diameter", 4.5)? } else { 0.0 },
                    clearance: num(p, "print_clearance", 0.0).max(0.0),
                })
            } else {
                None
            },
            core_block: if flag(p, "core_block", false) {
                let region = match host::picked_bodies(p, "core_region")?.as_slice() {
                    [one] => one.clone(),
                    [] => return Err(invalid("core_region", "pick a body whose box marks the region round the detail to change")),
                    _ => return Err(invalid("core_region", "pick one body for the core region")),
                };
                let variants = host::picked_bodies(p, "core_variants")?;
                if variants.len() > core_block::MOST_VARIANTS {
                    return Err(invalid("core_variants", format!("at most {} variants in one run", core_block::MOST_VARIANTS)));
                }
                if variants.contains(&region) {
                    return Err(invalid("core_variants", "the core region's body is not a variant: pick it only as the region"));
                }
                Some((
                    core_block::Sizes {
                        clearance: num(p, "core_clearance", 0.05).max(0.0),
                        flange: positive(p, "core_flange", 3.0)?,
                        screw: if flag(p, "core_screws", true) { positive(p, "core_screw_diameter", 3.0)? } else { 0.0 },
                    },
                    region,
                    variants,
                ))
            } else {
                None
            },
            overmold: match p.get("insert_material").and_then(Value::as_str).unwrap_or("metal") {
                "metal" => false,
                "plastic" => true,
                other => return Err(invalid("insert_material", format!("`{other}` is not metal or plastic"))),
            },
            insert: match host::picked_bodies(p, "insert")?.as_slice() {
                [] => None,
                [one] => Some(one.clone()),
                _ => return Err(invalid("insert", "pick one insert")),
            },
            frame,
            flat,
            walls: match p.get("walls").and_then(Value::as_str).unwrap_or("middle") {
                "middle" => Walls::Middle,
                "bottom" => Walls::Bottom,
                "top" => Walls::Top,
                other => return Err(invalid("walls", format!("`{other}` is not middle, bottom or top"))),
            },
            wall: positive(p, "wall", 15.0)?,
            shrink: casting::shrink(p, 0.5)?,
            cavities,
            gap: positive(p, "cavity_gap", 12.0)?,
            gate,
            gate_side,
            sprue: positive(p, "sprue_diameter", 3.5)?,
            runner: positive(p, "runner_diameter", 4.0)?,
            runner_length: positive(p, "runner_length", 8.0)?,
            gate_width: positive(p, "gate_width", 3.0)?,
            gate_thickness: positive(p, "gate_thickness", 1.0)?,
            ejectors: ejectors as usize,
            ejector_diameter: positive(p, "ejector_diameter", 3.0)?,
            cooling: if flag(p, "cooling", true) { Some(positive(p, "cooling_diameter", 6.0)?) } else { None },
            conformal: match (flag(p, "cooling", true), p.get("cooling_kind").and_then(Value::as_str).unwrap_or("straight")) {
                (_, "straight") | (false, _) => None,
                (true, "conformal") => Some(positive(p, "conformal_offset", 10.0)?),
                (_, other) => return Err(invalid("cooling_kind", format!("`{other}` is not straight or conformal"))),
            },
            side_actions: flag(p, "side_actions", true),
            turn: flag(p, "turn_cavities", true),
            base: if flag(p, "mold_base", false) {
                if flag(p, "lay_out", false) {
                    return Err(invalid("lay_out", "the inserts stay in the mold base: turn off Lay out for printing"));
                }
                Some(base::Sizes {
                    margin: positive(p, "base_margin", 25.0)?,
                    overhang: num(p, "clamp_overhang", 20.0).max(0.0),
                    clamp: positive(p, "clamp_thickness", 15.0)?,
                    support: positive(p, "support_thickness", 20.0)?,
                    ejector: positive(p, "ejector_plate_thickness", 15.0)?,
                    retainer: positive(p, "retainer_thickness", 12.0)?,
                    stroke: num(p, "ejector_stroke", 0.0).max(0.0),
                    guide: positive(p, "guide_pin_diameter", 12.0)?,
                    return_pin: positive(p, "return_pin_diameter", 10.0)?,
                    knockout: positive(p, "knockout_diameter", 25.0)?,
                    screw: if flag(p, "base_screws", true) { positive(p, "base_screw_diameter", 6.6)? } else { 0.0 },
                })
            } else {
                None
            },
            pin_angle: {
                let a = num(p, "angle_pin_angle", 15.0);
                if !(5.0..=MAX_PIN_ANGLE).contains(&a) {
                    return Err(invalid("angle_pin_angle", "between 5° and 25°"));
                }
                a
            },
            lifters: if flag(p, "lifters", true) {
                let a = num(p, "lifter_angle", 8.0);
                if !(3.0..=20.0).contains(&a) {
                    return Err(invalid("lifter_angle", "between 3° and 20°"));
                }
                Some(a)
            } else {
                None
            },
            keys: casting::keys(p, true, 8.0, 0.1)?,
            bolts: if flag(p, "bolts", true) { Some(positive(p, "bolt_diameter", 5.5)?) } else { None },
            press,
            density: positive(p, "density", 1.05)?,
            pressure: positive(p, "cavity_pressure", 30.0)?,
            press_shot: num(p, "press_shot", 0.0).max(0.0),
            press_clamp: num(p, "press_clamp", 0.0).max(0.0),
            press_check: press::read(p)?,
            draft: num(p, "draft_angle", 1.0).clamp(0.0, 30.0),
            check_first: flag(p, "check_first", true),
            show_draft: flag(p, "show_draft", false),
            hide_part: flag(p, "hide_part", true),
            lay_out: flag(p, "lay_out", false),
        })
    }
}

/// The parting surface: flat, following the outline of one cavity, or (several cavities) each
/// cavity's outline inside its pocket and level elsewhere.
enum Surface {
    Flat(f64),
    /// Each part's outline (on the part where it is), each cavity's place and pocket.
    Follow { outlines: Vec<Outline>, slots: Vec<Slot>, pockets: Vec<Bounds>, level: f64 },
}

impl Surface {
    /// How far under it a slide that stands on it reaches: none on a flat one.
    fn margin(&self) -> f64 {
        match self {
            Surface::Flat(_) => 0.0,
            Surface::Follow { .. } => FOOT_BELOW,
        }
    }

    fn at(&self, u: f64, v: f64) -> f64 {
        match self {
            Surface::Flat(h) => *h,
            Surface::Follow { outlines, slots, pockets, level } => {
                if pockets.is_empty() {
                    return outlines[0].height_at(u, v);
                }
                pockets.iter().zip(slots).find(|(b, _)| (b.min[0]..=b.max[0]).contains(&u) && (b.min[1]..=b.max[1]).contains(&v)).map_or(*level, |(_, s)| {
                    let (pu, pv) = s.to_part(u, v);
                    outlines[s.part].height_at(pu, pv) + s.dw
                })
            }
        }
    }
}

/// The parts' threads (SolidCraft's list of them), each judged where its cavity is (the first
/// cavity of its part), with a note each; the holes' list is asked only when a part has a thread
/// in a hole, to see whether it is modelled.
fn threads_needs(f: Frame, names: &[String], all: &[Value], slots: &[Slot], surface: &Surface, notes: &mut Vec<String>) -> Result<Value, PluginError> {
    let mut out = Vec::new();
    for (k, name) in names.iter().enumerate() {
        let mine: Vec<&Value> = all.iter().filter(|t| t["body"].as_str() == Some(name)).collect();
        let Some(slot) = slots.iter().find(|s| s.part == k) else { continue };
        if mine.is_empty() {
            continue;
        }
        let to_mold = |p: [f64; 3]| {
            let l = f.local(p);
            let (u, v) = slot.to_mold(l[0], l[1]);
            [u, v, l[2] + slot.dw]
        };
        let mut holes: Vec<(String, [f64; 3], bool)> = Vec::new();
        if mine.iter().any(|t| t["internal"] == true) {
            let reply = run("inspect.holes", json!({"body": name}))?;
            for h in reply["holes"].as_array().into_iter().flatten() {
                let (Some(d), Some(c)) = (h["thread"]["designation"].as_str(), h["center"].as_array()) else { continue };
                let c: Vec<f64> = c.iter().filter_map(Value::as_f64).collect();
                if c.len() == 3 {
                    holes.push((d.to_string(), to_mold([c[0], c[1], c[2]]), h["thread"]["modeled"] == true));
                }
            }
        }
        for t in mine {
            let Some(th) = threads::Thread::read(t, &holes, &to_mold) else { continue };
            let verdict = threads::judge(&th, &|u, v| surface.at(u, v));
            let note = threads::note(&th, &verdict, &plan::round);
            notes.push(if names.len() > 1 { format!("{name}: {note}") } else { note });
            out.push(threads::reply(&th, &verdict));
        }
    }
    Ok(if out.is_empty() { Value::Null } else { json!(out) })
}

/// Where the part's side is on a line along u (axis 0) or v (axis 1) at the other coordinate
/// `across` and height `w`: its lowest crossing (the -u or -v side) or, `high`, its highest.
fn side_edge(local: &Mesh, axis: usize, across: f64, w: f64, high: bool) -> Option<f64> {
    let along = Mesh {
        points: local.points.iter().map(|p| if axis == 0 { [p[1], p[2], p[0]] } else { [p[0], p[2], p[1]] }).collect(),
        triangles: local.triangles.clone(),
        shift: [0.0; 3],
    };
    let columns = Columns::new(&along);
    // At the height asked, or just inside it (a parting on the part's top or bottom face).
    [w, w - 0.3, w + 0.3].iter().find_map(|&h| {
        let runs = columns.runs(across, h);
        if high { runs.last().map(|r| r.1) } else { runs.first().map(|r| r.0) }
    })
}

/// What the feed built: the sprue, the volume of plastic in it, and the area it covers.
struct Fed {
    sprue: (f64, f64),
    volume: f64,
    area: f64,
    reply: Value,
}

/// One part of the mold (a family mold has several): its mesh and survey, in the mold's frame
/// but where the part itself is.
struct Part {
    local: Mesh,
    pb: Bounds,
    survey: Survey,
}

/// The angle (from +u, counterclockwise) a way points at.
fn angle_of(w: Way) -> f64 {
    match (w.axis, w.sign > 0.0) {
        (0, true) => 0.0,
        (0, false) => PI,
        (_, true) => 0.5 * PI,
        _ => 1.5 * PI,
    }
}

/// The ways a block from `b` (a box on the part) can pull out sideways with nothing of the part
/// beyond it, on the part as it is (not turned).
pub(crate) fn free_ways(local: &Mesh, b: &Bounds, tol: f64) -> Vec<Way> {
    ways_free(local, b, tol, false)
}

/// [`free_ways`], testing with `opening_only` only the points in the opening (the injection mold's
/// side actions, #59): a round or slanted opening's box has corners in the wall round it (part all
/// across the region), and the wall's own face there, set back from the region's edge, isn't what
/// holds the action.
/// Only when no way is free on all 16 points, so an opening that already had its way keeps it.
fn ways_free(local: &Mesh, b: &Bounds, tol: f64, opening_only: bool) -> Vec<Way> {
    let all = ways_tested(local, b, tol, false);
    if !all.is_empty() || !opening_only {
        return all;
    }
    ways_tested(local, b, tol, true)
}

fn ways_tested(local: &Mesh, b: &Bounds, tol: f64, opening_only: bool) -> Vec<Way> {
    Way::ALL
        .into_iter()
        .filter(|way| {
            let a = way.axis;
            let c = 1 - a;
            let along = Mesh {
                points: local.points.iter().map(|p| if a == 0 { [p[1], p[2], p[0]] } else { [p[0], p[2], p[1]] }).collect(),
                triangles: local.triangles.clone(),
                shift: [0.0; 3],
            };
            let cols = Columns::new(&along);
            let start = if way.sign > 0.0 { b.min[a] } else { b.max[a] };
            let points: Vec<Vec<(f64, f64)>> = (0..16)
                .map(|k| {
                    let x = b.min[c] + (b.max[c] - b.min[c]) * ((k / 4) as f64 + 0.5) / 4.0;
                    let w = b.min[2] + (b.max[2] - b.min[2]) * ((k % 4) as f64 + 0.5) / 4.0;
                    cols.runs(x, w)
                })
                .collect();
            let opening: Vec<&Vec<(f64, f64)>> = points.iter().filter(|r| !opening_only || !layout::mostly_filled(r, b.min[a], b.max[a])).collect();
            let tested: Vec<&Vec<(f64, f64)>> = if opening.is_empty() { points.iter().collect() } else { opening };
            tested.iter().all(|r| layout::clear(r, start, *way, tol))
        })
        .collect()
}

/// Whether the opening in the region `b` along `way` is rounded or slanted: some of the points over
/// its box are in the wall round it, and some in the opening.
fn rounded_opening(local: &Mesh, b: &Bounds, way: Way) -> bool {
    let (a, c) = (way.axis, 1 - way.axis);
    let along = lengthwise(local, a);
    let cols = Columns::new(&along);
    let filled = (0..16)
        .filter(|k| {
            let x = b.min[c] + (b.max[c] - b.min[c]) * ((k / 4) as f64 + 0.5) / 4.0;
            let w = b.min[2] + (b.max[2] - b.min[2]) * ((k % 4) as f64 + 0.5) / 4.0;
            layout::mostly_filled(&cols.runs(x, w), b.min[a], b.max[a])
        })
        .count();
    filled > 0 && filled < 16
}

/// The [`free_ways`] that do not lead on through the inside of the part and another wall of it (whose
/// box is `pb`), for a side action's block as wide and as high as [`path_of`] makes it.
fn ways_out(local: &Mesh, pb: &Bounds, b: &Bounds, tol: f64) -> Vec<Way> {
    ways_free(local, b, tol, true)
        .into_iter()
        .filter(|way| {
            let c = 1 - way.axis;
            let along = lengthwise(local, way.axis);
            let cols = Columns::new(&along);
            let grow = (pb.size(c) / GRID as f64 / 2.0, tip_grown(pb.size(2)));
            !layout::through_a_wall(&|x, w| cols.runs(x, w), b, *way, grow, pb)
        })
        .collect()
}

/// The mesh with u (`axis` 0) or v (1) as its height, for runs along that axis at (the other, w).
fn lengthwise(local: &Mesh, axis: usize) -> Mesh {
    Mesh {
        points: local.points.iter().map(|p| if axis == 0 { [p[1], p[2], p[0]] } else { [p[0], p[2], p[1]] }).collect(),
        triangles: local.triangles.clone(),
        shift: [0.0; 3],
    }
}

/// The solid.move arguments that put a cavity (or anything built on the part where it is) in
/// its slot: turned about the part's middle, then moved.
fn place_args(f: Frame, s: &Slot) -> Value {
    let mut a = json!({"translate": f.world(s.by.0, s.by.1, s.dw)});
    if s.turn % 4 != 0 {
        a["axis"] = json!(f.normal());
        a["angle"] = json!(format!("{} deg", 90 * (s.turn % 4) as u32));
        a["origin"] = json!(f.world(s.mid.0, s.mid.1, 0.0));
    }
    a
}

fn moved(bodies: &[&str], f: Frame, s: &Slot, copy: Option<&str>) -> Result<Option<String>, PluginError> {
    let mut a = place_args(f, s);
    a["bodies"] = json!(bodies);
    if let Some(name) = copy {
        a["copy"] = json!(true);
        a["body_name"] = json!(name);
        return Ok(Some(host::created(&run("solid.move", a)?, "solid.move")?));
    }
    if !s.is_home() {
        run("solid.move", a)?;
    }
    Ok(None)
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    host::look_when_curved();
    // Insert molding parts flat: a curved parting surface through a metal insert is not made.
    let flat_for_insert;
    // So does a changeable core: its block meets the fixed core square to a flat parting.
    let o = if (o.insert.is_some() || o.core_block.is_some()) && o.flat.is_none() {
        flat_for_insert = Options { flat: Some((Parting::Widest, None)), ..o.clone() };
        &flat_for_insert
    } else {
        o
    };
    let f = o.frame;
    plan::check_wall(o.wall, o.keys, o.bolts).map_err(|e| invalid("wall", e))?;
    let names = host::parts(&o.body, true)?;
    let family = names.len() > 1;
    if names.len() > 4 {
        return Err(invalid("body", "a family mold holds at most 4 parts"));
    }
    if family {
        if o.cavities > 1 {
            return Err(invalid("cavities", "a family mold has one cavity of each part: leave Cavities at 1"));
        }
        if o.gate == Gate::Direct {
            return Err(invalid("gate", "a family mold is fed by runners from one sprue: choose the edge gate"));
        }
        if matches!(o.flat, Some((_, Some(_)))) {
            return Err(invalid("parting", "a picked face parts only its own part: choose another parting for a family mold"));
        }
    }
    if family && o.two_blocks.is_some() {
        return Err(invalid("body", "two plain blocks mold one part: pick one, or turn off Two plain blocks"));
    }
    if o.insert.is_some() {
        if family {
            return Err(invalid("insert", "insert molding takes one part: pick one part, or leave Insert empty"));
        }
        if o.cavities > 1 {
            return Err(invalid("cavities", "insert molding has one cavity, loaded by hand: leave Cavities at 1"));
        }
    }
    if let (Some(offset), Some(d)) = (o.conformal, o.cooling)
        && offset < d / 2.0 + 1.5
    {
        return Err(invalid("conformal_offset", format!("at least {} mm, so 1.5 mm of insert is left between the channel and the part", plan::round(d / 2.0 + 1.5))));
    }
    if o.conformal.is_some() {
        if family || o.cavities > 1 {
            return Err(invalid("cooling_kind", "conformal cooling is for one part in one cavity: pick one part and leave Cavities at 1, or use straight cooling"));
        }
        if o.core_block.is_some() {
            return Err(invalid("cooling_kind", "a changeable core would cut through the conformal channel: use straight cooling, or no changeable core"));
        }
    }
    if let Some((_, region, variants)) = &o.core_block {
        if family || o.cavities > 1 {
            return Err(invalid("core_block", "a changeable core is for one part in one cavity: pick one part and leave Cavities at 1"));
        }
        if o.insert.is_some() {
            return Err(invalid("core_block", "insert molding and a changeable core both go in the core: choose one"));
        }
        if names.contains(region) || variants.iter().any(|v| names.contains(v)) {
            return Err(invalid("core_region", "the core region and the variants are other bodies than the part"));
        }
    }
    step(0.0, if family { "Reading the parts" } else { "Reading the part" })?;
    let (prepared, meshes, insert) = match &o.insert {
        Some(ins) => {
            let (p, i) = insert::molded_with(&names[0], ins, f, o.shrink, o.overmold)?;
            (vec![p], Vec::new(), Some(i))
        }
        None => {
            mesh_part::watch(o.wall);
            let (prepared, meshes) = casting::prepare(&names, o.shrink, o.reduce_within)?;
            (prepared, meshes, None)
        }
    };
    if let (Some(m), Some(_)) = (meshes.first(), &o.core_block) {
        return Err(PluginError::Unsupported(format!(
            "`{}` is a mesh, and a changeable core needs a solid, to compare it with its variants: run Convert Mesh (mesh.convert) on it first (copy it first to keep the mesh)",
            m.part
        )));
    }
    let parts: Vec<Part> = prepared
        .iter()
        .map(|p| {
            let local = p.mesh.local(f);
            let pb = casting::local_bounds(std::slice::from_ref(p), f);
            let survey = Survey::new(&local, pb, GRID);
            Part { local, pb, survey }
        })
        .collect();
    let np = parts.len();
    let n = if family { np } else { o.cavities };
    let part_of = |k: usize| if family { k } else { 0 };
    let mid = |p: usize| (parts[p].pb.mid(0), parts[p].pb.mid(1));
    let gap = if n > 1 { o.gap.max(2.0 * POCKET + o.runner + 4.0) } else { o.gap };
    let mut notes: Vec<String> = insert.as_ref().map(|i| i.notes.clone()).unwrap_or_default();
    // The gate's way in the mold: one cavity its gate side, several their -v sides.
    let gate_way = if n > 1 { Way { axis: 1, sign: -1.0 } } else { o.gate_side };

    // Undercuts against a flat parting at each part's widest: a fair sign of side actions to
    // come (they take host calls), and which way each part's undercuts can pull out.
    // Where the part will lock, worked out before any steps are spent (it decides how many go to
    // side actions, and which way cavities turn): against a parting that follows the outline,
    // that outline found at full fineness (no host calls); against a flat one, at the widest.
    // With the grid the columns are on, and the widest height (for gating).
    let probes: Vec<(plan::Grid, f64, Vec<(plan::Undercut, f64, f64)>)> = parts
        .iter()
        .map(|p| {
            let probe = Survey::new(&p.local, p.pb, 16);
            let h = probe.widest(24);
            let trapped = |survey: &Survey, x: plan::Undercut, at: f64| {
                let (w0, w1) = Survey::gap(&survey.runs[x.column], at, x.top);
                (x, w0, w1)
            };
            let outline = if o.flat.is_none() { Outline::follow(&p.local, RAYS, SAMPLES, o.walls).ok() } else { None };
            match outline {
                Some(line) => {
                    let s = &p.survey;
                    let locked = s.undercuts(|u, v| line.height_at(u, v)).into_iter().map(|x| {
                        let (u, v) = s.grid.column(x.column);
                        trapped(s, x, line.height_at(u, v))
                    }).collect();
                    (s.grid.clone(), h, locked)
                }
                None => {
                    let locked = probe.undercuts(|_, _| h).into_iter().map(|x| trapped(&probe, x, h)).collect();
                    (probe.grid.clone(), h, locked)
                }
            }
        })
        .collect();
    let likely_locked = probes.iter().any(|p| !p.2.is_empty());
    if likely_locked && o.conformal.is_some() && (o.side_actions || o.lifters.is_some()) {
        return Err(invalid("cooling_kind", "the part has undercuts for side actions or lifters, which would cut through a conformal channel: use straight cooling, or turn off Side actions and Lifters"));
    }

    // Turned cavities: with several, each is turned (a quarter turn at a time) so its undercuts'
    // side actions can leave by the layout's outer sides, if a turn lets more of them out and
    // still leaves a side to gate.
    let order = Layout::sized(&vec![(1.0, 1.0); n], 1.0);
    let turns: Vec<u8> = (0..n)
        .map(|k| {
            let p = part_of(k);
            if n == 1 || !o.side_actions || !o.turn || probes[p].2.is_empty() {
                return 0;
            }
            let (probe, h, locked) = &probes[p];
            let tol = 1e-3 * probe.bounds.size(2).max(1.0);
            let regions = layout::trapped(probe, locked, 4);
            let free: Vec<Vec<Way>> = regions.iter().map(|t| ways_out(&parts[p].local, &parts[p].pb, &t.bounds, tol)).collect();
            let outward = layout::outward(&order, k, o.gate_side);
            let (uc, vc) = mid(p);
            let mut best = (0u8, 0usize);
            for q in [0u8, 2, 1, 3] {
                let s = Slot { part: p, turn: q, mid: (uc, vc), by: (0.0, 0.0), dw: 0.0 };
                let d = s.way_to_part(gate_way);
                let gateable = side_edge(&parts[p].local, d.axis, if d.axis == 0 { vc } else { uc }, *h, d.sign > 0.0).is_some();
                if !gateable && q != 0 {
                    continue;
                }
                let score = free.iter().filter(|ways| ways.iter().any(|w| outward.contains(&s.way_to_mold(*w)))).count();
                if score > best.1 {
                    best = (q, score);
                }
            }
            best.0
        })
        .collect();

    // The cavities' places: each part's middle on its place in the layout.
    let home = |k: usize| Slot { part: part_of(k), turn: turns[k], mid: mid(part_of(k)), by: (0.0, 0.0), dw: 0.0 };
    let sizes: Vec<(f64, f64)> = (0..n).map(|k| home(k).size(&parts[part_of(k)].pb)).collect();
    let lay = Layout::sized(&sizes, gap);
    let anchor = mid(0);
    let mut slots: Vec<Slot> = (0..n)
        .map(|k| {
            let m = mid(part_of(k));
            Slot { by: (anchor.0 + lay.offsets[k].0 - m.0, anchor.1 + lay.offsets[k].1 - m.1), ..home(k) }
        })
        .collect();

    // The host-call budget: everything else first, the parting's rays with what is left.
    let per_cavity_pins = if n > 1 { o.ejectors.min((24 / n).max(1)) } else { o.ejectors };
    // The mold base's plates, pockets and pins; its screws (4 + 4, a hole and a counterbore
    // each) and the inserts' bolts' counterbores, unless they would leave the parting too few
    // rays: then the screws are left out (the rest of the base is worth more).
    let screw_calls = match o.base {
        Some(b) if b.screw > 0.0 => 16 + 2 * o.bolts.map_or(0, |_| 4),
        _ => 0,
    };
    // The parts' threads, read now so the holes' lists asked later are counted (the list itself
    // comes from RESERVE: it changes no other count).
    let listed_threads: Vec<Value> = run("model.threads", json!({}))?["threads"].as_array().cloned().unwrap_or_default();
    let thread_calls = names.iter().filter(|n| listed_threads.iter().any(|t| t["body"].as_str() == Some(n.as_str()) && t["internal"] == true)).count();
    let mut base_calls = 90 + thread_calls + mesh_part::MOST_CALLS * meshes.len() + if o.conformal.is_some() { CONFORMAL_CALLS } else { 0 } + if matches!(o.gate, Gate::Fan(_)) { 3 * n } else { 0 } + if insert.is_some() { insert::CALLS - 4 + 1 } else { 0 } + n * (7 + per_cavity_pins) + (np - 1) * 6 + host::placing_calls() + if o.base.is_some() { 26 + screw_calls } else { 0 } + if o.holder.is_some() { holder::CALLS + 4 + n * per_cavity_pins + 4 } else { 0 }
        + o.core_block.as_ref().map_or(0, |(_, _, v)| core_block::CALLS + v.len() * (core_block::CALLS_PER_VARIANT + per_cavity_pins));
    let mut screws = o.base.is_some_and(|b| b.screw > 0.0);
    let least = if n > 1 { 16 } else { 20 };
    if screws && o.flat.is_none() && (HOST_CALLS.saturating_sub(base_calls + RESERVE) / 3 / np).min(RAYS) / 4 * 4 < least {
        base_calls -= screw_calls;
        screws = false;
        notes.push("the mold base's screws are left out: this run has not the steps for them as well (a flat parting leaves more)".into());
    }
    // Side actions: up to 4 for one cavity; with several, one or two for each. Steps are set aside
    // for as many as the probe finds regions to free (a slide takes 13, 14 with a mold base for
    // its pocket in the plates, a lifter fewer; and one to colour them all), as far as that
    // leaves the parting its least rays (16 with several cavities or parts, else 20); then the
    // run makes no more than the steps left can pay for, so it never runs out.
    let wanted = if o.side_actions { if n == 1 { 4 } else { n * (4 / n).max(1) } } else { 0 };
    let found: usize = (0..n).map(|k| layout::trapped(&probes[part_of(k)].0, &probes[part_of(k)].2, 4).len()).sum();
    let per_slide = 13 + o.base.is_some() as usize;
    let least_rays = if n > 1 { 16 } else { 20 };
    let left_after = |sliders: usize| HOST_CALLS.saturating_sub(base_calls + RESERVE + if sliders > 0 { sliders * per_slide + 3 } else { 0 });
    let rays_with = |sliders: usize| (left_after(sliders) / 3 / np).min(RAYS) / 4 * 4;
    let mut reserved = if likely_locked { wanted.min(found) } else { 0 };
    if o.flat.is_none() {
        while reserved > 0 && rays_with(reserved) < least_rays {
            reserved -= 1;
        }
    }
    let rays = if o.flat.is_none() {
        let rays = rays_with(reserved);
        if rays < least_rays {
            return Err(PluginError::Unsupported(if family {
                format!("a family of {np} parts leaves too few steps for parting surfaces that follow their outlines: choose a flat parting, or fewer parts")
            } else {
                format!("{n} cavities leave too few steps for a parting that follows the outline: choose a flat parting, or fewer cavities or ejector pins")
            }));
        }
        rays
    } else {
        0
    };
    let spare = HOST_CALLS.saturating_sub(base_calls + RESERVE + 3 * rays * np + 3);
    let slider_budget = wanted.min(spare / per_slide);
    // Said only if something is still locked once the side actions are made: the probe can count
    // one hole as two regions (one each side of a thin wall) that a single slide frees.
    let mut short_of_steps = None;
    if wanted > 0 && likely_locked && slider_budget < wanted.min(found) {
        short_of_steps = Some(format!(
            "steps for {slider_budget} side action{} of the {} the part may need: a run may take only so many{}",
            if slider_budget == 1 { "" } else { "s" },
            wanted.min(found),
            if o.flat.is_none() { "; a flat parting leaves more" } else { "" }
        ));
    }
    if per_cavity_pins < o.ejectors {
        notes.push(format!("{per_cavity_pins} ejector pins a cavity (of {} asked): {n} cavities share the steps a run may take", o.ejectors));
    }

    step(0.1, "Finding the parting surface")?;
    let outlines: Vec<Outline> = match &o.flat {
        Some(_) => Vec::new(),
        None => parts.iter().map(|p| Outline::follow(&p.local, rays, SAMPLES, o.walls).map_err(|e| PluginError::Unsupported(e.to_string()))).collect::<Result<_, _>>()?,
    };
    // Each cavity's parting height where it is gated (flat: each part's own), and each raised
    // or lowered so those meet at one level, which the runners lie on.
    let mut heights = Vec::with_capacity(n);
    for s in &slots {
        let p = &parts[s.part];
        heights.push(match &o.flat {
            Some((parting, face)) => casting::flat_height(*parting, face, f, &p.survey)?,
            None => {
                let (uc, vc) = s.mid;
                let angle = angle_of(s.way_to_part(gate_way));
                let eps = 0.005 * p.pb.size(0).max(p.pb.size(1));
                let (r, ..) = reach(&p.local, (uc, vc), angle, eps).ok_or_else(|| PluginError::Unsupported("seen from the middle of its box, the part has nothing on its gate side for the parting to meet: choose the widest section (a flat parting), or another gate side".into()))?;
                outlines[s.part].height_at(uc + (r + 1.0) * angle.cos(), vc + (r + 1.0) * angle.sin())
            }
        });
    }
    // Moldability is asked about each part once, with a flat plane: the mold's own, or the widest
    // section for one that follows the outline.
    let asked: Vec<(String, f64)> = prepared
        .iter()
        .enumerate()
        .map(|(p, x)| {
            let own = slots.iter().position(|s| s.part == p).filter(|_| o.flat.is_some()).map(|k| heights[k]);
            let h = own.unwrap_or_else(|| parts[p].survey.widest(casting::HEIGHTS));
            // Insert molding leaves the shrink allowance out.
            let shrink = if insert.is_some() { 0.0 } else { o.shrink };
            (x.part.clone(), check::on_part(h, parts[p].pb.min[2], parts[p].pb.max[2], shrink))
        })
        .collect();
    let own = match () {
        _ if insert.is_some() => Own::WithInsert,
        _ if o.flat.is_none() => Own::FollowsOutline,
        _ => Own::AsAsked,
    };
    // The parting each part really gets; its mesh here has the insert in it.
    let (lines, flat): (Vec<Outline>, Vec<f64>) = (outlines.clone(), (0..np).map(|p| slots.iter().position(|s| s.part == p).map_or(0.0, |k| heights[k])).collect());
    let grown = (f, if insert.is_some() { 0.0 } else { o.shrink });
    // The inserts, once they are cut, and where the parts are in them: which points of a part's cavity lie in one. (In the part's first
    // cavity: the others are split the same way.) With what the run has over after all else.
    type Made = ([String; 2], Vec<Slot>, Option<(Bounds, f64)>);
    let inserts: RefCell<Option<Made>> = RefCell::default();
    let cut = |p: usize, top: bool, points: &[[f64; 3]]| -> Option<Vec<bool>> {
        let made = inserts.borrow();
        let (names, slots, laid) = made.as_ref()?;
        let s = slots.iter().find(|s| s.part == p)?;
        if host::spent() + 1 + AFTER_ALL > HOST_CALLS {
            return None;
        }
        let points: Vec<[f64; 3]> = points
            .iter()
            .map(|x| {
                let (u, v) = s.to_mold(x[0], x[1]);
                let at = [u, v, x[2] + s.dw];
                let [u, v, w] = laid.as_ref().filter(|_| top).map_or(at, |(blk, pivot)| features::laid_out(at, blk, *pivot));
                f.world(u, v, w)
            })
            .collect();
        let reply = run("inspect.classify_points", json!({"body": names[!top as usize], "points": points})).ok()?;
        Some(reply["results"].as_array()?.iter().map(|x| x["class"] == "inside").collect())
    };
    let look = |p: usize, at: &[Option<[f64; 3]>], taken: &check::Taken| {
        let (local, pb) = (&parts[p].local, &parts[p].pb);
        let taken = |u: f64, v: f64, gap: look::Gap| taken(p, u, v, gap);
        // (With a parting that follows the outline, twice for a part.)
        let looks = np * if lines.is_empty() { 1 } else { 2 };
        let plane = |h: f64| check::look_flat(local, pb, h, grown, looks, at, &taken);
        match lines.get(p) {
            Some(line) => {
                let at: Vec<_> = at.iter().map(|&x| check::on_cavity(x, f, pb, grown.1)).collect();
                let close = look::Closeness::following(line.span(), host::meshed_within()).one_of(looks);
                let own = look::look(local, pb, line, close, &at, &taken, &|top, points| cut(p, top, points));
                Undercuts::seen(&own, || plane(parts[p].survey.widest(casting::HEIGHTS)))
            }
            None => {
                let own = plane(flat[p]);
                Undercuts::seen(&own, || own.clone())
            }
        }
    };
    let mut first = Check::new(o.check_first, Asked { parts: asked, solid_copy: None, frame: f, kind: Kind::Injection { slides: o.side_actions, lifters: o.lifters.is_some() }, own, draft: Some(o.draft) }, look);
    // Before the mold if the estimate leaves the calls for it, else at the end with what is left: it
    // takes none from the parting's rays or the side actions, so the mold is the same without it.
    let sliders = if slider_budget > 0 { slider_budget * per_slide + 3 } else { 0 };
    if base_calls + RESERVE + 3 * rays * np + 3 + sliders + first.calls() <= HOST_CALLS {
        first.run(0.12, 0)?;
    }
    let base_height = heights[0];
    for (s, h) in slots.iter_mut().zip(&heights) {
        s.dw = base_height - h;
    }

    // The cavities, moved to their places in the layout.
    step(0.15, "Placing the cavities")?;
    let mut cavities: Vec<String> = vec![String::new(); n];
    for (k, s) in slots.iter().enumerate() {
        let first = slots.iter().position(|t| t.part == s.part) == Some(k);
        if !first {
            cavities[k] = moved(&[&prepared[s.part].cavity], f, s, Some(&format!("Mold cavity {}", k + 1)))?.unwrap_or_default();
        }
    }
    for (k, s) in slots.iter().enumerate() {
        if slots.iter().position(|t| t.part == s.part) == Some(k) {
            moved(&[&prepared[s.part].cavity], f, s, None)?;
            cavities[k] = prepared[s.part].cavity.clone();
        }
    }
    let cavity_bounds: Vec<Bounds> = slots.iter().map(|s| s.bounds(&parts[s.part].pb)).collect();
    let mut all = cavity_bounds[0];
    for b in &cavity_bounds {
        all = union(&all, b);
    }

    // A surface following the outline that comes out flat (a part lying on its side, symmetric
    // about the parting) is split flat: exact, and no loft to go wrong.
    let flat_outline = o.flat.is_none() && outlines.iter().all(|line| {
        let (lo, hi) = line.span();
        hi - lo < 0.1
    });
    if flat_outline {
        notes.push("the parting surface following the outline is flat here, so the mold is split flat".into());
    }
    let surface = match &o.flat {
        Some(_) => Surface::Flat(base_height),
        None if flat_outline => Surface::Flat(base_height),
        None if n == 1 => Surface::Follow { outlines, slots: slots.clone(), pockets: Vec::new(), level: base_height },
        None => Surface::Follow { outlines, slots: slots.clone(), pockets: cavity_bounds.iter().map(|b| grown_across(b, POCKET)).collect(), level: base_height },
    };

    // The part's threads: what each needs to come out of the mold (it changes nothing).
    let thread_reply = threads_needs(f, &names, &listed_threads, &slots, &surface, &mut notes)?;

    // The feed's plan (its geometry is cut once the block is there).
    let feeding = match o.two_blocks {
        None => Feeding::Sprue(plan_feed(o, &parts, &slots, &lay, &cavity_bounds, base_height, &surface)?),
        Some(choice) => {
            let sizes = two_blocks::Sizes { choice, wall: o.wall, sprue: o.sprue, runner: (o.runner, o.runner_length), gate: [o.gate_width, o.gate_thickness, LAND] };
            let p = &parts[0];
            let l = two_blocks::plan(&p.local, &p.pb, base_height, o.gate_side, &sizes).map_err(|(field, e)| invalid(field, e))?;
            two_blocks::refuse_undercuts(&cavities[0], f, &p.local, &p.survey, base_height)?;
            Feeding::Blocks(l)
        }
    };
    // A direct sprue must come down on plastic, not on the insert's metal (#24).
    if let (Feeding::Sprue(plan), Some(i), Some(start)) = (&feeding, &insert, feeding_direct(&feeding)) {
        let at = f.world(plan.sprue.0, plan.sprue.1, start + OVERLAP - 0.3);
        let reply = run("inspect.classify_points", json!({"body": i.name, "points": [at]}))?;
        if reply["results"][0]["class"] == "inside" {
            return Err(invalid("gate", format!("the direct sprue would come down on `{}`'s metal: choose the edge gate, or move the insert so the plastic is where the sprue comes in", i.name)));
        }
    }
    let layout_bounds = match &feeding {
        Feeding::Sprue(plan) => union(&all, &plan.reach),
        Feeding::Blocks(_) => all,
    };

    // The block: the layout and the wall round it, or the press frame centred on the sprue.
    let blk = match (&feeding, o.press) {
        (Feeding::Blocks(l), _) => l.block(),
        (_, None) => layout_bounds.grown(o.wall),
        (Feeding::Sprue(plan), Some(pf)) => {
            let (su, sv) = plan.sprue;
            let b = Bounds {
                min: [su - pf.length / 2.0, sv - pf.width / 2.0, layout_bounds.min[2] - o.wall],
                max: [su + pf.length / 2.0, sv + pf.width / 2.0, layout_bounds.max[2] + o.wall],
            };
            let margin = 3.0;
            let need_l = 2.0 * (su - layout_bounds.min[0]).max(layout_bounds.max[0] - su) + 2.0 * margin;
            let need_w = 2.0 * (sv - layout_bounds.min[1]).max(layout_bounds.max[1] - sv) + 2.0 * margin;
            if need_l > pf.length || need_w > pf.width {
                return Err(invalid(
                    "frame_length",
                    format!("the part and its feed need a frame at least {} × {} mm (centred on the sprue)", plan::round(need_l.ceil()), plan::round(need_w.ceil())),
                ));
            }
            b
        }
    };
    // The wall actually left round the layout (a frame can leave less on some sides).
    let room = [layout_bounds.min[0] - blk.min[0], blk.max[0] - layout_bounds.max[0], layout_bounds.min[1] - blk.min[1], blk.max[1] - layout_bounds.max[1]]
        .into_iter()
        .fold(f64::INFINITY, f64::min)
        .min(o.wall);
    let inner = blk.grown(-room);

    step(0.2, "Cutting the cavities")?;
    let corners = (f.world(blk.min[0], blk.min[1], blk.min[2]), f.world(blk.max[0], blk.max[1], blk.max[2]));
    let (wmin, wmax) = ([0, 1, 2].map(|i| corners.0[i].min(corners.1[i])), [0, 1, 2].map(|i| corners.0[i].max(corners.1[i])));
    let mold = host::block(wmin, wmax, "Mold")?;
    host::cut(&mold, &cavities.iter().map(String::as_str).collect::<Vec<_>>())?;
    // The mold base's plates, first, so the holes through the inserts go on through them in the
    // same cuts.
    let plates = match o.base {
        None => None,
        Some(mut sizes) => {
            if !screws {
                sizes.screw = 0.0;
            }
            if sizes.stroke <= 0.0 {
                sizes.stroke = (all.size(2) + 5.0).ceil();
            }
            let plan = base::plan(&blk, base_height, &sizes).map_err(|e| invalid("base_margin", e))?;
            Some(plates_of(o, plan, sizes)?)
        }
    };

    step(0.3, "Cutting the feed")?;
    let fed = match &feeding {
        Feeding::Sprue(plan) => cut_feed(&mold, o, plan, &blk)?,
        Feeding::Blocks(l) => {
            two_blocks::cut(&mold, f, l)?;
            let (volume, area) = l.feed();
            let (su, sv) = l.sprue_at();
            let sprue = l.sprue_cut();
            if sprue > o.sprue {
                notes.push(format!("the sprue is {} mm wide, not {} mm: it must be wider than the runner", plan::round(sprue), plan::round(o.sprue)));
            }
            Fed {
                sprue: (su, sv),
                volume,
                area,
                reply: json!({
                    "gate": "edge", "sprue_at": f.world(su, sv, base_height).map(plan::round), "sprue_diameter": plan::round(sprue),
                    "runner_diameter": o.runner, "gate_mm": [o.gate_width, o.gate_thickness, LAND], "in_the_parting": true
                }),
            }
        }
    };
    // The press's seats, round the sprue on top (cut last: they would make the inserts' meshes
    // too fine to read). With a mold base they are in the top clamp plate.
    let seats: Vec<(f64, f64)> = match o.press {
        Some(pf) => [("locating ring", pf.ring), ("sprue bushing", pf.bushing)]
            .into_iter()
            .filter(|(_, (d, depth))| *d > 0.0 && *depth > 0.0)
            .map(|(what, (d, depth))| {
                let (r#where, room) = above_inserts(o, plates.as_ref()).unwrap_or(("insert above the part", blk.max[2] - layout_bounds.max[2]));
                if depth >= room {
                    return Err(invalid("wall", format!("the {what} seat is deeper than the {where}: make it more than {} mm", plan::round(depth))));
                }
                Ok((d, depth))
            })
            .collect::<Result<_, _>>()?,
        None => Vec::new(),
    };

    step(0.4, "Cutting the cooling channels and bolt holes")?;
    let mut cooling_lines: Vec<f64> = Vec::new();
    let mut conformal_reply = Value::Null;
    let mut conformal_ports: Vec<(f64, f64, f64)> = Vec::new();
    match (o.cooling, o.conformal) {
        (Some(d), Some(offset)) => {
            (cooling_lines, conformal_ports, conformal_reply) = conformal_cooling(&mold, o, d, offset, &blk, &parts[0], &slots[0], &cavity_bounds[0], fed.sprue, &surface, plates.as_ref(), &mut notes)?;
        }
        (Some(d), None) => cooling_lines = cooling(&mold, o, d, &all, &blk, &cavity_bounds, fed.sprue, plates.as_ref(), &mut notes)?,
        _ => {}
    }
    // Bolts at the corners and keys mid-side, in from the block's edges by half the wall left
    // round the layout, but never so near an edge that they break through it; any that would
    // then reach the cavities or the feed is left out.
    let inset = |d: f64| (room / 2.0).max(d / 2.0 + 2.5);
    let clear_of_layout = |(u, v): (f64, f64), d: f64| {
        let g = layout_bounds.grown(d / 2.0 + 1.0);
        !((g.min[0]..=g.max[0]).contains(&u) && (g.min[1]..=g.max[1]).contains(&v))
    };
    let mut bolt_holes = 0;
    let mut bolt_at: Vec<(f64, f64)> = Vec::new();
    if let Some(d) = o.bolts {
        let c = inset(d);
        for at in [(blk.min[0] + c, blk.min[1] + c), (blk.max[0] - c, blk.min[1] + c), (blk.max[0] - c, blk.max[1] - c), (blk.min[0] + c, blk.max[1] - c)] {
            if clear_of_layout(at, d) {
                match &plates {
                    // On through the support and top clamp plates.
                    Some(p) => {
                        let (w0, w1) = (p.plan.support.0 - 1.0, p.plan.stack.1 + 1.0);
                        run("solid.cylinder", json!({
                            "diameter": d, "height": w1 - w0, "base": f.world(at.0, at.1, w0), "axis": f.axis_name(),
                            "operation": "cut", "targets": [&mold, &p.tcp, &p.support]
                        }))?;
                    }
                    None => features::hole(&mold, f, at.0, at.1, blk.min[2] - 1.0, blk.max[2], d)?,
                }
                bolt_holes += 1;
                bolt_at.push(at);
            }
        }
        if bolt_holes < 4 {
            notes.push(format!("{bolt_holes} of 4 bolt holes: the others would reach the cavities; make the wall thicker"));
        }
    }

    step(0.5, "Cutting the ejector pin holes")?;
    // Where lifters will likely run inside the parts (from the probe, as the turns were chosen):
    // a pin there would go through one.
    let mut lifted: Vec<([f64; 2], [f64; 2])> = Vec::new();
    if let (Some(angle), true) = (o.lifters, slider_budget > 0) {
        let (bottom, stroke) = plates.as_ref().map_or((blk.min[2], 0.0), |p| (p.plan.retainer_bottom, p.sizes.stroke));
        for (k, s) in slots.iter().enumerate() {
            let (probe, _, locked) = &probes[s.part];
            let local = &parts[s.part].local;
            let tol = 1e-3 * probe.bounds.size(2).max(1.0);
            for t in layout::trapped(probe, locked, 4).iter().filter(|t| !t.top) {
                let free = ways_out(local, &parts[s.part].pb, &t.bounds, tol);
                if layout::outward(&lay, k, o.gate_side).into_iter().any(|w| free.contains(&s.way_to_part(w))) {
                    continue;
                }
                if let Some((way, travel)) = lifter_way(local, &t.bounds, tol) {
                    let grow = probe.bounds.size(1 - way.axis) / probe.n as f64 / 2.0;
                    lifted.push(lifter_path(&s.bounds(&t.bounds), s.way_to_mold(way), travel, stroke, angle, grow, bottom));
                }
            }
        }
    }
    let pin_at = ejector_holes(&mold, o, per_cavity_pins, &parts, &slots, &blk, &cooling_lines, fed.sprue, &lifted, plates.as_ref(), &mut notes)?;
    let pins = pin_at.len();

    step(0.6, "Splitting core from cavity")?;
    let split = match &surface {
        Surface::Flat(h) => {
            let reply = run("solid.split_body", json!({"body": mold, "plane": {"origin": f.world(anchor.0, anchor.1, *h), "normal": f.normal()}}))?;
            let other = host::created(&reply, "solid.split_body")?;
            let bx = host::boxes(&[&mold, &other])?;
            let (cavity, core) = if f.local(bx[0].0)[2] > f.local(bx[1].0)[2] { (mold, other) } else { (other, mold) };
            Split { cavity, core }
        }
        Surface::Follow { outlines, slots, pockets, level } => split_follow(&mold, f, outlines, slots, pockets, *level, &blk)?,
    };
    let (cavity, core) = (split.cavity.clone(), split.core.clone());
    // The holder's sizes: as given (or worked out round the inserts), or to fit the press (#43).
    let holder_sizes: Option<holder::Sizes> = match (o.holder, &o.press_check) {
        (Some(hs), Some(pr)) if o.holder_fits_press => {
            let level = match &surface {
                Surface::Flat(h) => *h,
                Surface::Follow { level, .. } => *level,
            };
            if matches!(pr.source, press::Source::Estimate(_)) {
                notes.push(format!("the holder is sized from an estimate of the {}'s largest mold: measure the press before cutting metal", pr.name));
            }
            Some(holder::fit_press(&blk, level, &hs, pr).map_err(|(field, e)| invalid(field, e))?)
        }
        (hs, _) => hs,
    };
    let (upper, lower) = if o.two_blocks.is_some() { ("Top block", "Bottom block") } else { ("Cavity insert", "Core insert") };
    let cavity = host::rename(&cavity, upper)?;
    let core = host::rename(&core, lower)?;
    host::ensure(&[&cavity, &core])?;

    // Where the side actions will likely run (from the probe, as the turns were chosen): a key
    // there would be cut in two, so the keys keep out of their way.
    let paths: Vec<([f64; 3], [f64; 3])> = if o.side_actions {
        let mut out = Vec::new();
        for (k, s) in slots.iter().enumerate() {
            let (probe, _, locked) = &probes[s.part];
            let tol = 1e-3 * probe.bounds.size(2).max(1.0);
            for t in layout::trapped(probe, locked, 4) {
                let free = ways_out(&parts[s.part].local, &parts[s.part].pb, &t.bounds, tol);
                let mb = s.bounds(&t.bounds);
                let travel = |w: &Way| if w.sign > 0.0 { blk.max[w.axis] - mb.max[w.axis] } else { mb.min[w.axis] - blk.min[w.axis] };
                let Some(way) = layout::outward(&lay, k, o.gate_side).into_iter().filter(|w| free.contains(&s.way_to_part(*w))).min_by(|x, y| travel(x).total_cmp(&travel(y))) else {
                    continue;
                };
                let (a, c) = (way.axis, 1 - way.axis);
                let half = ((mb.max[c] - mb.min[c]) / 2.0).max(6.0) + 1.0;
                let mut min = [mb.min[0], mb.min[1], mb.min[2]];
                let mut max = [mb.max[0], mb.max[1], mb.max[2]];
                min[c] = mb.mid(c) - half;
                max[c] = mb.mid(c) + half;
                if way.sign > 0.0 { max[a] = blk.max[a] } else { min[a] = blk.min[a] }
                out.push((min, max));
            }
        }
        out
    } else {
        Vec::new()
    };
    let key_at: Vec<(f64, f64)> = match o.keys {
        Some((d, c)) => {
            let e = inset(d + 2.0 * c);
            let r = d / 2.0 + c + 1.0;
            // On three sides, leaving the gate's side free (several cavities: -u); each at its
            // side's middle, or as near it as keeps out of the side actions' way.
            let free = if n == 1 { o.gate_side } else { Way { axis: 0, sign: -1.0 } };
            let along = |lo: f64, hi: f64, t: f64| lo + (hi - lo) * t;
            let sides: [(Way, Box<dyn Fn(f64) -> (f64, f64)>); 4] = [
                (Way { axis: 0, sign: 1.0 }, Box::new(|t| (blk.max[0] - e, along(inner.min[1], inner.max[1], t)))),
                (Way { axis: 0, sign: -1.0 }, Box::new(|t| (blk.min[0] + e, along(inner.min[1], inner.max[1], t)))),
                (Way { axis: 1, sign: -1.0 }, Box::new(|t| (along(inner.min[0], inner.max[0], t), blk.min[1] + e))),
                (Way { axis: 1, sign: 1.0 }, Box::new(|t| (along(inner.min[0], inner.max[0], t), blk.max[1] - e))),
            ];
            let mut at = Vec::new();
            for (w, place) in sides.iter() {
                if *w == free {
                    continue;
                }
                let spot = [0.5, 0.3, 0.7, 0.15, 0.85]
                    .into_iter()
                    .map(|t| place(t))
                    .find(|&k| clear_of_layout(k, d + 2.0 * c) && !paths.iter().any(|(min, max)| layout::hits(*min, *max, &[k], r)));
                match spot {
                    Some(k) => at.push(k),
                    None if paths.iter().any(|(min, max)| layout::hits(*min, *max, &[place(0.5)], r)) => notes.push("an alignment key is left out: a side action takes its side".into()),
                    None => {}
                }
            }
            at
        }
        None => Vec::new(),
    };
    if let Some((d, clearance)) = o.keys {
        step(0.8, "Adding the alignment keys")?;
        features::keys(&cavity, &core, f, &key_at, |u, v| surface.at(u, v), d, clearance)?;
    }

    // What locks: worked out from the parting surface the inserts were cut by (each cavity's
    // part, where it sits) rather than read off the inserts' meshes, which SolidCraft can make
    // too fine to send for some shapes and tolerances. In each column, part material above the
    // cavity insert (above the surface, with a gap under it) or below the core insert.
    step(0.85, "Checking the inserts pull off")?;
    let read = || -> Vec<(usize, plan::Undercut, f64, f64)> {
        slots
            .iter()
            .enumerate()
            .flat_map(|(k, s)| {
                let survey = &parts[s.part].survey;
                let h = |u: f64, v: f64| {
                    let (mu, mv) = s.to_mold(u, v);
                    surface.at(mu, mv) - s.dw
                };
                survey
                    .undercuts(h)
                    .into_iter()
                    .map(|x| {
                        let (u, v) = survey.grid.column(x.column);
                        let (w0, w1) = Survey::gap(&survey.runs[x.column], h(u, v), x.top);
                        (k, x, w0, w1)
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    // Each lock, confirmed on the inserts as cut: a point just under the part material that
    // locks (top) or just over it (bottom) must be in that insert. Where the loft, curving
    // between its rays, passed the other side of it, there is no lock.
    // (Unless the part shuts the mold in from both sides, whichever insert that is in.) Those kept, and
    // for each whether it is not known to be in the insert the surface says.
    type Locked = (usize, plan::Undercut, f64, f64);
    let shut_in = |x: &Locked| {
        let runs = &parts[slots[x.0].part].survey.runs[x.1.column];
        let mid = (x.2 + x.3) / 2.0;
        runs.iter().any(|r| r.1 <= mid) && runs.iter().any(|r| r.0 >= mid)
    };
    let confirm = |locked: Vec<Locked>| -> Result<(Vec<Locked>, Vec<bool>), PluginError> {
        // A few columns of each locked region (one call per insert takes 256 points at most); a
        // region stays if any is really locked.
        let mut keep = vec![false; locked.len()];
        let mut unsure = vec![false; locked.len()];
        for (top, insert) in [(true, &cavity), (false, &core)] {
            let mut regions: Vec<Vec<usize>> = Vec::new();
            for (k, s) in slots.iter().enumerate() {
                let mine: Vec<usize> = (0..locked.len()).filter(|&i| locked[i].0 == k && locked[i].1.top == top).collect();
                let entries: Vec<(plan::Undercut, f64, f64)> = mine.iter().map(|&i| (locked[i].1, locked[i].2, locked[i].3)).collect();
                for t in layout::trapped(&parts[s.part].survey.grid, &entries, usize::MAX) {
                    regions.push(t.members.iter().map(|&j| mine[j]).collect());
                }
            }
            if regions.is_empty() {
                continue;
            }
            let per = (256 / regions.len()).clamp(1, 8);
            let regions: Vec<Vec<usize>> = regions.into_iter().take(256).collect();
            let mut asked: Vec<(usize, [f64; 3])> = Vec::new();
            for (g, members) in regions.iter().enumerate() {
                let step = (members.len() / per).max(1);
                for &i in members.iter().step_by(step).take(per) {
                    let (k, x, w0, w1) = &locked[i];
                    let s = &slots[*k];
                    let (u, v) = parts[s.part].survey.grid.column(x.column);
                    let (mu, mv) = s.to_mold(u, v);
                    let e = ((w1 - w0) / 4.0).min(0.3);
                    let w = if top { w1 - e } else { w0 + e };
                    asked.push((g, f.world(mu, mv, w + s.dw)));
                }
            }
            let points: Vec<[f64; 3]> = asked.iter().map(|a| a.1).collect();
            let reply = run("inspect.classify_points", json!({"body": insert, "points": points}))?;
            let mut real = vec![false; regions.len()];
            if let Some(r) = reply["results"].as_array() {
                for (j, (g, _)) in asked.iter().enumerate() {
                    if r.get(j).is_some_and(|x| x["class"] == "inside") {
                        real[*g] = true;
                    }
                }
            }
            for (g, members) in regions.iter().enumerate() {
                for &i in members {
                    // (With the part both over and under it, mold is locked in either insert.)
                    keep[i] = real[g] || shut_in(&locked[i]);
                    unsure[i] = !real[g];
                }
            }
        }
        let kept: Vec<(Locked, bool)> = locked.into_iter().zip(unsure).zip(keep).filter(|(_, k)| *k).map(|(x, _)| x).collect();
        Ok(kept.into_iter().unzip())
    };
    let (mut locked, unsure) = confirm(read())?;
    // As it is told: what is not in the insert the surface says is in the other.
    let told = |locked: Vec<Locked>| -> Vec<Locked> {
        locked.into_iter().zip(&unsure).map(|((k, x, w0, w1), &other)| (k, plan::Undercut { top: x.top != other, ..x }, w0, w1)).collect()
    };
    let mut channels: Vec<(f64, f64)> = cooling_lines.iter().map(|&v| (v, 0.0)).collect();
    let mut sliders: Vec<Value> = Vec::new();
    // What the slides take, and the locked columns that lifters free, for the check.
    let (mut slid, mut lifted): (Vec<Box3>, Vec<Locked>) = Default::default();
    if slider_budget > 0 && !locked.is_empty() {
        step(0.9, "Making the side actions")?;
        let keys = (key_at.as_slice(), o.keys.map(|(d, c)| d / 2.0 + c + 1.0).unwrap_or(0.0));
        // Where the core's cooling channels run (v, w), which a lifter's rod must miss.
        channels = cooling_lines.iter().map(|&v| (v, all.min[2] - o.cooling.unwrap_or(0.0).max(8.0))).collect();
        let ctx = Moving {
            blk: &blk,
            lay: &lay,
            budget: slider_budget,
            after: AFTER_SLIDES + if o.base.is_some() { 30 + if screws { screw_calls } else { 0 } } else { 0 },
            keys,
            bolts: (&bolt_at, o.bolts.unwrap_or(0.0) / 2.0 + 1.0),
            above: (&cooling_lines, all.max[2] + o.cooling.unwrap_or(0.0).max(8.0)),
            plates: plates.as_ref(),
            surface: &surface,
            unsure: &unsure,
            cavity: &cavity,
            core: &core,
        };
        let (freed, taken);
        (sliders, freed, taken) = side_actions(o, &parts, &slots, &locked, &ctx, &mut channels, &mut notes)?;
        let slides: Vec<&str> = sliders.iter().filter(|x| x["kind"] == "slide").filter_map(|x| x["body"].as_str()).collect();
        if !slides.is_empty() {
            run("appearance.assign", json!({"bodies": slides, "color": SLIDER_COLOUR}))?;
        }
        // An opening over or under one of those in the same wall, that no slide takes, stays locked.
        let (missed, at) = if sliders.is_empty() { Default::default() } else { also_locked(&parts, &slots, &surface, &locked, &taken) };
        for x in at {
            let near = f.world(x[0], x[1], x[2]).map(plan::round);
            notes.push(format!("no side action frees the undercut near {near:?}: it is right over or under another opening, and only one of the two gets a side action: move one of them to another wall, or free it by hand"));
        }
        // A slide's head is placed from the survey's columns, which can stop a little short of a
        // hole's far end: a thin piece of the insert left there, loose (#59). It goes with the
        // side action it touches; one touching none is refused.
        let moving: Vec<&str> = sliders.iter().filter_map(|x| x["body"].as_str()).collect();
        loose_into(&[&cavity, &core], &moving)?;
        // (Grown by what is cut loose beside a slide and joined to it.)
        slid = taken.iter().map(|(min, max)| (min.map(|x| x - 0.3), max.map(|x| x + 0.3))).collect();
        lifted = freed.iter().map(|&i| locked[i]).collect();
        // What the slides and lifters free, off the list.
        locked = told(locked).into_iter().enumerate().filter(|(i, _)| !freed.contains(i)).map(|(_, x)| x).collect();
        locked.extend(missed);
    } else {
        locked = told(locked);
    }
    if !locked.is_empty() {
        notes.extend(short_of_steps);
    }

    host::colour(&cavity, CAVITY_COLOUR)?;
    host::colour(&core, CORE_COLOUR)?;
    if o.hide_part {
        let mut hidden: Vec<&str> = names.iter().map(String::as_str).collect();
        hidden.extend(insert.as_ref().map(|i| i.name.as_str()));
        host::hide(&hidden)?;
    }
    if o.show_draft {
        features::show_draft(f, o.draft)?;
    }
    let pivot = match &surface {
        Surface::Flat(h) => *h,
        Surface::Follow { outlines, .. } => {
            let (lo, hi) = outlines[0].span();
            (lo + hi) / 2.0
        }
    };
    if o.lay_out {
        features::lay_out(&cavity, f, &blk, pivot)?;
    }
    // The changeable core, cut from the finished core before the holder (whose screws keep clear
    // of it).
    let mut keep_out = layout_bounds;
    let mut core_screws: Vec<(f64, f64)> = Vec::new();
    let core_reply = match &o.core_block {
        None => Value::Null,
        Some((cs, region, variants)) => {
            if !sliders.is_empty() {
                return Err(invalid("core_block", "a changeable core is not made with side actions yet: turn off Side actions, or the changeable core"));
            }
            step(0.92, "Making the core block")?;
            let level = match &surface {
                Surface::Flat(h) => *h,
                Surface::Follow { .. } => return Err(invalid("parting", "a changeable core needs a flat parting: choose the widest section or a height")),
            };
            if !slots[0].is_home() {
                return Err(PluginError::Trap("the cavity was moved, which a changeable core does not follow".into()));
            }
            let (rmin, rmax) = host::solid_box(region).map(|(a, b, _)| (a, b))?;
            let region_box = {
                let (a, b) = (f.local(rmin), f.local(rmax));
                Bounds { min: [0, 1, 2].map(|i| a[i].min(b[i])), max: [0, 1, 2].map(|i| a[i].max(b[i])) }
            };
            if !core_block::overlaps(&region_box, &parts[0].pb) {
                return Err(invalid("core_region", "the core region's box doesn't reach the part: put it round the detail to change"));
            }
            let low = core_block::lowest_in(&parts[0].local, &region_box).ok_or_else(|| invalid("core_region", "no part inside the core region's box: put it round the detail to change"))?;
            let cp = core_block::plan(&region_box, &blk, level, low, cs).map_err(|(field, e)| invalid(field, e))?;
            // What else goes through the core there.
            let near = |(u, v): (f64, f64), r: f64| {
                let g = cp.counterbore.grown(r + 1.5);
                u > g.min[0] && u < g.max[0] && v > g.min[1] && v < g.max[1]
            };
            if let Some(d) = o.cooling
                && cooling_lines.iter().any(|&v| v + d / 2.0 + 1.5 > cp.counterbore.min[1] && v - d / 2.0 - 1.5 < cp.counterbore.max[1])
            {
                return Err(invalid("core_region", "a cooling line runs under the core region and would leak at the core block: move the region, or turn off Cooling"));
            }
            if bolt_at.iter().any(|&at| near(at, o.bolts.unwrap_or(0.0) / 2.0)) {
                return Err(invalid("core_region", "a bolt hole is in the core block's way: make the region smaller, or the wall thicker"));
            }
            if key_at.iter().any(|&at| near(at, o.keys.map_or(0.0, |(d, c)| d / 2.0 + c))) {
                return Err(invalid("core_region", "an alignment key is in the core block's way: make the region smaller, or turn off Keys"));
            }
            if !variants.is_empty() && matches!(&feeding, Feeding::Sprue(plan) if core_block::overlaps(&cp.pocket, &plan.reach)) {
                return Err(invalid("core_variants", "the runner or gate runs into the core region, which the variants' blocks would not have: move the region off the gate side"));
            }
            let (cmin, cmax) = (prepared[0].min, prepared[0].max);
            let ctx = core_block::Ctx {
                f,
                plan: &cp,
                level,
                core: &core,
                part: &names[0],
                centre: [0, 1, 2].map(|i| (cmin[i] + cmax[i]) / 2.0),
                factor: 1.0 + o.shrink / 100.0,
                pins: &pin_at,
                pin_d: o.ejector_diameter,
                screw: cs.screw,
                beside: holder_sizes.and_then(|hs| holder::plan(&blk, level, &hs).ok()).map_or(blk.max[0], |h| h.a.max[0]),
            };
            let (_, _, reply) = core_block::make(&ctx, variants, &mut notes)?;
            keep_out = union(&keep_out, &cp.counterbore);
            core_screws = cp.screws.clone();
            reply
        }
    };
    let holder_reply = match holder_sizes {
        None => Value::Null,
        Some(hs) => {
            if !sliders.is_empty() {
                return Err(invalid("holder", "the holder's plates are not cut for side actions yet: turn off Side actions, or the holder"));
            }
            step(0.93, "Making the holder")?;
            let level = match &surface {
                Surface::Flat(h) => *h,
                Surface::Follow { level, .. } => *level,
            };
            let cooling: Vec<(f64, f64, f64)> = match o.cooling {
                Some(_) if o.conformal.is_some() => conformal_ports.clone(),
                Some(d) if !cooling_lines.is_empty() => {
                    let gap = d.max(8.0);
                    cooling_lines.iter().flat_map(|&v| [(v, all.max[2] + gap, d), (v, all.min[2] - gap, d)]).collect()
                }
                _ => Vec::new(),
            };
            let through = holder::Through {
                sprue: fed.sprue,
                sprue_d: o.sprue + 1.0,
                seats: &seats,
                bolts: &bolt_at,
                bolt_d: o.bolts.unwrap_or(0.0),
                pins: &pin_at,
                pin_d: o.ejector_diameter,
                cooling: &cooling,
                keep_out,
                parting: &|u, v| surface.at(u, v),
                wall: o.wall,
            };
            let (_, b_plate, reply) = holder::make(f, &blk, level, &hs, &through, &cavity, &core, &mut notes)?;
            // The core block's screws, on through the B plate from its back.
            if let Some((cs, ..)) = o.core_block.as_ref().filter(|(cs, ..)| cs.screw > 0.0) {
                let h = holder::plan(&blk, level, &hs).map_err(|(field, e)| invalid(field, e))?;
                let (head, deep) = holder::counterbore(cs.screw);
                for &(u, v) in &core_screws {
                    for (d, w0, w1) in [(cs.screw, h.b.min[2] - 1.0, h.b.max[2] + 1.0), (head, h.b.min[2] - 1.0, h.b.min[2] + deep)] {
                        run("solid.cylinder", json!({"diameter": d, "height": w1 - w0, "base": f.world(u, v, w0), "axis": f.axis_name(), "operation": "cut", "targets": [b_plate]}))?;
                    }
                }
            }
            reply
        }
    };
    for &(d, depth) in seats.iter().filter(|_| o.holder.is_none()) {
        let (top, target) = match &plates {
            Some(p) => (p.plan.stack.1, p.tcp.clone()),
            None => (blk.max[2], cavity.clone()),
        };
        run("solid.cylinder", json!({
            "diameter": d, "height": depth + 1.0, "base": f.world(fed.sprue.0, fed.sprue.1, top - depth), "axis": f.axis_name(),
            "operation": "cut", "targets": [target]
        }))?;
    }
    let base_reply = match &plates {
        None => Value::Null,
        Some(p) => {
            step(0.95, "Finishing the mold base")?;
            let rods: Vec<([f64; 3], [f64; 3])> = sliders
                .iter()
                .filter_map(|x| Some((host::triple(&x["rod"]["from"])?, host::triple(&x["rod"]["axis"])?)))
                .map(|(p, a)| (f.local(p), f.local(a)))
                .collect();
            let lifted = sliders.iter().filter_map(|x| x["ejector_stroke_mm"].as_f64()).fold(0.0f64, f64::max);
            if lifted > p.sizes.stroke {
                notes.push(format!("the lifters need an ejector stroke of at least {} mm, more than the base's {} mm: set Ejector stroke", plan::round(lifted.ceil()), p.sizes.stroke));
            }
            let pockets: Vec<([f64; 3], [f64; 3])> = sliders
                .iter()
                .filter_map(|x| Some((host::triple(&x["base_pocket"][0])?, host::triple(&x["base_pocket"][1])?)))
                .map(|(a, b)| {
                    let (a, b) = (f.local(a), f.local(b));
                    ([0, 1, 2].map(|i| a[i].min(b[i])), [0, 1, 2].map(|i| a[i].max(b[i])))
                })
                .collect();
            let cooled = (&cooling_lines[..], o.cooling.unwrap_or(0.0));
            finish_base(o, p, fed.sprue, &rods, &bolt_at, cooled, &pockets, &mut notes)?
        }
    };
    first.last(0.98, AFTER_ALL)?;
    step(1.0, "Done")?;
    let mut made: Vec<&str> = vec![cavity.as_str(), core.as_str()];
    if let Some(p) = &plates {
        made.extend(p.names.iter().map(String::as_str));
    }
    for x in &sliders {
        if let Some(body) = x["body"].as_str() {
            made.push(body);
        }
    }
    host::reveal(&made)?;

    // The shot: the parts and the feed, and the area they press the mold open over.
    let areas: Vec<f64> = parts
        .iter()
        .map(|p| {
            let (covered, fine) = Survey::covered(&p.local, p.pb, 80);
            layout::projected_area(covered, &fine)
        })
        .collect();
    let shot = Shot::new(slots.iter().map(|s| prepared[s.part].volume).sum(), fed.volume, slots.iter().map(|s| areas[s.part]).sum::<f64>() + fed.area, o.pressure);
    let kn = shot.clamp / 1000.0;
    let cm3 = shot.total_mm3() / 1000.0;
    if o.press_check.is_none() && o.press_shot > 0.0 && cm3 > o.press_shot {
        notes.push(format!("a shot is {} cm³, more than the press's {} cm³", plan::round(cm3), o.press_shot));
    }
    if o.press_check.is_none() && o.press_clamp > 0.0 && kn > o.press_clamp {
        let fewer = if o.two_blocks.is_some() { "" } else { "fewer cavities, or " };
        notes.push(format!("the mold needs {} kN to stay shut, more than the press's {} kN: {fewer}a lower injection pressure", plan::round(kn), o.press_clamp));
    }
    // The press chosen (#12): the mold's outside (the mold base's plates, the holder, or the block)
    // against it, and the opening the part and the angle pins need.
    if o.two_blocks.is_some() && o.press_check.is_none() {
        notes.push("no press chosen, so the blocks' size is not checked: pick your press".into());
    }
    let mut refused = None;
    let press_reply = o.press_check.as_ref().map_or(Value::Null, |pr| {
        let mut out = plates.as_ref().map_or(blk, |p| p.plan.plates.iter().fold(blk, |a, x| union(&a, &x.bounds)));
        if let (Some(hs), Surface::Flat(level) | Surface::Follow { level, .. }) = (holder_sizes, &surface)
            && let Ok(h) = holder::plan(&blk, *level, &hs)
        {
            out = union(&union(&out, &h.a), &h.b);
        }
        let pins_opening = sliders.iter().filter_map(|x| x["angle_pin"]["opening_mm"].as_f64()).fold(0.0, f64::max);
        // With a holder or a mold base the shot also fills the sprue on through the plate above the
        // inserts (the shot's total above leaves it out: only the press check counts it).
        let past_inserts = above_inserts(o, plates.as_ref()).map_or(0.0, |(_, thick)| layout::sprue_below_seats_mm3(thick, o.sprue + 1.0, &seats) / 1000.0);
        let (size, in_parting, bottom) = match &feeding {
            Feeding::Sprue(_) => ([out.size(0), out.size(1), out.size(2)], false, 0.0),
            Feeding::Blocks(l) => (l.size(), true, l.bottom()),
        };
        let mold = press::Mold { size, in_parting, bottom, part_height: all.size(2), pins_opening, shot_cm3: cm3 + past_inserts, clamp_kn: kn };
        let (reply, more) = press::check(pr, &mold);
        if in_parting {
            // An estimate only gives a hint; the press's real sizes decide before metal is cut.
            if press::too_big(&reply) && !matches!(pr.source, press::Source::Estimate(_)) {
                refused = Some(more.join("; "));
            }
            notes.extend(pr.closing(&mold));
            notes.extend(pr.packing(&mold));
        }
        notes.extend(more);
        reply
    });
    if let Some(why) = refused {
        return Err(invalid("press", format!("the two blocks do not fit, so nothing was made. {why}")));
    }

    // Undercuts left, part by part (each read on its own part, where it is).
    let mut undercut_reply: Vec<Value> = Vec::new();
    for (p, name) in names.iter().enumerate() {
        // Slivers (see layout::SLIVER_MM3) left out.
        let mine: Vec<(plan::Undercut, f64, f64)> = locked.iter().filter(|x| slots[x.0].part == p).map(|x| (x.1, x.2, x.3)).collect();
        let keep: Vec<usize> = layout::trapped(&parts[p].survey.grid, &mine, usize::MAX).into_iter().flat_map(|t| t.members).collect();
        let here: Vec<plan::Undercut> = keep.into_iter().map(|i| mine[i].0).collect();
        let (reply, note) = features::undercut_report(&parts[p].survey.grid, f, &here);
        undercut_reply.extend(reply.into_iter().map(|mut x| {
            if family {
                x["part"] = json!(name);
            }
            x
        }));
        notes.extend(note.map(|n| {
            let n = n
                .replace("a rigid casting would lock in the mold there", "the part would lock in the mold there")
                .replace("Cast in a flexible material, try", "Turn on side actions and lifters, use fewer cavities, try");
            if family { n.replacen("the part has", &format!("`{name}` has"), 1) } else { n }
        }));
    }
    let draft_mesh = if family { Mesh::merged(&prepared.iter().map(|p| p.mesh.clone()).collect::<Vec<_>>()) } else { prepared[0].mesh.clone() };
    let (draft_reply, draft_note) = features::draft_report(&draft_mesh, f, o.draft);
    notes.extend(draft_note);
    let r = plan::round;
    let (uc, vc) = anchor;
    let parting_reply = match &surface {
        Surface::Flat(h) => json!({"kind": "flat", "origin": f.world(r(uc), r(vc), r(*h)).map(r), "normal": f.normal()}),
        Surface::Follow { outlines, slots, .. } => {
            let (lo, hi) = slots.iter().map(|s| {
                let (a, b) = outlines[s.part].span();
                (a + s.dw, b + s.dw)
            }).fold((f64::INFINITY, f64::NEG_INFINITY), |acc, x| (acc.0.min(x.0), acc.1.max(x.1)));
            json!({"kind": "follows the outline", "from": r(lo), "to": r(hi), "along": f.axis_name(), "rays": outlines[0].sections.len()})
        }
    };
    let mut reply = json!({
        "summary": format!(
            "Made {cavity} and {core} for {}, {n} cavit{}, a {} x {} x {} mm block, opening along {}.{}",
            names.join(", "), if n == 1 { "y" } else { "ies" }, r(wmax[0] - wmin[0]), r(wmax[1] - wmin[1]), r(wmax[2] - wmin[2]), f.axis_name(),
            if let Feeding::Blocks(l) = &feeding { l.summary() } else { String::new() }
        ),
        "two_blocks": if let Feeding::Blocks(l) = &feeding { l.sheet(f) } else { Value::Null },
        "part": if family { Value::Null } else { json!(names[0]) },
        "parts": if family { json!(names) } else { Value::Null },
        "turns_deg": if slots.iter().any(|s| s.turn != 0) { json!(slots.iter().map(|s| 90 * s.turn as u32).collect::<Vec<_>>()) } else { Value::Null },
        "inserts": {"cavity": cavity, "core": core},
        "insert": insert.as_ref().map_or(Value::Null, |i| i.report.clone()),
        "host_calls": host::calls(),
        "opens_along": f.axis_name(),
        "parting": parting_reply,
        "cavities": n,
        "layout": {"columns": lay.cols, "rows": lay.rows},
        "block_mm": [r(wmax[0] - wmin[0]), r(wmax[1] - wmin[1]), r(wmax[2] - wmin[2])],
        "press_frame": o.press.is_some(),
        // With an insert no shrink is applied (insert.rs says why).
        "shrink_percent": if o.insert.is_some() { 0.0 } else { o.shrink },
        "feed": fed.reply,
        "ejector_pins": pins,
        "cooling_channels": if conformal_reply.is_null() { cooling_lines.len() + channels.len() } else { 2 },
        "conformal_cooling": conformal_reply,
        "side_actions": sliders,
        "mold_base": base_reply,
        "press": press_reply,
        "holder": holder_reply,
        "core_block": core_reply,
        "keys": key_at.len(),
        "bolt_holes": bolt_holes,
        "shot": {
            "parts_cm3": r(shot.parts_mm3 / 1000.0), "feed_cm3": r(shot.feed_mm3 / 1000.0), "total_cm3": r(cm3),
            "weight_g": r(cm3 * o.density), "projected_area_cm2": r(shot.projected_mm2 / 100.0),
            "cavity_pressure_mpa": o.pressure, "clamp_kn": r(kn), "clamp_tonnes": r(kn / 9.80665)
        },
        "draft": draft_reply,
        "undercuts": undercut_reply,
        "threads": thread_reply,
        "notes": notes,
    });
    // (Laid out for printing, the cavity insert is no longer where it was cut.)
    inserts.replace(Some(([cavity.clone(), core.clone()], slots.clone(), o.lay_out.then_some((blk, pivot)))));
    // Those that no slide takes: a lifter does.
    lifted.retain(|&(k, x, w0, w1)| {
        let s = &slots[k];
        let (u, v) = parts[s.part].survey.grid.column(x.column);
        !layout::covered(&slid, s.to_mold(u, v), w0 + s.dw, w1 + s.dw)
    });
    // (Not the block: on a press, that is the plate the user has, however small the part.)
    let needed = layout_bounds.grown(o.wall);
    mesh_part::tell(&meshes, &mut reply, casting::around(&prepared, (needed.min, needed.max), o.wall));
    first.tell(&mut reply, &|p, u, v, (w0, w1)| {
        slots.iter().enumerate().filter(|(_, s)| s.part == p).all(|(k, s)| {
            let grid = &parts[p].survey.grid;
            let beside = |x: &Locked| {
                let (uc, vc) = grid.column(x.1.column);
                x.0 == k && (u - uc).abs() <= grid.bounds.size(0) / grid.n as f64 && (v - vc).abs() <= grid.bounds.size(1) / grid.n as f64 && x.2 < w1 && w0 < x.3
            };
            layout::covered(&slid, s.to_mold(u, v), w0 + s.dw, w1 + s.dw) || lifted.iter().any(beside)
        })
    });
    reply["host_calls"] = json!(host::calls());
    Ok(reply)
}

/// The plate above the inserts that the sprue runs on through, and how thick it is: the mold
/// base's top clamp plate, or the holder's back (a holder and a mold base are never both on).
/// The press's seats are cut in it. None: the sprue starts at the cavity insert's top.
fn above_inserts(o: &Options, plates: Option<&Plates>) -> Option<(&'static str, f64)> {
    match (plates, o.holder) {
        // the typed thickness, not the built plate's box: a difference of heights turns 15.1 into 15.100000000000001
        (Some(p), _) => Some(("top clamp plate", p.sizes.clamp)),
        (None, Some(h)) => Some(("holder behind the insert", h.back)),
        (None, None) => None,
    }
}

/// The mold base's plates, as built.
struct Plates {
    plan: base::Plan,
    sizes: base::Sizes,
    names: Vec<String>,
    tcp: String,
    a: String,
    b: String,
    support: String,
    retainer: String,
    bcp: String,
}

/// Builds the mold base's plates (see [`crate::base`]).
fn plates_of(o: &Options, plan: base::Plan, sizes: base::Sizes) -> Result<Plates, PluginError> {
    let f = o.frame;
    let mut names = Vec::new();
    for p in &plan.plates {
        let (a, b) = world_box(f, &p.bounds);
        names.push(host::block(a, b, p.name)?);
    }
    let name = |n: &str| names[plan.plates.iter().position(|p| p.name == n).unwrap_or(0)].clone();
    Ok(Plates {
        tcp: name("Top clamp plate"),
        a: name("A plate"),
        b: name("B plate"),
        support: name("Support plate"),
        retainer: name("Ejector retainer plate"),
        bcp: name("Bottom clamp plate"),
        names,
        plan,
        sizes,
    })
}

fn world_box(f: Frame, b: &Bounds) -> ([f64; 3], [f64; 3]) {
    let (p, q) = (f.world(b.min[0], b.min[1], b.min[2]), f.world(b.max[0], b.max[1], b.max[2]));
    ([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])))
}

/// Finishes the mold base: pockets the A and B plates for the inserts, the sprue through the top
/// clamp plate, the knock-out hole in the bottom clamp plate, guide pins through the A and B
/// plates, return pins up from the retainer plate, and lifter rods on through the support plate
/// (the ejector pins, cooling channels and bolt holes were cut through it with the inserts'). Its
/// reply.
#[allow(clippy::too_many_arguments)]
fn finish_base(
    o: &Options,
    p: &Plates,
    sprue: (f64, f64),
    rods: &[([f64; 3], [f64; 3])],
    bolts: &[(f64, f64)],
    cooling: (&[f64], f64),
    pockets: &[([f64; 3], [f64; 3])],
    notes: &mut Vec<String>,
) -> Result<Value, PluginError> {
    let f = o.frame;
    let (plan, s) = (&p.plan, &p.sizes);
    // The inserts' pocket, through both frames.
    let pk = &plan.pocket;
    let (a, b) = world_box(f, &Bounds { min: [pk.min[0], pk.min[1], pk.min[2] - 1.0], max: [pk.max[0], pk.max[1], pk.max[2] + 1.0] });
    let pocket = host::block(a, b, "Insert pocket")?;
    run("solid.combine", json!({"target": p.a, "tools": [pocket], "operation": "cut", "keep_tools": true}))?;
    host::cut(&p.b, &[&pocket])?;
    let hole = |d: f64, u: f64, v: f64, w0: f64, w1: f64, targets: &[&str]| {
        run("solid.cylinder", json!({"diameter": d, "height": w1 - w0, "base": f.world(u, v, w0), "axis": f.axis_name(), "operation": "cut", "targets": targets}))
    };
    let (bot, top) = (plan.support.1, plan.pocket.max[2]);
    hole(o.sprue + 1.0, sprue.0, sprue.1, top - 1.0, plan.stack.1 + 1.0, &[&p.tcp])?;
    hole(s.knockout, sprue.0, sprue.1, plan.stack.0 - 1.0, plan.plate("Bottom clamp plate").bounds.max[2] + 1.0, &[&p.bcp])?;
    for &(u, v) in &plan.guides {
        hole(s.guide, u, v, bot - 1.0, top + 1.0, &[&p.a, &p.b])?;
    }
    for &(u, v) in &plan.returns {
        hole(s.return_pin, u, v, plan.retainer_bottom - 1.0, plan.level + 1.0, &[&p.retainer, &p.support, &p.b])?;
    }
    for &(pt, axis) in rods {
        // On along the rod's own line (it slides along it) through the support plate.
        if axis[2] <= 0.0 {
            continue;
        }
        let w0 = plan.support.0 - 1.0;
        let t = (w0 - pt[2]) / axis[2];
        let start = [pt[0] + axis[0] * t, pt[1] + axis[1] * t, w0];
        run("solid.cylinder", json!({
            "diameter": 5.0, "height": (plan.support.1 + 1.0 - w0) / axis[2], "base": f.world(start[0], start[1], start[2]),
            "axis": f.world(axis[0], axis[1], axis[2]), "operation": "cut", "targets": [&p.support]
        }))?;
    }
    // Screws: socket head cap screws in counterbores, their clearance holes on into the next
    // plate (to be tapped there), each at the first of its places clear of everything else in
    // its plates; and counterbores for the inserts' own bolts at both ends of the stack.
    let mut screws = 0;
    if s.screw > 0.0 {
        let d = s.screw;
        let head = (1.65 * d).round();
        let deep = (d + 0.5).round();
        let (cool_lines, cool_d) = cooling;
        let a_plate = &plan.plate("A plate").bounds;
        let clear = |(u, v): (f64, f64), top: bool| {
            let r = head / 2.0 + 1.0;
            // (The return pins only run up to the B plate.)
            let off_pins = plan.guides.iter().all(|&(gu, gv)| (gu - u).hypot(gv - v) > r + s.guide / 2.0 + 1.0)
                && (top || plan.returns.iter().all(|&(gu, gv)| (gu - u).hypot(gv - v) > r + s.return_pin / 2.0 + 1.0));
            let off_pockets = pockets.iter().all(|(min, max)| !(u > min[0] - r && u < max[0] + r && v > min[1] - r && v < max[1] + r));
            // A top screw ends at the height of the cooling channels, which run on through the
            // A plate to its sides: off their lines, with 2 mm to spare.
            let off_cooling = !top || cool_d == 0.0 || cool_lines.iter().all(|&line| (line - v).abs() > cool_d / 2.0 + head.max(d) / 2.0 + 2.0);
            let off_rods = rods.iter().all(|(pt, _)| (pt[0] - u).hypot(pt[1] - v) > r + 4.0);
            off_pins && off_pockets && off_cooling && off_rods
        };
        let tcp_top = plan.stack.1;
        for spots in &plan.top_screws {
            match spots.iter().copied().find(|&at| clear(at, true)) {
                Some((u, v)) => {
                    hole(d, u, v, a_plate.max[2] - 1.5 * d, tcp_top + 1.0, &[&p.tcp, &p.a])?;
                    hole(head, u, v, tcp_top - deep, tcp_top + 1.0, &[&p.tcp])?;
                    screws += 1;
                }
                None => notes.push("a screw from the top clamp plate into the A plate is left out: no room clear of the pins and slides".into()),
            }
        }
        let bcp_bottom = plan.stack.0;
        let rail_names: Vec<&String> = plan.plates.iter().zip(&p.names).filter(|(pl, _)| pl.name.starts_with("Spacer rail")).map(|(_, n)| n).collect();
        for spots in &plan.bottom_screws {
            match spots.iter().copied().find(|&at| clear(at, false)) {
                Some((u, v)) => {
                    let mut through: Vec<&str> = vec![&p.bcp, &p.support, &p.b];
                    through.extend(rail_names.iter().map(|n| n.as_str()));
                    hole(d, u, v, bcp_bottom - 1.0, plan.support.1 + 1.5 * d, &through)?;
                    hole(head, u, v, bcp_bottom - 1.0, bcp_bottom + deep, &[&p.bcp])?;
                    screws += 1;
                }
                None => notes.push("a screw up through a rail into the B plate is left out: no room clear of the pins and slides".into()),
            }
        }
        if let Some(bd) = o.bolts {
            let (bh, bdeep) = ((1.65 * bd).round(), (bd + 0.5).round());
            for &(u, v) in bolts {
                hole(bh, u, v, tcp_top - bdeep, tcp_top + 1.0, &[&p.tcp])?;
                hole(bh, u, v, plan.support.0 - 1.0, plan.support.0 + bdeep, &[&p.support])?;
            }
        }
    }
    let mut fixed = Vec::new();
    let mut moving = Vec::new();
    for (plate, n) in plan.plates.iter().zip(&p.names) {
        if plate.moves { moving.push(n.as_str()) } else { fixed.push(n.as_str()) }
    }
    run("appearance.assign", json!({"bodies": fixed, "color": BASE_COLOUR}))?;
    run("appearance.assign", json!({"bodies": moving, "color": EJECTOR_COLOUR}))?;
    let r = plan::round;
    let clamp = &plan.plate("Top clamp plate").bounds;
    Ok(json!({
        "plates": p.names,
        "size_mm": [r(clamp.size(0)), r(clamp.size(1)), r(plan.stack.1 - plan.stack.0)],
        "shut_height_mm": r(plan.stack.1 - plan.stack.0),
        "ejector_stroke_mm": r(s.stroke),
        "guide_pins": plan.guides.len(), "return_pins": plan.returns.len(), "screws": screws,
        "knockout_diameter": s.knockout,
    }))
}

fn union(a: &Bounds, b: &Bounds) -> Bounds {
    Bounds { min: [0, 1, 2].map(|i| a.min[i].min(b.min[i])), max: [0, 1, 2].map(|i| a.max[i].max(b.max[i])) }
}

/// A box grown across (u, v) only.
fn grown_across(b: &Bounds, by: f64) -> Bounds {
    Bounds { min: [b.min[0] - by, b.min[1] - by, b.min[2]], max: [b.max[0] + by, b.max[1] + by, b.max[2]] }
}

/// The feed worked out before anything is cut.
struct FeedPlan {
    /// Where the sprue comes down (u, v), and the parting height there.
    sprue: (f64, f64),
    height: f64,
    /// The sprue's radius at the nozzle and at the parting surface.
    radii: (f64, f64),
    /// Runners (round, at `height`), and gates: (u, v) box corners, from the part's edge out.
    runners: Vec<Run>,
    gates: Vec<GateCut>,
    flow: Vec<f64>,
    /// The direct sprue's start (w) instead of runners and gates.
    direct: Option<f64>,
    reach: Bounds,
}

/// Where a direct sprue starts, if the feed is one.
fn feeding_direct(feeding: &Feeding) -> Option<f64> {
    match feeding {
        Feeding::Sprue(plan) => plan.direct,
        Feeding::Blocks(_) => None,
    }
}

fn plan_feed(o: &Options, parts: &[Part], slots: &[Slot], lay: &Layout, cavity_bounds: &[Bounds], h: f64, surface: &Surface) -> Result<FeedPlan, PluginError> {
    // One cavity is its part where it is.
    let (local, survey, pb) = (&parts[0].local, &parts[0].survey, &parts[0].pb);
    let (uc, vc) = (pb.mid(0), pb.mid(1));
    let r_top = o.sprue / 2.0;
    // The block isn't sized yet: the sprue's taper is reckoned over the parts' height and the
    // wall above it.
    let rise = cavity_bounds.iter().map(|b| b.max[2]).fold(f64::NEG_INFINITY, f64::max) + o.wall - h;
    let taper = 1.5f64.to_radians().tan();
    let none = |at: (f64, f64)| Bounds { min: [at.0, at.1, h], max: [at.0, at.1, h] };
    if o.gate == Gate::Direct {
        let tops = survey.tops();
        let middle = (survey.grid.bounds.mid(0), survey.grid.bounds.mid(1));
        let c = plan::spout_column(&survey.grid, &tops, middle).ok_or_else(|| PluginError::Unsupported("no top found on the part for a direct gate".into()))?;
        let top_at = Columns::new(local).runs(middle.0, middle.1).last().map(|r| r.1);
        let (at, top) = plan::centred_spout(survey.grid.column(c), tops[c], top_at, middle);
        let start = top.unwrap_or(pb.max[2]) - OVERLAP;
        let r_bottom = r_top + (pb.max[2] + o.wall - start) * taper;
        return Ok(FeedPlan { sprue: at, height: start, radii: (r_top, r_bottom), runners: Vec::new(), gates: Vec::new(), flow: vec![0.0], direct: Some(start), reach: none(at) });
    }
    let r_bottom = (r_top + rise * taper).max(o.runner / 2.0 + 0.5);
    let gw = match o.gate {
        Gate::Fan(width) => width / 2.0,
        Gate::Tunnel { .. } => o.runner / 2.0,
        _ => o.gate_width / 2.0,
    };
    if lay.count() == 1 {
        // Out from the gate side at the part's middle, from where the parting height meets it.
        let way = o.gate_side;
        let (a, sg) = (way.axis, way.sign);
        let across = if a == 0 { vc } else { uc };
        let at = |along: f64, across: f64| if a == 0 { (along, across) } else { (across, along) };
        let edge = side_edge(local, a, across, h, sg > 0.0).ok_or_else(|| {
            PluginError::Unsupported("the parting surface does not meet the part's middle on its gate side, so an edge gate there would feed nothing: use a direct gate, another gate side, or another parting".into())
        })?;
        let (cut, outer) = gate_cut(o, local, &Slot::home(), a, sg, edge, across, h, gw)?;
        let sprue_along = outer + sg * o.runner_length;
        let sprue = at(sprue_along, across);
        let w = r_bottom.max(gw);
        let (r0, r1) = (sprue_along.min(edge) - if sg < 0.0 { r_bottom } else { 0.0 }, sprue_along.max(edge) + if sg > 0.0 { r_bottom } else { 0.0 });
        let (lo, hi) = (at(r0, across - w), at(r1, across + w));
        let reach = Bounds { min: [lo.0, lo.1, h], max: [hi.0, hi.1, h] };
        return Ok(FeedPlan {
            sprue,
            height: h,
            radii: (r_top, r_bottom),
            runners: vec![Run { from: sprue, to: at(outer - sg * 0.5, across) }],
            gates: vec![cut],
            flow: vec![o.runner_length],
            direct: None,
            reach,
        });
    }
    // Several: each gated on its -v side in the mold, at its middle across, where its own
    // parting height (the level, less how far it was raised) meets its side.
    let mut gates_outer: Vec<(f64, f64)> = Vec::with_capacity(slots.len());
    let mut cuts: Vec<GateCut> = Vec::with_capacity(slots.len());
    let mut low: Vec<f64> = Vec::with_capacity(slots.len());
    for (s, cb) in slots.iter().zip(cavity_bounds) {
        let p = &parts[s.part];
        let (pu, pv) = s.mid;
        let d = s.way_to_part(Way { axis: 1, sign: -1.0 });
        let across = if d.axis == 0 { pv } else { pu };
        let edge = side_edge(&p.local, d.axis, across, h - s.dw, d.sign > 0.0)
            .ok_or_else(|| PluginError::Unsupported("the parting surface does not meet a part's gate side at its middle, so it can't be gated there: try another parting".into()))?;
        let (gu, gv) = s.to_mold(if d.axis == 0 { edge } else { across }, if d.axis == 0 { across } else { edge });
        if let Surface::Follow { .. } = surface
            && gv - LAND < cb.min[1] - POCKET + 0.5
        {
            return Err(PluginError::Unsupported("a part's gate side is too far in for its gate to reach from the pocket round it".into()));
        }
        // The same gate worked out in the mold, from the -v side; a tunnel's wall under the
        // parting is found on the part and brought across.
        let (cut, outer) = gate_cut(o, &p.local, s, 1, -1.0, gv, gu, h, gw)?;
        cuts.push(cut);
        gates_outer.push((gu, outer));
        low.push(cb.min[1]);
    }
    let fd = layout::feed(lay, &gates_outer, &low, POCKET, o.runner);
    let mut runners = fd.runners.clone();
    runners.extend(fd.branches.iter().map(|b| Run { from: b.from, to: (b.to.0, b.to.1 + 0.5) }));
    let gates = cuts;
    let mut reach = none(fd.sprue);
    for r in &runners {
        for p in [r.from, r.to] {
            reach = union(&reach, &Bounds { min: [p.0 - o.runner, p.1 - o.runner, h], max: [p.0 + o.runner, p.1 + o.runner, h] });
        }
    }
    reach = union(&reach, &Bounds { min: [fd.sprue.0 - r_bottom, fd.sprue.1 - r_bottom, h], max: [fd.sprue.0 + r_bottom, fd.sprue.1 + r_bottom, h] });
    Ok(FeedPlan { sprue: fd.sprue, height: h, radii: (r_top, r_bottom), runners, gates, flow: fd.flow, direct: None, reach })
}

/// One cavity's gate, worked out in the mold along `axis` and `sign` (the way out of the part to
/// the runner) from the part's side at `edge` where the parting `h` meets it: what to cut, and
/// where the runner meets it (along the way).
#[allow(clippy::too_many_arguments)]
fn gate_cut(o: &Options, local: &Mesh, slot: &Slot, axis: usize, sign: f64, edge: f64, across: f64, h: f64, gw: f64) -> Result<(GateCut, f64), PluginError> {
    let at = |along: f64, across: f64| gates::uv(axis, along, across);
    match o.gate {
        Gate::Fan(width) => {
            let fan = gates::fan(axis, sign, edge, across, width, o.runner, LAND);
            let outer = fan.outer;
            Ok((GateCut::Fan(fan), outer))
        }
        Gate::Tunnel { tip, angle, depth } => {
            // The part's side `depth` under the parting, on the part as it lies (the slot turns it).
            let (mu, mv) = at(edge, across);
            let (pu, pv) = slot.to_part(mu, mv);
            let way = slot.way_to_part(Way { axis, sign });
            let p_across = if way.axis == 0 { pv } else { pu };
            let wall_part = side_edge(local, way.axis, p_across, h - slot.dw - depth, way.sign > 0.0).ok_or_else(|| {
                invalid("tunnel_depth", "the part has no side there that deep under the parting for a tunnel gate: make the depth smaller, or use an edge gate")
            })?;
            let (wu, wv) = slot.to_mold(if way.axis == 0 { wall_part } else { p_across }, if way.axis == 0 { p_across } else { wall_part });
            let wall = if axis == 0 { wu } else { wv };
            if (wall - edge) * sign > depth {
                return Err(invalid("tunnel_depth", "the part's side steps in under the parting, so a tunnel gate there would be long and thin: make the depth smaller, or use an edge gate"));
            }
            let t = gates::tunnel(axis, sign, wall, across, h, depth, angle, tip, o.runner);
            // The cone must reach the part only at its tip: nothing of the part on the way.
            let columns = Columns::new(local);
            let tol = 1e-3;
            for q in t.line(24, 0.85) {
                let (qu, qv) = slot.to_part(q[0], q[1]);
                let w = q[2] - slot.dw;
                if columns.runs(qu, qv).iter().any(|&(a, b)| w > a - tol && w < b + tol) {
                    return Err(invalid("gate", "a tunnel gate here would pass through the part before reaching its side: use another gate side, a smaller angle, or an edge gate"));
                }
            }
            let outer = t.outer;
            Ok((GateCut::Tunnel(t), outer))
        }
        _ => {
            let outer = edge + sign * LAND;
            let (g0, g1) = (outer.min(edge - sign * 0.5), outer.max(edge - sign * 0.5));
            let (lo, hi) = (at(g0, across - gw), at(g1, across + gw));
            Ok((GateCut::Block(lo.0.min(hi.0), lo.1.min(hi.1), lo.0.max(hi.0), lo.1.max(hi.1)), outer))
        }
    }
}

/// Cuts the planned feed: the tapered sprue from the block's top, the cold-slug well under it,
/// the runners and the gates.
fn cut_feed(mold: &str, o: &Options, plan: &FeedPlan, blk: &Bounds) -> Result<Fed, PluginError> {
    let f = o.frame;
    let top = blk.max[2];
    let h = plan.height;
    // 1.5° a side of taper over the sprue's real length, and (feeding runners) at least as wide
    // as the runner where they meet.
    let r_top = plan.radii.0;
    let mut r_bottom = r_top + (top - h) * 1.5f64.to_radians().tan();
    if plan.direct.is_none() {
        r_bottom = r_bottom.max(o.runner / 2.0 + 0.5);
    }
    let (su, sv) = plan.sprue;
    run("solid.cone", json!({
        "radius": r_bottom, "top_radius": r_top, "height": top + 1.0 - h, "base": f.world(su, sv, h), "axis": f.axis_name(),
        "operation": "cut", "targets": [mold]
    }))?;
    let mut volume = layout::frustum(r_bottom, r_top, top - h);
    let mut area = 0.0;
    let r = plan::round;
    if plan.direct.is_some() {
        return Ok(Fed {
            sprue: plan.sprue,
            volume,
            area: PI * r_bottom * r_bottom,
            reply: json!({"gate": "direct", "sprue_at": f.world(su, sv, top).map(r), "sprue_diameter_top": r(2.0 * r_top), "sprue_diameter_bottom": r(2.0 * r_bottom)}),
        });
    }
    // The cold-slug well: catches the first, cooled plastic below the sprue.
    let well = 1.5 * 2.0 * r_bottom;
    run("solid.cylinder", json!({
        "diameter": 2.0 * r_bottom, "height": well, "base": f.world(su, sv, h - well), "axis": f.axis_name(),
        "operation": "cut", "targets": [mold]
    }))?;
    volume += layout::rod(2.0 * r_bottom, well);
    for run_ in &plan.runners {
        let len = run_.length();
        if len < 1e-6 {
            continue;
        }
        let axis = f.world((run_.to.0 - run_.from.0) / len, (run_.to.1 - run_.from.1) / len, 0.0);
        run("solid.cylinder", json!({
            "diameter": o.runner, "height": len, "base": f.world(run_.from.0, run_.from.1, h), "axis": axis,
            "operation": "cut", "targets": [mold]
        }))?;
        volume += layout::rod(o.runner, len);
        area += o.runner * len;
    }
    for (k, cut) in plan.gates.iter().enumerate() {
        match cut {
            &GateCut::Block(u0, v0, u1, v1) => {
                let a = f.world(u0, v0, h - o.gate_thickness / 2.0);
                let b = f.world(u1, v1, h + o.gate_thickness / 2.0);
                let gate = host::block([0, 1, 2].map(|i| a[i].min(b[i])), [0, 1, 2].map(|i| a[i].max(b[i])), "Gate")?;
                host::cut(mold, &[&gate])?;
                volume += (u1 - u0) * (v1 - v0) * o.gate_thickness;
                area += (u1 - u0) * (v1 - v0);
            }
            GateCut::Fan(fan) => {
                // The sketch's normal (x across y) is +w or -w: start it on the side it extrudes from.
                let (xd, yd, wd) = (f.world(1.0, 0.0, 0.0), f.world(0.0, 1.0, 0.0), f.world(0.0, 0.0, 1.0));
                let up = crate::mesh::dot(crate::mesh::cross(xd, yd), wd) > 0.0;
                let start = if up { h - o.gate_thickness / 2.0 } else { h + o.gate_thickness / 2.0 };
                let reply = run("sketch.create", json!({
                    "plane": {"origin": f.world(0.0, 0.0, start), "x_dir": xd, "y_dir": yd},
                    "name": format!("Fan gate {}", k + 1)
                }))?;
                let points: Vec<[f64; 2]> = fan.outline.iter().map(|&(u, v)| [u, v]).collect();
                run("sketch.line", json!({"points": points, "closed": true}))?;
                run("sketch.finish", json!({}))?;
                let made = run("solid.extrude", json!({"sketch": reply["sketch"], "distance": o.gate_thickness, "operation": "new", "body_name": "Fan gate"}))?;
                let gate = host::created(&made, "solid.extrude")?;
                host::cut(mold, &[&gate])?;
                volume += fan.area * o.gate_thickness;
                area += fan.area;
            }
            GateCut::Tunnel(t) => {
                let axis = [0, 1, 2].map(|i| t.to[i] - t.from[i]);
                let axis = f.world(axis[0], axis[1], axis[2]);
                run("solid.cone", json!({
                    "radius": t.radii.0, "top_radius": t.radii.1, "height": t.length(), "base": f.world(t.from[0], t.from[1], t.from[2]),
                    "axis": axis, "operation": "cut", "targets": [mold]
                }))?;
                volume += t.volume();
                area += PI * t.radii.1 * t.radii.1;
            }
        }
    }
    let spread = plan.flow.iter().copied().fold(f64::NEG_INFINITY, f64::max) - plan.flow.iter().copied().fold(f64::INFINITY, f64::min);
    Ok(Fed {
        sprue: plan.sprue,
        volume,
        area,
        reply: json!({
            "gate": match o.gate { Gate::Fan(_) => "fan", Gate::Tunnel { .. } => "tunnel", _ => "edge" },
            "sprue_at": f.world(su, sv, top).map(r), "sprue_diameter_top": r(2.0 * r_top),
            "sprue_diameter_bottom": r(2.0 * r_bottom), "runner_diameter": o.runner,
            "gate_mm": match o.gate {
                Gate::Fan(width) => json!([width, o.gate_thickness, LAND]),
                Gate::Tunnel { .. } => Value::Null,
                _ => json!([o.gate_width, o.gate_thickness, LAND]),
            },
            "fan_length_mm": match o.gate { Gate::Fan(width) => json!(r(gates::fan_length(width, o.runner))), _ => Value::Null },
            "tunnel": match o.gate {
                Gate::Tunnel { tip, angle, depth } => json!({
                    "tip_diameter_mm": tip, "angle_deg": angle, "depth_mm": depth,
                    "length_mm": plan.gates.iter().find_map(|g| if let GateCut::Tunnel(t) = g { Some(r(t.length())) } else { None })
                }),
                _ => Value::Null,
            },
            "flow_mm": plan.flow.iter().map(|x| r(*x)).collect::<Vec<_>>(),
            "balanced": spread < 0.5,
        }),
    })
}

/// Two straight channels across each insert along u, one cooling-hole diameter (at least 8 mm)
/// clear of the parts' tops and bottoms; along each row of cavities (one cavity: either side of
/// its middle), clear of the sprue and the corner bolts. The v of each line.
#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
fn cooling(mold: &str, o: &Options, d: f64, all: &Bounds, blk: &Bounds, cavities: &[Bounds], sprue: (f64, f64), plates: Option<&Plates>, notes: &mut Vec<String>) -> Result<Vec<f64>, PluginError> {
    let f = o.frame;
    let gap = d.max(8.0);
    let above = all.max[2] + gap;
    let below = all.min[2] - gap;
    let room = d / 2.0 + 2.0;
    if above > blk.max[2] - room || below < blk.min[2] + room {
        let need = gap + d / 2.0 + 2.0;
        notes.push(format!("no cooling channels: the wall leaves no room above and below the part; make it at least {} mm", plan::round(need.ceil())));
        return Ok(Vec::new());
    }
    let sprue_r = o.sprue.max(o.runner) / 2.0 + 1.0;
    let mut lines: Vec<f64> = if cavities.len() == 1 {
        let off = (cavities[0].size(1) / 4.0).max(sprue_r + d / 2.0 + 1.6);
        vec![sprue.1 - off, sprue.1 + off]
    } else {
        let mut rows: Vec<f64> = cavities.iter().map(|b| b.mid(1)).collect();
        rows.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        rows
    };
    let edge = d / 2.0 + 2.0;
    lines.retain(|&v| v > blk.min[1] + edge && v < blk.max[1] - edge && (v - sprue.1).abs() > sprue_r + d / 2.0 + 1.5);
    if lines.is_empty() {
        notes.push("no cooling channels: no room for them clear of the sprue inside the block; make the wall thicker".into());
    }
    // On out through the A and B plates, with a mold base.
    let (u0, length) = match plates {
        Some(p) => (p.plan.plate("A plate").bounds.min[0], p.plan.plate("A plate").bounds.size(0)),
        None => (blk.min[0], blk.size(0)),
    };
    for &v in &lines {
        for (wline, plate) in [(above, plates.map(|p| p.a.as_str())), (below, plates.map(|p| p.b.as_str()))] {
            let targets: Vec<&str> = std::iter::once(mold).chain(plate).collect();
            run("solid.cylinder", json!({
                "diameter": d, "height": length + 2.0, "base": f.world(u0 - 1.0, v, wline), "axis": f.u_axis(),
                "operation": "cut", "targets": targets
            }))?;
        }
    }
    Ok(lines)
}

/// Steps for the conformal channels: a measure before, a path and a pipe for each (4 calls
/// each), a measure of both, the cut, a measure after, and the ports on through a mold base's
/// A and B plates.
const CONFORMAL_CALLS: usize = 14;

/// Conformal cooling for printed inserts (see [`conformal`]): one channel in each insert of one
/// cavity, following the part `offset` from it, in from the insert's -u side and out again. The
/// rows' v (which the ejector pins keep off), the ports (v, w, diameter) for a holder, and the
/// reply.
#[allow(clippy::too_many_arguments)]
fn conformal_cooling(mold: &str, o: &Options, d: f64, offset: f64, blk: &Bounds, part: &Part, slot: &Slot, cav: &Bounds, sprue: (f64, f64), surface: &Surface, plates: Option<&Plates>, notes: &mut Vec<String>) -> Result<(Vec<f64>, Vec<(f64, f64, f64)>, Value), PluginError> {
    use crate::conformal::{self, Heights, Limits, Side};
    let f = o.frame;
    let step_mm = (0.75 * d).max(2.5);
    let pitch = 2.5 * d;
    // The rows turn straight across, the offset past the part.
    let u_range = (cav.min[0] - offset, cav.max[0] + offset);
    let edge = d / 2.0 + 2.0;
    let short = (blk.min[0] + edge - u_range.0).max(u_range.1 + edge - blk.max[0]);
    if short > 0.0 {
        return Err(invalid("wall", format!("no room beside the part for the conformal channel to turn: make the wall {} mm thicker, or the offset smaller", plan::round((short * 10.0).ceil() / 10.0))));
    }
    let sprue_r = o.sprue.max(o.runner) / 2.0 + 1.0;
    let keep = sprue_r + d / 2.0 + 1.5;
    let columns = Columns::new(&part.local);
    let area = cav.grown(offset + step_mm + 2.0);
    let cell = (area.size(0) * area.size(1) / 40_000.0).sqrt().max(1.0);
    let runs = |u: f64, v: f64| -> Vec<(f64, f64)> {
        let (pu, pv) = slot.to_part(u, v);
        columns.runs(pu, pv).into_iter().map(|(a, b)| (a + slot.dw, b + slot.dw)).collect()
    };
    let parting = |u: f64, v: f64| surface.at(u, v);
    let heights = [Heights::read(&runs, &area, cell, Side::Cavity), Heights::read(&runs, &area, cell, Side::Core)];
    let plan_at = |row_vs: &[f64]| -> Result<Vec<Vec<[f64; 3]>>, PluginError> {
        [Side::Cavity, Side::Core]
            .into_iter()
            .zip(&heights)
            .map(|(side, h)| {
                let limits = Limits { side, diameter: d, offset, step: step_mm, insert: *blk, u_range, parting: &parting };
                conformal::path(h, row_vs, &limits).map_err(|e| invalid("conformal_offset", e))
            })
            .collect()
    };
    // The sprue comes down through the cavity insert: the channel keeps off it. A sprue over the
    // part (gated from the -u or +u side, or straight in) has a row either side of it.
    let row_vs = if (cav.min[1]..=cav.max[1]).contains(&sprue.1) {
        conformal::rows_round(sprue.1, (cav.min[1], cav.max[1]), pitch.max(2.0 * keep + 1.0))
    } else {
        conformal::rows((cav.min[1], cav.max[1]), pitch, &[])
    };
    if row_vs.iter().any(|&v| v < blk.min[1] + edge || v > blk.max[1] - edge) {
        return Err(invalid("wall", "no room in the insert for the conformal channel's rows either side of the sprue: make the wall thicker, or use straight cooling"));
    }
    let paths = plan_at(&row_vs)?;
    if conformal::passes_near(&paths[0], sprue, (f64::NEG_INFINITY, f64::INFINITY)) <= keep {
        return Err(invalid("cooling_kind", "the conformal channel would run into the sprue here: move the gate to another side, or use straight cooling"));
    }

    let before = host::measured(mold)?["volume_mm3"].as_f64().unwrap_or(0.0);
    let mut channels = Vec::new();
    for (pts, name) in paths.iter().zip(["Cavity cooling path", "Core cooling path"]) {
        let sketch = run("sketch.create3d", json!({"name": name}))?;
        let world: Vec<[f64; 3]> = pts.iter().map(|p| f.world(p[0], p[1], p[2])).collect();
        let lines = run("sketch.line3d", json!({"points": world}))?;
        let curves: Vec<Value> = lines["curves"].as_array().cloned().unwrap_or_default();
        run("sketch.finish", json!({}))?;
        if curves.len() + 1 != world.len() {
            return Err(PluginError::Trap(format!("the conformal channel's path came out as {} lines, not {}", curves.len(), world.len() - 1)));
        }
        let body = format!("{name} channel");
        // A timeline step, so a path SolidCraft's sweep refuses (seen round a box standing on a
        // corner, and one turned 0.04 degrees) is refused in our words.
        let pipe = json!({"type": "pipe", "path_sketch": sketch["sketch"], "path": curves, "diameter": format!("{d} mm"), "operation": "new_body", "body_names": [body]});
        if host::attempt(pipe)?.is_err() {
            return Err(invalid("cooling_kind", "SolidCraft can't sweep the conformal channel along its path round this part: use straight cooling, or another Opens along"));
        }
        channels.push(body);
    }
    let measured = run("inspect.measure", json!({"bodies": channels}))?;
    let piped: f64 = (0..2).map(|k| measured["bodies"][k]["volume_mm3"].as_f64().unwrap_or(0.0)).sum();
    run("solid.combine", json!({"target": mold, "tools": channels, "operation": "cut"}))?;
    let after = host::measured(mold)?["volume_mm3"].as_f64().unwrap_or(0.0);
    // Each channel's two ends stand 1 mm out of the block; the rest must all have been steel.
    let expected = piped - 4.0 * PI * d * d / 4.0;
    if before - after < expected - (0.002 * expected + 1.0) {
        return Err(invalid("conformal_offset", "the conformal channel would break into the cavity, the sprue or the runner: make the offset larger, or use straight cooling"));
    }

    // The ports: where each channel comes out of its insert.
    let mut ports = Vec::new();
    for (pts, plate) in paths.iter().zip([plates.map(|p| p.a.as_str()), plates.map(|p| p.b.as_str())]) {
        for end in [pts[0], pts[pts.len() - 1]] {
            ports.push((end[1], end[2], d));
            if let (Some(p), Some(plate)) = (plates, plate) {
                let pb = p.plan.plate(if plate == p.a { "A plate" } else { "B plate" }).bounds;
                let (u0, u1) = if end[0] < blk.mid(0) { (pb.min[0] - 1.0, blk.min[0] + 1.0) } else { (blk.max[0] - 1.0, pb.max[0] + 1.0) };
                run("solid.cylinder", json!({
                    "diameter": d, "height": u1 - u0, "base": f.world(u0, end[1], end[2]), "axis": f.u_axis(),
                    "operation": "cut", "targets": [plate]
                }))?;
            }
        }
    }
    let lengths: Vec<f64> = paths.iter().map(|p| plan::round(conformal::length(p))).collect();
    notes.push(format!(
        "conformal cooling {} mm from the part, {} rows: for 3D-printed inserts only (it can't be drilled); print them with the channel's ends open and clear any support out of them",
        plan::round(offset),
        row_vs.len()
    ));
    let reply = json!({
        "kind": "conformal", "diameter_mm": d, "offset_mm": offset, "rows": row_vs.len(), "length_mm": lengths,
        "ports": paths.iter().flat_map(|p| [p[0], p[p.len() - 1]]).map(|e| f.world(if e[0] < blk.mid(0) { blk.min[0] } else { blk.max[0] }, e[1], e[2]).map(plan::round)).collect::<Vec<_>>()
    });
    Ok((row_vs, ports, reply))
}

/// Ejector pin holes from the bottom of the core insert up to each part's underside: where the
/// whole pin and [`PIN_CLEAR`] round it are under one level face of the part (nearer a wall, the
/// steel over the pin's edge would stop it), clear of the cooling channels, the sprue and the
/// lifters' paths (`lifted`), spread out; the same places on every cavity of one part. Where they
/// were cut (u, v); a note says why when they are fewer than asked.
#[allow(clippy::too_many_arguments)]
fn ejector_holes(mold: &str, o: &Options, per_cavity: usize, parts: &[Part], slots: &[Slot], blk: &Bounds, cooling: &[f64], sprue: (f64, f64), lifted: &[([f64; 2], [f64; 2])], plates: Option<&Plates>, notes: &mut Vec<String>) -> Result<Vec<(f64, f64)>, PluginError> {
    if per_cavity == 0 {
        return Ok(Vec::new());
    }
    let f = o.frame;
    let d = o.ejector_diameter;
    let mut picks: Vec<Vec<(f64, f64, f64)>> = Vec::with_capacity(parts.len());
    // What the parts short of pins have: any level place at all, and room for more thinner pins.
    let (mut level, mut thinner) = (false, false);
    // The work left, shared evenly by the parts still to come, and whether it ran out on one of them.
    let (mut left, mut stopped) = (PIN_WORK, false);
    for (p, part) in parts.iter().enumerate() {
        let most = left / (parts.len() - p);
        let grid = &part.survey.grid;
        let columns = Columns::new(&part.local);
        let middle = (grid.bounds.mid(0), grid.bounds.mid(1));
        // The places for pins of diameter `d`, and whether the part has any level place for them.
        let find = |d: f64| {
            let r = d / 2.0 + PIN_CLEAR;
            let clear_cooling = o.cooling.unwrap_or(0.0) / 2.0 + d / 2.0 + 1.5;
            let clear = |&(u, v, _): &(f64, f64, f64)| {
                slots.iter().filter(|s| s.part == p).all(|s| {
                    let (mu, mv) = s.to_mold(u, v);
                    lifted.iter().all(|(a, b)| mu < a[0] - r || mu > b[0] + r || mv < a[1] - r || mv > b[1] + r)
                        && cooling.iter().all(|&line| (mv - line).abs() > clear_cooling)
                        && ((mu - sprue.0).powi(2) + (mv - sprue.1).powi(2)).sqrt() > d + o.sprue
                })
            };
            let take = |found: &[(f64, f64, f64)]| {
                let free: Vec<_> = found.iter().copied().filter(clear).collect();
                let at: Vec<_> = free.iter().map(|&(u, v, _)| (u, v)).collect();
                let taken = survey::spread(&at, per_cavity, middle, 2.0 * r);
                let apart = survey::nearest_two(&taken.iter().map(|&c| at[c]).collect::<Vec<_>>());
                (taken.into_iter().map(|c| free[c]).collect::<Vec<_>>(), apart)
            };
            // The survey's columns; the closer search where those miss narrow walls, and so give
            // fewer pins, or pins huddled where the columns happen to hit.
            let coarse: Vec<_> = (0..grid.columns())
                .take_while(|_| columns.work() < most)
                .filter_map(|c| {
                    let (u, v) = grid.column(c);
                    columns.level_under(u, v, r, OVERLAP / 2.0).map(|h| (u, v, h))
                })
                .collect();
            let (fine, whole) = columns.level_places(PIN_CLEAR, r, OVERLAP / 2.0, most);
            let ((a, a_apart), (b, b_apart)) = (take(&coarse), take(&fine));
            let closer = b.len() > a.len() || (b.len() == a.len() && b_apart > 2.0 * a_apart);
            (if closer { b } else { a }, !coarse.is_empty() || !fine.is_empty(), whole)
        };
        let (found, any, whole) = find(d);
        if found.len() < per_cavity {
            level |= any;
            stopped |= !whole;
            thinner |= d > THINNEST_PIN && find(THINNEST_PIN).0.len() > found.len();
        }
        left -= columns.work().min(left);
        picks.push(found);
    }
    let mut cut = Vec::new();
    for s in slots {
        for &(u, v, h) in &picks[s.part] {
            let (mu, mv) = s.to_mold(u, v);
            let end = h + s.dw + OVERLAP;
            // With a mold base, from the retainer plate up through the support plate too.
            let (start, targets) = match plates {
                Some(p) => (p.plan.retainer_bottom - 1.0, vec![mold, p.support.as_str(), p.retainer.as_str()]),
                None => (blk.min[2] - 1.0, vec![mold]),
            };
            run("solid.cylinder", json!({
                "diameter": d, "height": end - start, "base": f.world(mu, mv, start), "axis": f.axis_name(),
                "operation": "cut", "targets": targets
            }))?;
            cut.push((mu, mv));
        }
    }
    if cut.len() < per_cavity * slots.len() {
        notes.push(format!(
            "{} of {} ejector pins: each needs a level place {} mm across under the part, {}{}",
            cut.len(),
            per_cavity * slots.len(),
            plan::round(d + 2.0 * PIN_CLEAR),
            if stopped {
                "and the part has too much detail to look everywhere for one"
            } else if level {
                "clear of its walls, the sprue, the cooling channels and any lifter, and there is no more room"
            } else {
                "and it has none: its underside is round, sloped or too narrow"
            },
            if thinner { "; thinner pins may fit" } else { "" }
        ));
    }
    Ok(cut)
}

/// Where an insert would lock on the part, blocks of it that pull sideways instead: each
/// trapped region, in every cavity, gets a block from the region out through the insert's side,
/// the shortest way along which nothing of the part lies beyond the mold it holds and that misses
/// the other cavities and the feed, cut out of the insert as its own body; a way clear of the
/// alignment keys (`keys`: where, and how near is too near) if there is one. At most `budget` in
/// all. The reply's entries, which of `locked` they free, and the boxes the slides take.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn side_actions(o: &Options, parts: &[Part], slots: &[Slot], locked: &[(usize, plan::Undercut, f64, f64)], m: &Moving, channels: &mut Vec<(f64, f64)>, notes: &mut Vec<String>) -> Result<(Vec<Value>, Vec<usize>, Vec<Box3>), PluginError> {
    let (blk, lay, budget, keys, core) = (m.blk, m.lay, m.budget, m.keys, m.core);
    let f = o.frame;
    let n = slots.len();
    let per_cavity = (budget / n).max(1);
    let mut out = Vec::new();
    let mut freed = Vec::new();
    let mut made = 0;
    // What each slide so far takes: its tip and way out, and its foot.
    let mut taken: Vec<Box3> = Vec::new();
    // Each slide so far, its cavity, and the locked columns it frees.
    let mut slides: Vec<(slides::Slide, usize, Vec<Lock>)> = Vec::new();
    // Whether a point in the mold is mold and not part.
    let columns: Vec<Columns> = parts.iter().map(|p| Columns::new(&p.local)).collect();
    let steel = |p: [f64; 3]| {
        !slots.iter().any(|s| {
            let ((u, v), w) = (s.to_part(p[0], p[1]), p[2] - s.dw);
            columns[s.part].runs(u, v).iter().any(|r| r.0 < w && w < r.1)
        })
    };
    let mut footed = false;
    for (p, part) in parts.iter().enumerate() {
        let survey = &part.survey;
        // (Which of `locked` each is, to say what was freed.)
        let index: Vec<usize> = (0..locked.len()).filter(|&i| slots[locked[i].0].part == p).collect();
        let here: Vec<(plan::Undercut, f64, f64)> = index.iter().map(|&i| (locked[i].1, locked[i].2, locked[i].3)).collect();
        if here.is_empty() {
            continue;
        }
        let mut regions = layout::trapped(&survey.grid, &here, usize::MAX);
        // (A flat parting halves an opening it goes through: a slide for each half.)
        if matches!(m.surface, Surface::Follow { .. }) {
            regions = layout::one_opening_each(&survey.grid, &here, regions);
        }
        let tol = 1e-3 * survey.grid.bounds.size(2).max(1.0);
        let cell = (survey.grid.bounds.size(0) / survey.grid.n as f64, survey.grid.bounds.size(1) / survey.grid.n as f64);
        let reach_w = tip_grown(survey.grid.bounds.size(2));
        for (rank, t) in regions.iter().enumerate() {
            // As wide as its opening is, for a slide along u and one along v.
            // And as high, if that much higher or lower still comes out the same ways.
            let tops: Vec<bool> = [true, false].into_iter().filter(|&top| t.members.iter().any(|&j| here[j].0.top == top)).collect();
            let level = |u: f64, v: f64| slots.iter().find(|s| s.part == p).map_or(0.0, |s| {
                let (mu, mv) = s.to_mold(u, v);
                m.surface.at(mu, mv) - s.dw
            });
            let gaps = |u: f64, v: f64| {
                let (runs, h) = (columns[p].runs(u, v), level(u, v));
                tops.iter().map(|&top| Survey::gap(&runs, h, top)).collect::<Vec<_>>()
            };
            let wide = [0, 1].map(|a| {
                let wide = layout::whole_width(&|u, v| columns[p].runs(u, v), &t.bounds, a, cell);
                let high = layout::whole_height(&gaps, &wide, tip_grown(survey.grid.bounds.size(2)), cell.0.max(cell.1));
                if high == wide {
                    return wide;
                }
                let still = ways_out(&part.local, &part.pb, &high, tol);
                if ways_out(&part.local, &part.pb, &wide, tol).iter().all(|w| still.contains(w)) { high } else { wide }
            });
            // The ways the part itself lets this region out (on the part, not turned).
            let mut free = ways_out(&part.local, &part.pb, &t.bounds, tol);
            free.retain(|w| wide[w.axis] == t.bounds || ways_out(&part.local, &part.pb, &wide[w.axis], tol).contains(w));
            let opens_outside = !ways_free(&part.local, &t.bounds, tol, true).is_empty();
            for (k, s) in slots.iter().enumerate().filter(|(_, s)| s.part == p) {
                // The region where this cavity has it in the mold.
                let b = s.bounds(&t.bounds);
                let cell = if s.turn % 2 == 0 { cell } else { (cell.1, cell.0) };
                let near = f.world(b.mid(0), b.mid(1), b.mid(2)).map(plan::round);
                // Out with an earlier slide already: nothing of it is left to cut another from.
                let gone = |&j: &usize| {
                    let (u, v) = survey.grid.column(here[j].0.column);
                    let (mu, mv) = s.to_mold(u, v);
                    layout::covered(&taken, (mu, mv), here[j].1 + s.dw, here[j].2 + s.dw)
                };
                let mine: Vec<usize> = t.members.iter().copied().filter(|&j| locked[index[j]].0 == k).collect();
                if !mine.is_empty() && mine.iter().all(gone) {
                    freed.extend(mine.iter().map(|&j| index[j]));
                    continue;
                }
                // (Only the largest few get a side action.)
                if rank >= per_cavity {
                    continue;
                }
                // (The feet so far may have used up what was set aside for the last ones.)
                let left = HOST_CALLS.saturating_sub(host::spent() + m.after);
                if made >= budget || footed && left < SLIDE_CALLS {
                    notes.push(format!("no side action for the undercut near {near:?}: a run has no steps left for more"));
                    continue;
                }
                let shape = |way: Way| path_of(&s.bounds(&wide[s.way_to_part(way).axis]), cell, reach_w, blk, way);
                // A round opening's heel is started a little above a following parting (#59).
                let round = |way: Way| {
                    let on_part = s.way_to_part(way);
                    rounded_opening(&part.local, &wide[on_part.axis], on_part)
                };
                // Its tip from the face of the wall behind the opening, and how far out the wall reaches.
                let tip = |way: Way| tip_of(part, s, &wide[s.way_to_part(way).axis], way);
                let travel = |w: &Way| if w.sign > 0.0 { blk.max[w.axis] - b.max[w.axis] } else { b.min[w.axis] - blk.min[w.axis] };
                let through_key = |w: &Way| {
                    let (min, max) = shape(*w);
                    layout::hits(min, max, keys.0, keys.1)
                };
                // Out of the layout, as the part lets it out; clear of the keys first, then the
                // shortest.
                let mut ways: Vec<Way> = layout::outward(lay, k, o.gate_side).into_iter().filter(|w| free.contains(&s.way_to_part(*w))).collect();
                ways.sort_by(|x, y| through_key(x).cmp(&through_key(y)).then(travel(x).total_cmp(&travel(y))));
                // The first that keeps clear of the slides already made, with room for its foot, down
                // to the parting, in the calls the run has left (the largest regions come first).
                let cb = s.bounds(&part.pb);
                let straight = |w: Way| tip(w).ok().map(|x| (from_tip(shape(w), w, x), x.map(|x| (x.wall_to - x.from) * w.sign)));
                let slabs = left.saturating_sub(SLIDE_CALLS).min(FOOT_SLABS);
                let foot = |w: Way, path: Box3, most: usize| foot_of(part, s, &cb, w, path, &|u, v| m.surface.at(u, v), m.surface.margin(), most);
                let locks: Vec<Lock> = mine.iter().map(|&j| (here[j].0.top, here[j].0.column, here[j].1, here[j].2)).collect();
                // An opening across the parting gets a slide for each half, which pull out together.
                let one_opening = |x: &(slides::Slide, usize, Vec<Lock>), way: Way| {
                    x.1 == k && x.0.way == way && x.2.iter().any(|l| locks.iter().any(|m| l.0 != m.0 && layout::near(&survey.grid, l.1, m.1) && l.2 <= m.3 + 0.01 && m.2 <= l.3 + 0.01))
                };
                // The first slide so far that this one, or its angle pin, would run into (or the other's
                // pin into this one).
                let in_way = |w: Way, (path, wall): (Box3, Option<f64>), foot: Option<&layout::Foot>| {
                    let new = plan_slide(o, m, (&b, wall), &cb, w, path, foot, made + 1, round(w)).moves;
                    slides.iter().find(|x| !one_opening(x, w) && slides::clash(&x.0, &new, &steel)).map(|x| x.0.number)
                };
                let tips: Vec<(Way, (Box3, Option<f64>))> = ways.iter().filter_map(|w| Some((*w, straight(*w)?))).collect();
                let chosen = tips.iter().find_map(|&(w, x)| foot(w, x.0, slabs).ok().filter(|foot| in_way(w, x, foot.as_ref()).is_none()).map(|foot| (w, x, foot)));
                let Some((way, (path, wall), foot)) = chosen else {
                    // Inside the part, under the core: a lifter, which rises with the part as it is
                    // pushed off and slides away from the undercut as it goes. (Not for an opening to
                    // the outside, even where another cavity or the feed is in its way: the cavity
                    // insert's part of it would stay locked, and the rod leans back through the wall that
                    // the opening is in.)
                    if !opens_outside
                        && !t.top
                        && let Some(angle) = o.lifters
                        && let Some((lw, travel)) = lifter_way(&part.local, &t.bounds, tol)
                    {
                        made += 1;
                        out.push(lifter(o, k, &b, s.way_to_mold(lw), travel, angle, cell, reach_w, blk, channels, m.plates, core, made, notes)?);
                        freed.extend(t.members.iter().map(|&j| index[j]).filter(|&i| locked[i].0 == k));
                        continue;
                    }
                    let why = if free.is_empty() && opens_outside {
                        "its only way out leads on through the inside of the part and another wall"
                    } else if free.is_empty() {
                        "nothing pulls straight out of it sideways"
                    } else if ways.is_empty() {
                        "the ways it could pull out are taken by another cavity or the feed, and a lifter is only for undercuts inside the part"
                    } else if tips.is_empty() {
                        let off = ways.iter().filter_map(|w| tip(*w).err()).fold(f64::INFINITY, f64::min);
                        &format!("the wall behind it curves or leans by {} mm round the opening, and a slide's straight tip would catch on it: make the opening smaller, or the wall flat there", plan::round(off))
                    } else if let Some(other) = tips.iter().find_map(|&(w, x)| in_way(w, x, foot(w, x.0, slabs).ok().flatten().as_ref())) {
                        &format!("its slide and side action {other} would run into each other: make the opening narrower, or put the openings further apart")
                    } else if slabs < FOOT_SLABS && tips.iter().any(|(w, x)| foot(*w, x.0, FOOT_SLABS).is_ok()) {
                        "the slide must reach down to the parting along the part's wall, and a run has too few steps left for that: use fewer cavities, choose a flat parting, or put the opening at the parting line"
                    } else {
                        "the slide must reach down to the parting, or the cavity insert under it would catch it as the mold opens, and the part below the opening is in the way: put the opening at the parting line, or make the outside under it straighter"
                    };
                    notes.push(format!("no side action frees the undercut near {near:?}: {why}"));
                    continue;
                };
                if through_key(&way) {
                    notes.push(format!("the side action for the undercut near {near:?} runs through an alignment key: turn keys off, or file that key away"));
                }
                made += 1;
                if let Ok(Some(x)) = tip(way)
                    && x.curve > 0.1
                {
                    let mm = plan::round(x.curve);
                    notes.push(format!("the wall behind side action {made}'s opening curves or leans by {mm} mm round it, so up to that much of the core insert stands in the opening's edges: ease it by hand before you mold"));
                }
                footed |= foot.is_some();
                taken.push(path);
                taken.extend(foot_boxes(path, way, foot.as_ref()));
                let plan = plan_slide(o, m, (&b, wall), &cb, way, path, foot.as_ref(), made, round(way));
                // The two of one opening go out side by side, but the pin of one may have the other's
                // steel in its way.
                for (other, ..) in slides.iter().filter(|x| one_opening(x, way)) {
                    let (mine, its) = (slides::pin_meets(&plan.moves, other), slides::pin_meets(other, &plan.moves));
                    let number = other.number;
                    let pins = match (mine, its) {
                        (false, false) => continue,
                        (true, true) => "drive them with a cylinder: the angle pin of each would run into the other".to_string(),
                        (true, false) => format!("leave out the angle pin of side action {made}, which would run into the other"),
                        (false, true) => format!("leave out the angle pin of side action {number}, which would run into the other"),
                    };
                    notes.push(format!("side actions {number} and {made} free one opening across the parting: fasten them to each other, and {pins}"));
                }
                let sure = mine.iter().all(|&j| !m.unsure[index[j]] && here[j].0.top == t.top);
                out.push(slide(o, m, k, &b, sure.then_some(t.top), &plan, foot.as_ref(), notes)?);
                slides.push((plan.moves, k, locks));
                freed.extend(t.members.iter().map(|&j| index[j]).filter(|&i| locked[i].0 == k));
            }
        }
    }
    Ok((out, freed, taken))
}

/// A locked column: in the top half or not, which, and the heights of the mold it traps.
type Lock = (bool, usize, f64, f64);

/// The boxes of a slide's foot under its `path`.
fn foot_boxes(path: Box3, way: Way, foot: Option<&layout::Foot>) -> Vec<Box3> {
    foot.iter()
        .flat_map(|t| &t.slabs)
        .map(|&(w0, w1, from)| {
            let (mut min, mut max) = path;
            if way.sign > 0.0 { min[way.axis] = from } else { max[way.axis] = from }
            (min[2], max[2]) = (w0, w1);
            (min, max)
        })
        .collect()
}

/// A slide's tip and way out: the region `b`, grown across and up and down past the samples (it only
/// ever takes insert material) but not back from where it starts, then out along the way through the
/// block's side.
fn path_of(b: &Bounds, cell: (f64, f64), reach_w: f64, blk: &Bounds, way: Way) -> Box3 {
    let (a, c) = (way.axis, 1 - way.axis);
    let grow_c = if c == 0 { cell.0 } else { cell.1 } / 2.0;
    let mut min = [b.min[0], b.min[1], b.min[2] - reach_w];
    let mut max = [b.max[0], b.max[1], b.max[2] + reach_w];
    min[c] -= grow_c;
    max[c] += grow_c;
    if way.sign > 0.0 { max[a] = blk.max[a] + 1.0 } else { min[a] = blk.min[a] - 1.0 }
    (min, max)
}

/// Where the tip of a slide for the region `b` of the part in slot `s` starts along `way`, and where
/// the wall it goes through ends, in the mold: see [`layout::tip_in_wall`].
fn tip_of(part: &Part, s: &Slot, b: &Bounds, way: Way) -> Result<Option<layout::Tip>, f64> {
    let on_part = s.way_to_part(way);
    let (a, c) = (on_part.axis, 1 - on_part.axis);
    let along = lengthwise(&part.local, a);
    let cols = Columns::new(&along);
    let n = part.survey.grid.n as f64;
    let grow = (part.pb.size(c) / n / 2.0, tip_grown(part.pb.size(2)));
    let tip = layout::tip_in_wall(&|x, w| cols.runs(x, w), b, on_part, grow, part.pb.size(a) / n)?;
    let placed = |x: f64| {
        let mut p = [0.0; 2];
        (p[a], p[c]) = (x, b.mid(c));
        let q = s.to_mold(p[0], p[1]);
        if way.axis == 0 { q.0 } else { q.1 }
    };
    Ok(tip.map(|t| layout::Tip { from: placed(t.from), wall_to: placed(t.wall_to), ..t }))
}

/// The `path` with its tip from there, if it has a place to start.
fn from_tip(mut path: Box3, way: Way, tip: Option<layout::Tip>) -> Box3 {
    if let Some(layout::Tip { from, .. }) = tip {
        if way.sign > 0.0 { path.0[way.axis] = from } else { path.1[way.axis] = from }
    }
    path
}

/// The body of a slide with its tip and way out `path`: outside the part `cb` along the way (it
/// can't catch on it), round the region across and up and down, at least 12 mm, inside the block.
fn body_of(blk: &Bounds, cb: &Bounds, way: Way, path: Box3) -> Box3 {
    let (a, c) = (way.axis, 1 - way.axis);
    let half = |i: usize| ((path.1[i] - path.0[i]) / 2.0).max(6.0);
    let mid = |i: usize| (path.0[i] + path.1[i]) / 2.0;
    let (mc, hc, hw) = (mid(c), half(c), half(2));
    let mw = mid(2).clamp(blk.min[2] + hw.min(blk.size(2) / 2.0), blk.max[2] - hw.min(blk.size(2) / 2.0));
    let (mut min, mut max) = ([0.0; 3], [0.0; 3]);
    (min[a], max[a]) = if way.sign > 0.0 { (cb.max[a] + 1.0, blk.max[a] + 1.0) } else { (blk.min[a] - 1.0, cb.min[a] - 1.0) };
    (min[c], max[c]) = ((mc - hc).max(blk.min[c] + 1.0), (mc + hc).min(blk.max[c] - 1.0));
    (min[2], max[2]) = ((mw - hw).max(blk.min[2] + 1.0), (mw + hw).min(blk.max[2] - 1.0));
    (min, max)
}

/// The diameter of the angle pin of a slide with this body, `c` its axis across.
fn pin_of(body: &Box3, c: usize) -> f64 {
    let across = (body.1[c] - body.0[c]).min(body.1[2] - body.0[2]);
    (across / 3.0).clamp(3.0, 12.0).round()
}

/// Mold shut in between two pieces of the part, one over the other, which is neither `locked`
/// already (a column says only its first there) nor in a box the slides take: it can't leave with
/// either insert. And the middle of each such place.
#[allow(clippy::type_complexity)]
fn also_locked(parts: &[Part], slots: &[Slot], surface: &Surface, locked: &[(usize, plan::Undercut, f64, f64)], taken: &[Box3]) -> (Vec<(usize, plan::Undercut, f64, f64)>, Vec<[f64; 3]>) {
    let mut out = Vec::new();
    let mut at = Vec::new();
    for (k, s) in slots.iter().enumerate() {
        let survey = &parts[s.part].survey;
        let least = (0.01 * survey.grid.bounds.size(2)).max(0.3);
        let mut here = Vec::new();
        for (column, runs) in survey.runs.iter().enumerate() {
            let known: Vec<(f64, f64)> = locked.iter().filter(|x| x.0 == k && x.1.column == column).map(|x| (x.2, x.3)).collect();
            if known.is_empty() {
                continue;
            }
            let (u, v) = survey.grid.column(column);
            let (mu, mv) = s.to_mold(u, v);
            let height = surface.at(mu, mv) - s.dw;
            for (w0, w1) in runs.windows(2).map(|r| (r[0].1, r[1].0)).filter(|g| g.1 - g.0 > least) {
                let at = [mu, mv, (w0 + w1) / 2.0 + s.dw];
                if known.iter().any(|g| g.0 < w1 && g.1 > w0) || taken.iter().any(|(min, max)| (0..3).all(|i| (min[i]..=max[i]).contains(&at[i]))) {
                    continue;
                }
                here.push((plan::Undercut { column, height, top: (w0 + w1) / 2.0 > height }, w0, w1));
            }
        }
        for t in layout::trapped(&survey.grid, &here, usize::MAX) {
            out.extend(t.members.iter().map(|&j| (k, here[j].0, here[j].1, here[j].2)));
            let b = s.bounds(&t.bounds);
            at.push([b.mid(0), b.mid(1), b.mid(2)]);
        }
    }
    (out, at)
}

/// The foot of a slide of the part in slot `s` (`cb`: where it is in the mold), with its tip and
/// way out `path`, down to `below` under the `parting`, in at most `most` boxes: see
/// [`layout::foot`].
#[allow(clippy::too_many_arguments)]
fn foot_of(part: &Part, s: &Slot, cb: &Bounds, way: Way, path: Box3, parting: &dyn Fn(f64, f64) -> f64, below: f64, most: usize) -> Result<Option<layout::Foot>, ()> {
    let a = way.axis;
    let placed = |along: bool| Mesh {
        points: part
            .local
            .points
            .iter()
            .map(|p| {
                let (u, v) = s.to_mold(p[0], p[1]);
                let w = p[2] + s.dw;
                match (along, a) {
                    (false, _) => [u, v, w],
                    (true, 0) => [v, w, u],
                    _ => [u, w, v],
                }
            })
            .collect(),
        triangles: part.local.triangles.clone(),
        shift: [0.0; 3],
    };
    let (upright, lying) = (placed(false), placed(true));
    let (columns, lines) = (Columns::new(&upright), Columns::new(&lying));
    let body = if way.sign > 0.0 { cb.max[a] + 1.0 } else { cb.min[a] - 1.0 };
    let around = layout::Around { line: &|x, w| lines.runs(x, w), column: &|u, v| columns.runs(u, v), parting };
    layout::foot(path, way, body, &around, below, most)
}

/// What the moving parts (side actions and lifters) are cut among.
struct Moving<'a> {
    blk: &'a Bounds,
    lay: &'a Layout,
    budget: usize,
    /// The most host calls the run makes once they are cut.
    after: usize,
    /// The alignment keys and how near is too near, likewise the bolt holes.
    keys: (&'a [(f64, f64)], f64),
    bolts: (&'a [(f64, f64)], f64),
    /// The cavity insert's cooling channels (v) and their height.
    above: (&'a [f64], f64),
    plates: Option<&'a Plates>,
    /// The parting surface (a slide's heel starts at it).
    surface: &'a Surface,
    /// Which of the locked are not known to be in the insert the surface says.
    unsure: &'a [bool],
    cavity: &'a str,
    core: &'a str,
}

/// A slide's sizes, before anything is cut.
struct SlidePlan {
    /// Its shape, pin and travel, as [`slides`] opens the mold with them.
    moves: slides::Slide,
    /// Its tip and way out, and its body, down to the parting where it is above it.
    path: Box3,
    body: Box3,
    /// Where along the way the body starts, and the block's side.
    start: f64,
    end: f64,
    /// The heel's angle (degrees), its width at its foot and the height of that.
    lock: f64,
    heel_w: f64,
    w_par: f64,
    /// Whether it lies under the parting, and whether there is enough of it over it for a heel.
    sunk: bool,
    tall_enough: bool,
    /// The pin's diameter, a point of its middle line, and its hole's heights.
    pin: f64,
    p0: [f64; 3],
    w0: f64,
    top: f64,
    /// How far out the slide is clear of the part.
    clears: f64,
    /// Why it has no angle pin.
    pin_note: Option<String>,
}

/// Plans a slide (side action) for the locked region `b` (mold frame; `wall`: how thick the wall is
/// that it goes through from its tip on, if it does), out along `way` to the
/// block's side (`path`), with a body round it from just outside the part `cb` to the block's side,
/// big enough for its angle pin. Above the parting, its body and a `foot` under its tip reach down to
/// it: the slide stays down on the core as the cavity insert lifts, so nothing of that insert may be
/// under it.
#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
fn plan_slide(o: &Options, m: &Moving, (b, wall): (&Bounds, Option<f64>), cb: &Bounds, way: Way, path: Box3, foot: Option<&layout::Foot>, made: usize, round: bool) -> SlidePlan {
    let blk = m.blk;
    let (a, c) = (way.axis, 1 - way.axis);
    let sign = way.sign;
    let r = plan::round;
    let start = if sign > 0.0 { cb.max[a] + 1.0 } else { cb.min[a] - 1.0 };
    let end = if sign > 0.0 { blk.max[a] } else { blk.min[a] };
    let body = body_of(blk, cb, way, path);
    let (mut bmin, bmax) = body;
    let length = (end - start).abs();
    // The angle pin, its top leaning back toward the part.
    let pin = pin_of(&body, c);
    let tan = o.pin_angle.to_radians().tan();
    // Down to the parting's lowest point under it, and to the foot's.
    let mut low = foot.map_or(f64::INFINITY, |t| t.slabs[0].0);
    for i in 0..5 {
        for j in 0..9 {
            let mut pt = [0.0; 2];
            pt[a] = start + (end - start) * j as f64 / 8.0;
            pt[c] = bmin[c] + (bmax[c] - bmin[c]) * i as f64 / 4.0;
            low = low.min(m.surface.at(pt[0], pt[1]) - m.surface.margin());
        }
    }
    let lowered = bmin[2] > low + 0.01 && (foot.is_some() || bmin[2] > low + m.surface.margin() + 0.01);
    // (Its pin stays where the body round the opening has it.)
    let pin_low = bmin[2];
    if lowered {
        bmin[2] = low.max(blk.min[2] + 1.0);
    }
    // The heel: the slide's outer end sloped back from the parting up, 2° steeper than its pin,
    // the wedge behind left in the cavity insert. Closing, it wedges the slide shut against the
    // plastic's push; opening, it lifts clear before the pin starts to pull.
    let lock = o.pin_angle + 2.0;
    let lean = lock.to_radians().tan();
    let mid_c = (bmin[c] + bmax[c]) / 2.0;
    let heel_w = (0.3 * length).clamp(3.0, 10.0);
    // From the parting's highest point under the heel (any core above it would block the slide), no
    // further in than the body: there the parting climbs the part's own outline.
    let inward = (heel_w + 0.5 * (bmax[2] - bmin[2])).min(length - 0.5);
    let mut w_par = bmin[2];
    for i in 0..5 {
        for j in 0..4 {
            let mut pt = [0.0; 2];
            pt[a] = end - sign * (0.5 + inward * j as f64 / 3.0);
            pt[c] = bmin[c] + (bmax[c] - bmin[c]) * i as f64 / 4.0;
            w_par = w_par.max(m.surface.at(pt[0], pt[1]));
        }
    }
    if lowered || round && w_par > bmin[2] + FOOT_BELOW {
        // Clear of a surface that is not flat: an edge of the heel lying in it fails the cuts (as
        // the foot of a round opening's slide did, at the parting's own height, #59).
        w_par += m.surface.margin();
    }
    w_par = w_par.max(bmin[2] + FOOT_BELOW);
    // Where along the way the pin goes (signed by the way, at the body's middle height): its side
    // toward the part clear of the part over the part's heights, its other side short of the
    // heel's face at the body's top; between the two if both fit, else the body's middle.
    let mut p0 = [0.0; 3];
    p0[c] = mid_c;
    p0[2] = (pin_low + bmax[2]) / 2.0;
    let edge_t = sign * if sign > 0.0 { cb.max[a] } else { cb.min[a] };
    let lo_t = edge_t + 0.5 + pin / 2.0 + (cb.max[2] - p0[2]) * tan;
    // (The heel's face at the body's top, for a heel from `from` up.)
    let hi_from = |from: f64| sign * end - (heel_w + (bmax[2] - from) * lean) - 1.0 - pin / 2.0 + (bmax[2] - p0[2]) * tan;
    // Too deep at the top beside the pin: from further up, as long as it still backs all of the body
    // round the opening.
    let up = w_par + (lo_t - hi_from(w_par)) / lean + 0.01;
    if lowered && up > w_par && up <= pin_low + FOOT_BELOW {
        w_par = up;
    }
    let hi_t = hi_from(w_par);
    let tall_enough = bmax[2] - w_par >= 2.0;
    let heel_fits = tall_enough && lo_t <= hi_t;
    let (t_lo, t_hi) = (sign * start + pin / 2.0 + 1.0, sign * end - pin / 2.0 - 1.0);
    let t_mid = if heel_fits { (lo_t + hi_t) / 2.0 } else { (sign * (start + end) / 2.0).max(lo_t) };
    p0[a] = sign * t_mid.clamp(t_lo.min(t_hi), t_hi.max(t_lo));
    // The pin's middle line at height w.
    let at = |w: f64| p0[a] - sign * (w - p0[2]) * tan;
    // Up into the cavity insert 3 pin diameters past the body, short of its cooling channels and
    // its top.
    let mut top = (bmax[2] + 3.0 * pin).min(blk.max[2] - 1.0);
    let d = o.cooling.unwrap_or(0.0);
    for &v in m.above.0 {
        let along = if a == 1 { at(m.above.1) } else { p0[c] };
        if (along - v).abs() < pin / 2.0 + d / 2.0 + 1.0 || a == 0 && (p0[c] - v).abs() < pin / 2.0 + d / 2.0 + 1.0 {
            top = top.min(m.above.1 - d / 2.0 - 1.0);
        }
    }
    // The hole, from under the body up into the cavity insert, along the pin; in a body that reaches
    // further down, as deep as it stays inside the block, leaning out as it does.
    let mut w0 = bmin[2] - 1.0;
    if lowered {
        w0 = w0.max(p0[2] - (t_hi - sign * p0[a]) / tan).min(pin_low - 1.0);
    }
    // Clear of the undercut (the wall it goes through, where the grid's columns have that more than half
    // the spare millimetre too thin), and of the wall under it where that reaches further out.
    let tip = if sign > 0.0 { path.0[a] } else { path.1[a] };
    let clears = b.size(a).max(wall.filter(|x| *x > b.size(a) + 0.5).unwrap_or(0.0)).max(foot.map_or(0.0, |t| (t.reach - tip) * sign));
    let travel = clears + 1.0;
    // The core over the body, where the pin goes up and, as it drives the slide, outward: the pin
    // would have to run through it.
    let mut core_over = 0.0f64;
    for i in 0..=20 {
        let w = bmax[2] + (top - bmax[2]) * i as f64 / 20.0;
        for (j, side) in (0..=4).flat_map(|j| [-0.5, 0.0, 0.5].map(|side| (j, side))) {
            let mut pt = [0.0; 2];
            pt[a] = at(w) + sign * travel * j as f64 / 4.0;
            pt[c] = p0[c] + side * pin;
            let level = m.surface.at(pt[0], pt[1]);
            if (blk.min[a]..=blk.max[a]).contains(&pt[a]) && level > w + 0.05 {
                core_over = core_over.max(level - bmax[2]);
            }
        }
    }
    let mut pin_note = None;
    if length < pin + 4.0 {
        pin_note = Some(format!("side action {made} has no room outside the part for an angle pin ({} mm; it needs {}): make the wall thicker, or drive it another way", r(length), pin + 4.0));
    } else {
        // Its side toward the part must stay outside the part over the part's heights.
        let w_hi = cb.max[2].min(top);
        let inner = at(w_hi) - sign * pin / 2.0;
        if (sign > 0.0 && inner < cb.max[a] + 0.5) || (sign < 0.0 && inner > cb.min[a] - 0.5) {
            pin_note = Some(format!("side action {made}'s angle pin would lean into the part: make the wall thicker or the angle smaller"));
        }
    }
    if pin_note.is_none() && core_over > 0.0 {
        pin_note = Some(format!(
            "side action {made} has no angle pin: {} mm of the core insert lies over it, which a pin could not pass: pull it with a cylinder or a spring before the part is pushed off, or part the mold nearer its opening",
            r(core_over)
        ));
    }
    // With none of the cavity insert beside its outer end there is nothing to make a heel from.
    let outer = |i: usize| {
        let mut pt = [0.0; 2];
        pt[a] = end - sign * 0.5;
        pt[c] = bmin[c] + (bmax[c] - bmin[c]) * i as f64 / 4.0;
        m.surface.at(pt[0], pt[1])
    };
    let sunk = !tall_enough && (0..5).all(|i| outer(i) > bmax[2] - 2.0);
    // (Beside a pin that fits, the heel leaves more than this.)
    let leaves = length - heel_w - (bmax[2] - w_par) * lean;
    let has_heel = tall_enough && if pin_note.is_some() { leaves >= HEEL_LEAVES } else { heel_fits };
    let mut boxes = vec![path, (bmin, bmax)];
    boxes.extend(foot_boxes(path, way, foot));
    // (They end at the block's side.)
    for x in &mut boxes {
        if sign > 0.0 { x.1[a] = x.1[a].min(end) } else { x.0[a] = x.0[a].max(end) }
    }
    let moves = slides::Slide {
        number: made,
        way,
        boxes,
        heel: has_heel.then_some(slides::Heel { at: end - sign * heel_w, from: w_par, lean }),
        pin: pin_note.is_none().then_some(slides::Pin { diameter: pin, at: p0[a], level: p0[2], across: p0[c], tan, from: w0, to: top }),
        travel,
        tan,
    };
    SlidePlan { moves, path, body: (bmin, bmax), start, end, lock, heel_w, w_par, sunk, tall_enough, pin, p0, w0, top, clears, pin_note }
}

/// Cuts a planned slide out of whichever inserts it crosses. An angle pin hole leans back through it
/// into the cavity insert, so opening the mold drives it out. `b` is the locked region. Its reply.
#[allow(clippy::too_many_arguments)]
fn slide(o: &Options, m: &Moving, k: usize, b: &Bounds, locks_top: Option<bool>, plan: &SlidePlan, foot: Option<&layout::Foot>, notes: &mut Vec<String>) -> Result<Value, PluginError> {
    let f = o.frame;
    let blk = m.blk;
    let &SlidePlan { path, body: (bmin, bmax), start, end, lock, heel_w, w_par, sunk, tall_enough, pin, p0, w0, top, clears, .. } = plan;
    let (made, way, travel, tan) = (plan.moves.number, plan.moves.way, plan.moves.travel, plan.moves.tan);
    let (a, c) = (way.axis, 1 - way.axis);
    let sign = way.sign;
    let r = plan::round;
    let near = f.world(b.mid(0), b.mid(1), b.mid(2)).map(r);
    let mid_c = p0[c];
    // The pin's middle line at height w.
    let at = |w: f64| p0[a] - sign * (w - p0[2]) * tan;
    let avoid = |min: [f64; 3], max: [f64; 3]| layout::hits(min, max, m.keys.0, m.keys.1) || layout::hits(min, max, m.bolts.0, m.bolts.1);
    if avoid(bmin, bmax) {
        notes.push(format!("side action {made}'s body runs through an alignment key or a bolt hole: turn keys off, or move them"));
    }
    let world_of = |min: [f64; 3], max: [f64; 3]| {
        let (p, q) = (f.world(min[0], min[1], min[2]), f.world(max[0], max[1], max[2]));
        ([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])))
    };
    // Working names never used as final ones (see split_follow); an intersection can come out in
    // more than one piece (scraps where the block grazes the part), named after it.
    // Which inserts it takes material from: points through its path and body, tried against each
    // (an intersection with nothing in it would end the run).
    // (Its tip, up to the body, on its own: the path's points can all miss that much of it.)
    let mut points = Vec::new();
    let mut tip = path;
    if sign > 0.0 { tip.1[a] = start } else { tip.0[a] = start }
    for (lo, hi) in [path, (bmin, bmax), tip] {
        for i in 0..4 {
            for j in 0..4 {
                for l in 0..4 {
                    let t = |q: usize| [0.1, 0.37, 0.63, 0.9][q];
                    let p = [0, 1, 2].map(|x| lo[x] + (hi[x] - lo[x]) * t([i, j, l][x]));
                    points.push(f.world(p[0], p[1], p[2]));
                }
            }
        }
    }
    // (And just over the bottom of the body and of the foot, where the parting's rise puts a layer of
    // the core too thin for the points above.)
    let mut floor = vec![(bmin, bmax, 8, 6)];
    if let Some(&(w0, _, from)) = foot.and_then(|t| t.slabs.first()) {
        let (mut lo, mut hi) = (path.0, path.1);
        (lo[a], hi[a]) = (from.min(start), from.max(start));
        lo[2] = w0;
        floor.push((lo, hi, 4, 4));
    }
    for (lo, hi, along, across) in floor {
        for i in 0..along {
            for j in 0..across {
                let mut p = [0.0, 0.0, lo[2] + 0.03];
                p[a] = lo[a] + (hi[a] - lo[a]) * (i as f64 + 0.5) / along as f64;
                p[c] = lo[c] + (hi[c] - lo[c]) * (j as f64 + 0.5) / across as f64;
                points.push(f.world(p[0], p[1], p[2]));
            }
        }
    }
    // (Not behind its heel: that wedge stays in the cavity insert, and can be all of it there is.)
    if let Some(heel) = plan.moves.heel {
        points.retain(|&p| {
            let q = f.local(p);
            q[2] <= heel.from || (q[a] - heel.at) * sign < -(q[2] - heel.from) * heel.lean
        });
    }
    let inside = |body: &str| -> Result<bool, PluginError> {
        let reply = run("inspect.classify_points", json!({"body": body, "points": points}))?;
        Ok(reply["results"].as_array().is_some_and(|r| r.iter().any(|x| x["class"] == "inside")))
    };
    // The region itself is in the insert it locks, if that is known; the other is tried.
    let (in_cavity, in_core) = match locks_top {
        Some(true) => (true, inside(m.core)?),
        Some(false) => (inside(m.cavity)?, true),
        None => (inside(m.cavity)?, inside(m.core)?),
    };
    let work = format!("Slider block {made}");
    let (pa, pb) = world_of(path.0, path.1);
    let shape = host::block(pa, pb, &work)?;
    let (ba, bb) = world_of(bmin, bmax);
    run("solid.box", json!({"length": bb[0] - ba[0], "width": bb[1] - ba[1], "height": bb[2] - ba[2], "corner": ba, "operation": "join", "targets": [shape]}))?;
    for &(w0, w1, from) in foot.iter().flat_map(|t| &t.slabs) {
        // Into the body and up into the tip, or the next box, so they join as one.
        let (mut lo, mut hi) = (path.0, path.1);
        let to = start + (end - start) * 0.25;
        lo[a] = from.min(to);
        hi[a] = from.max(to);
        (lo[2], hi[2]) = (w0, w1);
        if w1 >= path.0[2] - 1e-6 {
            hi[2] = (path.0[2] + path.1[2]) / 2.0;
        }
        let (fa, fb) = world_of(lo, hi);
        run("solid.box", json!({"length": fb[0] - fa[0], "width": fb[1] - fa[1], "height": fb[2] - fa[2], "corner": fa, "operation": "join", "targets": [shape]}))?;
    }
    let heel = if sunk {
        notes.push(format!("side action {made} has no heel: it lies under the parting, with none of the cavity insert beside it to wedge it shut: hold it with its cylinder, or a lock of its own"));
        None
    } else if !tall_enough {
        notes.push(format!("side action {made} has no heel: the parting rises nearly to its top where the heel would go (try a thicker wall or a flat parting)"));
        None
    } else if plan.moves.heel.is_none() && plan.pin_note.is_some() {
        notes.push(format!("side action {made} has no heel: the room outside the part is too short for one, which would cut into the slide's tip: make the wall thicker, or hold the slide shut with its cylinder or a lock of its own"));
        None
    } else if plan.moves.heel.is_none() {
        notes.push(format!("side action {made} has no heel: no room for one beside its angle pin (make the wall thicker)"));
        None
    } else {
        let tall = bmax[2] - w_par + 2.0;
        let mut hmin = [0.0; 3];
        let mut hmax = [0.0; 3];
        let x0 = end - sign * heel_w;
        hmin[a] = x0.min(x0 + sign * (heel_w + tall + 2.0));
        hmax[a] = x0.max(x0 + sign * (heel_w + tall + 2.0));
        hmin[c] = bmin[c] - 1.0;
        hmax[c] = bmax[c] + 1.0;
        hmin[2] = w_par;
        hmax[2] = w_par + 2.0 * tall;
        let (ha, hb) = world_of(hmin, hmax);
        let wedge = host::block(ha, hb, "Slider heel")?;
        // Turned about the line along the slide's width through the face's foot, so its face
        // leans back from the plastic going up.
        let mut pivot = [0.0; 3];
        pivot[a] = x0;
        pivot[c] = mid_c;
        pivot[2] = w_par;
        let turn = if a == 0 { -sign } else { sign } * lock;
        let mut along = [0.0; 3];
        along[c] = 1.0;
        run("solid.move", json!({
            "bodies": [wedge], "axis": f.world(along[0], along[1], along[2]), "angle": format!("{turn} deg"),
            "origin": f.world(pivot[0], pivot[1], pivot[2]), "translate": [0.0, 0.0, 0.0]
        }))?;
        host::cut(&shape, &[&wedge])?;
        Some(json!({"angle_deg": lock, "width_mm": r(heel_w), "from_height": r(w_par)}))
    };
    let other = if in_cavity && in_core { Some(host::copy(&shape, "Slider core block")?) } else { None };
    let cutter = host::copy(&shape, "Slider cutter")?;
    let (first, second) = match (in_cavity, in_core) {
        (true, true) => ((m.cavity, shape.clone()), Some((m.core, other.clone().unwrap_or_default()))),
        (true, false) => ((m.cavity, shape.clone()), None),
        _ => ((m.core, shape.clone()), None),
    };
    run("solid.combine", json!({"target": first.1, "tools": [first.0], "operation": "intersect", "keep_tools": true}))?;
    if let Some((insert, body)) = &second {
        run("solid.combine", json!({"target": body, "tools": [insert], "operation": "intersect", "keep_tools": true}))?;
    }
    // Out of both inserts (a cut that takes nothing only warns): a sliver the points missed
    // goes too.
    run("solid.combine", json!({"target": m.cavity, "tools": [&cutter], "operation": "cut", "keep_tools": true}))?;
    host::cut(m.core, &[&cutter])?;
    let mut pieces: Vec<String> = names_now()?
        .into_iter()
        .filter(|n| *n == shape || n.starts_with(&format!("{shape} (")) || n.starts_with("Slider core block"))
        .collect();
    pieces.retain(|n| *n != shape);
    if !pieces.is_empty() {
        run("solid.combine", json!({"target": shape, "tools": pieces, "operation": "join", "touching": "one_body"}))?;
    }
    // (Coloured with the others, in one step, once all are made.)
    let name = host::rename(&shape, &format!("Side action {made}"))?;
    let mut pin_reply = Value::Null;
    if let Some(n) = &plan.pin_note {
        notes.push(n.clone());
    } else {
        // It drives the slide only until its end is out of the slide's top.
        let driven = bmax[2] - w0.max(bmin[2]);
        if driven * tan < clears {
            let steeper = (clears / driven).atan().to_degrees().ceil();
            let or = if steeper <= MAX_PIN_ANGLE { format!(", or try a steeper angle pin (about {steeper}°)") } else { String::new() };
            notes.push(format!(
                "side action {made}'s angle pin leaves it once the mold is {} mm open, with the slide {} mm out, and it is clear of the part only at {} mm: pull it the rest of the way with a cylinder or a spring{or}",
                r(driven), r(driven * tan), r(clears)
            ));
        }
        let len = (top - w0) * (1.0 + tan * tan).sqrt();
        let mut base = p0;
        base[a] = at(w0);
        base[2] = w0;
        let mut dir = [0.0; 3];
        dir[a] = -sign * tan;
        dir[2] = 1.0;
        let n = (1.0 + tan * tan).sqrt();
        let axis = f.world(dir[0] / n, dir[1] / n, 1.0 / n);
        run("solid.cylinder", json!({
            "diameter": pin, "height": len, "base": f.world(base[0], base[1], base[2]), "axis": axis,
            "operation": "cut", "targets": [&name, m.cavity]
        }))?;
        pin_reply = json!({"diameter": pin, "angle_deg": o.pin_angle, "opening_mm": r(travel / tan), "at": f.world(base[0], base[1], base[2]).map(r), "axis": axis});
    }
    // With a mold base: room in the A and B plates for it to slide out into.
    let mut base_pocket = Value::Null;
    if let Some(p) = m.plates {
        let mut pmin = bmin;
        let mut pmax = bmax;
        if sign > 0.0 {
            pmin[a] = blk.max[a] - 0.5;
            pmax[a] = blk.max[a] + travel + 1.0;
        } else {
            pmax[a] = blk.min[a] + 0.5;
            pmin[a] = blk.min[a] - travel - 1.0;
        }
        for i in [c, 2] {
            pmin[i] -= 0.5;
            pmax[i] += 0.5;
        }
        let (qa, qb) = world_of(pmin, pmax);
        run("solid.box", json!({"length": qb[0] - qa[0], "width": qb[1] - qa[1], "height": qb[2] - qa[2], "corner": qa, "operation": "cut", "targets": [&p.a, &p.b]}))?;
        base_pocket = json!([qa, qb]);
    }
    let mut dir = [0.0; 3];
    dir[a] = sign;
    Ok(json!({
        "body": name, "kind": "slide",
        "from": match (in_cavity, in_core) { (true, true) => "both inserts", (true, false) => "cavity insert", _ => "core insert" },
        "cavity": k + 1, "pulls": f.world(dir[0], dir[1], dir[2]), "travel_mm": r(travel),
        "angle_pin": pin_reply, "heel": heel, "base_pocket": base_pocket, "near": near
    }))
}

/// How far a lifter's head reaches past its undercut, toward where it slides, for its rod.
fn lifter_reach(rod: f64) -> f64 {
    rod + 1.0
}

/// A way a lifter can slide the core out from under an undercut inside the part (`b`, on the part
/// as it is): along it, from the region's back to past its front by the region's width (and its
/// head's reach), nothing of the part at the region's heights. The way, and how far it slides.
fn lifter_way(local: &Mesh, b: &Bounds, tol: f64) -> Option<(Way, f64)> {
    Way::ALL
        .into_iter()
        .filter_map(|way| {
            let a = way.axis;
            let c = 1 - a;
            let travel = b.size(a) + 0.5;
            let rod = lifter_rod(b.size(c));
            let need = travel.max(lifter_reach(rod)) + 0.3;
            let along = Mesh {
                points: local.points.iter().map(|p| if a == 0 { [p[1], p[2], p[0]] } else { [p[0], p[2], p[1]] }).collect(),
                triangles: local.triangles.clone(),
                shift: [0.0; 3],
            };
            let cols = Columns::new(&along);
            // From the region's middle (its box, on the grid's columns, can graze the wall behind
            // it) on past its front.
            let (lo, hi) = if way.sign > 0.0 { (b.mid(a) + tol, b.max[a] + need) } else { (b.min[a] - need, b.mid(a) - tol) };
            let clear = (0..4).all(|i| {
                (0..4).all(|j| {
                    let x = b.min[c] + (b.max[c] - b.min[c]) * (i as f64 + 0.5) / 4.0;
                    let w = b.min[2] + (b.max[2] - b.min[2]) * (j as f64 + 0.5) / 4.0;
                    cols.runs(x, w).iter().all(|r| r.1 <= lo || r.0 >= hi)
                })
            });
            clear.then_some((way, travel))
        })
        .min_by(|x, y| x.1.total_cmp(&y.1))
}

/// A lifter's rod diameter for a head `across` wide.
fn lifter_rod(across: f64) -> f64 {
    across.clamp(2.0, 5.0)
}

/// The room (u, v) a lifter takes, seen along the pull: its head from the locked region `b` on
/// along `way`, as far as it slides (`travel`, or what the base's `stroke` gives if more), and
/// its rod leaning back to `bottom`. The sizes are [`lifter`]'s.
fn lifter_path(b: &Bounds, way: Way, travel: f64, stroke: f64, angle: f64, grow_c: f64, bottom: f64) -> ([f64; 2], [f64; 2]) {
    let (a, c) = (way.axis, 1 - way.axis);
    let tan = angle.to_radians().tan();
    let rod = lifter_rod(b.size(c) + 2.0 * grow_c);
    let ext = lifter_reach(rod);
    // Along the way it slides: the region's back, its front and the rod's back at the bottom.
    let (back, front) = if way.sign > 0.0 { (b.min[a], b.max[a]) } else { (-b.max[a], -b.min[a]) };
    let foot = front + ext / 2.0 - (b.max[2] - bottom) * tan - rod / 2.0 - 1.0;
    let (from, to) = (back.min(foot), front + ext + travel.max(stroke * tan));
    let (mut min, mut max) = ([0.0; 2], [0.0; 2]);
    (min[a], max[a]) = if way.sign > 0.0 { (from, to) } else { (-to, -from) };
    (min[c], max[c]) = (b.min[c] - grow_c, b.max[c] + grow_c);
    (min, max)
}

/// Cuts a lifter out of the core: a head round the locked region `b` (in the mold), reaching on
/// along `way` (the way it slides, in the mold), and a round rod from it down through the core's
/// bottom, leaning back from `way` by `angle` degrees, so pushing it up slides the head along
/// `way`. Its reply entry.
#[allow(clippy::too_many_arguments)]
fn lifter(o: &Options, k: usize, b: &Bounds, way: Way, travel: f64, angle: f64, cell: (f64, f64), reach_w: f64, blk: &Bounds, channels: &mut Vec<(f64, f64)>, plates: Option<&Plates>, core: &str, made: usize, notes: &mut Vec<String>) -> Result<Value, PluginError> {
    let f = o.frame;
    let (a, c) = (way.axis, 1 - way.axis);
    let grow_c = if c == 0 { cell.0 } else { cell.1 } / 2.0;
    let rod = lifter_rod(b.size(c) + 2.0 * grow_c);
    let ext = lifter_reach(rod);
    let mut min = [b.min[0], b.min[1], b.min[2]];
    let mut max = [b.max[0], b.max[1], b.max[2] + reach_w];
    min[c] -= grow_c;
    max[c] += grow_c;
    if way.sign > 0.0 {
        max[a] += ext;
    } else {
        min[a] -= ext;
    }
    // The rod: from the middle of the head's reach, down and back to the block's bottom.
    let tan = angle.to_radians().tan();
    let mut top = [0.0; 3];
    top[a] = if way.sign > 0.0 { max[a] - ext / 2.0 } else { min[a] + ext / 2.0 };
    top[c] = (min[c] + max[c]) / 2.0;
    top[2] = max[2];
    let drop = top[2] - (blk.min[2] - 1.0);
    let mut base = top;
    base[a] -= way.sign * drop * tan;
    base[2] = blk.min[2] - 1.0;
    if base[a] - rod < blk.min[a] || base[a] + rod > blk.max[a] {
        notes.push(format!("lifter {made}'s rod would leave the block's side: make the wall thicker"));
    }
    // A cooling channel (along u) it crosses would leak into the rod's hole: filled back in,
    // all but a millimetre at each end, before the rod is cut.
    let d = o.cooling.unwrap_or(0.0);
    let crossed: Vec<(f64, f64)> = channels
        .iter()
        .copied()
        .filter(|&(v, w)| {
            let rod_v = if a == 1 { top[1] - way.sign * (top[2] - w) * tan } else { top[1] };
            (rod_v - v).abs() < rod / 2.0 + d / 2.0 + 1.0
        })
        .collect();
    for &(v, w) in &crossed {
        run("solid.cylinder", json!({
            "diameter": d + 0.2, "height": blk.size(0) - 2.0, "base": f.world(blk.min[0] + 1.0, v, w), "axis": f.u_axis(),
            "operation": "join", "targets": [core]
        }))?;
        channels.retain(|c| *c != (v, w));
        notes.push(format!("the core's cooling channel crossing lifter {made}'s rod is filled in, so it can't leak into the rod's hole"));
    }
    let mut dir = [0.0; 3];
    dir[a] = way.sign * tan;
    dir[2] = 1.0;
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + 1.0).sqrt();
    let axis = f.world(dir[0] / len, dir[1] / len, 1.0 / len);
    let (pa, pb) = (f.world(min[0], min[1], min[2]), f.world(max[0], max[1], max[2]));
    let (wmin, wmax) = ([0, 1, 2].map(|i| pa[i].min(pb[i])), [0, 1, 2].map(|i| pa[i].max(pb[i])));
    let work = format!("Lifter block {made}");
    let lifter = host::block(wmin, wmax, &work)?;
    run("solid.cylinder", json!({
        "diameter": rod, "height": drop * len, "base": f.world(base[0], base[1], base[2]), "axis": axis,
        "operation": "join", "targets": [lifter]
    }))?;
    let cutter = host::copy(&lifter, "Lifter cutter")?;
    run("solid.combine", json!({"target": lifter, "tools": [core], "operation": "intersect", "keep_tools": true}))?;
    host::cut(core, &[&cutter])?;
    let pieces: Vec<String> = names_now()?.into_iter().filter(|n| *n == lifter || n.starts_with(&format!("{lifter} ("))).collect();
    if pieces.len() > 1 {
        run("solid.combine", json!({"target": lifter, "tools": &pieces[1..], "operation": "join", "touching": "one_body"}))?;
    }
    let name = host::rename(&lifter, &format!("Lifter {made}"))?;
    host::colour(&name, LIFTER_COLOUR)?;
    // With a mold base: the rod on down to the retainer plate, its end in a slot there it slides
    // along as the plates push it up.
    if let Some(p) = plates {
        let seat = p.plan.retainer_bottom + p.sizes.retainer - 5.0;
        let along = |w: f64| base[a] + way.sign * (w - base[2]) * tan;
        let mut start = base;
        start[a] = along(seat);
        start[2] = seat;
        run("solid.cylinder", json!({
            "diameter": rod, "height": (base[2] + 0.5 - seat) * len, "base": f.world(start[0], start[1], start[2]), "axis": axis,
            "operation": "join", "targets": [&name]
        }))?;
        let slide = p.sizes.stroke * tan;
        let mut smin = [0.0; 3];
        let mut smax = [0.0; 3];
        let (lo, hi) = if way.sign > 0.0 { (start[a] - rod / 2.0 - 1.0, start[a] + slide + rod / 2.0 + 1.0) } else { (start[a] - slide - rod / 2.0 - 1.0, start[a] + rod / 2.0 + 1.0) };
        smin[a] = lo;
        smax[a] = hi;
        smin[c] = start[c] - rod / 2.0 - 0.5;
        smax[c] = start[c] + rod / 2.0 + 0.5;
        smin[2] = seat;
        smax[2] = seat + 6.0;
        let (pa, pb) = (f.world(smin[0], smin[1], smin[2]), f.world(smax[0], smax[1], smax[2]));
        let (qa, qb) = ([0, 1, 2].map(|i| pa[i].min(pb[i])), [0, 1, 2].map(|i| pa[i].max(pb[i])));
        run("solid.box", json!({"length": qb[0] - qa[0], "width": qb[1] - qa[1], "height": qb[2] - qa[2], "corner": qa, "operation": "cut", "targets": [&p.retainer]}))?;
    }
    let mut d = [0.0; 3];
    d[a] = way.sign;
    let r = plan::round;
    Ok(json!({
        "body": name, "kind": "lifter", "from": "core insert", "cavity": k + 1,
        "slides": f.world(d[0], d[1], d[2]), "angle_deg": angle, "travel_mm": r(travel),
        "ejector_stroke_mm": r(travel / tan), "rod_diameter": r(rod),
        "rod": {"from": f.world(base[0], base[1], base[2]).map(r), "axis": axis},
        "near": f.world(b.mid(0), b.mid(1), b.mid(2)).map(r)
    }))
}

/// Builds the solid above a parting surface that follows `outline`, on the part where it is: a
/// loft through each ray's section (out to `far` from its middle, up to `top`), and a pin at the
/// middle. Its name.
fn splitter_of(f: Frame, outline: &Outline, far: f64, top: f64, progress: (f32, f32), label: &str) -> Result<String, PluginError> {
    let (cu, cv) = outline.centre;
    let mut sketches: Vec<Value> = Vec::with_capacity(outline.sections.len());
    for (k, s) in outline.sections.iter().enumerate() {
        step(progress.0 + progress.1 * k as f32 / outline.sections.len() as f32, "Building the parting surface")?;
        let reply = run("sketch.create", json!({
            "plane": {"origin": f.world(cu, cv, 0.0), "x_dir": f.world(s.angle.cos(), s.angle.sin(), 0.0), "y_dir": f.normal()},
            "name": format!("Parting section {label}{}", k + 1)
        }))?;
        let id = reply["sketch"].clone();
        run("sketch.line", json!({"points": outline.section(k, far, top), "closed": true}))?;
        run("sketch.finish", json!({}))?;
        sketches.push(id);
    }
    // Lofts through runs of the sections, joined: two halves, or, when SolidCraft's loft refuses a
    // half (its curves through the sections can double back or kink where the surface turns
    // sharply, round a hole or a thin wall), quarters, then eighths, whose shorter curves bend less. Inside
    // the part the surface runs through the middle of each column's material, which changes
    // smoothly from ray to ray, so the curves through the sections mostly stay smooth.
    let n = sketches.len();
    let mut made: Option<Vec<String>> = None;
    for runs in [2usize, 4, 8] {
        if n < 2 * runs {
            continue;
        }
        if runs > 2 {
            // The retries come out of the calls the run kept back: should that leave too few for
            // the rest, it ends with this, not SolidCraft's own message.
            host::limit_calls(invalid("parting", "the parting surface following this part's outline took more steps to build than SolidCraft lets one run make: choose the widest section (a flat parting) or a height instead"));
        }
        if let Ok(bodies) = parting_lofts(&sketches, runs, label)? {
            made = Some(bodies);
            break;
        }
    }
    let Some(bodies) = made else {
        return Err(invalid("parting", "SolidCraft's loft can't build a parting surface following this part's outline: choose the widest section (a flat parting) or a height instead"));
    };
    let a = bodies[0].clone();
    if host::attempt(json!({"type": "combine", "target": a, "tools": &bodies[1..], "operation": "join"}))?.is_err() {
        return Err(invalid("parting", "SolidCraft can't join the pieces of a parting surface following this part's outline: choose the widest section (a flat parting) or a height instead"));
    }
    // The pin, as a timeline step: where it meets the lofts' inner ends too closely for
    // SolidCraft's boolean (a hole in the part's middle, a tapped knob's), a pin a little thinner
    // or thicker is tried.
    let pin_bottom = outline.centre_height();
    let axis = match f.axis_name() {
        "X" => [1.0, 0.0, 0.0],
        "Y" => [0.0, 1.0, 0.0],
        _ => [0.0, 0.0, 1.0],
    };
    for times in [2.4, 2.1, 2.8] {
        let pin = json!({
            "type": "cylinder", "axis": axis, "base": f.world(cu, cv, pin_bottom), "height": format!("{} mm", top - pin_bottom),
            "radius": format!("{} mm", times * outline.r0 / 2.0), "operation": "join", "participants": [a]
        });
        if host::attempt(pin)?.is_ok() {
            return Ok(a);
        }
    }
    Err(invalid("parting", "SolidCraft can't build the middle of a parting surface following this part's outline: choose the widest section (a flat parting) or a height instead"))
}

/// Lofts the parting sections in `runs` runs round the outline (each starting where the last ends,
/// the last back to the first), each as a timeline step that may be refused. The bodies, or why one
/// was refused (the ones made before it are taken back).
fn parting_lofts(sketches: &[Value], runs: usize, label: &str) -> Result<Result<Vec<String>, String>, PluginError> {
    let n = sketches.len();
    let mut steps = Vec::with_capacity(runs);
    let mut bodies = Vec::with_capacity(runs);
    for r in 0..runs {
        let (from, to) = (r * n / runs, (r + 1) * n / runs);
        let sections: Vec<Value> = (from..=to).map(|k| json!({"sketch": sketches[k % n], "profiles": {"type": "all"}})).collect();
        // Named apart from every other part's (a family mold lofts one surface for each part).
        let name = format!("Parting solid {label}{}", r + 1);
        match host::attempt(json!({"type": "loft", "sections": sections, "operation": "new_body", "body_names": [name]}))? {
            Ok(m) => {
                steps.push(m.feature);
                bodies.push(name);
            }
            Err(why) => {
                host::take_back(&steps)?;
                return Ok(Err(why));
            }
        }
    }
    Ok(Ok(bodies))
}

/// A step of the split along a parting surface that follows the outline, as a timeline step: where
/// SolidCraft's boolean refuses the surface against the block (it can run through the part's edges
/// too closely), the run is refused with the fix rather than ended with SolidCraft's error.
fn split_step(feature: Value) -> Result<(), PluginError> {
    match host::attempt(feature)? {
        Ok(_) => Ok(()),
        Err(_) => Err(invalid("parting", "SolidCraft can't split the block along a parting surface following this part's outline: choose the widest section (a flat parting) or a height instead")),
    }
}

/// Splits the block along a parting surface that follows the outline. One cavity: the solid
/// above its surface. Several: each part's, placed in each of its cavities' pockets (`pockets`,
/// one per slot), and the rest of the block level at `level`. Keeps the block's material inside
/// it as the cavity insert, the rest as the core. (cavity, core) names.
fn split_follow(mold: &str, f: Frame, outlines: &[Outline], slots: &[Slot], pockets: &[Bounds], level: f64, blk: &Bounds) -> Result<Split, PluginError> {
    // High enough that a piece raised or lowered to its place still reaches over the block.
    let top = blk.max[2] + 1.0 + slots.iter().map(|s| s.dw.abs()).fold(0.0f64, f64::max);
    let corners = [(blk.min[0], blk.min[1]), (blk.min[0], blk.max[1]), (blk.max[0], blk.min[1]), (blk.max[0], blk.max[1])];
    // Out past the block's farthest corner from the part's middle (the block need not be centred
    // on it: a press frame is centred on the sprue), and, with several cavities, from wherever
    // each copy goes.
    let shift = if pockets.is_empty() { 0.0 } else { slots.iter().map(|s| s.by.0.hypot(s.by.1)).fold(0.0f64, f64::max) };
    let far = |o: &Outline| corners.iter().map(|&(u, v)| (u - o.centre.0).hypot(v - o.centre.1)).fold(0.0f64, f64::max) + shift + 5.0;
    let splitter = if pockets.is_empty() {
        splitter_of(f, &outlines[0], far(&outlines[0]), top, (0.6, 0.2), "")?
    } else {
        // Each cavity's piece, cut to its pocket; the rest of the block level.
        let box_of = |b: &Bounds, name: &str| {
            let (p, q) = (f.world(b.min[0], b.min[1], blk.min[2] - 2.0), f.world(b.max[0], b.max[1], top + 1.0));
            host::block([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])), name)
        };
        let mut boxes = Vec::new();
        let mut pieces = Vec::new();
        let used: Vec<usize> = (0..outlines.len()).filter(|p| slots.iter().any(|s| s.part == *p)).collect();
        for (i, &p) in used.iter().enumerate() {
            let share = 0.2 / used.len() as f32;
            let a = splitter_of(f, &outlines[p], far(&outlines[p]), top, (0.6 + share * i as f32, share), &if used.len() > 1 { format!("{}.", p + 1) } else { String::new() })?;
            let mine: Vec<usize> = (0..slots.len()).filter(|&k| slots[k].part == p).collect();
            for (j, &k) in mine.iter().enumerate() {
                let piece = if j + 1 == mine.len() {
                    moved(&[&a], f, &slots[k], None)?;
                    a.clone()
                } else {
                    moved(&[&a], f, &slots[k], Some("Parting piece"))?.unwrap_or_default()
                };
                let pocket = box_of(&pockets[k], "Pocket")?;
                split_step(json!({"type": "combine", "target": piece, "tools": [pocket], "operation": "intersect", "keep_tools": true}))?;
                boxes.push(pocket);
                pieces.push(piece);
            }
        }
        let flat = {
            let (p, q) = (f.world(blk.min[0] - 1.0, blk.min[1] - 1.0, level), f.world(blk.max[0] + 1.0, blk.max[1] + 1.0, top + 1.0));
            host::block([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])), "Parting level")?
        };
        host::cut(&flat, &boxes.iter().map(String::as_str).collect::<Vec<_>>())?;
        split_step(json!({"type": "combine", "target": flat, "tools": pieces, "operation": "join", "touching": "one_body"}))?;
        flat
    };
    // A trial split first: where the surface, read between two rays, crosses a corner of open
    // space inside the part, it leaves a sliver of one side under the part, cut off from the rest
    // of that side: it belongs to the other side, which is all round it. If there are any, the
    // splitter is reshaped (cavity-side slivers cut out of it, core-side ones joined to it) and
    // the block split again, so each insert comes out in one piece and is built by its own steps.
    // Working names are never final ones: SolidCraft misnames a body renamed to the name of one
    // that a later step took away (it comes out "Body1").
    // The splitter was built from section sketches and lofts, which would clutter the design (and
    // a plugin's sketches can't be hidden): make it a plain solid first, which takes them with it.
    // Nothing else is built from them, so the inserts keep their own steps.
    run("body.remove_history", json!({"body": splitter}))?;
    let (cavity_pieces, core_pieces) = trial(mold, &splitter)?;
    let (cavity, core) = if cavity_pieces.len() == 1 && core_pieces.len() == 1 {
        run("solid.remove", json!({"bodies": [mold, &splitter]}))?;
        (cavity_pieces[0].clone(), core_pieces[0].clone())
    } else {
        if cavity_pieces.len() > 1 {
            split_step(json!({"type": "combine", "target": splitter, "tools": &cavity_pieces[1..], "operation": "cut"}))?;
        }
        if core_pieces.len() > 1 {
            split_step(json!({"type": "combine", "target": splitter, "tools": &core_pieces[1..], "operation": "join", "touching": "one_body"}))?;
        }
        run("solid.remove", json!({"bodies": [&cavity_pieces[0], &core_pieces[0]]}))?;
        let cavity = host::copy(mold, "Cavity side")?;
        split_step(json!({"type": "combine", "target": cavity, "tools": [splitter], "operation": "intersect", "keep_tools": true}))?;
        split_step(json!({"type": "combine", "target": mold, "tools": [splitter], "operation": "cut"}))?;
        // Reshaped, the splitter can still leave a piece of one side shut in by the part (where
        // the surface runs through a hole in the part's side, #59): loose steel that nothing
        // holds. Refused, with where it is.
        loose_pieces(&[&cavity, mold])?;
        (cavity, mold.to_string())
    };
    Ok(Split { cavity, core })
}

/// Each of `sides` in one piece again after the side actions: its largest piece keeps (or takes
/// back) its name; each other piece goes to the side action among `moving` it touches; specks
/// are removed; a piece touching none is refused, with where it is.
fn loose_into(sides: &[&str], moving: &[&str]) -> Result<(), PluginError> {
    let all = run("inspect.measure", json!({}))?;
    let bodies: Vec<&Value> = all["bodies"].as_array().into_iter().flatten().collect();
    let bbox = |b: &Value| -> ([f64; 3], [f64; 3]) {
        let at = |k: &str| [0, 1, 2].map(|i| b["bbox"][k][i].as_f64().unwrap_or(0.0));
        (at("min"), at("max"))
    };
    let mut specks: Vec<String> = Vec::new();
    let mut count = 0;
    for side in sides {
        let mut pieces: Vec<&&Value> = bodies
            .iter()
            .filter(|b| b["name"].as_str().is_some_and(|n| n == *side || n.starts_with(&format!("{side} ("))))
            .collect();
        if pieces.len() < 2 {
            continue;
        }
        pieces.sort_by(|a, b| b["volume_mm3"].as_f64().unwrap_or(0.0).total_cmp(&a["volume_mm3"].as_f64().unwrap_or(0.0)));
        // Working names first: a body renamed to a name that a join took away comes out "Body1".
        let mut taken: Vec<(String, f64, [f64; 3], [f64; 3])> = Vec::new();
        for b in &pieces[1..] {
            let name = b["name"].as_str().unwrap_or_default();
            let volume = b["volume_mm3"].as_f64().unwrap_or(0.0);
            let (lo, hi) = bbox(b);
            count += 1;
            let working = host::rename(name, &format!("Loose piece {count}"))?;
            taken.push((working, volume, lo, hi));
        }
        let main = pieces[0]["name"].as_str().unwrap_or_default();
        if main != *side {
            host::rename(main, side)?;
        }
        for (name, volume, lo, hi) in taken {
            if volume < layout::DEBRIS_MM3 {
                specks.push(name);
                continue;
            }
            let touches = |m: &&&str| {
                bodies.iter().find(|x| x["name"].as_str() == Some(**m)).is_some_and(|x| {
                    let (a, c) = bbox(x);
                    (0..3).all(|i| a[i] <= hi[i] + 0.01 && lo[i] <= c[i] + 0.01)
                })
            };
            match moving.iter().find(touches) {
                Some(m) => {
                    run("solid.combine", json!({"target": m, "tools": [name], "operation": "join"}))?;
                }
                None => {
                    let c = [0, 1, 2].map(|i| (lo[i] + hi[i]) / 2.0);
                    return Err(PluginError::Unsupported(format!(
                        "the side actions leave a loose piece of mold ({} mm³) near ({}, {}, {}) that nothing would hold: try a flat parting at another height, or turn off Side actions and make that part of the mold by hand",
                        plan::round(volume),
                        plan::round(c[0]),
                        plan::round(c[1]),
                        plan::round(c[2])
                    )));
                }
            }
        }
    }
    if !specks.is_empty() {
        run("solid.remove", json!({"bodies": specks}))?;
    }
    Ok(())
}

/// Refuses pieces of `sides` (bodies named `<side> (n)`, which a cut or intersection that leaves
/// a side in several pieces makes) bigger than a speck, saying where the first is; specks go.
fn loose_pieces(sides: &[&str]) -> Result<(), PluginError> {
    let all = run("inspect.measure", json!({}))?;
    let mut specks: Vec<String> = Vec::new();
    let mut loose: Option<([f64; 3], f64)> = None;
    for b in all["bodies"].as_array().into_iter().flatten() {
        let Some(name) = b["name"].as_str() else { continue };
        if !sides.iter().any(|s| name.starts_with(&format!("{s} ("))) {
            continue;
        }
        let volume = b["volume_mm3"].as_f64().unwrap_or(0.0);
        if volume < layout::DEBRIS_MM3 {
            specks.push(name.to_string());
            continue;
        }
        let at = |k: &str| -> [f64; 3] {
            let v = &b["bbox"][k];
            [0, 1, 2].map(|i| v[i].as_f64().unwrap_or(0.0))
        };
        let (lo, hi) = (at("min"), at("max"));
        if loose.is_none_or(|(_, v)| volume > v) {
            loose = Some(([0, 1, 2].map(|i| (lo[i] + hi[i]) / 2.0), volume));
        }
    }
    if let Some((c, volume)) = loose {
        return Err(invalid(
            "parting",
            format!(
                "the parting surface that follows the outline runs through a hole in the part's side near ({}, {}, {}) and leaves a loose piece of mold there ({} mm³) that nothing would hold: choose a flat parting: the widest section, or a height through the middle of the hole",
                plan::round(c[0]),
                plan::round(c[1]),
                plan::round(c[2]),
                plan::round(volume)
            ),
        ));
    }
    if !specks.is_empty() {
        run("solid.remove", json!({"bodies": specks}))?;
    }
    Ok(())
}

/// Splits copies of the block by the splitter (which it keeps): the cavity side's pieces and the
/// core side's, each largest first.
fn trial(mold: &str, splitter: &str) -> Result<(Vec<String>, Vec<String>), PluginError> {
    let before: Vec<String> = names_now()?;
    let up = host::copy(mold, "Trial cavity side")?;
    split_step(json!({"type": "combine", "target": up, "tools": [splitter], "operation": "intersect", "keep_tools": true}))?;
    let down = host::copy(mold, "Trial core side")?;
    split_step(json!({"type": "combine", "target": down, "tools": [splitter], "operation": "cut", "keep_tools": true}))?;
    let pieces = run("inspect.measure", json!({"summary": true}))?;
    let new: Vec<(String, f64)> = pieces["bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| Some((b["name"].as_str()?.to_string(), b["volume_mm3"].as_f64().unwrap_or(0.0))))
        .filter(|(n, _)| !before.contains(n))
        .collect();
    let side = |prefix: &str| {
        let mut v: Vec<(String, f64)> = new.iter().filter(|(n, _)| n == prefix || n.starts_with(&format!("{prefix} ("))).cloned().collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v
    };
    // Specks the kernel leaves where the splitter's pieces meet (a few thousandths of a cubic
    // millimetre) are not slivers to reshape the splitter for: joining them back fails on edges
    // a hair apart and ends the run. Take them away; the largest piece of a side is always kept.
    let (mut ups, mut downs) = (side(&up), side(&down));
    let mut specks: Vec<String> = Vec::new();
    for v in [&mut ups, &mut downs] {
        let mut i = 1;
        while i < v.len() {
            if v[i].1 < layout::DEBRIS_MM3 {
                specks.push(v.remove(i).0);
            } else {
                i += 1;
            }
        }
    }
    if !specks.is_empty() {
        run("solid.remove", json!({"bodies": specks}))?;
    }
    let (ups, downs): (Vec<String>, Vec<String>) = (ups.into_iter().map(|x| x.0).collect(), downs.into_iter().map(|x| x.0).collect());
    if ups.is_empty() || downs.is_empty() {
        return Err(PluginError::Trap("the split left no core or no cavity insert".into()));
    }
    Ok((ups, downs))
}

/// The block split in two.
struct Split {
    cavity: String,
    core: String,
}

fn names_now() -> Result<Vec<String>, PluginError> {
    let m = run("inspect.measure", json!({"names_only": true}))?;
    Ok(m["bodies"].as_array().into_iter().flatten().filter_map(|b| b["name"].as_str().or_else(|| b.as_str()).map(str::to_string)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lifters_path_is_its_head_as_far_as_it_slides_and_its_rod_leaning_back() {
        // A bead 20 long and 1.2 deep on a wall at +v, its lifter sliding to -v.
        let b = Bounds { min: [-10.0, 11.8, 0.0], max: [10.0, 13.0, 2.5] };
        let to = |sign, stroke, bottom| lifter_path(&b, Way { axis: 1, sign }, 1.7, stroke, 45.0, 0.5, bottom);
        // Rod 5, head 6 past the bead, slides 1.7; the rod's middle 3 past the bead, straight up.
        let (min, max) = to(-1.0, 0.0, 2.5);
        assert!((min[0], max) == (-10.5, [10.5, 13.0]) && (min[1] - 4.1).abs() < 1e-9, "{min:?} {max:?}");
        // Ten lower, at 45°, the rod is ten further back: to 8.8 + 10 + 2.5, and 1 more.
        let (min, max) = to(-1.0, 0.0, -7.5);
        assert!((min[1] - 4.1).abs() < 1e-9 && (max[1] - 22.3).abs() < 1e-9, "{min:?} {max:?}");
        // The other way it is the mirror image; a longer stroke slides it further.
        let (min, max) = to(1.0, 9.0, -7.5);
        assert!((min[1] - 2.5).abs() < 1e-9 && (max[1] - 28.0).abs() < 1e-9, "{min:?} {max:?}");
    }
}
