//! Two plain blocks for a hand or bench press (#12): a choice of the injection mold, for a press
//! whose nozzle meets the parting line from the side.
//!
//! The mold is two sawn blocks and nothing else. The sprue and the runner lie in the flat parting,
//! half in each block; the gate is cut in one block. A shallow vent runs out opposite the gate. Two
//! holes for loose pins go through both blocks (drilled clamped together, so they line up), placed so
//! the blocks go together one way only, and two pry slots are at the corners the pins leave free. The
//! blocks come out in whole millimetres, and every place is given from the same corner of both.
//!
//! [`plan`] works from numbers and the part's triangles (tested natively); [`refuse_undercuts`]
//! and [`cut`] call the host. In the layout `s` runs from the gate's side into the part, `t` across
//! it (both on the parting) and `w` along the opening.

use crate::craft::plugin::types::PluginError;
use crate::cutters;
use crate::features;
use crate::host::run;
use crate::invalid;
use crate::layout::{self, Way};
use crate::mesh::{Columns, Mesh, cross};
use crate::parting;
use crate::plan::{self, Bounds, Frame, MIN_MATERIAL};
use crate::survey::Survey;
use serde_json::{Value, json};

/// The vent's width: about 0.05 in (#12).
const VENT_WIDTH: f64 = 1.27;
/// How far the gate and the vent run on into the cavity, so they open into it.
const POKE: f64 = 0.5;
/// How far one piece of the feed starts inside the one before it.
const INTO: f64 = 0.5;
/// How far cuts run on past the outside of the blocks.
const PAST: f64 = 1.0;
/// How near the part's box its skin counts as on it: the difference is the triangles'.
const LEVEL: f64 = 0.1;
/// A pry slot along the block's side, into it, and into each block at the parting, as in the
/// holder; and how far it starts from the corner.
const PRY: [f64; 3] = [12.0, 3.0, 1.5];
const CORNER: f64 = 3.0;

/// Said in every reply until somebody has made and used such a mold.
const UNTRIED: &str = "Nobody has cut or used a mold from this tool yet: check every size before you cut metal.";

/// What to do with the first parts, from the notes of people with small presses (#12). No numbers: those are the
/// press maker's and the plastic maker's.
const FIRST_PARTS: [&str; 4] = [
    "Face the inside of both blocks and the end with the sprue, and leave no burrs: the nozzle needs a flat, clean face to press on, or plastic squeezes out round it",
    "Set the press's end stop once, with the sprue under the nozzle, and push the blocks against it for every part",
    "Warm the mold as your press's manual says, or throw the first parts away until it is warm",
    "Write down what gave a good part: press, plastic, temperature, pressure and hold time. It does not carry over to another press",
];

/// What the dialog gives for the blocks alone; the wall, feed and gate are the injection mold's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    /// The loose pins' diameter and the clearance round them (the alignment keys' sizes).
    pub pins: Option<(f64, f64)>,
    /// The vent's depth; None: no vent.
    pub vent: Option<f64>,
}

/// The sizes the layout is made from, mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    pub choice: Choice,
    pub wall: f64,
    pub sprue: f64,
    /// Diameter, length.
    pub runner: (f64, f64),
    /// Width, depth, length.
    pub gate: [f64; 3],
}

impl Sizes {
    /// The sprue as cut: at least 1 mm wider than the runner it feeds, as the mold's other sprue.
    fn sprue_cut(&self) -> f64 {
        self.sprue.max(self.runner.0 + 1.0)
    }
    fn hole(&self) -> f64 {
        self.choice.pins.map_or(0.0, |(d, c)| d + 2.0 * c)
    }
}

/// (u, v) of a place `s` in from the gate's side and `t` across.
fn at(way: Way, s: f64, t: f64) -> (f64, f64) {
    if way.axis == 0 { (-way.sign * s, t) } else { (t, -way.sign * s) }
}

/// A box on the parting, in (s, t).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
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

/// The mesh (in the frame) turned so its columns run along `s`: (t, w, s).
fn lines(mesh: &Mesh, way: Way) -> Mesh {
    let turn = |p: &[f64; 3]| if way.axis == 0 { [p[1], p[2], -way.sign * p[0]] } else { [p[0], p[2], -way.sign * p[1]] };
    Mesh { points: mesh.points.iter().map(turn).collect(), triangles: mesh.triangles.clone(), shift: [0.0; 3] }
}

/// Finds a [`Seat`] at `t` on the parting `h` for a cut `width` wide and `depth` deep in the `top`
/// block or the bottom one: the part has to stand behind all of it, and a little over it.
/// `end` looks at the part's far side, for the vent.
fn seat(columns: &Columns, t: f64, h: f64, width: f64, depth: f64, end: bool, top: bool) -> Option<Seat> {
    let sg = if top { 1.0 } else { -1.0 };
    let (mut lo, mut hi, mut stop) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY);
    for a in [-0.49, -0.25, 0.0, 0.25, 0.49] {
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
}

/// Whether any of a flat polygon is inside the box `min` to `max`.
fn touches(mut shape: Vec<[f64; 3]>, min: [f64; 3], max: [f64; 3]) -> bool {
    for axis in 0..3 {
        for (sign, limit) in [(1.0, max[axis]), (-1.0, -min[axis])] {
            let past = |p: &[f64; 3]| p[axis] * sign - limit;
            let mut out = Vec::with_capacity(shape.len() + 1);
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
            shape = out;
        }
    }
    !shape.is_empty()
}

