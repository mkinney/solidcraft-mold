//! The vacuum forming mold (#94): a male plug or a female mold for a heated plastic sheet that is
//! drawn over or into it and pulled tight by vacuum.
//!
//! The part is the shape the formed sheet takes, drawn solid, with the sheet coming from `up`.
//! A male plug is the part on a base (the margin wider all round, the base height under it), so
//! the sheet wraps below the part and is trimmed there: the formed part's inside is exact. A
//! female mold is a block round the part, its top at the part's rim, the part cut into it and a
//! floor under it: the formed part's outside is exact.
//!
//! The forming surface, the face the sheet lies on, is read as a height map seen from `up`. Air is
//! trapped where the sheet reaches last: at the foot of a wall and the bottom of a pocket, the low
//! places of that map next to a rise. Vent holes go there, straight down through the base, at
//! least the given spacing apart. The same map shows webbing: where the sheet must reach down
//! between two rises deeper than the gap between them, it folds into webs. The draft check reads
//! the part's triangles: faces steeper than the given draft, and faces that lean over (undercuts),
//! which hold the sheet or the part. Nothing here claims a rule for a material: draft, vent size,
//! spacing and the webbing ratio are the user's.

use crate::casting::{flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mesh_part;
use crate::mesh::{Columns, Mesh, cross, dot, sub};
use crate::plan::{self, Bounds, Frame};
use serde_json::{Value, json};

const MOLD_COLOUR: &str = "#9c7b5b";

/// The most vent holes in one run (host calls).
pub const MOST_VENTS: usize = 60;

/// The base's top reaches this far up into the part (male), and the block's top stops this far
/// under the part's rim (female), so no face of the mold lies on a face of the part.
const OVERLAP: f64 = 0.05;

/// A rise next to a low place, before that place traps air (mm).
const RISE: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Male,
    Female,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    /// How far a mesh too fine to read may be moved to reduce it, mm; 0 reduces none.
    pub reduce_within: f64,
    pub kind: Kind,
    /// Where the sheet comes from (world 0 X, 1 Y, 2 Z), toward +.
    pub up: usize,
    /// Male: the base under the part; female: the floor under the cavity.
    pub base: f64,
    pub margin: f64,
    pub shrink: f64,
    pub vents: Option<(f64, f64)>,
    pub min_draft: f64,
    pub web_ratio: f64,
    /// A webbing breaker (a tapered post) in each webbing place found, on a male plug.
    pub breakers: bool,
    /// The vacuum former's bed: length, width and most depth; 0 for not checked.
    pub bed: [f64; 3],
    pub hide_part: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let kind = match p.get("kind").and_then(Value::as_str).unwrap_or("male") {
            "male" => Kind::Male,
            "female" => Kind::Female,
            other => return Err(invalid("kind", format!("`{other}` is not male or female"))),
        };
        let up = match p.get("up").and_then(Value::as_str).unwrap_or("Z") {
            "X" => 0,
            "Y" => 1,
            "Z" => 2,
            other => return Err(invalid("up", format!("`{other}` is not X, Y or Z"))),
        };
        let o = Options {
            body: host::picked_bodies(p, "body")?,
            reduce_within: crate::casting::reduce_within(p)?,
            kind,
            up,
            base: positive(p, "base_height", 10.0)?,
            margin: num(p, "margin", 15.0).max(0.0),
            shrink: crate::casting::shrink(p, 0.0)?,
            vents: if flag(p, "vents", true) { Some((positive(p, "vent_diameter", 1.0)?, positive(p, "vent_spacing", 15.0)?)) } else { None },
            min_draft: num(p, "min_draft", 3.0).clamp(0.0, 45.0),
            web_ratio: positive(p, "web_ratio", 1.0)?,
            breakers: flag(p, "webbing_breakers", false),
            bed: [num(p, "bed_length", 0.0).max(0.0), num(p, "bed_width", 0.0).max(0.0), num(p, "bed_depth", 0.0).max(0.0)],
            hide_part: flag(p, "hide_part", true),
        };
        if let Some((d, spacing)) = o.vents
            && spacing < 2.0 * d
        {
            return Err(invalid("vent_spacing", format!("the vents must be at least twice their diameter apart: {} mm or more", plan::round(2.0 * d))));
        }
        Ok(o)
    }
}

/// A height map of the forming surface over a grid of cells across (u, v): `h[i * n_v + j]` at
/// the middle of cell (i, j).
#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    pub min: [f64; 2],
    pub cell: f64,
    pub n: [usize; 2],
    pub h: Vec<f64>,
}

impl Map {
    pub fn at(&self, i: usize, j: usize) -> f64 {
        self.h[i * self.n[1] + j]
    }
    pub fn place(&self, i: usize, j: usize) -> (f64, f64) {
        (self.min[0] + (i as f64 + 0.5) * self.cell, self.min[1] + (j as f64 + 0.5) * self.cell)
    }
}

