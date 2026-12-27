//! The sand pattern: what is pressed into the sand to leave the shape the metal fills.
//!
//! 1. copy the part, larger by the metal's shrinkage, with extra metal on the faces that are machined;
//! 2. for a straight round through hole that lies in the parting, join the seat of the core that
//!    [`crate::sandcore`] makes for it: it closes the hole and makes the core prints;
//! 3. refuse a shape that locks in the sand ([`locks`]);
//! 4. take off the rounds that run into upright walls (SolidCraft can't tilt a wall with a round on it),
//!    split at the flat parting, tilt the upright walls ([`walls`]), and put the rounds back;
//! 5. read the halves back: every wall's draft, and that both halves meet at the parting;
//! 6. lay out the frames of [`crate::flask`] with its own layout, with so much more sand set there that the
//!    sand asked for is left round the finished pattern, and read that back on all six sides;
//! 7. as asked, dowel holes and dowels for a loose split pattern, placed in the finished halves, or both
//!    halves on the two sides of one board that fits those frames;
//! 8. as asked, for a small aluminum part, the patterns of the way the metal goes in ([`crate::pouring`]):
//!    runner and gates on the board, the sprue with its basin and the feeder as loose pieces;
//! 9. the job sheet.
//!
//! Draft is always added metal: a wall keeps its size where it is farthest from the parting, and what it
//! gains at the parting is the same in both halves, so they still meet there.
//!
//! The numbers from a book are from the US Navy training course "Patternmaker 3 & 2", NAVTRA 10578-C (1973),
//! with the printed page beside each.

use crate::casting::{self, flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::flask::{self, Fit};
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::{Columns, Mesh, cross, dot, sub};
use crate::plan::{self, Bounds, Frame, Grid, LEVEL};
use crate::pouring;
use crate::sandcore;
use crate::survey::{self, Survey};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashMap;
use std::f64::consts::TAU;

type V3 = [f64; 3];

/// A metal's name in the dialog, in the reply, and how much larger its pattern is made: inches per foot,
/// table 10-1, page 303. For cast iron the table gives 1/10 to 1/8.
const METALS: [(&str, &str, f64); 5] = [
    ("cast-iron", "cast iron", 1.0 / 8.0),
    ("steel", "steel", 1.0 / 4.0),
    ("aluminum", "aluminum", 5.0 / 32.0),
    ("brass", "brass", 3.0 / 16.0),
    ("bronze", "bronze", 3.0 / 16.0),
];
const BOOK: &str = "US Navy course Patternmaker 3 & 2, NAVTRA 10578-C, 1973";

/// The same as [`flask`]'s and the casting mold's, so all of them find the same widest place.
const GRID: usize = 32;
/// How far (mm) a face may hang over sand, and how far it may be from the parting, and still count as
/// rounding of the triangles: less than a grain of sand. Our choice.
const OVERHANG: f64 = 0.1;
/// Two faces that meet at less than this (degrees) run smoothly into each other: the first strip of a
/// round's triangles is half a strip off the wall it starts from.
const SMOOTH: f64 = 40.0;
/// How far (mm) a point may be from a face it is on: the triangles' corners are on the faces.
const ON: f64 = 2e-3;
/// The least a half may be off at the parting (mm): two of them make the 0.01 mm that the halves may be
/// off from each other.
const MEET: f64 = 0.005;
/// Material round a dowel hole, and past its end (mm). Our choice.
const DOWEL_WALL: f64 = 2.0;
/// The dowels' play in the drag half, all round (mm), and what they are short in each hole. Our choice.
const DOWEL_PLAY: f64 = 0.15;
const DOWEL_SHORT: f64 = 0.5;
/// The second dowel's diameter over the first's. Our choice.
const SECOND_DOWEL: f64 = 2.0 / 3.0;
/// How far the cope's tongues must still reach into the drag with the board between (mm). Our choice.
const LEAST_GRIP: f64 = 10.0;
/// The most sand on a side that the frames' dialog takes (mm).
const MOST_SAND: f64 = 1000.0;
/// Extra metal drawn out of a face starts this far inside the part (mm). Without it, SolidCraft can leave the
/// round corners a hair off true, and then can't make cones of them for the draft.
const OVERLAP: f64 = 0.1;
/// The least sand on a side that the dialog takes (mm).
const LEAST_SAND: f64 = 10.0;
/// A place this many times as thick as most of the part is told as thick. Our choice.
const THICK: f64 = 1.5;
/// The thin sheet that tells Sand frames how wide the pouring patterns reach (mm).
const SHEET: f64 = 1.0;
/// SolidCraft counts bodies that touch along a wall as sharing next to nothing (mm³).
const TOUCH_MM3: f64 = 0.01;
const COPE_COLOUR: &str = "#d9b27c";
const DRAG_COLOUR: &str = "#b5483a";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    Loose,
    Board,
}

#[derive(Clone, Debug)]
pub struct Options {
    /// The frames' own settings: the part, the parting and the sand.
    pub frames: flask::Options,
    pub core: sandcore::Options,
    pub prints: bool,
    pub metal: &'static str,
    /// How much larger the pattern is, as a share of the part.
    pub shrink: f64,
    pub finish: Vec<(String, V3)>,
    pub allowance: f64,
    pub draft: f64,
    pub inside: f64,
    pub rounds: bool,
    pub form: Form,
    pub board: f64,
    pub dowel: f64,
    pub pour: pouring::Options,
    pub hide_part: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let within = |k: &str, d: f64, lo: f64, hi: f64, unit: &str| {
            let x = num(p, k, d);
            if (lo..=hi).contains(&x) { Ok(x) } else { Err(invalid(k, format!("must be between {lo} and {hi} {unit}"))) }
        };
        let key = p.get("metal").and_then(Value::as_str).unwrap_or("cast-iron");
        let typed = within("shrink", 1.3, 0.0, 10.0, "%")?;
        let (metal, shrink) = match METALS.iter().find(|m| m.0 == key) {
            Some(m) => (m.1, m.2 / 12.0),
            None if key == "other" => ("your metal", typed / 100.0),
            None => return Err(invalid("metal", format!("`{key}` is not a metal in the list: choose other and type its shrinkage"))),
        };
        // The core's box is made by Sand core, with settings of its own.
        let mut core = p.clone();
        core["keys"] = json!(false);
        core["bolts"] = json!(false);
        let finish = p["finish_faces"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| Some((f["body"].as_str()?.to_string(), host::triple(&f["point"])?)))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| invalid("finish_faces", "pick faces of the part"))?;
        let draft = within("draft", 1.0, 0.1, 10.0, "degrees")?;
        let inside = within("inside_draft", 2.0, 0.1, 15.0, "degrees")?;
        if inside < draft {
            return Err(invalid("inside_draft", format!("must be at least the draft of the outside walls, {draft} degrees: the sand in a pocket tears more easily")));
        }
        let form = match p.get("form").and_then(Value::as_str).unwrap_or("loose") {
            "loose" => Form::Loose,
            "board" => Form::Board,
            other => return Err(invalid("form", format!("`{other}` is not loose or board"))),
        };
        Ok(Options {
            frames: flask::Options::read(p)?,
            core: sandcore::Options::read(&core)?,
            prints: flag(p, "core_prints", true),
            metal,
            shrink,
            finish,
            allowance: within("allowance", 0.0, 0.0, 25.0, "mm")?,
            draft,
            inside,
            rounds: flag(p, "rework_rounds", true),
            form,
            board: within("board_thickness", 19.05, 3.0, 100.0, "mm")?,
            dowel: positive(p, "dowel_diameter", 6.0)?,
            pour: pouring::Options::read(p, key, form == Form::Board)?,
            hide_part: flag(p, "hide_part", true),
        })
    }
}

/// What a face of the body lies on, from `model.faces`.
#[derive(Clone, Debug, PartialEq)]
enum Shape {
    Plane { n: V3 },
    Cylinder { at: V3, axis: V3, r: f64 },
    Cone { apex: V3, axis: V3, half: f64 },
    Sphere { at: V3, r: f64 },
    Torus { at: V3, axis: V3, major: f64, minor: f64 },
    Other,
}

#[derive(Clone, Debug)]
struct Face {
    name: String,
    point: V3,
    shape: Shape,
}

fn unit(a: V3) -> V3 {
    let len = dot(a, a).sqrt();
    a.map(|x| x / len)
}

/// How far a point is along an axis, and how far off it.
fn along(p: V3, at: V3, axis: V3) -> (f64, f64) {
    let d = sub(p, at);
    let t = dot(d, axis);
    let off = sub(d, axis.map(|x| x * t));
    (t, dot(off, off).sqrt())
}

impl Shape {
    /// How far a point is from the surface; nothing for a surface with no numbers.
    fn off(&self, point: V3, p: V3) -> Option<f64> {
        Some(match *self {
            Shape::Plane { n } => dot(sub(p, point), n).abs(),
            Shape::Cylinder { at, axis, r } => (along(p, at, axis).1 - r).abs(),
            Shape::Cone { apex, axis, half } => {
                let (t, off) = along(p, apex, axis);
                (off * half.cos() - t * half.sin()).abs()
            }
            Shape::Sphere { at, r } => (dot(sub(p, at), sub(p, at)).sqrt() - r).abs(),
            Shape::Torus { at, axis, major, minor } => {
                let (t, off) = along(p, at, axis);
                (t.hypot(off - major) - minor).abs()
            }
            Shape::Other => return None,
        })
    }
}

/// How much a triangle's normal looks up (its Z part): the true surface's where it lies on a cylinder or a
/// cone, whose triangles lean a little even where the wall is upright.
fn looks_up(t: &[V3; 3], n: V3, faces: &[Face]) -> f64 {
    let mid = [0, 1, 2].map(|i| (t[0][i] + t[1][i] + t[2][i]) / 3.0);
    let on = |f: &&Face| t.iter().all(|&p| f.shape.off(f.point, p).is_some_and(|d| d < ON));
    let true_normal = faces.iter().filter(|f| matches!(f.shape, Shape::Cylinder { .. } | Shape::Cone { .. })).find(on).map(|f| {
        let (at, axis, half) = match f.shape {
            Shape::Cone { apex, axis, half } => (apex, axis, half),
            Shape::Cylinder { at, axis, .. } => (at, axis, 0.0),
            _ => unreachable!(),
        };
        let d = sub(mid, at);
        let level = unit(sub(d, axis.map(|x| x * dot(d, axis))));
        [0, 1, 2].map(|i| level[i] * half.cos() - axis[i] * half.sin())
    });
    match true_normal {
        Some(m) if dot(m, n).abs() > 0.9 => m[2] * dot(m, n).signum(),
        _ => n[2],
    }
}

fn faces_in(reply: &Value) -> Vec<Face> {
    let read = |f: &Value| {
        let shape = |f: &Value| -> Option<Shape> {
            let v = |k: &str, w: &str| host::triple(&f[k][w]);
            Some(match f["surface_type"].as_str()? {
                "cylinder" => Shape::Cylinder { at: v("cylinder", "origin")?, axis: unit(v("cylinder", "axis")?), r: f["cylinder"]["radius"].as_f64()? },
                "cone" => Shape::Cone { apex: v("cone", "apex")?, axis: unit(v("cone", "axis")?), half: f["cone"]["half_angle_deg"].as_f64()?.to_radians() },
                "sphere" => Shape::Sphere { at: v("sphere", "center")?, r: f["sphere"]["radius"].as_f64()? },
                "torus" => Shape::Torus { at: v("torus", "center")?, axis: unit(v("torus", "axis")?), major: f["torus"]["major"].as_f64()?, minor: f["torus"]["minor"].as_f64()? },
                _ => Shape::Plane { n: unit(host::triple(&f["plane_normal"])?) },
            })
        };
        Some(Face { name: f["name"].as_str().unwrap_or("").to_string(), point: host::triple(&f["point"])?, shape: shape(f).unwrap_or(Shape::Other) })
    };
    reply["faces"].as_array().into_iter().flatten().filter_map(read).collect()
}

fn faces_of(body: &str) -> Result<Vec<Face>, PluginError> {
    Ok(faces_in(&run("model.faces", json!({"body": body}))?))
}

/// A body's triangles where they really are ([`host::part_mesh`] moves them to meet the body's box).
fn true_mesh(body: &str, min: V3, max: V3) -> Result<Mesh, PluginError> {
    let mut mesh = host::part_mesh(body, min, max)?;
    mesh.translate(mesh.shift.map(|s| -s));
    Ok(mesh)
}

/// A name's parts between `|`, leaving alone what is in brackets.
fn split_names(s: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0, 0);
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '|' if depth == 0 => {
                out.push(&s[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

/// A face's name without what later steps put behind it (`F2:side@F5.1#2`).
fn base(name: &str) -> &str {
    let mut depth = 0;
    for (i, c) in name.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            '@' | '#' if depth == 0 => return &name[..i],
            _ => {}
        }
    }
    name
}

/// The two faces a round was made between, from its name (`F3:blend(F2:side:l4|F2:side:l5)@F5.1`): only
/// a round that SolidCraft made has them, and only that can be put back.
fn parents(name: &str) -> Option<[String; 2]> {
    let b = base(name);
    let inner = b.split_once(":blend(")?.1.strip_suffix(')')?;
    let two = split_names(inner);
    (two.len() == 2).then(|| [base(two[0]).to_string(), base(two[1]).to_string()])
}

/// A surface that stands along the pull, seen from above.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    /// Its outward direction, and how far out it is.
    Flat { n: [f64; 2], d: f64 },
    /// Its middle and radius; `hollow` when the material is outside it. A cone's radius changes: at `z`
    /// it is `r`, and it grows by `grow` for each mm up.
    Round { c: [f64; 2], r: f64, hollow: bool, z: f64, grow: f64 },
}

impl Line {
    /// Whether a triangle with this normal is on it.
    fn holds(&self, t: &[V3; 3], n: V3) -> bool {
        match *self {
            Line::Flat { n: w, d } => {
                n[2].abs() < 1e-4 && n[0] * w[0] + n[1] * w[1] > 0.9999 && t.iter().all(|p| (p[0] * w[0] + p[1] * w[1] - d).abs() < ON)
            }
            Line::Round { c, r, hollow, z, grow } => {
                let mid = [0, 1].map(|i| (t[0][i] + t[1][i] + t[2][i]) / 3.0 - c[i]);
                (n[0] * mid[0] + n[1] * mid[1] < 0.0) == hollow
                    && n[2].abs() < 0.3
                    && t.iter().all(|p| ((p[0] - c[0]).hypot(p[1] - c[1]) - r - grow * (p[2] - z)).abs() < ON)
            }
        }
    }
    fn same(&self, other: &Line) -> bool {
        match (*self, *other) {
            (Line::Flat { n: a, d }, Line::Flat { n: b, d: e }) => a[0] * b[0] + a[1] * b[1] > 1.0 - 1e-9 && (d - e).abs() < ON,
            (Line::Round { c, r, hollow, z, grow }, Line::Round { c: c2, r: r2, hollow: h2, z: z2, grow: g2 }) => {
                hollow == h2 && (c[0] - c2[0]).hypot(c[1] - c2[1]) < ON && (grow - g2).abs() < 1e-6 && (r + grow * (z2 - z) - r2).abs() < ON
            }
            _ => false,
        }
    }
    /// How much the wall already leans (radians), more than 0 when it lets go of the sand going up.
    fn lean_up(&self) -> f64 {
        match *self {
            Line::Flat { .. } => 0.0,
            Line::Round { hollow, grow, .. } => if hollow { grow.atan() } else { -grow.atan() },
        }
    }
    /// Where it is at the height `h`: a flat's distance out, a round one's radius.
    fn place(&self, h: f64) -> f64 {
        match *self {
            Line::Flat { d, .. } => d,
            Line::Round { r, z, grow, .. } => r + grow * (h - z),
        }
    }
}

/// An upright wall of the pattern, whole: what it lies on, over both halves.
#[derive(Clone, Debug)]
struct Wall {
    line: Line,
    /// A point on it, to say where it is.
    at: V3,
    /// Shut in on all sides, as in a pocket or a hole.
    inside: bool,
    /// How far it reaches from the parting, in the drag and in the cope; 0 where it has nothing.
    reach: [f64; 2],
    /// For a hole that is round all the way: how deep its longest stretch is, from its own opening.
    hole: Option<f64>,
    /// The sand in front of it when it stands between this wall and another: its middle, and how thick it is.
    sand: Option<(V3, f64)>,
    /// Why no draft can be added.
    why: Option<String>,
}

impl Wall {
    /// The draft to add in a half (radians): what it has already counts.
    fn angle(&self, o: &Drafts, half: usize) -> f64 {
        let least = if self.inside { o.inside } else { o.outside };
        let lean = self.line.lean_up() * if half == 1 { 1.0 } else { -1.0 };
        (least - lean).max(0.0)
    }
    /// What it gains at the parting: the same in both halves.
    fn gain(&self, o: &Drafts) -> f64 {
        (0..2).filter(|&h| self.reach[h] > 0.0).map(|h| self.reach[h] * self.angle(o, h).tan()).fold(0.0, f64::max)
    }
}

/// The least drafts, in radians.
#[derive(Clone, Copy, Debug)]
struct Drafts {
    outside: f64,
    inside: f64,
}

fn corners(mesh: &Mesh, t: [usize; 3]) -> [V3; 3] {
    t.map(|i| mesh.points[i])
}

fn normal(t: &[V3; 3]) -> Option<(V3, f64)> {
    let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
    let len = dot(n, n).sqrt();
    (len > 1e-12).then(|| (n.map(|x| x / len), len / 2.0))
}

/// How far a level line from `from` goes before it meets the mesh.
pub fn level_hit(mesh: &Mesh, from: V3, way: [f64; 2]) -> Option<f64> {
    let across = [-way[1], way[0]];
    let mut best: Option<f64> = None;
    for &t in &mesh.triangles {
        let c = corners(mesh, t);
        // Seen along the line: how far to the side and up each corner is. The line is the origin.
        let s = c.map(|p| [(p[0] - from[0]) * across[0] + (p[1] - from[1]) * across[1], p[2] - from[2]]);
        if (0..2).any(|i| s.iter().all(|q| q[i] > 0.0) || s.iter().all(|q| q[i] < 0.0)) {
            continue;
        }
        let area = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
        let (a, b, d) = (area(s[1], s[2]), area(s[2], s[0]), area(s[0], s[1]));
        let sum = a + b + d;
        if sum.abs() < 1e-12 || [a, b, d].iter().any(|x| x * sum < 0.0) {
            continue;
        }
        let f = c.map(|p| (p[0] - from[0]) * way[0] + (p[1] - from[1]) * way[1]);
        let far = (a * f[0] + b * f[1] + d * f[2]) / sum;
        if far > 0.0 && best.is_none_or(|x| far < x) {
            best = Some(far);
        }
    }
    best
}