/// The blocks laid out: everything [`cut`] needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    way: Way,
    sizes: Sizes,
    outside: Rect,
    /// The blocks' outsides along the opening, and the parting.
    w: (f64, f64),
    h: f64,
    /// The middle of the feed and the vent, across.
    t: f64,
    sprue_end: f64,
    runner_end: f64,
    gate: Seat,
    vent: Option<Seat>,
    pins: Vec<(f64, f64)>,
    pry: [Rect; 2],
}

/// Rounded up to a whole millimetre (give or take the rounding of sums).
fn whole(x: f64) -> f64 {
    (x - 1e-6).ceil()
}

/// Rounded up to 0.001 mm: a least size named in a refusal must itself be enough.
fn up(x: f64) -> f64 {
    (x * 1000.0 - 1e-6).ceil() / 1000.0
}

/// Lays the blocks out round the part (`local`, its exact box `part`, both in the frame) parted at
/// `h` and gated from `way`, or says which field to change, and to what.
pub fn plan(local: &Mesh, part: &Bounds, h: f64, way: Way, z: &Sizes) -> Result<Layout, (&'static str, String)> {
    let r = plan::round;
    let [gate_width, gate_depth, land] = z.gate;
    let (runner, runner_length) = z.runner;
    let (sprue, hole) = (z.sprue_cut(), z.hole());
    if (gate_width / 2.0).hypot(gate_depth) >= runner / 2.0 {
        return Err(("gate_width", format!("a {} x {} mm gate does not fit in one block's half of a {} mm runner: make the gate smaller or the runner thicker", r(gate_width), r(gate_depth), r(runner))));
    }
    for (need, what) in [
        (hole + 2.0 * MIN_MATERIAL, "the pin holes (Key diameter)"),
        (PRY[1] + MIN_MATERIAL, "the pry slots"),
        (sprue / 2.0 + MIN_MATERIAL, "the sprue"),
        (z.choice.vent.unwrap_or(0.0) + MIN_MATERIAL, "the vent"),
    ] {
        if z.wall + 1e-9 < need {
            return Err(("wall", format!("a {} mm wall is too thin for {what}: make the wall at least {} mm", r(z.wall), up(need))));
        }
    }
    let turned = lines(local, way);
    let columns = Columns::new(&turned);
    // The exact box: triangles fall a little short of a round face.
    let ends = Mesh { points: vec![part.min, part.max], triangles: Vec::new(), shift: [0.0; 3] };
    let (lo, hi) = lines(&ends, way).bounds();
    let body = Rect { s: (lo[2], hi[2]), t: (lo[0], hi[0]) };
    let t = (lo[0] + hi[0]) / 2.0;
    let level = |s: Seat, side: f64| if (s.near - side).abs() < LEVEL { Seat { near: side, ..s } } else { s };
    // The top block, or the bottom one where the part stands too unevenly behind a gate in the top.
    let gate_in = |top: bool| seat(&columns, t, h, gate_width, gate_depth, false, top).map(|g| level(g, body.s.0)).filter(|g| g.far - g.near <= land);
    let gate = gate_in(true).or_else(|| gate_in(false)).ok_or_else(|| {
        ("gate_side", format!("on this side the part does not stand behind all of a {} x {} mm gate at the parting: choose another gate side or parting, or a smaller gate", r(gate_width), r(gate_depth)))
    })?;
    let vent = match z.choice.vent {
        None => None,
        Some(d) => Some([gate.top, !gate.top].into_iter().find_map(|top| seat(&columns, t, h, VENT_WIDTH, d, true, top)).map(|v| level(v, body.s.1)).ok_or_else(|| {
            ("block_vent_depth", "opposite the gate the part does not stand behind all of the vent at the parting: choose another gate side or parting, or a vent depth of 0 for none".to_string())
        })?),
    };
    let runner_end = gate.near - land;
    let sprue_end = runner_end - runner_length;

    // The outside, in whole millimetres to saw: the sprue in the middle, the parting where it is.
    let start = (sprue_end - z.wall).min(body.s.0 - z.wall);
    let half = whole(t - body.t.0 + z.wall);
    let outside = Rect { s: (start, start + whole(body.s.1 + z.wall - start)), t: (t - half, t + half) };
    let w = (h - whole(h - part.min[2] + z.wall), h + whole(part.max[2] + z.wall - h));

    // The part in the way of the sprue, the runner or the gate, read off every triangle: a thin rib
    // falls between any lines.
    let boxed = |d: f64, until: f64| {
        let x = d / 2.0 + MIN_MATERIAL;
        ([t - x, h - x, outside.s.0 - PAST], [t + x, h + x, until])
    };
    let (g0, g1) = if gate.top { (h, h + gate_depth) } else { (h - gate_depth, h) };
    let feed = [
        boxed(sprue, sprue_end + MIN_MATERIAL.min(runner_length)),
        boxed(runner, runner_end + land / 2.0),
        ([t - gate_width / 2.0, g0, runner_end], [t + gate_width / 2.0, g1, gate.near - LEVEL]),
    ];
    if turned.triangles.iter().any(|x| feed.iter().any(|&(a, b)| touches(x.map(|i| turned.points[i]).to_vec(), a, b))) {
        return Err(("gate_side", "the part reaches out beside the gate, where the gate, the runner or the sprue would run into it or leave too little metal: choose another gate side".into()));
    }

    // Opposite corners, the one by the sprue further in: turned round, the holes don't line up.
    let c = z.wall / 2.0;
    let pins = if hole > 0.0 { vec![(outside.s.1 - c, outside.t.0 + c), (outside.s.0 + c + 1.5 * hole, outside.t.1 - c)] } else { Vec::new() };
    // The other two corners.
    let pry = [
        Rect { s: (outside.s.1 - CORNER - PRY[0], outside.s.1 - CORNER), t: (outside.t.1 - PRY[1], outside.t.1) },
        Rect { s: (outside.s.0 + CORNER, outside.s.0 + CORNER + PRY[0]), t: (outside.t.0, outside.t.0 + PRY[1]) },
    ];
    let out = Layout { way, sizes: *z, outside, w, h, t, sprue_end, runner_end, gate, vent, pins, pry };
    out.check(&body)?;
    Ok(out)
}

