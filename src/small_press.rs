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
use crate::parting;
use crate::plan::{self, Bounds, Frame, MIN_MATERIAL, Parting};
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
/// How far off level the blocks' sides can stand without being noticed.
const OFF_LEVEL: f64 = 0.5;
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

/// The piece of a flat polygon where `x[axis] * sign <= limit`.
fn clip(shape: &[[f64; 3]], axis: usize, sign: f64, limit: f64) -> Vec<[f64; 3]> {
    let past = |p: &[f64; 3]| p[axis] * sign - limit;
    let mut out = Vec::new();
    for (k, p) in shape.iter().enumerate() {
        let q = &shape[(k + 1) % shape.len()];
        let (a, b) = (past(p), past(q));
        if a <= 0.0 {
            out.push(*p);
        }
        if (a < 0.0 && b > 0.0) || (a > 0.0 && b < 0.0) {
            out.push([0, 1, 2].map(|i| p[i] + (q[i] - p[i]) * a / (a - b)));
        }
    }
    out
}

/// How near a flat polygon comes to the line `x = y = 0`.
fn off_axis(shape: &[[f64; 3]]) -> f64 {
    let (mut near, mut left, mut right) = (f64::INFINITY, false, false);
    for (k, p) in shape.iter().enumerate() {
        let q = shape[(k + 1) % shape.len()];
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let along = (-(p[0] * dx + p[1] * dy) / (dx * dx + dy * dy).max(1e-18)).clamp(0.0, 1.0);
        near = near.min((p[0] + along * dx).hypot(p[1] + along * dy));
        let side = p[0] * q[1] - p[1] * q[0];
        (left, right) = (left || side > 0.0, right || side < 0.0);
    }
    // The line goes through it when every edge passes on the same side.
    if left != right { 0.0 } else { near }
}

/// Whether the part (every triangle of it, from [`lines`]) is in the way of the feed: within
/// [`MIN_MATERIAL`] of the sprue or the runner, or in the gate before the skin it is meant for.
fn blocked(part: &Mesh, z: &Sizes, l: &Layout, gate: Seat) -> bool {
    let rods = [(z.runner.0, l.runner_end + z.gate[2] / 2.0), (z.sprue.0, l.sprue_end + MIN_MATERIAL)];
    let up = if gate.top { 1.0 } else { -1.0 };
    let sides = [(2, 1.0, gate.near - LEVEL), (0, 1.0, z.gate[0] / 2.0), (0, -1.0, z.gate[0] / 2.0), (1, up, z.gate[1]), (1, -up, 0.0)];
    part.triangles.iter().any(|x| {
        let shape = x.map(|i| [part.points[i][0] - l.t, part.points[i][1] - l.h, part.points[i][2]]);
        rods.iter().any(|&(d, until)| off_axis(&clip(&shape, 2, 1.0, until)) < d / 2.0 + MIN_MATERIAL)
            || !sides.iter().fold(shape.to_vec(), |s, &(axis, sign, limit)| clip(&s, axis, sign, limit)).is_empty()
    })
}

/// Rounded up, for a size that has to be enough, or a number that is over a limit: rounded to the
/// nearest, it could read the same as the limit.
fn up(x: f64) -> f64 {
    (x * 1000.0 - 1e-3).ceil() / 1000.0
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
            return Err(("wall", format!("{} mm of metal round the part is too thin for {what}: make it at least {} mm, or make them smaller", r(z.wall), up(need))));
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
            // Half a turn leaves each pin two diameters from a hole.
            None => ("pin_diameter", format!("{}: make the pins at least {} mm thick, or their clearance smaller", turned("their holes"), up((clearance + OFF_LEVEL) / 2.0))),
            Some((what, depth)) => ("pin_length", format!("{}: make the pins at least {} mm long", turned(what), up(depth + MIN_MATERIAL))),
        });
    }
    Ok(out)
}

