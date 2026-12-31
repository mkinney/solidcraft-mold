//! A printed, bolted, rigid mold for a part that is round about one axis and poured through one
//! open face (a bowl, a planter, a ring in concrete): a jacket cut into sectors that pull off
//! sideways, and a plate with the plug that fills the hollow. `docs/round-mold-plan.md` says why it is
//! built the way it is.
//!
//! [`profile`] and [`bands`] are adapted from Mould Maker's `analysis.rs`, Copyright (c) 2026 Frans
//! Roelofse, MIT (`THIRD_PARTY_NOTICES.md`).
//!
//! Everything but [`make`] is pure and tested natively. It works in the mold's own frame: w from the
//! open face (0) into the part, u and v across it, the axis at u = v = 0 ([`Seat`]).

use crate::casting::{flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh_part;
use crate::mesh::{Mesh, cross, dot, sub};
use crate::plan::round;
use crate::printbed::{self, Printer, Room};
use serde_json::{Value, json};
use std::f64::consts::TAU;

/// The most sectors of the jacket: with more, a run would pass the host calls it may make.
const MOST_SECTORS: usize = 16;

/// How far below the part's far side the jacket ends and the plate begins, mm: inside the wall, so the
/// split is off the part's own flat rim, which a cut could not tell from it.
const RIM: f64 = 0.5;

/// The same where the outside widens toward the far side: what the plate holds of that catches as it lifts
/// away, so it holds less than a print's own roughness.
const FLARED_RIM: f64 = 0.1;

/// Faces that lean back over the way a piece leaves by less than this hold it no more than a mold's
/// play lets go, degrees.
const LEAN: f64 = 2.0;

/// Less than this much of the part holding a piece is the triangles' roughness, mm².
const HELD: f64 = 1.0;

/// How much narrower a hollow may get on the plug's way out, mm: a print's own play (our choice). A rigid plug
/// in set concrete gives no more, however little the wall leans.
const PLUG_PLAY: f64 = 0.3;

/// A wall nearer to straight than this has no draft to speak of, degrees (our choice).
const DRAFT: f64 = 0.5;

const JACKET_COLOUR: &str = "#c9d3dd";
const PLATE_COLOUR: &str = "#8fb3d1";

/// Where the mold's frame stands in the design.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seat {
    pub origin: [f64; 3],
    pub u: [f64; 3],
    pub v: [f64; 3],
    pub w: [f64; 3],
}

impl Seat {
    /// The frame of a part in a world box, open at one end of an axis (0, 1, 2): `high` for its + end.
    pub fn new(axis: usize, high: bool, min: [f64; 3], max: [f64; 3]) -> Seat {
        let unit = |i: usize, s: f64| {
            let mut e = [0.0; 3];
            e[i % 3] = s;
            e
        };
        let mut origin = [0, 1, 2].map(|i| (min[i] + max[i]) / 2.0);
        origin[axis] = if high { max[axis] } else { min[axis] };
        // Right-handed both ways round.
        let (u, v) = if high { (axis + 2, axis + 1) } else { (axis + 1, axis + 2) };
        Seat { origin, u: unit(u, 1.0), v: unit(v, 1.0), w: unit(axis, if high { -1.0 } else { 1.0 }) }
    }
    pub fn local(&self, p: [f64; 3]) -> [f64; 3] {
        let d = sub(p, self.origin);
        [dot(d, self.u), dot(d, self.v), dot(d, self.w)]
    }
    pub fn way(&self, p: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|i| self.u[i] * p[0] + self.v[i] * p[1] + self.w[i] * p[2])
    }
    pub fn world(&self, p: [f64; 3]) -> [f64; 3] {
        let d = self.way(p);
        [0, 1, 2].map(|i| self.origin[i] + d[i])
    }
    /// A point `r` out at `deg` round the axis, `w` in.
    fn round(&self, r: f64, deg: f64, w: f64) -> [f64; 3] {
        let (s, c) = deg.to_radians().sin_cos();
        self.world([r * c, r * s, w])
    }
}

/// One slice across the axis: how far out the part's outermost wall begins, at most, and ends, at
/// least and at most, over the rays that meet it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    pub w: f64,
    pub inner: f64,
    pub outer: f64,
}

/// One height's rays from the axis, evenly round: how far out each meets the part's surface, in order.
pub struct Ring {
    pub w: f64,
    ways: Vec<(f64, f64)>,
    at: Vec<Vec<f64>>,
}

/// Slices the part at `levels` heights from 0 to `height` and looks along `rays` rays in each.
pub fn rings(mesh: &Mesh, height: f64, levels: usize, rays: usize) -> Vec<Ring> {
    // A small offset keeps the rays off the points of parts that are straight with the axes.
    let ways: Vec<(f64, f64)> = (0..rays).map(|i| ((i as f64 + 0.137) * TAU / rays as f64).sin_cos()).map(|(s, c)| (c, s)).collect();
    let mut rings = Vec::new();
    for k in 0..levels {
        let w = height * (k as f64 + 0.5) / levels as f64 + height * 3.7e-6;
        let mut cuts: Vec<([f64; 2], [f64; 2])> = Vec::new();
        for t in &mesh.triangles {
            let p = t.map(|i| mesh.points[i]);
            if p.iter().all(|q| q[2] > w) || p.iter().all(|q| q[2] < w) {
                continue;
            }
            let mut ends = Vec::with_capacity(2);
            for e in 0..3 {
                let (a, b) = (p[e], p[(e + 1) % 3]);
                if (a[2] - w) * (b[2] - w) < 0.0 {
                    let s = (w - a[2]) / (b[2] - a[2]);
                    ends.push([a[0] + s * (b[0] - a[0]), a[1] + s * (b[1] - a[1])]);
                }
            }
            if let [a, b] = ends[..] {
                cuts.push((a, b));
            }
        }
        let mut ring = Ring { w, ways: ways.clone(), at: Vec::with_capacity(rays) };
        for d in &ways {
            let mut at: Vec<f64> = cuts
                .iter()
                .filter_map(|(p, q)| {
                    let e = [q[0] - p[0], q[1] - p[1]];
                    let den = e[0] * d.1 - e[1] * d.0;
                    if den.abs() < 1e-12 {
                        return None;
                    }
                    let s = (p[1] * d.0 - p[0] * d.1) / den;
                    let r = (p[0] + s * e[0]) * d.0 + (p[1] + s * e[1]) * d.1;
                    ((0.0..1.0).contains(&s) && r > 1e-9).then_some(r)
                })
                .collect();
            at.sort_by(f64::total_cmp);
            at.dedup_by(|a, b| (*a - *b).abs() < 1e-7);
            ring.at.push(at);
        }
        rings.push(ring);
    }
    rings
}

/// The part's outermost wall at each height where there is one.
pub fn profile(rings: &[Ring]) -> Vec<Slice> {
    let mut slices = Vec::new();
    for ring in rings {
        let mut slice: Option<Slice> = None;
        for at in &ring.at {
            // In and out by turns, ending outside: the outermost wall is the last two, or runs from
            // the axis when there is only one.
            let Some(&outer) = at.last() else { continue };
            let inner = if at.len() > 1 { at[at.len() - 2] } else { 0.0 };
            slice = Some(slice.map_or(Slice { w: ring.w, inner, outer }, |s| Slice { inner: s.inner.max(inner), outer: s.outer.min(outer), ..s }));
        }
        slices.extend(slice);
    }
    slices
}

/// The radius between jacket and plug from the last band up to `top`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub top: f64,
    pub r: f64,
}

