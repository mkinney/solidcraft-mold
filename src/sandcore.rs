//! A sand core for one straight round through hole, and the box to make it in.
//!
//! 1. find the hole whose wall was picked, and check it is straight, open and square at both ends
//!    and that nothing of the part stands where the core's prints go;
//! 2. make the core lying along X beside the part: the hole's cylinder (tapered if asked) with a
//!    print at each end, a flat on one print, and the vent channel, then move it into the hole;
//! 3. the seat: the core grown by the clearance, to cut out of the mold halves, moved the same way;
//! 4. the core box, beside the part: a block with the core's shape cut out, open at the flat's end
//!    to pack the sand, split through the core's axis, with the casting mold's keys and bolt holes;
//! 5. check on the bodies themselves that the core takes none of the part, and whether the hole's
//!    wall is whole;
//! 6. compare each body's volume with the one worked out from the numbers;
//! 7. from the core's volume, what to weigh and the job sheet ([`crate::binder`]).
//!
//! The core's own frame: `u` runs along it from its closed end in the box (0) to the open end,
//! `w` is up as the box opens. The flat faces -w, so neither the box nor a mold parted through the
//! axis square to `w` locks on it.

use crate::binder::{self, Hardening};
use crate::casting::{self, flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh::{Mesh, cross, dot, sub};
use crate::plan::{self, Bounds, Frame, MIN_MATERIAL, Side};
use serde_json::{Value, json};
use std::f64::consts::{PI, TAU};

const INCH: f64 = 25.4;
/// How far the flat is from the core's axis, as a share of the radius. Our own choice.
const FLAT: f64 = 0.7;
/// The share of the print next to the part that stays round, so the flat never meets the metal.
const COLLAR: f64 = 0.25;
/// How far cutters run past what they cut, so no two faces lie on each other.
const OVER: f64 = 1.0;
/// A taper that takes less than this off the radius (mm) is left out. SolidCraft 0.68.0 fails on a step
/// of 0.00001 mm and takes 0.00003 mm; this is well clear of both, and nothing in sand.
const LEAST_STEP: f64 = 0.001;
/// The least overlap of core and part that counts (mm³): less is rounding along the hole's wall.
const TOUCH_MM3: f64 = 0.01;
/// The least share of the hole's wall missing that counts as an opening: less is rounding.
const GAP: f64 = 1e-5;
/// Points round the hole on each ring that is checked for material.
const RING: usize = 24;
/// How far outside the hole's wall it is checked for material (mm).
const BEHIND: f64 = 0.05;
/// How close to the hole's ends its wall is checked for openings (mm). The part's own end faces lie at
/// the ends, and the hole's length is read to a millionth: this is well clear of that.
const NEAR_END: f64 = 0.001;
/// How far a print's seat stays off what is in front of the hole (mm), so that whether one that just
/// touches it is taken does not hang on rounding.
const HAIR: f64 = 1e-4;
/// How far past the hole's ends the way is checked for the prints (mm): the end faces lie at the ends.
const PAST_END: f64 = 0.02;
/// The least the dialog takes for these (mm, as in plugin.json): no message names a smaller one.
const LEAST_CLEARANCE: f64 = 0.05;
const LEAST_VENT: f64 = 0.5;
const LEAST_KEY: f64 = 1.0;
const LEAST_BOLT: f64 = 1.0;
/// Metals as they lie round the core, liquid, at their melting points (g/cm³): Wikipedia's data for the pure
/// metals, https://en.wikipedia.org/wiki/Template:Infobox_aluminium and the same for iron and copper. An
/// alloy differs a little; bronze and brass are mostly copper, steel and cast iron mostly iron.
pub const LIQUID: [(&str, &str, f64); 3] = [("aluminum", "aluminum", 2.375), ("iron_or_steel", "iron or steel", 6.98), ("brass_or_bronze", "brass or bronze", 8.02)];
const CORE_COLOUR: &str = "#d9b36c";
const SEAT_COLOUR: &str = "#c0504d";
const TOP_COLOUR: &str = "#5b8def";
const BOTTOM_COLOUR: &str = "#e8a33d";

type V3 = [f64; 3];

#[derive(Clone, Debug)]
pub struct Options {
    pub part: Option<String>,
    /// The body and point picked on the hole's wall.
    pub face: Option<(String, V3)>,
    pub taper: f64,
    /// `None`: from the hole's diameter ([`default_print`]).
    pub print: Option<f64>,
    pub clearance: f64,
    pub vent: Option<f64>,
    pub wall: f64,
    pub keys: Option<(f64, f64)>,
    pub bolts: Option<f64>,
    pub hardening: Hardening,
    /// Packed sand, g/cm³.
    pub sand_density: f64,
    pub hide_part: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let bodies = host::picked_bodies(p, "body")?;
        if bodies.len() > 1 {
            return Err(invalid("body", "pick one part"));
        }
        let within = |k: &str, d: f64, lo: f64, hi: f64, unit: &str| {
            let x = num(p, k, d);
            if (lo..=hi).contains(&x) { Ok(x) } else { Err(invalid(k, format!("must be between {lo} and {hi} {unit}"))) }
        };
        let print = num(p, "print_length", 0.0);
        if !print.is_finite() || print < 0.0 {
            return Err(invalid("print_length", "must be 0 (worked out from the hole's diameter) or more"));
        }
        Ok(Options {
            part: bodies.into_iter().next(),
            face: picked_wall(p)?,
            taper: within("taper", 0.0, 0.0, 10.0, "degrees")?,
            print: (print > 0.0).then_some(print),
            clearance: within("print_clearance", 0.2, LEAST_CLEARANCE, 5.0, "mm")?,
            vent: if flag(p, "vent", false) { Some(positive(p, "vent_diameter", 3.0)?) } else { None },
            wall: positive(p, "wall", 12.0)?,
            keys: casting::keys(p, true, 6.0, 0.2)?,
            bolts: if flag(p, "bolts", true) { Some(positive(p, "bolt_diameter", 3.4)?) } else { None },
            hardening: Hardening::read(p.get("hardening").and_then(Value::as_str).unwrap_or("co2")).ok_or_else(|| invalid("hardening", "must be co2 or air"))?,
            sand_density: within("sand_density", binder::SAND_DENSITY, 0.5, 5.0, "g/cm³")?,
            hide_part: flag(p, "hide_part", true),
        })
    }
}

/// The body and point of the face picked in `hole_face`.
fn picked_wall(p: &Value) -> Result<Option<(String, V3)>, PluginError> {
    let Some(item) = p.get("hole_face").and_then(|f| f.get(0)) else { return Ok(None) };
    match (item["body"].as_str(), host::triple(&item["point"])) {
        (Some(body), Some(point)) => Ok(Some((body.to_string(), point))),
        _ => Err(invalid("hole_face", "pick the round wall inside the hole")),
    }
}

/// The least core print length for a core this thick (mm): US Navy, Foundry Manual, NAVSHIPS
/// 250-0334 (1958), table 3. 2 in up to 1 1/2 in, the diameter from 2 to 5 in, 6 in above 5 in.
/// The table leaves out 1 1/2 to 2 in: 2 in there.
pub fn default_print(diameter: f64) -> f64 {
    // A measured 5 in can be a hair over.
    let inches = diameter / INCH - 1e-6;
    if inches <= 2.0 {
        2.0 * INCH
    } else if inches <= 5.0 {
        diameter
    } else {
        6.0 * INCH
    }
}

/// A straight round through hole: `start` is the middle of one end, `axis` points to the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hole {
    pub start: V3,
    pub axis: V3,
    pub diameter: f64,
    pub depth: f64,
}

/// How hard a metal lifts a core, in grams: the metal it pushes aside, less the sand that is in its place
/// (volumes in mm³, densities in g/cm³). Less than 0 when the core is the heavier and sinks.
fn lift(pushed_aside: f64, sand: f64, metal: f64, density: f64) -> f64 {
    (pushed_aside * metal - sand * density) / 1000.0
}

/// [`lift`] for each metal of [`LIQUID`]: its key, its name and whole grams.
fn lifts(pushed_aside: f64, sand: f64, density: f64) -> [(&'static str, &'static str, f64); 3] {
    LIQUID.map(|(key, name, metal)| (key, name, lift(pushed_aside, sand, metal, density).round() + 0.0))
}

/// The lifts as a sentence has them: a sinking core pushes down.
fn lifts_said(all: &[(&str, &str, f64)]) -> String {
    all.iter().map(|(_, name, g)| if *g < 0.0 { format!("{} g down in {name} (it sinks)", -g) } else { format!("{g} g in {name}") }).collect::<Vec<_>>().join(", ")
}

/// The hole whose wall the point is on, from `inspect.holes`' reply.
fn find_hole(reply: &Value, part: &str, point: V3) -> Result<Hole, String> {
    if let Some(reason) = reply["unchecked"].as_array().and_then(|u| u.first()).and_then(|u| u["reason"].as_str()) {
        return Err(format!("the holes of `{part}` can't be read ({reason}): use a solid body, not a mesh"));
    }
    // The axis comes rounded, and a move takes only a turn that is exact: make it a unit again.
    let read = |h: &Value| Some((host::triple(&h["center"])?, unit(host::triple(&h["axis"])?), h["diameter"].as_f64()?, h["depth"].as_f64()?));
    let mut best: Option<(f64, &Value, Hole)> = None;
    for h in reply["holes"].as_array().into_iter().flatten() {
        let Some((start, axis, diameter, depth)) = read(h) else { continue };
        let (t, off) = along(sub(point, start), axis);
        let miss = (off - diameter / 2.0).abs();
        if t < -0.01 || t > depth + 0.01 || miss > (0.01 * diameter).max(0.05) {
            continue;
        }
        if best.as_ref().is_none_or(|b| miss < b.0) {
            best = Some((miss, h, Hole { start, axis, diameter, depth }));
        }
    }
    let Some((_, h, hole)) = best else {
        return Err(format!("that face is not the wall of a round hole in `{part}`: pick the round wall inside the hole"));
    };
    if h["through"] != true {
        let v = disc(hole.diameter / 2.0) * hole.depth;
        return Err(format!(
            "the hole is blind (closed at one end), so the core would have a print at one end only and nothing to hold the other, while the metal lifts it by about {}: this tool makes cores for through holes",
            lifts_said(&lifts(v, v, binder::SAND_DENSITY))
        ));
    }
    for (key, what) in [("counterbore", "counterbore"), ("countersink", "countersink or chamfer")] {
        if h[key].is_object() {
            return Err(format!("the hole has a {what}, and this tool makes a straight core: leave the {what} out of the casting's part and machine it after"));
        }
    }
    Ok(hole.pointed())
}

