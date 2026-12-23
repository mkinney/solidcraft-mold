//! The small-press mold: two plain blocks for a hand or bench press, split flat, with the part cut
//! out of them (#12).
//!
//! 1. copy the part (grown by the shrink), find the flat parting with the casting mold's own
//!    search, and refuse a part that would lock in a block (no slides here);
//! 2. lay it out ([`layout`], numbers only): from the gate's side a round sprue in from the end of
//!    the blocks, a round runner and one gate, all on the parting; a vent opposite; two pins and
//!    two pry slots;
//! 3. join the feed to the cavity, so its volume is the shot, and cut that from one block;
//!    Before that cut, blocks or a shot too big for the press are refused ([`fit`]);
//! 4. split it, then cut the vent, slots and holes and add the pins;
//! 5. read the finished blocks back ([`read_back`]).
//!
//! In the layout `s` runs from the gate's side into the part, `t` across it (both on the parting)
//! and `w` along the pull.

use crate::casting::{self, flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::invalid;
use crate::layout::Way;
use crate::mesh::{Columns, Mesh};
use crate::plan::{self, Bounds, Frame, MIN_MATERIAL, Parting, Undercut};
use crate::survey::Survey;
use serde_json::{Value, json};
use std::f64::consts::PI;

const GRID: usize = 48;
/// How finely (mm) the finished blocks' triangles are read; what they show is confirmed exactly.
const READ_BACK: f64 = 0.5;
/// How far the gate and the vent run on into the cavity, so they open into it.
const POKE: f64 = 0.5;
/// How near the part's box its skin counts as on it: the difference is the triangles'.
const LEVEL: f64 = 0.1;
/// How far one piece of the feed starts inside the one before it.
const INTO: f64 = 0.5;
/// How far cuts run on past the outside of the blocks.
const PAST: f64 = 1.0;
/// From a block's corner to its pry slot.
const CORNER: f64 = 3.0;
/// The room left past a pin's end in its hole.
const PIN_END: f64 = 0.5;

#[derive(Clone, Debug)]
pub struct Sizes {
    pub wall: f64,
    pub sprue: (f64, f64),
    pub runner: (f64, f64),
    /// Width, depth, length.
    pub gate: [f64; 3],
    pub vent: (f64, f64),
    /// Diameter, length, clearance all round.
    pub pin: [f64; 3],
    /// Width along the block's side, depth into it, height.
    pub pry: [f64; 3],
}

#[derive(Clone, Debug)]
pub struct Options {
    bodies: Vec<String>,
    frame: Frame,
    parting: Parting,
    shrink: f64,
    gate_way: Way,
    sizes: Sizes,
    /// Along the sprue, across it, along the pull (mm), and the shot (cm³); 0 is not given.
    press: [f64; 4],
    draft: f64,
    show_draft: bool,
    hide_part: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let frame = casting::frame(p)?;
        let choice = p.get("parting").and_then(Value::as_str).unwrap_or("widest");
        if choice == "face" {
            return Err(invalid("parting", "this tool parts at the widest section, halfway, or at a height: give the face's height"));
        }
        let clearance = num(p, "pin_clearance", 0.05);
        if !(0.01..=1.0).contains(&clearance) {
            return Err(invalid("pin_clearance", "must be between 0.01 and 1 mm"));
        }
        let mut press = [0.0; 4];
        for (x, k) in press.iter_mut().zip(["press_length", "press_width", "press_thickness", "press_shot"]) {
            *x = num(p, k, 0.0);
            if !(x.is_finite() && *x >= 0.0) {
                return Err(invalid(k, "must be 0 (not given) or more"));
            }
        }
        Ok(Options {
            bodies: host::picked_bodies(p, "body")?,
            frame,
            parting: casting::flat_parting(p, choice)?.0,
            shrink: casting::shrink(p, 0.0)?,
            gate_way: gate_way(p.get("gate_side").and_then(Value::as_str).unwrap_or("auto"), frame).map_err(|e| invalid("gate_side", e))?,
            sizes: Sizes {
                wall: positive(p, "wall", 12.0)?,
                sprue: (positive(p, "sprue_diameter", 6.0)?, positive(p, "sprue_length", 12.0)?),
                runner: (positive(p, "runner_diameter", 3.0)?, positive(p, "runner_length", 8.0)?),
                gate: [positive(p, "gate_width", 1.0)?, positive(p, "gate_depth", 1.0)?, positive(p, "gate_length", 1.0)?],
                vent: (positive(p, "vent_width", 1.5)?, positive(p, "vent_depth", 0.02)?),
                pin: [positive(p, "pin_diameter", 5.0)?, positive(p, "pin_length", 5.0)?, clearance],
                pry: [positive(p, "pry_width", 12.0)?, positive(p, "pry_depth", 3.0)?, positive(p, "pry_height", 1.5)?],
            },
            press,
            draft: num(p, "draft_angle", 1.0).clamp(0.0, 30.0),
            show_draft: flag(p, "show_draft", false),
            hide_part: flag(p, "hide_part", true),
        })
    }
}