/// The upright walls of the pattern: which are inside, how far they reach, and those that can't get draft,
/// with the reason.
fn walls(mesh: &Mesh, faces: &[Face], parting: f64, o: &Drafts) -> Vec<Wall> {
    let least = o.outside.max(o.inside);
    let tris: Vec<([V3; 3], V3, f64)> = mesh
        .triangles
        .iter()
        .map(|&t| {
            let c = corners(mesh, t);
            let (n, area) = normal(&c).unwrap_or(([0.0; 3], 0.0));
            (c, n, area)
        })
        .collect();
    let mut found: Vec<Wall> = Vec::new();
    let mut add = |line: Line, at: V3, why: Option<String>| {
        if !found.iter().any(|w| w.line.same(&line)) {
            found.push(Wall { line, at, inside: false, reach: [0.0; 2], hole: None, sand: None, why });
        }
    };
    for f in faces {
        match f.shape {
            Shape::Plane { n } if n[2].abs() < 1e-7 => {
                let n = [n[0], n[1]];
                add(Line::Flat { n, d: f.point[0] * n[0] + f.point[1] * n[1] }, f.point, None);
            }
            Shape::Cylinder { at, axis, r } if axis[2].abs() > 1.0 - 1e-9 => {
                for hollow in [false, true] {
                    let line = Line::Round { c: [at[0], at[1]], r, hollow, z: 0.0, grow: 0.0 };
                    if tris.iter().any(|(c, n, a)| *a > 0.0 && line.holds(c, *n)) {
                        add(line, f.point, None);
                    }
                }
            }
            Shape::Cone { apex, axis, half } if axis[2].abs() > 1.0 - 1e-9 && half < least => {
                for hollow in [false, true] {
                    let line = Line::Round { c: [apex[0], apex[1]], r: 0.0, hollow, z: apex[2], grow: half.tan() * axis[2].signum() };
                    if tris.iter().any(|(c, n, a)| *a > 0.0 && line.holds(c, *n)) {
                        add(line, f.point, None);
                    }
                }
            }
            _ => {}
        }
    }
    // Which wall each triangle is on, and from those how far each wall reaches.
    let on: Vec<Option<usize>> = tris.iter().map(|(c, n, a)| if *a > 0.0 { found.iter().position(|w| w.line.holds(c, *n)) } else { None }).collect();
    let mut largest: Vec<Vec<(f64, V3)>> = vec![Vec::new(); found.len()];
    let mut spans: Vec<Vec<(f64, f64)>> = vec![Vec::new(); found.len()];
    for ((c, _, area), wall) in tris.iter().zip(&on) {
        let Some(k) = *wall else { continue };
        let (lo, hi) = (c.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min), c.iter().map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max));
        let w = &mut found[k];
        spans[k].push((lo, hi));
        if parting - lo > LEVEL {
            w.reach[0] = w.reach[0].max(parting - lo);
        }
        if hi - parting > LEVEL {
            w.reach[1] = w.reach[1].max(hi - parting);
        }
        largest[k].push((*area, [0, 1, 2].map(|i| (c[0][i] + c[1][i] + c[2][i]) / 3.0)));
    }
    let mut gaps = vec![f64::INFINITY; found.len()];
    for (k, w) in found.iter_mut().enumerate() {
        if let Line::Round { r, hollow: true, .. } = w.line {
            w.inside = true;
            gaps[k] = 2.0 * if r > 0.0 { r } else { w.line.place(w.at[2]) };
            let stretches = stretches(std::mem::take(&mut spans[k]));
            // The round corner of a pocket is no hole: most of a turn has to be there.
            let round = TAU * w.line.place(w.at[2]) * stretches.iter().map(|s| s.1 - s.0).sum::<f64>();
            if largest[k].iter().map(|t| t.0).sum::<f64>() > 0.8 * round {
                w.hole = stretches.iter().map(|s| s.1 - s.0).reduce(f64::max);
            }
            continue;
        }
        largest[k].sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, p) in largest[k].iter().take(3) {
            let n = match w.line {
                Line::Flat { n, .. } => n,
                Line::Round { c, .. } => {
                    let (x, y) = (p[0] - c[0], p[1] - c[1]);
                    [x / x.hypot(y), y / x.hypot(y)]
                }
            };
            // From just off the wall: straight ahead, and to both sides along it.
            let from = [p[0] + 0.05 * n[0], p[1] + 0.05 * n[1], p[2] + 1e-4];
            if let Some(gap) = level_hit(mesh, from, n) {
                if gap < gaps[k] {
                    gaps[k] = gap;
                    w.sand = Some(([p[0] + gap / 2.0 * n[0], p[1] + gap / 2.0 * n[1], p[2]], gap));
                }
                if [[-n[1], n[0]], [n[1], -n[0]]].iter().all(|&side| level_hit(mesh, from, side).is_some()) {
                    w.inside = true;
                }
            }
        }
    }
    for (w, gap) in found.iter_mut().zip(&gaps) {
        // Tilted from both sides, more than half of the sand between them must stay.
        if 4.0 * w.gain(o) > *gap {
            w.why = Some(format!("the gap in front of it is only {} mm wide, too narrow for so deep a wall: draft would nearly close it", plan::round(*gap)));
        }
    }
    // A wall that runs smoothly into a curved face can't be tilted, nor can those it runs into.
    let mut edges: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (k, t) in mesh.triangles.iter().enumerate() {
        for i in 0..3 {
            let (a, b) = (t[i], t[(i + 1) % 3]);
            edges.entry((a.min(b), a.max(b))).or_default().push(k);
        }
    }
    let flat = |k: usize| faces.iter().any(|f| matches!(f.shape, Shape::Plane { n } if dot(n, tris[k].1) > 1.0 - 1e-6) && tris[k].0.iter().all(|&p| f.shape.off(f.point, p).is_some_and(|d| d < ON)));
    let mut linked: Vec<(usize, usize)> = Vec::new();
    for sharing in edges.values() {
        let &[a, b] = &sharing[..] else { continue };
        if on[a] == on[b] || tris[a].2 == 0.0 || tris[b].2 == 0.0 || dot(tris[a].1, tris[b].1) < SMOOTH.to_radians().cos() {
            continue;
        }
        for (x, y) in [(a, b), (b, a)] {
            match (on[x], on[y]) {
                (Some(i), Some(j)) => linked.push((i, j)),
                (Some(i), None) if found[i].why.is_none() && !flat(y) => {
                    found[i].why = Some("it runs smoothly into a curved face, and SolidCraft can't tilt a wall there".into());
                }
                _ => {}
            }
        }
    }
    while let Some(&(_, j)) = linked.iter().find(|&&(i, j)| found[i].why.is_some() && found[j].why.is_none()) {
        found[j].why = Some("it runs smoothly into a wall that can't be tilted".into());
    }
    found.retain(|w| w.reach != [0.0; 2]);
    found
}

/// Stretches of height as few as they are: those that meet are one.
fn stretches(mut all: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (lo, hi) in all {
        match out.last_mut() {
            Some(last) if lo <= last.1 + LEVEL => last.1 = last.1.max(hi),
            _ => out.push((lo, hi)),
        }
    }
    out
}

/// The round holes deeper than they are wide: a point on each.
fn deep_holes(walls: &[Wall]) -> Vec<V3> {
    walls.iter().filter(|w| w.hole.is_some_and(|deep| deep > 2.0 * w.line.place(w.at[2]) + LEVEL)).map(|w| w.at).collect()
}

/// Where sand stands between two faces and is higher than it is thick, once for each: steam has no way out
/// there. That it counts from there on is our choice.
fn thin_sand(walls: &[Wall]) -> Vec<V3> {
    let mut out: Vec<(V3, f64)> = Vec::new();
    for w in walls {
        let between = w.sand.filter(|s| w.reach[0].max(w.reach[1]) > s.1 + LEVEL);
        let hole = match w.line {
            Line::Round { c, hollow: true, .. } if w.hole.is_some_and(|deep| deep > 2.0 * w.line.place(w.at[2]) + LEVEL) => Some(([c[0], c[1], w.at[2]], 2.0 * w.line.place(w.at[2]))),
            _ => None,
        };
        for (at, thick) in between.into_iter().chain(hole) {
            // Both walls beside it say the same.
            if !out.iter().any(|(q, t)| (at[0] - q[0]).hypot(at[1] - q[1]) < 0.25 * thick.max(*t)) {
                out.push((at, thick));
            }
        }
    }
    out.into_iter().map(|x| x.0).collect()
}