impl Layout {
    /// Every hole and slot inside the blocks and clear of the others, and the blocks closing one
    /// way only.
    fn check(&self, body: &Rect) -> Result<(), (&'static str, String)> {
        let (hole, o) = (self.sizes.hole(), &self.outside);
        let band = |d: f64| (self.t - d / 2.0, self.t + d / 2.0);
        let holes: Vec<Rect> = self.pins.iter().map(|&p| Rect::round(p, hole)).collect();
        let mut fixed = vec![("the part", *body), ("the sprue", Rect { s: (o.s.0, self.runner_end), t: band(self.sizes.sprue_cut()) })];
        fixed.extend(self.vent.map(|v| ("the vent", Rect { s: (v.stop, o.s.1), t: band(VENT_WIDTH) })));
        let mut near: Vec<(&str, &str, f64)> = Vec::new();
        for x in &holes {
            near.push(("the pin holes", "the blocks' edges", [x.s.0 - o.s.0, o.s.1 - x.s.1, x.t.0 - o.t.0, o.t.1 - x.t.1].into_iter().fold(f64::INFINITY, f64::min)));
            near.extend(fixed.iter().map(|(what, y)| ("the pin holes", *what, x.gap(y))));
            near.extend(self.pry.iter().map(|y| ("the pin holes", "the pry slots", x.gap(y))));
        }
        for x in &self.pry {
            near.push(("the pry slots", "the blocks' ends", (x.s.0 - o.s.0).min(o.s.1 - x.s.1)));
            near.extend(fixed.iter().map(|(what, y)| ("the pry slots", *what, x.gap(y))));
        }
        if let [a, b] = holes[..] {
            near.push(("the pin holes", "each other", a.gap(&b)));
        }
        if let Some((a, b, _)) = near.iter().find(|x| x.2 < MIN_MATERIAL - 1e-9) {
            let fix = if *a == "the pin holes" { "a thicker wall, or a smaller Key diameter" } else { "a thicker wall" };
            return Err(("wall", format!("{a} would come within {MIN_MATERIAL} mm of {b}: {fix}")));
        }
        if self.closes_turned() {
            return Err(("key_diameter", "turned round, the pin holes would still line up, so the blocks could close the wrong way: a smaller Key diameter".into()));
        }
        Ok(())
    }

    /// Whether both pin holes meet a hole again with one block turned about the opening.
    fn closes_turned(&self) -> bool {
        let o = &self.outside;
        let c = ((o.s.0 + o.s.1) / 2.0, (o.t.0 + o.t.1) / 2.0);
        let turns: [fn(f64, f64) -> (f64, f64); 3] = [|x, y| (-y, x), |x, y| (-x, -y), |x, y| (y, -x)];
        !self.pins.is_empty()
            && turns.iter().any(|turn| {
                self.pins.iter().all(|p| {
                    let q = turn(p.0 - c.0, p.1 - c.1);
                    self.pins.iter().any(|x| (q.0 + c.0 - x.0).hypot(q.1 + c.1 - x.1) < self.sizes.hole())
                })
            })
    }

    /// The sprue's diameter as cut.
    pub fn sprue_cut(&self) -> f64 {
        self.sizes.sprue_cut()
    }

    /// The closed blocks in the frame.
    pub fn block(&self) -> Bounds {
        let (p, q) = (at(self.way, self.outside.s.0, self.outside.t.0), at(self.way, self.outside.s.1, self.outside.t.1));
        Bounds { min: [p.0.min(q.0), p.1.min(q.1), self.w.0], max: [p.0.max(q.0), p.1.max(q.1), self.w.1] }
    }

    /// Along the sprue, across it, and closed along the opening: how the press sees them.
    pub fn size(&self) -> [f64; 3] {
        let o = &self.outside;
        [o.s.1 - o.s.0, o.t.1 - o.t.0, self.w.1 - self.w.0]
    }

    /// From the outside of the bottom block to the parting.
    pub fn bottom(&self) -> f64 {
        self.h - self.w.0
    }

    /// The sprue's middle on the blocks' end, in the frame's (u, v).
    pub fn sprue_at(&self) -> (f64, f64) {
        at(self.way, self.outside.s.0, self.t)
    }

    /// The feed's plastic (mm³) and the area it covers on the parting (mm²).
    pub fn feed(&self) -> (f64, f64) {
        let (z, long) = (&self.sizes, self.sprue_end - self.outside.s.0);
        let (sprue, land) = (z.sprue_cut(), self.gate.far - self.runner_end);
        (
            layout::rod(sprue, long) + layout::rod(z.runner.0, z.runner.1) + z.gate[0] * z.gate[1] * land,
            sprue * long + z.runner.0 * z.runner.1 + z.gate[0] * land,
        )
    }