/// The gate's side, as a way across the pull.
fn gate_way(side: &str, f: Frame) -> Result<Way, String> {
    if side == "auto" {
        return Ok(Way { axis: 0, sign: -1.0 });
    }
    let world = ["-X", "+X", "-Y", "+Y", "-Z", "+Z"].iter().position(|x| *x == side).ok_or(format!("`{side}` is not a side"))?;
    let mut p = [0.0; 3];
    p[world / 2] = if world % 2 == 0 { -1.0 } else { 1.0 };
    let l = f.local(p);
    match (l[0] != 0.0, l[1] != 0.0) {
        (true, _) => Ok(Way { axis: 0, sign: l[0] }),
        (_, true) => Ok(Way { axis: 1, sign: l[1] }),
        _ => Err(format!("the gate goes in from a side across the opening direction ({}): not {side}", f.axis_name())),
    }
}

/// (u, v) of a place `s` in from the gate's side and `t` across.
fn at(way: Way, s: f64, t: f64) -> (f64, f64) {
    if way.axis == 0 { (-way.sign * s, t) } else { (t, -way.sign * s) }
}

/// A box on the parting, in (s, t).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    s: (f64, f64),
    t: (f64, f64),
}

impl Rect {
    fn round(c: (f64, f64), d: f64) -> Rect {
        Rect { s: (c.0 - d / 2.0, c.0 + d / 2.0), t: (c.1 - d / 2.0, c.1 + d / 2.0) }
    }
    /// The gap between two boxes, below 0 where they overlap.
    fn gap(&self, o: &Rect) -> f64 {
        let (a, b) = ((o.s.0 - self.s.1).max(self.s.0 - o.s.1), (o.t.0 - self.t.1).max(self.t.0 - o.t.1));
        if a > 0.0 && b > 0.0 { a.hypot(b) } else { a.max(b) }
    }
}

/// Where the gate or the vent meets the part: the part's nearest and farthest skin over its
/// width and depth, how far in it runs, and which block it is cut in.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seat {
    near: f64,
    far: f64,
    stop: f64,
    top: bool,
}

/// The part's material along lines from the gate's side (`mesh` in the frame).
fn lines(mesh: &Mesh, way: Way) -> Mesh {
    let turn = |p: &[f64; 3]| if way.axis == 0 { [p[1], p[2], -way.sign * p[0]] } else { [p[0], p[2], -way.sign * p[1]] };
    Mesh { points: mesh.points.iter().map(turn).collect(), triangles: mesh.triangles.clone(), shift: [0.0; 3] }
}

/// Finds a [`Seat`] at `t` on the parting `h` for a cut `width` wide and `depth` deep, in the top
/// block or else the bottom one: the part has to stand behind all of it, and a little over it.
/// `end` looks at the part's far side, for the vent.
fn seat(columns: &Columns, t: f64, h: f64, width: f64, depth: f64, end: bool, prefer_top: bool) -> Option<Seat> {
    [prefer_top, !prefer_top].into_iter().find_map(|top| {
        let sg = if top { 1.0 } else { -1.0 };
        let (mut lo, mut hi, mut stop) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY);
        for a in [-0.49, 0.0, 0.49] {
            for b in [0.05 * depth, 0.5 * depth, depth + 0.05] {
                let runs = columns.runs(t + a * width, h + sg * b);
                // Seen from outside, whichever end it is.
                let (skin, back) = if end { runs.last().map(|r| (-r.1, -r.0))? } else { *runs.first()? };
                (lo, hi, stop) = (lo.min(skin), hi.max(skin), stop.min(back));
            }
        }
        (stop > hi).then(|| {
            let stop = (hi + POKE).min((hi + stop) / 2.0);
            let sign = if end { -1.0 } else { 1.0 };
            Seat { near: sign * lo, far: sign * hi, stop: sign * stop, top }
        })
    })
}

#[derive(Clone, Debug, PartialEq)]
struct Layout {
    blocks: Rect,
    /// The blocks' outsides along the pull.
    w: (f64, f64),
    h: f64,
    /// The middle of the feed and the vent, across.
    t: f64,
    sprue_end: f64,
    runner_end: f64,
    gate: Rect,
    vent: Rect,
    pins: [(f64, f64); 2],
    pry: [Rect; 2],
}