impl Hole {
    /// The same hole with its axis along the positive side of the world axis it is nearest to, so
    /// the core comes out the same whichever end SolidCraft calls the hole's entry.
    fn pointed(self) -> Hole {
        let lead = (0..3).fold(0, |m, i| if self.axis[i].abs() > self.axis[m].abs() + 1e-9 { i } else { m });
        if self.axis[lead] >= 0.0 {
            return self;
        }
        Hole { start: self.at(self.depth), axis: self.axis.map(|x| 0.0 - x), ..self }
    }
    /// The hole on the axis measured from its wall: `inspect.holes` rounds to six places, which on a
    /// slanted hole puts the core a hair into the part.
    ///
    /// `faces` are the ones SolidCraft found at the point picked and at [`Hole::inside`] it. It looks for
    /// them on facets, so on a thin wall it can give the part's outside: only one with the hole's own
    /// diameter counts.
    fn exact(self, faces: &[Value]) -> Hole {
        let own = |f: &&Value| f["round"] == "cylinder" && f["diameter"].as_f64().is_some_and(|d| (d - self.diameter).abs() < 1e-4);
        let Some(wall) = faces.iter().find(own) else { return self };
        let (Some(axis), Some(centre), Some(diameter)) = (host::triple(&wall["axis"]), host::triple(&wall["center"]), wall["diameter"].as_f64()) else {
            return self;
        };
        let axis = unit(axis);
        let axis = if dot(axis, self.axis) < 0.0 { axis.map(|x| 0.0 - x) } else { axis };
        let t = dot(sub(self.start, centre), axis);
        Hole { start: [0, 1, 2].map(|i| centre[i] + t * axis[i]), axis, diameter, ..self }
    }
    /// The point a hundredth of the radius inside the hole's wall, beside `point`: far enough for its
    /// nearest facet to be the wall's, and near enough for SolidCraft to find a face there.
    fn inside(&self, point: V3) -> V3 {
        let (t, off) = along(sub(point, self.start), self.axis);
        let (middle, share) = (self.at(t), 0.99 * self.diameter / 2.0 / off.max(1e-9));
        [0, 1, 2].map(|i| middle[i] + share * (point[i] - middle[i]))
    }
    /// Whether the point is on the hole's wall, clear of its ends: not just near it, on another face.
    fn on_wall(&self, point: V3) -> bool {
        let (t, off) = along(sub(point, self.start), self.axis);
        (off - self.diameter / 2.0).abs() < 0.001 && t > 0.001 && t < self.depth - 0.001
    }
    fn at(&self, t: f64) -> V3 {
        [0, 1, 2].map(|i| self.start[i] + t * self.axis[i])
    }
    /// The core's frame in the hole, as world directions: u along the axis, w as near to up as it
    /// goes (+X for an upright hole).
    fn directions(&self) -> [V3; 3] {
        let a = self.axis;
        let up = if a[2].abs() > 1.0 - 1e-9 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let w = unit(sub(up, a.map(|x| x * dot(up, a))));
        [a, cross(w, a), w]
    }
    /// Points on a ring just outside the wall, `t` along the hole.
    fn ring(&self, t: f64, off: f64) -> Vec<V3> {
        let [_, v, w] = self.directions();
        let (c, r) = (self.at(t), self.diameter / 2.0 + off);
        (0..RING)
            .map(|k| {
                let (s, q) = (TAU * k as f64 / RING as f64).sin_cos();
                [0, 1, 2].map(|i| c[i] + r * (q * v[i] + s * w[i]))
            })
            .collect()
    }
    /// Whether the hole's wall is open anywhere from `from` to `to` along it: some surface of the part
    /// goes from the wall out through the cylinder just behind it. The wall's own triangles stay
    /// inside that cylinder, so however small the opening is against the hole, it shows.
    ///
    /// Only a triangle's corners are on the part's surface: between them, one on a round outside can
    /// sag through a thin wall. An opening starts at the wall, so one of the triangles that cross has a
    /// corner no further out than the cylinder; the outside's have none.
    fn opens(&self, mesh: &Mesh, from: f64, to: f64) -> bool {
        let radius = self.diameter / 2.0 + BEHIND;
        mesh.triangles.iter().any(|t| {
            let t = t.map(|i| sub(mesh.points[i], self.start));
            if t.iter().all(|&p| along(p, self.axis).1 > radius) {
                return false;
            }
            let seen = seen_along(t, self.axis, from, to, None);
            seen.iter().any(|&p| dot(p, p) > radius * radius) && comes_within(&seen, self.axis, radius)
        })
    }
    /// Whether the wall is open next to either end, however shallow the opening is along the hole.
    fn opens_at_an_end(&self, mesh: &Mesh) -> bool {
        let inset = end_inset(self);
        self.opens(mesh, NEAR_END, inset) || self.opens(mesh, self.depth - inset, self.depth - NEAR_END)
    }
    /// The longest core print (mm, in whole tenths) whose seat is clear of the part, when one of `print`
    /// is not: `None` when it is. `far` looks past the hole's far end, else before its start. `flat` is
    /// how far the seat's flat is from the axis: past the print's round collar nothing beyond it counts.
    fn longest_print(&self, mesh: &Mesh, far: bool, print: f64, clearance: f64, flat: Option<f64>) -> Option<f64> {
        let (origin, axis) = if far { (self.at(self.depth), self.axis) } else { (self.start, self.axis.map(|x| -x)) };
        let [_, _, w] = self.directions();
        let radius = self.diameter / 2.0 + clearance;
        let hits = |print: f64| {
            let end = print + clearance + HAIR;
            // The flat starts a share of the print along, so a shorter print has it sooner.
            let round = flat.map_or(end, |_| COLLAR * print + clearance);
            mesh.triangles.iter().any(|t| {
                let t = t.map(|i| sub(mesh.points[i], origin));
                meets(t, axis, PAST_END, round, radius, None) || flat.is_some_and(|depth| meets(t, axis, round, end, radius, Some((w, depth))))
            })
        };
        if !hits(print) {
            return None;
        }
        // The same question as for `print` itself, so the length found is one that is then taken, and
        // a tenth more is not.
        let (mut fits, mut too_long) = (0u64, (print * 10.0).ceil() as u64);
        while too_long - fits > 1 {
            let mid = fits + (too_long - fits) / 2;
            if hits(mid as f64 / 10.0) { too_long = mid } else { fits = mid }
        }
        Some(fits as f64 / 10.0)
    }
}

/// Whether a triangle comes within `radius` of the axis line through the origin, somewhere from
/// `from` to `to` along it. With a `flat`, only what is above it counts: which way is up, and how far
/// under the axis it is.
fn meets(tri: [V3; 3], axis: V3, from: f64, to: f64, radius: f64, flat: Option<(V3, f64)>) -> bool {
    comes_within(&seen_along(tri, axis, from, to, flat), axis, radius)
}

/// The part of a triangle between the two planes across the axis, and above the flat, as it looks
/// along the axis: empty when none of it is there.
fn seen_along(tri: [V3; 3], axis: V3, from: f64, to: f64, flat: Option<(V3, f64)>) -> Vec<V3> {
    let mut poly = tri.to_vec();
    let planes = [(axis, from), (axis.map(|x| -x), -to)].into_iter().chain(flat.map(|(up, depth)| (up, -depth)));
    for (way, limit) in planes {
        let inside = |p: V3| dot(p, way) - limit;
        let mut out = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let (da, db) = (inside(a), inside(b));
            if da >= 0.0 {
                out.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let f = da / (da - db);
                out.push([0, 1, 2].map(|k| a[k] + f * (b[k] - a[k])));
            }
        }
        poly = out;
    }
    poly.iter().map(|&p| sub(p, axis.map(|x| x * dot(p, axis)))).collect()
}