/// Radii that stay inside the part's wall, `margin` clear of both its faces, up to `end`. The radius
/// changes only at a height where the wall holds both, so the step is inside the part too.
pub fn bands(slices: &[Slice], end: f64, margin: f64) -> Result<Vec<Band>, String> {
    let room: Vec<(f64, f64, f64)> = slices.iter().filter(|s| s.w < end).map(|s| (s.w, s.inner + margin, s.outer - margin)).collect();
    if room.is_empty() {
        return Err("no wall was found round the axis: check Pour side".into());
    }
    if let Some(s) = room.iter().find(|s| s.1 > s.2) {
        return Err(format!(
            "{} mm in from the open face the part is not round enough, its wall is thinner than {} mm, or a hole goes through it, so the jacket can't be parted from the plug inside the wall: try Casting Mold, or check Pour side",
            round(s.0),
            round(2.0 * margin)
        ));
    }
    let mut out = Vec::new();
    let mut from = 0;
    loop {
        let (mut lo, mut hi) = (room[from].1, room[from].2);
        let mut last = from;
        while last + 1 < room.len() && lo.max(room[last + 1].1) <= hi.min(room[last + 1].2) {
            last += 1;
            lo = lo.max(room[last].1);
            hi = hi.min(room[last].2);
        }
        let r = (lo + hi) / 2.0;
        if last + 1 == room.len() {
            out.push(Band { top: end, r });
            return Ok(out);
        }
        if last == from && from > 0 {
            return Err(format!(
                "about {} mm in from the open face the part's wall steps in or out too sharply for the jacket to be parted from the plug inside it: slope that step, or make the wall thicker there",
                round(room[last].0)
            ));
        }
        out.push(Band { top: room[last].0, r });
        // The next band begins at this one's last slice, where the wall holds both; one that was a
        // single slice long has none to share.
        from = if last == from { last + 1 } else { last };
    }
}

/// The radius between jacket and plug at a height.
fn split_at(bands: &[Band], w: f64) -> f64 {
    bands.iter().find(|b| w < b.top).or(bands.last()).map_or(0.0, |b| b.r)
}

/// How far, mm, the part closes in over the plug on its way out (+w), and where most: the plug fills the gaps inside
/// `bands`, and whatever of the part lies over a gap further on is in its way. Adds up a wall that leans too little
/// for [`Faces`] to count. Two rays side by side have to meet it, so that one grazing an edge doesn't.
pub fn closes_in(rings: &[Ring], bands: &[Band], end: f64) -> (f64, [f64; 3]) {
    let mut most = (0.0, [0.0; 3]);
    let rays = rings.first().map_or(0, |r| r.at.len());
    // The gaps passed so far along each ray, apart and in order.
    let mut passed: Vec<Vec<(f64, f64)>> = vec![Vec::new(); rays];
    for ring in rings.iter().filter(|r| r.w < end) {
        let split = split_at(bands, ring.w);
        let mut over = vec![(0.0_f64, 0.0_f64); rays];
        for (k, at) in ring.at.iter().enumerate() {
            // From the axis out, in the part and out of it by turns, ending outside.
            let mut edges = Vec::with_capacity(at.len() + 1);
            edges.push(0.0);
            edges.extend(at);
            let solid_first = at.len() % 2 == 1;
            for (i, e) in edges.windows(2).enumerate() {
                if (i % 2 == 0) == solid_first {
                    for g in &passed[k] {
                        let (a, b) = (e[0].max(g.0), e[1].min(g.1));
                        if b - a > over[k].0 {
                            over[k] = (b - a, (a + b) / 2.0);
                        }
                    }
                }
            }
            for (i, e) in edges.windows(2).enumerate() {
                if (i % 2 == 0) != solid_first && e[0] < split {
                    let mut gap = (e[0], e[1].min(split));
                    passed[k].retain(|g| {
                        let apart = g.1 < gap.0 || g.0 > gap.1;
                        if !apart {
                            gap = (gap.0.min(g.0), gap.1.max(g.1));
                        }
                        apart
                    });
                    passed[k].push(gap);
                }
            }
        }
        for k in 0..rays {
            let both = over[k].0.min(over[(k + 1) % rays].0);
            if both > most.0 {
                let (d, r) = (ring.ways[k], over[k].1);
                most = (both, [r * d.0, r * d.1, ring.w]);
            }
        }
    }
    most
}

/// How much of the part holds a piece on, mm², and the middle of the largest face that does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub area: f64,
    pub at: Option<[f64; 3]>,
    largest: f64,
}

impl Held {
    fn add(&mut self, area: f64, at: [f64; 3]) {
        self.area += area;
        if area > self.largest {
            (self.largest, self.at) = (area, Some(at));
        }
    }
    fn holds(&self) -> bool {
        self.area > HELD
    }
}

/// How far below the part's far side to part the jacket from the plate.
fn rim(mesh: &Mesh, height: f64) -> f64 {
    let lean = LEAN.to_radians().sin();
    let over: f64 = mesh
        .triangles
        .iter()
        .map(|t| t.map(|i| mesh.points[i]))
        .filter(|p| p.iter().any(|q| q[2] > height - RIM))
        .map(|p| cross(sub(p[1], p[0]), sub(p[2], p[0])))
        .map(|n| (dot(n, n).sqrt(), n[2]))
        .filter(|&(len, w)| w < -lean * len)
        .map(|(len, _)| len / 2.0)
        .sum();
    if over > HELD { FLARED_RIM } else { RIM }
}

/// A part's faces, sorted by the piece that forms them.
pub struct Faces {
    /// Middle and corners (pulled in a little), unit way out, and area.
    outside: Vec<([[f64; 3]; 4], [f64; 3], f64)>,
    /// What holds the plate and its plug, which leave along +w.
    pub plug: Held,
    /// How near the open face the plug comes.
    pub plug_low: f64,
    /// The walls the plug slides along, mm², and how much of them has no draft.
    pub walls: f64,
    pub straight: f64,
    /// The sine of the lean let by.
    lean: f64,
}

impl Faces {
    /// `facet` is half the angle, degrees, between neighbouring triangles round a curved wall.
    pub fn new(mesh: &Mesh, bands: &[Band], end: f64, facet: f64) -> Faces {
        let mut f = Faces { outside: Vec::new(), plug: Held::default(), plug_low: end, walls: 0.0, straight: 0.0, lean: (LEAN + facet).to_radians().sin() };
        for t in &mesh.triangles {
            let p = t.map(|i| mesh.points[i]);
            // The open face itself has no mold on it.
            if p.iter().all(|q| q[2] < 1e-3) {
                continue;
            }
            let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            let len = dot(n, n).sqrt();
            if len < 1e-12 {
                continue;
            }
            let n = n.map(|x| x / len);
            let mid = [0, 1, 2].map(|i| (p[0][i] + p[1][i] + p[2][i]) / 3.0);
            if mid[2] < end && mid[0].hypot(mid[1]) > split_at(bands, mid[2]) {
                let near = |q: [f64; 3]| [0, 1, 2].map(|i| q[i] + 0.1 * (mid[i] - q[i]));
                f.outside.push(([mid, near(p[0]), near(p[1]), near(p[2])], n, len / 2.0));
            } else {
                if n[2] < -f.lean {
                    f.plug.add(len / 2.0, mid);
                }
                if mid[2] < end && n[2].abs() < 0.7 {
                    f.walls += len / 2.0;
                    if n[2] < DRAFT.to_radians().sin() {
                        f.straight += len / 2.0;
                    }
                }
                f.plug_low = p.iter().fold(f.plug_low, |a, q| a.min(q[2]));
            }
        }
        f
    }

    /// Whether set concrete would grip the plug: a good part of the walls it slides along has no draft.
    pub fn grips(&self) -> bool {
        self.straight > 100.0 * HELD && self.straight > 0.2 * self.walls
    }

    /// What holds the jacket on when it is cut into `sectors` from `first` degrees round, each leaving
    /// along its own middle.
    pub fn jacket(&self, sectors: usize, first: f64) -> Held {
        let span = 360.0 / sectors as f64;
        let mut held = Held::default();
        for (points, n, area) in &self.outside {
            for p in points {
                let k = ((p[1].atan2(p[0]).to_degrees() - first).rem_euclid(360.0) / span).floor();
                let (s, c) = (first + (k + 0.5) * span).to_radians().sin_cos();
                if n[0] * c + n[1] * s < -self.lean {
                    held.add(area / 4.0, *p);
                }
            }
        }
        held
    }
}

/// The mold's sizes, mm, w from the open face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// The jacket's outside, and the flanges'.
    pub r: f64,
    pub ro: f64,
    /// Each flange's thickness: one at each side of a joint, and the ring's.
    pub flange: f64,
    /// Where the jacket meets the plate, and the plate's back.
    pub end: f64,
    pub back: f64,
    /// Bolt and dowel holes; 0 for none.
    pub bolt: f64,
    pub dowel: f64,
    /// The least the part reaches out from the axis: no jacket is nearer to it.
    pub bore: f64,
}