/// The forming surface over `area`, `cell` apart. Male: the part's top where it is, the base's
/// top (`level`) round it. Female: the part's bottom where it is, the block's top (`level`) round
/// it. `runs(u, v)` gives the part's material along the line at (u, v), lowest first.
pub fn surface(runs: &dyn Fn(f64, f64) -> Vec<(f64, f64)>, area: &Bounds, cell: f64, kind: Kind, level: f64) -> Map {
    let n = [((area.size(0) / cell).ceil() as usize).max(1), ((area.size(1) / cell).ceil() as usize).max(1)];
    let mut m = Map { min: [area.min[0], area.min[1]], cell, n, h: Vec::with_capacity(n[0] * n[1]) };
    for i in 0..n[0] {
        for j in 0..n[1] {
            let (u, v) = m.place(i, j);
            let r = runs(u, v);
            m.h.push(match (kind, r.first(), r.last()) {
                (Kind::Male, _, Some(&(_, top))) => top.max(level),
                (Kind::Female, Some(&(bottom, _)), _) => bottom.min(level),
                _ => level,
            });
        }
    }
    m
}

/// Where air is trapped: low places (no higher than any neighbour) with a rise of at least
/// `RISE` within `clear` and a cell and a half (the foot of a wall, the bottom of a pocket),
/// lowest first, at least `spacing` apart, `most` at most. The surface is level (within 0.05)
/// for `clear` round each, so the hole (its radius and a little) keeps off the rise.
pub fn vent_places(m: &Map, spacing: f64, clear: f64, most: usize) -> Vec<(f64, f64, f64)> {
    let mut found: Vec<(f64, f64, f64)> = Vec::new();
    let reach = clear + 1.5 * m.cell;
    let span = (reach / m.cell).ceil() as isize + 1;
    // How far the nearest point of a cell `d` cells away is.
    let nearest = |d: isize| ((d.abs() as f64) - 0.5).max(0.0) * m.cell;
    for i in 0..m.n[0] {
        for j in 0..m.n[1] {
            let h = m.at(i, j);
            let (mut low, mut level, mut rises) = (true, true, false);
            for di in -span..=span {
                for dj in -span..=span {
                    if (di, dj) == (0, 0) {
                        continue;
                    }
                    let (a, b) = (i as isize + di, j as isize + dj);
                    let d = (nearest(di).powi(2) + nearest(dj).powi(2)).sqrt();
                    if a < 0 || b < 0 || a >= m.n[0] as isize || b >= m.n[1] as isize {
                        // The mold's edge: no hole within `clear` of it.
                        level &= d >= clear;
                        continue;
                    }
                    let g = m.at(a as usize, b as usize);
                    if di.abs() <= 1 && dj.abs() <= 1 {
                        low &= g >= h - 1e-6;
                    }
                    if d < clear {
                        level &= (g - h).abs() <= 0.05;
                    }
                    if d < reach {
                        rises |= g >= h + RISE;
                    }
                }
            }
            if low && level && rises {
                let (u, v) = m.place(i, j);
                found.push((u, v, h));
            }
        }
    }
    found.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.total_cmp(&b.0)).then(a.1.total_cmp(&b.1)));
    let mut kept: Vec<(f64, f64, f64)> = Vec::new();
    for p in found {
        if kept.len() >= most {
            break;
        }
        if kept.iter().all(|q| ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt() >= spacing) {
            kept.push(p);
        }
    }
    kept
}

/// A place where the sheet must reach down between two rises deeper than `ratio` times the gap
/// between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Web {
    pub u: f64,
    pub v: f64,
    pub depth: f64,
    pub gap: f64,
}