/// Whether a flat shape seen along the axis comes within `radius` of it: the axis goes through it,
/// or an edge comes close enough.
fn comes_within(flat: &[V3], axis: V3, radius: f64) -> bool {
    let (mut left, mut right) = (false, false);
    for i in 0..flat.len() {
        let (a, b) = (flat[i], flat[(i + 1) % flat.len()]);
        let ab = sub(b, a);
        let len2 = dot(ab, ab);
        let f = if len2 > 0.0 { (-dot(a, ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
        let near = [0, 1, 2].map(|k| a[k] + f * ab[k]);
        if dot(near, near) < radius * radius {
            return true;
        }
        let side = dot(cross(a, b), axis);
        left |= side > 0.0;
        right |= side < 0.0;
    }
    left != right
}

/// A limit as a message names it, on the side that works: to a hundredth, rounded down. One that is a
/// whole hundredth but for the last digits of the sum (2 x (5.6 - 1.5) = 8.199999999999999) stays that.
fn down(x: f64) -> f64 {
    (x * 100.0 + 1e-8).floor() / 100.0
}

/// The shortest print (mm, to a tenth) that every check on the core's length takes: its flat stops the
/// core going in the wrong way, and the box is long enough for its keys and bolt holes.
fn least_print(diameter: f64, hole: f64, o: &Options) -> f64 {
    let mut length = o.bolts.map_or(0.0, |b| b + MIN_MATERIAL);
    if let Some((d, clearance)) = o.keys {
        // A quarter of the length is between a side key and the bolt holes beside it, and has to be
        // more than the key clearance; three quarters are, along, between a side key and the end's.
        length = length.max(4.0 * (clearance + 1e-6));
        if let Some(b) = o.bolts {
            length = length.max(4.0 * (d / 2.0 + clearance + b / 2.0 + MIN_MATERIAL));
        }
        // The end's key is the square one: from its socket's side or corner to the round socket.
        let socket = d / 2.0 + clearance;
        let (apart, across) = (socket + MIN_MATERIAL, ((diameter + o.wall) / 2.0 - socket).max(0.0));
        if o.vent.is_none() && apart > across {
            length = length.max((socket + (apart * apart - across * across).sqrt()) / 0.75);
        }
    }
    let least = flat_print(o.clearance).max((length - hole) / 2.0);
    // A whole tenth is enough, but for the last digits of the sum.
    (least * 10.0 - 1e-9).ceil() / 10.0
}

/// The print length whose flat is just too short to stop the core going in the wrong way.
fn flat_print(clearance: f64) -> f64 {
    2.0 * clearance / (1.0 - COLLAR) + 1e-6
}

/// The loosest print clearance a print this long takes (mm), to a hundredth.
fn clearance_for(print: f64) -> f64 {
    down((print - 1e-5) * (1.0 - COLLAR) / 2.0)
}

/// The core and its box, as numbers (mm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// The hole's radius: the core's at its wide end, and both prints'.
    pub r: f64,
    /// The core's radius at its narrow end.
    pub narrow: f64,
    /// The hole's length: the core between its prints.
    pub hole: f64,
    pub print: f64,
    pub clearance: f64,
    pub vent: Option<f64>,
    pub wall: f64,
}

impl Plan {
    pub fn new(diameter: f64, depth: f64, o: &Options) -> Result<Plan, PluginError> {
        let r = diameter / 2.0;
        let round = plan::round;
        let step = depth * o.taper.to_radians().tan();
        let narrow = if step < LEAST_STEP { r } else { r - step };
        if narrow < r / 2.0 {
            let most = down((r / 2.0 / depth).atan().to_degrees());
            let fix = if most > 0.0 { format!("use at most {most}°") } else { "it is too long and thin for one, so set the taper to 0".into() };
            return Err(invalid("taper", format!("a taper of {}° over {} mm leaves less than half the hole's diameter at the core's narrow end: {fix}", o.taper, round(depth))));
        }
        let p = Plan { r, narrow, hole: depth, print: o.print.unwrap_or_else(|| default_print(diameter)), clearance: o.clearance, vent: o.vent, wall: o.wall };
        // Turned round, the full print must not go into the seat with the flat. The seat's flat is
        // a clearance further out and further along than the core's, and the core can move a
        // clearance off the axis and along it: two clearances must be less than the flat is deep,
        // and less than it is long.
        // A hair less, so that rounding does not let a clearance through that leaves nothing.
        let loose = (r - p.flat()) / 2.0 - 1e-6;
        if loose <= LEAST_CLEARANCE {
            let least = (4.0 * (LEAST_CLEARANCE + 1e-6) / (1.0 - FLAT) * 100.0).ceil() / 100.0;
            return Err(invalid("hole_face", format!("a {} mm hole is too small for this tool: even with the smallest print clearance, {LEAST_CLEARANCE} mm, the flat would not stop so thin a core going in the wrong way. It makes cores for holes of {least} mm or more: leave this one out of the casting's part and drill it after", round(diameter))));
        }
        // What this print length takes too, unless it is too short for any clearance.
        let by_print = clearance_for(p.print);
        if o.clearance >= loose {
            let most = if by_print >= LEAST_CLEARANCE { down(loose).min(by_print) } else { down(loose) };
            return Err(invalid("print_clearance", format!("{} mm is too loose for a {} mm core: the flat would no longer stop it going in the wrong way. Use at most {most} mm", o.clearance, round(diameter))));
        }
        let longer = format!("make the core prints at least {} mm", least_print(diameter, depth, o));
        if p.print <= flat_print(o.clearance) {
            let or = if by_print >= LEAST_CLEARANCE { format!(", or the print clearance at most {by_print} mm") } else { String::new() };
            return Err(invalid("print_length", format!("a {} mm core print is too short for a {} mm print clearance: the flat would no longer stop the core going in the wrong way. To fix it, {longer}{or}", round(p.print), o.clearance)));
        }
        if let Some(d) = o.vent {
            let room = 2.0 * (narrow.min(p.flat()) - MIN_MATERIAL);
            if d > room + 1e-9 {
                let fix = if down(room) >= LEAST_VENT { format!("use at most {} mm", down(room)) } else { "the core is too thin for one: turn the vent channel off".to_string() };
                return Err(invalid("vent_diameter", format!("a {d} mm vent leaves less than {MIN_MATERIAL} mm of sand round it: {fix}")));
            }
        }
        p.check_wall(o.keys, o.bolts)?;
        p.check_spacing(o.keys, o.bolts, &longer)?;
        Ok(p)
    }
    pub fn length(&self) -> f64 {
        self.hole + 2.0 * self.print
    }
    /// The flat's distance from the axis.
    pub fn flat(&self) -> f64 {
        FLAT * self.r
    }
    /// Where the flat starts, along u.
    fn flat_from(&self) -> f64 {
        self.print + self.hole + COLLAR * self.print
    }
    /// What the wall goes round, for the casting mold's layout: it stops a wall short of the open
    /// end, so that the block grown from it ends level with the core.
    fn bounds(&self) -> Bounds {
        Bounds { min: [0.0, -self.r, -self.r], max: [self.length() - self.wall, self.r, self.r] }
    }
    fn block(&self) -> Bounds {
        plan::block(&self.bounds(), self.wall)
    }
    /// The keys, the square one first: the casting mold's three, none at the open end, with the two
    /// along the sides moved off the middle, towards the open end. Turned round, the closed end's key goes into the open
    /// cavity, so it is the side ones that stop the top half. A vent's rod comes out where the closed
    /// end's key would be, so then only those two.
    fn keys(&self) -> Vec<(f64, f64)> {
        let b = self.bounds();
        let mut all = plan::key_positions(&b, self.wall, Side::High);
        // The first is the closed end's.
        for side in &mut all[1..] {
            side.0 += self.length() / 4.0;
        }
        if self.vent.is_some() {
            all.remove(0);
        }
        all
    }
    /// The largest key (mm) that leaves [`MIN_MATERIAL`] between its socket and the box's sides, another
    /// socket, and a bolt hole: across the wall, along the box between two keys, and beside a bolt.
    fn largest_key(&self, clearance: f64, bolts: Option<f64>) -> [f64; 3] {
        let gap = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1);
        let at = self.keys();
        // The first key is square, the others round; those are level with each other, a side each.
        let square = at[1..].iter().map(|b| square_and_round((b.0 - at[0].0).abs(), (b.1 - at[0].1).abs())).fold(f64::INFINITY, f64::min);
        let round = at[1..].iter().enumerate().flat_map(|(i, &a)| at[i + 2..].iter().map(move |&b| (gap(a, b) - MIN_MATERIAL) / 2.0)).fold(f64::INFINITY, f64::min);
        // A square one is in line with the bolt holes nearest it, so its side counts there, not its corner.
        let holes = plan::bolt_positions(&self.bounds(), self.wall);
        let beside = at.iter().flat_map(|&k| holes.iter().map(move |&b| gap(k, b))).fold(f64::INFINITY, f64::min);
        [
            self.wall - 2.0 * (MIN_MATERIAL + clearance),
            2.0 * (square.min(round) - clearance),
            bolts.map_or(f64::INFINITY, |bolt| 2.0 * (beside - clearance - bolt / 2.0 - MIN_MATERIAL)),
        ]
    }
    /// "make the keys at most ... mm, or ", with a key that has room every way, if the dialog has one.
    fn smaller_keys(&self, clearance: f64, bolts: Option<f64>) -> String {
        let most = down(self.largest_key(clearance, bolts).into_iter().fold(f64::INFINITY, f64::min));
        if most >= LEAST_KEY { format!("make the keys at most {most} mm, or ") } else { String::new() }
    }
    /// Checks the wall is thick enough for the keys and bolt holes, as [`plan::check_wall`] does, and
    /// that the closed end's key has room between the two bolt holes there, which are half a wall past
    /// the core's sides. The wall it names is rounded up.
    fn check_wall(&self, keys: Option<(f64, f64)>, bolts: Option<f64>) -> Result<(), PluginError> {
        let sides = 2.0 * MIN_MATERIAL;
        // What it is for, the wall it needs, and the other ways out.
        let mut needs: Vec<(&str, f64, String)> = Vec::new();
        if let Some(d) = bolts {
            let most = down(self.wall - sides);
            let smaller = if most >= LEAST_BOLT { format!("make them at most {most} mm, or ") } else { String::new() };
            needs.push(("the bolt holes", d + sides, format!("{smaller}turn the bolt holes off")));
        }
        if let Some((d, clearance)) = keys {
            let need = d + 2.0 * clearance + sides;
            let smaller = self.smaller_keys(clearance, bolts);
            needs.push(("the alignment keys", need, format!("{smaller}turn the keys off")));
            // With a vent there is no key at that end.
            if let (Some(b), None) = (bolts, self.vent) {
                needs.push(("the end's alignment key between the bolt holes", need + b - 2.0 * self.r, format!("{smaller}turn the bolt holes off")));
            }
        }
        match needs.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
            Some((what, need, or)) if self.wall + 1e-9 < need => {
                let need = (need * 1000.0 - 1e-6).ceil() / 1000.0;
                Err(invalid("wall", format!("a {} mm wall is too thin for {what}: make the wall at least {need} mm, or {or}", plan::round(self.wall))))
            }
            _ => Ok(()),
        }
    }
    /// Checks the keys and bolt holes have room along the box. `longer` says how long the core prints
    /// must be for all of it.
    fn check_spacing(&self, keys: Option<(f64, f64)>, bolts: Option<f64>, longer: &str) -> Result<(), PluginError> {
        if bolts.is_some_and(|b| self.length() + 1e-9 < b + MIN_MATERIAL) {
            return Err(invalid("bolt_diameter", format!("the core is too short for a bolt hole at each corner of its box: {longer}, or turn the bolt holes off")));
        }
        let Some((d, clearance)) = keys else { return Ok(()) };
        let [_, by_keys, by_bolts] = self.largest_key(clearance, bolts);
        let smaller = self.smaller_keys(clearance, bolts);
        if d > by_keys + 1e-9 {
            return Err(invalid("key_diameter", format!("{d} mm keys are too close together on a box this short: {smaller}{longer}")));
        }
        // Turned round, the side keys are half the core's length off their sockets. The right way round
        // the halves can be a clearance out of line; the wrong way must always be out by more, so that
        // it shows.
        let loose = self.length() / 4.0 - 1e-6;
        if clearance >= loose {
            return Err(invalid("key_clearance", format!("{clearance} mm is too loose for a box this short: its halves would also go together the wrong way round. Use at most {} mm, or {longer}", down(loose))));
        }
        if d > by_bolts + 1e-9 {
            return Err(invalid("key_diameter", format!("the core is too short for the keys to sit beside the bolt holes: {smaller}{longer}, or turn the bolt holes off")));
        }
        Ok(())
    }

    /// The core's volume.
    pub fn core_volume(&self) -> f64 {
        self.solid_volume() - self.vent.map_or(0.0, |d| disc(d / 2.0) * self.length())
    }
    /// The core's volume with no vent: the box's cavity.
    fn solid_volume(&self) -> f64 {
        let (r, n) = (self.r, self.narrow);
        2.0 * disc(r) * self.print + PI * self.hole / 3.0 * (r * r + r * n + n * n) - segment(r, self.flat()) * (1.0 - COLLAR) * self.print
    }
    /// The core between its prints, which the metal goes round: what it pushes aside, and the sand in it. No
    /// metal gets into the vent.
    fn in_metal(&self) -> (f64, f64) {
        let (r, n) = (self.r, self.narrow);
        let whole = PI * self.hole / 3.0 * (r * r + r * n + n * n);
        (whole, whole - self.vent.map_or(0.0, |d| disc(d / 2.0) * self.hole))
    }
    /// How hard liquid metal of a density (g/cm³) lifts this core, in grams.
    pub fn lift(&self, metal: f64, density: f64) -> f64 {
        let (whole, sand) = self.in_metal();
        lift(whole, sand, metal, density)
    }
    /// How much of the part the seat takes when the hole's wall is whole: the clearance round it.
    fn wall_volume(&self) -> f64 {
        (disc(self.r + self.clearance) - disc(self.r)) * self.hole
    }
    pub fn seat_volume(&self) -> f64 {
        let (r, c) = (self.r + self.clearance, self.clearance);
        disc(r) * (self.length() + 2.0 * c) - segment(r, self.flat() + c) * (1.0 - COLLAR) * self.print
    }
    /// Both halves of the box.
    pub fn box_volume(&self, keys: Option<(f64, f64)>, bolts: Option<f64>) -> f64 {
        let b = self.block();
        // Half of each: the first is square, the others are balls.
        let half = |k: usize, d: f64| if k == 0 { d.powi(3) / 2.0 } else { PI * d.powi(3) / 12.0 };
        b.size(0) * b.size(1) * b.size(2)
            - self.solid_volume()
            - self.vent.map_or(0.0, |d| disc(d / 2.0) * self.wall)
            - bolts.map_or(0.0, |d| 4.0 * disc(d / 2.0) * b.size(2))
            + keys.map_or(0.0, |(d, c)| (0..self.keys().len()).map(|k| half(k, d) - half(k, d + 2.0 * c)).sum())
    }
}

/// Half the size of the largest square socket and round one, both that big, with [`MIN_MATERIAL`]
/// between them: their middles are `a` and `b` apart along the square's two sides.
fn square_and_round(a: f64, b: f64) -> f64 {
    // From the square's corner: hypot(a - h, b - h) = h + MIN_MATERIAL.
    let s = a + b + MIN_MATERIAL;
    let corner = s - (s * s - (a * a + b * b - MIN_MATERIAL * MIN_MATERIAL)).sqrt();
    // Wider than the smaller way, the round one is beside the square's side, not its corner.
    if corner <= a.min(b) { corner } else { (a.max(b) - MIN_MATERIAL) / 2.0 }
}