impl Sizes {
    /// The radius the bolts are on.
    fn bolts_at(&self) -> f64 {
        (self.r + self.ro) / 2.0
    }
    /// Room round a bolt's middle for its washer.
    fn washer(&self) -> f64 {
        1.25 * self.bolt
    }
    /// How far along a joint its flanges go, from the open face to the ring.
    fn joint(&self) -> f64 {
        self.end - self.flange
    }
    /// How far out the flanges at a joint reach: their corners stay inside the ring's edge.
    fn long(&self) -> f64 {
        (self.ro * self.ro - self.flange * self.flange).sqrt() - 0.5
    }
    /// The thickest flanges that still stand out of the jacket beside a joint, past the washers (as wide across
    /// as two of their holes) and the dowels in them; 0 when none do.
    fn thickest(&self) -> f64 {
        let past = [(self.bolt, self.bolt), (self.dowel, self.dowel / 2.0 + 1.0)];
        let out = past.iter().filter(|x| x.0 > 0.0).map(|x| self.bolts_at() + x.1).fold(self.r + 1.0, f64::max) + 0.5;
        (self.ro * self.ro - out * out).max(0.0).sqrt()
    }
    /// Whether a joint is long enough for a bolt with its washers.
    fn takes_bolts(&self) -> bool {
        self.joint() >= 2.0 * self.washer()
    }
}

/// What the mold is cut into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cuts {
    pub sectors: usize,
    /// Pieces of the plate: 1, or an even count that divides `sectors`.
    pub plates: usize,
}

/// A hole's middle: how far out, degrees round from the first joint, how far in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hole {
    pub r: f64,
    pub deg: f64,
    pub w: f64,
}

/// The holes: through the joints between sectors, and through the ring into the plate.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Holes {
    pub joint_bolts: Vec<Hole>,
    pub joint_dowels: Vec<Hole>,
    pub ring_bolts: Vec<Hole>,
    pub ring_dowels: Vec<Hole>,
}

/// Where the bolts and dowels go, or None when the ring or the joints have no room for the bolts.
pub fn holes(s: &Sizes, c: Cuts) -> Option<Holes> {
    let span = 360.0 / c.sectors as f64;
    let at = s.bolts_at();
    let mut h = Holes::default();
    let quarter = at * (span / 4.0).to_radians().sin();
    if s.bolt > 0.0 && (quarter < s.flange + s.washer() || !s.takes_bolts()) {
        return None;
    }
    // Along each joint: from the open face to the ring, at most 120 mm apart.
    let reach = s.joint();
    let inset = s.washer() + 3.0;
    let rows: Vec<f64> = if reach >= 2.0 * inset + 2.0 * s.washer() {
        let n = ((reach - 2.0 * inset) / 120.0).ceil().max(1.0) as usize;
        (0..=n).map(|k| inset + (reach - 2.0 * inset) * k as f64 / n as f64).collect()
    } else {
        vec![reach / 2.0]
    };
    // A dowel needs its own room beside a washer.
    let beside = s.washer() + s.dowel / 2.0 + 1.0;
    let joint_dowel = match (s.bolt > 0.0, &rows[..]) {
        (true, [a, b, ..]) => ((b - a) / 2.0 >= beside).then_some((a + b) / 2.0),
        (true, _) => None,
        // With 2 mm of flange beside it at each end of the joint.
        (false, _) => (reach >= s.dowel + 4.0).then_some(reach / 2.0),
    };
    // Off the middle when the plate has a joint there.
    let share = if c.plates > 1 { 0.375 } else { 0.5 };
    let ring_room = at * ((share - 0.25) * span).to_radians().sin() >= beside
        && (c.plates == 1 || at * ((0.5 - share) * span).to_radians().sin() >= s.dowel / 2.0 + 2.0)
        // Its hole starts a little under the ring, beside the flanges.
        && at * (share * span).to_radians().sin() >= s.flange + s.dowel / 2.0 + 1.0;
    for k in 0..c.sectors {
        let joint = k as f64 * span;
        if s.bolt > 0.0 {
            h.joint_bolts.extend(rows.iter().map(|&w| Hole { r: at, deg: joint, w }));
            h.ring_bolts.extend([0.25, 0.75].map(|q| Hole { r: at, deg: joint + q * span, w: s.end }));
        }
        if s.dowel > 0.0 {
            h.joint_dowels.extend(joint_dowel.map(|w| Hole { r: at, deg: joint, w }));
            if ring_room {
                h.ring_dowels.push(Hole { r: at, deg: joint + share * span, w: s.end });
            }
        }
    }
    Some(h)
}

/// The outline of a sector from `r1` to `r2`, standing a hair outside the arc it follows.
fn sector(r1: f64, r2: f64, span: f64) -> Vec<(f64, f64)> {
    let n = 48;
    let step = span.to_radians() / n as f64;
    let out = r2 / (step / 2.0).cos();
    (0..=n).flat_map(|k| [r1, out].map(|r| (r * (k as f64 * step).cos(), r * (k as f64 * step).sin()))).collect()
}

/// Host calls a run makes at the most.
pub fn calls(c: Cuts, h: &Holes, bands: usize) -> usize {
    let drilled = h.joint_bolts.len() + h.joint_dowels.len() + h.ring_bolts.len() + h.ring_dowels.len();
    let pieces = c.sectors + c.plates;
    // Reading the part 7 (in a component), steps 7, the block 2 and its flanges, the join, the holes and their
    // cut, the part's copy and cut, the tool, the plate's copy and the two cuts, the splits, the check, a name
    // for each piece, colours 2, hiding, showing 2, and specks taken out 4.
    7 + 7 + 2 + c.sectors + 1 + drilled + 1 + 2 + bands + 1 + 3 + pieces + 1 + pieces + 2 + 1 + 2 + 4
}

/// How far a piece cut from `r1` to `r2` over `span` degrees, `tall` along the axis, is over the printer laid on the
/// flat face where it meets the next one, and whether its height there is what is over.
fn over_lying(r1: f64, r2: f64, span: f64, tall: f64, room: Room) -> (f64, bool) {
    let outline = sector(r1, r2, span);
    let (x0, x1, high) = outline.iter().fold((f64::INFINITY, f64::NEG_INFINITY, 0.0_f64), |a, p| (a.0.min(p.0), a.1.max(p.0), a.2.max(p.1)));
    let over = printbed::over_upright(vec![(x0, 0.0), (x1, 0.0), (x1, tall), (x0, tall)], high, room);
    (over, over <= high - room.z)
}

/// The fewest pieces that come off the part, fit the printer and take the bolts, or why there are none.
/// Upright if any count fits that way; else also lying on a joint's face, which wants supports.
pub fn choose(s: &Sizes, faces: &Faces, bands: &[Band], first: f64, room: Room, forced: Option<usize>) -> Result<(Cuts, bool), Refusal> {
    choose_laid(s, faces, bands, first, room, forced, false)
        .map(|c| (c, false))
        .or_else(|why| if matches!(why, Refusal::Big(..)) { choose_laid(s, faces, bands, first, room, forced, true).map(|c| (c, true)) } else { Err(why) })
}

fn choose_laid(s: &Sizes, faces: &Faces, bands: &[Band], first: f64, room: Room, forced: Option<usize>, lying: bool) -> Result<Cuts, Refusal> {
    // How far over the printer, and whether its height is what is over.
    let over = |r1: f64, span: f64, tall: f64| {
        let up = printbed::over_upright(sector(r1, s.ro, span), tall, room);
        let side = if lying && span <= 180.0 { over_lying(r1, s.ro, span, tall, room) } else { (f64::INFINITY, false) };
        if up <= side.0 { (up, up <= tall - room.z) } else { side }
    };
    let mut best: Option<Cuts> = None;
    // Why the last count failed: the most sectors say what no count can mend.
    let mut why = None;
    for n in (2..=MOST_SECTORS).step_by(2).filter(|n| forced.is_none_or(|f| f == *n)) {
        let span = 360.0 / n as f64;
        let held = faces.jacket(n, first);
        if held.holds() {
            why = Some(Refusal::Held(held));
            continue;
        }
        let (most, tall) = over(s.bore, span, s.end);
        if most > 0.0 {
            why = Some(Refusal::Big("a jacket sector", most, tall));
            continue;
        }
        let mut least = (f64::INFINITY, false);
        let plates = (1..=n).filter(|d| *d == 1 || (d % 2 == 0 && n % d == 0)).find(|d| {
            let o = over(0.0, 360.0 / *d as f64, s.back - faces.plug_low);
            if o.0 < least.0 {
                least = o;
            }
            o.0 <= 0.0
        });
        let Some(plates) = plates else {
            why = Some(Refusal::Big("a piece of the plate", least.0, least.1));
            continue;
        };
        let cuts = Cuts { sectors: n, plates };
        match holes(s, cuts) {
            None => why = Some(Refusal::Bolts),
            Some(h) if calls(cuts, &h, bands.len()) > host::MAX_CALLS => why = Some(Refusal::Calls),
            Some(_) if best.is_none_or(|b| n + plates < b.sectors + b.plates) => best = Some(cuts),
            Some(_) => {}
        }
    }
    best.ok_or(why.unwrap_or(Refusal::Calls))
}