/// Webbing places along the map's rows and columns, deepest for its gap first, `most` at most,
/// each at least `apart` from the others. Only valleys deeper than `RISE` count.
pub fn webbing(m: &Map, ratio: f64, apart: f64, most: usize) -> Vec<Web> {
    let mut found: Vec<Web> = Vec::new();
    for along in 0..2 {
        let (lines, len) = if along == 0 { (m.n[1], m.n[0]) } else { (m.n[0], m.n[1]) };
        for line in 0..lines {
            let at = |k: usize| if along == 0 { m.at(k, line) } else { m.at(line, k) };
            let place = |k: usize| if along == 0 { m.place(k, line) } else { m.place(line, k) };
            let mut k = 1;
            while k + 1 < len {
                // A valley's lowest cell: lower than the one before, no higher than the one after.
                if !(at(k) < at(k - 1) && at(k) <= at(k + 1)) {
                    k += 1;
                    continue;
                }
                // The rises either side: up to their tops.
                let mut l = k;
                while l > 0 && at(l - 1) >= at(l) {
                    l -= 1;
                }
                let mut r = k;
                while r + 1 < len && at(r + 1) >= at(r) {
                    r += 1;
                }
                let peak_l = (l..=k).map(at).fold(f64::NEG_INFINITY, f64::max);
                let peak_r = (k..=r).map(at).fold(f64::NEG_INFINITY, f64::max);
                let depth = peak_l.min(peak_r) - at(k);
                // The gap's width halfway down: between the walls, not their tops.
                let half = at(k) + depth / 2.0;
                let mut a = k;
                while a > l && at(a - 1) < half {
                    a -= 1;
                }
                let mut b = k;
                while b < r && at(b + 1) < half {
                    b += 1;
                }
                // Cells straddle the walls: the gap is between b - a + 1 and b - a + 3 cells.
                let gap = (b - a + 2) as f64 * m.cell;
                if depth > RISE && depth > ratio * gap {
                    let (u, v) = place(k);
                    found.push(Web { u, v, depth, gap });
                }
                k = (b + 1).max(k + 1);
            }
        }
    }
    found.sort_by(|a, b| (b.depth / b.gap).total_cmp(&(a.depth / a.gap)));
    let mut kept: Vec<Web> = Vec::new();
    for w in found {
        if kept.len() >= most {
            break;
        }
        if kept.iter().all(|q| ((w.u - q.u).powi(2) + (w.v - q.v).powi(2)).sqrt() >= apart) {
            kept.push(w);
        }
    }
    kept
}

/// The draft check on the part's triangles in the mold's frame: the area of faces steeper than
/// `angle` degrees off the way the sheet comes (`little`), and of faces that lean over
/// (`under`), with the middle of the largest of each. Faces lying on the base (male, at
/// `bottom`) or at the rim (female, at `top`) are the trim line, not walls.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Draft {
    pub little: f64,
    pub little_at: Option<[f64; 3]>,
    pub under: f64,
    pub under_at: Option<[f64; 3]>,
}

pub fn draft(local: &Mesh, angle: f64, kind: Kind, bottom: f64, top: f64) -> Draft {
    let limit = angle.to_radians().sin();
    let mut d = Draft::default();
    let (mut big_little, mut big_under) = (0.0, 0.0);
    for t in &local.triangles {
        let [a, b, c] = t.map(|i| local.points[i]);
        let n = cross(sub(b, a), sub(c, a));
        let len = dot(n, n).sqrt();
        if len == 0.0 {
            continue;
        }
        let area = len / 2.0;
        let nw = n[2] / len;
        let mid = [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0);
        let flat_at = |w: f64| [a, b, c].iter().all(|p| (p[2] - w).abs() < 0.01);
        if (kind == Kind::Male && nw < -0.99 && flat_at(bottom)) || (kind == Kind::Female && nw > 0.99 && flat_at(top)) {
            continue;
        }
        // The formed part lifts off upward. Male: the plug must narrow upward, so its faces look
        // up or out, and one looking down holds the sheet. Female: the cavity must widen upward,
        // so the part's faces look down or out, and one looking up has mold over it.
        let leans_over = match kind {
            Kind::Male => nw < -1e-3,
            Kind::Female => nw > 1e-3,
        };
        if leans_over {
            d.under += area;
            if area > big_under {
                big_under = area;
                d.under_at = Some(mid);
            }
        } else if nw.abs() < limit {
            d.little += area;
            if area > big_little {
                big_little = area;
                d.little_at = Some(mid);
            }
        }
    }
    d
}

/// Whether a mold of `size` (across, across, up) fits a bed (length, width, depth); the first
/// thing that doesn't, in words. A 0 in the bed is not checked.
pub fn fits_bed(size: [f64; 3], bed: [f64; 3]) -> Result<(), String> {
    let (a, b) = (size[0].max(size[1]), size[0].min(size[1]));
    let (l, w) = (bed[0].max(bed[1]), bed[0].min(bed[1]));
    if l > 0.0 && w > 0.0 && (a > l + 1e-6 || b > w + 1e-6) {
        return Err(format!(
            "the mold is {} x {} mm across and the bed takes {} x {} mm: make the margin smaller, or use a bigger former",
            plan::round(a),
            plan::round(b),
            plan::round(l),
            plan::round(w)
        ));
    }
    if bed[2] > 0.0 && size[2] > bed[2] + 1e-6 {
        return Err(format!(
            "the mold is {} mm tall and the former draws {} mm deep at most: make the base lower, or use a deeper former",
            plan::round(size[2]),
            plan::round(bed[2])
        ));
    }
    Ok(())
}