fn disc(r: f64) -> f64 {
    PI * r * r
}
/// The area a straight cut `d` from the middle takes off a disc.
fn segment(r: f64, d: f64) -> f64 {
    r * r * (d / r).acos() - d * (r * r - d * d).sqrt()
}

/// The core's shape along X from `at`: `over` longer at the open end, without the vent.
fn bar(p: &Plan, at: V3, over: f64, name: &str) -> Result<String, PluginError> {
    let x = |u: f64| [at[0] + u, at[1], at[2]];
    let first = if p.narrow < p.r { p.print } else { p.length() + over };
    let reply = run("solid.cylinder", json!({"diameter": 2.0 * p.r, "height": first, "base": at, "axis": "X", "body_name": name}))?;
    let body = host::created(&reply, "solid.cylinder")?;
    if p.narrow < p.r {
        run("solid.cone", json!({
            "radius": p.narrow, "top_radius": p.r, "height": p.hole, "base": x(p.print), "axis": "X", "operation": "join", "targets": [body]
        }))?;
        run("solid.cylinder", json!({
            "diameter": 2.0 * p.r, "height": p.print + over, "base": x(p.print + p.hole), "axis": "X", "operation": "join", "targets": [body]
        }))?;
    }
    cut_flat(&body, at, p.flat_from(), p.length() + over, p.flat(), p.r)?;
    Ok(body)
}

/// Cuts the flat: everything lower than `depth` under the axis, from `from` to past `to`.
fn cut_flat(body: &str, at: V3, from: f64, to: f64, depth: f64, r: f64) -> Result<(), PluginError> {
    run("solid.box", json!({
        "length": to + OVER - from, "width": 2.0 * (r + OVER), "height": r + OVER - depth,
        "corner": [at[0] + from, at[1] - r - OVER, at[2] - r - OVER], "operation": "cut", "targets": [body]
    }))?;
    Ok(())
}

/// The rigid move, as rows, that takes the core lying along X from `at` into the hole.
fn into_hole(p: &Plan, hole: &Hole, at: V3) -> [[f64; 4]; 3] {
    let d = hole.directions();
    let start = hole.at(-p.print);
    [0, 1, 2].map(|i| {
        let row = [d[0][i], d[1][i], d[2][i]];
        [row[0], row[1], row[2], start[i] - dot(row, at)]
    })
}

/// The hole whose wall the point is on, the core for it, and the part's triangles where they really are.
/// Refuses a hole that the core does not fit, or whose prints would run into the part.
pub fn find(part: &str, point: V3, min: V3, max: V3, o: &Options) -> Result<(Hole, Plan, Mesh), PluginError> {
    let r = plan::round;
    let hole = find_hole(&run("inspect.holes", json!({"body": part}))?, part, point).map_err(|e| invalid("hole_face", e))?;
    let at = |p: V3| json!({"type": "face", "body": part, "point": p});
    let measured = run("inspect.measure", json!({"items": [at(point), at(hole.inside(point))]}))?;
    let faces = measured["items"].as_array().map_or(&[][..], |f| f);
    // A point on the end face can be close enough to the wall to find the hole.
    if !hole.on_wall(point) && faces.first().is_none_or(|f| f["round"] != "cylinder") {
        return Err(invalid("hole_face", "that face is not a round wall: pick the round wall inside the hole"));
    }
    let hole = hole.exact(faces);
    let p = Plan::new(hole.diameter, hole.depth, o)?;
    let mut mesh = host::part_mesh(part, min, max)?;
    // Its box is made to fit the body's, which moves a round part that stands aslant by more than the
    // checks here allow: the hole is measured on the body, so take the triangles where they really are.
    mesh.translate(mesh.shift.map(|s| -s));
    check_ends(&hole, part, &mesh)?;
    let mut shortest: Option<(f64, V3)> = None;
    for far in [false, true] {
        let flat = far.then_some(p.flat() + p.clearance);
        if let Some(room) = hole.longest_print(&mesh, far, p.print, p.clearance, flat)
            && shortest.is_none_or(|s| room < s.0)
        {
            shortest = Some((room, hole.at(if far { hole.depth } else { 0.0 }).map(r)));
        }
    }
    if let Some((room, at)) = shortest {
        return Err(no_room(part, &hole, p.print, room, at, o));
    }
    Ok((hole, p, mesh))
}

/// The core's seat, in place in the hole: the core grown by the clearance. It is made lying along X from
/// `at`, then moved.
pub fn seat(p: &Plan, hole: &Hole, at: V3) -> Result<String, PluginError> {
    let c = p.clearance;
    let reply = run("solid.cylinder", json!({
        "diameter": 2.0 * (p.r + c), "height": p.length() + 2.0 * c, "base": [at[0] - c, at[1], at[2]], "axis": "X", "body_name": "Core seat"
    }))?;
    let seat = host::created(&reply, "solid.cylinder")?;
    cut_flat(&seat, at, p.flat_from() + c, p.length() + c, p.flat() + c, p.r + c)?;
    run("solid.move", json!({"bodies": [seat], "matrix": into_hole(p, hole, at)}))?;
    Ok(seat)
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let r = plan::round;
    let (picked, point) = o.face.as_ref().ok_or_else(|| invalid("hole_face", "pick the round wall inside the hole the core is for"))?;
    let part = o.part.as_ref().unwrap_or(picked);
    if part != picked {
        return Err(invalid("hole_face", format!("that face is on `{picked}`, not on the part `{part}`: pick the hole's wall on the part")));
    }

    step(0.0, "Reading the hole")?;
    let (min, max, _) = host::solid_box(part)?;
    let (hole, p, mesh) = find(part, *point, min, max, o)?;

    // The box lies beside everything in the design, and clear of the core in the hole; its bottom
    // is level with the part's.
    let all = run("inspect.measure", json!({}))?;
    let far = all["bodies"].as_array().into_iter().flatten().filter_map(|b| host::triple(&b["bbox"]["max"])).fold(max[0], |m, b| m.max(b[0]));
    let ends = [hole.at(-p.print - p.clearance), hole.at(p.hole + p.print + p.clearance)];
    let right = far.max(ends[0][0].max(ends[1][0]) + p.r + p.clearance);
    let at = [right + 10.0 + p.wall, (min[1] + max[1]) / 2.0, min[2] + p.r + p.wall];
    let put = into_hole(&p, &hole, at);

    step(0.2, "Making the core")?;
    let core = bar(&p, at, 0.0, "Core")?;
    if let Some(d) = p.vent {
        run("solid.cylinder", json!({
            "diameter": d, "height": p.length() + 2.0 * OVER, "base": [at[0] - OVER, at[1], at[2]], "axis": "X", "operation": "cut", "targets": [core]
        }))?;
    }
    run("solid.move", json!({"bodies": [core], "matrix": put}))?;

    step(0.4, "Making the seat")?;
    let seat = seat(&p, &hole, at)?;
    // A tapered core can pass clear of something that stands in the hole: check the hole's whole
    // cylinder too, with a body that is taken away again.
    let bore = if p.narrow < p.r {
        let reply = run("solid.cylinder", json!({
            "diameter": 2.0 * p.r, "height": p.hole, "base": [at[0] + p.print, at[1], at[2]], "axis": "X", "body_name": "Core bore check"
        }))?;
        let bore = host::created(&reply, "solid.cylinder")?;
        run("solid.move", json!({"bodies": [bore], "matrix": put}))?;
        Some(bore)
    } else {
        None
    };
    let checked: Vec<&String> = [&core, &seat].into_iter().chain(&bore).collect();
    let reply = run("inspect.interference", json!({"bodies": checked, "against": [part]}))?;
    let mut into = overlap(&reply, &core)?;
    if let Some(bore) = &bore {
        into = into.max(overlap(&reply, bore)?);
        run("solid.remove", json!({"bodies": [bore]}))?;
    }
    if into > TOUCH_MM3 {
        return Err(invalid("hole_face", format!("`{part}` sticks into the hole or in front of it, where the core goes ({} mm³ of it): this tool makes a plain round core, so leave that detail out of the casting's part", r(into).max(0.01))));
    }
    // The volume also tells of a wall thinner than the clearance, but a small hole in a large bore
    // is lost in its rounding.
    let inset = end_inset(&hole);
    let wall_open = hole.opens(&mesh, inset, hole.depth - inset) || overlap(&reply, &seat)? < (1.0 - GAP) * p.wall_volume();

    step(0.6, "Making the core box")?;
    let f = Frame::new(2);
    let shift = |b: Bounds| Bounds { min: [0, 1, 2].map(|i| b.min[i] + at[i]), max: [0, 1, 2].map(|i| b.max[i] + at[i]) };
    let (bounds, blk) = (shift(p.bounds()), shift(p.block()));
    let core_box = host::block(blk.min, blk.max, "Core box block")?;
    let cavity = bar(&p, at, OVER, "Core box cavity")?;
    host::cut(&core_box, &[&cavity])?;
    if let Some(d) = p.vent {
        // For the rod that keeps the vent open: through the closed end, into the cavity.
        run("solid.cylinder", json!({
            "diameter": d, "height": p.wall + 2.0 * OVER, "base": [blk.min[0] - OVER, at[1], at[2]], "axis": "X", "operation": "cut", "targets": [core_box]
        }))?;
    }
    let bolt_holes = match o.bolts {
        Some(d) => features::bolts(&[&core_box], f, &bounds, &blk, p.wall, d)?,
        None => 0,
    };
    let reply = run("solid.split_body", json!({"body": core_box, "plane": {"origin": at, "normal": f.normal()}}))?;
    let other = host::created(&reply, "solid.split_body")?;
    let b = host::boxes(&[&core_box, &other])?;
    let (top, bottom) = if b[0].0[2] > b[1].0[2] { (core_box, other) } else { (other, core_box) };
    let top = host::rename(&top, "Core box top")?;
    let bottom = host::rename(&bottom, "Core box bottom")?;
    let key_at: Vec<(f64, f64)> = if o.keys.is_some() { p.keys().iter().map(|k| (k.0 + at[0], k.1 + at[1])).collect() } else { Vec::new() };
    if let Some((d, clearance)) = o.keys {
        features::keys(&top, &bottom, f, &key_at, |_, _| at[2], d, clearance)?;
    }

    step(0.9, "Checking the result")?;
    let volumes = volumes(&[&core, &seat, &top, &bottom])?;
    for (what, made, want) in [
        ("core", volumes[0], p.core_volume()),
        ("seat", volumes[1], p.seat_volume()),
        ("core box", volumes[2] + volumes[3], p.box_volume(o.keys, o.bolts)),
    ] {
        if (made - want).abs() > 1e-3 * want {
            return Err(PluginError::Trap(format!("the {what} came out at {} mm³ and should be {} mm³", r(made), r(want))));
        }
    }

    host::colour(&core, CORE_COLOUR)?;
    // See-through, so the core shows inside it.
    run("appearance.assign", json!({"bodies": [seat], "color": SEAT_COLOUR, "opacity": 0.3}))?;
    host::colour(&top, TOP_COLOUR)?;
    host::colour(&bottom, BOTTOM_COLOUR)?;
    if o.hide_part {
        host::hide(&[part])?;
    }
    step(1.0, "Done")?;
    host::reveal(&[&core, &seat, &top, &bottom])?;

    let slender = p.hole / (2.0 * p.r);
    let mut notes: Vec<String> = Vec::new();
    if wall_open {
        notes.push("the hole's wall is open part of the way (a side hole or a groove), or thinner than the print clearance: the core is a plain bar there, so it does not form an opening".into());
    }
    notes.push(format!("the core is {} times as long as it is thick between its prints: a long thin core can bend or break. This is not a check, and no limit is known to this tool", r(slender)));
    notes.push(format!("the mold halves are not cut: use Combine, Cut with `{seat}` as the tool on each half (keep the tool for the second). It takes the prints' seats and the mold's own material in the hole. The mold must split through the core's axis and reach more than {} mm past the part at both ends of the hole", r(p.print + p.clearance)));
    let least = default_print(hole.diameter);
    if p.print < least - 1e-6 {
        notes.push(format!("the core prints are {} mm long; the US Navy Foundry Manual (NAVSHIPS 250-0334, 1958, table 3) gives {} mm for this diameter", r(p.print), r(least)));
    }
    if p.vent.is_none() {
        notes.push("no vent channel: gas from a hot core needs a way out".into());
    }
    if p.narrow < p.r {
        notes.push(format!("the taper leaves the hole {} mm across at its narrow end: machine it to size", r(2.0 * p.narrow)));
    } else if o.taper > 0.0 {
        notes.push(format!("a taper of {}° takes less than {LEAST_STEP} mm off this core's radius, so the core is made straight", o.taper));
    }
    notes.push("no shrink allowance is added: the core has the hole's size as drawn".into());
    let (whole, sand) = p.in_metal();
    let lifts = lifts(whole, sand, o.sand_density);
    notes.push(format!(
        "liquid metal lifts the core by about {}: between its prints it pushes metal aside and weighs less than that metal. Counted with your packed sand density and the pure metals' densities at their melting points, without the prints' own weight. Both prints hold the core down, so ram the sand above them firmly. HELD AT ONE END ONLY IT TIPS UP: do not cut a print off or leave its seat open. The US Navy Foundry Manual (NAVSHIPS 250-0334, 1958, page 63) says that a core tends to float in all metals but aluminum and the light alloys",
        lifts_said(&lifts)
    ));
    let sheet = binder::sheet(volumes[0] / 1000.0, o.sand_density, o.hardening, r(slender), p.vent.is_some());
    notes.push(sheet.note);
    let size = [0, 1, 2].map(|i| r(blk.size(i)));
    Ok(json!({
        "summary": format!(
            "Made {core} for the {} mm hole in {part}, {} mm long with its prints, {seat} to cut its place in the mold, and its box, {top} and {bottom}.",
            r(hole.diameter), r(p.length())
        ),
        "part": part,
        "core": core,
        "core_volume_cm3": r(volumes[0] / 1000.0),
        "length_to_diameter": r(slender),
        "hole_mm": {"diameter": r(hole.diameter), "length": r(p.hole)},
        "hole_wall_open": wall_open,
        "core_length_mm": r(p.length()),
        "narrow_diameter_mm": r(2.0 * p.narrow),
        "print_length_mm": r(p.print),
        "flat_at": hole.at(p.hole + p.print).map(r),
        "seat": seat,
        "core_box": {"top": top, "bottom": bottom},
        "box_mm": size,
        "keys": key_at.len(),
        "bolt_holes": bolt_holes,
        "vent_diameter_mm": p.vent,
        "lift_g": lifts.iter().map(|l| (l.0.to_string(), json!(l.2))).collect::<serde_json::Map<_, _>>(),
        "binder": sheet.figures,
        "job_sheet": sheet.lines,
        "host_calls": host::calls(),
        "notes": notes,
    }))
}