/// Why no way of cutting the mold works.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    Held(Held),
    /// The piece, how far over the printer it is, and whether that is its height.
    Big(&'static str, f64, bool),
    Bolts,
    Calls,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    /// How far a mesh too fine to read may be moved to reduce it, mm; 0 reduces none.
    pub reduce_within: f64,
    /// The axis of the open face, and whether it is at its + end.
    pub open: (usize, bool),
    pub wall: f64,
    pub plate: f64,
    pub flange_width: f64,
    pub flange: f64,
    /// The bolt's size, 0 for none (clamps).
    pub bolt: f64,
    pub dowel: f64,
    pub sectors: Option<usize>,
    pub first: f64,
    pub printer: Printer,
    pub hide_part: bool,
}

/// The hole a bolt goes through easily, mm (ISO 273, medium).
pub fn clearance(bolt: f64) -> f64 {
    match bolt {
        b if b == 0.0 => 0.0,
        b if b < 4.0 => 3.4,
        b if b < 5.0 => 4.5,
        b if b < 6.0 => 5.5,
        b if b < 8.0 => 6.6,
        _ => 9.0,
    }
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let open = match p.get("pour_side").and_then(Value::as_str).unwrap_or("-Z") {
            "-Z" => (2, false),
            "+Z" => (2, true),
            "-X" => (0, false),
            "+X" => (0, true),
            "-Y" => (1, false),
            "+Y" => (1, true),
            other => return Err(invalid("pour_side", format!("`{other}` is not a side"))),
        };
        let bolt = match p.get("bolt").and_then(Value::as_str).unwrap_or("M6") {
            "none" => 0.0,
            "M4" => 4.0,
            "M5" => 5.0,
            "M6" => 6.0,
            "M8" => 8.0,
            other => return Err(invalid("bolt", format!("`{other}` is not M4, M5, M6, M8 or none"))),
        };
        let sectors = match num(p, "sectors", 0.0) {
            n if n == 0.0 => None,
            n if n >= 2.0 && n <= MOST_SECTORS as f64 && n % 2.0 == 0.0 => Some(n as usize),
            _ => return Err(invalid("sectors", format!("give an even number from 2 to {MOST_SECTORS}, or 0 for the fewest that fit"))),
        };
        let printer = Printer::read(p)?;
        let o = Options {
            body: host::picked_bodies(p, "body")?,
            reduce_within: crate::casting::reduce_within(p)?,
            open,
            wall: positive(p, "wall", 12.0)?,
            plate: positive(p, "plate", 12.0)?,
            flange_width: positive(p, "flange_width", 25.0)?,
            flange: positive(p, "flange_thickness", 8.0)?,
            bolt,
            dowel: num(p, "dowel_diameter", 6.0).max(0.0),
            sectors,
            first: num(p, "first_split", 0.0),
            printer,
            hide_part: flag(p, "hide_part", true),
        };
        if o.wall < 3.0 {
            return Err(invalid("wall", "make the wall 3 mm or more"));
        }
        let least = (2.5 * clearance(bolt)).max(if o.dowel > 0.0 { o.dowel + 4.0 } else { 0.0 });
        if o.flange_width < least {
            return Err(invalid("flange_width", format!("the bolts and dowels need a flange {} mm wide or more", round(least))));
        }
        if o.flange < 3.0 {
            return Err(invalid("flange_thickness", "make the flanges 3 mm or more"));
        }
        Ok(o)
    }
}

/// The bolt to buy for `grip` mm of flanges: room for two washers and a nut, to the next 5 mm.
pub fn bolt_length(grip: f64, bolt: f64) -> f64 {
    ((grip + 0.5 * bolt + 0.8 * bolt + 2.0) / 5.0).ceil() * 5.0
}