/// Lays the blocks out round the part's box, or says which size to change, and to what.
fn layout(z: &Sizes, part: Rect, w: (f64, f64), h: f64, t: f64, gate: Seat, vent: Seat) -> Result<Layout, (&'static str, String)> {
    let r = plan::round;
    let [pin, pin_length, clearance] = z.pin;
    let hole = pin + 2.0 * clearance;
    if z.runner.0 >= z.sprue.0 {
        return Err(("runner_diameter", format!("the runner must be thinner than the sprue ({} mm)", r(z.sprue.0))));
    }
    if (z.gate[0] / 2.0).hypot(z.gate[1]) >= z.runner.0 / 2.0 {
        return Err(("gate_width", format!("a {} x {} mm gate does not fit in half of a {} mm runner: make the gate smaller or the runner thicker", r(z.gate[0]), r(z.gate[1]), r(z.runner.0))));
    }
    if z.runner.1 < 2.0 * INTO || z.sprue.1 < 2.0 * INTO {
        return Err(("runner_length", format!("the sprue and the runner must each be at least {} mm long", 2.0 * INTO)));
    }
    for (need, what) in [
        (hole + 2.0 * MIN_MATERIAL, "the pin holes"),
        (pin_length + PIN_END + MIN_MATERIAL, "the pins' length"),
        (z.sprue.0 / 2.0 + MIN_MATERIAL, "the sprue"),
        (z.pry[1] + MIN_MATERIAL, "the pry slots' depth"),
        (z.pry[2] / 2.0 + MIN_MATERIAL, "the pry slots' height"),
    ] {
        if z.wall + 1e-9 < need {
            return Err(("wall", format!("{} mm of metal round the part is too thin for {what}: make it at least {} mm, or make them smaller", r(z.wall), r(need))));
        }
    }
    let runner_end = gate.near - z.gate[2];
    let sprue_end = runner_end - z.runner.1;
    let blocks = Rect { s: ((sprue_end - z.sprue.1).min(part.s.0 - z.wall), part.s.1 + z.wall), t: (part.t.0 - z.wall, part.t.1 + z.wall) };
    let half = z.wall / 2.0;
    // Opposite corners, the one by the sprue two diameters further in: turned half round with
    // the blocks' sides level, a pin meets flat metal.
    let pins = [(blocks.s.1 - half, blocks.t.0 + half), (blocks.s.0 + half + 2.0 * pin, blocks.t.1 - half)];
    // The other two corners.
    let pry = [
        Rect { s: (blocks.s.1 - CORNER - z.pry[0], blocks.s.1 - CORNER), t: (blocks.t.1 - z.pry[1], blocks.t.1) },
        Rect { s: (blocks.s.0 + CORNER, blocks.s.0 + CORNER + z.pry[0]), t: (blocks.t.0, blocks.t.0 + z.pry[1]) },
    ];
    let feed = Rect { s: (blocks.s.0, runner_end), t: (t - z.sprue.0 / 2.0, t + z.sprue.0 / 2.0) };
    let band = |x: f64| (t - x / 2.0, t + x / 2.0);
    let out = Layout {
        blocks,
        w: (w.0 - z.wall, w.1 + z.wall),
        h,
        t,
        sprue_end,
        runner_end,
        gate: Rect { s: (runner_end - INTO, gate.stop), t: band(z.gate[0]) },
        vent: Rect { s: (vent.stop, blocks.s.1), t: band(z.vent.0) },
        pins,
        pry,
    };
    let holes = pins.map(|p| Rect::round(p, hole));
    let fixed = [("part", part), ("sprue", feed), ("vent", out.vent)];
    let mut pairs = vec![("pins", "each other", holes[0].gap(&holes[1]))];
    for (what, x) in fixed {
        pairs.extend(holes.iter().map(|p| ("pins", what, p.gap(&x))));
        pairs.extend(pry.iter().map(|p| ("pry slots", what, p.gap(&x))));
    }
    pairs.extend(holes.iter().flat_map(|p| pry.iter().map(|q| ("pry slots", "pins", p.gap(q)))));
    if let Some((a, b, _)) = pairs.iter().find(|x| x.2 < MIN_MATERIAL - 1e-9) {
        return Err(("wall", format!("the {a} would come within {MIN_MATERIAL} mm of {}{b}: put more metal round the part, or make the {a} smaller", if *b == "each other" { "" } else { "the " })));
    }
    if let Some((deg, slot)) = closes_turned(&out, z) {
        let turned = |what: &str| format!("turned {deg}° the pins would go in {what}, so the blocks could close the wrong way");
        return Err(match slot {
            None => ("pin_diameter", format!("{}: make the pins thinner", turned("their holes"))),
            Some((what, depth)) => ("pin_length", format!("{}: make the pins at least {} mm long", turned(what), r(depth + MIN_MATERIAL))),
        });
    }
    Ok(out)
}