/// The refusal when the part is in the way of a core print at `at`, where one of `room` mm fits: it names
/// that length only when the core works with it.
fn no_room(part: &str, hole: &Hole, print: f64, room: f64, at: V3, o: &Options) -> PluginError {
    if room < 1.0 {
        return invalid("hole_face", format!("`{part}` goes on past the hole's end near {at:?}, where the core's print has to sit: the hole must end on a flat face square to it, with no rounded edge and nothing in front"));
    }
    let hits = format!("a {} mm core print would run into `{part}` in front of the hole's end near {at:?}", plan::round(print));
    if Plan::new(hole.diameter, hole.depth, &Options { print: Some(room), ..o.clone() }).is_ok() {
        return invalid("print_length", format!("{hits}: use at most {room} mm"));
    }
    // Shorter, it needs smaller clearances, keys or bolt holes: try the smallest of each.
    let bare = Options { print: Some(room), clearance: LEAST_CLEARANCE, keys: None, bolts: None, ..o.clone() };
    let least = least_print(hole.diameter, hole.depth, o);
    let or = if Plan::new(hole.diameter, hole.depth, &bare).is_ok() {
        format!(". Or use {room} mm prints with a print clearance of {LEAST_CLEARANCE} mm, and the keys and bolt holes off")
    } else {
        String::new()
    };
    invalid("print_length", format!("{hits}: only {room} mm fits there, and with these settings the prints have to be at least {least} mm. Leave what is in front of the hole out of the casting's part{or}"))
}

/// How much of the part `body` takes (mm³), from `inspect.interference`' reply. A pair it could not
/// check is no answer, not "none".
fn overlap(reply: &Value, body: &str) -> Result<f64, PluginError> {
    if let Some(u) = reply["unchecked"].as_array().and_then(|u| u.first()) {
        return Err(PluginError::Trap(format!("the core could not be checked against the part: {}", u["reason"].as_str().unwrap_or("no reason given"))));
    }
    let pairs = reply["interferences"].as_array().ok_or_else(|| PluginError::Trap("inspect.interference gave no list of overlaps".into()))?;
    Ok(pairs.iter().filter(|p| p["a"] == body || p["b"] == body).filter_map(|p| p["volume_mm3"].as_f64()).sum())
}

/// How far in from each end of the hole its wall is checked.
fn end_inset(hole: &Hole) -> f64 {
    (hole.depth / 10.0).min(0.1)
}

/// Refuses a hole that is not round and square right up to both ends: there is material at points
/// all round just behind the wall, and no surface of the part crosses that ring from there to the end.
fn check_ends(hole: &Hole, part: &str, mesh: &Mesh) -> Result<(), PluginError> {
    let inset = end_inset(hole);
    let points: Vec<V3> = [inset, hole.depth - inset].iter().flat_map(|&t| hole.ring(t, BEHIND)).collect();
    let reply = run("inspect.classify_points", json!({"body": part, "points": points}))?;
    let solid: Vec<bool> = reply["results"].as_array().into_iter().flatten().map(|x| x["class"] == "inside").collect();
    if solid.len() != points.len() {
        return Err(PluginError::Trap("inspect.classify_points did not answer for every point".into()));
    }
    if hole.opens_at_an_end(mesh) || !solid.iter().all(|&s| s) {
        return Err(invalid("hole_face", "the hole is not round and square to its faces right up to both ends (a slanted face, a rounded edge, a notch, or a keyway), and this tool makes a straight round core: leave that detail out of the casting's part and machine it after"));
    }
    Ok(())
}