/// An opening in the top block's parting face, and how deep a pin goes in it.
type Opening = (&'static str, f64);

/// The turn about the pull (degrees) at which the blocks would close wrongly with their sides
/// level (within [`OFF_LEVEL`]), or stand open too little to notice: each pin goes all the way
/// into a hole, or into a pry slot, the sprue or the runner nearly as deep as the pin is long (the
/// one given back). A pin only partly over an opening is stopped by the metal beside it. The part
/// is a whole wall in, out of the pins' reach, and the vent is far too shallow for a pin.
fn closes_turned(l: &Layout, z: &Sizes) -> Option<(u32, Option<Opening>)> {
    let [pin, pin_length, clearance] = z.pin;
    let c = ((l.blocks.s.0 + l.blocks.s.1) / 2.0, (l.blocks.t.0 + l.blocks.t.1) / 2.0);
    let square = ((l.blocks.s.1 - l.blocks.s.0) - (l.blocks.t.1 - l.blocks.t.0)).abs() < OFF_LEVEL;
    let turn = |deg: u32, p: (f64, f64)| {
        let (x, y) = (p.0 - c.0, p.1 - c.1);
        let (x, y) = match deg {
            90 => (-y, x),
            180 => (-x, -y),
            _ => (y, -x),
        };
        (c.0 + x, c.1 + y)
    };
    let radius = pin / 2.0;
    // Each is open at the blocks' outside, so a pin can stand out over that end.
    let slot = |q: (f64, f64)| {
        let inside = |x: f64, (a, b): (f64, f64)| x - radius >= a - OFF_LEVEL && x + radius <= b + OFF_LEVEL;
        let open = [(l.pry[0].t.0, f64::INFINITY), (f64::NEG_INFINITY, l.pry[1].t.1)];
        l.pry.iter().zip(open).any(|(x, t)| inside(q.0, x.s) && inside(q.1, t)).then_some(z.pry[2] / 2.0)
    };
    // Half a round rod: a pin goes in until its edge meets the curve.
    let groove = |q: (f64, f64), d: f64, end: f64| {
        let edge = ((q.1 - l.t).abs() - OFF_LEVEL).max(0.0) + radius;
        (q.0 + radius <= end + OFF_LEVEL && edge < d / 2.0).then(|| (d * d / 4.0 - edge * edge).sqrt())
    };
    // None: the pin meets metal. Some(None): it goes in a hole.
    let enters = |q: (f64, f64)| -> Option<Option<Opening>> {
        if l.pins.iter().any(|&o| (q.0 - o.0).hypot(q.1 - o.1) < clearance + OFF_LEVEL - 1e-9) {
            return Some(None);
        }
        let openings = [("the pry slots", slot(q)), ("the sprue", groove(q, z.sprue.0, l.sprue_end)), ("the runner", groove(q, z.runner.0, l.runner_end))];
        openings.into_iter().filter_map(|(what, depth)| Some((what, depth?))).find(|x| pin_length - x.1 < MIN_MATERIAL - 1e-9).map(Some)
    };
    [90, 180, 270].into_iter().filter(|d| square || *d == 180).find_map(|d| {
        let (a, b) = (enters(turn(d, l.pins[0]))?, enters(turn(d, l.pins[1]))?);
        // The shallower one says how long the pins must be: one stopped pin is enough.
        Some((d, a.into_iter().chain(b).min_by(|x, y| x.1.total_cmp(&y.1))))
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
            bad.push((field, format!("{what} is {} {unit}, more than the {} {unit} you gave (try {fix})", up(mold), limit)));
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

/// A line along the pull that meets an undercut: where it is, the part's material along it, and
/// whether the undercut is in the top half (else the bottom).
struct Locked {
    at: (f64, f64),
    runs: Vec<(f64, f64)>,
    top: bool,
}

/// The most undercuts to confirm at once: two points each, and 256 a call.
const CONFIRM: usize = 128;

/// The undercuts of a body against the height `h` on the survey's lines, each confirmed.
fn locked(body: &str, f: Frame, survey: &Survey, h: f64) -> Result<Vec<Locked>, PluginError> {
    let found = survey.undercuts(|_, _| h);
    let some = found.iter().step_by(found.len().div_ceil(CONFIRM).max(1));
    confirmed(body, f, h, some.map(|x| Locked { at: survey.grid.column(x.column), runs: survey.runs[x.column].clone(), top: x.top }).collect())
}

/// The undercuts on a line through the middle of each triangle that is not upright, those on the
/// triangles biggest seen along the pull first and [`CONFIRM`] at most: a bead, groove or hole that
/// falls between the survey's lines has triangles of its own, and the thousands of almost upright
/// slivers of a round wall with a hole in it must not crowd them out. `height` is the part's; the
/// least size is the one [`Survey::undercuts`] uses.
fn on_triangles(local: &Mesh, height: f64, h: f64) -> Vec<Locked> {
    let (tol, least) = (1e-3 * height.max(1.0), (0.01 * height).max(0.3));
    let columns = Columns::new(local);
    let mut out = Vec::new();
    for t in &local.triangles {
        let [a, b, c] = t.map(|i| local.points[i]);
        let (p, q) = ([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
        let n = [p[1] * q[2] - p[2] * q[1], p[2] * q[0] - p[0] * q[2], p[0] * q[1] - p[1] * q[0]];
        let size = n.iter().map(|x| x * x).sum::<f64>().sqrt();
        if n[2].abs() <= 1e-6 * size {
            continue;
        }
        let at = ((a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0);
        let runs = columns.runs(at.0, at.1);
        let (top, bottom) = parting::undercut(&runs, h, tol);
        for (gap, top) in [(top, true), (bottom, false)] {
            if gap > least {
                out.push((n[2].abs(), Locked { at, runs: runs.clone(), top }));
            }
        }
    }
    out.sort_by(|x, y| y.0.total_cmp(&x.0));
    out.into_iter().take(CONFIRM).map(|x| x.1).collect()
}

/// Those of the undercuts that are on the body itself: seen on triangles alone, a line that grazes
/// a steep wall can show a gap that is not there.
fn confirmed(body: &str, f: Frame, h: f64, some: Vec<Locked>) -> Result<Vec<Locked>, PluginError> {
    if some.is_empty() {
        return Ok(some);
    }
    let points: Vec<[f64; 3]> = some.iter().flat_map(|x| {
        let (u, v) = x.at;
        let (lo, hi) = Survey::gap(&x.runs, h, x.top);
        // The material past the gap, that the block would catch on.
        let beyond = x.runs.iter().find(|r| if x.top { r.0 == hi } else { r.1 == lo }).map_or(h, |r| (r.0 + r.1) / 2.0);
        [f.world(u, v, (lo + hi) / 2.0), f.world(u, v, beyond)]
    }).collect();
    let reply = run("inspect.classify_points", json!({"body": body, "points": points}))?;
    let class = |k: usize| reply["results"][k]["class"].as_str().unwrap_or("");
    Ok(some.into_iter().enumerate().filter(|(k, _)| class(2 * k) == "outside" && class(2 * k + 1) != "outside").map(|x| x.1).collect())
}

/// Where the undercuts are, for a message: the first in each block.
fn places(f: Frame, h: f64, undercuts: &[Locked]) -> String {
    let near = |x: &Locked| json!(f.world(x.at.0, x.at.1, h).map(plan::round));
    [("bottom", false), ("top", true)]
        .into_iter()
        .filter_map(|(half, top)| Some(format!("{half} block near {}", near(undercuts.iter().find(|x| x.top == top)?))))
        .collect::<Vec<_>>()
        .join("; ")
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
    let mut undercuts = locked(&p.cavity, f, &survey, h)?;
    if undercuts.is_empty() {
        undercuts = confirmed(&p.cavity, f, h, on_triangles(&local, survey.grid.bounds.size(2), h))?;
    }
    if !undercuts.is_empty() {
        return Err(invalid("pull", format!(
            "the part has undercuts ({}): the blocks could not come off it, and this tool makes no slides. Try another Opens along or parting, change the part, or use Injection mold with side actions",
            places(f, h, &undercuts)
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
    if blocked(&turned, z, &l, gate) {
        return Err(invalid("gate_side", "the part reaches out beside the gate, where the gate, the runner or the sprue would run into it or leave too little metal: choose another gate side"));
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
        // Half a turn puts both of these over the sprue. A 3.6 mm pin goes 2.4 mm into its 3 mm
        // radius: only longer pins are stopped.
        l.pins = [(33.0, 10.0), (38.0, 10.0)];
        assert_eq!(closes_turned(&l, &z), None);
        (z.pin[0], z.pin[1]) = (3.6, 3.8);
        let (deg, opening) = closes_turned(&l, &z).unwrap();
        assert!(deg == 180 && opening.is_some_and(|x| x.0 == "the sprue" && (x.1 - 2.4).abs() < 1e-9));
        z.pin[1] = 3.9;
        assert_eq!(closes_turned(&l, &z), None);
        // Beside the middle by more than the play, or over the thinner runner, they meet metal.
        z.pin[1] = 3.8;
        l.pins = [(33.0, 12.0), (38.0, 12.0)];
        assert_eq!(closes_turned(&l, &z), None);
        l.pins = [(24.0, 10.0), (27.0, 10.0)];
        assert_eq!(closes_turned(&l, &z), None);
        // On a square mold a quarter turn counts too.
        l.blocks = Rect { s: (0.0, 40.0), t: (0.0, 40.0) };
        l.pins = [(6.0, 6.0), (34.0, 34.0)];
        assert_eq!(closes_turned(&l, &z), Some((180, None)));
        l.pins = [(6.0, 6.0), (14.0, 34.0)];
        assert_eq!(closes_turned(&l, &z), None);
    }

    #[test]
    fn a_turned_pin_partly_over_a_hole_is_stopped() {
        // Half a turn leaves these 2 mm from the holes, with 0.51 mm of play.
        let mut z = options().sizes;
        z.pin = [1.0, 5.0, 0.51];
        assert!(planned(&z).is_ok());
        // 0.8 mm away, with 0.4 + 0.5 mm of play, they could go in; the size asked for is enough.
        z.pin = [0.4, 5.0, 0.4];
        let (field, e) = planned(&z).unwrap_err();
        assert!(field == "pin_diameter" && e.contains("in their holes") && e.contains("at least 0.45 mm thick"), "{e}");
        z.pin[0] = 0.45;
        assert!(planned(&z).is_ok());
    }

    #[test]
    fn a_thin_rib_in_the_way_of_the_feed_is_found() {
        let z = options().sizes;
        let gate = Seat { near: 0.0, far: 0.0, stop: 0.5, top: true };
        let with = |z: &Sizes, a: [f64; 3], b: [f64; 3]| {
            let mut m = cuboid([0.0; 3], [30.0, 20.0, 10.0]);
            let (rib, n) = (cuboid(a, b), m.points.len());
            m.points.extend(rib.points);
            m.triangles.extend(rib.triangles.iter().map(|x| x.map(|i| i + n)));
            blocked(&lines(&m, X), z, &planned(z).unwrap(), gate)
        };
        // The 3 mm runner needs 1.5 + 1.5 mm beside its middle, at y = 10 and z = 5.
        assert!(with(&z, [-6.0, 10.65, 2.0], [1.0, 11.35, 8.0]));
        assert!(with(&z, [-6.0, 12.9, 2.0], [1.0, 13.6, 8.0]));
        assert!(!with(&z, [-6.0, 13.1, 2.0], [1.0, 13.8, 8.0]));
        // A needle right in the runner, away from its outside.
        assert!(with(&z, [-6.0, 9.9, 4.8], [1.0, 10.2, 5.1]));
        // Past the runner, in a 10 mm gate: only what is in the gate itself.
        let mut z = z;
        z.gate[2] = 10.0;
        assert!(with(&z, [-3.0, 10.1, 5.2], [1.0, 10.3, 5.6]));
        assert!(!with(&z, [-3.0, 10.6, 5.2], [1.0, 10.8, 5.6]));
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
    fn an_undercut_between_the_surveys_lines_is_found_on_its_own_triangles() {
        // A 100 x 20 x 6 mm bar with a slot 1 mm wide right across it, `gap` mm high from 4 mm up.
        let bar = |gap: f64| {
            Mesh::merged(&[
                cuboid([0.0; 3], [49.5, 20.0, 6.0]),
                cuboid([50.5, 0.0, 0.0], [100.0, 20.0, 6.0]),
                cuboid([49.5, 0.0, 0.0], [50.5, 20.0, 4.0]),
                cuboid([49.5, 0.0, 4.0 + gap], [50.5, 20.0, 6.0]),
            ])
        };
        let slot = bar(1.0);
        let survey = Survey::new(&slot, Bounds { min: [0.0; 3], max: [100.0, 20.0, 6.0] }, GRID);
        assert!(survey.undercuts(|_, _| 3.0).is_empty());
        let found = on_triangles(&slot, 6.0, 3.0);
        assert!(!found.is_empty() && found.iter().all(|x| x.top && x.at.0 > 49.5 && x.at.0 < 50.5));
        // Parted above the slot, the bottom block is the one that locks.
        let found = on_triangles(&slot, 6.0, 5.5);
        assert!(!found.is_empty() && found.iter().all(|x| !x.top));
        // Under the least size, or with no slot, nothing does.
        assert!(on_triangles(&bar(0.29), 6.0, 3.0).is_empty());
        assert!(on_triangles(&cuboid([0.0; 3], [100.0, 20.0, 6.0]), 6.0, 3.0).is_empty());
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
        // Over by less than the reply's rounding: the number given is over the limit, and enough.
        let e = fit([63.0, 44.0, 34.0], 6.397123, [63.0, 50.0, 40.0, 6.397]).unwrap_err().1;
        assert!(e.contains("6.398 cm³, more than the 6.397 cm³"), "{e}");
        assert!(fit([63.0, 44.0, 34.0], 6.397123, [63.0, 50.0, 40.0, 6.398]).is_ok());
        // One limit missing: no claim that it fits.
        let (v, notes) = fit([63.0, 44.0, 34.0], 6.4, [63.0, 50.0, 0.0, 10.0]).unwrap();
        assert!(v["fits"].is_null() && notes[0].ends_with("thickness"));
    }
}