/// Fails unless a cut left one piece; specks of kernel debris are taken out.
fn whole(reply: &Value, what: &str) -> Result<(), PluginError> {
    let made: Vec<&str> = reply["created_bodies"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if made.is_empty() {
        return Ok(());
    }
    let m = run("inspect.measure", json!({"bodies": made}))?;
    if m["bodies"].as_array().into_iter().flatten().any(|b| b["volume_mm3"].as_f64().unwrap_or(f64::INFINITY) >= crate::layout::DEBRIS_MM3) {
        return Err(PluginError::Unsupported(format!(
            "{what} would come out in separate lumps: the part closes off some of the mold. Check Pour side, or try Casting Mold"
        )));
    }
    run("solid.remove", json!({"bodies": made}))?;
    Ok(())
}

/// Splits `body`, which spans half the way round from `from` degrees, or all of it, by planes through the
/// axis into `count` pieces, in order round from `from`.
fn split(seat: &Seat, body: String, count: usize, from: f64, what: &str) -> Result<Vec<String>, PluginError> {
    if count == 1 {
        return Ok(vec![body]);
    }
    // The body keeps its name on the side the plane faces: seen in 0.68 and 0.70, and checked by
    // `make` from where the pieces come out.
    let cut = |body: &str, deg: f64, flip: bool| -> Result<String, PluginError> {
        let (s, c) = deg.to_radians().sin_cos();
        let k = if flip { -1.0 } else { 1.0 };
        let reply = run("solid.split_body", json!({"body": body, "plane": {"origin": seat.origin, "normal": seat.way([-s * k, c * k, 0.0])}}))?;
        if reply["created_bodies"].as_array().is_some_and(|a| a.len() > 1) {
            return Err(PluginError::Unsupported(format!(
                "{what} would come out in separate lumps where a split meets a gap in the part: turn First split, or set Sectors"
            )));
        }
        host::created(&reply, "solid.split_body")
    };
    let span = 360.0 / count as f64;
    let far = cut(&body, from, false)?;
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for k in 1..count / 2 {
        a.push(cut(&body, from + k as f64 * span, false)?);
        b.push(cut(&far, from + k as f64 * span, true)?);
    }
    a.push(body);
    b.push(far);
    a.extend(b);
    Ok(a)
}

/// How far the triangles can be off the part's true wall either way, mm. A mesh has no other wall than its
/// triangles, however many it has: only one that was reduced is off, by what that moved ([`mesh_part::Ready::off`]).
fn slack(mesh_off: Option<f64>, faces: u64, size: f64) -> f64 {
    mesh_off.unwrap_or_else(|| host::mesh_tolerance(faces, size))
}

/// Whether a plug that the part closes in over by `tight` stays in, where the wall is known to within `slack`.
fn locks(tight: f64, slack: f64) -> bool {
    tight > PLUG_PLAY + slack
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let names = host::parts(&o.body, false)?;
    let part = &names[0];
    step(0.0, "Reading the part")?;
    mesh_part::watch(o.wall);
    let ready = mesh_part::Ready::read(part, "Round mold shape", o.reduce_within, true)?;
    let (min, max, volume, measured) = (ready.min, ready.max, ready.volume, &ready.body);
    let mesh = ready.mesh.clone().ok_or_else(|| PluginError::Trap(format!("`{part}` has no triangles")))?;
    let seat = Seat::new(o.open.0, o.open.1, min, max);
    // Where the triangles truly are: `part_mesh` moves them to the corner of the part's box, which puts
    // a round part's off its axis.
    let local = Mesh { points: mesh.points.iter().map(|&p| seat.local(sub(p, mesh.shift))).collect(), triangles: mesh.triangles, shift: [0.0; 3] };
    let height = max[o.open.0] - min[o.open.0];
    let sag = slack(ready.off(), measured["faces"].as_u64().unwrap_or(host::MESH_LIMIT), [0, 1, 2].map(|i| max[i] - min[i]).into_iter().fold(0.0, f64::max));
    let reach = local.points.iter().map(|p| p[0].hypot(p[1])).fold(0.0, f64::max) + sag;
    if height < 4.0 * RIM + o.flange {
        return Err(PluginError::Unsupported(format!("`{part}` is only {} mm deep from its open face: too flat for this mold", round(height))));
    }

    step(0.1, "Finding where the mold comes apart")?;
    let end = height - rim(&local, height);
    let rings = rings(&local, height, ((height / 0.5).ceil() as usize).clamp(40, 160), 120);
    let slices = profile(&rings);
    let bands = bands(&slices, end, sag + 0.5).map_err(PluginError::Unsupported)?;
    let facet = (1.0 - (sag / reach).min(1.0)).acos().to_degrees();
    let faces = Faces::new(&local, &bands, end, facet);
    let place = |h: &Held| h.at.map(|p| seat.world(p).map(round)).map_or(String::new(), |p| format!(", the largest near ({}, {}, {})", p[0], p[1], p[2]));
    if faces.plug.holds() {
        return Err(PluginError::Unsupported(format!(
            "the plate and its plug would not lift out: {} mm² of the part leans over them{}. Take out that undercut, hole or recess, or check Pour side",
            round(faces.plug.area),
            place(&faces.plug)
        )));
    }
    let (tight, at) = closes_in(&rings, &bands, end);
    if locks(tight, sag) {
        let at = seat.world(at).map(round);
        return Err(PluginError::Unsupported(format!(
            "the plate and its plug would not lift out: the hollow gets {} mm narrower on the plug's way out, near ({}, {}, {}), and what you pour sets round it. Make the hollow straight, or wider toward its open end, or check Pour side",
            round(tight), at[0], at[1], at[2]
        )));
    }
    let sizes = Sizes {
        r: reach + o.wall,
        ro: reach + o.wall + o.flange_width,
        flange: o.flange,
        end,
        back: height + o.plate,
        bolt: clearance(o.bolt),
        dowel: if o.dowel > 0.0 { o.dowel + 0.2 } else { 0.0 },
        bore: slices.iter().map(|s| s.outer).fold(reach, f64::min),
    };
    if sizes.flange > sizes.thickest() {
        return Err(invalid("flange_thickness", match sizes.thickest().floor() {
            most if most >= 3.0 => format!("flanges that thick would not stand out of the jacket far enough for what goes through them: make them {most} mm or thinner, or wider"),
            _ => "the flanges would not stand out of the jacket far enough for what goes through them: make them wider".into(),
        }));
    }
    if o.bolt > 0.0 && !sizes.takes_bolts() {
        // The biggest bolt that would do.
        let smaller = [5.0, 4.0].into_iter().find(|&b| b < o.bolt && Sizes { bolt: clearance(b), ..sizes }.takes_bolts());
        return Err(invalid(
            "bolt",
            format!(
                "the jacket's joints are only {} mm long here, from the open face to the ring, and an M{} bolt with its washers takes {} mm: choose {}, or thinner flanges",
                round(sizes.joint()),
                o.bolt,
                round(2.0 * sizes.washer()),
                smaller.map_or("none and clamp the joints".to_string(), |b| format!("M{b}, none (clamp the joints)"))
            ),
        ));
    }
    let room = o.printer.room();
    let (cuts, lying) = choose(&sizes, &faces, &bands, o.first, room, o.sectors).map_err(|why| match why {
        Refusal::Held(h) => PluginError::Unsupported(format!(
            "the jacket would not pull off sideways: {} mm² of the part's outside holds it{}. Turn First split, take out that undercut, or try Silicone Mold",
            round(h.area),
            place(&h)
        )),
        Refusal::Big(what, over, tall) => invalid(
            if tall { "printer_height" } else { "printer_width" },
            format!(
                "{what} is {} mm too {} for the printer{}: use a bigger printer{}",
                round(over),
                if tall { "tall" } else { "big" },
                o.sectors.map_or(format!(" even with {MOST_SECTORS} sectors"), |n| format!(" with {n} sectors")),
                if tall { "" } else { ", or a thinner wall or flange" }
            ),
        ),
        Refusal::Bolts => invalid("bolt", "the jacket's ring has no room for its bolts between this many sectors' flanges: choose smaller bolts, thinner flanges, or a printer that takes bigger pieces"),
        Refusal::Calls => invalid("sectors", "this mold takes more steps than SolidCraft lets one run make: choose fewer sectors"),
    })?;
    let drilled = holes(&sizes, cuts).ok_or_else(|| invalid("bolt", "the jacket's ring has no room for its bolts"))?;
    host::limit_calls(invalid("sectors", "this mold takes more steps than SolidCraft lets one run make: choose fewer sectors"));

    step(0.2, "Making the block and its flanges")?;
    let s = &sizes;
    let cylinder = |r: f64, from: f64, to: f64, rest: Value| -> Result<Value, PluginError> {
        let mut args = json!({"radius": r, "height": to - from, "base": seat.world([0.0, 0.0, from]), "axis": seat.w});
        args.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
        run("solid.cylinder", args)
    };
    // The jacket's flanges end inside the ring, so that no two faces lie on each other there.
    let inside = s.end - s.flange / 2.0;
    let block = host::created(&cylinder(s.r, 0.0, inside, json!({"body_name": "Round mold working"}))?, "solid.cylinder")?;
    let ring = host::created(&cylinder(s.ro, s.end - s.flange, s.back, json!({"body_name": "Round mold ring"}))?, "solid.cylinder")?;
    let mut joined = vec![ring];
    let long = s.long();
    for k in 0..cuts.sectors / 2 {
        let (a, b) = (seat.world([-long, -s.flange, 0.0]), seat.world([long, s.flange, inside]));
        let fin = host::block([0, 1, 2].map(|i| a[i].min(b[i])), [0, 1, 2].map(|i| a[i].max(b[i])), &format!("Round mold flange {}", k + 1))?;
        let deg = o.first + k as f64 * 360.0 / cuts.sectors as f64;
        if deg != 0.0 {
            run("solid.move", json!({"bodies": [fin], "axis": seat.w, "angle": format!("{deg} deg"), "origin": seat.origin}))?;
        }
        joined.push(fin);
    }
    run("solid.combine", json!({"target": block, "tools": joined, "operation": "join"}))?;

    step(0.4, "Drilling")?;
    // All the holes in one cut: one by one, each cut takes longer than the last.
    let mut drills = Vec::new();
    let drill = |h: &Hole, d: f64, along: bool| -> Result<String, PluginError> {
        let deg = o.first + h.deg;
        let (sin, cos) = deg.to_radians().sin_cos();
        let (axis, back, length) = if along { ([-sin, cos, 0.0], s.flange + 1.0, 2.0 * s.flange + 2.0) } else { ([0.0, 0.0, 1.0], s.flange + 1.0, s.flange + s.back - s.end + 2.0) };
        let mid = seat.round(h.r, deg, h.w);
        let axis = seat.way(axis);
        let base = [0, 1, 2].map(|i| mid[i] - axis[i] * back);
        let made = run("solid.cylinder", json!({"diameter": d, "height": length, "base": base, "axis": axis, "body_name": "Round mold drill"}))?;
        host::created(&made, "solid.cylinder")
    };
    for (list, d, along) in [
        (&drilled.joint_bolts, s.bolt, true),
        (&drilled.joint_dowels, s.dowel, true),
        (&drilled.ring_bolts, s.bolt, false),
        (&drilled.ring_dowels, s.dowel, false),
    ] {
        for h in list {
            drills.push(drill(h, d, along)?);
        }
    }
    if !drills.is_empty() {
        run("solid.combine", json!({"target": block, "tools": drills, "operation": "cut"}))?;
    }

    step(0.6, "Cutting the part and parting the jacket from the plate")?;
    let shape = ready.copy()?;
    whole(&run("solid.combine", json!({"target": block, "tools": [shape], "operation": "cut"}))?, "the mold")?;
    // The plug's side: inside the part's wall up to the jacket's end, and everything past it.
    let mut from = -5.0;
    let mut tool = String::new();
    for b in &bands {
        let rest = if tool.is_empty() { json!({"body_name": "Round mold parting"}) } else { json!({"operation": "join", "targets": [tool]}) };
        let reply = cylinder(b.r, from, b.top, rest)?;
        if tool.is_empty() {
            tool = host::created(&reply, "solid.cylinder")?;
        }
        from = b.top;
    }
    cylinder(s.ro + 10.0, s.end, s.back + 10.0, json!({"operation": "join", "targets": [tool]}))?;
    let plate = host::copy(&block, "Round mold plate working")?;
    whole(&run("solid.combine", json!({"target": plate, "tools": [tool], "operation": "intersect", "keep_tools": true}))?, "the plate")?;
    whole(&run("solid.combine", json!({"target": block, "tools": [tool], "operation": "cut"}))?, "the jacket")?;

    step(0.8, "Splitting the pieces")?;
    let span = 360.0 / cuts.sectors as f64;
    let jackets = split(&seat, block, cuts.sectors, o.first, "the jacket")?;
    let plates = split(&seat, plate, cuts.plates, o.first + span / 2.0, "the plate")?;

    step(0.9, "Checking the pieces")?;
    let all: Vec<&str> = jackets.iter().chain(&plates).map(String::as_str).collect();
    let m = run("inspect.measure", json!({"bodies": all}))?;
    let mut made = 0.0;
    for (k, name) in all.iter().enumerate() {
        let b = m["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == **name);
        let lost = || PluginError::Trap(format!("`{name}` came out wrong"));
        let b = b.filter(|b| b["closed"] == true).ok_or_else(lost)?;
        made += b["volume_mm3"].as_f64().ok_or_else(lost)?;
        // Each sector where its number says.
        if k < cuts.sectors {
            let c = seat.local(host::triple(&b["center_of_mass"]).ok_or_else(lost)?);
            let round_from = (c[1].atan2(c[0]).to_degrees() - o.first).rem_euclid(360.0) / span;
            if round_from.floor() as usize != k {
                return Err(lost());
            }
        }
    }
    let name = |list: Vec<String>, base: &str| -> Result<Vec<String>, PluginError> {
        if list.len() == 1 {
            return Ok(vec![host::rename(&list[0], base)?]);
        }
        list.iter().enumerate().map(|(k, b)| host::rename(b, &format!("{base} {}", k + 1))).collect()
    };
    let jackets = name(jackets, "Round mold jacket")?;
    let plates = name(plates, "Round mold plate")?;
    run("appearance.assign", json!({"bodies": jackets, "color": JACKET_COLOUR}))?;
    run("appearance.assign", json!({"bodies": plates, "color": PLATE_COLOUR}))?;
    if o.hide_part {
        host::hide(&[part.as_str()])?;
    }
    host::reveal(&jackets.iter().chain(&plates).map(String::as_str).collect::<Vec<_>>())?;

    let mut notes = vec![format!("turn the mold over to pour: the plate goes down, and the open face ({}) up", side(o.open))];
    if o.bolt > 0.0 {
        notes.push("the bolts stick out under the plate: stand the mold on blocks".into());
    }
    notes.push("seal the joints between the jacket's sectors, and between jacket and plate, with tape, clay or a thin bead of sealant: a runny mix leaks through them".into());
    if faces.grips() {
        notes.push("the hollow's walls have no draft, so what you pour grips the plug as it sets: use plenty of release agent and draw the plate off evenly. A hollow a degree or two wider toward its open end lets go far more easily".into());
    }
    if !lying {
        notes.push(format!("print the jacket and the plate with the side away from the open face down ({}): the ring and the plate then lie flat on the bed, and the plug stands up", side((o.open.0, !o.open.1))));
    }
    if o.dowel > 0.0 && drilled.joint_dowels.is_empty() {
        notes.push("the jacket's joints have no room for a dowel: line them up by the part before you tighten".into());
    }
    if o.dowel > 0.0 && drilled.ring_dowels.is_empty() {
        notes.push("the ring has no room for dowels beside the bolts: line the plate up before you tighten".into());
    }
    if cuts.plates > 1 {
        notes.push("the plate's pieces are held together by the jacket's bolts alone: seal their joint, and back it with a board for a heavy pour".into());
    }
    if lying {
        notes.push("not every piece fits the printer upright: lay those on the flat face where they meet the next one, with supports in the hollow".into());
    }
    let grip = (2.0 * s.flange, s.flange + s.back - s.end);
    let hardware = (o.bolt > 0.0).then(|| {
        json!({
            "size": format!("M{}", o.bolt),
            "joints": {"count": drilled.joint_bolts.len(), "length_mm": bolt_length(grip.0, o.bolt)},
            "ring": {"count": drilled.ring_bolts.len(), "length_mm": bolt_length(grip.1, o.bolt)},
        })
    });
    let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut reply = json!({
        "summary": format!(
            "Made a round mold for `{part}`: {} and {}, for {} L.",
            count(jackets.len(), "jacket sector", "jacket sectors"),
            count(plates.len(), "plate", "plate pieces"),
            round(volume / 1e6)
        ),
        "part": part,
        "pour_side": side(o.open),
        "jacket": jackets,
        "plate": plates,
        "pour_volume_cm3": round(volume / 1000.0),
        "mold_volume_cm3": round(made / 1000.0),
        "across_mm": round(2.0 * s.ro),
        "height_mm": round(s.back),
        "parting": bands.iter().map(|b| json!({"up_to_mm": round(b.top), "radius_mm": round(b.r)})).collect::<Vec<_>>(),
        "bolts": hardware,
        "dowels": {"diameter_mm": round(o.dowel), "count": drilled.joint_dowels.len() + drilled.ring_dowels.len()},
        "printer_mm": o.printer.size.map(round),
        "notes": notes,
        "host_calls": host::calls(),
    });
    ready.tell(&mut reply, o.wall, (2.0 * s.ro).max(s.back));
    Ok(reply)
}

fn side(open: (usize, bool)) -> String {
    format!("{}{}", if open.1 { "+" } else { "-" }, ["X", "Y", "Z"][open.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An outline (r, w), counterclockwise with r to the right, turned round the axis.
    fn turned(outline: &[(f64, f64)], n: usize) -> Mesh {
        let m = outline.len();
        let points = (0..n)
            .flat_map(|k| {
                let (s, c) = (k as f64 * TAU / n as f64).sin_cos();
                outline.iter().map(move |&(r, w)| [r * c, r * s, w])
            })
            .collect();
        let mut triangles = Vec::new();
        for k in 0..n {
            let next = (k + 1) % n;
            for j in 0..m {
                let i = (j + 1) % m;
                let (a, b, c, d) = (k * m + j, k * m + i, next * m + j, next * m + i);
                triangles.extend([[a, d, b], [a, c, d]]);
            }
        }
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    /// Its foot is the open face: 160 across, 80 deep, wall 10, floor 10.
    const BOWL: [(f64, f64); 6] = [(0.0, 0.0), (80.0, 0.0), (80.0, 80.0), (70.0, 80.0), (70.0, 10.0), (0.0, 10.0)];

    const BIG: Room = Room { x: 1000.0, y: 1000.0, z: 1000.0 };

    fn read(m: &Mesh, height: f64) -> (Vec<Band>, Faces) {
        let b = bands(&profile(&rings(m, height, 80, 90)), height - RIM, 1.0).unwrap();
        let f = Faces::new(m, &b, height - RIM, 360.0 / 96.0 / 2.0);
        (b, f)
    }

    fn sizes(r: f64, height: f64) -> Sizes {
        Sizes { r: r + 12.0, ro: r + 37.0, flange: 8.0, end: height - RIM, back: height + 12.0, bolt: 6.6, dowel: 6.2, bore: r }
    }

    #[test]
    fn the_test_shapes_face_outward() {
        let v = turned(&BOWL, 96).signed_volume();
        assert!((v / (std::f64::consts::PI * (6400.0 * 80.0 - 4900.0 * 70.0)) - 1.0).abs() < 0.01, "{v}");
    }

    #[test]
    fn the_frame_goes_in_from_the_open_face_and_stays_right_handed() {
        for axis in 0..3 {
            for high in [false, true] {
                let s = Seat::new(axis, high, [0.0, 10.0, 20.0], [4.0, 16.0, 28.0]);
                assert_eq!(cross(s.u, s.v), s.w);
                let mut deep = [2.0, 13.0, 24.0];
                deep[axis] = if high { [0.0, 10.0, 20.0][axis] } else { [4.0, 16.0, 28.0][axis] };
                assert_eq!(s.local(deep), [0.0, 0.0, [4.0, 6.0, 8.0][axis]]);
                assert_eq!(s.world(s.local([1.0, 12.0, 27.0])), [1.0, 12.0, 27.0]);
            }
        }
    }

    #[test]
    fn a_bowl_is_parted_once_inside_its_wall() {
        let (b, f) = read(&turned(&BOWL, 96), 80.0);
        assert_eq!(b.len(), 1);
        assert!(b[0].top == 79.5 && b[0].r > 71.0 && b[0].r < 79.0, "{b:?}");
        assert!(!f.plug.holds() && (f.plug_low - 10.0).abs() < 1e-9);
        assert!((2..=16).step_by(2).all(|n| !f.jacket(n, 0.0).holds()));
    }

    #[test]
    fn a_wall_that_moves_out_is_parted_in_steps_inside_it() {
        // 45 to 47 out below 10; a slab across; 52 to 56 out above.
        let m = turned(&[(0.0, 0.0), (47.0, 0.0), (47.0, 10.0), (56.0, 10.0), (56.0, 20.0), (52.0, 20.0), (52.0, 14.0), (0.0, 14.0)], 96);
        let (b, _) = read(&m, 20.0);
        assert_eq!(b.len(), 2, "{b:?}");
        assert!(b[0].r < 46.0 && b[0].top > 10.0 && b[0].top < 14.0 && b[1].r > 53.0 && b[1].r < 55.0, "{b:?}");
    }

    #[test]
    fn a_square_tube_has_no_radius_inside_its_wall() {
        let side = |r: f64| [[-r, -r], [r, -r], [r, r], [-r, r]];
        let mut m = Mesh { points: Vec::new(), triangles: Vec::new(), shift: [0.0; 3] };
        for (r, out) in [(40.0, true), (35.0, false)] {
            let base = m.points.len();
            m.points.extend([0.0, 30.0].iter().flat_map(|w| side(r).map(|p| [p[0], p[1], *w])));
            for k in 0..4 {
                let (a, b) = (base + k, base + (k + 1) % 4);
                let quad = if out { [[a, b, b + 4], [a, b + 4, a + 4]] } else { [[b, a, a + 4], [b, a + 4, b + 4]] };
                m.triangles.extend(quad);
            }
        }
        assert!(bands(&profile(&rings(&m, 30.0, 40, 90)), 29.5, 1.0).unwrap_err().contains("not round enough"));
    }

    #[test]
    fn a_plug_that_would_lock_in_is_found() {
        // The hollow is 60 out at the rim and 70 at its floor.
        let (_, f) = read(&turned(&[(0.0, 0.0), (80.0, 0.0), (80.0, 80.0), (60.0, 80.0), (70.0, 10.0), (0.0, 10.0)], 96), 80.0);
        assert!(f.plug.holds());
        // A recess in the open face.
        let (_, f) = read(&turned(&[(0.0, 4.0), (30.0, 4.0), (30.0, 0.0), (80.0, 0.0), (80.0, 80.0), (70.0, 80.0), (70.0, 10.0), (0.0, 10.0)], 96), 80.0);
        assert!(f.plug.holds() && f.plug.at.unwrap()[2] == 4.0, "{:?}", f.plug);
    }

    /// How far a turned part 80 high closes in over its plug.
    fn closing(outline: &[(f64, f64)]) -> (f64, [f64; 3]) {
        let m = turned(outline, 96);
        let r = rings(&m, 80.0, 160, 120);
        closes_in(&r, &bands(&profile(&r), 79.5, 1.0).unwrap(), 79.5)
    }

    #[test]
    fn a_plug_is_locked_in_by_a_wall_that_leans_a_little_all_the_way() {
        // The hollow is `r` out at its floor and `to` at its open end, 70 further on.
        let bowl = |r: f64, to: f64| [(0.0, 0.0), (80.0, 0.0), (80.0, 80.0), (to, 80.0), (r, 10.0), (0.0, 10.0)];
        let (tight, at) = closing(&bowl(70.0, 64.0));
        assert!((tight - 6.0).abs() < 0.15 && at[2] > 78.0 && at[0].hypot(at[1]) > 60.0, "{tight} {at:?}");
        // 4.9 degrees is let by as a lean, on the coarse facets of a mesh.
        let m = turned(&bowl(70.0, 64.0), 48);
        let b = bands(&profile(&rings(&m, 80.0, 80, 90)), 79.5, 1.0).unwrap();
        assert!(!Faces::new(&m, &b, 79.5, 360.0 / 48.0 / 2.0).plug.holds());
        // Half a degree over the whole depth is too much as well; straight and wider are fine.
        assert!(closing(&bowl(70.0, 69.4)).0 > 0.5);
        assert!(closing(&BOWL).0 < 1e-6 && closing(&bowl(64.0, 70.0)).0 < 1e-6);
    }

    #[test]
    fn a_mesh_gets_no_slack_for_curved_faces_however_many_faces_it_has() {
        // A bowl 160 across and 80 deep, its hollow 70 out at the floor: a solid of 5 faces is refused at each
        // of these mouths, and so is the same shape as a mesh, that as a solid has this many faces.
        for mouth in [69.4, 69.0, 68.0] {
            let m = turned(&[(0.0, 0.0), (80.0, 0.0), (80.0, 80.0), (mouth, 80.0), (70.0, 10.0), (0.0, 10.0)], 96);
            let r = rings(&m, 80.0, 160, 120);
            let refused = |mesh_off: Option<f64>, faces: u64| {
                let slack = slack(mesh_off, faces, 160.0);
                locks(closes_in(&r, &bands(&profile(&r), 79.5, slack + 0.5).unwrap(), 79.5).0, slack)
            };
            assert!(refused(None, 5), "a solid, {mouth} mm at the mouth");
            for faces in [147, 500, 1000] {
                assert!(refused(Some(0.0), faces), "a mesh of {faces} faces, {mouth} mm at the mouth");
            }
            // One that was reduced by up to 0.1 mm: that much, and no more.
            assert!(refused(Some(0.1), 1000), "a reduced mesh, {mouth} mm at the mouth");
        }
        assert_eq!(slack(Some(0.1), 1000, 160.0), 0.1);
        // A solid's curved faces keep theirs.
        assert_eq!(slack(None, 5, 160.0), 0.05 * 3.2);
    }

    #[test]
    fn a_post_in_the_hollow_that_widens_locks_the_plug_too() {
        let post = |to: f64| closing(&[(0.0, 0.0), (80.0, 0.0), (80.0, 80.0), (70.0, 80.0), (70.0, 10.0), (20.0, 10.0), (to, 60.0), (0.0, 60.0)]).0;
        assert!((post(23.0) - 3.0).abs() < 0.1, "{}", post(23.0));
        assert!(post(20.0) < 1e-6 && post(18.0) < 1e-6);
    }

    #[test]
    fn a_hollow_without_draft_is_known_to_grip() {
        let grips = |to: f64| read(&turned(&[(0.0, 0.0), (80.0, 0.0), (80.0, 80.0), (to, 80.0), (64.0, 10.0), (0.0, 10.0)], 96), 80.0).1.grips();
        assert!(grips(64.0) && !grips(70.0));
        // A solid part has no plug.
        assert!(!read(&turned(&[(0.0, 0.0), (60.0, 0.0), (60.0, 80.0), (0.0, 80.0)], 96), 80.0).1.grips());
    }

    #[test]
    fn a_belly_and_a_waist_both_let_the_jacket_go() {
        let (_, f) = read(&turned(&[(0.0, 0.0), (60.0, 0.0), (80.0, 30.0), (65.0, 60.0), (75.0, 80.0), (0.0, 80.0)], 96), 80.0);
        assert!(!f.jacket(2, 0.0).holds() && !f.jacket(4, 30.0).holds());
    }

    #[test]
    fn a_block_needs_its_splits_where_its_faces_let_go() {
        let (_, f) = {
            let mut m = crate::mesh::tests::cuboid([-30.0, -30.0, 0.0], [30.0, 30.0, 40.0]);
            if m.signed_volume() < 0.0 {
                m.triangles.iter_mut().for_each(|t| t.swap(0, 1));
            }
            read(&m, 40.0)
        };
        // Split at the corners, each sector has one face; split across the faces, each has a corner.
        assert!(!f.jacket(4, 45.0).holds() && !f.jacket(4, 0.0).holds());
        // In two halves turned 20 degrees, a face leans back over the way out.
        assert!(f.jacket(2, 20.0).holds());
    }

    #[test]
    fn the_fewest_pieces_that_fit_are_chosen() {
        let (b, f) = read(&turned(&BOWL, 96), 80.0);
        let s = sizes(80.0, 80.0);
        assert_eq!(choose(&s, &f, &b, 0.0, BIG, None), Ok((Cuts { sectors: 2, plates: 1 }, false)));
        // 234 across: a 220 bed takes neither the whole plate nor half the jacket (234 long, 117 deep).
        let small = Room { x: 216.0, y: 216.0, z: 250.0 };
        let (c, lying) = choose(&s, &f, &b, 0.0, small, None).unwrap();
        assert!(!lying);
        assert!(c.sectors >= 2 && c.plates >= 2 && c.sectors % c.plates == 0, "{c:?}");
        assert_eq!(choose(&s, &f, &b, 0.0, BIG, Some(6)), Ok((Cuts { sectors: 6, plates: 1 }, false)));
        // Too tall for any count.
        assert!(matches!(choose(&s, &f, &b, 0.0, Room { z: 30.0, ..BIG }, None), Err(Refusal::Big("a jacket sector", _, true))));
    }

    #[test]
    fn the_holes_keep_apart_and_every_joint_has_its_bolts() {
        for sectors in (2..=16).step_by(2) {
            for plates in (1..=sectors).filter(|d| *d == 1 || (d % 2 == 0 && sectors % d == 0)) {
                let s = sizes(150.0, 120.0);
                let Some(h) = holes(&s, Cuts { sectors, plates }) else { continue };
                assert_eq!(h.ring_bolts.len(), 2 * sectors);
                assert!(h.joint_bolts.len() >= 2 * sectors);
                let ring: Vec<(&Hole, f64)> = h.ring_bolts.iter().map(|x| (x, s.bolt)).chain(h.ring_dowels.iter().map(|x| (x, s.dowel))).collect();
                let at = |h: &Hole| (h.r * h.deg.to_radians().cos(), h.r * h.deg.to_radians().sin());
                for (i, (a, da)) in ring.iter().enumerate() {
                    for (b, db) in &ring[..i] {
                        let (p, q) = (at(a), at(b));
                        assert!((p.0 - q.0).hypot(p.1 - q.1) > (da + db) / 2.0 + 1.0, "{sectors} {plates}");
                    }
                    // Clear of the plate's joints, halfway between the jacket's.
                    if plates > 1 {
                        let joint = 360.0 / plates as f64;
                        let off = (a.deg - 180.0 / sectors as f64).rem_euclid(joint);
                        let off = off.min(joint - off).to_radians();
                        assert!(a.r * off.sin() > da / 2.0 + 1.5, "{sectors} {plates}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_small_ring_has_no_room_for_many_bolts() {
        assert!(holes(&sizes(20.0, 60.0), Cuts { sectors: 16, plates: 1 }).is_none());
    }

    #[test]
    fn a_shallow_joint_takes_only_what_has_room_in_it() {
        // Dishes 14 and 20 high: joints of 5.5 and 11.5, where an M6 with its washers takes 16.5.
        let c = Cuts { sectors: 2, plates: 1 };
        for height in [14.0, 20.0] {
            assert!(!sizes(50.0, height).takes_bolts());
            assert!(holes(&sizes(50.0, height), c).is_none());
        }
        // Just long enough: one row, a washer clear of both ends.
        let h = holes(&sizes(50.0, 25.0), c).unwrap();
        assert!(h.joint_bolts.len() == 2 && h.joint_bolts[0].w == 8.25, "{h:?}");
        // With no bolts, a dowel of 6.2 takes 10.2.
        let none = |height: f64| holes(&Sizes { bolt: 0.0, ..sizes(50.0, height) }, c).unwrap().joint_dowels.len();
        assert_eq!((none(14.0), none(20.0)), (0, 2));
    }

    #[test]
    fn flanges_too_thick_to_stand_out_are_known() {
        // A pin 20 across: the jacket is 22 out and its flanges 47, with nothing through them.
        let s = Sizes { bolt: 0.0, dowel: 0.0, ..sizes(10.0, 70.0) };
        assert!(s.thickest() > 40.0 && s.thickest() < 42.0, "{}", s.thickest());
        // At the thickest they still go past the washers, and past the dowels when there are no bolts.
        for s in [sizes(10.0, 70.0), sizes(80.0, 80.0), Sizes { bolt: 0.0, ..sizes(10.0, 70.0) }] {
            let past = if s.bolt > 0.0 { s.bolt } else { s.dowel / 2.0 + 1.0 };
            let at = |flange: f64| Sizes { flange, ..s }.long() - s.bolts_at() - past;
            assert!(s.flange < s.thickest() && at(s.thickest()).abs() < 1e-9 && at(s.thickest() + 1.0) < 0.0, "{s:?}");
        }
        // Too narrow whatever their thickness.
        assert_eq!(Sizes { ro: 30.0, ..s }.thickest() > 0.0, true);
        assert_eq!(Sizes { ro: 30.0, bolt: 6.6, ..s }.thickest(), 0.0);
    }

    #[test]
    fn a_dowel_in_the_ring_keeps_off_the_flanges_under_it() {
        // Sectors of 30 degrees on a ring 34.6 out: 8.9 from the joint, where the flanges are 8 thick.
        let s = Sizes { bolt: 0.0, ..sizes(10.0, 70.0) };
        assert!(holes(&s, Cuts { sectors: 12, plates: 1 }).unwrap().ring_dowels.is_empty());
        assert_eq!(holes(&s, Cuts { sectors: 6, plates: 1 }).unwrap().ring_dowels.len(), 6);
    }

    #[test]
    fn an_outside_that_widens_to_the_far_side_is_parted_nearer_to_it() {
        let flared = |r: f64| turned(&[(0.0, 0.0), (60.0, 0.0), (r, 80.0), (0.0, 80.0)], 96);
        assert_eq!([50.0, 60.0, 61.0, 80.0].map(|r| rim(&flared(r), 80.0)), [RIM, RIM, RIM, FLARED_RIM]);
        // Wide lower down and not at the end.
        assert_eq!(rim(&turned(&[(0.0, 0.0), (60.0, 0.0), (80.0, 40.0), (70.0, 80.0), (0.0, 80.0)], 96), 80.0), RIM);
    }

    #[test]
    fn a_tall_part_is_printed_lying_down() {
        let m = turned(&[(0.0, 0.0), (8.0, 0.0), (8.0, 258.0), (0.0, 258.0)], 96);
        let (b, f) = read(&m, 258.0);
        let s = Sizes { bolt: 0.0, ..sizes(8.0, 258.0) };
        let room = Room { x: 216.0, y: 216.0, z: 250.0 };
        assert_eq!(choose(&s, &f, &b, 0.0, room, None), Ok((Cuts { sectors: 4, plates: 1 }, true)));
        // Aslant on the bed; and one too small even so.
        assert!(matches!(choose(&s, &f, &b, 0.0, Room { x: 150.0, y: 150.0, z: 250.0 }, None), Err(Refusal::Big("a jacket sector", _, _))));
    }

    #[test]
    fn bolts_come_in_lengths_that_take_the_nut() {
        // 16 of flanges, 3 of washers, 4.8 of nut and 2 over: 25.8.
        assert_eq!(bolt_length(16.0, 6.0), 30.0);
    }

    #[test]
    fn the_calls_counted_are_never_fewer_than_a_run_makes() {
        // host_calls of the cases in tests/: a bowl in 2 and in 16 sectors, a planter in 4 and 4.
        let s = |r: f64, height: f64, bolt: f64, dowel: f64, wall: f64| Sizes { r: r + wall, ro: r + wall + 25.0, bolt, dowel, ..sizes(r, height) };
        for (s, sectors, plates, made) in [
            (s(80.0, 80.0, 6.6, 6.2, 12.0), 2, 1, 45),
            (s(80.0, 80.0, 4.5, 0.0, 60.0), 16, 1, 139),
            (s(90.0, 120.0, 6.6, 6.2, 12.0), 4, 4, 72),
        ] {
            let c = Cuts { sectors, plates };
            let counted = calls(c, &holes(&s, c).unwrap(), 1);
            assert!(counted >= made && counted <= made + 16 + sectors, "{sectors}: {counted} counted, {made} made");
        }
    }

    #[test]
    fn sectors_are_even() {
        assert!(Options::read(&json!({"sectors": 3})).is_err());
        assert!(Options::read(&json!({"sectors": 18})).is_err());
        assert_eq!(Options::read(&json!({"sectors": 4})).unwrap().sectors, Some(4));
        assert!(Options::read(&json!({"bolt": "M8", "flange_width": 20})).is_err());
    }
}