    /// The sizes to saw, drill and mill, every place measured from the same corner of both blocks.
    pub fn sheet(&self, f: Frame) -> Value {
        let r = plan::round;
        let (o, z) = (&self.outside, &self.sizes);
        let (s, t) = (|x: f64| r(x - o.s.0), |x: f64| r(x - o.t.0));
        let [length, width, _] = self.size();
        let world = |s: f64, t: f64, w: f64| {
            let (u, v) = at(self.way, s, t);
            f.world(u, v, w).map(r)
        };
        let side = |top: bool| if top { "top" } else { "bottom" };
        json!({
            "saw_mm": {"top": [r(length), r(width), r(self.w.1 - self.h)], "bottom": [r(length), r(width), r(self.bottom())]},
            "zero": {
                "at": world(o.s.0, o.t.0, self.h),
                "how": "one corner, the same in both blocks: `along` goes from the sprue's end, `across` from the stop side. Mark it on both, and set the press's end stop against the stop side"
            },
            "drill": {
                "clamped_together": true,
                "pin_holes": self.pins.iter().map(|p| json!({"along": s(p.0), "across": t(p.1)})).collect::<Vec<_>>(),
                "pin_hole_diameter": r(z.hole()),
                "pin_diameter": z.choice.pins.map(|p| p.0),
                "pin_length_at_most": r(self.w.1 - self.w.0),
                "sprue": {"across": t(self.t), "diameter": r(z.sprue_cut()), "deep": s(self.sprue_end)}
            },
            "mill": {
                "runner": {"across": t(self.t), "along": [s(self.sprue_end), s(self.runner_end)], "diameter": z.runner.0, "half_in_each_block": true},
                "gate": {"in": side(self.gate.top), "across": t(self.t), "along": [s(self.runner_end), s(self.gate.stop)], "width": z.gate[0], "deep": z.gate[1]},
                "vent": self.vent.map(|v| json!({"in": side(v.top), "across": t(self.t), "along": [s(v.stop), r(length)], "width": VENT_WIDTH, "deep": z.choice.vent})),
                "ends_in_the_cavity": "the gate and the vent run on a little into the cavity, so that they open into it over their whole width and depth",
                "pry_slots": self.pry.iter().map(|x| json!({"along": [s(x.s.0), s(x.s.1)], "across": [t(x.t.0), t(x.t.1)]})).collect::<Vec<_>>(),
                "pry_slot_deep_in_each_block": PRY[2]
            }
        })
    }

    /// The sheet with what else the job needs: the cutters that fit, worked out from the part (`local`, in
    /// the frame), a test cut for the pins, and the first parts.
    pub fn job(&self, mut sheet: Value, local: &Mesh) -> Value {
        let r = plan::round;
        let z = &self.sizes;
        let cavity: Vec<Value> = [true, false]
            .into_iter()
            .zip(cutters::needs(local, self.h))
            .filter_map(|(top, n)| {
                let n = n?;
                let skipped = n.left_out + n.small;
                let floors = n.depths.len() - 1;
                let small = format!("Not looked at: {} smaller than {} mm²", n.small, cutters::FLOOR);
                let reach = format!("It must reach {} mm down", r(n.deep));
                let how = match n.widest {
                    None => format!("a {} mm cutter, the narrowest tried, does not get into every place: a corner is too sharp for a round cutter, or a place is too narrow. Look at the letters and the thin ribs first", n.narrowest_tried),
                    // No size is named that was not looked at everywhere.
                    Some(d) if !n.sure() => {
                        let mut why = Vec::new();
                        if n.unfollowed > 0 {
                            why.push(format!("At {} of the {} depths looked at, the walls could not all be followed", n.unfollowed, floors + 1));
                        }
                        if n.left_out > 0 {
                            why.push(format!("Not looked at: {} of the {} flat floors, too many for one run, or too narrow a ledge to judge", n.left_out, floors + skipped));
                        }
                        if n.small > 0 {
                            why.push(small);
                        }
                        format!("not sure which cutter gets into every place, so none is named. {}. Measure the narrowest place yourself before you buy a cutter, and take none wider than {d} mm. {reach}", why.join(". "))
                    }
                    Some(d) => {
                        let gets = if skipped == 0 {
                            "gets into every place, at the parting and just above the flat floors".to_string()
                        } else {
                            format!("gets into the places looked at: the parting and just above {floors} of the {} flat floors. {small}. Measure those yourself before you buy a cutter", floors + skipped)
                        };
                        format!("a cutter up to {d} mm wide {gets}. {reach}, and leaves corners round, {} mm in radius", r(d / 2.0))
                    }
                };
                Some(json!({
                    "in": if top { "top" } else { "bottom" }, "widest_mm": n.widest.filter(|_| n.sure()), "narrowest_tried_mm": n.narrowest_tried, "reach_mm": r(n.deep),
                    "looked_at_depths_mm": n.depths.iter().map(|&x| r(x)).collect::<Vec<_>>(), "floors_not_looked_at": skipped, "depths_not_sure": n.unfollowed, "how": how
                }))
            })
            .collect();
        sheet["cutters"] = json!({
            "cavity": cavity,
            "runner_ball_end_mm": z.runner.0,
            "gate_at_most_mm": z.gate[0],
            "vent_at_most_mm": self.vent.map(|_| VENT_WIDTH),
            "not_judged": format!("sloped walls and curved floors: they need a tapered or ball end cutter, or many thin steps. Nor what sticks out less than {} mm", crate::walls::SLIGHT)
        });
        if let [a, b] = self.pins[..] {
            let apart = r((a.0 - b.0).hypot(a.1 - b.1));
            sheet["test_cut"] = json!({
                "pin_holes_apart_mm": apart,
                "how": format!("not sure of your machine? Drill the two pin holes in scrap first, at the places above, and measure from middle to middle: {apart} mm. If yours is off, the cavity and the feed will be off in the same way")
            });
        }
        sheet["first_parts"] = json!(FIRST_PARTS);
        sheet
    }