/// The triangles of `keep`, in groups that hang together.
fn groups(mesh: &Mesh, keep: &[usize]) -> Vec<Vec<usize>> {
    fn root(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    let mut up: Vec<usize> = (0..mesh.points.len()).collect();
    for &k in keep {
        let [a, b, c] = mesh.triangles[k];
        for x in [b, c] {
            let (r, s) = (root(&mut up, a), root(&mut up, x));
            up[s] = r;
        }
    }
    let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
    for &k in keep {
        let r = root(&mut up, mesh.triangles[k][0]);
        match out.iter_mut().find(|g| g.0 == r) {
            Some(g) => g.1.push(k),
            None => out.push((r, vec![k])),
        }
    }
    out.into_iter().map(|g| g.1).collect()
}

/// The part of a triangle (or another flat shape) that lies past the parting, up for the cope (`way` 1) and
/// down for the drag (-1).
fn beyond(t: &[V3], parting: f64, way: f64) -> Vec<V3> {
    let mut out = Vec::new();
    for i in 0..t.len() {
        let (a, b) = (t[i], t[(i + 1) % t.len()]);
        let (u, v) = ((a[2] - parting) * way, (b[2] - parting) * way);
        if u >= 0.0 {
            out.push(a);
        }
        if u * v < 0.0 {
            out.push([0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * u / (u - v)));
        }
    }
    out
}

/// A polygon's area seen along Z.
fn seen_from_above(c: &[V3]) -> f64 {
    let twice: f64 = (0..c.len()).map(|i| (c[i], c[(i + 1) % c.len()])).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum();
    twice.abs() / 2.0
}

/// A face that hangs over sand, so the pattern can't be drawn: a point on it, and in which half.
#[derive(Clone, Debug, PartialEq)]
struct Lock {
    at: V3,
    cope: bool,
    /// It is the floor of a pocket that opens at the parting: the other half's sand could fill that.
    pocket: bool,
}

/// Whether the sand between a point in a half and the parting is shut in by the pattern all round: a pocket
/// that opens at the parting. Looked at just inside the half, in 16 directions.
fn opens_at_parting(mesh: &Mesh, columns: &Columns, at: V3, parting: f64, way: f64) -> bool {
    let (lo, hi) = (at[2].min(parting) + LEVEL, at[2].max(parting) - LEVEL);
    let clear = columns.runs(at[0], at[1]).iter().all(|&(a, b)| b <= lo || hi <= a);
    clear
        && (0..16).all(|k| {
            let (s, c) = (TAU * k as f64 / 16.0).sin_cos();
            level_hit(mesh, [at[0], at[1], parting + 2.0 * LEVEL * way], [c, s]).is_some()
        })
}

/// Where the pattern locks in the sand, parted at `parting`: every face that looks back to the parting. In
/// the cope that is one that looks down, in the drag one that looks up. This is all of them: whatever
/// stands over sand has such a face. The widest first.
fn locks(mesh: &Mesh, faces: &[Face], parting: f64) -> Vec<Lock> {
    let mut out: Vec<(f64, Lock)> = Vec::new();
    let columns = Columns::new(mesh);
    for cope in [false, true] {
        let way = if cope { 1.0 } else { -1.0 };
        let hangs: Vec<usize> = (0..mesh.triangles.len())
            .filter(|&k| {
                let c = corners(mesh, mesh.triangles[k]);
                normal(&c).is_some_and(|(n, _)| n[2] * way < -1e-6 && looks_up(&c, n, faces) * way < -1e-6) && c.iter().any(|p| (p[2] - parting) * way > LEVEL)
            })
            .collect();
        for g in groups(mesh, &hangs) {
            // How far it hangs over: its area seen from above over its length.
            let (mut area, mut lo, mut hi, mut biggest) = (0.0, [f64::INFINITY; 2], [f64::NEG_INFINITY; 2], (0.0, [0.0; 3]));
            let mut far = 0.0f64;
            for &k in &g {
                let c = beyond(&corners(mesh, mesh.triangles[k]), parting, way);
                let seen = seen_from_above(&c);
                area += seen;
                if seen >= biggest.0 {
                    biggest = (seen, [0, 1, 2].map(|i| c.iter().map(|p| p[i]).sum::<f64>() / c.len() as f64));
                }
                for p in c {
                    far = far.max((p[2] - parting) * way);
                    for i in 0..2 {
                        lo[i] = lo[i].min(p[i]);
                        hi[i] = hi[i].max(p[i]);
                    }
                }
            }
            let long = (hi[0] - lo[0]).hypot(hi[1] - lo[1]);
            if long > 0.0 && area / long > OVERHANG && far > OVERHANG {
                out.push((area, Lock { at: biggest.1, cope, pocket: opens_at_parting(mesh, &columns, biggest.1, parting, way) }));
            }
        }
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.into_iter().map(|x| x.1).collect()
}

/// Straight walls of a finished half (`way` is 1 for the cope, -1 for the drag) with less than `least`
/// draft that no face in `faces` accounts for: a curved wall that is no plain cylinder, say. A round side
/// that rolls over from the parting is none. Nor is a triangle that is only `sag` off a curved face with
/// draft, as in the first strip of a round on a big part. A point on each.
fn bare(mesh: &Mesh, faces: &[Face], parting: f64, way: f64, least: f64, sag: f64) -> Vec<V3> {
    let lean = |k: usize| normal(&corners(mesh, mesh.triangles[k])).map(|(n, _)| (n[2] * way).asin());
    let round = |k: usize| {
        let c = corners(mesh, mesh.triangles[k]);
        faces.iter().any(|f| f.shape != Shape::Other && c.iter().all(|&p| f.shape.off(f.point, p).is_some_and(|d| d < ON)))
    };
    let low: Vec<usize> = (0..mesh.triangles.len())
        .filter(|&k| {
            let c = corners(mesh, mesh.triangles[k]);
            let high = c.iter().map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max) - c.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
            // The triangles of an upright wall stand upright exactly, however coarse.
            lean(k).is_some_and(|a| a < least - 1e-3 && (a.abs() < 1e-4 || a < least - sag / high.max(1e-9))) && c.iter().any(|p| (p[2] - parting) * way > LEVEL) && !round(k)
        })
        .collect();
    let mut out = Vec::new();
    for g in groups(mesh, &low) {
        let (mut lo, mut hi, mut most, mut fewest) = (f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY, f64::INFINITY);
        for &k in &g {
            for p in corners(mesh, mesh.triangles[k]) {
                lo = lo.min(p[2]);
                hi = hi.max(p[2]);
            }
            let a = lean(k).unwrap_or(0.0);
            most = most.max(a);
            fewest = fewest.min(a);
        }
        let straight = most - fewest < 0.15f64.to_radians() || most < least / 2.0;
        if hi - lo > 1.0 && straight {
            let c = corners(mesh, mesh.triangles[g[0]]);
            out.push([0, 1, 2].map(|i| (c[0][i] + c[1][i] + c[2][i]) / 3.0));
        }
    }
    out
}

/// How far a place seen from above is from a flat shape seen from above; 0 inside it.
fn beside(p: (f64, f64), shape: &[V3]) -> f64 {
    let (mut best, mut left, mut right) = (f64::INFINITY, true, true);
    for (i, a) in shape.iter().enumerate() {
        let b = shape[(i + 1) % shape.len()];
        let (d, q) = ([b[0] - a[0], b[1] - a[1]], [p.0 - a[0], p.1 - a[1]]);
        let turn = d[0] * q[1] - d[1] * q[0];
        left &= turn > 0.0;
        right &= turn < 0.0;
        let along = ((q[0] * d[0] + q[1] * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-300)).clamp(0.0, 1.0);
        best = best.min((q[0] - along * d[0]).hypot(q[1] - along * d[1]));
    }
    if left || right { 0.0 } else { best }
}

/// Two dowels for the finished halves.
#[derive(Debug)]
struct Dowels {
    /// The thicker one first.
    at: [(f64, f64); 2],
    /// How deep the holes go into each half.
    deep: f64,
    /// The least of the pattern round a hole and past its end, as far as [`DOWEL_WALL`] past it (mm).
    wall: f64,
}

/// Where the dowels go in the finished halves, the drag's first; nothing when there is no room. As far apart
/// as they go: page 341. The halves' triangles may be `sag` off their curved faces.
fn dowels(halves: [&Mesh; 2], bounds: Bounds, parting: f64, diameter: f64, sag: f64) -> Option<Dowels> {
    let grid = Grid { n: GRID, bounds };
    let columns = halves.map(Columns::new);
    let hole = diameter / 2.0 + DOWEL_PLAY;
    let clear = hole + DOWEL_WALL + sag;
    for deep in [1.5 * diameter, diameter, 0.75 * diameter] {
        let far = deep + DOWEL_WALL + sag;
        // Every surface of a half, but its flat face at the parting, as far down as the hole needs material:
        // where none of it is near a place that is solid, all round that place is solid.
        let mut near: Vec<([f64; 4], Vec<V3>)> = Vec::new();
        for (mesh, way) in halves.into_iter().zip([-1.0, 1.0]) {
            for &t in &mesh.triangles {
                let c = corners(mesh, t);
                if c.iter().all(|p| (p[2] - parting).abs() < 1e-4) {
                    continue;
                }
                let cut = beyond(&beyond(&c, parting, way), parting + way * far, -way);
                if !cut.is_empty() {
                    let over = |i: usize, f: fn(f64, f64) -> f64, from: f64| cut.iter().map(|p| p[i]).fold(from, f);
                    let (lo, hi) = (f64::INFINITY, f64::NEG_INFINITY);
                    near.push(([over(0, f64::min, lo), over(0, f64::max, hi), over(1, f64::min, lo), over(1, f64::max, hi)], cut));
                }
            }
        }
        let solid = |u: f64, v: f64| {
            let through = |k: usize, lo: f64, hi: f64| columns[k].runs(u, v).iter().any(|&(a, b)| a <= lo && hi <= b);
            through(0, parting - far, parting - LEVEL) && through(1, parting + LEVEL, parting + far)
        };
        let room = |u: f64, v: f64, enough: f64| {
            let mut least = f64::INFINITY;
            for ([x0, x1, y0, y1], shape) in &near {
                let best = least.min(1e9);
                if u < x0 - best || u > x1 + best || v < y0 - best || v > y1 + best {
                    continue;
                }
                least = least.min(beside((u, v), shape));
                if least < enough {
                    break;
                }
            }
            least
        };
        let at: Vec<(f64, f64)> = (0..grid.columns()).map(|c| grid.column(c)).filter(|&(u, v)| solid(u, v) && room(u, v, clear) >= clear).collect();
        let two = survey::spread(&at, 2, (bounds.mid(0), bounds.mid(1)), 2.0 * diameter + DOWEL_WALL);
        if let [a, b] = two[..] {
            let at = [at[a], at[b]];
            let wall = at.map(|(u, v)| room(u, v, 0.0) - hole - sag);
            return Some(Dowels { at, deep, wall: wall[0].min(wall[1]) });
        }
    }
    None
}

/// How far up the pattern has to go to bring its end back to the split, when the part is split at that end and
/// extra metal moved it on. `ends` are the pattern's base and top.
fn end_moved(part: Bounds, ends: [f64; 2], parting: f64) -> Option<f64> {
    (0..2).find_map(|i| {
        let at_end = ([part.min[2], part.max[2]][i] - parting).abs() < LEVEL;
        let past = (parting - ends[i]) * [1.0, -1.0][i];
        (at_end && past > LEVEL).then_some(parting - ends[i])
    })
}

/// A height above the part's base to type, to six decimals: sizes in 1/64 inch have that many, and frames that meet
/// a micrometer lower than the pattern is split would run into its board. Rounded down, so that the part's own top
/// is still taken.
fn to_type(height: f64) -> f64 {
    (height * 1e6 + 1e-3).floor() / 1e6
}

/// The sand to set in Sand frames, so that `asked` is left beside a pattern that reaches `over` farther than
/// what the frames are made round: up to a tenth of a millimeter, to type it.
fn sand_to_set(asked: f64, over: f64) -> f64 {
    if over < 1e-6 { asked } else { ((asked + over) * 10.0 - 1e-6).ceil() / 10.0 }
}

/// A half of the frames that no standard board is high enough for: the part in it, the sand asked for on this
/// side, and what has to be set in Sand frames for that (mm).
struct TooTall {
    name: &'static str,
    part: f64,
    asked: f64,
    set: f64,
}

impl TooTall {
    fn say(&self, shrunk: bool, machined: bool) -> String {
        let r = plan::round;
        let (board, high) = flask::tallest();
        let larger = self.set - self.asked;
        let from = match (shrunk, machined) {
            (true, true) => "for the shrinkage and the extra metal",
            (false, true) => "for the extra metal",
            _ => "for the shrinkage",
        };
        let more = if larger > 1e-6 { format!(", and {} mm that the pattern is larger than the part {from}", r(larger)) } else { String::new() };
        // Less sand is a way out only down to the least that the dialog takes.
        let most = ((high - self.part - larger) * 10.0 + 1e-6).floor() / 10.0;
        let less = if most >= LEAST_SAND { format!("ask for at most {} mm of sand there, ", r(most)) } else { format!("Less sand alone is not enough, as this tool takes at least {LEAST_SAND} mm: ") };
        format!(
            "the {} needs {} mm of height: {} mm of the part, the {} mm of sand you asked for{more}. The widest standard board, a {board}, gives {} mm. {}split the pattern at another height, or turn the part so it is less tall",
            self.name, r(self.part + self.set), r(self.part), r(self.asked), r(high), if most >= LEAST_SAND { less.replacen("ask", "Ask", 1) } else { less }
        )
    }
}

/// How far `inner` is inside `outer`, or past it (less than 0): at the sides, below and above.
fn inside_by(outer: &Bounds, inner: &Bounds) -> [f64; 3] {
    let side = (0..2).flat_map(|i| [inner.min[i] - outer.min[i], outer.max[i] - inner.max[i]]).fold(f64::INFINITY, f64::min);
    [side, inner.min[2] - outer.min[2], outer.max[2] - inner.max[2]]
}

/// The thickest place of the part, how thick it is, and how thick most of it is.
fn thickest(all: &[(f64, V3)]) -> Option<(V3, f64, f64)> {
    let last = all.last()?;
    Some((last.1, last.0, all[all.len() / 2].0))
}

/// How thick the part is at the middle of each column's runs, and where, the thickest last: the shortest way
/// through along X, Y and Z and halfway between each two of them.
fn thicknesses(mesh: &Mesh, bounds: Bounds) -> Vec<(f64, V3)> {
    // Turned by 45 degrees about an axis (3: not turned), and looked through along another.
    let turn = |p: V3, about: usize| {
        let (i, j, h) = ((about + 1) % 3, (about + 2) % 3, 0.5f64.sqrt());
        let mut q = p;
        if about < 3 {
            (q[i], q[j]) = (h * (p[i] - p[j]), h * (p[i] + p[j]));
        }
        q
    };
    let ways = [(3, 0), (3, 1), (3, 2), (0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)];
    let local = ways.map(|(about, axis)| {
        let mut m = mesh.clone();
        m.points.iter_mut().for_each(|p| *p = turn(*p, about));
        m.local(Frame::new(axis))
    });
    let columns: Vec<Columns> = local.iter().map(Columns::new).collect();
    let survey = Survey::new(mesh, bounds, GRID);
    let mut all: Vec<(f64, V3)> = Vec::new();
    for c in 0..survey.grid.columns() {
        let (u, v) = survey.grid.column(c);
        for &(a, b) in &survey.runs[c] {
            let p = [u, v, (a + b) / 2.0];
            let through = ways
                .iter()
                .zip(&columns)
                .filter_map(|(&(about, axis), columns)| {
                    let [x, y, w] = Frame::new(axis).local(turn(p, about));
                    columns.runs(x, y).iter().find(|r| r.0 <= w && w <= r.1).map(|r| r.1 - r.0)
                })
                .fold(f64::INFINITY, f64::min);
            if through.is_finite() {
                all.push((through, p));
            }
        }
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all
}

/// A point on the wall of the hole for the core, on the body as it is now: of the hole picked (`near`, a
/// point that was on its wall before `extra` metal may have come on it), else of the only plain through
/// hole that lies in the parting.
fn hole_wall(reply: &Value, near: Option<V3>, extra: f64, parting: f64) -> Option<V3> {
    let mut found = Vec::new();
    for h in reply["holes"].as_array().into_iter().flatten() {
        let (Some(at), Some(axis), Some(d), Some(depth)) = (host::triple(&h["center"]), host::triple(&h["axis"]), h["diameter"].as_f64(), h["depth"].as_f64()) else { continue };
        let axis = unit(axis);
        let r = d / 2.0;
        match near {
            Some(p) => {
                let (t, off) = along(p, at, axis);
                let miss = (off - r).abs().min((off - r - extra).abs());
                if t > -extra - 0.01 && t < depth + extra + 0.01 && miss < (0.01 * r).max(0.05) && off > 0.0 {
                    let foot = [0, 1, 2].map(|i| at[i] + t * axis[i]);
                    let wall = [0, 1, 2].map(|i| foot[i] + (p[i] - foot[i]) * r / off);
                    found.push((miss, wall));
                }
            }
            None => {
                let plain = h["through"] == true && !h["counterbore"].is_object() && !h["countersink"].is_object();
                if plain && axis[2].abs() < 1e-6 && (at[2] - parting).abs() < LEVEL {
                    let side = [-axis[1], axis[0], 0.0];
                    found.push((0.0, [0, 1, 2].map(|i| at[i] + depth / 2.0 * axis[i] + r * side[i])));
                }
            }
        }
    }
    if near.is_none() && found.len() != 1 {
        return None;
    }
    found.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
}

/// A refusal of Sand core's, with the part's name for the working copy's.
fn for_the_part(e: PluginError, work: &str, part: &str) -> PluginError {
    match e {
        PluginError::InvalidInput(mut i) => {
            i.reason = i.reason.replace(work, part);
            PluginError::InvalidInput(i)
        }
        PluginError::Unsupported(m) => PluginError::Unsupported(m.replace(work, part)),
        e => e,
    }
}

/// The level through holes: the height of each one's axis, and its wall.
fn level_holes(reply: &Value) -> Vec<(f64, Option<Shape>)> {
    let holes = reply["holes"].as_array().into_iter().flatten().filter(|h| h["through"] == true);
    let walls = holes.filter_map(|h| Some((unit(host::triple(&h["axis"])?), host::triple(&h["center"])?, h["diameter"].as_f64()?)));
    walls.filter(|(a, ..)| a[2].abs() < 1e-6).map(|(axis, at, d)| (at[2], Some(Shape::Cylinder { at, axis, r: d / 2.0 }))).collect()
}

/// The mesh without the triangles on a hole's wall, which a core would cover.
fn without(mesh: &Mesh, hole: Option<&Shape>) -> Mesh {
    let mut m = mesh.clone();
    if let Some(wall) = hole {
        m.triangles.retain(|&t| !corners(mesh, t).iter().all(|&p| wall.off(p, p).is_some_and(|d| d < ON)));
    }
    m
}

fn places(at: &[V3]) -> String {
    let shown: Vec<String> = at.iter().take(6).map(|p| { let [x, y, z] = p.map(|x| (x * 10.0).round() / 10.0 + 0.0); format!("({x}, {y}, {z})") }).collect();
    let more = if at.len() > 6 { format!(" and {} more", at.len() - 6) } else { String::new() };
    format!("{}{more}", shown.join(", "))
}

/// A length in mm and inches.
fn length(mm: f64) -> String {
    format!("{} mm ({} in)", plan::round(mm), plan::round(mm / 25.4))
}

/// Whether a round can be put back once it is off: SolidCraft made it, between two faces it names, with one
/// radius.
fn can_go_back(f: &Face) -> bool {
    parents(&f.name).is_some() && matches!(f.shape, Shape::Cylinder { .. } | Shape::Torus { .. } | Shape::Sphere { .. })
}

/// The rounds that are taken off before the walls are tilted: all of them, as they run into each other,
/// when one runs into an upright wall. None when any of them could not be put back, or starts at the
/// parting itself, where the wall below it would be nothing.
fn rounds_to_rework(faces: &[Face], parting: f64) -> Vec<Face> {
    let upright = |f: &Face| match f.shape {
        Shape::Plane { n } => n[2].abs() < 1e-7,
        Shape::Cylinder { axis, .. } => axis[2].abs() > 1.0 - 1e-9,
        _ => false,
    };
    let rounds: Vec<&Face> = faces.iter().filter(|f| f.name.contains(":blend(")).collect();
    let in_the_way = |r: &&&Face| {
        !upright(r) && parents(&r.name).is_some_and(|two| faces.iter().any(|f| upright(f) && two.iter().any(|p| p == base(&f.name))))
    };
    if !rounds.iter().any(|r| in_the_way(&r)) {
        return Vec::new();
    }
    let can = |f: &Face| {
        can_go_back(f)
            && match f.shape {
                Shape::Cylinder { at, axis, r } => axis[2].abs() > 1e-6 || (at[2] - parting).abs() > 0.1 * r,
                Shape::Torus { at, axis, minor, .. } => axis[2].abs() < 1.0 - 1e-9 || (at[2] - parting).abs() > 0.1 * minor,
                _ => true,
            }
    };
    if rounds.iter().all(|f| can(f)) { rounds.into_iter().cloned().collect() } else { Vec::new() }
}

/// An edge of a body: the two faces it lies between, by their places in the list of faces, and its middle.
#[derive(Clone, Copy, Debug)]
struct Edge {
    between: [usize; 2],
    mid: V3,
    long: f64,
}

fn edges_in(reply: &Value, faces: &[Face]) -> Vec<Edge> {
    let read = |e: &Value| {
        let two = split_names(e["name"].as_str()?);
        let place = |name: &str| faces.iter().position(|f| f.name == name);
        Some(Edge { between: [place(two.first()?)?, place(two.get(1)?)?], mid: host::triple(&e["mid"])?, long: e["length"].as_f64()? })
    };
    reply["edges"].as_array().into_iter().flatten().filter_map(read).filter(|e| e.between[0] != e.between[1]).collect()
}

/// The rounds in groups that hang together, each group by its places in `rounds`. SolidCraft takes off one such
/// group at a time: asked for several at once, it refuses where one is straight and another runs in a circle.
fn round_groups(rounds: &[Face], faces: &[Face], edges: &[Edge]) -> Vec<Vec<usize>> {
    let place = |k: usize| rounds.iter().position(|r| r.name == faces[k].name);
    let mut group: Vec<usize> = (0..rounds.len()).collect();
    for e in edges {
        if let [Some(a), Some(b)] = e.between.map(place) {
            let (from, to) = (group[a].max(group[b]), group[a].min(group[b]));
            group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
        }
    }
    (0..rounds.len()).map(|k| (0..rounds.len()).filter(|&i| group[i] == k).collect::<Vec<_>>()).filter(|g| !g.is_empty()).collect()
}

/// A round under the name it has once `is` stands where its parent `was` stood; none when that is no parent.
fn with_parent(round: &Face, was: &str, is: &str) -> Option<Face> {
    let two = parents(&round.name)?;
    let name = |p: &String| if p == was { is.to_string() } else { p.clone() };
    two.iter().any(|p| p == was).then(|| Face { name: format!("round:blend({}|{})", name(&two[0]), name(&two[1])), ..round.clone() })
}

/// The rounds whose edge a body does not have: a point on each. A round between other rounds comes with those,
/// and one that stands in the list under two names needs only one of them.
fn lost_rounds(edges: &Value, rounds: &[Face]) -> Vec<V3> {
    let names: Vec<Vec<&str>> = edges["edges"].as_array().into_iter().flatten().filter_map(|e| Some(split_names(e["name"].as_str()?).into_iter().map(base).collect())).collect();
    let found = |f: &Face| parents(&f.name).is_none_or(|p| p.iter().any(|x| x.contains(":blend(")) || names.iter().any(|two| p.iter().all(|x| two.contains(&x.as_str()))));
    rounds.iter().filter(|f| !rounds.iter().any(|g| g.point == f.point && found(g))).map(|f| f.point).collect()
}

/// How extra metal is put on a face.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Add {
    /// The face moves, and its neighbours follow.
    Moved,
    /// Drawn straight out of a flat face whose neighbours all stand square to it. For those that run smoothly
    /// into each other: a round corner stays a true cylinder, which can still get draft, and a move would make
    /// it a free-form face.
    Straight,
}

/// How far a point is from a triangle.
fn from_triangle(p: V3, t: &[V3; 3]) -> f64 {
    let len = |v: V3| dot(v, v).sqrt();
    if let Some((n, _)) = normal(t)
        && (0..3).all(|i| dot(cross(sub(t[(i + 1) % 3], t[i]), sub(p, t[i])), n) >= 0.0)
    {
        return dot(sub(p, t[0]), n).abs();
    }
    (0..3)
        .map(|i| {
            let (d, q) = (sub(t[(i + 1) % 3], t[i]), sub(p, t[i]));
            let k = (dot(q, d) / dot(d, d).max(1e-300)).clamp(0.0, 1.0);
            len(sub(q, d.map(|x| x * k)))
        })
        .fold(f64::INFINITY, f64::min)
}

/// The face that a picked point is on, and its triangles. Among faces with no numbers it is the nearest one, with
/// the triangles of all those that hang together with it.
fn picked_face(mesh: &Mesh, faces: &[Face], point: V3) -> Option<(usize, Vec<usize>)> {
    let nearest = |p: V3, of: &[usize]| of.iter().map(|&k| (from_triangle(p, &corners(mesh, mesh.triangles[k])), k)).min_by(|a, b| a.0.total_cmp(&b.0));
    let all: Vec<usize> = (0..mesh.triangles.len()).collect();
    let hit = corners(mesh, mesh.triangles[nearest(point, &all)?.1]);
    let on = |f: &Face, t: &[V3; 3]| t.iter().all(|&p| f.shape.off(f.point, p).is_some_and(|d| d < ON));
    let mut same: Vec<usize> = (0..faces.len()).filter(|&i| on(&faces[i], &hit)).collect();
    // Faces on one plane are told apart by where their triangles hang together.
    let keep: Vec<usize> = if let Some(&k) = same.first() {
        all.into_iter().filter(|&t| on(&faces[k], &corners(mesh, mesh.triangles[t]))).collect()
    } else {
        same = (0..faces.len()).filter(|&i| faces[i].shape == Shape::Other).collect();
        all.into_iter().filter(|&t| !faces.iter().any(|f| on(f, &corners(mesh, mesh.triangles[t])))).collect()
    };
    let patch = groups(mesh, &keep).into_iter().find(|g| g.iter().any(|&k| corners(mesh, mesh.triangles[k]) == hit))?;
    let face = same.into_iter().min_by(|&a, &b| {
        let far = |i: usize| nearest(faces[i].point, &patch).map_or(f64::INFINITY, |n| n.0);
        far(a).total_cmp(&far(b))
    })?;
    Some((face, patch))
}

/// The direction square to a face at a point on it, either way along it: from its own numbers, else from the
/// nearest triangle that is not on `other`.
fn square_to(face: &Face, p: V3, other: &Face, mesh: &Mesh) -> Option<V3> {
    let level = |at: V3, axis: V3| {
        let d = sub(p, at);
        unit(sub(d, axis.map(|x| x * dot(d, axis))))
    };
    Some(match face.shape {
        Shape::Plane { n } => n,
        Shape::Cylinder { at, axis, .. } => level(at, axis),
        Shape::Cone { apex, axis, half } => {
            let out = level(apex, axis);
            [0, 1, 2].map(|i| out[i] * half.cos() - axis[i] * half.sin())
        }
        Shape::Sphere { at, .. } => unit(sub(p, at)),
        Shape::Torus { at, axis, major, .. } => {
            let out = level(at, axis);
            unit(sub(p, [0, 1, 2].map(|i| at[i] + major * out[i])))
        }
        Shape::Other => {
            let triangles = mesh.triangles.iter().map(|&t| corners(mesh, t));
            let beside = triangles.filter(|t| !t.iter().all(|&q| other.shape.off(other.point, q).is_some_and(|d| d < ON)));
            normal(&beside.min_by(|a, b| from_triangle(p, a).total_cmp(&from_triangle(p, b)))?)?.0
        }
    })
}

/// A place where SolidCraft may well refuse extra metal, and why.
type Doubt = (V3, &'static str);

/// How to put extra metal on each picked face, and what may be in the way of it there.
fn ways_to_add(faces: &[Face], edges: &[Edge], mesh: &Mesh, picked: &[usize], extra: f64) -> Vec<(Add, Option<Doubt>)> {
    const SMOOTHLY: &str = "a picked face or one beside it runs smoothly into a curved face that this tool can't take off and put back";
    // The cosine between two faces at their edge.
    let turn = |e: &Edge| {
        let [a, b] = e.between.map(|k| &faces[k]);
        match (square_to(a, e.mid, b, mesh), square_to(b, e.mid, a, mesh)) {
            (Some(n), Some(m)) => dot(n, m).abs(),
            _ => 1.0,
        }
    };
    let smooth = |e: &Edge| {
        let least = if e.between.iter().any(|&k| faces[k].shape == Shape::Other) { SMOOTH } else { 1.0 };
        turn(e) > least.to_radians().cos()
    };
    let is_picked = |k: usize| picked.contains(&k);
    let across = |e: &Edge, k: usize| if e.between[0] == k { Some(e.between[1]) } else { (e.between[1] == k).then_some(e.between[0]) };
    let mut out = Vec::new();
    for &k in picked {
        let round: Vec<(&Edge, usize)> = edges.iter().filter_map(|e| Some((e, across(e, k)?))).collect();
        let flat = matches!(faces[k].shape, Shape::Plane { .. });
        // A flat face takes a plain round corner along, one with only flat faces beside it, as a sketch has them.
        let plain = |j: usize| {
            flat && matches!(faces[j].shape, Shape::Cylinder { .. }) && !can_go_back(&faces[j]) && edges.iter().filter_map(|e| across(e, j)).all(|i| matches!(faces[i].shape, Shape::Plane { .. }))
        };
        if let Some((e, _)) = round.iter().find(|(e, j)| !is_picked(*j) && smooth(e) && !plain(*j)) {
            out.push((Add::Moved, Some((e.mid, SMOOTHLY))));
            continue;
        }
        let near = |j: usize| !is_picked(j) && round.iter().any(|r| r.1 == j);
        if let Some(e) = edges.iter().find(|e| e.between.iter().all(|&j| near(j)) && smooth(e)) {
            let square = flat && round.iter().all(|(e, _)| turn(e) <= 1e-6);
            out.push(if square { (Add::Straight, None) } else { (Add::Moved, Some((e.mid, SMOOTHLY))) });
            continue;
        }
        // Between neighbours that lean, a face gets narrower as it moves: an edge of it may close to nothing.
        let least = round.iter().map(|(e, _)| e.long / std::f64::consts::PI).fold(f64::INFINITY, f64::min);
        let leans = |e: &&(&Edge, usize)| {
            let c = turn(e.0);
            !is_picked(e.1) && !smooth(e.0) && c > 1e-6 && 2.0 * extra * c / (1.0 - c * c).sqrt() > least
        };
        let narrow = round.iter().find(leans).filter(|_| flat);
        out.push((Add::Moved, narrow.map(|(e, _)| (e.mid, "a picked face is too narrow for so much extra metal between the slanted faces beside it"))));
    }
    out
}

/// A low step beside picked flat faces: the metal on them would be higher than it.
struct LowStep {
    high: f64,
    /// On the edge where the lowest one starts.
    at: V3,
    /// A point on the flat top of each.
    tops: Vec<V3>,
}

/// The steps beside the flat faces in `of` that are at most `extra` high. One counts only when it ends in a flat top
/// that is not picked, straight away or over a chamfer or a round: a chamfer or a round at the foot of something
/// higher is no step, and metal runs up on it.
fn low_steps(faces: &[Face], edges: &[Edge], mesh: &Mesh, picked: &[usize], of: &[usize], extra: f64) -> Option<LowStep> {
    let beside = |k: usize| edges.iter().filter(move |e| e.between.contains(&k)).map(move |e| (e.between[usize::from(e.between[0] == k)], e.mid));
    let mut out: Option<LowStep> = None;
    for &k in of {
        let Shape::Plane { n } = faces[k].shape else { continue };
        let up = |p: V3| dot(sub(p, faces[k].point), n);
        let low = |h: f64| h > ON && h <= extra + LEVEL;
        let is_top = |j: usize| !picked.contains(&j) && matches!(faces[j].shape, Shape::Plane { n: m } if dot(m, n) > 1.0 - 1e-9) && low(up(faces[j].point));
        // Most parts have nothing that low, and then their triangles need no look.
        if !(0..faces.len()).any(is_top) {
            continue;
        }
        let triangles = |j: usize| -> Vec<[V3; 3]> { picked_face(mesh, faces, faces[j].point).map_or(Vec::new(), |(_, patch)| patch.iter().map(|&t| corners(mesh, mesh.triangles[t])).collect()) };
        let highest = |t: &[[V3; 3]]| t.iter().flatten().map(|&p| up(p)).fold(f64::NEG_INFINITY, f64::max);
        for (side, at) in beside(k).filter(|b| !picked.contains(&b.0)) {
            let wall = triangles(side);
            // A side that goes down from the picked face can still pass a step somewhere else.
            let nearest = wall.iter().map(|t| from_triangle(at, t)).fold(f64::INFINITY, f64::min);
            let rises = wall.iter().any(|t| from_triangle(at, t) <= nearest + 1e-9 && highest(&[*t]) > ON);
            if !rises || !low(highest(&wall)) {
                continue;
            }
            let (mut seen, mut next) = (vec![k, side], vec![side]);
            while let Some(j) = next.pop() {
                for (i, _) in beside(j) {
                    if seen.contains(&i) || picked.contains(&i) {
                        continue;
                    }
                    seen.push(i);
                    if is_top(i) {
                        let (high, top) = (up(faces[i].point), faces[i].point);
                        let step = out.get_or_insert(LowStep { high, at, tops: Vec::new() });
                        if high < step.high {
                            (step.high, step.at) = (high, at);
                        }
                        if !step.tops.contains(&top) {
                            step.tops.push(top);
                        }
                        continue;
                    }
                    let t = triangles(i);
                    if low(highest(&t)) && t.iter().flatten().all(|&p| up(p) > -ON) {
                        next.push(i);
                    }
                }
            }
        }
    }
    out
}

/// The most extra metal to type, a little less than what fits in `room`, where `typed` came to `extra` on the pattern.
fn at_most(room: f64, extra: f64, typed: f64) -> Option<f64> {
    let most = ((room - 2.0 * LEVEL) / extra * typed * 10.0).floor() / 10.0;
    (most > 0.0).then_some(most)
}

/// How far a line from `from` goes along `way` before it meets the mesh, and which triangle that is.
fn first_hit(mesh: &Mesh, from: V3, way: V3) -> Option<(f64, usize)> {
    let hits = mesh.triangles.iter().enumerate().filter_map(|(k, &t)| {
        let [a, b, c] = corners(mesh, t);
        let (u, v, q) = (sub(b, a), sub(c, a), sub(from, a));
        let h = cross(way, v);
        let det = dot(u, h);
        if det.abs() < 1e-12 {
            return None;
        }
        let s = cross(q, u);
        let (x, y, far) = (dot(q, h) / det, dot(way, s) / det, dot(v, s) / det);
        (x >= -1e-9 && y >= -1e-9 && x + y <= 1.0 + 1e-9 && far > 1e-6).then_some((far, k))
    });
    hits.min_by(|a, b| a.0.total_cmp(&b.0))
}

/// The most extra metal that fits in front of the picked faces, given as their triangles, before it meets
/// another face: half the way where that one gets metal too. Nothing when there is no end to it.
fn room_in_front(mesh: &Mesh, patches: &[Vec<usize>]) -> Option<(f64, V3)> {
    let picked = |k: usize| patches.iter().any(|p| p.contains(&k));
    let mut least: Option<(f64, V3)> = None;
    for patch in patches {
        let mut of: Vec<(f64, V3, V3)> = patch
            .iter()
            .filter_map(|&k| {
                let c = corners(mesh, mesh.triangles[k]);
                let (n, area) = normal(&c)?;
                Some((area, [0, 1, 2].map(|i| (c[0][i] + c[1][i] + c[2][i]) / 3.0), n))
            })
            .collect();
        of.sort_by(|a, b| b.0.total_cmp(&a.0));
        for &(_, p, n) in of.iter().take(64) {
            if let Some((far, k)) = first_hit(mesh, [0, 1, 2].map(|i| p[i] + 1e-4 * n[i]), n) {
                let room = if picked(k) { far / 2.0 } else { far };
                if least.is_none_or(|l| room < l.0) {
                    least = Some((room, p));
                }
            }
        }
    }
    least
}

/// The edges to round again in a half, by radius, the largest first, and how many of the rounds they are.
fn round_picks(edges: &Value, rounds: &[Face]) -> Vec<(f64, Vec<V3>)> {
    let mut out: Vec<(f64, Vec<V3>)> = Vec::new();
    for e in edges["edges"].as_array().into_iter().flatten() {
        let (Some(name), Some(mid)) = (e["name"].as_str(), host::triple(&e["mid"])) else { continue };
        let two = split_names(name);
        if two.len() != 2 {
            continue;
        }
        let two = [base(two[0]), base(two[1])];
        let radius = rounds.iter().find_map(|f| {
            let p = parents(&f.name)?;
            let same = (p[0] == two[0] && p[1] == two[1]) || (p[0] == two[1] && p[1] == two[0]);
            match f.shape {
                Shape::Cylinder { r, .. } if same => Some(r),
                Shape::Torus { minor, .. } if same => Some(minor),
                _ => None,
            }
        });
        let Some(r) = radius else { continue };
        match out.iter_mut().find(|x| (x.0 - r).abs() < 1e-6) {
            Some(x) => x.1.push(mid),
            None => out.push((r, vec![mid])),
        }
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out
}

/// The calls that tilt a half's walls: the angle (degrees), the height that keeps its size, and points on
/// the faces. Walls that share both go in one call.
fn tilts(faces: &[Face], walls: &[Wall], half: usize, parting: f64, o: &Drafts) -> Vec<(f64, f64, Vec<V3>)> {
    let way = if half == 1 { 1.0 } else { -1.0 };
    let mut out: Vec<(f64, f64, Vec<V3>)> = Vec::new();
    for f in faces {
        let Some(w) = wall_of(f, walls) else { continue };
        let angle = w.angle(o, half);
        if w.why.is_some() || angle < 1e-6 {
            continue;
        }
        let (keeps, degrees) = (parting + way * w.gain(o) / angle.tan(), angle.to_degrees());
        match out.iter_mut().find(|t| (t.0 - degrees).abs() < 1e-9 && (t.1 - keeps).abs() < 1e-6) {
            Some(t) => t.2.push(f.point),
            None => out.push((degrees, keeps, vec![f.point])),
        }
    }
    out
}

/// The wall a face of a half is part of.
fn wall_of<'a>(f: &Face, walls: &'a [Wall]) -> Option<&'a Wall> {
    walls.iter().find(|w| wall_is(f, w))
}

fn wall_is(f: &Face, w: &Wall) -> bool {
    match (f.shape.clone(), w.line) {
        (Shape::Plane { n }, Line::Flat { n: m, d }) => n[2].abs() < 1e-7 && n[0] * m[0] + n[1] * m[1] > 1.0 - 1e-9 && (f.point[0] * m[0] + f.point[1] * m[1] - d).abs() < ON,
        (Shape::Cylinder { at, axis, r }, Line::Round { c, r: s, grow, .. }) => axis[2].abs() > 1.0 - 1e-9 && grow == 0.0 && (at[0] - c[0]).hypot(at[1] - c[1]) < ON && (r - s).abs() < ON,
        (Shape::Cone { apex, axis, half }, Line::Round { c, z, grow, .. }) => {
            axis[2].abs() > 1.0 - 1e-9 && grow != 0.0 && (apex[0] - c[0]).hypot(apex[1] - c[1]) < ON && (apex[2] - z).abs() < ON && (half.tan() * axis[2].signum() - grow).abs() < 1e-6
        }
        _ => false,
    }
}

/// How far a finished half is off, at the parting, from where its tilted walls should meet it (mm), and the
/// least draft of a wall (degrees). An error is a wall that did not get its draft, by its place in `walls`, and
/// what is wrong with it.
fn read_back(faces: &[Face], walls: &[Wall], half: usize, parting: f64, o: &Drafts) -> Result<(f64, f64), (usize, String)> {
    let way = if half == 1 { 1.0 } else { -1.0 };
    let (mut off, mut least) = (0.0f64, f64::INFINITY);
    for (k, w) in walls.iter().enumerate().filter(|(_, w)| w.why.is_none() && w.reach[half] > 0.0) {
        let want = w.line.place(parting) + w.gain(o) * if matches!(w.line, Line::Round { hollow: true, .. }) { -1.0 } else { 1.0 };
        let need = if w.inside { o.inside } else { o.outside };
        // The face that stands where the wall should be, and leans as it should or more.
        let met = faces.iter().filter_map(|f| match (f.shape.clone(), w.line) {
            (Shape::Plane { n }, Line::Flat { n: m, .. }) => {
                let level = n[0].hypot(n[1]);
                (level > 0.5 && (n[0] * m[0] + n[1] * m[1]) / level > 1.0 - 1e-9).then(|| {
                    let d = (dot(n, f.point) - n[2] * parting) / level;
                    ((d - want).abs(), (n[2] * way).asin())
                })
            }
            (Shape::Cone { apex, axis, half }, Line::Round { c, hollow, .. }) if axis[2].abs() > 1.0 - 1e-9 && (apex[0] - c[0]).hypot(apex[1] - c[1]) < ON => {
                let r = (parting - apex[2]) * axis[2].signum() * half.tan();
                let narrows = -axis[2].signum() * way * if hollow { -1.0 } else { 1.0 };
                Some(((r - want).abs(), half * narrows))
            }
            _ => None,
        });
        let Some((d, lean)) = met.min_by(|a, b| a.0.total_cmp(&b.0)) else {
            return Err((k, format!("the wall near {} got no draft", places(&[w.at]))));
        };
        if d > MEET || lean < need - 1e-5 {
            return Err((k, format!("the wall near {} is {} mm off at the parting, with {} degrees of draft", places(&[w.at]), plan::round(d), plan::round(lean.to_degrees()))));
        }
        off = off.max(d);
        least = least.min(lean.to_degrees());
    }
    Ok((off, least))
}

/// Takes rounds off a body, one group that hangs together at a time. False when SolidCraft can't: then all are
/// still there.
fn take_off(body: &str, rounds: &[Face], faces: &[Face], edges: &[Edge]) -> Result<bool, PluginError> {
    let mut done = Vec::new();
    for g in round_groups(rounds, faces, edges) {
        let points: Vec<V3> = g.iter().map(|&k| rounds[k].point).collect();
        match host::attempt(json!({"type": "delete_face", "body": body, "faces": points, "grow": true}))? {
            Ok(made) => done.push(made.feature),
            Err(_) => {
                host::take_back(&done)?;
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// What [`put_back`] did.
#[derive(Default)]
struct PutBack {
    /// How many edges got a round.
    count: usize,
    /// The radius asked and got, where there was no room for all of it; nothing when SolidCraft doesn't say.
    smaller: Vec<(f64, Option<f64>)>,
    /// A point on each round whose edge was not found, or which SolidCraft can't make there.
    lost: Vec<V3>,
}

/// The radius in SolidCraft's remark that a round was made smaller.
fn reduced_to(warning: &str) -> Option<f64> {
    warning.split_once("reduced to ")?.1.split(' ').next()?.parse().ok()
}

/// Puts rounds back on a body. Where the radius does not fit, SolidCraft is asked for the largest that does.
fn put_back(body: &str, rounds: &[Face]) -> Result<PutBack, PluginError> {
    let edges = run("model.edges", json!({"body": body}))?;
    let mut out = PutBack { lost: lost_rounds(&edges, rounds), ..PutBack::default() };
    for (radius, at) in round_picks(&edges, rounds) {
        let round = json!({"type": "fillet", "body": body, "edges": at, "radius": format!("{radius} mm"), "fit": "reduce", "overflow": "keep_edges", "tangent_chain": true, "turn": "auto"});
        match host::attempt(round)? {
            Ok(made) => {
                out.count += at.len();
                if let Some(w) = made.warning.filter(|w| w.contains("reduced")) {
                    out.smaller.push((radius, reduced_to(&w)));
                }
            }
            Err(_) => out.lost.extend(at),
        }
    }
    Ok(out)
}

/// Tilts the walls of all halves. A wall that SolidCraft can't tilt, or tilts to something else, is named in `walls` with that reason and left
/// upright in both halves, so that they still meet: then all is done again without it.
fn add_draft(halves: &[Half], walls: &mut [Wall], parting: f64, origin: V3, o: &Drafts) -> Result<(), PluginError> {
    const NOT_THERE: &str = "SolidCraft can't tilt it, because of what is beside it";
    let tilt = |h: &Half, (angle, keeps, at): &(f64, f64, Vec<V3>)| {
        host::attempt(json!({
            "type": "draft", "body": h.body, "faces": at, "angle": format!("{angle} deg"), "pull": [0.0, 0.0, h.way()],
            "neutral": {"type": "custom", "plane": {"origin": [origin[0], origin[1], keeps], "x_dir": [1.0, 0.0, 0.0], "y_dir": [0.0, 1.0, 0.0]}}
        }))
    };
    'again: loop {
        let mut done: Vec<u64> = Vec::new();
        for h in halves {
            let faces = faces_of(&h.body)?;
            for call in tilts(&faces, walls, usize::from(h.cope), parting, o) {
                if let Ok(made) = tilt(h, &call)? {
                    done.push(made.feature);
                    continue;
                }
                // Which of them it is: each by itself, or all when each works alone.
                let mut bad = Vec::new();
                if call.2.len() > 1 {
                    for &p in &call.2 {
                        match tilt(h, &(call.0, call.1, vec![p]))? {
                            Ok(made) => host::take_back(&[made.feature])?,
                            Err(_) => bad.push(p),
                        }
                    }
                }
                let bad = if bad.is_empty() { call.2 } else { bad };
                host::take_back(&done)?;
                for f in faces.iter().filter(|f| bad.contains(&f.point)) {
                    if let Some(w) = walls.iter_mut().find(|w| wall_is(f, w)) {
                        w.why = Some(NOT_THERE.into());
                    }
                }
                continue 'again;
            }
        }
        for h in halves {
            if let Err((k, _)) = read_back(&faces_of(&h.body)?, walls, usize::from(h.cope), parting, o) {
                host::take_back(&done)?;
                walls[k].why = Some(NOT_THERE.into());
                continue 'again;
            }
        }
        return Ok(());
    }
}

/// The working copy once it has its extra metal ([`add_metal`]).
#[derive(Default)]
struct Machined {
    /// The rounds that came out smaller, as in [`PutBack`].
    smaller: Vec<(f64, Option<f64>)>,
    /// When the rounds are to come off for the draft: the same body without them, and the rounds.
    bare: Option<(String, Vec<Face>)>,
}

/// Whether a flat face stands `extra` farther out now. Of any other face this says nothing against it.
fn there_now(now: &[Face], was: &Face, extra: f64) -> bool {
    let Shape::Plane { n } = was.shape else { return true };
    now.iter().any(|f| matches!(f.shape, Shape::Plane { n: m } if dot(m, n) > 1.0 - 1e-9) && (dot(sub(f.point, was.point), n) - extra).abs() < ON)
}

/// Puts extra metal on the picked faces of the working copy: `extra` mm there, where `typed` is what the user
/// asked for on the part. Rounds that are in the way come off for it and go back on. When all the `rounds` given
/// come off for the draft anyway, that is done here, and a second body stays without them: SolidCraft takes
/// rounds off a body as it was drawn, but not always off one with its faces moved.
fn add_metal(work: &str, picks: &[V3], extra: f64, typed: f64, rounds: Vec<Face>, on_part: impl Fn(V3) -> V3) -> Result<Machined, PluginError> {
    let r = plan::round;
    let refuse = |why: String| Err(invalid("finish_faces", why));
    let near = |p: V3| places(&[on_part(p)]);
    const YOURSELF: &str = "Leave that face out of Faces to machine later, or draw the extra metal on the part yourself before you round its edges";
    let read = || -> Result<_, PluginError> {
        let (lo, hi, _) = host::solid_box(work)?;
        let faces = faces_of(work)?;
        let edges = edges_in(&run("model.edges", json!({"body": work}))?, &faces);
        Ok((true_mesh(work, lo, hi)?, faces, edges))
    };
    let (mut mesh, mut faces, mut edges) = read()?;
    let (mut picked, mut points, mut patches): (Vec<usize>, Vec<V3>, Vec<Vec<usize>>) = (Vec::new(), Vec::new(), Vec::new());
    for &p in picks {
        match picked_face(&mesh, &faces, p) {
            // Two free-form faces can count as one here, and the picked point tells them apart.
            Some((k, patch)) if !picked.contains(&k) || faces[k].shape == Shape::Other => {
                points.push(if faces[k].shape == Shape::Other { p } else { faces[k].point });
                picked.push(k);
                patches.push(patch);
            }
            Some(_) => {}
            None => return refuse(format!("SolidCraft can't tell which face is near {}: pick it again, away from its edges", near(p))),
        }
    }
    if let Some((_, at)) = room_in_front(&mesh, &patches).filter(|x| x.0 <= extra + LEVEL) {
        return Err(invalid("allowance", format!("there is no room for so much extra metal on the face near {}: it would close the gap or the hole in front of it. Way out: leave that face out", near(at))));
    }
    let on_a_round = |f: &Face| format!("so much extra metal can't go on the face near {}. It is a rounded edge: pick only the flat face or the hole beside it, and the round moves with that", near(f.point));
    for (&k, patch) in picked.iter().zip(&patches) {
        // Metal inside a hollow round makes its radius smaller.
        if let Shape::Cylinder { at, axis, r } = faces[k].shape
            && r <= extra + LEVEL
            && normal(&corners(&mesh, mesh.triangles[patch[0]])).is_some_and(|(n, _)| {
                let d = sub(corners(&mesh, mesh.triangles[patch[0]])[0], at);
                dot(n, sub(d, axis.map(|x| x * dot(d, axis)))) < 0.0
            })
        {
            if can_go_back(&faces[k]) {
                return refuse(on_a_round(&faces[k]));
            }
            let less = at_most(r, extra, typed).map_or(String::new(), |most| format!("type at most {} mm, or ", plan::round(most)));
            return Err(invalid("allowance", format!("the hollow round face near {} has too small a radius for so much extra metal. Way out: {less}leave that face out", near(faces[k].point))));
        }
    }

    // A picked round gets the metal itself, so it stays on. It is a round that can come off after that, too.
    let round = picked.iter().map(|&k| &faces[k]).find(|f| can_go_back(f)).cloned();
    let mut off = if round.is_none() { rounds } else { Vec::new() };
    let mut gone = !off.is_empty() && take_off(work, &off, &faces, &edges)?;
    let for_draft = gone;
    if !gone {
        off.clear();
    }
    if round.is_none() && !for_draft && ways_to_add(&faces, &edges, &mesh, &picked, extra).iter().any(|w| w.1.is_some()) {
        // The rounds at the picked faces and at their neighbours, with all that hang together with those.
        let beside = |of: &[usize]| -> Vec<usize> { edges.iter().filter(|e| e.between.iter().any(|k| of.contains(k))).flat_map(|e| e.between).chain(of.iter().copied()).collect() };
        let reach = beside(&beside(&picked));
        let all: Vec<Face> = faces.iter().filter(|f| f.name.contains(":blend(")).cloned().collect();
        for g in round_groups(&all, &faces, &edges) {
            let close = g.iter().any(|&i| reach.iter().any(|&k| faces[k].name == all[i].name));
            if close && g.iter().all(|&i| can_go_back(&all[i])) {
                off.extend(g.iter().map(|&i| all[i].clone()));
            }
        }
    }
    if !off.is_empty() {
        gone = gone || take_off(work, &off, &faces, &edges)?;
        if !gone {
            return refuse(format!("SolidCraft can't take off the rounds beside the face near {}, and can't add metal there with them on. {YOURSELF}", near(points[0])));
        }
        (mesh, faces, edges) = read()?;
        picked.clear();
        for &p in &points {
            match picked_face(&mesh, &faces, p) {
                Some((k, _)) => picked.push(k),
                None => return refuse(format!("SolidCraft can't add metal to the face near {}. {YOURSELF}", near(p))),
            }
        }
    }
    let ways = ways_to_add(&faces, &edges, &mesh, &picked, extra);
    let of = |way: Add| (0..picked.len()).filter(|&i| ways[i].0 == way).collect::<Vec<usize>>();
    let (moved, straight) = (of(Add::Moved), of(Add::Straight));
    let offset_on = |body: &str, at: &[V3], by: f64| host::attempt(json!({"type": "offset_face", "body": body, "faces": at, "distance": format!("{by} mm")}));
    let offset = |at: &[V3], by: f64| offset_on(work, at, by);
    // Draws metal straight out of a face, and says whether that worked.
    let draw_out = |body: &str, at: V3, by: f64| -> Result<bool, PluginError> {
        let drawn = run("solid.extrude", json!({"face": at, "face_body": body, "start_offset": by, "direction": "negative", "distance": by + OVERLAP, "operation": "new"}))?;
        let metal = drawn["created_bodies"][0].as_str().ok_or_else(|| PluginError::Trap("solid.extrude did not say which body it made".into()))?;
        // Where SolidCraft can't join it, as on a fluted outline, the face moves after all.
        if host::attempt(json!({"type": "combine", "target": body, "tools": [metal], "operation": "join"}))?.is_err() {
            run("solid.remove", json!({"bodies": [metal]}))?;
            return Ok(offset_on(body, &[at], by)?.is_ok());
        }
        Ok(true)
    };
    // The refusal over a low step: whether to offer the `tops` that would have to be picked too, and the most to type.
    let runs_over = |low: &LowStep, tops: Option<&[V3]>, most: Option<f64>| {
        let mut ways = Vec::new();
        match tops {
            Some([_]) => ways.push("pick the top of that step too".to_string()),
            Some(tops) => ways.push(format!("pick the tops of the low steps too, near {}", places(&tops.iter().map(|&p| on_part(p)).collect::<Vec<_>>()))),
            None => {}
        }
        ways.extend(most.map(|most| format!("type at most {} mm", r(most))));
        ways.push("leave the lower face out".into());
        let out = if ways.len() == 1 { "Way out" } else { "Ways out" };
        invalid("allowance", format!("beside a picked face, near {}, there is a step only {} mm high: so much extra metal would run over it. {out}: {}", near(low.at), r(low.high / extra * typed), ways.join("; or ")))
    };
    // Whether rounds go back on a low step: metal nearly as high as it would leave them no room.
    let rounded = |low: &LowStep| {
        let on_it = |k: usize, p: V3| matches!(faces[k].shape, Shape::Plane { n } if (ON..=low.high).contains(&dot(sub(p, faces[k].point), n)));
        off.iter().any(|f| picked.iter().any(|&k| on_it(k, f.point)))
    };
    // SolidCraft refuses to move a face over a step. Metal drawn straight out would leave a hollow over it, without a word.
    let drawn: Vec<usize> = straight.iter().map(|&i| picked[i]).collect();
    if let Some(low) = low_steps(&faces, &edges, &mesh, &picked, &drawn, extra) {
        let mut all = picked.clone();
        while let Some(more) = low_steps(&faces, &edges, &mesh, &all, &all, extra) {
            all.extend((0..faces.len()).filter(|&k| more.tops.contains(&faces[k].point) && !all.contains(&k)).collect::<Vec<_>>());
        }
        let tops: Vec<V3> = all[picked.len()..].iter().map(|&k| faces[k].point).collect();
        let at: Vec<V3> = points.iter().chain(&tops).copied().collect();
        // Each way out is tried on a copy before it is offered.
        let works = |of: &[usize], by: f64| -> Result<bool, PluginError> {
            let body = host::copy(work, "Pattern to try on")?;
            let ways = ways_to_add(&faces, &edges, &mesh, of, by);
            let on = |way: Add| (0..of.len()).filter(|&i| ways[i].0 == way).map(|i| at[i]).collect::<Vec<V3>>();
            let moved = on(Add::Moved);
            if !moved.is_empty() && offset_on(&body, &moved, by)?.is_err() {
                return Ok(false);
            }
            for p in on(Add::Straight) {
                if !draw_out(&body, p, by)? {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        let with_tops = works(&all, extra)?;
        let most = match at_most(low.high, extra, typed) {
            Some(most) if !rounded(&low) && works(&picked, most / typed * extra)? => Some(most),
            _ => None,
        };
        return Err(runs_over(&low, with_tops.then_some(&tops[..]), most));
    }
    // First the ones that move, while no face has a new name.
    if !moved.is_empty() {
        let at: Vec<V3> = moved.iter().map(|&i| points[i]).collect();
        let made = offset(&at, extra)?;
        // Where SolidCraft may well refuse it, a face that it did move is looked at too.
        let doubt = ways.iter().find_map(|w| w.1);
        let done = made.is_ok() && (doubt.is_none() || {
            let now = faces_of(work)?;
            moved.iter().all(|&i| there_now(&now, &faces[picked[i]], extra))
        });
        if !done {
            if let Some(f) = &round {
                return refuse(on_a_round(f));
            }
            if let Ok(made) = &made {
                host::take_back(&[made.feature])?;
            }
            // Each way out is tried before it is offered.
            let works = |at: &[V3], by: f64| -> Result<bool, PluginError> {
                let Ok(made) = offset(at, by)? else { return Ok(false) };
                host::take_back(&[made.feature])?;
                Ok(true)
            };
            if let Some(low) = low_steps(&faces, &edges, &mesh, &picked, &picked, extra) {
                let with_tops = works(&[at.clone(), low.tops.clone()].concat(), extra)?;
                let most = match at_most(low.high, extra, typed) {
                    Some(most) if !rounded(&low) && works(&at, most / typed * extra)? => Some(most),
                    _ => None,
                };
                if with_tops || most.is_some() {
                    return Err(runs_over(&low, with_tops.then_some(&low.tops[..]), most));
                }
            }
            if let Some((at, why)) = doubt {
                return refuse(format!("SolidCraft can't add metal there: near {}, {why}. {YOURSELF}", near(at)));
            }
            let mut less = String::new();
            for part in [0.5, 0.25, 0.125] {
                if let Some(most) = at_most(extra * part, extra, typed)
                    && works(&at, most / typed * extra)?
                {
                    less = format!("Type {} mm or less, or ", r(most));
                    break;
                }
            }
            let at: Vec<V3> = at.into_iter().map(&on_part).collect();
            let leave = if less.is_empty() { "Leave" } else { "leave" };
            return refuse(format!("SolidCraft can't add so much extra metal at the faces near {}, because of the shape beside them. {less}{leave} the face out that is in the way, or draw the extra metal on the part yourself", places(&at)));
        }
    }
    for &i in &straight {
        if !draw_out(work, points[i], extra)? {
            return refuse(format!("SolidCraft can't add so much extra metal at the face near {}, because of the shape beside it. {YOURSELF}", near(points[i])));
        }
    }
    if off.is_empty() {
        return Ok(Machined::default());
    }
    if !straight.is_empty() {
        // The end of what was drawn out has a name of its own, and the rounds are to go back there.
        let now = faces_of(work)?;
        for &i in &straight {
            let Shape::Plane { n } = faces[picked[i]].shape else { continue };
            let end = [0, 1, 2].map(|k| points[i][k] + extra * n[k]);
            let is_new = |f: &&Face| !faces.iter().any(|g| base(&g.name) == base(&f.name));
            let there = now.iter().filter(is_new).filter(|f| matches!(f.shape, Shape::Plane { n: m } if dot(m, n) > 1.0 - 1e-9) && f.shape.off(f.point, end).is_some_and(|d| d < ON));
            let far = |f: &Face| dot(sub(f.point, end), sub(f.point, end));
            if let Some(f) = there.min_by(|a, b| far(a).total_cmp(&far(b))) {
                // Both names stay: another face can have the old one too.
                let also: Vec<Face> = off.iter().filter_map(|r| with_parent(r, base(&faces[picked[i]].name), base(&f.name))).collect();
                off.extend(also);
            }
        }
    }
    let bare = if for_draft { Some(host::copy(work, "Pattern without rounds")?) } else { None };
    let PutBack { smaller, lost, .. } = put_back(work, &off)?;
    if let Some(&p) = lost.first() {
        return refuse(format!("the round near {} could not be put back beside so much extra metal. {YOURSELF}", near(p)));
    }
    Ok(Machined { smaller, bare: bare.map(|b| (b, off)) })
}

/// A half's body with its box.
struct Half {
    cope: bool,
    body: String,
}

impl Half {
    /// The way it is drawn: up for the cope.
    fn way(&self) -> f64 {
        if self.cope { 1.0 } else { -1.0 }
    }
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let r = plan::round;
    host::limit_calls(PluginError::Unsupported("the part has too many walls of different heights for one run: simplify it".into()));
    host::look_before_meshing();
    let parts = host::parts(&o.frames.body, false)?;
    let part = &parts[0];
    if let Some((body, _)) = o.finish.iter().find(|f| f.0 != *part) {
        return Err(invalid("finish_faces", format!("one of the faces is on `{body}`, not on the part `{part}`")));
    }
    if let Some((body, _)) = o.core.face.as_ref().filter(|f| f.0 != *part) {
        return Err(invalid("hole_face", format!("that face is on `{body}`, not on the part `{part}`")));
    }

    step(0.0, "Reading the part")?;
    let (min, max, part_volume) = host::solid_box(part)?;
    pouring::small_enough(&o.pour, part_volume)?;
    let bounds = Bounds { min, max };
    let mesh = host::part_mesh(part, min, max)?;
    let survey = Survey::new(&mesh, bounds, GRID);
    let parting = casting::flat_height(o.frames.parting, &None, Frame::new(2), &survey)?;
    let mut thicknesses = thicknesses(&mesh, bounds);
    let thick = thickest(&thicknesses).filter(|t| t.1 >= THICK * t.2);

    step(0.1, "Adding the allowances")?;
    let grow = 1.0 + o.shrink;
    // About the middle of the frames and the parting, which stay where they are.
    let origin = [bounds.mid(0), bounds.mid(1), parting];
    let grown = |p: V3| [0, 1, 2].map(|i| origin[i] + (p[i] - origin[i]) * grow);
    // How far up the pattern is moved, to bring a machined end back to the split.
    let lift = Cell::new(0.0);
    let on_part = |p: V3| [0, 1, 2].map(|i| origin[i] + (p[i] - if i == 2 { lift.get() } else { 0.0 } - origin[i]) / grow);
    let work = host::copy(part, "Pattern in work")?;
    if o.shrink > 0.0 {
        run("solid.scale", json!({"bodies": [work], "factor": grow, "origin": origin}))?;
    }
    // The metal left for machining shrinks too.
    let extra = o.allowance * grow;
    let machined = extra > 0.0 && !o.finish.is_empty();
    let mut metal = Machined::default();
    if machined {
        let faces: Vec<V3> = o.finish.iter().map(|f| grown(f.1)).collect();
        let rounds = if o.rounds { rounds_to_rework(&faces_of(&work)?, parting) } else { Vec::new() };
        metal = add_metal(&work, &faces, extra, o.allowance, rounds, on_part)?;
    }
    let mut smaller = metal.smaller;

    let mut core = None;
    // The pattern's box without the prints, and the prints from above.
    let mut unprinted = None;
    let mut prints: Vec<pouring::Print> = Vec::new();
    let mut vertical = false;
    // Heights to offer when this one locks: the middle, a level hole's, which its core would fill, and the
    // part's two ends.
    let mut others: Vec<(f64, Option<Shape>)> = vec![(grown([0.0, 0.0, bounds.mid(2)])[2], None)];
    let mut frames_round = part.clone();
    let mut frames_box = bounds;
    if o.prints {
        let holes = run("inspect.holes", json!({"body": work}))?;
        others.extend(level_holes(&holes));
        let near = o.core.face.as_ref().map(|f| grown(f.1));
        let at = hole_wall(&holes, near, extra, parting);
        if near.is_some() && at.is_none() {
            return Err(invalid("hole_face", "that face is not the wall of a round hole: pick the round wall inside a straight through hole, or leave this empty"));
        }
        if let Some(at) = at {
            let (lo, hi, _) = host::solid_box(&work)?;
            let (hole, p, _) = sandcore::find(&work, at, lo, hi, &o.core).map_err(|e| for_the_part(e, &work, part))?;
            if hole.axis[2].abs() > 1.0 - 1e-6 {
                return Err(invalid("hole_face", "this hole stands upright, along the way the pattern is drawn. The core that Sand core makes is straight, and a print that lets go of the sand must taper, so the two would not fit: leave this empty, and the sand itself forms the hole. Or turn the part so the hole lies level"));
            }
            let level = hole.start[2] - parting;
            if hole.axis[2].abs() > 1e-6 || level.abs() > LEVEL {
                let fix = if hole.axis[2].abs() > 1e-6 { "turn the part so the hole lies level".to_string() } else { format!("set The pattern splits to At a height, {} mm", r(on_part(hole.start)[2] - min[2])) };
                return Err(invalid("hole_face", format!("the core has to lie in the parting, and this hole's middle does not: {fix}")));
            }
            unprinted = Some(Bounds { min: lo, max: hi });
            let print = |a: f64, b: f64| {
                let at = |t: f64| [0, 1].map(|i| hole.start[i] + t * hole.axis[i]);
                pouring::Print { from: at(a), to: at(b), r: p.r + p.clearance }
            };
            let out = p.print + p.clearance;
            prints = vec![print(-out, 0.0), print(hole.depth, hole.depth + out)];
            let blank = host::copy(&work, "Part for Sand core")?;
            let far = hi[0] + 2.0 * p.length();
            let seat = sandcore::seat(&p, &hole, [far, origin[1], origin[2]])?;
            if let Some((bare, _)) = &metal.bare {
                let seat = host::copy(&seat, "Core seat for the draft")?;
                run("solid.combine", json!({"target": bare, "tools": [seat], "operation": "join"}))?;
            }
            run("solid.combine", json!({"target": work, "tools": [seat], "operation": "join"}))?;
            frames_round = host::copy(&work, "Part for Sand frames")?;
            let (lo, hi, _) = host::solid_box(&frames_round)?;
            frames_box = Bounds { min: lo, max: hi };
            core = Some((hole, p, blank));
        } else {
            vertical = holes["holes"].as_array().into_iter().flatten().any(|h| h["through"] == true && host::triple(&h["axis"]).is_some_and(|a| unit(a)[2].abs() > 0.999));
        }
    }
    others.extend([min, max].map(|p| (grown(p)[2], None)));
    let grip = o.frames.sizes.reach() - o.board;
    if o.form == Form::Board && grip < LEAST_GRIP {
        return Err(invalid("board_thickness", format!("with a {} mm board between the frames, their {} would hold only {} mm: use a board of at most {} mm, or higher lock blocks here and in Sand frames", o.board, if o.frames.sizes.pin.is_some() { "pins" } else { "locks" }, r(grip.max(0.0)), r(o.frames.sizes.reach() - LEAST_GRIP))));
    }

    step(0.3, "Looking for places that lock in the sand")?;
    let (mut lo, mut hi, _) = host::solid_box(&work)?;
    let mut mesh = true_mesh(&work, lo, hi)?;
    let mut faces = faces_of(&work)?;
    // Extra metal on the end that the part is split at would be a thin half of its own. Moved back to the split,
    // the pattern is one piece with a flat back, and the frames stay as they are made round the part.
    if let Some(up) = machined.then(|| end_moved(bounds, [lo[2], hi[2]], parting)).flatten()
        && core.is_none()
        && locks(&mesh, &faces, parting - up).is_empty()
    {
        let bodies: Vec<&String> = std::iter::once(&work).chain(metal.bare.as_ref().map(|b| &b.0)).collect();
        run("solid.move", json!({"bodies": bodies, "matrix": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, up]]}))?;
        lift.set(up);
        lo[2] += up;
        hi[2] += up;
        mesh.translate([0.0, 0.0, up]);
        faces = faces_of(&work)?;
    }
    let stuck = locks(&mesh, &faces, parting);
    if !stuck.is_empty() {
        let (pockets, hang): (Vec<&Lock>, Vec<&Lock>) = stuck.iter().partition(|l| l.pocket);
        let at: Vec<V3> = hang.iter().map(|l| on_part(l.at)).collect();
        let halves = match (hang.iter().any(|l| l.cope), hang.iter().any(|l| !l.cope)) {
            (true, true) => "both halves",
            (true, false) => "the cope (upper) half",
            _ => "the drag (lower) half",
        };
        let tried: Vec<(&(f64, Option<Shape>), Vec<Lock>)> = others.iter().filter(|(z, _)| (z - parting).abs() > LEVEL).map(|t| (t, locks(&without(&mesh, t.1.as_ref()), &faces, t.0))).collect();
        let works = tried.iter().find(|(_, l)| l.is_empty()).map(|(t, _)| *t);
        let height = |z: f64| to_type(on_part([0.0, 0.0, z])[2] - min[2]);
        let other = works.map(|(z, hole)| {
            let why = if hole.is_some() { "where the hole lies level in the split and its core forms it" } else { "where nothing hangs over" };
            format!("set The pattern splits to At a height, {} mm, {why}", height(*z))
        });
        let pocket = (!pockets.is_empty()).then(|| {
            let at: Vec<V3> = pockets.iter().map(|l| on_part(l.at)).collect();
            format!("a pocket opens at the split, near {} (mm, in the design). The sand in it would have to hang from the other half of the mold. Such patterns exist, but this tool does not make them", places(&at))
        });
        if let (Some(pocket), true) = (&pocket, hang.is_empty()) {
            let way = other.map_or("The middle and both ends of the part do not work as the split either. A pocket works here when it opens away from the split and the outside walls do not get wider toward its mouth".to_string(), |o| format!("Way out: {o}"));
            return Err(invalid("parting", format!("{pocket}. {way}")));
        }
        let other = other.unwrap_or_else(|| {
            let but = tried.iter().find(|(_, l)| l.iter().all(|l| l.pocket)).map_or(String::new(), |(t, _)| format!(". At {} mm only a pocket that opens at the split is in the way, and this tool does not make patterns with one", height(t.0)));
            format!("split the pattern at another height (the middle and both ends do not work either{but})")
        });
        let pocket = pocket.map_or(String::new(), |p| format!(". Also, {p}"));
        return Err(invalid("parting", format!(
            "the pattern would lock in the sand and tear it when it is drawn: {} of {halves} hang{} over sand, near {} (mm, in the design). Ways out: {other}; turn the part so another side is up; or, for a straight round through hole, turn it so the hole lies level, split the pattern through its middle, and let Sand core form it{pocket}",
            if at.len() == 1 { "a face".to_string() } else { format!("{} faces", at.len()) }, if at.len() == 1 { "s" } else { "" }, places(&at)
        )));
    }

    step(0.4, "Finding the walls")?;
    let angles = Drafts { outside: o.draft.to_radians(), inside: o.inside.to_radians() };
    let (mut work, mut rounds) = (work, Vec::new());
    if let Some((bare, off)) = metal.bare {
        run("solid.remove", json!({"bodies": [work]}))?;
        (work, rounds) = (bare, off);
    } else if o.rounds {
        rounds = rounds_to_rework(&faces, parting);
        if !rounds.is_empty() {
            let edges = edges_in(&run("model.edges", json!({"body": work}))?, &faces);
            if !take_off(&work, &rounds, &faces, &edges)? {
                // The walls that they run into get no draft then, and are named.
                rounds.clear();
            }
        }
    }
    let mesh = if rounds.is_empty() {
        mesh
    } else {
        faces = faces_of(&work)?;
        let (lo, hi, _) = host::solid_box(&work)?;
        true_mesh(&work, lo, hi)?
    };
    let mut walls = walls(&mesh, &faces, parting, &angles);

    step(0.5, "Splitting the pattern")?;
    let mut halves: Vec<Half> = Vec::new();
    if parting - lo[2] < LEVEL || hi[2] - parting < LEVEL {
        halves.push(Half { cope: parting - lo[2] < LEVEL, body: work.clone() });
    } else {
        let reply = run("solid.split_body", json!({"body": work, "plane": {"origin": origin, "normal": [0, 0, 1]}}))?;
        let made: Vec<String> = reply["created_bodies"].as_array().into_iter().flatten().filter_map(|b| b.as_str().map(str::to_string)).collect();
        let names: Vec<&str> = std::iter::once(work.as_str()).chain(made.iter().map(String::as_str)).collect();
        for (body, (a, b)) in names.iter().zip(host::boxes(&names)?) {
            halves.push(Half { cope: (a[2] + b[2]) / 2.0 > parting, body: body.to_string() });
        }
        halves.sort_by_key(|h| h.cope);
        if halves.len() != 2 || halves[0].cope == halves[1].cope {
            return Err(invalid("parting", "at this height the pattern falls into more than two pieces: split it at another height"));
        }
    }

    step(0.6, "Adding draft")?;
    let (mut meet, mut least) = (0.0f64, f64::INFINITY);
    let mut bare_at: Vec<V3> = Vec::new();
    let mut pattern_volume = 0.0;
    let mut finished = Bounds { min: [f64::INFINITY; 3], max: [f64::NEG_INFINITY; 3] };
    let mut meshes: Vec<Mesh> = Vec::new();
    let mut pieces = 1;
    let mut rounded = 0;
    let mut missing: Vec<V3> = Vec::new();
    add_draft(&halves, &mut walls, parting, origin, &angles)?;
    for h in &halves {
        let half = usize::from(h.cope);
        let way = h.way();
        if !rounds.is_empty() {
            let back = put_back(&h.body, &rounds)?;
            rounded += back.count;
            smaller.extend(back.smaller);
            // An edge of the other half, or one that a core print covers, is not here: only one that is counts.
            missing.extend(back.lost.into_iter().filter(|p| !rounds.iter().any(|f| f.point == *p)).map(on_part));
        }
        let faces = faces_of(&h.body)?;
        let (off, lean) = read_back(&faces, &walls, half, parting, &angles).map_err(|(_, e)| PluginError::Trap(format!("the pattern did not come out right: {e}")))?;
        meet = meet.max(off);
        least = least.min(lean);
        let (a, b, volume) = host::solid_box(&h.body)?;
        pattern_volume += volume;
        for i in 0..3 {
            finished.min[i] = finished.min[i].min(a[i]);
            finished.max[i] = finished.max[i].max(b[i]);
        }
        let made = true_mesh(&h.body, a, b)?;
        pieces = pieces.max(made.solid_pieces());
        if let Some(l) = locks(&made, &faces, parting).first() {
            return Err(PluginError::Trap(format!("the pattern did not come out right: it locks in the sand near {}", places(&[on_part(l.at)]))));
        }
        bare_at.extend(bare(&made, &faces, parting, way, angles.outside, host::meshed_within()).into_iter().map(on_part));
        // Flat walls that lean, but too little: SolidCraft tilts only a wall that is exactly upright.
        for f in &faces {
            if let Shape::Plane { n } = f.shape
                && n[2].abs() >= 1e-7
                && n[2] * way > 0.0
                && (n[2] * way).asin() < angles.outside - 1e-5
            {
                bare_at.push(on_part(f.point));
            }
        }
        meshes.push(made);
    }

    let two = halves.len() == 2;
    let sag = host::meshed_within();
    let pins = if o.form == Form::Loose && two { dowels([&meshes[0], &meshes[1]], Bounds { min: lo, max: hi }, parting, o.dowel, sag) } else { None };
    let mut way_in = None;
    if o.pour.any() {
        for t in &mut thicknesses {
            *t = (t.0 * grow, grown(t.1));
        }
        let half = |cope: bool| halves.iter().position(|h| h.cope == cope).map(|i| &meshes[i]);
        let pattern = pouring::Pattern { drag: half(false), cope: half(true), bounds: finished, part: unprinted.unwrap_or(finished), prints, parting };
        let dowels: Vec<([f64; 2], f64, f64)> = pins.iter().flat_map(|d| d.at.into_iter().zip([o.dowel, o.dowel * SECOND_DOWEL]).map(|((x, y), t)| ([x, y], t, parting + d.deep))).collect();
        // How high the cope is hangs on heights alone, which these pieces do not change.
        let over = inside_by(&frames_box, &finished).map(|x| -x);
        let sizes = flask::Sizes { below: sand_to_set(o.frames.sizes.below, over[1]), above: sand_to_set(o.frames.sizes.above, over[2]), ..o.frames.sizes };
        let high = flask::layout(sizes, frames_box.min, frames_box.max, parting).map_err(|(field, why)| invalid(field, why))?.fit(0.0).heights[1];
        let plan = pattern.layout(&o.pour, high, angles.outside, &thicknesses, &dowels)?;
        // The frames go round these pieces too: Sand frames gets a body with a thin sheet as wide as all of them.
        let print = plan.footprint(&o.pour, &pouring::Rect { min: [finished.min[0], finished.min[1]], max: [finished.max[0], finished.max[1]] }, high);
        if core.is_none() {
            frames_round = host::copy(part, "Part for Sand frames")?;
        }
        let z = frames_box.mid(2) + 0.013 * frames_box.size(2);
        let thin = SHEET.min(frames_box.size(2) / 4.0);
        let sheet = host::block([print.min[0], print.min[1], z], [print.max[0], print.max[1], z + thin], "Sheet in work")?;
        run("solid.combine", json!({"target": frames_round, "tools": [sheet], "operation": "join"}))?;
        let (lo, hi, _) = host::solid_box(&frames_round)?;
        frames_box = Bounds { min: lo, max: hi };
        way_in = Some((plan, finished));
        for i in 0..2 {
            finished.min[i] = print.min[i];
            finished.max[i] = print.max[i];
        }
        if o.pour.runner {
            finished.min[2] = finished.min[2].min(parting - o.pour.runner_depth);
        }
    }

    // The frames are made round the part, and the pattern is larger: that much more sand is set there.
    let asked = o.frames.sizes;
    let over = inside_by(&frames_box, &finished).map(|x| -x);
    let sizes = flask::Sizes { side: sand_to_set(asked.side, over[0]), below: sand_to_set(asked.below, over[1]), above: sand_to_set(asked.above, over[2]), ..asked };
    if sizes.side > MOST_SAND {
        return Err(invalid("sand_side", format!("the pattern reaches {} mm farther out than the part, and Sand frames takes at most {MOST_SAND} mm of sand with that: ask for at most {} mm", r(over[0]), r((MOST_SAND - over[0]).floor()))));
    }
    let lay = flask::layout(sizes, frames_box.min, frames_box.max, parting).map_err(|(field, why)| {
        let half = match field {
            "sand_below" => TooTall { name: "drag", part: parting - frames_box.min[2], asked: asked.below, set: sizes.below },
            "sand_above" => TooTall { name: "cope", part: frames_box.max[2] - parting, asked: asked.above, set: sizes.above },
            _ => return invalid(field, why),
        };
        invalid(field, half.say(o.shrink > 0.0, machined))
    })?;
    let fit = lay.fit(0.0);
    let room = |i: usize, way: f64| fit.centre[i] + way * fit.inside[i] / 2.0;
    let frames = Bounds { min: [room(0, -1.0), room(1, -1.0), parting - fit.heights[0]], max: [room(0, 1.0), room(1, 1.0), parting + fit.heights[1]] };
    let sand = inside_by(&frames, &finished);
    if sand.iter().zip([asked.side, asked.below, asked.above]).any(|(left, asked)| *left < asked - 1e-6) {
        return Err(PluginError::Trap(format!("the frames did not come out right: the sand beside, below and above the pattern is {:?} mm", sand.map(r))));
    }
    let top = parting + fit.heights[1];
    if let Some((plan, pattern)) = &way_in {
        plan.check(&o.pour, pattern, parting, top)?;
    }
    if o.form == Form::Loose && pieces > 1 {
        return Err(invalid("form", format!("split here, one half of the pattern is {pieces} loose pieces that nothing keeps in place: choose Both halves on a board, or split it at another height")));
    }

    step(0.8, if o.form == Form::Board { "Making the board" } else { "Making the dowels" })?;
    let mut bodies: Vec<String> = Vec::new();
    let mut print: Vec<String> = Vec::new();
    let mut dowel_reply = Value::Null;
    let mut notes: Vec<String> = Vec::new();
    // The loose pieces are shaped to the pattern before it is on its board.
    let mut stand: Vec<String> = Vec::new();
    let mut extra: Vec<(String, bool)> = Vec::new();
    let mut on_board = pattern_volume;
    if let Some((plan, _)) = &way_in {
        let under = halves.iter().find(|h| h.cope).unwrap_or(&halves[0]).body.clone();
        let peg = (o.form == Form::Board).then(|| pouring::Layout::peg_in(o.board));
        stand.extend(plan.sprue_body(&o.pour, parting, top, peg)?);
        let (runner, gates) = plan.feed(&o.pour, parting)?;
        stand.extend(plan.feeder_body(top, &under, &gates)?);
        extra.extend(runner.map(|b| (b, false)));
        if let (Some(cope), false) = (halves.iter().find(|h| h.cope), gates.is_empty()) {
            // The gates go into its wall, so they are one body with it.
            run("solid.combine", json!({"target": cope.body, "tools": gates, "operation": "join"}))?;
        } else {
            extra.extend(gates.into_iter().map(|b| (b, true)));
        }
        if o.form == Form::Board {
            let all: Vec<&str> = halves.iter().map(|h| h.body.as_str()).chain(extra.iter().map(|e| e.0.as_str())).collect();
            on_board = 0.0;
            for body in all {
                on_board += host::solid_box(body)?.2;
            }
        }
    }
    if o.form == Form::Loose {
        for h in &halves {
            let name = host::rename(&h.body, if h.cope { "Cope pattern" } else { "Drag pattern" })?;
            host::colour(&name, if h.cope { COPE_COLOUR } else { DRAG_COLOUR })?;
            bodies.push(name);
        }
        print.extend(bodies.iter().map(|b| format!("`{b}`")));
        if two {
            match pins {
                Some(Dowels { at, deep, wall }) => {
                    let sizes = [o.dowel, o.dowel * SECOND_DOWEL];
                    let before = [host::solid_box(&bodies[0])?.2, host::solid_box(&bodies[1])?.2];
                    for ((x, y), d) in at.into_iter().zip(sizes) {
                        // Tight in the cope half, which keeps the dowel: page 341.
                        for (body, d, z) in [(&bodies[1], d, parting - 1.0), (&bodies[0], d + 2.0 * DOWEL_PLAY, parting - deep)] {
                            run("solid.cylinder", json!({"diameter": d, "height": deep + 1.0, "base": [x, y, z], "axis": "Z", "operation": "cut", "targets": [body]}))?;
                        }
                    }
                    // A hole that breaks out of the pattern takes less than a whole one.
                    for ((body, before), play) in bodies.iter().zip(before).zip([DOWEL_PLAY, 0.0]) {
                        let whole: f64 = sizes.iter().map(|d| TAU / 8.0 * (d + 2.0 * play).powi(2) * deep).sum();
                        let took = before - host::solid_box(body)?.2;
                        if (took - whole).abs() > 1e-2 * whole + 1e-6 * before {
                            return Err(PluginError::Trap(format!("the pattern did not come out right: the dowels' holes in `{body}` take {} mm³ and should take {} mm³", r(took), r(whole))));
                        }
                    }
                    let mut pins = Vec::new();
                    for ((x, y), d) in at.into_iter().zip(sizes) {
                        let name = format!("Dowel {} mm", r(d));
                        let reply = run("solid.cylinder", json!({"diameter": d, "height": 2.0 * (deep - DOWEL_SHORT), "base": [x, y, parting - deep + DOWEL_SHORT], "axis": "Z", "body_name": name}))?;
                        pins.push(host::created(&reply, "solid.cylinder")?);
                    }
                    let all: Vec<&String> = bodies.iter().chain(&pins).collect();
                    no_overlap(&all)?;
                    dowel_reply = json!({"bodies": pins, "diameters_mm": sizes.map(r), "length_mm": r(2.0 * (deep - DOWEL_SHORT)), "hole_depth_mm": r(deep), "least_wall_mm": r(wall), "at": at.map(|(x, y)| [r(x), r(y)])});
                    bodies.extend(pins);
                }
                None => notes.push(format!("no dowels: there is no room at the parting for two holes of {} mm with {DOWEL_WALL} mm round them. Try a thinner dowel, or both halves on a board", o.dowel)),
            }
            if dowel_reply.is_null() {
                no_overlap(&bodies.iter().collect::<Vec<_>>())?;
            }
        }
    } else {
        let name = board(o, &fit, &halves, &extra, parting, on_board)?;
        host::colour(&name, DRAG_COLOUR)?;
        print.push(format!("`{name}`"));
        bodies.push(name);
    }
    if let (Some((plan, _)), false) = (&way_in, stand.is_empty()) {
        let lift = if o.form == Form::Board { o.board } else { 0.0 };
        // The half that the feeder stands on: the last of the pattern's bodies is the cope's, if there is one.
        let target = if lift > 0.0 { &bodies[0] } else { &bodies[halves.len() - 1] };
        plan.peg_holes(&o.pour, target, parting, lift)?;
        if lift > 0.0 {
            run("solid.move", json!({"bodies": stand, "matrix": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, lift]]}))?;
        }
        for body in &stand {
            host::solid_box(body)?;
        }
        print.extend(stand.iter().map(|b| format!("`{b}`")));
        bodies.extend(stand.iter().cloned());
        no_overlap(&bodies.iter().collect::<Vec<_>>())?;
    }

    if let Some((_, _, blank)) = &core {
        host::hide(&[blank, &frames_round])?;
    } else if way_in.is_some() {
        host::hide(&[&frames_round])?;
    }
    if o.hide_part {
        host::hide(&[part])?;
    }
    step(1.0, "Done")?;
    host::reveal(&bodies.iter().map(String::as_str).collect::<Vec<_>>())?;

    // What to look at first.
    let named: Vec<Value> = walls.iter().filter_map(|w| Some(json!({"at": on_part(w.at).map(r), "why": w.why.as_ref()?}))).chain(bare_at.iter().map(|p| json!({"at": p.map(r), "why": "it is curved or leans a little, and SolidCraft adds draft only to upright flat and round walls"}))).collect();
    if !named.is_empty() {
        let at: Vec<V3> = named.iter().filter_map(|n| host::triple(&n["at"])).collect();
        notes.insert(0, format!("NO DRAFT on {} of the pattern's walls, near {}: they can tear the sand when you draw the pattern. The list no_draft says why for each. Change them in the part, or sand the pattern there by hand", named.len(), places(&at)));
    }
    if !machined && (o.allowance > 0.0 || !o.finish.is_empty()) {
        let (what, fix) = if o.finish.is_empty() { ("you typed extra metal and picked no face for it", "pick the faces in Faces to machine later") } else { ("you picked faces to machine later, and Extra metal on those faces is 0", "type how much") };
        notes.insert(0, format!("NO EXTRA METAL was added: {what}. If there is something to machine, {fix} and run this again"));
    }
    // One can stand there under two names.
    let taken = (0..rounds.len()).filter(|&k| !rounds[..k].iter().any(|f| f.point == rounds[k].point)).count();
    if taken > 0 {
        notes.push(format!("{} rounded faces that ran into upright walls were taken off, and {rounded} edges rounded again after the walls got their draft", taken));
    }
    for (asked, got) in &smaller {
        let is = got.map_or("smaller".to_string(), |g| format!("{} mm", r(g)));
        notes.insert(0, format!("SMALLER ROUND: a round of {} mm no longer fits, and is {is} in the pattern", r(*asked)));
    }
    if !missing.is_empty() {
        notes.insert(0, format!("SHARP EDGE: SolidCraft could not round {} edges again after the walls got their draft, near {}. Round them on the pattern by hand, or run this again with Redo rounds next to walls off", missing.len(), places(&missing)));
    }
    if lift.get() != 0.0 {
        notes.push(format!("the part is split at its {end}, and that {end} gets extra metal: the pattern stands {} mm {} than the part, so that it is one piece with its flat back at the split", r(lift.get().abs()), if lift.get() > 0.0 { "higher" } else { "lower" }, end = if lift.get() > 0.0 { "base" } else { "top" }));
    }
    let tall: Vec<V3> = deep_holes(&walls).into_iter().map(on_part).collect();
    if vertical || !tall.is_empty() {
        let tall = if tall.is_empty() { String::new() } else { format!(" Deeper than wide (our own warning, not a rule from a book), so the sand in it breaks easily: near {}. Leave such a hole out of the part and drill it, or turn the part so it lies level and use Sand core", places(&tall)) };
        notes.push(format!("upright holes get no core print: the sand itself forms them, narrower at the parting by the draft.{tall}"));
    }
    if o.prints && core.is_none() {
        notes.push("no core prints: the part has no single straight round through hole that lies level in the parting. For one that you pick in Hole for a core, this tool says what is missing".into());
    }
    match thick {
        _ if o.pour.feeder => {}
        Some((at, most, usual)) => notes.push(format!("near {} the part is about {} mm thick, and most of it about {} mm. The thick place sets last and can end up hollow or sunken: it may need a riser, a store of metal that feeds it. This tool computes no riser: ask somebody who casts this metal", places(&[at]), r(most.round()), r(usual.round()))),
        None => notes.push("no riser is computed. A riser is a store of metal that feeds a thick place while it sets; no place here is much thicker than the rest (our own check: 1 1/2 times)".into()),
    }
    if let Some((plan, _)) = &way_in {
        notes.extend(plan.notes(&o.pour, fit.heights[1]));
    }
    let missing: Vec<&str> = [(o.pour.sprue, "the sprue (where you pour)"), (o.pour.runner, "the runner and the gate (the way to the part)")].iter().filter(|m| !m.0).map(|m| m.1).collect();
    if !missing.is_empty() {
        let offer = if o.metal == "aluminum" { "For a small aluminum part this tool can make patterns for them: see Pouring" } else { "This tool has numbers for them only for small aluminum parts" };
        notes.push(format!("not made here: {}. {offer}, or cut them in the sand by hand", missing.join(", and ")));
    }
    let vents = thin_sand(&walls).into_iter().map(on_part).collect::<Vec<_>>();
    notes.push(format!("from {BOOK}: the shrinkage (table 10-1, page 303), at least 1 degree of draft (page 304), more inside than outside (page 304), dowels as far apart as they go and of two diameters (page 341). Our own choices: how much more draft inside, the dowels' sizes and play, the board's thickness, and the sand round the pattern"));

    let height = to_type(parting - frames_box.min[2]);
    let ready = lay.fit(pattern_volume).ready;
    let up = |x: f64| r((x * 10.0 - 1e-6).ceil() / 10.0);
    let sheet = job_sheet(o, &Sheet {
        sizes, print: &print, two, cope: halves.iter().any(|h| h.cope), frames_round: &frames_round, height, fit: &fit, kg: up(ready * o.frames.density), liters: up(ready),
        dowels: (!dowel_reply.is_null()).then(|| (o.dowel, 2.0 * ((dowel_reply["hole_depth_mm"].as_f64().unwrap_or(0.0)) - DOWEL_SHORT))),
        core: core.as_ref().map(|(_, p, blank)| (blank.as_str(), p.print, p.clearance)),
        lift: core.as_ref().and_then(|(_, p, _)| Some(p.lift(liquid(o.metal)?, o.frames.density))),
        vents: &vents,
        sprue_at: way_in.as_ref().and_then(|(plan, _)| plan.sprue),
    });
    let what = match (o.form, two) {
        (Form::Board, true) => "both halves of the pattern on the two sides of one board",
        (Form::Board, false) => "the pattern on one side of a board",
        (Form::Loose, true) => "a split pattern in two loose halves",
        (Form::Loose, false) => "a pattern in one piece with a flat back",
    };
    let mut reply = json!({
        "summary": format!("Made {what} for casting {part} in {}, {} % larger than the part{}. Nobody has cast from this tool's patterns yet.",
            o.metal, r(o.shrink * 100.0), if core.is_some() { ", with the prints for its core" } else { "" }),
        "part": part,
        "bodies": bodies,
        "job_sheet": sheet,
        "metal": o.metal,
        "larger_percent": r(o.shrink * 100.0),
        "machining_mm": if machined { r(o.allowance) } else { 0.0 },
        "parting_z": r(parting),
        "moved_up_mm": r(lift.get()),
        "walls_with_draft": walls.iter().filter(|w| w.why.is_none()).count(),
        "no_draft": named,
        "dowels": dowel_reply,
        "core": core.as_ref().map(|(hole, p, blank)| json!({"for_sand_core": blank, "hole_mm": r(hole.diameter), "print_length_mm": r(p.print), "print_clearance_mm": p.clearance})),
        "frames": {
            "round": frames_round, "height_mm": height, "inside_mm": fit.inside.map(r), "drag_board": fit.boards[0], "cope_board": fit.boards[1],
            "sand_side_mm": sizes.side, "sand_above_mm": sizes.above, "sand_below_mm": sizes.below,
            "sand_left_mm": {"side": r(sand[0]), "below": r(sand[1]), "above": r(sand[2])}
        },
        "sand_ready": {"kg": up(ready * o.frames.density), "liters_rammed": up(ready)},
        "checked": {"halves_meet_within_mm": if two { json!((meet * 2e4).round() / 1e4) } else { Value::Null }, "least_draft_deg": if least.is_finite() { json!(r(least)) } else { Value::Null }, "locks_in_the_sand": false},
        "volume_cm3": r(pattern_volume / 1000.0),
        "vent_here": vents.iter().map(|p| p.map(r)).collect::<Vec<_>>(),
        "host_calls": host::calls(),
        "notes": notes,
    });
    if let Some((plan, _)) = &way_in {
        reply["pouring"] = plan.figures(&o.pour, fit.heights[1]);
    }
    Ok(reply)
}

/// What a liquid metal of this name weighs, g/cm³, if it is known here.
fn liquid(metal: &str) -> Option<f64> {
    let i = match metal {
        "aluminum" => 0,
        "cast iron" | "steel" => 1,
        "brass" | "bronze" => 2,
        _ => return None,
    };
    Some(sandcore::LIQUID[i].2)
}

/// Both halves (or the one there is) on the two sides of a flat board between the frames, as one body: the
/// cope's half is lifted by the board's thickness, straight up. The board reaches as far as the frames do
/// and has a notch for each of the cope's tongues, with the locks' own play, so it goes in one way only. For
/// frames with pins it has a round hole and a slot instead, as the cope has. Two pins let it lie wrong side up
/// wherever they are, so a D is cut in its drag side, over the end boards where no sand is. `extra` are more pieces of the
/// pattern and whether each is on the cope's side; all of them together are `pattern` mm³.
fn board(o: &Options, fit: &Fit, halves: &[Half], extra: &[(String, bool)], parting: f64, pattern: f64) -> Result<String, PluginError> {
    let ([cx, cy], [x, y], play) = (fit.centre, fit.outer, o.frames.sizes.play);
    let name = host::rename(&host::block([cx - x, cy - y, parting], [cx + x, cy + y, parting + o.board], "Board in work")?, "Pattern board")?;
    let mut volume = 4.0 * x * y * o.board;
    if let Some(p) = fit.pins {
        let ([x0, y0], [x1, y1], [long, wide]) = (p.at[0], p.at[1], p.slot);
        volume -= (TAU / 8.0 * p.hole * p.hole + long * wide) * o.board;
        run("solid.cylinder", json!({"diameter": p.hole, "height": o.board + 2.0, "base": [x0, y0, parting - 1.0], "axis": "Z", "operation": "cut", "targets": [name]}))?;
        run("solid.box", json!({
            "length": long, "width": wide, "height": o.board + 2.0, "corner": [x1 - long / 2.0, y1 - wide / 2.0, parting - 1.0], "operation": "cut", "targets": [name]
        }))?;
        // Beside the block that the slot is in.
        let (strokes, area) = flask::drag_mark([x1, (y1 + o.frames.sizes.block_width / 2.0 + cy + y) / 2.0]);
        let deep = flask::MARK_DEPTH.min(o.board / 3.0);
        volume -= area * deep;
        for (a, b) in strokes {
            run("solid.box", json!({
                "length": b[0] - a[0], "width": b[1] - a[1], "height": deep + 1.0, "corner": [a[0], a[1], parting - 1.0], "operation": "cut", "targets": [name]
            }))?;
        }
    }
    for (a, b) in fit.tongues.into_iter().filter(|_| fit.pins.is_none()) {
        // From the inner side of the tongue out past the board's end.
        let (x0, x1) = if a[0] < cx { (cx - x - 1.0, b[0] + play) } else { (a[0] - play, cx + x + 1.0) };
        let (y0, y1) = (a[1] - play, b[1] + play);
        volume -= (x1 - x0 - 1.0) * (y1 - y0) * o.board;
        run("solid.box", json!({
            "length": x1 - x0, "width": y1 - y0, "height": o.board + 2.0, "corner": [x0, y0, parting - 1.0], "operation": "cut", "targets": [name]
        }))?;
    }
    let up: Vec<&str> = halves.iter().filter(|h| h.cope).map(|h| h.body.as_str()).chain(extra.iter().filter(|e| e.1).map(|e| e.0.as_str())).collect();
    if !up.is_empty() {
        run("solid.move", json!({"bodies": up, "matrix": [[1, 0, 0, 0], [0, 1, 0, 0], [0, 0, 1, o.board]]}))?;
    }
    let tools: Vec<&str> = halves.iter().map(|h| h.body.as_str()).chain(extra.iter().map(|e| e.0.as_str())).collect();
    run("solid.combine", json!({"target": name, "tools": tools, "operation": "join"}))?;
    let (_, _, made) = host::solid_box(&name)?;
    if (made - volume - pattern).abs() > 1e-5 * volume {
        return Err(PluginError::Trap(format!("the board came out at {} mm³ and should be {} mm³", plan::round(made), plan::round(volume + pattern))));
    }
    Ok(name)
}

fn no_overlap(bodies: &[&String]) -> Result<(), PluginError> {
    let reply = run("inspect.interference", json!({"bodies": bodies}))?;
    let shared: f64 = reply["interferences"].as_array().into_iter().flatten().filter_map(|p| p["volume_mm3"].as_f64()).sum();
    if shared > TOUCH_MM3 || reply["unchecked"].as_array().is_none_or(|u| !u.is_empty()) {
        return Err(PluginError::Trap(format!("the pattern's pieces overlap by {} mm³, or could not be checked", plan::round(shared))));
    }
    Ok(())
}

/// What the job sheet is written from.
struct Sheet<'a> {
    /// What to set in Sand frames.
    sizes: flask::Sizes,
    print: &'a [String],
    two: bool,
    cope: bool,
    frames_round: &'a str,
    height: f64,
    fit: &'a Fit,
    kg: f64,
    liters: f64,
    /// The thicker dowel's diameter, and how long both are.
    dowels: Option<(f64, f64)>,
    /// The body for Sand core, the prints' length and clearance.
    core: Option<(&'a str, f64, f64)>,
    /// How hard the metal lifts that core, in grams.
    lift: Option<f64>,
    /// Places in the design where thin sand stands between two faces.
    vents: &'a [V3],
    /// Where the sprue's pattern stands, seen from above.
    sprue_at: Option<[f64; 2]>,
}

fn job_sheet(o: &Options, s: &Sheet) -> Vec<String> {
    let r = plan::round;
    let sizes = &s.sizes;
    let mut out = vec![
        "WORDS. Pattern: the shape you press into sand; the metal fills the hollow it leaves. Drag: the lower frame of sand. Cope: the upper one. Parting: where they meet. Draft: a slight slope on the walls, so the pattern comes out without tearing the sand.".to_string(),
        format!("MAKE THE PATTERN. Print or mill {}. Do not scale it again: it is already {} % larger than the part, because {} shrinks as it cools. Make it smooth and seal it, so the sand does not stick.", s.print.join(" and "), r(o.shrink * 100.0), o.metal),
    ];
    if let Some((d, long)) = s.dowels {
        out.push(format!("DOWELS. Cut two round pins {} long: {} mm and {} mm thick. Glue them into the cope half. They slide into the drag half. Two sizes, so the halves go together one way only.", length(long), r(d), r(d * SECOND_DOWEL)));
    }
    out.push(format!(
        "FRAMES. Run Sand frames with {} `{}`, Frames meet: At a height, {} mm. Set Sand round, above and below to {}, {} and {} mm: what you asked for here, plus what the pattern is larger than the body you pick there. {} The inside comes out {} x {} mm.",
        if s.core.is_some() || o.pour.any() { "the hidden body (show it first)" } else { "the part" }, s.frames_round, s.height, r(sizes.side), r(sizes.above), r(sizes.below),
        match sizes.pin {
            Some(d) => format!("Choose Two pins, {} mm thick, and keep the pin blocks at {} x {} mm and the play at {} mm, as here.", r(d), r(sizes.block_width), r(sizes.block_height), r(sizes.play)),
            None => format!("Keep the lock blocks at {} x {} mm and the play at {} mm, as here.", r(sizes.block_width), r(sizes.block_height), r(sizes.play)),
        },
        r(s.fit.inside[0]), r(s.fit.inside[1])
    ));
    if let Some((blank, print, clearance)) = s.core {
        out.push(format!("CORE. Run Sand core on the hidden body `{blank}` (show it first) and pick the wall of the same hole, with Core print length {} mm, Core print clearance {} mm and Taper 0. It has the allowances, so the core fits this pattern; a core made on the part itself is too small.{}", r(print), r(clearance), match s.lift {
            Some(g) if g >= 0.5 => format!(" Liquid metal lifts it by about {} g, and only the sand over its two prints holds it down.", g.round()),
            _ => String::new(),
        }));
    }
    out.push(format!("SAND. Have about {} kg ready ({} liters rammed), spare included.", s.kg, s.liters));
    let mut steps: Vec<String> = Vec::new();
    let stand = {
        let sprue = match s.sprue_at {
            Some(_) if o.form == Form::Board => "Stand the sprue pattern on the board, thin end down, its peg in the small hole.".to_string(),
            Some([x, y]) => format!("Stand the sprue pattern on the sand beside the pattern, thin end down, at X {} and Y {} mm in the design.", r(x), r(y)),
            None => "Keep a round stick upright in the sand beside the pattern, for the hole you pour into.".to_string(),
        };
        if o.pour.feeder { format!("{sprue} Stand the feeder pattern on its place on the pattern, narrow end down.") } else { sprue }
    };
    let loose: Vec<&str> = [(o.pour.sprue, "the sprue pattern"), (o.pour.feeder, "the feeder pattern")].iter().filter(|l| l.0).map(|l| l.1).collect();
    let mut vent = format!(
        "Push vents, thin holes for the steam and the air, into the sand from outside while the pattern is still in it: over every high part of the pattern (US Navy Foundry Manual, 1958, page 103){}. One founder's practice is a wire about 3/4 mm thick (https://youtu.be/NXtTfJ-FG70?t=586). Stop short of the pattern.",
        if s.vents.is_empty() { String::new() } else { format!(", and where thin sand stands between two faces: near {}", places(s.vents)) }
    );
    if !loose.is_empty() {
        vent.push_str(&format!(" Then draw {} straight up out of the top of the cope.", loose.join(" and ")));
    }
    let cope_side = "Set the cope frame on it, the letters C and D on the same side.";
    if o.form == Form::Board {
        steps.push(if sizes.pin.is_some() {
            "Lay the cope frame upside down. Put the board on it, the side with the D up, its round hole over the round hole and its slot over the slot. The pins do not stop the board from lying wrong side up: the D tells. Set the drag frame on it upside down, the letters on the same side: its two pins go through the board into the cope.".into()
        } else {
            "Lay the cope frame upside down, so its lock tongues point up. Put the board on it: the notches go over the tongues, one way only, with the drag side of the pattern up. Set the drag frame on it upside down, the letters on the same side.".to_string()
        });
        steps.push("Ram the drag: fill the upper frame in layers, press each one firmly, and scrape the top level.".into());
        steps.push("Turn it over: lay a flat board on top, clamp everything together, and turn it so the cope frame is up.".into());
        steps.push(format!("Ram the cope the same way. {stand}"));
        steps.push(vent);
        steps.push("Lift the cope straight up, then draw the pattern: tap the board lightly and lift it straight up.".into());
    } else {
        let first = if s.cope && !s.two {
            "Ram the drag: lay the drag frame upside down on a flat board, fill it with sand in layers, press each one firmly, and scrape it level. There is no pattern in this half.".to_string()
        } else {
            format!("Ram the drag: lay the {} on a flat board, its flat side down. Put the drag frame round it, upside down. Fill it with sand in layers, press each one firmly, and scrape it level.", if s.two { "drag half of the pattern" } else { "pattern" })
        };
        steps.push(first);
        steps.push("Turn it over with a flat board on top. Dust the face with parting powder, so the cope does not stick to it.".into());
        steps.push(format!("Ram the cope: {}{cope_side} {stand} Fill and ram as before.", if s.two { "put the cope half of the pattern on the drag half. " } else if s.cope { "lay the pattern on the sand, its flat side down. " } else { "" }));
        steps.push(vent);
        steps.push("Lift the cope straight up and lay it on its back.".into());
        steps.push(format!("Draw the pattern: tap it lightly to loosen it, and lift {} straight out of the sand.", if s.two { "each half" } else { "it" }));
    }
    steps.push(if o.pour.runner && o.pour.gates > 0 {
        "Look at the runner and the gates in the sand: smooth broken edges, and take out loose sand.".into()
    } else if o.pour.runner {
        "Cut the gate, the way from the runner to the part, into the sand by hand. Take out loose sand.".into()
    } else {
        "Cut the runner and the gate, the way from the pouring hole to the part, into the sand by hand. Take out loose sand.".to_string()
    });
    if s.core.is_some() {
        steps.push("Set the core in the hollows at its two ends, its flat down in the hollow with the flat.".into());
    }
    steps.push("Close once as a trial: set the cope on the drag, the letters on the same side, press lightly, and lift it off again. Look for sand that was rubbed or crushed, and mend it.".into());
    steps.push("Blow out: blow the loose sand out of both halves, the runner and the sprue.".into());
    steps.push("Look down the sprue from the top of the cope: it must be open all the way, with no loose sand in it. This order, trial, blow out, look, close, is one founder's practice (https://youtu.be/IrS_-NalXt0?t=715).".into());
    steps.push("Close: put the cope back on the drag, the letters on the same side. Clamp the frames or put weights on top, because the metal can lift them.".into());
    out.extend(steps.into_iter().enumerate().map(|(i, s)| format!("STEP {}. {s}", i + 1)));
    out.push("WARNING. Molten metal can kill. This sheet does not teach melting or pouring and gives no pouring temperature: learn that from somebody trained, and follow your metal supplier's instructions. Damp cores, damp tools and water can make molten metal erupt.".into());
    out.push("WARNING. The pattern must be out of the mold before you pour. Metal must never touch the frames or the pattern: they only shape and hold the sand.".into());
    out.push("Nobody has cast from a pattern of this tool yet, so nothing here promises a good casting. Try a small one first and measure it.".into());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    const O: Drafts = Drafts { outside: 0.017453292519943295, inside: 0.03490658503988659 };

    fn plane(name: &str, n: V3, point: V3) -> Face {
        Face { name: name.into(), point, shape: Shape::Plane { n } }
    }
    /// The six faces of a box.
    fn box_faces(a: V3, b: V3, out: f64) -> Vec<Face> {
        let mid = [0, 1, 2].map(|i| (a[i] + b[i]) / 2.0);
        (0..3)
            .flat_map(|i| {
                [(a[i], -out), (b[i], out)].map(|(at, sign)| {
                    let (mut n, mut p) = ([0.0; 3], mid);
                    n[i] = sign;
                    p[i] = at;
                    plane("", n, p)
                })
            })
            .collect()
    }
    fn turned(mut m: Mesh) -> Mesh {
        m.triangles.iter_mut().for_each(|t| t.swap(1, 2));
        m
    }

    #[test]
    fn the_shrinkages_are_the_books() {
        let larger = |metal: &str| Options::read(&json!({ "metal": metal })).unwrap().shrink * 12.0;
        for (metal, inches) in [("cast-iron", 0.125), ("steel", 0.25), ("aluminum", 0.15625), ("brass", 0.1875), ("bronze", 0.1875)] {
            assert!((larger(metal) - inches).abs() < 1e-12, "{metal}");
        }
        assert!((Options::read(&json!({"metal": "other", "shrink": 2.5})).unwrap().shrink - 0.025).abs() < 1e-12);
        assert!(Options::read(&json!({"metal": "tin"})).is_err());
        // The dialog says the same as the table here.
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let entry = manifest["runtime"]["entries"].as_array().unwrap().iter().find(|e| e["name"] == "sand-pattern").unwrap();
        let titles: Vec<String> = entry["input_schema"]["properties"]["metal"]["oneOf"].as_array().unwrap().iter().map(|c| c.to_string()).collect();
        for (metal, inches) in [("cast-iron", "1/8"), ("steel", "1/4"), ("aluminum", "5/32"), ("brass", "3/16"), ("bronze", "3/16")] {
            assert!(titles.iter().any(|t| t.contains(metal) && t.contains(inches)), "{metal}: {titles:?}");
        }
    }

    #[test]
    fn settings_that_cannot_work_are_refused() {
        for bad in [json!({"draft": 0}), json!({"draft": 3, "inside_draft": 2}), json!({"form": "plate"}), json!({"allowance": -1}), json!({"board_thickness": 1}), json!({"finish_faces": [{"body": "A"}]})] {
            assert!(Options::read(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_are_read_as_solidcraft_writes_them() {
        assert_eq!(base("F2:side:l5@F5.1#2"), "F2:side:l5");
        assert_eq!(base("F5:side#[F2:side:l7,F5:top]#1"), "F5:side");
        assert_eq!(parents("F3:blend(F2:side:l4|F2:side:l5)@F5.1"), Some(["F2:side:l4".into(), "F2:side:l5".into()]));
        assert_eq!(parents("F2:blend(F1:+z|F1:-x)#[F2:blend(F1:+z|F1:-y),F2:blend(F1:-x|F1:-y)]"), Some(["F1:+z".into(), "F1:-x".into()]));
        assert_eq!(parents("F1:+z"), None);
        assert_eq!(split_names("F2:side:l4@F5.1|F8:section#1"), ["F2:side:l4@F5.1", "F8:section#1"]);
    }

    /// 60 x 40 x 30 parted at 10: 20 mm in the cope and 10 in the drag. Both gain what the higher one
    /// does, 20 tan 1° = 0.349 mm, so the drag's walls keep their size 20 mm down, under its base.
    #[test]
    fn a_boxs_walls_gain_the_same_in_both_halves() {
        let (a, b) = ([0.0; 3], [60.0, 40.0, 30.0]);
        let w = walls(&cuboid(a, b), &box_faces(a, b, 1.0), 10.0, &O);
        assert_eq!(w.len(), 4);
        for x in &w {
            assert_eq!((x.reach, x.inside, x.why.clone()), ([10.0, 20.0], false, None));
            assert!((x.gain(&O) - 20.0 * O.outside.tan()).abs() < 1e-12);
        }
        for (half, keeps) in [(0, -10.0), (1, 30.0)] {
            let t = tilts(&box_faces(a, b, 1.0), &w, half, 10.0, &O);
            assert_eq!(t.len(), 1);
            assert_eq!(t[0].2.len(), 4);
            assert!((t[0].0 - 1.0).abs() < 1e-9 && (t[0].1 - keeps).abs() < 1e-9, "{t:?}");
        }
    }

    #[test]
    fn a_pockets_walls_are_inside_and_a_slot_too_deep_for_draft_is_named() {
        let (a, b) = ([0.0; 3], [60.0, 60.0, 30.0]);
        let pocket = |lo: V3, hi: V3| {
            let mesh = Mesh::merged(&[cuboid(a, b), turned(cuboid(lo, hi))]);
            let mut f = box_faces(a, b, 1.0);
            f.extend(box_faces(lo, hi, -1.0));
            walls(&mesh, &f, 0.0, &O)
        };
        let w = pocket([20.0, 20.0, 10.0], [40.0, 40.0, 30.0]);
        assert_eq!(w.iter().filter(|x| x.inside).count(), 4);
        assert!(w.iter().all(|x| x.why.is_none()));
        // 28 mm deep: each side gains 30 tan 2° = 1.05 mm at the parting, and the slot is 2 mm wide.
        let w = pocket([29.0, 20.0, 2.0], [31.0, 40.0, 30.0]);
        assert_eq!(w.iter().filter(|x| x.why.as_ref().is_some_and(|y| y.contains("only 2 mm") || y.contains("only 1.95 mm"))).count(), 2, "{w:?}");
    }

    #[test]
    fn what_hangs_over_sand_is_found_and_what_does_not_is_not() {
        // A post with a ledge out at the top.
        let m = Mesh::merged(&[cuboid([0.0; 3], [10.0, 10.0, 30.0]), cuboid([10.0, 0.0, 20.0], [20.0, 10.0, 30.0])]);
        let l = locks(&m, &[], 0.0);
        assert_eq!(l.len(), 1);
        assert!(l[0].cope && l[0].at[2] == 20.0 && l[0].at[0] > 10.0 && !l[0].pocket);
        // Parted at the ledge, or at the top, nothing hangs.
        assert!(locks(&m, &[], 20.0).is_empty() && locks(&m, &[], 30.0).is_empty());
        // The same ledge below the parting, looking up.
        let foot = Mesh::merged(&[cuboid([0.0; 3], [10.0, 10.0, 30.0]), cuboid([10.0, 0.0, 0.0], [20.0, 10.0, 10.0])]);
        assert!(locks(&foot, &[], 30.0).iter().all(|l| !l.cope) && locks(&foot, &[], 30.0).len() == 1);
        // One of 0.05 mm is the triangles' rounding, one of 0.2 mm is not.
        let hair = |x: f64| Mesh::merged(&[cuboid([0.0; 3], [10.0, 10.0, 30.0]), cuboid([10.0, 0.0, 20.0], [10.0 + x, 10.0, 30.0])]);
        assert!(locks(&hair(0.05), &[], 0.0).is_empty() && locks(&hair(0.2), &[], 0.0).len() == 1);
    }

    /// A base that leans, parted halfway up the lean: the half of it above the parting hangs over sand,
    /// though each of its triangles also reaches below. Under a tenth of a millimeter it does not count.
    #[test]
    fn a_leaning_base_is_cut_at_the_parting() {
        let leaning = |rise: f64| {
            let mut m = cuboid([0.0; 3], [40.0, 40.0, 30.0]);
            m.points.iter_mut().filter(|p| p[2] == 0.0 && p[0] > 0.0).for_each(|p| p[2] = rise);
            m
        };
        let l = locks(&leaning(1.0), &[], 0.5);
        assert!(l.len() == 1 && l[0].cope && l[0].at[0] > 20.0, "{l:?}");
        assert!(locks(&leaning(1.0), &[], 0.0).len() == 1 && locks(&leaning(1.0), &[], 1.0).is_empty());
        assert!(locks(&leaning(0.15), &[], 0.1).is_empty());
        let half = beyond(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 10.0]], 5.0, 1.0);
        assert!((seen_from_above(&half) - 12.5).abs() < 1e-12, "{half:?}");
    }

    /// An upright round wall cut on a slant at its top: a triangle between has a normal that looks down.
    #[test]
    fn a_round_walls_triangles_take_the_true_walls_direction() {
        let on = |deg: f64, z: f64| [3.0 * f64::cos(deg.to_radians()), 3.0 * f64::sin(deg.to_radians()), z];
        let t = [on(0.0, 0.0), on(20.0, 1.0), on(10.0, 5.0)];
        let n = normal(&t).unwrap().0;
        assert!(n[2].abs() > 1e-3);
        let wall = |shape| vec![Face { name: String::new(), point: [3.0, 0.0, 0.0], shape }];
        assert_eq!(looks_up(&t, n, &wall(Shape::Cylinder { at: [0.0; 3], axis: [0.0, 0.0, 1.0], r: 3.0 })), 0.0);
        assert_eq!(looks_up(&t, n, &[]), n[2]);
        // A cone that narrows going up looks up, from outside.
        let half = 10f64.to_radians();
        let c = |deg: f64, z: f64| { let r = (20.0 - z) * half.tan(); [r * f64::cos(deg.to_radians()), r * f64::sin(deg.to_radians()), z] };
        let t = [c(0.0, 0.0), c(20.0, 0.0), c(10.0, 5.0)];
        let up = looks_up(&t, normal(&t).unwrap().0, &wall(Shape::Cone { apex: [0.0, 0.0, 20.0], axis: [0.0, 0.0, -1.0], half }));
        assert!((up - half.sin()).abs() < 1e-9, "{up}");
    }

    /// A bar with a level hole locks at every height, but not at the hole's own once a core fills it.
    #[test]
    fn a_level_hole_is_left_out_where_its_core_would_be() {
        let hole = json!({"holes": [
            {"center": [0, 0, 10], "axis": [1, 0, 0], "diameter": 8, "depth": 60, "through": true},
            {"center": [0, 0, 10], "axis": [0, 0, 1], "diameter": 8, "depth": 60, "through": true}
        ]});
        let found = level_holes(&hole);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 10.0);
        let mut bar = cuboid([0.0, -10.0, 0.0], [60.0, 10.0, 20.0]);
        // The hole's wall in eight strips, looking in.
        let on = |k: usize, x: f64| { let a = (k as f64 + 0.5) * TAU / 8.0; [x, 4.0 * a.cos(), 10.0 + 4.0 * a.sin()] };
        for k in 0..8 {
            let i = bar.points.len();
            bar.points.extend([on(k, 0.0), on(k + 1, 0.0), on(k, 60.0), on(k + 1, 60.0)]);
            bar.triangles.extend([[i, i + 2, i + 1], [i + 1, i + 2, i + 3]]);
        }
        assert!(!locks(&bar, &[], 10.0).is_empty());
        assert!(locks(&without(&bar, found[0].1.as_ref()), &[], 10.0).is_empty());
    }

    #[test]
    fn a_curved_wall_without_numbers_is_named_and_a_rolling_side_is_not() {
        let m = cuboid([0.0; 3], [10.0, 10.0, 20.0]);
        assert_eq!(bare(&m, &[], 0.0, 1.0, O.outside, 0.1).len(), 1);
        assert!(bare(&m, &box_faces([0.0; 3], [10.0, 10.0, 20.0], 1.0), 0.0, 1.0, O.outside, 0.1).is_empty());
        // Walls 2 mm high that lean 0.5 degrees where 1 is asked: that is 0.02 mm, less than the triangles
        // may be off, and more than exact triangles are.
        let mut low = cuboid([0.0; 3], [10.0, 10.0, 2.0]);
        low.points.iter_mut().filter(|p| p[2] > 0.0).for_each(|p| *p = [5.0 + (p[0] - 5.0) * 0.9965, 5.0 + (p[1] - 5.0) * 0.9965, 2.0]);
        assert_eq!([bare(&low, &[], 0.0, 1.0, O.outside, 0.1).len(), bare(&low, &[], 0.0, 1.0, O.outside, 0.0).len()], [0, 1]);
    }

    #[test]
    fn dowels_go_far_apart_with_material_round_them_or_not_at_all() {
        let (a, b) = ([0.0; 3], [80.0, 30.0, 40.0]);
        let split = |b: V3| [cuboid(a, [b[0], b[1], 20.0]), cuboid([0.0, 0.0, 20.0], b)];
        let halves = split(b);
        let Dowels { at: [p, q], deep, wall } = dowels([&halves[0], &halves[1]], Bounds { min: a, max: b }, 20.0, 6.0, 0.0).unwrap();
        assert_eq!(deep, 9.0);
        let least = [p, q].iter().flat_map(|&(x, y)| [x, 80.0 - x, y, 30.0 - y]).fold(f64::INFINITY, f64::min);
        assert!((wall - (least - 3.15)).abs() < 1e-9 && wall >= DOWEL_WALL, "{wall}");
        assert!((p.0 - q.0).hypot(p.1 - q.1) > 60.0);
        for (x, y) in [p, q] {
            assert!(x > 5.0 && x < 75.0 && y > 5.0 && y < 25.0, "{x} {y}");
        }
        let thin = split([9.0, 9.0, 40.0]);
        assert!(dowels([&thin[0], &thin[1]], Bounds { min: a, max: [9.0, 9.0, 40.0] }, 20.0, 6.0, 0.0).is_none());
        // Turned half round, the thick dowel meets the thin one's hole and does not go in.
        assert!(6.0 > 6.0 * SECOND_DOWEL + 2.0 * DOWEL_PLAY);
    }

    /// An upright bar with many sides.
    fn drum(c: [f64; 2], r: f64, z: [f64; 2]) -> Mesh {
        let n = 64;
        let on = |k: usize, z: f64| { let a = TAU * (k % n) as f64 / n as f64; [c[0] + r * a.cos(), c[1] + r * a.sin(), z] };
        let mut m = Mesh { points: vec![[c[0], c[1], z[0]], [c[0], c[1], z[1]]], triangles: Vec::new(), shift: [0.0; 3] };
        for k in 0..n {
            m.points.extend([on(k, z[0]), on(k, z[1])]);
            let (a, b, c, d) = (2 + 2 * k, 3 + 2 * k, 2 + 2 * ((k + 1) % n), 3 + 2 * ((k + 1) % n));
            m.triangles.extend([[a, c, b], [b, c, d], [0, c, a], [1, b, d]]);
        }
        m
    }

    /// The halves decide, not the part's box or its shape before the rounds: in a round half the corners of
    /// the box are air, and a hole thinner than the way between two points looked at is still a hole.
    #[test]
    fn dowels_keep_their_wall_in_the_finished_halves() {
        let bounds = Bounds { min: [-30.0, -30.0, -20.0], max: [30.0, 30.0, 20.0] };
        let round = [drum([0.0; 2], 30.0, [-20.0, 0.0]), drum([0.0; 2], 30.0, [0.0, 20.0])];
        let d = dowels([&round[0], &round[1]], bounds, 0.0, 6.0, 0.05).unwrap();
        for (x, y) in d.at {
            assert!(x.hypot(y) + 3.15 + DOWEL_WALL < 30.0, "{d:?}");
        }
        assert!(d.wall >= DOWEL_WALL);
        // Only the cope is pierced, by a 1 mm hole just where the first dowel went.
        let (x, y) = d.at[0];
        let pierced = Mesh::merged(&[round[1].clone(), turned(drum([x + 1.7, y], 0.5, [0.0, 20.0]))]);
        let e = dowels([&round[0], &pierced], bounds, 0.0, 6.0, 0.05).unwrap();
        for (u, v) in e.at {
            assert!((u - x - 1.7).hypot(v - y) - 0.5 > 3.15 + DOWEL_WALL, "{e:?}");
        }
    }

    /// What the review of the first version measured: 2.74 mm of sand was left of 10.
    #[test]
    fn the_sand_asked_for_is_left_round_the_larger_pattern() {
        // A block of 60 x 60 x 100, parted at 78, steel, 6.4 mm to machine on its base.
        let grow = 1.0 + 0.25 / 12.0;
        let part = Bounds { min: [0.0; 3], max: [60.0, 60.0, 100.0] };
        let wide = 0.6 + 86.0 * O.outside.tan();
        let pattern = Bounds { min: [-wide, -wide, 78.0 - 84.4 * grow], max: [60.0 + wide, 60.0 + wide, 78.0 + 22.0 * grow] };
        let over = inside_by(&part, &pattern).map(|x| -x);
        assert!((over[1] - 8.158).abs() < 1e-3 && (over[2] - 0.458).abs() < 1e-3, "{over:?}");
        assert_eq!(sand_to_set(10.0, over[1]), 18.2);
        assert_eq!([sand_to_set(50.8, 0.0), sand_to_set(50.8, 0.2), sand_to_set(50.8, 0.21)], [50.8, 51.0, 51.1]);
    }

    /// A round pan, parted at its mouth or turned over: its floor looks back at the parting, but the pan
    /// shuts the sand in all round.
    #[test]
    fn a_pocket_that_opens_at_the_split_is_told_from_an_undercut() {
        let mut pan = Mesh::merged(&[drum([0.0; 2], 40.0, [0.0, 30.0]), turned(drum([0.0; 2], 36.0, [4.0, 30.0]))]);
        // Both bars end at the mouth, which is open.
        let points = pan.points.clone();
        pan.triangles.retain(|t| t.iter().any(|&i| points[i][2] < 30.0));
        let l = locks(&pan, &[], 30.0);
        assert!(l.len() == 1 && l[0].pocket && !l[0].cope, "{l:?}");
        // The same floor with one side open is a ledge.
        let ledge = Mesh::merged(&[cuboid([0.0; 3], [40.0, 40.0, 4.0]), cuboid([0.0, 0.0, 4.0], [4.0, 40.0, 30.0])]);
        assert!(locks(&ledge, &[], 30.0).iter().all(|l| !l.pocket) && !locks(&ledge, &[], 30.0).is_empty());
    }

    /// 20 mm wide and 5 deep in the top of a 60 mm cube parted at its base; 20 wide through 20; 20 wide and
    /// 21 deep; and a quarter of a round, the corner of a pocket.
    #[test]
    fn a_holes_depth_is_its_own() {
        let deep = |high: f64, from: f64, quarter: bool| {
            let mut hole = turned(drum([30.0, 30.0], 10.0, [from, high]));
            if quarter {
                let points = hole.points.clone();
                hole.triangles.retain(|t| t.iter().all(|&i| points[i][0] >= 30.0 && points[i][1] >= 30.0));
            }
            let mesh = Mesh::merged(&[cuboid([0.0; 3], [60.0, 60.0, high]), hole]);
            let wall = Face { name: String::new(), point: [40.0, 30.0, (from + high) / 2.0], shape: Shape::Cylinder { at: [30.0, 30.0, 0.0], axis: [0.0, 0.0, 1.0], r: 10.0 } };
            let w = walls(&mesh, &[wall], 0.0, &O);
            assert_eq!(w.len(), 1);
            deep_holes(&w).len()
        };
        assert_eq!([deep(60.0, 55.0, false), deep(20.0, 0.0, false), deep(21.0, 0.0, false), deep(60.0, 20.0, true)], [0, 0, 1, 0]);
        assert_eq!(stretches(vec![(5.0, 9.0), (0.0, 2.0), (2.0, 3.0), (6.0, 7.0)]), [(0.0, 3.0), (5.0, 9.0)]);
    }

    #[test]
    fn a_thick_place_is_told_from_the_rest() {
        // A 30 mm cube on a plate 5 mm thick.
        let m = Mesh::merged(&[cuboid([0.0; 3], [100.0, 100.0, 5.0]), cuboid([35.0, 35.0, 5.0], [65.0, 65.0, 35.0])]);
        let (at, most, usual) = thickest(&thicknesses(&m, Bounds { min: [0.0; 3], max: [100.0, 100.0, 35.0] })).unwrap();
        assert!((most - 30.0).abs() < 1e-6 && (usual - 5.0).abs() < 1e-6, "{most} {usual}");
        assert!(at[0] > 35.0 && at[0] < 65.0 && at[2] > 5.0);
        // A bar of 20 x 20 lying on its edge is 20 mm thick, and not the 28 mm it is along Z.
        let mut m = cuboid([0.0, -10.0, -10.0], [100.0, 10.0, 10.0]);
        let h = 0.5f64.sqrt();
        m.points.iter_mut().for_each(|p| *p = [p[0], h * (p[1] - p[2]), h * (p[1] + p[2])]);
        let (min, max) = m.bounds();
        assert!((thickest(&thicknesses(&m, Bounds { min, max })).unwrap().1 - 20.0).abs() < 1e-6);
    }

    #[test]
    fn the_hole_in_the_parting_is_found_also_with_metal_left_in_it() {
        let hole = |z: f64, d: f64| json!({"center": [0, 0, z], "axis": [1, 0, 0], "diameter": d, "depth": 60, "through": true});
        let one = json!({"holes": [hole(10.0, 16.0)]});
        assert_eq!(hole_wall(&one, None, 0.0, 10.0), Some([30.0, 8.0, 10.0]));
        assert_eq!(hole_wall(&one, None, 0.0, 11.0), None);
        assert_eq!(hole_wall(&json!({"holes": [hole(10.0, 16.0), hole(10.0, 8.0)]}), None, 0.0, 10.0), None);
        // Picked at 8 mm, and 1.5 mm of metal came on since.
        assert_eq!(hole_wall(&json!({"holes": [hole(10.0, 13.0)]}), Some([30.0, 8.0, 10.0]), 1.5, 10.0), Some([30.0, 6.5, 10.0]));
        assert_eq!(hole_wall(&one, Some([30.0, 20.0, 10.0]), 0.0, 10.0), None);
    }

    fn round(name: &str, z: f64) -> Face {
        Face { name: name.into(), point: [0.0; 3], shape: Shape::Cylinder { at: [0.0, 0.0, z], axis: [1.0, 0.0, 0.0], r: 4.0 } }
    }

    #[test]
    fn rounds_are_taken_off_only_when_they_can_go_back() {
        let wall = plane("F1:-y", [0.0, -1.0, 0.0], [0.0; 3]);
        let top = plane("F1:+z", [0.0, 0.0, 1.0], [0.0, 0.0, 30.0]);
        let r = round("F2:blend(F1:+z|F1:-y)", 26.0);
        assert_eq!(rounds_to_rework(&[wall.clone(), top.clone(), r.clone()], 10.0).len(), 1);
        // It starts at the parting; it comes from another program; no wall is at it.
        assert!(rounds_to_rework(&[wall.clone(), top.clone(), r.clone()], 26.0).is_empty());
        assert!(rounds_to_rework(&[wall, top.clone(), round("face 7", 26.0)], 10.0).is_empty());
        assert!(rounds_to_rework(&[top, r.clone()], 10.0).is_empty());
        let edges = json!({"edges": [
            {"name": "F1:+z@F5.1|F1:-y@F5.1", "mid": [1, 2, 3]}, {"name": "F1:+x|F1:+z", "mid": [4, 5, 6]}
        ]});
        assert_eq!(round_picks(&edges, &[r]), vec![(4.0, vec![[1.0, 2.0, 3.0]])]);
    }

    fn sheet(p: Value, two: bool, cope: bool, core: bool) -> String {
        let o = Options::read(&p).unwrap();
        let fit = flask::layout(o.frames.sizes, [0.0; 3], [100.0; 3], 50.0).map_err(|e| e.1).unwrap().fit(0.0);
        let print = ["`Drag pattern`".to_string(), "`Cope pattern`".to_string()];
        job_sheet(&o, &Sheet { sizes: flask::Sizes { below: 58.9, ..o.frames.sizes }, print: &print, two, cope, frames_round: "Pipe", height: 50.0, fit: &fit, kg: 20.0, liters: 12.5, dowels: Some((6.0, 17.0)), core: core.then_some(("Part for Sand core", 50.8, 0.2)), lift: core.then_some(64.9), vents: &[[1.0, 2.0, 3.0]], sprue_at: o.pour.sprue.then_some([1.0, -40.0]) }).join("\n")
    }

    #[test]
    fn the_job_sheet_has_the_steps_in_order_and_no_temperature() {
        for form in ["loose", "board"] {
            for (two, cope) in [(true, true), (false, true), (false, false)] {
                for core in [false, true] {
                    let s = sheet(json!({ "form": form }), two, cope, core);
                    let mut from = 0;
                    for word in ["Ram the drag", "Turn it over", "am the cope", "Push vents", "ift the cope", "raw the pattern", "Close once as a trial", "Blow out", "Look down the sprue", "Close: put the cope"] {
                        from += s[from..].find(word).unwrap_or_else(|| panic!("{word} is missing or out of order: {s}"));
                    }
                    assert_eq!((s.contains("Set the core"), s.contains("lifts it by about 65 g")), (core, core));
                    assert!(s.contains("between two faces: near (1, 2, 3)"));
                    // What to set in Sand frames is more than what was asked for here.
                    assert!(s.contains("Set Sand round, above and below to 50.8, 50.8 and 58.9 mm"));
                    assert!(s.contains("Nobody has cast") && s.contains("20 kg") && s.contains("gives no pouring temperature"));
                    assert!(!s.contains("°C") && !s.contains("°F"));
                }
            }
        }
    }

    /// The pouring patterns and the pins change what the steps say, and leave their order.
    #[test]
    fn the_job_sheet_names_the_pouring_patterns() {
        let s = sheet(json!({"form": "board", "metal": "aluminum", "sprue": true, "runner": true, "feeder": true, "align": "pins"}), true, true, false);
        for word in ["its peg in the small hole", "Stand the feeder pattern", "draw the sprue pattern and the feeder pattern straight up", "Look at the runner and the gates", "Choose Two pins, 12 mm thick", "the side with the D up", "its two pins go through the board"] {
            assert!(s.contains(word), "{word}: {s}");
        }
        assert!(!s.contains("round stick") && !s.contains("lock tongues") && !s.contains("Cut the runner"));
        let s = sheet(json!({"metal": "aluminum", "sprue": true}), true, true, false);
        assert!(s.contains("thin end down, at X 1 and Y -40 mm") && s.contains("Cut the runner and the gate"));
    }

    /// Two ribs 6 mm apart and 20 high: sand higher than it is thick, told once. 30 mm apart it is not.
    #[test]
    fn thin_sand_between_two_faces_is_told_once() {
        let ribs = |gap: f64| {
            let (a, b) = ([[0.0; 3], [10.0, 60.0, 20.0]], [[10.0 + gap, 0.0, 0.0], [20.0 + gap, 60.0, 20.0]]);
            let mut f = box_faces(a[0], a[1], 1.0);
            f.extend(box_faces(b[0], b[1], 1.0));
            thin_sand(&walls(&Mesh::merged(&[cuboid(a[0], a[1]), cuboid(b[0], b[1])]), &f, 0.0, &O))
        };
        let near = ribs(6.0);
        assert!(near.len() == 1 && (near[0][0] - 13.0).abs() < 0.1, "{near:?}");
        assert!(ribs(30.0).is_empty());
    }

    /// The board is laid out from the frames' own numbers: outside as far as their locks, with a notch the
    /// play wider than each tongue. Turned end for end, a tongue does not go through.
    #[test]
    fn the_board_fits_the_frames_one_way_only() {
        let o = Options::read(&json!({"form": "board"})).unwrap();
        let play = o.frames.sizes.play;
        let fit = flask::layout(o.frames.sizes, [0.0; 3], [7.0 * 25.4, 7.0 * 25.4, 25.4], 12.7).map_err(|e| e.1).unwrap().fit(0.0);
        // The plaque of the frames' own tests: 11 in inside, boards and lock blocks of 3/4 in.
        assert!((fit.outer[0] - 25.4 * (5.5 + 1.5)).abs() < 1e-9 && (fit.outer[1] - 25.4 * (5.5 + 0.75)).abs() < 1e-9);
        let [wide, narrow] = fit.tongues;
        let width = |t: ([f64; 2], [f64; 2])| t.1[1] - t.0[1];
        assert!((width(wide) - 50.8).abs() < 1e-9 && (width(narrow) - 25.4).abs() < 1e-9);
        assert!(width(wide) > width(narrow) + 2.0 * play);
    }

    fn foot_round(name: &str, point: V3) -> Face {
        Face { name: name.into(), point, shape: Shape::Cylinder { at: point, axis: [0.0, 1.0, 0.0], r: 3.0 } }
    }

    /// A rib's four foot rounds meet at its corners, and a boss's stands alone: SolidCraft takes them off one
    /// group at a time.
    #[test]
    fn rounds_come_off_in_groups_that_hang_together() {
        let rounds: Vec<Face> = (0..5).map(|k| foot_round(&format!("F3:blend(F1:+z|F2:{k})"), [k as f64, 0.0, 0.0])).collect();
        let mut faces = vec![plane("F1:+z", [0.0, 0.0, 1.0], [0.0; 3])];
        faces.extend(rounds.iter().cloned());
        let edge = |a: usize, b: usize| Edge { between: [a, b], mid: [0.0; 3], long: 1.0 };
        let edges = [edge(0, 1), edge(0, 5), edge(3, 4), edge(1, 2), edge(2, 3)];
        assert_eq!(round_groups(&rounds, &faces, &edges), [vec![0, 1, 2, 3], vec![4]]);
        // The names of an edge are those of its two faces.
        let reply = json!({"edges": [
            {"name": "F1:+z|F3:blend(F1:+z|F2:0)", "mid": [1, 2, 3], "length": 4}, {"name": "F1:+z|F9:gone", "mid": [0, 0, 0], "length": 1}
        ]});
        let read = edges_in(&reply, &faces);
        assert_eq!((read.len(), read[0].between, read[0].mid, read[0].long), (1, [0, 1], [1.0, 2.0, 3.0], 4.0));
    }

    #[test]
    fn a_round_that_is_not_back_is_found_under_both_its_names() {
        let old = foot_round("F3:blend(F1:+z|F1:-x)", [1.0; 3]);
        let new = with_parent(&old, "F1:+z", "F7:end").unwrap();
        assert_eq!(parents(&new.name), Some(["F7:end".into(), "F1:-x".into()]));
        assert!(with_parent(&old, "F1:-y", "F7:end").is_none());
        let body = |edge: &str| json!({"edges": [{"name": edge, "mid": [0, 0, 0]}]});
        assert!(lost_rounds(&body("F7:end@F8|F1:-x"), &[old.clone(), new.clone()]).is_empty());
        assert_eq!(lost_rounds(&body("F1:-y|F1:-x"), &[old, new]).first(), Some(&[1.0; 3]));
        assert_eq!(reduced_to("the radius is reduced to 2.5 mm, the largest that fits"), Some(2.5));
        assert_eq!(reduced_to("something else"), None);
    }

    /// A block of 60 x 40 x 20 with its upright corners as given, and the way metal goes on its top.
    fn on_top(corner: impl Fn(&str) -> Face, extra: f64, lean: f64) -> (Add, Option<Doubt>) {
        let (a, b) = ([0.0; 3], [60.0, 40.0, 20.0]);
        let (c, s) = (f64::cos(lean), f64::sin(lean));
        let faces = [
            plane("top", [0.0, 0.0, 1.0], [30.0, 20.0, 20.0]),
            plane("front", [0.0, -c, s], [30.0, 0.0, 20.0]),
            plane("right", [c, 0.0, s], [60.0, 20.0, 20.0]),
            corner("corner"),
        ];
        let edge = |i: usize, j: usize, mid: V3, long: f64| Edge { between: [i, j], mid, long };
        // At 45 degrees round the corner, and where it runs into the front.
        let at = [55.0 + 5.0 * 0.5f64.sqrt(), 5.0 - 5.0 * 0.5f64.sqrt(), 20.0];
        let edges = [edge(0, 1, [27.5, 0.0, 20.0], 55.0), edge(0, 2, [60.0, 22.5, 20.0], 35.0), edge(0, 3, at, 7.85), edge(1, 3, [55.0, 0.0, 10.0], 20.0), edge(2, 3, [60.0, 5.0, 10.0], 20.0)];
        ways_to_add(&faces, &edges, &cuboid(a, b), &[0], extra)[0]
    }

    #[test]
    fn metal_is_drawn_straight_out_between_round_corners() {
        let upright = |name: &str| Face { name: name.into(), point: [58.5, 1.5, 10.0], shape: Shape::Cylinder { at: [55.0, 5.0, 0.0], axis: [0.0, 0.0, 1.0], r: 5.0 } };
        assert_eq!(on_top(upright, 3.2, 0.0), (Add::Straight, None));
        // Sharp corners just move.
        let sharp = |name: &str| plane(name, [0.5f64.sqrt(), -0.5f64.sqrt(), 0.0], [57.0, 3.0, 10.0]);
        assert_eq!(on_top(sharp, 3.2, 0.0), (Add::Moved, None));
        // Between slanted faces the shortest edge may close.
        assert!(on_top(sharp, 3.2, 0.3).1.is_none() && on_top(sharp, 6.4, 0.6).1.is_some());
        // Slanted, with round corners: tried, and explained when it fails.
        assert!(matches!(on_top(upright, 3.2, 0.01), (Add::Moved, Some(_))));
    }

    #[test]
    fn metal_has_room_or_the_message_says_how_much() {
        // A slot 10 mm wide in a block: walls at x = 20 and 30.
        let mesh = Mesh::merged(&[cuboid([0.0; 3], [20.0, 40.0, 20.0]), cuboid([30.0, 0.0, 0.0], [50.0, 40.0, 20.0])]);
        let faces = [plane("a", [1.0, 0.0, 0.0], [20.0, 20.0, 10.0]), plane("b", [-1.0, 0.0, 0.0], [30.0, 20.0, 10.0]), plane("out", [-1.0, 0.0, 0.0], [0.0, 20.0, 10.0])];
        let patch = |p: V3| picked_face(&mesh, &faces, p).unwrap();
        let (a, b, out) = (patch([20.0, 5.0, 5.0]), patch([30.0, 5.0, 5.0]), patch([0.0, 5.0, 5.0]));
        assert_eq!([a.0, b.0, out.0], [0, 1, 2]);
        assert!((room_in_front(&mesh, &[a.1.clone()]).unwrap().0 - 10.0).abs() < 1e-3);
        assert!((room_in_front(&mesh, &[a.1, b.1]).unwrap().0 - 5.0).abs() < 1e-3);
        assert!(room_in_front(&mesh, &[out.1]).is_none());
    }

    #[test]
    fn a_low_step_ends_in_a_flat_top_that_is_not_picked() {
        // A plate 10 high with a block 2 higher on it: its top, the block's side and top, and the plate's side.
        let mesh = Mesh::merged(&[cuboid([0.0; 3], [50.0, 50.0, 10.0]), cuboid([20.0, 20.0, 10.0], [30.0, 30.0, 12.0])]);
        let mut faces = vec![
            plane("top", [0.0, 0.0, 1.0], [5.0, 5.0, 10.0]),
            plane("step", [-1.0, 0.0, 0.0], [20.0, 25.0, 11.0]),
            plane("block", [0.0, 0.0, 1.0], [25.0, 25.0, 12.0]),
            plane("side", [-1.0, 0.0, 0.0], [0.0, 25.0, 5.0]),
        ];
        let edge = |between, mid| Edge { between, mid, long: 10.0 };
        let edges = [edge([0, 1], [20.0, 25.0, 10.0]), edge([2, 1], [20.0, 25.0, 12.0]), edge([3, 0], [0.0, 25.0, 10.0])];
        let low = low_steps(&faces, &edges, &mesh, &[0], &[0], 3.2).unwrap();
        assert_eq!((low.high, low.at, low.tops), (2.0, [20.0, 25.0, 10.0], vec![[25.0, 25.0, 12.0]]));
        // Its top is picked too; the metal is lower than it; it is a chamfer that something higher stands on.
        assert!(low_steps(&faces, &edges, &mesh, &[0, 2], &[0, 2], 3.2).is_none());
        assert!(low_steps(&faces, &edges, &mesh, &[0], &[0], 1.5).is_none());
        faces[2] = plane("boss", [-1.0, 0.0, 0.0], [21.0, 25.0, 20.0]);
        assert!(low_steps(&faces, &edges, &mesh, &[0], &[0], 3.2).is_none());
        // The step's top edge is chamfered: its flat top is found over the chamfer.
        let mesh = Mesh::merged(&[cuboid([0.0; 3], [50.0, 50.0, 10.0]), cuboid([20.0, 20.0, 10.0], [30.0, 30.0, 11.5]), cuboid([20.5, 20.5, 11.5], [29.5, 29.5, 12.0])]);
        faces[2] = plane("block", [0.0, 0.0, 1.0], [25.0, 25.0, 12.0]);
        faces.push(plane("ledge", [-1.0, 0.0, 0.0], [20.5, 25.0, 11.75]));
        let over = [edge([0, 1], [20.0, 25.0, 10.0]), edge([1, 4], [20.0, 25.0, 11.5]), edge([4, 2], [20.5, 25.0, 12.0])];
        assert_eq!(low_steps(&faces, &over, &mesh, &[0], &[0], 3.2).unwrap().high, 2.0);
        // The plate's side goes down from the picked face, also where it is as high as a step somewhere else.
        let mesh = Mesh::merged(&[cuboid([0.0; 3], [50.0, 50.0, 10.0]), cuboid([0.0, 40.0, 10.0], [10.0, 50.0, 12.0])]);
        faces[2] = plane("block", [0.0, 0.0, 1.0], [5.0, 45.0, 12.0]);
        let down = [edge([3, 0], [0.0, 20.0, 10.0]), edge([3, 2], [0.0, 45.0, 12.0])];
        assert!(low_steps(&faces, &down, &mesh, &[0], &[0], 3.2).is_none());
        // What there is to type is a little less than the step, on the part and not on the larger pattern.
        assert_eq!([at_most(2.0, 3.2, 3.2), at_most(2.02, 3.232, 3.2), at_most(0.1, 3.2, 3.2)], [Some(1.9), Some(1.9), None]);
        let moved = [plane("top", [0.0, 0.0, 1.0], [7.0, 7.0, 11.5])];
        assert!(there_now(&moved, &faces[0], 1.5) && !there_now(&moved, &faces[0], 3.2));
    }

    #[test]
    fn a_pattern_machined_at_its_split_goes_back_to_it() {
        let part = Bounds { min: [0.0; 3], max: [60.0, 60.0, 40.0] };
        assert_eq!(end_moved(part, [-3.2, 40.4], 0.0), Some(3.2));
        assert_eq!(end_moved(part, [0.0, 43.5], 40.0), Some(-3.5));
        // Metal on the other end only, and a split between the ends.
        assert_eq!([end_moved(part, [0.0, 43.5], 0.0), end_moved(part, [-3.2, 43.5], 20.0)], [None; 2]);
    }

    /// 5/16 in was written as 7.938, above the part's top, and Sand frames refused it.
    #[test]
    fn a_height_to_type_is_not_above_the_true_one() {
        assert_eq!([to_type(7.9375), to_type(0.396875), to_type(82.55), to_type(0.0)], [7.9375, 0.396875, 82.55, 0.0]);
        assert_eq!([to_type(200.0 / 3.0), to_type(82.549999999999)], [66.666666, 82.55]);
    }

    /// 270 mm, 10 % larger, with the least sand the dialog takes.
    #[test]
    fn too_tall_says_what_the_height_is_made_of() {
        let post = |part: f64| TooTall { name: "cope", part, asked: 10.0, set: 10.0 + part / 10.0 };
        let says = post(270.0).say(true, false);
        for part in ["307 mm", "270 mm of the part", "the 10 mm of sand you asked for", "27 mm that the pattern is larger than the part for the shrinkage", "Less sand alone is not enough"] {
            assert!(says.contains(part), "{part}: {says}");
        }
        // Where less sand is enough, it says how much.
        let says = TooTall { name: "drag", part: 200.0, asked: 100.0, set: 104.0 }.say(true, true);
        assert!(says.contains("Ask for at most 81.7 mm of sand") && says.contains("for the shrinkage and the extra metal"), "{says}");
    }
}