/// A webbing breaker: a tapered post standing on the valley floor where the sheet would web, so
/// the sheet is drawn down onto it instead of folding across the gap. The formed part gets a
/// matching dimple there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Breaker {
    /// The webbing place it is for.
    pub from: (f64, f64),
    pub u: f64,
    pub v: f64,
    /// The floor it stands on, and how tall it is above it.
    pub floor: f64,
    pub height: f64,
    pub base_d: f64,
    pub top_d: f64,
}

/// The narrowest post worth making.
pub const THINNEST_BREAKER: f64 = 2.0;

/// A breaker for each webbing place: 0.6 of the valley's depth tall, as wide at its foot as half
/// the gap or as the level floor round it allows (narrowed a cell at a time), tapering to 0.4 of
/// that. The places with no level floor wide enough are returned apart.
pub fn breakers(m: &Map, webs: &[Web]) -> (Vec<Breaker>, Vec<Web>) {
    let (mut made, mut none) = (Vec::new(), Vec::new());
    for w in webs {
        let orig = *w;
        let i = (((w.u - m.min[0]) / m.cell).floor().max(0.0) as usize).min(m.n[0] - 1);
        let j = (((w.v - m.min[1]) / m.cell).floor().max(0.0) as usize).min(m.n[1] - 1);
        let floor = m.at(i, j);
        // The middle of the floor across the gap: its narrower way, u or v, from the place found
        // (the valley's first low cell).
        let on = |a: isize, b: isize| a >= 0 && b >= 0 && a < m.n[0] as isize && b < m.n[1] as isize && m.at(a as usize, b as usize) <= floor + 0.3;
        let span = |du: isize, dv: isize| {
            let (mut lo, mut hi) = (0isize, 0isize);
            while on(i as isize + du * (lo - 1), j as isize + dv * (lo - 1)) {
                lo -= 1;
            }
            while on(i as isize + du * (hi + 1), j as isize + dv * (hi + 1)) {
                hi += 1;
            }
            (lo, hi)
        };
        let (su, sv) = (span(1, 0), span(0, 1));
        let (ci, cj) = if su.1 - su.0 <= sv.1 - sv.0 {
            (i as f64 + (su.0 + su.1) as f64 / 2.0, j as f64)
        } else {
            (i as f64, j as f64 + (sv.0 + sv.1) as f64 / 2.0)
        };
        let w = &Web { u: m.min[0] + (ci + 0.5) * m.cell, v: m.min[1] + (cj + 0.5) * m.cell, ..*w };
        let (i, j) = (ci.round() as usize, cj.round() as usize);
        // Every cell under the foot is on the floor (within 0.3 mm).
        let fits = |d: f64| {
            let reach = (d / 2.0 / m.cell).ceil() as isize + 1;
            (-reach..=reach).all(|di| {
                (-reach..=reach).all(|dj| {
                    let (a, b) = (i as isize + di, j as isize + dj);
                    if a < 0 || b < 0 || a >= m.n[0] as isize || b >= m.n[1] as isize {
                        return false;
                    }
                    let (cu, cv) = m.place(a as usize, b as usize);
                    let near = ((cu - w.u).abs() - m.cell / 2.0).max(0.0).hypot(((cv - w.v).abs() - m.cell / 2.0).max(0.0));
                    near > d / 2.0 || m.at(a as usize, b as usize) <= floor + 0.3
                })
            })
        };
        let mut d = w.gap / 2.0;
        while d >= THINNEST_BREAKER && !fits(d) {
            d -= m.cell;
        }
        if d < THINNEST_BREAKER {
            none.push(orig);
            continue;
        }
        made.push(Breaker { from: (orig.u, orig.v), u: w.u, v: w.v, floor, height: 0.6 * w.depth, base_d: d, top_d: (0.4 * d).max(1.0) });
    }
    (made, none)
}