    /// The sheet's first lines, for the summary.
    pub fn summary(&self) -> String {
        let r = plan::round;
        let [length, width, _] = self.size();
        let (top, bottom) = (r(self.w.1 - self.h), r(self.bottom()));
        let thick = if top == bottom { format!("both {top} mm thick") } else { format!("the top {top} mm thick, the bottom {bottom} mm") };
        let holes = if self.pins.is_empty() { String::new() } else { format!(" Clamp them together and drill two {} mm pin holes through both.", r(self.sizes.hole())) };
        format!(" Saw two blocks {} x {} mm, {thick}.{holes} {UNTRIED}", r(length), r(width))
    }
}

/// A box over `r` on the parting, from `w0` to `w1`, cut from `mold`.
fn slab(mold: &str, f: Frame, way: Way, r: Rect, w0: f64, w1: f64) -> Result<(), PluginError> {
    let (p, q) = (at(way, r.s.0, r.t.0), at(way, r.s.1, r.t.1));
    let (a, b) = (f.world(p.0, p.1, w0), f.world(q.0, q.1, w1));
    let (min, max) = ([0, 1, 2].map(|i| a[i].min(b[i])), [0, 1, 2].map(|i| a[i].max(b[i])));
    run("solid.box", json!({
        "length": max[0] - min[0], "width": max[1] - min[1], "height": max[2] - min[2], "corner": min, "operation": "cut", "targets": [mold]
    }))?;
    Ok(())
}

/// Cuts the feed, the vent, the pin holes and the pry slots, all before the split, so each lies the
/// same in both blocks.
pub fn cut(mold: &str, f: Frame, l: &Layout) -> Result<(), PluginError> {
    let (z, way, o, h) = (&l.sizes, l.way, &l.outside, l.h);
    let into = at(way, 1.0, 0.0);
    for (d, s0, s1) in [(z.sprue_cut(), o.s.0 - PAST, l.sprue_end), (z.runner.0, l.sprue_end - INTO, l.runner_end)] {
        let (u, v) = at(way, s0, l.t);
        run("solid.cylinder", json!({
            "diameter": d, "height": s1 - s0, "base": f.world(u, v, h), "axis": f.world(into.0, into.1, 0.0), "operation": "cut", "targets": [mold]
        }))?;
    }
    let band = |d: f64| (l.t - d / 2.0, l.t + d / 2.0);
    let deep = |top: bool, d: f64| if top { (h, h + d) } else { (h - d, h) };
    let (w0, w1) = deep(l.gate.top, z.gate[1]);
    slab(mold, f, way, Rect { s: (l.runner_end - INTO, l.gate.stop), t: band(z.gate[0]) }, w0, w1)?;
    if let (Some(v), Some(d)) = (l.vent, z.choice.vent) {
        let (w0, w1) = deep(v.top, d);
        slab(mold, f, way, Rect { s: (v.stop, o.s.1 + PAST), t: band(VENT_WIDTH) }, w0, w1)?;
    }
    for (k, x) in l.pry.iter().enumerate() {
        let t = if k == 0 { (x.t.0, x.t.1 + PAST) } else { (x.t.0 - PAST, x.t.1) };
        slab(mold, f, way, Rect { s: x.s, t }, h - PRY[2], h + PRY[2])?;
    }
    for &(s, t) in &l.pins {
        let (u, v) = at(way, s, t);
        features::hole(mold, f, u, v, l.w.0 - PAST, l.w.1, z.hole())?;
    }
    Ok(())
}

/// A line along the opening that meets an undercut: where it is, the part's material along it, and
/// whether it is the top block (else the bottom) that would lock.
struct Locked {
    at: (f64, f64),
    runs: Vec<(f64, f64)>,
    top: bool,
}

/// The most undercuts to confirm at once: two points each, and 256 a call.
const CONFIRM: usize = 128;