/// The volume of each body, refusing one that is not closed.
fn volumes(bodies: &[&str]) -> Result<Vec<f64>, PluginError> {
    let m = run("inspect.measure", json!({"bodies": bodies}))?;
    bodies
        .iter()
        .map(|name| {
            let b = m["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == *name);
            b.and_then(|b| b["volume_mm3"].as_f64()).ok_or_else(|| PluginError::Trap(format!("`{name}` did not come out as a closed solid")))
        })
        .collect()
}

fn unit(a: V3) -> V3 {
    let len = dot(a, a).sqrt();
    a.map(|x| x / len)
}
/// How far `d` goes along the axis, and how far off it.
fn along(d: V3, axis: V3) -> (f64, f64) {
    let t = dot(d, axis);
    let off = sub(d, axis.map(|x| x * t));
    (t, dot(off, off).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    fn options(extra: Value) -> Options {
        Options::read(&extra).unwrap()
    }
    fn near(a: f64, b: f64, by: f64) {
        assert!((a - b).abs() <= by, "{a} is not {b}");
    }
    fn refusal(r: Result<Plan, PluginError>) -> String {
        match r {
            Err(PluginError::InvalidInput(f)) => format!("{}: {}", f.field, f.reason),
            other => panic!("expected a refusal, got {other:?}"),
        }
    }
    fn bore() -> Hole {
        Hole { start: [0.0, 0.0, 0.0], axis: [0.0, 0.0, 1.0], diameter: 16.0, depth: 60.0 }
    }

    #[test]
    fn the_print_length_follows_the_foundry_manuals_table() {
        for (inches, print) in [(0.5, 2.0), (1.5, 2.0), (1.75, 2.0), (2.0, 2.0), (2.5, 2.5), (5.0, 5.0), (5.0 + 1e-12, 5.0), (5.1, 6.0), (9.0, 6.0)] {
            near(default_print(inches * INCH), print * INCH, 1e-9);
        }
    }

    /// The flanged pipe's 16 x 60 mm bore with 20 mm prints, by hand. A 16 mm disc is 64π =
    /// 201.0619 mm². The flat, 5.6 mm from the middle, takes off 64·acos(0.7) - 5.6·√(64 - 31.36) =
    /// 50.9055 - 31.9936 = 18.9119 mm² over 15 of the 20 mm.
    #[test]
    fn the_volumes_are_the_ones_worked_out_by_hand() {
        let p = Plan::new(16.0, 60.0, &options(json!({"print_length": 20}))).unwrap();
        // 201.0619 · 100 - 18.9119 · 15 = 20106.19 - 283.68.
        near(p.core_volume(), 19822.51, 0.01);
        // 8.2 mm round, 100.4 long: 211.2407 · 100.4 = 21208.57; the flat 5.8 from the middle takes
        // 67.24·acos(5.8/8.2) - 5.8·√(67.24 - 33.64) = 52.7912 - 33.6202 = 19.1710 over 15 mm.
        near(p.seat_volume(), 20921.0, 0.1);
        // The bare box: 112 x 40 x 40 = 179200 less the core.
        near(p.box_volume(None, None), 159377.49, 0.01);
        // Four 3.4 mm holes 40 mm deep: 4 · 9.0792 · 40 = 1452.67.
        near(p.box_volume(None, Some(3.4)), 157924.82, 0.01);
        // Three keys. The square one: half a 6 mm cube is 108, half a 6.4 mm socket 131.072. Two
        // round ones: half a 6 mm ball is 56.5487, half a 6.4 mm socket 68.6291.
        near(p.box_volume(Some((6.0, 0.2)), None), 159377.49 - 23.072 - 2.0 * 12.0804, 0.01);
    }

    /// The 16 x 60 mm hole is 12063.72 mm³: 12.0637 cm³ x (2.375 - 1.6) = 9.349 g, x 5.38 = 64.903, x 6.42 =
    /// 77.449. The vent's 424.115 mm³ hold no sand and no metal: 0.679 g more.
    #[test]
    fn the_metal_lifts_the_core_by_what_was_worked_out_by_hand() {
        let grams = |extra: Value| {
            let p = Plan::new(16.0, 60.0, &options(extra)).unwrap();
            LIQUID.map(|l| p.lift(l.2, 1.6))
        };
        for (got, want) in grams(json!({})).into_iter().zip([9.349, 64.903, 77.449]) {
            near(got, want, 1e-3);
        }
        near(grams(json!({"vent": true}))[0], 9.349 + 0.679, 1e-3);
        // Sand heavier than aluminum: the core sinks.
        let l = lifts(12063.72, 12063.72, 3.0);
        assert_eq!(l.map(|x| x.2), [-8.0, 48.0, 61.0]);
        assert!(lifts_said(&l).starts_with("8 g down in aluminum (it sinks), 48 g in iron"), "{}", lifts_said(&l));
        let blind = find_hole(&reply(json!({"through": false})), "Pipe", [8.0, 0.0, 30.0]).unwrap_err();
        assert!(blind.contains("a print at one end only") && blind.contains("9 g in aluminum, 65 g in iron or steel, 77 g in brass or bronze"), "{blind}");
    }

    #[test]
    fn a_vent_and_a_taper_take_their_volume_off() {
        let plain = Plan::new(16.0, 60.0, &options(json!({"print_length": 20}))).unwrap();
        let vented = Plan::new(16.0, 60.0, &options(json!({"print_length": 20, "vent": true}))).unwrap();
        // 3 mm across, 100 long in the core and 12 through the box's closed end: 7.0686 mm².
        near(plain.core_volume() - vented.core_volume(), 706.86, 0.01);
        near(plain.box_volume(None, None) - vented.box_volume(None, None), 84.82, 0.01);
        // 1° over 60 mm: 1.0473 mm off the radius. A frustum 6.9527 to 8: 20π(64 + 55.6215 +
        // 48.3399) = 10553.32 in place of 12063.72.
        let tapered = Plan::new(16.0, 60.0, &options(json!({"print_length": 20, "taper": 1}))).unwrap();
        near(tapered.narrow, 6.9527, 1e-4);
        near(plain.core_volume() - tapered.core_volume(), 1510.4, 0.1);
        near(plain.seat_volume(), tapered.seat_volume(), 1e-9);
    }

    #[test]
    fn the_box_is_open_at_one_end_and_closes_one_way_only() {
        for vent in [false, true] {
            let p = Plan::new(16.0, 60.0, &options(json!({"vent": vent}))).unwrap();
            let b = p.block();
            near(b.max[0], p.length(), 1e-9);
            near(b.min[0], -12.0, 1e-9);
            let keys = p.keys();
            assert_eq!(keys.len(), if vent { 2 } else { 3 });
            // Turned half round about its middle, no side key has a socket. The closed end's does not
            // count: it goes into the open end of the cavity.
            let turned = |k: &(f64, f64)| (b.min[0] + b.max[0] - k.0, -k.1);
            let sides: Vec<_> = keys.iter().filter(|k| k.1.abs() > p.r).collect();
            assert_eq!(sides.len(), 2);
            assert!(sides.iter().all(|k| keys.iter().all(|q| (turned(k).0 - q.0).hypot(turned(k).1 - q.1) > 6.4)), "vent {vent}");
            // No key over the vent's rod, which leaves along the axis.
            assert!(!vent || keys.iter().all(|k| k.1.abs() > 8.0));
        }
    }

    /// A 16 mm hole through a 6 mm plate with 2 mm prints: the core is shorter than the box's wall.
    #[test]
    fn a_short_core_with_a_vent_keeps_both_keys() {
        let o = options(json!({"print_length": 2, "vent": true, "bolts": false}));
        let p = Plan::new(16.0, 6.0, &o).unwrap();
        let (b, keys) = (p.block(), p.keys());
        assert_eq!(keys.len(), 2);
        for k in &keys {
            // The 6.4 mm socket stays in the wall: 1.5 mm from the block's sides and the cavity.
            assert!(k.0 - 4.7 >= b.min[0] && k.0 + 4.7 <= b.max[0], "{k:?}");
            assert!(k.1.abs() - 4.7 >= p.r && k.1.abs() + 4.7 <= b.max[1], "{k:?}");
            // Turned round, the sockets are 5 mm off the keys, not the 0.2 mm that would let them in.
            near((b.min[0] + b.max[0] - 2.0 * k.0).abs(), 5.0, 1e-9);
        }
        // Bolts leave no room for them: refused, not left out.
        assert!(refusal(Plan::new(16.0, 6.0, &options(json!({"print_length": 2, "vent": true})))).starts_with("key_diameter"));
    }

    /// 30 mm keys with 34 mm sockets round a 10 mm core: the end's square key is 7.5 mm along and
    /// 26.5 mm across from the round side ones, so they are beside its side: 26.5 mm for two half
    /// sockets and 1.5 mm, a socket of 25 mm, a key of 21.
    #[test]
    fn keys_that_run_into_each_other_are_refused_without_bolts_too() {
        let plan = |print: f64, key: f64| {
            Plan::new(16.0, 6.0, &options(json!({"print_length": print, "bolts": false, "wall": 37, "key_diameter": key, "key_clearance": 2})))
        };
        let e = refusal(plan(2.0, 30.0));
        assert!(e.starts_with("key_diameter") && e.contains("too close together") && e.contains("the keys at most 21 mm"), "{e}");
        assert!(plan(2.0, 21.0).is_ok());
        // Longer prints move them apart: 36 of 48 mm along, so the corner is 19 and 9.5 mm from the
        // round one's middle, 21.2 mm away.
        assert!(plan(21.0, 30.0).is_ok());
        // 1 mm keys in 5 mm sockets, 5.83 mm apart: no key is small enough, so it names none.
        let tiny = json!({"print_length": 1, "print_clearance": 0.05, "bolts": false, "wall": 8, "key_diameter": 1, "key_clearance": 2});
        let e = refusal(Plan::new(2.0, 2.0, &options(tiny)));
        assert!(e.contains("make the core prints at least") && !e.contains("at most"), "{e}");
    }

    /// Turned round, the side keys are half the core's length off their sockets. The right way
    /// round, the halves can be out by the key clearance: the wrong way must always be out by more.
    #[test]
    fn the_boxs_halves_do_not_line_up_turned_round() {
        let plan = |print: f64, clearance: f64, vent: bool| {
            Plan::new(16.0, 2.0, &options(json!({"print_length": print, "vent": vent, "bolts": false, "wall": 14, "key_clearance": clearance})))
        };
        for vent in [false, true] {
            // 3.2 mm long: 1.6 mm off, inside the 2 mm clearance.
            let e = refusal(plan(0.6, 2.0, vent));
            assert!(e.starts_with("key_clearance") && e.contains("the wrong way round") && e.contains("at most 0.79 mm"), "{e}");
            for (print, clearance) in [(0.6, 0.79), (3.1, 2.0)] {
                let p = plan(print, clearance, vent).unwrap();
                let (b, keys) = (p.block(), p.keys());
                // The last is a side key, vent or not.
                let off = (b.min[0] + b.max[0] - 2.0 * keys[keys.len() - 1].0).abs();
                assert!(off - clearance > clearance, "{print} {clearance}: {off}");
            }
        }
    }

    /// Turned round and pushed a clearance towards the round seat and away from the flat, the round
    /// print must still meet the seat's flat.
    #[test]
    fn the_flat_stops_a_core_put_in_the_wrong_way() {
        let stopped = |p: &Plan| {
            let c = p.clearance;
            p.length() - c > p.flat_from() + c && p.r - c > p.flat() + c
        };
        for (print, clearance) in [(2.0, 1.0), (2.6, 1.0), (50.0, 1.2), (0.5, 0.2)] {
            let refused = Plan::new(16.0, 60.0, &options(json!({"print_length": print, "print_clearance": clearance})));
            assert!(refusal(refused).contains("the wrong way"), "{print} {clearance}");
        }
        for (print, clearance) in [(2.7, 1.0), (50.0, 1.19), (0.6, 0.2), (2.0, 0.2)] {
            let p = Plan::new(16.0, 60.0, &options(json!({"print_length": print, "print_clearance": clearance}))).unwrap();
            assert!(stopped(&p), "{print} {clearance}");
        }
        assert!(refusal(Plan::new(16.0, 60.0, &options(json!({"print_length": 2, "print_clearance": 1})))).contains("at least 2.7 mm"));
    }

    #[test]
    fn overlaps_are_read_and_an_unchecked_pair_is_not_none() {
        let reply = json!({"interferences": [{"a": "Pipe", "b": "Core seat", "volume_mm3": 610.7}, {"a": "Core", "b": "Pipe", "volume_mm3": 21.0}], "unchecked": []});
        assert_eq!(overlap(&reply, "Core").unwrap(), 21.0);
        assert_eq!(overlap(&reply, "Core seat").unwrap(), 610.7);
        assert_eq!(overlap(&json!({"interferences": [], "unchecked": []}), "Core").unwrap(), 0.0);
        assert!(overlap(&json!({"interferences": [], "unchecked": [{"a": "Pipe", "b": "Core", "reason": "out of time"}]}), "Core").is_err());
        // The flanged pipe's 0.2 mm round a 16 mm hole, 60 mm long: (67.24 - 64)π · 60.
        near(Plan::new(16.0, 60.0, &options(json!({}))).unwrap().wall_volume(), 610.7256, 1e-4);
    }

    #[test]
    fn settings_that_cannot_work_are_refused_with_the_fix() {
        let plan = |d: f64, h: f64, p: Value| Plan::new(d, h, &options(p));
        assert!(refusal(plan(16.0, 60.0, json!({"taper": 5}))).contains("use at most 3.81°"));
        assert!(plan(16.0, 60.0, json!({"taper": 3.81})).is_ok());
        assert!(refusal(plan(16.0, 60.0, json!({"vent": true, "vent_diameter": 9}))).contains("use at most 8.2 mm"));
        // 5.6 - 4.1 leaves exactly 1.5 mm between the vent and the flat.
        assert!(plan(16.0, 60.0, json!({"vent": true, "vent_diameter": 8.2})).is_ok());
        assert!(refusal(plan(16.0, 60.0, json!({"vent": true, "vent_diameter": 8.201}))).contains("use at most 8.2 mm"));
        assert!(refusal(plan(3.0, 60.0, json!({"vent": true}))).contains("turn the vent channel off"));
        assert!(refusal(plan(16.0, 60.0, json!({"print_clearance": 1.5}))).contains("Use at most 1.19 mm"));
        assert!(refusal(plan(16.0, 60.0, json!({"wall": 5}))).contains("at least 9.4 mm"));
        assert!(refusal(plan(16.0, 5.0, json!({"print_length": 2}))).starts_with("key_diameter"));
        assert!(refusal(plan(16.0, 1.0, json!({"print_length": 1}))).starts_with("bolt_diameter"));
        // A bolt hole and what is round it take 3.4 + 1.5 mm: 0.9 and two prints of 2 mm, no more.
        let e = refusal(plan(16.0, 0.9, json!({"print_length": 1, "keys": false})));
        assert!(e.contains("the core prints at least 2 mm"), "{e}");
        assert!(plan(16.0, 0.9, json!({"print_length": 2, "keys": false})).is_ok());
        // The review's 0.6 mm hole: 0.045 mm is the most it takes, and the dialog starts at 0.05.
        for clearance in [0.05, 0.2] {
            let e = refusal(plan(0.6, 5.0, json!({"print_clearance": clearance})));
            assert!(e.starts_with("hole_face") && e.contains("holes of 0.67 mm or more") && !e.contains("at most"), "{e}");
        }
        assert!(plan(0.67, 5.0, json!({"print_clearance": 0.05, "bolts": false})).is_ok());
        // The end's key is 6 + 0.335 mm from the bolt holes beside it, however long the core is, and
        // needs 3 + 0.2 + 1.7 + 1.5: a 12.13 mm wall. Longer prints would not help.
        let e = refusal(plan(0.67, 5.0, json!({"print_clearance": 0.05})));
        assert!(e.starts_with("wall") && e.contains("at least 12.13 mm") && !e.contains("prints"), "{e}");
        assert!(plan(0.67, 5.0, json!({"print_clearance": 0.05, "wall": 12.13})).is_ok());
        // A wall of 9.4004 mm is needed, and 9.4 mm would be refused.
        assert!(refusal(plan(16.0, 60.0, json!({"wall": 5, "key_diameter": 6.0004}))).contains("at least 9.401 mm"));
        for bad in [json!({"taper": 11}), json!({"print_length": -1}), json!({"print_clearance": 0}), json!({"hardening": "oven"}), json!({"sand_density": 0}), json!({"hole_face": [{"body": "Pipe"}]})] {
            assert!(Options::read(&bad).is_err(), "{bad}");
        }
    }

    /// The dialog's settings, from plugin.json.
    fn dialog() -> Value {
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        fn find(v: &Value) -> Option<&Value> {
            if v["name"] == "sand-core" && v["input_schema"].is_object() {
                return Some(&v["input_schema"]["properties"]);
            }
            match v {
                Value::Object(m) => m.values().find_map(find),
                Value::Array(a) => a.iter().find_map(find),
                _ => None,
            }
        }
        find(&manifest).unwrap().clone()
    }

    /// Every setting a refusal names, as (field, value): `None` for one to turn off.
    fn advice(field: &str, reason: &str) -> Vec<(&'static str, Option<f64>)> {
        let number = |after: &str| -> Option<f64> {
            let rest = &reason[reason.find(after)? + after.len()..];
            let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
            Some(rest[..end].trim_end_matches('.').parse().unwrap())
        };
        let mut all = Vec::new();
        let mut known = 0;
        for (words, setting) in [
            ("the core prints at least ", "print_length"),
            ("the print clearance at most ", "print_clearance"),
            ("the keys at most ", "key_diameter"),
            ("the wall at least ", "wall"),
            ("make them at most ", "bolt_diameter"),
            ("se at most ", match field {
                "taper" => "taper",
                "print_clearance" => "print_clearance",
                "vent_diameter" => "vent_diameter",
                "key_clearance" => "key_clearance",
                "print_length" => "print_length",
                _ => "none",
            }),
        ] {
            if let Some(x) = number(words) {
                all.push((setting, Some(x)));
                known += 1;
            }
        }
        // No limit is worded in a way this test does not read.
        assert_eq!(known, reason.matches("at most ").count() + reason.matches("at least ").count(), "{reason}");
        for (words, setting) in [
            ("turn the vent channel off", "vent"),
            ("turn the bolt holes off", "bolts"),
            ("turn the keys off", "keys"),
        ] {
            if reason.contains(words) {
                all.push((setting, None));
            }
        }
        if reason.contains("set the taper to 0") {
            all.push(("taper", Some(0.0)));
        }
        all
    }

    /// Every message of the checks on the numbers, over many holes and settings the dialog takes: what
    /// it says to use is something the dialog takes, and does away with that refusal.
    #[test]
    fn every_setting_a_message_names_works() {
        let dialog = dialog();
        for (field, least) in [("print_clearance", LEAST_CLEARANCE), ("vent_diameter", LEAST_VENT), ("key_diameter", LEAST_KEY), ("bolt_diameter", LEAST_BOLT)] {
            assert_eq!(dialog[field]["minimum"].as_f64(), Some(least), "{field}");
        }
        let mut seen = std::collections::BTreeMap::new();
        // Made-up settings, the same each run: mostly near the limits, where the refusals are.
        let mut state = 7u64;
        let mut pick = |from: &[f64]| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            from[(state >> 33) as usize % from.len()]
        };
        for _ in 0..60_000 {
            let diameter = pick(&[0.3, 0.6, 0.6666, 0.6667, 0.66671, 0.67, 0.7, 1.0, 2.0, 3.0, 4.2858, 5.0, 16.0, 40.0, 100.0]);
            let depth = pick(&[0.5, 1.0, 2.0, 6.0, 30.0, 60.0, 400.0, 3000.0]);
            let settings = json!({
                "taper": pick(&[0.0, 0.0, 0.0, 0.01, 0.5, 3.0, 10.0]),
                "print_length": pick(&[0.0, 0.05, 0.1, 0.13, 0.14, 0.4, 0.6, 1.0, 2.0, 5.0, 9.3, 20.0]),
                "print_clearance": pick(&[0.05, 0.05, 0.051, 0.1, 0.2, 0.3337, 1.0, 5.0]),
                "vent": pick(&[0.0, 1.0]) > 0.0, "vent_diameter": pick(&[0.5, 1.0, 3.0, 8.2, 9.0]),
                "wall": pick(&[3.0, 4.0, 4.004, 5.0, 8.0, 12.0, 37.0]),
                "keys": pick(&[0.0, 1.0, 1.0]) > 0.0, "key_diameter": pick(&[1.0, 1.5, 6.0, 6.0004, 30.0]), "key_clearance": pick(&[0.0, 0.2, 0.7, 2.0]),
                "bolts": pick(&[0.0, 1.0]) > 0.0, "bolt_diameter": pick(&[1.0, 3.4, 3.4004, 12.0])
            });
            let plan = |s: &Value| Plan::new(diameter, depth, &options(s.clone()));
            let Err(PluginError::InvalidInput(was)) = plan(&settings) else { continue };
            let named = advice(&was.field, &was.reason);
            // Only a hole that is too small has nothing to set.
            assert_eq!(named.is_empty(), was.field == "hole_face", "{}", was.reason);
            for (setting, value) in named {
                *seen.entry((was.field.clone(), setting)).or_insert(0) += 1;
                let mut next = settings.clone();
                match value {
                    Some(x) => {
                        let field = &dialog[setting];
                        let (least, most) = (field["minimum"].as_f64().unwrap(), field["maximum"].as_f64().unwrap_or(f64::INFINITY));
                        assert!((least..=most).contains(&x), "{setting} {x}: {}", was.reason);
                        next[setting] = json!(x);
                    }
                    None => next[setting] = json!(false),
                }
                // Something else may be wrong too, but no message may then ask for another value of this.
                if let Err(PluginError::InvalidInput(e)) = plan(&next) {
                    let again = advice(&e.field, &e.reason).iter().any(|a| a.0 == setting);
                    assert!(!again && e.reason != was.reason, "{setting} {value:?} for {settings} on {diameter} x {depth}: {} THEN {}", was.reason, e.reason);
                }
            }
        }
        // Each kind of message came up, with each of its ways out.
        let all: Vec<String> = seen.keys().map(|(field, setting)| format!("{field}>{setting}")).collect();
        for kind in [
            "taper>taper", "print_clearance>print_clearance", "print_length>print_length", "print_length>print_clearance",
            "vent_diameter>vent_diameter", "vent_diameter>vent", "wall>wall", "wall>key_diameter", "wall>keys", "wall>bolt_diameter", "wall>bolts",
            "bolt_diameter>print_length", "bolt_diameter>bolts", "key_diameter>key_diameter", "key_diameter>print_length", "key_diameter>bolts",
            "key_clearance>key_clearance", "key_clearance>print_length",
        ] {
            assert!(all.iter().any(|k| k == kind), "{kind} is not in {all:?}");
        }
    }

    /// The part stands 3 mm in front of a 16 x 30 mm hole.
    #[test]
    fn the_print_that_fits_is_named_only_when_the_core_works_with_it() {
        let hole = Hole { depth: 30.0, ..bore() };
        let ask = |room: f64, extra: Value| match no_room("Shelf", &hole, 50.8, room, [0.0, 0.0, 30.0], &options(extra)) {
            PluginError::InvalidInput(f) => f.reason,
            other => panic!("{other:?}"),
        };
        let e = ask(2.7, json!({}));
        assert!(e.ends_with("use at most 2.7 mm"), "{e}");
        assert!(Plan::new(16.0, 30.0, &options(json!({"print_length": 2.7}))).is_ok());
        // A 1 mm clearance needs 2.7 mm prints, and only 1.9 mm fits.
        let e = ask(1.9, json!({"print_clearance": 1}));
        assert!(e.contains("only 1.9 mm fits there") && e.contains("at least 2.7 mm") && !e.contains("at most"), "{e}");
        assert!(e.contains("use 1.9 mm prints with a print clearance of 0.05 mm"), "{e}");
        assert!(Plan::new(16.0, 30.0, &options(json!({"print_length": 1.9, "print_clearance": 0.05, "keys": false, "bolts": false}))).is_ok());
        assert!(ask(0.9, json!({})).contains("nothing in front"));
    }

    fn reply(extra: Value) -> Value {
        let mut hole = json!({"center": [0, 0, 60], "axis": [0, 0, -1], "diameter": 16, "depth": 60, "through": true});
        hole.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        json!({"holes": [{"center": [15, 0, 8], "axis": [0, 0, -1], "diameter": 5, "depth": 8, "through": true}, hole], "unchecked": []})
    }

    #[test]
    fn the_picked_hole_is_found_and_pointed_up() {
        assert_eq!(find_hole(&reply(json!({})), "Pipe", [0.0, 8.0, 30.0]).unwrap(), bore());
        assert_eq!(find_hole(&reply(json!({})), "Pipe", [12.5, 0.0, 3.0]).unwrap().diameter, 5.0);
        // An axis rounded to six places still comes out a unit.
        let slant = find_hole(&reply(json!({"center": [0, 0, 0], "axis": [0.513030, -0.256515, 0.819152]})), "Pipe", [3.577709, 7.155418, 0.0]).unwrap();
        near(dot(slant.axis, slant.axis), 1.0, 1e-12);
        // The outside of the pipe, and past the hole's end.
        assert!(find_hole(&reply(json!({})), "Pipe", [15.0, 0.0, 30.0]).unwrap_err().contains("inside the hole"));
        assert!(find_hole(&reply(json!({})), "Pipe", [8.0, 0.0, 70.0]).is_err());
    }

    #[test]
    fn a_slanted_holes_axis_is_the_one_measured_on_its_wall() {
        let axis = unit([1.0, -0.5, 1.6]);
        let real = Hole { start: [3.0, 4.0, 5.0], axis, ..bore() };
        let six = |v: V3| v.map(|x| (x * 1e6).round() / 1e6);
        let rounded = Hole { start: six(real.start), axis: unit(six(axis)), ..real };
        // Measured the other way round, from the middle of the wall.
        let wall = json!({"round": "cylinder", "axis": axis.map(|x| -x), "center": real.at(30.0), "diameter": 16.0});
        // The outside of a 0.1 mm wall, a little off the hole's middle, given for the point picked.
        let outside = json!({"round": "cylinder", "axis": axis, "center": [3.0, 4.05, 5.0], "diameter": 16.2});
        let got = rounded.exact(&[outside.clone(), wall]);
        for i in 0..3 {
            near(got.start[i], real.start[i], 1e-9);
            near(got.at(60.0)[i], real.at(60.0)[i], 1e-9);
        }
        assert_eq!(rounded.exact(&[outside]), rounded);
        assert_eq!(rounded.exact(&[]), rounded);
    }

    #[test]
    fn the_wall_is_looked_for_from_just_inside_the_hole() {
        for point in [[0.0, 8.0, 30.0], [0.0, 8.1, 30.0], [0.0, 7.95, 30.0]] {
            let p = bore().inside(point);
            near(p[0], 0.0, 1e-12);
            near(p[1], 7.92, 1e-12);
            near(p[2], 30.0, 1e-12);
        }
        assert!(bore().on_wall([0.0, 8.0, 30.0]));
        // Beside the wall on the end face, on its rim, and on the outside of a 0.06 mm wall.
        for point in [[8.1, 0.0, 60.0], [8.0, 0.0, 60.0], [8.06, 0.0, 30.0]] {
            assert!(!bore().on_wall(point), "{point:?}");
        }
    }

    #[test]
    fn blind_and_stepped_holes_are_refused() {
        let ask = |extra: Value| find_hole(&reply(extra), "Pipe", [8.0, 0.0, 30.0]).unwrap_err();
        assert!(ask(json!({"through": false})).contains("blind"));
        assert!(ask(json!({"counterbore": {"diameter": 20, "depth": 5}})).contains("counterbore"));
        assert!(ask(json!({"countersink": {"diameter": 20, "angle_deg": 90}})).contains("chamfer"));
        assert!(find_hole(&json!({"holes": [], "unchecked": [{"body": "Scan", "reason": "a mesh body"}]}), "Scan", [0.0; 3]).unwrap_err().contains("a mesh body"));
    }

    #[test]
    fn the_part_in_front_of_a_hole_stops_the_print() {
        let longest = |m: &Mesh, far, print| bore().longest_print(m, far, print, 0.2, None);
        // A plate 10 to 14 mm past the hole's far end, over the axis but with no corner near it.
        let plate = cuboid([-40.0, -40.0, 70.0], [40.0, 40.0, 74.0]);
        // The seat is 0.2 mm longer than the print, and may not touch: 9.8 mm is too long.
        assert_eq!(longest(&plate, true, 50.0), Some(9.7));
        assert_eq!(longest(&plate, true, 9.7), None);
        assert_eq!(longest(&plate, false, 50.0), None);
        // Beside the print: 8.5 mm off the axis is clear, 8.1 mm is not.
        for (x, hit) in [(8.5, false), (8.1, true)] {
            let post = cuboid([x, -30.0, 61.0], [40.0, 30.0, 200.0]);
            assert_eq!(longest(&post, true, 50.0).is_some(), hit);
        }
        // The hole's own end face, at 0, is not in the way.
        let face = cuboid([-40.0, -40.0, 50.0], [40.0, 40.0, 60.0]);
        assert_eq!(longest(&face, true, 50.0), None);
    }

    /// However long the print asked for, the length named is taken, and a tenth more is not.
    #[test]
    fn the_print_length_named_is_the_longest_that_fits() {
        // The review's shelf, 3.702 mm past the end: 2.7 mm and a 1 mm clearance leave 0.002 mm.
        let shelf = cuboid([-40.0, -40.0, 63.702], [40.0, 40.0, 70.0]);
        assert_eq!(bore().longest_print(&shelf, true, 50.8, 1.0, Some(6.6)), Some(2.7));
        for gap in [0.1, 0.9, 1.25, 3.0, 3.702, 3.7003, 20.001, 47.3] {
            let shelf = cuboid([-40.0, -40.0, 60.0 + gap], [40.0, 40.0, 120.0]);
            for clearance in [0.05, 0.2, 1.0] {
                for print in [50.8, 50.85, 152.4, 3000.0] {
                    let longest = |print: f64| bore().longest_print(&shelf, true, print, clearance, Some(5.6 + clearance));
                    let room = longest(print).unwrap();
                    assert!(room == 0.0 || longest(room).is_none(), "{gap} {clearance} {print}: {room}");
                    assert!(longest(room + 0.1).is_some(), "{gap} {clearance} {print}: {room}");
                    // Moving the part by a rounding error, as a turned component does, changes nothing.
                    for off in [-1e-9, 1e-9] {
                        let mut moved = shelf.clone();
                        moved.translate([0.0, 0.0, off]);
                        assert_eq!(bore().longest_print(&moved, true, print, clearance, Some(5.6 + clearance)), Some(room), "{gap} {clearance} {print}");
                    }
                }
            }
        }
    }

    /// The 16 mm bore's seat has its flat 5.8 mm from the axis, towards -X on an upright hole. With
    /// 50.8 mm prints it starts 12.7 + 0.2 mm past the hole's far end.
    #[test]
    fn a_part_beside_the_flat_does_not_stop_the_print() {
        let longest = |far: bool, x: [f64; 2], z: [f64; 2]| {
            let m = cuboid([x[0], -2.0, z[0]], [x[1], 2.0, z[1]]);
            bore().longest_print(&m, far, 50.8, 0.2, far.then_some(5.8))
        };
        // A ledge 20 mm past the end: 1.2 mm off the flat it is clear, 0.1 mm over it it is not.
        assert_eq!(longest(true, [-21.0, -7.0], [80.0, 85.0]), None);
        assert_eq!(longest(true, [-21.0, -5.7], [80.0, 85.0]), Some(19.7));
        // On the round side, and at the end without a flat, the same ledge is in the way.
        assert_eq!(longest(true, [7.0, 21.0], [80.0, 85.0]), Some(19.7));
        assert_eq!(longest(false, [-21.0, -7.0], [-25.0, -20.0]), Some(19.7));
        // 10 to 11 mm past the end it meets the round collar. The collar of a 39.2 mm print, 9.8 mm
        // and the clearance, ends just at it: a tenth less is the longest that fits.
        assert_eq!(longest(true, [-21.0, -7.0], [70.0, 71.0]), Some(39.1));
    }

    /// The wall of a hole as SolidCraft gives it: flat strips whose corners are on the circle.
    fn wall(hole: &Hole, sides: usize) -> Mesh {
        let r = hole.diameter / 2.0;
        let points = (0..2 * sides)
            .map(|i| {
                let (s, c) = (TAU * (i % sides) as f64 / sides as f64).sin_cos();
                [r * c, r * s, if i < sides { 0.0 } else { hole.depth }]
            })
            .collect();
        let triangles = (0..sides).flat_map(|i| { let j = (i + 1) % sides; [[i, j, sides + j], [i, sides + j, sides + i]] }).collect();
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    /// Openings that lie between the points looked at, or are tiny against the hole.
    #[test]
    fn an_opening_in_the_wall_is_found_whatever_its_size() {
        let whole = wall(&bore(), 12);
        assert!(!bore().opens(&whole, 0.1, 59.9));
        // A keyway 1 mm wide, 4 to 11 degrees round the 16 mm bore: the points are every 15.
        let keyway = Mesh::merged(&[whole.clone(), cuboid([7.9, 0.6, -1.0], [12.0, 1.6, 61.0])]);
        assert!(bore().opens(&keyway, 0.1, 0.101) && bore().opens(&keyway, 59.899, 59.9));
        // One that stops 10 mm short of the far end is not at that end, and is on the way there.
        let short = Mesh::merged(&[whole.clone(), cuboid([7.9, 0.6, -1.0], [12.0, 1.6, 50.0])]);
        assert!(!bore().opens(&short, 59.899, 59.9) && bore().opens(&short, 0.1, 59.9));
        // A 1 mm hole through the wall of a bore 100 mm across and 300 mm long.
        let big = Hole { diameter: 100.0, depth: 300.0, ..bore() };
        let pin = Mesh::merged(&[wall(&big, 60), cuboid([-0.5, 49.9, 149.5], [0.5, 70.0, 150.5])]);
        assert!(!big.opens(&wall(&big, 60), 0.1, 299.9) && big.opens(&pin, 0.1, 299.9));
        // The part's outside, beyond the wall, is no opening.
        let outside = Mesh::merged(&[whole, cuboid([-20.0, -20.0, 0.0], [20.0, 20.0, 60.0])]);
        assert!(!bore().opens(&outside, 0.1, 59.9));
    }

    /// A tube with a 0.1 mm wall: the flat strips of its outside, corners at 50.1 mm, sag to 49.7 mm,
    /// through the wall and into the hole. They are no opening; a 1 mm hole through the wall is.
    #[test]
    fn a_thin_walls_outside_is_no_opening() {
        let hole = Hole { diameter: 100.0, depth: 200.0, ..bore() };
        let tube = Mesh::merged(&[wall(&hole, 60), wall(&Hole { diameter: 100.2, ..hole }, 24)]);
        assert!(!hole.opens(&tube, 0.1, 199.9) && !hole.opens_at_an_end(&tube));
        let pin = Mesh::merged(&[tube.clone(), cuboid([-0.5, 49.99, 99.5], [0.5, 50.1, 100.5])]);
        assert!(hole.opens(&pin, 0.1, 199.9));
        let notched = Mesh::merged(&[tube, cuboid([49.9, -2.0, 199.92], [50.2, 2.0, 201.0])]);
        assert!(hole.opens_at_an_end(&notched));
    }

    /// The end face goes out from the wall at the very end, and is no opening; a notch in it is, however
    /// shallow along the hole.
    #[test]
    fn a_shallow_notch_at_either_end_is_found() {
        let part = Mesh::merged(&[wall(&bore(), 12), cuboid([-20.0, -20.0, 0.0], [20.0, 20.0, 60.0])]);
        assert!(!bore().opens_at_an_end(&part));
        // Read a millionth off, as SolidCraft's rounding can leave it, the end faces still don't count.
        let off = Hole { start: [0.0, 0.0, -1e-6], depth: 60.0 + 2e-6, ..bore() };
        assert!(!off.opens_at_an_end(&part));
        for deep in [0.002, 0.08, 0.5] {
            for z in [[-1.0, deep], [60.0 - deep, 61.0]] {
                let notched = Mesh::merged(&[part.clone(), cuboid([7.0, -2.0, z[0]], [13.0, 2.0, z[1]])]);
                assert!(bore().opens_at_an_end(&notched), "{deep} {z:?}");
            }
        }
    }

    #[test]
    fn a_taper_too_small_to_make_is_left_out() {
        let narrow = |taper: f64| Plan::new(16.0, 60.0, &options(json!({"taper": taper}))).unwrap().narrow;
        // 0.00001° over 60 mm is 0.00001 mm; 0.0009° is 0.00094 mm; 0.001° is 0.00105 mm.
        assert_eq!(narrow(0.00001), 8.0);
        assert_eq!(narrow(0.0009), 8.0);
        near(narrow(0.001), 8.0 - 0.001047, 1e-6);
    }

    #[test]
    fn the_core_lands_in_the_hole_whichever_way_it_runs() {
        let p = Plan::new(16.0, 60.0, &options(json!({}))).unwrap();
        let at = [70.0, -3.0, 25.0];
        for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], unit([1.0, 2.0, 0.5]), unit([-0.2, 0.1, 1.0])] {
            let hole = Hole { start: [5.0, 6.0, 7.0], axis, ..bore() };
            let m = into_hole(&p, &hole, at);
            let go = |q: V3| [0, 1, 2].map(|i| dot([m[i][0], m[i][1], m[i][2]], q) + m[i][3]);
            let (start, end) = (go([at[0] + p.print, at[1], at[2]]), go([at[0] + p.print + 60.0, at[1], at[2]]));
            for i in 0..3 {
                near(start[i], hole.start[i], 1e-9);
                near(end[i], hole.at(60.0)[i], 1e-9);
            }
            // A turn, not a mirror; and the flat never faces up.
            let [u, v, w] = hole.directions();
            near(dot(cross(u, v), w), 1.0, 1e-9);
            assert!(w[2] >= -1e-12);
        }
    }
}