/// A female mold cut round a part with faces that look up below its rim (a pocket in its top, a
/// step) leaves pieces of the block standing loose in the cavity: refused, with where, unless
/// they are specks (removed).
fn loose(mold: &str) -> Result<(), PluginError> {
    let all = run("inspect.measure", json!({}))?;
    let mut specks: Vec<String> = Vec::new();
    for b in all["bodies"].as_array().into_iter().flatten() {
        let Some(name) = b["name"].as_str() else { continue };
        if !name.starts_with(&format!("{mold} (")) {
            continue;
        }
        let volume = b["volume_mm3"].as_f64().unwrap_or(0.0);
        if volume < crate::layout::DEBRIS_MM3 {
            specks.push(name.to_string());
            continue;
        }
        let at = |k: &str| [0, 1, 2].map(|i| b["bbox"][k][i].as_f64().unwrap_or(0.0));
        let (lo, hi) = (at("min"), at("max"));
        let c = [0, 1, 2].map(|i| plan::round((lo[i] + hi[i]) / 2.0));
        return Err(invalid(
            "kind",
            format!(
                "a female mold of this part leaves a loose piece of mold ({} mm³) standing in the cavity near ({}, {}, {}): the part has faces that look up below its rim (a pocket or a step in its top), which the sheet cannot reach from inside the cavity; use a male plug, or turn the part so its open side is up",
                plan::round(volume),
                c[0],
                c[1],
                c[2]
            ),
        ));
    }
    if !specks.is_empty() {
        run("solid.remove", json!({"bodies": specks}))?;
    }
    Ok(())
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let names = host::parts(&o.body, false)?;
    let part = &names[0];
    step(0.0, "Reading the part")?;
    mesh_part::watch(o.margin.max(o.base));
    let ready = mesh_part::Ready::read(part, "Vacuum form shape", o.reduce_within, true)?;
    let (min, max, volume) = (ready.min, ready.max, ready.volume);
    let mesh = ready.mesh.clone().ok_or_else(|| PluginError::Trap(format!("`{part}` has no triangles")))?;
    let k = 1.0 + o.shrink / 100.0;
    let mid = [0, 1, 2].map(|i| (min[i] + max[i]) / 2.0);
    let grow = |p: [f64; 3]| [0, 1, 2].map(|i| mid[i] + (p[i] - mid[i]) * k);
    let (min, max) = (grow(min), grow(max));
    let f = Frame::new(o.up);
    let local = mesh.scaled(mid, k).local(f);
    let lb = Bounds { min: f.local(min), max: f.local(max) };
    let world_box = |b: &Bounds| {
        let (c0, c1) = (f.world(b.min[0], b.min[1], b.min[2]), f.world(b.max[0], b.max[1], b.max[2]));
        ([0, 1, 2].map(|i| c0[i].min(c1[i])), [0, 1, 2].map(|i| c0[i].max(c1[i])))
    };

    // The mold's outside, and the level round the part.
    let mut blk = lb.grown(o.margin);
    let level = match o.kind {
        Kind::Male => {
            blk.min[2] = lb.min[2] - o.base;
            blk.max[2] = lb.min[2] + OVERLAP;
            lb.min[2]
        }
        Kind::Female => {
            blk.min[2] = lb.min[2] - o.base;
            blk.max[2] = lb.max[2] - OVERLAP;
            lb.max[2]
        }
    };
    let size = [blk.size(0), blk.size(1), if o.kind == Kind::Male { lb.max[2] - blk.min[2] } else { blk.size(2) }];
    fits_bed(size, o.bed).map_err(|e| invalid("bed_length", e))?;

    step(0.2, "Reading the forming surface")?;
    let cols = Columns::new(&local);
    let runs = |u: f64, v: f64| cols.runs(u, v);
    let cell = (lb.size(0).max(lb.size(1)) / 120.0).clamp(0.5, 2.0);
    let map = surface(&runs, &blk, cell, o.kind, level);
    let vents = match o.vents {
        Some((d, spacing)) => vent_places(&map, spacing, d / 2.0 + 0.5, MOST_VENTS),
        None => Vec::new(),
    };
    let webs = webbing(&map, o.web_ratio, 25.0, 3);
    if o.breakers && o.kind == Kind::Female {
        return Err(invalid("webbing_breakers", "webbing breakers stand on a male plug: on a female mold, help the sheet into deep corners with a plug assist instead, or turn them off"));
    }
    let (posts, no_room) = if o.breakers { breakers(&map, &webs) } else { (Vec::new(), Vec::new()) };
    // A vent under a post would be shut by it.
    let vents: Vec<(f64, f64, f64)> = vents
        .into_iter()
        .filter(|&(u, v, _)| posts.iter().all(|k| (u - k.u).hypot(v - k.v) > k.base_d / 2.0 + o.vents.map_or(0.0, |x| x.0)))
        .collect();
    let dr = draft(&local, o.min_draft, o.kind, lb.min[2], lb.max[2]);

    step(0.4, "Making the mold")?;
    let (b0, b1) = world_box(&blk);
    let shape = ready.copy()?;
    if o.shrink > 0.0 {
        run("solid.scale", json!({"bodies": [shape], "factor": k, "origin": mid}))?;
    }
    let mold = host::block(b0, b1, "Vacuum form working")?;
    let operation = if o.kind == Kind::Male { "join" } else { "cut" };
    run("solid.combine", json!({"target": mold, "tools": [shape], "operation": operation}))?;
    if o.kind == Kind::Female {
        loose(&mold)?;
    }
    for k in &posts {
        // Its foot 0.3 mm into the floor, so it joins the plug.
        run("solid.cone", json!({
            "radius": k.base_d / 2.0, "top_radius": k.top_d / 2.0, "height": k.height + 0.3, "base": f.world(k.u, k.v, k.floor - 0.3),
            "axis": f.axis_name(), "operation": "join", "targets": [mold]
        }))?;
    }

    step(0.7, "Drilling the vents")?;
    if let Some((d, _)) = o.vents {
        for &(u, v, h) in &vents {
            run("solid.cylinder", json!({
                "diameter": d, "height": h - blk.min[2] + 1.0, "base": f.world(u, v, blk.min[2] - 0.5),
                "axis": f.axis_name(), "operation": "cut", "targets": [mold]
            }))?;
        }
    }
    let name = if o.kind == Kind::Male { "Vacuum form plug" } else { "Vacuum form mold" };
    let mold = host::rename(&mold, name)?;
    host::colour(&mold, MOLD_COLOUR)?;
    if o.hide_part {
        host::hide(&[part.as_str()])?;
    }
    host::reveal(&[mold.as_str()])?;

    let mut notes: Vec<String> = Vec::new();
    let w = |p: [f64; 3]| {
        let q = f.world(p[0], p[1], p[2]);
        format!("({}, {}, {})", plan::round(q[0]), plan::round(q[1]), plan::round(q[2]))
    };
    if dr.under > 0.01 {
        notes.push(format!(
            "{} mm² of the part leans over (an undercut), the largest near {}: the formed sheet will not come off there; give those faces draft, or make that part of the {} loose",
            plan::round(dr.under),
            dr.under_at.map(w).unwrap_or_default(),
            if o.kind == Kind::Male { "plug" } else { "mold" }
        ));
    }
    if dr.little > 0.01 {
        notes.push(format!(
            "{} mm² of the part's walls has less than {}° of draft, the largest near {}: give them more if the sheet holds on",
            plan::round(dr.little),
            plan::round(o.min_draft),
            dr.little_at.map(w).unwrap_or_default()
        ));
    }
    for web in &webs {
        if o.breakers && posts.iter().any(|k| k.from == (web.u, web.v)) {
            continue;
        }
        let tail = if o.breakers && no_room.contains(web) { "there is no level floor there wide enough for a breaker: widen the gap, or make it shallower" } else { "widen the gap, make it shallower, or add a webbing breaker" };
        notes.push(format!(
            "near {} the sheet must reach {} mm down into a gap about {} mm wide: it may fold into webs there; {tail}",
            w([web.u, web.v, level]),
            plan::round(web.depth),
            plan::round(web.gap)
        ));
    }
    if !posts.is_empty() {
        notes.push(format!(
            "{} webbing breaker{} (a tapered post where the sheet would web): the formed part gets a matching dimple there; cut it off, or keep it if it does no harm",
            posts.len(),
            if posts.len() == 1 { "" } else { "s" }
        ));
    }
    if let Some((d, _)) = o.vents {
        if vents.len() >= MOST_VENTS {
            notes.push(format!("{MOST_VENTS} vents, the most in one run: add more by hand where the sheet does not pull in"));
        }
        notes.push(format!("the vents are {} mm holes straight through to the base's underside: print them, or drill them in MDF or metal", plan::round(d)));
    }
    if o.kind == Kind::Male {
        notes.push("the sheet wraps the base below the part: trim the formed part at the base's top".into());
    } else {
        notes.push("the mold's top is the part's rim: trim the formed part there".into());
    }

    let up_name = ["X", "Y", "Z"][o.up];
    let fmt = |p: Option<[f64; 3]>| p.map(|q| f.world(q[0], q[1], q[2]).map(plan::round));
    let mut reply = json!({
        "summary": format!(
            "Made a {} for vacuum forming `{part}`: {} x {} x {} mm, {} vent{}.",
            if o.kind == Kind::Male { "male plug" } else { "female mold" },
            plan::round(size[0]), plan::round(size[1]), plan::round(size[2]),
            vents.len(), if vents.len() == 1 { "" } else { "s" }
        ),
        "part": part,
        "mold": mold,
        "kind": if o.kind == Kind::Male { "male" } else { "female" },
        "up": up_name,
        "size_mm": size.map(plan::round),
        "part_volume_cm3": plan::round(volume / 1000.0),
        "vents": {"count": vents.len(), "diameter_mm": o.vents.map(|v| plan::round(v.0))},
        "draft": {
            "min_deg": plan::round(o.min_draft),
            "too_little_mm2": plan::round(dr.little),
            "too_little_at": fmt(dr.little_at),
            "undercut_mm2": plan::round(dr.under),
            "undercut_at": fmt(dr.under_at),
        },
        "webbing": webs.iter().map(|x| json!({"at": f.world(x.u, x.v, level).map(plan::round), "depth_mm": plan::round(x.depth), "gap_mm": plan::round(x.gap)})).collect::<Vec<_>>(),
        "breakers": posts.iter().map(|k| json!({
            "at": f.world(k.u, k.v, k.floor).map(plan::round), "height_mm": plan::round(k.height),
            "diameter_mm": [plan::round(k.base_d), plan::round(k.top_d)]
        })).collect::<Vec<_>>(),
        "bed": if o.bed.iter().any(|&x| x > 0.0) { json!({"fits": true, "bed_mm": o.bed.map(plan::round)}) } else { Value::Null },
        "shrink_percent": o.shrink,
        "notes": notes,
    });
    ready.tell(&mut reply, o.margin.max(o.base), size.into_iter().fold(0.0, f64::max));
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box 10 wide, 10 high in the middle of a 30 x 30 area, on a base at 0.
    fn tower(u: f64, v: f64) -> Vec<(f64, f64)> {
        if (10.0..20.0).contains(&u) && (10.0..20.0).contains(&v) { vec![(0.0, 10.0)] } else { Vec::new() }
    }

    fn area() -> Bounds {
        Bounds { min: [0.0, 0.0, -10.0], max: [30.0, 30.0, 10.0] }
    }

    #[test]
    fn the_male_surface_is_the_part_on_the_base_and_the_female_its_bottom_in_the_block() {
        let m = surface(&tower, &area(), 1.0, Kind::Male, 0.0);
        assert_eq!(m.n, [30, 30]);
        assert_eq!(m.at(15, 15), 10.0);
        assert_eq!(m.at(2, 2), 0.0);
        let f = surface(&tower, &area(), 1.0, Kind::Female, 10.0);
        assert_eq!(f.at(15, 15), 0.0);
        assert_eq!(f.at(2, 2), 10.0);
    }

    #[test]
    fn vents_go_at_the_foot_of_the_walls_spaced_apart() {
        let m = surface(&tower, &area(), 1.0, Kind::Male, 0.0);
        let v = vent_places(&m, 5.0, 1.0, 60);
        assert!(!v.is_empty());
        // Each at the base level, next to the tower but clear of it, and 5 mm or more apart.
        for &(u, w, h) in &v {
            assert_eq!(h, 0.0);
            let out = (10.0 - u).max(u - 20.0).max(10.0 - w).max(w - 20.0);
            assert!(out > 1.0 && out < 3.0, "({u}, {w}) is {out} from the tower");
        }
        for (a, p) in v.iter().enumerate() {
            for q in &v[a + 1..] {
                assert!(((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt() >= 5.0);
            }
        }
        // None on top of the tower, and none on a flat plate.
        let flat = surface(&|_, _| Vec::new(), &area(), 1.0, Kind::Male, 0.0);
        assert!(vent_places(&flat, 5.0, 1.0, 60).is_empty());
        // At most `most`.
        assert_eq!(vent_places(&m, 1.0, 1.0, 3).len(), 3);
    }

    #[test]
    fn a_female_mold_vents_its_floor_corners() {
        let m = surface(&tower, &area(), 1.0, Kind::Female, 10.0);
        let v = vent_places(&m, 4.0, 1.0, 60);
        assert!(!v.is_empty());
        for &(u, w, h) in &v {
            assert_eq!(h, 0.0);
            assert!((10.0..20.0).contains(&u) && (10.0..20.0).contains(&w));
        }
    }

    #[test]
    fn a_deep_narrow_gap_between_two_towers_is_webbing_and_a_wide_one_is_not() {
        // Two towers 20 high, 4 mm apart; then 40 mm apart.
        let two = |gap: f64| {
            move |u: f64, v: f64| {
                if (0.0..60.0).contains(&v) && ((10.0..20.0).contains(&u) || (20.0 + gap..30.0 + gap).contains(&u)) { vec![(0.0, 20.0)] } else { Vec::new() }
            }
        };
        let near = two(4.0);
        let b = Bounds { min: [0.0, 0.0, -10.0], max: [80.0, 60.0, 20.0] };
        let webs = webbing(&surface(&near, &b, 1.0, Kind::Male, 0.0), 1.0, 10.0, 5);
        assert!(!webs.is_empty());
        assert!(webs.iter().all(|w| w.u > 20.0 && w.u < 24.0 && (w.depth - 20.0).abs() < 1e-9 && (w.gap - 5.0).abs() <= 1.0), "{webs:?}");
        let far = two(40.0);
        let b = Bounds { min: [0.0, 0.0, -10.0], max: [100.0, 60.0, 20.0] };
        assert!(webbing(&surface(&far, &b, 1.0, Kind::Male, 0.0), 1.0, 10.0, 5).is_empty());
    }

    #[test]
    fn a_breaker_stands_in_the_gap_on_its_floor() {
        // Two towers 20 high, 10 mm apart.
        let two = |u: f64, v: f64| {
            if (0.0..60.0).contains(&v) && ((10.0..20.0).contains(&u) || (30.0..40.0).contains(&u)) { vec![(0.0, 20.0)] } else { Vec::new() }
        };
        let b = Bounds { min: [0.0, -10.0, -10.0], max: [60.0, 70.0, 20.0] };
        let m = surface(&two, &b, 1.0, Kind::Male, 0.0);
        let webs = webbing(&m, 1.0, 10.0, 3);
        assert!(!webs.is_empty());
        let (made, none) = breakers(&m, &webs);
        assert!(none.is_empty(), "{webs:?} {none:?}");
        for k in &made {
            assert!(k.u > 20.0 && k.u < 30.0, "{k:?}");
            assert_eq!(k.floor, 0.0);
            assert!((k.height - 12.0).abs() < 1e-9);
            // Half the gap at most, and its foot clear of both towers.
            assert!(k.base_d <= 5.5 + 1e-9 && k.base_d >= THINNEST_BREAKER);
            assert!(k.u - k.base_d / 2.0 >= 20.0 && k.u + k.base_d / 2.0 <= 30.0);
            assert!((k.top_d - (0.4 * k.base_d).max(1.0)).abs() < 1e-9);
        }
        // A gap too narrow for a post: none.
        let tight = |u: f64, v: f64| {
            if (0.0..60.0).contains(&v) && ((10.0..20.0).contains(&u) || (22.0..32.0).contains(&u)) { vec![(0.0, 20.0)] } else { Vec::new() }
        };
        let m = surface(&tight, &b, 1.0, Kind::Male, 0.0);
        let webs = webbing(&m, 1.0, 10.0, 3);
        let (made, none) = breakers(&m, &webs);
        assert!(made.is_empty() && !none.is_empty());
    }

    #[test]
    fn the_draft_check_finds_straight_walls_and_undercuts_but_not_the_base() {
        // A cube 10 on a side: its four walls are straight, its top flat, its bottom on the base.
        let cube = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
        let d = draft(&cube, 3.0, Kind::Male, 0.0, 10.0);
        assert!((d.little - 400.0).abs() < 1e-6, "{d:?}");
        assert_eq!(d.under, 0.0);
        // Female: the rim (top) is the trim line; the bottom is a floor the sheet lies on.
        let f = draft(&cube, 3.0, Kind::Female, 0.0, 10.0);
        assert!((f.little - 400.0).abs() < 1e-6 && f.under == 0.0, "{f:?}");
        // A face leaning over: a triangle whose normal points a little down.
        // Faces leaning back (normal a little up) are fine; leaning over (a little down), undercuts.
        let back = Mesh { points: vec![[0.0, 0.0, 5.0], [10.0, 0.0, 5.0], [0.0, 2.0, 15.0]], triangles: vec![[0, 1, 2]], shift: [0.0; 3] };
        assert_eq!(draft(&back, 3.0, Kind::Male, 0.0, 15.0), Draft::default());
        let over = Mesh { points: vec![[0.0, 0.0, 5.0], [10.0, 0.0, 5.0], [0.0, -2.0, 15.0]], triangles: vec![[0, 1, 2]], shift: [0.0; 3] };
        let o = draft(&over, 3.0, Kind::Male, 0.0, 15.0);
        assert!(o.under > 50.0 && o.little == 0.0, "{o:?}");
        // For a female mold it is the other way round: the cavity widens upward.
        assert_eq!(draft(&over, 3.0, Kind::Female, 0.0, 15.0).under, 0.0);
        assert!(draft(&back, 3.0, Kind::Female, 0.0, 15.0).under > 50.0);
        // A lip's underside, looking straight down, holds a male plug's sheet.
        let lip = Mesh { points: vec![[0.0, 0.0, 10.0], [0.0, 10.0, 10.0], [10.0, 0.0, 10.0]], triangles: vec![[0, 1, 2]], shift: [0.0; 3] };
        assert!(draft(&lip, 3.0, Kind::Male, 0.0, 15.0).under > 49.0);
    }

    #[test]
    fn the_bed_takes_the_mold_either_way_round_and_no_deeper_than_it_draws() {
        assert!(fits_bed([200.0, 100.0, 50.0], [120.0, 220.0, 60.0]).is_ok());
        assert!(fits_bed([200.0, 100.0, 50.0], [0.0, 0.0, 0.0]).is_ok());
        assert!(fits_bed([230.0, 100.0, 50.0], [220.0, 120.0, 0.0]).unwrap_err().contains("230 x 100 mm across"));
        assert!(fits_bed([200.0, 100.0, 70.0], [220.0, 120.0, 60.0]).unwrap_err().contains("70 mm tall"));
    }
}