/// The undercuts on a line through the middle of each triangle that is not upright, those on the
/// triangles biggest seen along the opening first and [`CONFIRM`] at most: a bead, groove or hole
/// that falls between the survey's lines has triangles of its own, and the thousands of almost
/// upright slivers of a round wall with a hole in it must not crowd them out. The least size is
/// the one [`Survey::undercuts`] uses.
fn on_triangles(local: &Mesh, height: f64, h: f64) -> Vec<Locked> {
    let (tol, least) = (1e-3 * height.max(1.0), (0.01 * height).max(0.3));
    let columns = Columns::new(local);
    let mut out = Vec::new();
    for t in &local.triangles {
        let [a, b, c] = t.map(|i| local.points[i]);
        let n = cross([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
        if n[2].abs() <= 1e-6 * n.iter().map(|x| x * x).sum::<f64>().sqrt() {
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
    let points: Vec<[f64; 3]> = some
        .iter()
        .flat_map(|x| {
            let (u, v) = x.at;
            let (lo, hi) = Survey::gap(&x.runs, h, x.top);
            // The material past the gap, that the block would catch on.
            let beyond = x.runs.iter().find(|r| if x.top { r.0 == hi } else { r.1 == lo }).map_or(h, |r| (r.0 + r.1) / 2.0);
            [f.world(u, v, (lo + hi) / 2.0), f.world(u, v, beyond)]
        })
        .collect();
    let reply = run("inspect.classify_points", json!({"body": body, "points": points}))?;
    let class = |k: usize| reply["results"][k]["class"].as_str().unwrap_or("");
    Ok(some.into_iter().enumerate().filter(|(k, _)| class(2 * k) == "outside" && class(2 * k + 1) != "outside").map(|x| x.1).collect())
}

/// Refuses a part (its cavity `body`, still whole) that would lock in a block: these blocks have
/// nothing that pulls out sideways.
pub fn refuse_undercuts(body: &str, f: Frame, local: &Mesh, survey: &Survey, h: f64) -> Result<(), PluginError> {
    let found = survey.undercuts(|_, _| h);
    let some = found.iter().step_by(found.len().div_ceil(CONFIRM).max(1));
    let mut locked = confirmed(body, f, h, some.map(|x| Locked { at: survey.grid.column(x.column), runs: survey.runs[x.column].clone(), top: x.top }).collect())?;
    if locked.is_empty() {
        locked = confirmed(body, f, h, on_triangles(local, survey.grid.bounds.size(2), h))?;
    }
    if locked.is_empty() {
        return Ok(());
    }
    let places: Vec<String> = [("bottom", false), ("top", true)]
        .into_iter()
        .filter_map(|(half, top)| {
            let x = locked.iter().find(|x| x.top == top)?;
            Some(format!("{half} block near {}", json!(f.world(x.at.0, x.at.1, h).map(plan::round))))
        })
        .collect();
    Err(invalid(
        "two_blocks",
        format!("the part has undercuts ({}), and two plain blocks could not come off it: try another Opens along or parting, change the part, or turn off Two plain blocks and use side actions", places.join("; ")),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    const X: Way = Way { axis: 0, sign: -1.0 };

    fn sizes() -> Sizes {
        Sizes { choice: Choice { pins: Some((8.0, 0.1)), vent: Some(0.02) }, wall: 15.0, sprue: 3.5, runner: (4.0, 8.0), gate: [3.0, 1.0, 1.5] }
    }

    fn planned_at(m: &Mesh, h: f64, way: Way, z: &Sizes) -> Result<Layout, (&'static str, String)> {
        let (min, max) = m.bounds();
        plan(m, &Bounds { min, max }, h, way, z)
    }

    /// The 30 x 20 x 10 mm test block, parted halfway.
    fn planned(z: &Sizes) -> Result<Layout, (&'static str, String)> {
        planned_at(&cuboid([0.0; 3], [30.0, 20.0, 10.0]), 5.0, X, z)
    }

    #[test]
    fn a_plain_block_comes_out_in_whole_millimetres_to_saw() {
        let l = planned(&sizes()).unwrap();
        // 15 sprue, 8 runner, 1.5 gate, 30 part, 15 wall: 69.5, so 70.
        assert_eq!(l.size(), [70.0, 50.0, 40.0]);
        assert_eq!((l.sprue_end, l.runner_end, l.w), (-9.5, -1.5, (-15.0, 25.0)));
        let s = l.sheet(Frame::new(2));
        assert_eq!(s["saw_mm"]["top"], json!([70.0, 50.0, 20.0]));
        assert_eq!(s["drill"]["pin_holes"], json!([{"along": 62.5, "across": 7.5}, {"along": 19.8, "across": 42.5}]));
        assert_eq!(s["drill"]["sprue"], json!({"across": 25.0, "diameter": 5.0, "deep": 15.0}));
        assert_eq!(l.summary(), format!(" Saw two blocks 70 x 50 mm, both 20 mm thick. Clamp them together and drill two 8.2 mm pin holes through both. {UNTRIED}"));
        // The feed by hand: 5 mm sprue 15 long, 4 mm runner 8 long, 3 x 1 x 1.5 mm gate.
        let pi = std::f64::consts::PI;
        assert!((l.feed().0 - (6.25 * 15.0 * pi + 4.0 * 8.0 * pi + 4.5)).abs() < 1e-9);
    }

    #[test]
    fn the_job_names_the_cutters_the_test_cut_and_the_first_parts() {
        let m = cuboid([0.0; 3], [30.0, 20.0, 10.0]);
        let l = planned(&sizes()).unwrap();
        let s = l.job(l.sheet(Frame::new(2)), &m);
        // Half of the 20 mm wide block is in each: a 20 mm cutter just fits, 5 mm deep.
        for (k, side) in ["top", "bottom"].into_iter().enumerate() {
            let c = &s["cutters"]["cavity"][k];
            assert_eq!((&c["in"], &c["widest_mm"], &c["reach_mm"]), (&json!(side), &json!(20.0), &json!(5.0)));
        }
        assert_eq!((&s["cutters"]["runner_ball_end_mm"], &s["cutters"]["gate_at_most_mm"], &s["cutters"]["vent_at_most_mm"]), (&json!(4.0), &json!(3.0), &json!(1.27)));
        // The holes at 62.5, 7.5 and 19.8, 42.5: 42.7 and 35 apart, so 55.211 by Pythagoras.
        assert_eq!(s["test_cut"]["pin_holes_apart_mm"], json!(55.211));
        assert!(s["first_parts"].as_array().is_some_and(|x| x.len() == 4) && s["saw_mm"]["top"][0] == 70.0);
        // No pins, nothing to test; no vent, no cutter for it.
        let l = planned(&Sizes { choice: Choice { pins: None, vent: None }, ..sizes() }).unwrap();
        let s = l.job(l.sheet(Frame::new(2)), &m);
        assert!(s["test_cut"].is_null() && s["cutters"]["vent_at_most_mm"].is_null());
    }

    #[test]
    fn the_sheet_says_every_place_only_when_every_floor_was_looked_at() {
        let l = planned(&sizes()).unwrap();
        let plate = cuboid([0.0, 0.0, 5.0], [30.0, 20.0, 8.0]);
        let how = |m: &Mesh| {
            let s = l.job(l.sheet(Frame::new(2)), m);
            let c = &s["cutters"]["cavity"][0];
            assert_eq!(c["widest_mm"].is_null(), c["how"].as_str().unwrap().starts_with("not sure"));
            (c["floors_not_looked_at"].as_u64().unwrap(), c["how"].as_str().unwrap().to_string())
        };
        let (n, all) = how(&plate);
        assert!(n == 0 && all.contains("gets into every place"), "{all}");
        // Two posts 0.6 mm square, under 0.5 mm² each.
        let post = |u: f64, top: f64| cuboid([u, 9.0, 8.0], [u + 0.6, 9.6, top]);
        let (n, some) = how(&Mesh::merged(&[plate, post(9.0, 9.0), post(15.0, 10.0)]));
        assert!(n == 2 && !some.contains("every place") && some.contains("just above 1 of the 3 flat floors. Not looked at: 2 smaller than 0.5 mm²"), "{some}");
        // Nor when its walls don't close: here half of one side is missing.
        let mut open = cuboid([0.0, 0.0, 5.0], [30.0, 20.0, 8.0]);
        open.triangles.pop();
        let (n, open) = how(&open);
        assert!(n == 0 && open.contains("so none is named. At 2 of the 2 depths looked at, the walls could not all be followed. Measure"), "{open}");
        // Nor when there are too many floors for one run: stairs with 300 steps.
        let stairs: Vec<Mesh> = (0..300).map(|k| (0.75 * k as f64, 5.0 + 0.1 * k as f64)).map(|(u, w)| cuboid([u, 0.0, w], [260.0, 200.0, w + 0.1])).collect();
        let (n, many) = how(&Mesh::merged(&stairs));
        assert!(n > 50 && many.contains("so none is named. Not looked at: "), "{many}");
    }

    #[test]
    fn every_gate_side_gives_the_same_blocks_round_the_part() {
        let m = cuboid([0.0; 3], [30.0, 20.0, 10.0]);
        for (axis, sign, size) in [(0, -1.0, [70.0, 50.0, 40.0]), (0, 1.0, [70.0, 50.0, 40.0]), (1, -1.0, [60.0, 60.0, 40.0]), (1, 1.0, [60.0, 60.0, 40.0])] {
            let l = planned_at(&m, 5.0, Way { axis, sign }, &sizes()).unwrap();
            assert_eq!(l.size(), size);
            let b = l.block();
            assert!((0..3).all(|i| b.min[i] <= -15.0 && b.max[i] >= [30.0, 20.0, 10.0][i] + 15.0), "{b:?}");
        }
    }

    #[test]
    fn the_blocks_close_one_way_only() {
        let mut l = planned(&sizes()).unwrap();
        assert!(!l.closes_turned());
        // Without the shift they would close half a turn round too.
        l.pins[1].0 = l.outside.s.0 + 7.5;
        assert!(l.closes_turned());
        // Whatever the part, on square blocks as well, a plan that is given closes one way only.
        for a in 1..30 {
            for b in 1..30 {
                let m = cuboid([0.0; 3], [2.0 * a as f64, 3.0 + 2.0 * b as f64, 10.0]);
                if let Ok(l) = planned_at(&m, 5.0, X, &sizes()) {
                    assert!(!l.closes_turned(), "{a} {b}");
                }
            }
        }
    }

    #[test]
    fn the_gate_and_the_vent_go_in_the_block_that_has_the_part() {
        let m = cuboid([0.0; 3], [30.0, 20.0, 10.0]);
        let on = |h: f64| planned_at(&m, h, X, &sizes()).unwrap();
        // Parted on its base the part is all in the top block; on its top, in the bottom one.
        assert!(on(0.0).gate.top && on(0.0).vent.unwrap().top);
        assert!(!on(10.0).gate.top && !on(10.0).vent.unwrap().top);
        assert_eq!(on(0.0).bottom(), 15.0);
        assert_eq!(on(0.0).gate, Seat { near: 0.0, far: 0.0, stop: 0.5, top: true });
        assert_eq!(on(0.0).vent, Some(Seat { near: 30.0, far: 30.0, stop: 29.5, top: true }));
        // Off the part there is nothing to gate.
        assert_eq!(planned_at(&m, 12.0, X, &sizes()).unwrap_err().0, "gate_side");
    }

    #[test]
    fn a_step_above_the_gate_puts_it_in_the_bottom_block() {
        // The review's case: 30 x 20 x 10 mm with X 0 to 3 gone above Z 5.6, and the same upside down.
        let step = |a: f64, b: f64| Mesh::merged(&[cuboid([0.0, 0.0, a], [3.0, 20.0, b]), cuboid([3.0, 0.0, 0.0], [30.0, 20.0, 10.0])]);
        let l = planned_at(&step(0.0, 5.6), 5.0, X, &sizes()).unwrap();
        assert_eq!(l.gate, Seat { near: 0.0, far: 0.0, stop: 0.5, top: false });
        assert_eq!(l.sheet(Frame::new(2))["mill"]["gate"]["in"], "bottom");
        assert!(planned_at(&step(4.4, 10.0), 5.0, X, &sizes()).unwrap().gate.top);
        // Uneven on both sides of the parting: no gate.
        assert_eq!(planned_at(&step(4.4, 5.6), 5.0, X, &sizes()).unwrap_err().0, "gate_side");
    }

    #[test]
    fn the_sheet_ends_the_gate_and_the_vent_where_they_are_cut() {
        // Both ends slope 1 mm in for each mm up, like a cone's side seen along the feed.
        let mut m = cuboid([0.0; 3], [30.0, 20.0, 10.0]);
        for p in &mut m.points {
            if p[2] > 5.0 {
                p[0] += if p[0] < 15.0 { 10.0 } else { -10.0 };
            }
        }
        let l = planned_at(&m, 0.0, X, &sizes()).unwrap();
        // The gate is 1 mm deep, so the part is 1.05 mm in just over it: 0.5 mm more opens all of it.
        assert!((l.gate.stop - 1.55).abs() < 1e-6, "{:?}", l.gate);
        let mill = &l.sheet(Frame::new(2))["mill"];
        let from = l.outside.s.0;
        assert_eq!(mill["gate"]["along"], json!([l.runner_end - from, l.gate.stop - from].map(plan::round)));
        let v = l.vent.unwrap();
        assert!(v.stop < v.far);
        assert_eq!(mill["vent"]["along"], json!([v.stop - from, l.size()[0]].map(plan::round)));
    }

    #[test]
    fn sizes_that_do_not_go_together_are_refused_with_the_fix() {
        let with = |change: &dyn Fn(&mut Sizes)| {
            let mut z = sizes();
            change(&mut z);
            planned(&z)
        };
        let (field, e) = with(&|z| z.wall = 11.0).unwrap_err();
        assert!(field == "wall" && e.contains("at least 11.2 mm"), "{e}");
        assert!(with(&|z| z.wall = 11.2).is_ok());
        assert_eq!(with(&|z| z.gate[0] = 4.0).unwrap_err().0, "gate_width");
        // No pins, no vent: a thin wall will do.
        let l = with(&|z| (z.wall, z.choice) = (6.0, Choice { pins: None, vent: None })).unwrap();
        assert!(l.pins.is_empty() && l.vent.is_none() && !l.summary().contains("drill"));
        assert_eq!(l.sheet(Frame::new(2))["mill"]["vent"], Value::Null);
    }

    #[test]
    fn big_pins_never_break_out_of_the_blocks() {
        for d in 1..60 {
            let mut z = sizes();
            z.choice.pins = Some((d as f64, 0.25));
            z.wall = 1.5 * d as f64 + 6.0;
            for m in [cuboid([0.0; 3], [2.0, 6.0, 4.0]), cuboid([0.0; 3], [30.0, 20.0, 10.0])] {
                if let Ok(l) = planned_at(&m, 2.0, X, &z) {
                    let (o, r) = (l.outside, z.hole() / 2.0 + MIN_MATERIAL - 1e-9);
                    assert!(l.pins.iter().all(|p| p.0 - r >= o.s.0 && p.0 + r <= o.s.1 && p.1 - r >= o.t.0 && p.1 + r <= o.t.1), "{d}");
                }
            }
        }
    }

    #[test]
    fn a_thin_rib_in_the_way_of_the_feed_is_found() {
        let with = |a: [f64; 3], b: [f64; 3]| planned_at(&Mesh::merged(&[cuboid([0.0; 3], [30.0, 20.0, 10.0]), cuboid(a, b)]), 5.0, X, &sizes());
        // The 4 mm runner needs 2 + 1.5 mm beside its middle, at y = 10 and z = 5.
        assert_eq!(with([-6.0, 13.0, 2.0], [1.0, 13.4, 8.0]).unwrap_err().0, "gate_side");
        assert!(with([-6.0, 13.6, 2.0], [1.0, 14.0, 8.0]).is_ok());
        // A needle right in the runner, away from its outside.
        assert!(with([-6.0, 9.9, 4.8], [-4.0, 10.2, 5.1]).is_err());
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
        let found = on_triangles(&bar(1.0), 6.0, 3.0);
        assert!(!found.is_empty() && found.iter().all(|x| x.top && x.at.0 > 49.5 && x.at.0 < 50.5));
        // Parted above the slot, the bottom block is the one that locks.
        let found = on_triangles(&bar(1.0), 6.0, 5.5);
        assert!(!found.is_empty() && found.iter().all(|x| !x.top));
        // Under the least size, or with no slot, nothing does.
        assert!(on_triangles(&bar(0.29), 6.0, 3.0).is_empty());
        assert!(on_triangles(&cuboid([0.0; 3], [100.0, 20.0, 6.0]), 6.0, 3.0).is_empty());
    }
}