/// An opening in the top block's parting face, and how deep it goes.
type Opening = (&'static str, f64);

/// The turn about the pull (degrees) at which the blocks would close wrongly with their sides
/// level, or stand open too little to notice: no pin meets flat metal, each one at least touching
/// a hole, or a pry slot or the sprue nearly as deep as the pin is long (the one given back). The
/// part is a whole wall in, out of the pins' reach, and the vent is far too shallow for a pin.
fn closes_turned(l: &Layout, z: &Sizes) -> Option<(u32, Option<Opening>)> {
    let [pin, pin_length, clearance] = z.pin;
    let c = ((l.blocks.s.0 + l.blocks.s.1) / 2.0, (l.blocks.t.0 + l.blocks.t.1) / 2.0);
    let square = ((l.blocks.s.1 - l.blocks.s.0) - (l.blocks.t.1 - l.blocks.t.0)).abs() < 0.5;
    let turn = |deg: u32, p: (f64, f64)| {
        let (x, y) = (p.0 - c.0, p.1 - c.1);
        let (x, y) = match deg {
            90 => (-y, x),
            180 => (-x, -y),
            _ => (y, -x),
        };
        (c.0 + x, c.1 + y)
    };
    let radius = z.sprue.0 / 2.0;
    let feed = Rect { s: (l.blocks.s.0, l.runner_end), t: (l.t - radius, l.t + radius) };
    let pry = ("the pry slots", z.pry[2] / 2.0);
    let openings = [(l.pry[0], pry), (l.pry[1], pry), (feed, ("the sprue", radius))];
    // None: the pin meets metal. Some(None): it goes in a hole.
    let enters = |q: (f64, f64)| -> Option<Option<Opening>> {
        if l.pins.iter().any(|&o| (q.0 - o.0).hypot(q.1 - o.1) < pin + 2.0 * clearance) {
            return Some(None);
        }
        let over = |x: &&(Rect, Opening)| Rect::round(q, 0.0).gap(&x.0) < pin / 2.0 && pin_length - x.1.1 < MIN_MATERIAL - 1e-9;
        openings.iter().find(over).map(|x| Some(x.1))
    };
    [90, 180, 270].into_iter().filter(|d| square || *d == 180).find_map(|d| {
        let (a, b) = (enters(turn(d, l.pins[0]))?, enters(turn(d, l.pins[1]))?);
        Some((d, a.or(b)))
    })
}

/// The mold against the press the user typed: each size with its limit, whether all fit (`null`
/// when something was not given), and a note of what was not given. What does not fit is refused,
/// with every number that is too big and what to change.
fn fit(sizes: [f64; 3], shot_cm3: f64, press: [f64; 4]) -> Result<(Value, Vec<String>), (&'static str, String)> {
    let r = plan::round;
    let rows = [
        ("length", "press_length", "the blocks' length along the sprue", sizes[0], "mm", "a shorter sprue or runner, less metal round the part, or another gate side"),
        ("width", "press_width", "the blocks' width across the sprue", sizes[1], "mm", "less metal round the part, or another gate side"),
        ("thickness", "press_thickness", "the closed blocks' thickness along the pull", sizes[2], "mm", "less metal round the part, or another Opens along"),
        ("shot", "press_shot", "the shot (part, runner, gate and sprue)", shot_cm3, "cm³", "a shorter or thinner sprue and runner"),
    ];
    let mut out = serde_json::Map::new();
    let (mut bad, mut missing) = (Vec::new(), Vec::new());
    for ((key, field, what, mold, unit, fix), &limit) in rows.into_iter().zip(&press) {
        let given = limit > 0.0;
        if !given {
            missing.push(key);
        } else if mold > limit + 1e-6 {
            bad.push((field, format!("{what} is {} {unit}, more than the {} {unit} you gave (try {fix})", r(mold), r(limit))));
        }
        out.insert(key.into(), json!({"mold": r(mold), "press": given.then_some(limit), "unit": unit, "fits": given.then_some(true)}));
    }
    if let Some(&(field, _)) = bad.first() {
        let all: Vec<_> = bad.into_iter().map(|x| x.1).collect();
        return Err((field, format!("the mold does not fit your press, so nothing was made: {}. If that is not enough, it needs a bigger press or a smaller part", all.join("; "))));
    }
    out.insert("fits".into(), json!(missing.is_empty().then_some(true)));
    let notes = if missing.is_empty() { Vec::new() } else { vec![format!("not checked against your press, because no limit was given: {}", missing.join(", "))] };
    Ok((Value::Object(out), notes))
}

/// A box over `r` on the parting, from `w0` to `w1`, as a `solid.box` command.
fn slab(f: Frame, way: Way, r: Rect, w0: f64, w1: f64, operation: &str, targets: &[&str]) -> Result<(), PluginError> {
    let (a, b) = world_box(f, way, r, w0, w1);
    run("solid.box", json!({
        "length": b[0] - a[0], "width": b[1] - a[1], "height": b[2] - a[2], "corner": a, "operation": operation, "targets": targets
    }))?;
    Ok(())
}

fn world_box(f: Frame, way: Way, r: Rect, w0: f64, w1: f64) -> ([f64; 3], [f64; 3]) {
    let (p, q) = (at(way, r.s.0, r.t.0), at(way, r.s.1, r.t.1));
    let (a, b) = (f.world(p.0, p.1, w0), f.world(q.0, q.1, w1));
    ([0, 1, 2].map(|i| a[i].min(b[i])), [0, 1, 2].map(|i| a[i].max(b[i])))
}

/// Joins a rod along the feed, from `s0` to `s1`, to the shot.
fn rod(shot: &str, f: Frame, way: Way, l: &Layout, d: f64, s0: f64, s1: f64) -> Result<(), PluginError> {
    let (p, q) = (at(way, s0, l.t), at(way, s1, l.t));
    let axis = f.world((q.0 - p.0) / (s1 - s0), (q.1 - p.1) / (s1 - s0), 0.0);
    run("solid.cylinder", json!({
        "diameter": d, "height": s1 - s0, "base": f.world(p.0, p.1, l.h), "axis": axis, "operation": "join", "targets": [shot]
    }))?;
    Ok(())
}

/// The volume and world box of a body that must be one closed shell.
fn one_shell(body: &Value, what: &str) -> Result<(f64, [f64; 3], [f64; 3]), PluginError> {
    let read = || Some((body["volume_mm3"].as_f64()?, host::triple(&body["bbox"]["min"])?, host::triple(&body["bbox"]["max"])?));
    match read() {
        Some(x) if body["closed"] == true && body["kernel"]["shells"] == 1 => Ok(x),
        _ => Err(PluginError::Unsupported(format!("{what} did not come out as one closed solid, so nothing was made: try another gate side or parting"))),
    }
}

/// The undercuts of a body against the height `h`, each confirmed on the body itself: seen on
/// triangles alone, a line that grazes a steep wall can show a gap that is not there.
fn locked(body: &str, f: Frame, survey: &Survey, h: f64) -> Result<Vec<Undercut>, PluginError> {
    let found = survey.undercuts(|_, _| h);
    // Two points each, and 256 a call.
    let some: Vec<Undercut> = found.iter().copied().step_by(found.len().div_ceil(128).max(1)).collect();
    if some.is_empty() {
        return Ok(some);
    }
    let points: Vec<[f64; 3]> = some.iter().flat_map(|x| {
        let runs = &survey.runs[x.column];
        let (u, v) = survey.grid.column(x.column);
        let (lo, hi) = Survey::gap(runs, h, x.top);
        // The material past the gap, that the block would catch on.
        let beyond = runs.iter().find(|r| if x.top { r.0 == hi } else { r.1 == lo }).map_or(h, |r| (r.0 + r.1) / 2.0);
        [f.world(u, v, (lo + hi) / 2.0), f.world(u, v, beyond)]
    }).collect();
    let reply = run("inspect.classify_points", json!({"body": body, "points": points}))?;
    let class = |k: usize| reply["results"][k]["class"].as_str().unwrap_or("");
    Ok(some.into_iter().enumerate().filter(|(k, _)| class(2 * k) == "outside" && class(2 * k + 1) != "outside").map(|x| x.1).collect())
}

/// Where the undercuts are, for a message.
fn places(survey: &Survey, f: Frame, undercuts: &[Undercut]) -> String {
    let (report, _) = features::undercut_report(&survey.grid, f, undercuts);
    report.iter().map(|x| format!("{} block near {}", x["half"].as_str().unwrap_or(""), x["near"])).collect::<Vec<_>>().join("; ")
}

/// Reads the finished blocks back: each one closed shell, their volume the one the layout gives
/// (within `slack`), no overlap when closed, and nothing in either that would catch as they open.
fn read_back(f: Frame, top: &str, bottom: &str, expected: f64, slack: f64) -> Result<Value, PluginError> {
    let m = run("inspect.measure", json!({"bodies": [top, bottom]}))?;
    let mut volumes = [0.0; 2];
    for (k, name) in [top, bottom].into_iter().enumerate() {
        let body = m["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == name).unwrap_or(&Value::Null);
        let (volume, a, b) = one_shell(body, name)?;
        volumes[k] = volume;
        let (la, lb) = (f.local(a), f.local(b));
        let mesh = host::mesh_no_finer(name, a, b, READ_BACK)?.local(f);
        let survey = Survey::new(&mesh, Bounds { min: la, max: lb }, GRID);
        // Every line along the pull has to be metal from the block's outside in, without a gap.
        let outside = if k == 0 { lb[2] } else { la[2] };
        if !locked(name, f, &survey, outside)?.is_empty() {
            return Err(PluginError::Unsupported(format!("{name} would catch on the part as the mold opens, so nothing was made: try another Opens along or parting")));
        }
    }
    let total = volumes[0] + volumes[1];
    if (total - expected).abs() > slack {
        return Err(PluginError::Unsupported(format!(
            "the blocks came out at {} mm³ instead of {} mm³, so a cut went wrong and nothing was made: try another gate side or parting",
            plan::round(total), plan::round(expected)
        )));
    }
    let i = run("inspect.interference", json!({"bodies": [top, bottom]}))?;
    if i["count"] != 0 || i["unchecked"].as_array().is_some_and(|u| !u.is_empty()) {
        return Err(PluginError::Unsupported("the closed blocks overlap (or that could not be checked), so nothing was made: try a wider pin clearance".into()));
    }
    Ok(json!({
        "top_mm3": plan::round(volumes[0]), "bottom_mm3": plan::round(volumes[1]),
        "one_closed_shell_each": true, "overlap": false, "opens_along_the_pull": true
    }))
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let (f, way, z) = (o.frame, o.gate_way, &o.sizes);
    let parts = host::parts(&o.bodies, false)?;
    step(0.0, "Reading the part")?;
    let prepared = casting::prepare(&parts, o.shrink)?;
    let p = &prepared[0];
    let local = p.mesh.local(f);
    let bounds = casting::local_bounds(&prepared, f);

    step(0.2, "Finding the parting plane")?;
    let survey = Survey::new(&local, bounds, GRID);
    let h = casting::flat_height(o.parting, &None, f, &survey)?;
    casting::check_parting_opens(&survey, h)?;
    let undercuts = locked(&p.cavity, f, &survey, h)?;
    if !undercuts.is_empty() {
        return Err(invalid("pull", format!(
            "the part has undercuts ({}): the blocks could not come off it, and this tool makes no slides. Try another Opens along or parting, change the part, or use Injection mold with side actions",
            places(&survey, f, &undercuts)
        )));
    }

    // Where the feed and the vent meet the part, on the line through its middle.
    let turned = lines(&local, way);
    let columns = Columns::new(&turned);
    // The exact box: triangles fall a little short of a round face.
    let ends = Mesh { points: vec![bounds.min, bounds.max], triangles: Vec::new(), shift: [0.0; 3] };
    let (lo, hi) = lines(&ends, way).bounds();
    let part = Rect { s: (lo[2], hi[2]), t: (lo[0], hi[0]) };
    let t = (lo[0] + hi[0]) / 2.0;
    let level = |s: Seat, side: f64| if (s.near - side).abs() < LEVEL { Seat { near: side, ..s } } else { s };
    let gate = seat(&columns, t, h, z.gate[0], z.gate[1], false, true).map(|g| level(g, part.s.0)).filter(|g| g.far - g.near <= z.gate[2]).ok_or_else(|| {
        invalid("gate_side", format!("on this side the part is not there behind all of a {} x {} mm gate at the parting: choose another gate side or parting, or a smaller gate", z.gate[0], z.gate[1]))
    })?;
    let vent = seat(&columns, t, h, z.vent.0, z.vent.1, true, gate.top)
        .map(|v| level(v, part.s.1))
        .ok_or_else(|| invalid("vent_width", "opposite the gate the part is not there behind all of the vent at the parting: make the vent narrower or shallower, or choose another gate side"))?;
    let l = layout(z, part, (bounds.min[2], bounds.max[2]), h, t, gate, vent).map_err(|(field, e)| invalid(field, e))?;
    let blocked = |d: f64, until: f64| {
        let five = [-1.0, -0.5, 0.0, 0.5, 1.0];
        five.iter().any(|a| five.iter().any(|b| columns.runs(t + a * (d / 2.0 + MIN_MATERIAL), h + b * d / 2.0).first().is_some_and(|r| r.0 < until)))
    };
    if blocked(z.runner.0, l.runner_end + z.gate[2] / 2.0) || blocked(z.sprue.0, l.sprue_end + MIN_MATERIAL) {
        return Err(invalid("gate_side", "the part reaches out beside the gate, where the runner or the sprue would cut into it: choose another gate side"));
    }

    step(0.4, "Cutting the part and the feed")?;
    let shot = &p.cavity;
    let depth = |s: Seat, d: f64| if s.top { (h, h + d) } else { (h - d, h) };
    let (g0, g1) = depth(gate, z.gate[1]);
    slab(f, way, l.gate, g0, g1, "join", &[shot])?;
    rod(shot, f, way, &l, z.runner.0, l.sprue_end - INTO, l.runner_end)?;
    rod(shot, f, way, &l, z.sprue.0, l.blocks.s.0 - PAST, l.sprue_end)?;
    let measured = run("inspect.measure", json!({"bodies": [shot]}))?;
    let shot_mm3 = one_shell(&measured["bodies"][0], "the part with its feed")?.0 - PI * z.sprue.0.powi(2) / 4.0 * PAST;
    let shot_cm3 = shot_mm3 / 1000.0;
    let sizes = [l.blocks.s.1 - l.blocks.s.0, l.blocks.t.1 - l.blocks.t.0, l.w.1 - l.w.0];
    let (press, mut notes) = fit(sizes, shot_cm3, o.press).map_err(|(field, e)| invalid(field, e))?;
    let (a, b) = world_box(f, way, l.blocks, l.w.0, l.w.1);
    let mold = host::block(a, b, "Mold blocks")?;
    host::cut(&mold, &[shot])?;
    let mid = at(way, (l.blocks.s.0 + l.blocks.s.1) / 2.0, t);
    let reply = run("solid.split_body", json!({"body": mold, "plane": {"origin": f.world(mid.0, mid.1, h), "normal": f.normal()}}))?;
    let other = host::created(&reply, "solid.split_body")?;
    let ends = host::boxes(&[&mold, &other])?;
    let (top, bottom) = if f.local(ends[0].0)[2] > f.local(ends[1].0)[2] { (mold, other) } else { (other, mold) };
    let top = host::rename(&top, "Press block top")?;
    let bottom = host::rename(&bottom, "Press block bottom")?;

    step(0.6, "Cutting the vent, pry slots and pins")?;
    let (v0, v1) = depth(vent, z.vent.1);
    let past = |r: Rect| Rect { s: (r.s.0, r.s.1 + PAST), t: r.t };
    slab(f, way, past(l.vent), v0, v1, "cut", &[if vent.top { &top } else { &bottom }])?;
    for (k, slot) in l.pry.iter().enumerate() {
        let t = if k == 0 { (slot.t.0, slot.t.1 + PAST) } else { (slot.t.0 - PAST, slot.t.1) };
        slab(f, way, Rect { s: slot.s, t }, h - z.pry[2] / 2.0, h + z.pry[2] / 2.0, "cut", &[&top, &bottom])?;
    }
    let [pin, pin_length, clearance] = z.pin;
    let hole = pin + 2.0 * clearance;
    for &(s, t) in &l.pins {
        let (u, v) = at(way, s, t);
        for (d, from, height, operation, target) in
            [(pin, h - PAST, pin_length + PAST, "join", &bottom), (hole, h - PAST, pin_length + PIN_END + PAST, "cut", &top)]
        {
            run("solid.cylinder", json!({
                "diameter": d, "height": height, "base": f.world(u, v, from), "axis": f.axis_name(), "operation": operation, "targets": [target]
            }))?;
        }
    }

    step(0.8, "Reading the blocks back")?;
    let box_mm3: f64 = sizes.iter().product();
    // The vent starts at the part's skin, which a round part has at more than one depth.
    let vent_mm3 = |from: f64| z.vent.0 * z.vent.1 * (l.blocks.s.1 - from);
    let pins_mm3 = 2.0 * PI / 4.0 * (pin * pin * pin_length - hole * hole * (pin_length + PIN_END));
    let expected = box_mm3 - shot_mm3 - vent_mm3(vent.far) + pins_mm3 - 2.0 * z.pry.iter().product::<f64>();
    let checked = read_back(f, &top, &bottom, expected, 1e-5 * box_mm3 + vent_mm3(vent.far) - vent_mm3(vent.near))?;

    host::colour(&top, casting::TOP_COLOUR)?;
    host::colour(&bottom, casting::BOTTOM_COLOUR)?;
    if o.hide_part {
        host::hide(&[parts[0].as_str()])?;
    }
    if o.show_draft {
        features::show_draft(f, o.draft)?;
    }
    step(1.0, "Done")?;
    host::reveal(&[&top, &bottom])?;

    let r = plan::round;
    let verdict = if press["fits"] == true {
        "Blocks and shot are within the limits you gave."
    } else {
        "Not every press limit was given, so the fit is not fully checked."
    };
    let (draft, draft_note) = features::draft_report(&p.mesh, f, o.draft);
    notes.extend(draft_note);
    let world = |s: f64, t: f64, w: f64| {
        let (u, v) = at(way, s, t);
        f.world(u, v, w).map(r)
    };
    let half = |top: bool| if top { "top" } else { "bottom" };
    Ok(json!({
        "summary": format!(
            "Made {top} and {bottom} for {}: {} x {} x {} mm closed, opening along {}, {} cm³ a shot. {verdict}",
            parts[0], r(sizes[0]), r(sizes[1]), r(sizes[2]), f.axis_name(), r(shot_cm3)
        ),
        "part": parts[0],
        "blocks": {"top": top, "bottom": bottom},
        "opens_along": f.axis_name(),
        "parting_plane": {"origin": f.world(mid.0, mid.1, h).map(r), "normal": f.normal()},
        "blocks_mm": {"along_sprue": r(sizes[0]), "across": r(sizes[1]), "closed": r(sizes[2]), "top": r(l.w.1 - h), "bottom": r(h - l.w.0)},
        "shrink_percent": o.shrink,
        "shot_cm3": {"total": r(shot_cm3), "part": r(p.volume / 1000.0), "feed": r((shot_mm3 - p.volume) / 1000.0)},
        "press": press,
        "feed": {
            "sprue_at": world(l.blocks.s.0, t, h), "sprue_mm": [z.sprue.0, r(l.sprue_end - l.blocks.s.0)],
            "sprue_from_side_mm": r(t - l.blocks.t.0), "runner_mm": [z.runner.0, z.runner.1],
            "gate_at": world(gate.near, t, h), "gate_mm": z.gate, "gate_in": half(gate.top)
        },
        "vent": {"at": world(vent.near, t, h), "mm": [z.vent.0, z.vent.1], "in": half(vent.top)},
        "pins": {"at": l.pins.map(|p| world(p.0, p.1, h)), "diameter": pin, "hole": r(hole), "in": "bottom"},
        "pry_slots": l.pry.map(|x| world((x.s.0 + x.s.1) / 2.0, (x.t.0 + x.t.1) / 2.0, h)),
        "undercuts": [],
        "draft": draft,
        "read_back": checked,
        "host_calls": host::calls(),
        "notes": notes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    const X: Way = Way { axis: 0, sign: -1.0 };

    fn options() -> Options {
        Options::read(&json!({})).unwrap()
    }

    /// The 30 x 20 x 10 mm test block, parted halfway.
    fn planned(z: &Sizes) -> Result<Layout, (&'static str, String)> {
        let m = lines(&cuboid([0.0; 3], [30.0, 20.0, 10.0]), X);
        let c = Columns::new(&m);
        let gate = seat(&c, 10.0, 5.0, z.gate[0], z.gate[1], false, true).unwrap();
        let vent = seat(&c, 10.0, 5.0, z.vent.0, z.vent.1, true, true).unwrap();
        layout(z, Rect { s: (0.0, 30.0), t: (0.0, 20.0) }, (0.0, 10.0), 5.0, 10.0, gate, vent)
    }

    #[test]
    fn a_plain_block_is_laid_out_from_the_sprue_to_the_vent() {
        let l = planned(&options().sizes).unwrap();
        // 12 sprue, 8 runner, 1 gate, 30 part, 12 wall.
        assert_eq!(l.blocks, Rect { s: (-21.0, 42.0), t: (-12.0, 32.0) });
        assert_eq!((l.w, l.sprue_end, l.runner_end), ((-12.0, 22.0), -9.0, -1.0));
        assert_eq!(l.gate, Rect { s: (-1.5, 0.5), t: (9.5, 10.5) });
        assert_eq!(l.vent, Rect { s: (29.5, 42.0), t: (9.25, 10.75) });
        assert_eq!(l.pins, [(36.0, -6.0), (-5.0, 26.0)]);
    }

    #[test]
    fn the_blocks_close_one_way_only() {
        let mut z = options().sizes;
        let mut l = planned(&z).unwrap();
        assert_eq!(closes_turned(&l, &z), None);
        // Without the shift the pins would meet the holes after half a turn.
        l.pins[1].0 = -15.0;
        assert_eq!(closes_turned(&l, &z), Some((180, None)));
        // Half a turn puts both of these over the sprue, 3 mm deep: only longer pins are stopped.
        l.pins = [(26.0, 10.0), (36.0, 10.0)];
        assert_eq!(closes_turned(&l, &z), None);
        z.pin[1] = 3.5;
        assert_eq!(closes_turned(&l, &z), Some((180, Some(("the sprue", 3.0)))));
        // On a square mold a quarter turn counts too.
        l.blocks = Rect { s: (0.0, 40.0), t: (0.0, 40.0) };
        l.pins = [(6.0, 6.0), (34.0, 34.0)];
        assert_eq!(closes_turned(&l, &z), Some((180, None)));
        l.pins = [(6.0, 6.0), (14.0, 34.0)];
        assert_eq!(closes_turned(&l, &z), None);
    }

    #[test]
    fn short_pins_do_not_go_in_the_pry_slots_a_quarter_turn_round() {
        // Gated from -Y, a 13 mm sprue makes the test block's mold 54 x 54 mm. A quarter turn takes
        // the pins to (26, 36) and (-16, -3), each over a pry slot 10 mm deep.
        let mut z = options().sizes;
        (z.sprue.1, z.pin, z.pry) = (13.0, [1.5, 1.0, 0.05], [12.0, 10.0, 3.0]);
        let plan = |z: &Sizes| {
            let seat = |near: f64, stop: f64| Seat { near, far: near, stop, top: true };
            layout(z, Rect { s: (0.0, 20.0), t: (0.0, 30.0) }, (0.0, 10.0), 5.0, 15.0, seat(0.0, 0.5), seat(20.0, 19.5))
        };
        let (field, e) = plan(&z).unwrap_err();
        assert_eq!(field, "pin_length");
        assert!(e.contains("turned 90° the pins would go in the pry slots") && e.contains("at least 3 mm long"), "{e}");
        // The length it asks for is enough, and just what is needed.
        z.pin[1] = 2.9;
        assert!(plan(&z).is_err());
        z.pin[1] = 3.0;
        assert_eq!(plan(&z).unwrap().blocks, Rect { s: (-22.0, 32.0), t: (-12.0, 42.0) });
    }

    #[test]
    fn the_gate_needs_the_part_behind_all_of_it() {
        // Parted on its base, a block has nothing below: gate and vent go in the top.
        let m = lines(&cuboid([0.0; 3], [30.0, 20.0, 10.0]), X);
        let c = Columns::new(&m);
        assert_eq!(seat(&c, 10.0, 0.0, 1.0, 1.0, false, true), Some(Seat { near: 0.0, far: 0.0, stop: 0.5, top: true }));
        // Parted on its top, in the bottom.
        assert!(!seat(&c, 10.0, 10.0, 1.0, 1.0, false, true).unwrap().top);
        // A gate as deep as the part, or beside it.
        assert_eq!(seat(&c, 10.0, 0.0, 1.0, 10.0, false, true), None);
        assert_eq!(seat(&c, 20.0, 5.0, 1.0, 1.0, false, true), None);
        // The far side, for the vent, read from outside too.
        assert_eq!(seat(&c, 10.0, 5.0, 1.5, 0.02, true, true), Some(Seat { near: 30.0, far: 30.0, stop: 29.5, top: true }));
    }

    #[test]
    fn a_gate_side_is_a_way_across_the_pull() {
        assert_eq!(gate_way("auto", Frame::new(0)), Ok(X));
        assert_eq!(gate_way("+Y", Frame::new(2)), Ok(Way { axis: 1, sign: 1.0 }));
        assert_eq!(gate_way("-Z", Frame::new(1)), Ok(X));
        assert!(gate_way("+Z", Frame::new(2)).unwrap_err().contains("across the opening direction"));
        // From every side, the part's near face is the one the gate comes in at.
        for (side, near) in [("-X", 0.0), ("+X", -30.0), ("-Y", 0.0), ("+Y", -20.0)] {
            let m = lines(&cuboid([0.0; 3], [30.0, 20.0, 10.0]), gate_way(side, Frame::new(2)).unwrap());
            assert_eq!(m.bounds().0[2], near, "{side}");
        }
    }

    #[test]
    fn sizes_that_do_not_go_together_are_refused_with_the_fix() {
        let with = |change: &dyn Fn(&mut Sizes)| {
            let mut z = options().sizes;
            change(&mut z);
            planned(&z).unwrap_err()
        };
        assert!(with(&|z| z.wall = 6.0).1.contains("at least 8.1 mm"));
        assert_eq!(with(&|z| z.runner.0 = 6.0).0, "runner_diameter");
        assert_eq!(with(&|z| z.gate[0] = 3.0).0, "gate_width");
        assert!(with(&|z| z.pry[0] = 42.0).1.contains("pry slots"));
    }

    #[test]
    fn the_press_check_refuses_what_does_not_fit_and_says_what_was_not_given() {
        let (v, notes) = fit([63.0, 44.0, 34.0], 6.4, [63.0, 50.0, 40.0, 10.0]).unwrap();
        assert_eq!((&v["fits"], notes.len()), (&json!(true), 0));
        // Everything too big is named at once, and nothing else.
        let (field, e) = fit([63.0, 44.0, 34.0], 6.4, [60.0, 50.0, 40.0, 5.0]).unwrap_err();
        assert_eq!(field, "press_length");
        assert!(e.contains("63 mm, more than the 60 mm") && e.contains("6.4 cm³, more than the 5 cm³") && !e.contains("width"), "{e}");
        assert_eq!(fit([63.0, 44.0, 34.0], 6.4, [0.0, 0.0, 30.0, 0.0]).unwrap_err().0, "press_thickness");
        // One limit missing: no claim that it fits.
        let (v, notes) = fit([63.0, 44.0, 34.0], 6.4, [63.0, 50.0, 0.0, 10.0]).unwrap();
        assert!(v["fits"].is_null() && notes[0].ends_with("thickness"));
    }
}
