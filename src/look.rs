//! A close look at the undercuts another plugin found on a part (#16): does anything really hold a
//! half of this mold on its cavity there, at the parting it uses?
//!
//! Only a face that looks the wrong way can hold a half: down above the parting, or up below it. So
//! only those triangles are looked at, in columns a small fixed distance apart whatever the part's
//! size ([`PITCH`]): a snap bead half a millimetre wide is found on a part of 300 mm as on one of 30.
//! The columns that trap mold are put together into places, and each place goes to the finding it
//! belongs to. What is not seen is never taken for "not there" without [`Look::sees`], the width
//! that could be missed. No host calls: tested natively.

use crate::mesh::{Columns, Mesh, cross, dot, sub};
use crate::parting::Outline;
use crate::plan::Bounds;
use std::collections::hash_map::Entry;
use std::hash::{BuildHasherDefault, Hasher};

/// How far apart the columns are, mm, unless that would take more than [`WORK`].
const PITCH: f64 = 0.05;
/// About the most work of all the looks of a run, in triangles tried: SolidCraft stops a run that takes
/// more than the `fuel` in plugin.json, and a check must never stop a mold. A part that needs more is
/// looked at in columns further apart ([`Look::sees`]).
const WORK: f64 = 22_000_000.0;
/// What a column takes besides the triangles over it, in the same measure. (It also keeps the columns
/// under some 220,000, which fit the `memory_mib` in plugin.json with room for the rest.)
const COLUMN: f64 = 100.0;
/// The least side of a block that is looked at first as a whole, mm, and about the most blocks.
const BLOCK: f64 = 0.4;
const BLOCKS: f64 = 20_000.0;
/// Columns side by side, both ways, that make a place: one alone may be an edge.
const LEAST: usize = 2;
/// A face steeper than this (the cosine of its angle to level) may only seem to look the wrong way, by
/// the facets of the mesh.
const STEEP: f64 = 0.5;

/// The parting at a place: its height, and the lowest and highest it can really be there.
pub type Height = (f64, f64, f64);

/// The parting a look is against.
pub trait Parting {
    fn range(&self, u: f64, v: f64) -> Height;
    fn at(&self, u: f64, v: f64) -> f64 {
        self.range(u, v).0
    }
}

impl<F: Fn(f64, f64) -> Height> Parting for F {
    fn range(&self, u: f64, v: f64) -> Height {
        self(u, v)
    }
}

impl Parting for &Outline {
    fn range(&self, u: f64, v: f64) -> Height {
        self.range_at(u, v)
    }
    fn at(&self, u: f64, v: f64) -> f64 {
        self.height_at(u, v)
    }
}

/// How the mold is looked at.
#[derive(Clone, Copy, Debug)]
pub struct Closeness {
    /// Mold trapped less deep than this, mm along the pull, is taken for rounding.
    pub least: f64,
    /// The mesh can be this far off the part's curved faces, mm.
    pub sag: f64,
    /// The lowest and highest the parting goes.
    pub span: (f64, f64),
    /// Whether the parting is known everywhere, not only on its rays.
    pub known: bool,
    /// How many looks the run may make: they share [`WORK`].
    pub looks: usize,
}

impl Closeness {
    /// A flat parting, known exactly.
    pub fn flat(h: f64, sag: f64) -> Self {
        Closeness { least: 0.05, sag, span: (h, h), known: true, looks: 1 }
    }

    /// One that follows the outline: known on its rays, worked out between them.
    pub fn following((low, high): (f64, f64), sag: f64) -> Self {
        let slack = (high - low) / 2.0;
        Closeness { least: 0.3, sag, span: (low - slack, high + slack), known: false, looks: 1 }
    }

    /// One of so many looks in a run.
    pub fn one_of(self, looks: usize) -> Self {
        Closeness { looks: looks.max(1), ..self }
    }
}

/// What is at one finding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// Something holds a half.
    Held,
    /// Something would hold at the height worked out for a parting that follows the outline, which is known
    /// only on its rays. A tilted rod 43 mm long has such strips up to about 0.5 mm wide beside the rim,
    /// where the halves themselves share next to nothing; a clip between two rays really holds.
    Unsure,
    /// Something holds, but a side action takes it out.
    Freed,
    /// Nothing seen.
    Free,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// For each finding asked about.
    pub places: Vec<Place>,
    /// How wide what holds there is, mm: the largest square in it, 0 where nothing does.
    pub wide: Vec<f64>,
    /// Whether a side action takes out some of what would hold there.
    pub slid: Vec<bool>,
    /// A hook narrower than this (mm) may be missed.
    pub sees: f64,
}

impl Look {
    /// Whether what is [`Place::Unsure`] at finding `i` is only the rounding of a parting that follows the
    /// outline: narrow, and little of what a `flat` parting holds there. (Rays 15 degrees apart on that
    /// tilted rod leave 0.85 mm of 2.35; a clip between two rays is as wide against both.)
    pub fn only_rounding(&self, flat: &Look, i: usize) -> bool {
        self.wide[i] <= 1.0 && flat.places[i] == Place::Held && flat.wide[i] >= 2.0 * self.wide[i]
    }
}

/// Mold shut in between two heights of a column.
pub type Gap = (f64, f64);

/// The mold a half traps in a column whose material is `runs`, against a parting at `h`: for the top
/// half, or for the bottom one.
fn gaps(runs: &[Gap], h: f64, top: bool, least: f64) -> Vec<Gap> {
    let mut out = Vec::new();
    let mut edge = h;
    if top {
        for &(a, b) in runs.iter().filter(|r| r.1 > h + 1e-3) {
            if a - edge >= least {
                out.push((edge, a));
            }
            edge = b;
        }
    } else {
        for &(a, b) in runs.iter().rev().filter(|r| r.0 < h - 1e-3) {
            if edge - b >= least {
                out.push((b, edge));
            }
            edge = a;
        }
    }
    out
}

/// A column that traps mold.
#[derive(Clone, Copy)]
struct Trap {
    /// (There are many: small.)
    w: (f32, f32),
    /// Whatever the parting's height: it is known, or the mold is shut in between two layers of the part.
    sure: bool,
    /// Only faces so steep that the mesh's facets may do it.
    steep: bool,
    freed: bool,
}

type Key = (i32, i32);
type Map<T> = std::collections::HashMap<Key, T, BuildHasherDefault<Quick>>;

/// A quick hash for a [`Key`]: the standard one takes a good part of a look's work.
#[derive(Default)]
struct Quick(u64);

impl Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_i32(b as i32);
        }
    }
    fn write_i32(&mut self, x: i32) {
        self.0 = (self.0.rotate_left(5) ^ x as u32 as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

/// Asks the halves as they are cut: which of the points given, on the cavity, lie in the top half (true) or
/// the bottom one. None if they can't be asked.
pub type Cut<'a> = dyn Fn(bool, &[[f64; 3]]) -> Option<Vec<bool>> + 'a;

/// The most points SolidCraft takes in one question, the most questions for a half, and the least and most
/// points for a piece of trapped columns.
const POINTS: usize = 256;
const QUESTIONS: usize = 4;
const EACH: (usize, usize) = (16, 64);

/// Looks at the cavity `local` inside the box `within`, with the parting `height` at (u, v), for each
/// finding `at` (where its middle is, in the same coordinates; None if it did not say). `freed` tells
/// whether a side action takes out the mold at (u, v) between two heights.
pub fn look(local: &Mesh, within: &Bounds, height: impl Parting, close: Closeness, at: &[Option<[f64; 3]>], freed: &dyn Fn(f64, f64, Gap) -> bool, cut: &Cut) -> Look {
    let columns = Columns::new(local);
    let faces = wrong_way(local, &columns, within, close.span);
    // Roughly first, to leave out the parts of a face that look the right way after all: a roof under a
    // parting that runs in its middle.
    let rough = (faces.iter().map(|f| f.area).sum::<f64>() / BLOCKS).sqrt().max(BLOCK);
    let mut blocks: Map<bool> = Map::default();
    let mut partings: Map<(f64, f64)> = Map::default();
    let mut work = 0.0;
    for f in &faces {
        f.each(within, rough, rough / 2.0, None, |key, u, v| {
            let range = *partings.entry(key).or_insert_with(|| around(&height, u, v, rough));
            let block = blocks.entry(key).or_insert(false);
            if !*block && f.may_hold(u, v, rough, range, close.least) {
                *block = true;
                work += COLUMN + columns.crowd(u, v) as f64;
            }
        });
    }
    let pitch = (work * rough * rough * close.looks as f64 / WORK).sqrt().max(PITCH);
    let sees = ((LEAST + 1) as f64 * pitch).max(close.sag);
    let mut found = Look { places: vec![Place::Free; at.len()], wide: vec![0.0; at.len()], slid: vec![false; at.len()], sees };
    let mut astray = (Place::Free, 0.0);
    // Each column once, for the top half and for the bottom one.
    let mut traps: Map<[Option<Trap>; 2]> = Map::default();
    for f in &faces {
        f.each(within, rough, rough / 2.0, None, |block, _, _| {
            if blocks.get(&block) != Some(&true) {
                return;
            }
            // (Each block's parting counts all it can be there; a column's is the height itself.)
            f.each(within, pitch, 0.0, Some((block, rough)), |key, u, v| match traps.entry(key) {
                Entry::Occupied(mut e) => e.get_mut().iter_mut().flatten().for_each(|t| t.steep &= f.steep),
                Entry::Vacant(e) => {
                    e.insert(trapped(&columns.runs(u, v), height.at(u, v), close, f.steep, &|g| freed(u, v, g)));
                }
            });
        });
    }
    for half in 0..2 {
        let traps: Map<Trap> = traps.iter().filter_map(|(&k, t)| t[half].map(|t| (k, t))).collect();
        let mut places: Vec<(Vec<Key>, Place)> = pieces(&traps).into_iter().map(|p| (judge(&p, &traps, pitch, close), p)).map(|(what, p)| (p, what)).collect();
        settle(&mut places, &traps, within, pitch, half == 0, freed, cut);
        for (piece, what) in places {
            if what != Place::Free {
                let lost = give(&piece, &traps, within, pitch, at, what, &mut found);
                astray = (worse(astray.0, lost.0), lost.1.max(astray.1));
            }
        }
    }
    // What belongs to no finding is never lost: what surely holds may be any of them. What only the
    // rounding of the parting may do (in the corners of a box) is not what a finding with a place of its
    // own is about.
    for (place, wide) in found.places.iter_mut().zip(&mut found.wide) {
        if astray.0 == Place::Held || *place == Place::Free {
            (*place, *wide) = (worse(*place, astray.0), wide.max(astray.1));
        }
    }
    found
}

/// What a column whose material is `runs` traps against a parting at `h`: of the top half, and of the bottom.
fn trapped(runs: &[Gap], h: f64, close: Closeness, steep: bool, freed: &dyn Fn(Gap) -> bool) -> [Option<Trap>; 2] {
    let both = [true, false].map(|top| gaps(runs, h, top, close.least));
    let sure = close.known || runs.windows(2).any(|r| r[1].0 - r[0].1 >= close.least);
    // Mold shut in between two layers holds one half or the other: where the parting is not known, it is
    // counted once, for the half that has more of it. (Else a speck of the other half's, at the end of a
    // bead, would seem a place of its own.)
    let [top, bottom] = [0, 1].map(|i| both[i].iter().map(|g| g.1 - g.0).sum::<f64>());
    let once = sure && !close.known;
    let counts = [!once || top >= bottom, !once || top < bottom];
    [0, 1].map(|i| {
        let (a, b) = (both[i].first().filter(|_| counts[i])?, both[i].last()?);
        Some(Trap { w: (a.0.min(b.0) as f32, a.1.max(b.1) as f32), sure, steep, freed: both[i].iter().all(|&g| freed(g)) })
    })
}

/// The worse of two.
fn worse(a: Place, b: Place) -> Place {
    let rank = |p: Place| [Place::Free, Place::Freed, Place::Unsure, Place::Held].iter().position(|&x| x == p);
    if rank(b) > rank(a) { b } else { a }
}

/// Asks the half as it is cut about the pieces it may hold. One that is all in the other half holds nothing:
/// the parting really runs on the other side of it, or a side action has it (`freed`), and that one costs money.
fn settle(places: &mut [(Vec<Key>, Place)], traps: &Map<Trap>, within: &Bounds, pitch: f64, top: bool, freed: &dyn Fn(f64, f64, Gap) -> bool, cut: &Cut) {
    let mut unsure: Vec<&mut (Vec<Key>, Place)> = places.iter_mut().filter(|p| p.1 == Place::Unsure).collect();
    if unsure.is_empty() {
        return;
    }
    unsure.sort_by_key(|p| std::cmp::Reverse(p.0.len()));
    let per = (QUESTIONS * POINTS / unsure.len()).clamp(EACH.0, EACH.1);
    unsure.truncate(QUESTIONS * POINTS / per);
    let mut asked = Vec::new();
    for (i, (piece, _)) in unsure.iter().enumerate() {
        let holds = |k: Key| traps.get(&k).is_some_and(|t| !t.freed);
        let open: Vec<Key> = piece.iter().copied().filter(|&k| holds(k)).collect();
        // Clear of its edge, if it is wide enough: a film there, thinner than a look sees, is no hook.
        let clear: Vec<Key> = open.iter().copied().filter(|k| (-1..=1).all(|a| (-1..=1).all(|b| holds((k.0 + a, k.1 + b))))).collect();
        let from = if clear.is_empty() { open } else { clear };
        for k in from.iter().step_by(from.len().div_ceil(per)) {
            // Just beside the face that holds: a parting that passes this side of it leaves the rest free too.
            let ((u, v), w) = (middle(within, pitch, *k), traps[k].w);
            let (low, high) = (w.0 as f64, w.1 as f64);
            let off = ((high - low) / 4.0).min(0.3);
            asked.push((i, [u, v, if top { high - off } else { low + off }]));
        }
    }
    // A piece is settled only if all its points were answered, and none of them is in the half.
    let mut holds = vec![false; unsure.len()];
    for part in asked.chunks(POINTS) {
        let points: Vec<[f64; 3]> = part.iter().map(|a| a.1).collect();
        let there = cut(top, &points).filter(|r| r.len() == points.len());
        for (j, (i, _)) in part.iter().enumerate() {
            holds[*i] |= there.as_ref().is_none_or(|t| t[j]);
        }
    }
    // The halves are asked after the side actions are cut out of them, so a point in neither may be in one of
    // those, also where it does not take all that the column would trap.
    let mut slid = vec![false; unsure.len()];
    for &(i, [u, v, w]) in &asked {
        slid[i] = slid[i] || freed(u, v, (w - 0.05, w + 0.05));
    }
    for ((piece, _), slid) in unsure.into_iter().zip(holds).zip(slid).filter(|((_, holds), _)| !holds) {
        piece.1 = if slid || piece.0.iter().any(|k| traps[k].freed) { Place::Freed } else { Place::Free };
    }
}

/// The lowest and highest the parting can be in a block of side `size` round (u, v), with as much again
/// as it changes there to spare.
fn around(height: &impl Parting, u: f64, v: f64, size: f64) -> (f64, f64) {
    let half = size / 2.0;
    let (low, high) = [(0.0, 0.0), (-half, -half), (half, half), (-half, half), (half, -half)]
        .into_iter()
        .map(|(du, dv)| height.range(u + du, v + dv))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), h| (a.min(h.1), b.max(h.2)));
    (2.0 * low - high, 2.0 * high - low)
}

/// What a connected piece of trapped columns is.
fn judge(piece: &[Key], traps: &Map<Trap>, pitch: f64, close: Closeness) -> Place {
    let across = |which: &dyn Fn(&Trap) -> bool| widest(piece, |k| traps.get(&k).is_some_and(which));
    let wider = |cells: usize, mm: f64| cells >= LEAST && cells as f64 * pitch > mm;
    if wider(across(&|t| !t.freed && t.sure && !t.steep), 0.0) || wider(across(&|t| !t.freed && t.sure), close.sag) {
        Place::Held
    } else if wider(across(&|t| !t.freed && !t.sure), close.sag) {
        Place::Unsure
    } else if wider(across(&|t| t.freed), 0.0) {
        Place::Freed
    } else {
        Place::Free
    }
}

/// Gives a piece to the findings it belongs to: those whose middle is about in it. If it belongs to none,
/// what it is and how wide.
fn give(piece: &[Key], traps: &Map<Trap>, within: &Bounds, pitch: f64, at: &[Option<[f64; 3]>], what: Place, found: &mut Look) -> (Place, f64) {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    let mut near = vec![f64::INFINITY; at.len()];
    for k in piece {
        let (u, v) = middle(within, pitch, *k);
        let w = (traps[k].w.0 as f64, traps[k].w.1 as f64);
        for (i, (a, b)) in [(u, u), (v, v), w].into_iter().enumerate() {
            lo[i] = lo[i].min(a);
            hi[i] = hi[i].max(b);
        }
        for (d, p) in near.iter_mut().zip(at) {
            let off = p.map_or([0.0; 3], |p| [p[0] - u, p[1] - v, p[2] - p[2].clamp(w.0, w.1)]);
            *d = d.min(dot(off, off).sqrt());
        }
    }
    let across = sub(hi, lo);
    // The middle of a ring is half its size from it.
    let reach = 1.0 + 0.6 * dot(across, across).sqrt();
    let wide = widest(piece, |k| !traps[&k].freed) as f64 * pitch;
    if near.iter().all(|&d| d > reach) {
        return (what, wide);
    }
    let slid = widest(piece, |k| traps[&k].freed) >= LEAST;
    for (i, _) in near.iter().enumerate().filter(|(_, d)| **d <= reach) {
        found.slid[i] |= slid;
        found.wide[i] = found.wide[i].max(wide);
        found.places[i] = worse(found.places[i], what);
    }
    (Place::Free, 0.0)
}

/// The middle of a column. A little off the box's own edges, so columns do not run along walls.
fn middle(within: &Bounds, pitch: f64, (i, j): Key) -> (f64, f64) {
    (within.min[0] + (i as f64 + 0.437) * pitch, within.min[1] + (j as f64 + 0.391) * pitch)
}

/// The column or block that (u, v) is in.
fn over(within: &Bounds, pitch: f64, u: f64, v: f64) -> Key {
    (((u - within.min[0]) / pitch - 0.437).round() as i32, ((v - within.min[1]) / pitch - 0.391).round() as i32)
}

/// The side of the largest square of columns for which `which` holds.
fn widest(piece: &[Key], which: impl Fn(Key) -> bool) -> usize {
    // `piece` is sorted, so the three before a column are done when it comes.
    let mut side: Map<usize> = Map::default();
    let mut most = 0;
    for &(i, j) in piece.iter().filter(|k| which(**k)) {
        let before = |k: Key| side.get(&k).copied().unwrap_or(0);
        let s = 1 + before((i - 1, j)).min(before((i, j - 1))).min(before((i - 1, j - 1)));
        most = most.max(s);
        side.insert((i, j), s);
    }
    most
}

/// The connected pieces of the trapped columns, each sorted.
fn pieces(traps: &Map<Trap>) -> Vec<Vec<Key>> {
    let mut left: Vec<Key> = traps.keys().copied().collect();
    left.sort_unstable();
    let mut seen: Map<()> = Map::default();
    let mut out = Vec::new();
    for first in left {
        if seen.insert(first, ()).is_some() {
            continue;
        }
        let mut piece = vec![first];
        let mut next = 0;
        while next < piece.len() {
            let (i, j) = piece[next];
            next += 1;
            for k in (-1..=1).flat_map(|a| (-1..=1).map(move |b| (i + a, j + b))) {
                if traps.contains_key(&k) && seen.insert(k, ()).is_none() {
                    piece.push(k);
                }
            }
        }
        piece.sort_unstable();
        out.push(piece);
    }
    out
}

/// A triangle that may hold a half.
struct Face {
    points: [[f64; 3]; 3],
    /// Seen along the pull, mm².
    area: f64,
    steep: bool,
    /// It surely looks up, or down.
    up: bool,
    down: bool,
}

impl Face {
    /// Whether any of it in the block of side `size` round (u, v) can hold a half on a parting between two
    /// heights.
    fn may_hold(&self, u: f64, v: f64, size: f64, (low, high): (f64, f64), least: f64) -> bool {
        let [a, b, c] = self.points;
        let n = cross(sub(b, a), sub(c, a));
        let w = a[2] - ((u - a[0]) * n[0] + (v - a[1]) * n[1]) / n[2];
        let change = (n[0].abs() + n[1].abs()) / n[2].abs() * size / 2.0;
        let (bottom, top) = (a[2].min(b[2]).min(c[2]).max(w - change), a[2].max(b[2]).max(c[2]).min(w + change));
        (!self.up && top >= low + least) || (!self.down && bottom <= high - least)
    }

    /// Each column over it, or every block it reaches into, with `half` the side of a block. With `inside`,
    /// only the columns of that block, of that side.
    fn each(&self, within: &Bounds, pitch: f64, half: f64, inside: Option<(Key, f64)>, mut found: impl FnMut(Key, f64, f64)) {
        let cells = |lo: f64, hi: f64, axis: usize, off: f64| {
            let at = |x: f64| (x - within.min[axis]) / pitch - off;
            let last = (within.size(axis) / pitch).ceil();
            let (mut first, mut end) = (at(lo - half).ceil().max(-1.0), at(hi + half).floor().min(last));
            if let Some((block, side)) = inside {
                // One more either way: `over` says which are really in it.
                let from = ([block.0, block.1][axis] as f64 + off - 0.5) * side / pitch - off;
                (first, end) = (first.max(from.floor()), end.min((from + side / pitch).ceil()));
            }
            (first as i32, end as i32)
        };
        let p = &self.points;
        let (lo, hi) = p.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p[0]), b.max(p[0])));
        let (i0, i1) = cells(lo, hi, 0, 0.437);
        for i in i0..=i1 {
            let u = middle(within, pitch, (i, 0)).0;
            // Where the triangle starts and ends along v at this u.
            let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
            for (p, q) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
                let (p, q) = if p[0] <= q[0] { (p, q) } else { (q, p) };
                if q[0] < u - half || p[0] > u + half {
                    continue;
                }
                for u in [u - half, u + half] {
                    let v = if q[0] > p[0] { p[1] + (u.clamp(p[0], q[0]) - p[0]) / (q[0] - p[0]) * (q[1] - p[1]) } else { p[1] };
                    (a, b) = (a.min(v), b.max(v));
                }
                if q[0] <= p[0] {
                    (a, b) = (a.min(q[1]), b.max(q[1]));
                }
            }
            if a <= b {
                let (j0, j1) = cells(a, b, 1, 0.391);
                for j in j0..=j1 {
                    let (u, v) = middle(within, pitch, (i, j));
                    if inside.is_none_or(|(block, side)| over(within, side, u, v) == block) {
                        found((i, j), u, v);
                    }
                }
            }
        }
    }
}

/// The triangles that look the wrong way for a parting between the heights `span`.
fn wrong_way(local: &Mesh, columns: &Columns, within: &Bounds, span: (f64, f64)) -> Vec<Face> {
    let faces = local.triangles.iter().filter_map(|t| {
        let points = t.map(|i| local.points[i]);
        let n = cross(sub(points[1], points[0]), sub(points[2], points[0]));
        let (area, whole) = (n[2].abs() / 2.0, dot(n, n).sqrt() / 2.0);
        if area < 1e-9 {
            return None;
        }
        let reach = |i: usize| points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p[i]), b.max(p[i])));
        if (0..2).any(|i| reach(i).1 < within.min[i] || reach(i).0 > within.max[i]) {
            return None;
        }
        // Which way it looks, by the material at its middle, not by the order of its corners. One that is
        // no end of the material there (inside an insert) may still be elsewhere.
        let mid = [0, 1, 2].map(|i| points.iter().map(|p| p[i]).sum::<f64>() / 3.0);
        let runs = columns.runs(mid[0], mid[1]);
        let up = runs.iter().any(|r| (r.1 - mid[2]).abs() < 1e-5);
        let down = runs.iter().any(|r| (r.0 - mid[2]).abs() < 1e-5);
        let (low, high) = reach(2);
        let harmless = (up && !down && low >= span.1 - 1e-6) || (down && !up && high <= span.0 + 1e-6);
        (!harmless).then_some(Face { points, area, steep: area < STEEP * whole, up: up && !down, down: down && !up })
    });
    faces.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;
    use crate::parting;

    fn none(_: f64, _: f64, _: Gap) -> bool {
        false
    }

    /// Without halves to ask.
    fn look(local: &Mesh, within: &Bounds, height: impl Parting, close: Closeness, at: &[Option<[f64; 3]>], freed: &dyn Fn(f64, f64, Gap) -> bool) -> Look {
        super::look(local, within, height, close, at, freed, &|_, _| None)
    }

    fn bounds(m: &Mesh) -> Bounds {
        let (min, max) = m.bounds();
        Bounds { min, max }
    }

    /// With a flat parting at `h`, one finding at `at`.
    fn flat(m: &Mesh, h: f64, at: [f64; 3]) -> Place {
        let l = look(m, &bounds(m), |_, _| (h, h, h), Closeness::flat(h, 0.05), &[Some(at)], &none);
        assert!(l.places[0] != Place::Free || l.sees < 0.35, "{l:?}");
        l.places[0]
    }

    /// A lid open at 0: walls and a roof 2 mm thick, and a bead `deep` along the inside of the +v wall.
    fn lid(size: [f64; 3], deep: f64, long: f64) -> Mesh {
        let [x, y, z] = size;
        let mut m = vec![
            cuboid([0.0, 0.0, z - 2.0], [x, y, z]),
            cuboid([0.0, 0.0, 0.0], [2.0, y, z - 2.0]),
            cuboid([x - 2.0, 0.0, 0.0], [x, y, z - 2.0]),
            cuboid([2.0, 0.0, 0.0], [x - 2.0, 2.0, z - 2.0]),
            cuboid([2.0, y - 2.0, 0.0], [x - 2.0, y, z - 2.0]),
        ];
        if deep > 0.0 {
            m.push(cuboid([(x - long) / 2.0, y - 2.0 - deep, 1.0], [(x + long) / 2.0, y - 2.0, 2.5]));
        }
        Mesh::merged(&m)
    }

    #[test]
    fn a_small_bead_is_seen_whatever_the_size_of_the_part() {
        for (size, long) in [([60.0, 40.0, 15.0], 30.0), ([160.0, 100.0, 30.0], 80.0), ([400.0, 300.0, 30.0], 30.0)] {
            for deep in [0.2, 0.3, 0.5, 0.8, 1.0] {
                let at = [size[0] / 2.0, size[1] - 2.0 - deep / 2.0, 2.5];
                let (m, h) = (lid(size, deep, long), size[2] - 1.0);
                let l = look(&m, &bounds(&m), |_, _| (h, h, h), Closeness::flat(h, 0.05), &[Some(at)], &none);
                // On the largest a bead may be narrower than it can see, and then it says so.
                assert!(l.places[0] == Place::Held || l.sees > deep && size[0] > 300.0, "{size:?} {deep}: {l:?}");
            }
            let (m, h) = (lid(size, 0.0, long), size[2] - 1.0);
            assert_eq!(look(&m, &bounds(&m), |_, _| (h, h, h), Closeness::flat(h, 0.05), &[None], &none).places[0], Place::Free, "{size:?}");
        }
    }

    #[test]
    fn a_small_bead_is_seen_against_a_parting_that_follows_the_outline() {
        for (size, long) in [([60.0, 40.0, 15.0], 30.0), ([160.0, 100.0, 30.0], 80.0)] {
            for walls in [parting::Walls::Middle, parting::Walls::Top, parting::Walls::Bottom] {
                for deep in [0.0, 0.3, 0.5, 0.8] {
                    let m = lid(size, deep, long);
                    let line = Outline::follow(&m, 36, 8, walls).unwrap();
                    let close = Closeness::following(line.span(), 0.05);
                    let at = [Some([size[0] / 2.0, size[1] - 2.0 - deep / 2.0, 2.5])];
                    let l = look(&m, &bounds(&m), &line, close, &at, &none);
                    assert_eq!(l.places[0] == Place::Held, deep > 0.0, "{size:?} {walls:?} {deep}: {l:?}");
                }
            }
        }
    }

    #[test]
    fn what_a_side_action_has_costs_money_even_if_it_takes_not_all_of_the_column() {
        // A clip outside a box, 4 mm over its rim, and a parting that is known only roughly.
        let m = Mesh::merged(&[cuboid([0.0; 3], [60.0, 40.0, 20.0]), cuboid([27.0, -1.0, 4.0], [33.0, 0.0, 6.0])]);
        let close = Closeness::following((0.0, 0.0), 0.05);
        let at = [Some([30.0, -0.5, 4.0])];
        let seen = |freed: &dyn Fn(f64, f64, Gap) -> bool, inside: bool| super::look(&m, &bounds(&m), |_, _| (0.0, 0.0, 0.0), close, &at, freed, &|_, p| Some(vec![inside; p.len()])).places[0];
        // The slide starts 1 mm over the parting: it frees no whole column, but it has the mold under the clip.
        let slide = |u: f64, v: f64, (a, b): Gap| (26.0..=34.0).contains(&u) && v < 0.0 && a >= 1.0 && b <= 7.0;
        assert_eq!(seen(&slide, false), Place::Freed);
        // In neither insert and in no slide: nothing there. In an insert: not settled.
        assert_eq!(seen(&none, false), Place::Free);
        assert_eq!(seen(&slide, true), Place::Unsure);
        // A slide somewhere else has nothing to do with it.
        assert_eq!(seen(&|u, v, g| slide(u + 11.0, v, g), false), Place::Free);
    }

    #[test]
    fn a_shallow_slab_is_seen() {
        // A 100 mm tower on a mark 0.6 mm high, parted at the mark's underside: the top half has a
        // 0.6 mm slab under the whole tower.
        let m = Mesh::merged(&[cuboid([0.0, 0.0, 0.6], [60.0, 60.0, 100.6]), cuboid([24.0, 28.0, 0.0], [36.0, 32.0, 0.6])]);
        assert_eq!(flat(&m, 0.0, [30.0, 30.0, 0.6]), Place::Held);
        // Free with the parting at the tower's own base.
        assert_eq!(flat(&m, 0.6, [30.0, 30.0, 0.6]), Place::Free);
    }

    #[test]
    fn a_hook_holds_either_way_up_unless_the_parting_steps_to_it() {
        let hook = |z: f64| Mesh::merged(&[cuboid([0.0; 3], [50.0, 50.0, 20.0]), cuboid([50.0, 20.0, z], [50.4, 30.0, z + 2.0])]);
        assert_eq!(flat(&hook(15.0), 0.0, [50.2, 25.0, 15.0]), Place::Held);
        assert_eq!(flat(&hook(3.0), 20.0, [50.2, 25.0, 5.0]), Place::Held);
        assert_eq!(flat(&hook(15.0), 16.0, [50.2, 25.0, 15.0]), Place::Free);
        let steps = |u: f64, _: f64| if u > 50.0 { (15.0, 15.0, 15.0) } else { (0.0, 0.0, 0.0) };
        let close = Closeness { span: (0.0, 15.0), ..Closeness::flat(0.0, 0.05) };
        assert_eq!(look(&hook(15.0), &bounds(&hook(15.0)), steps, close, &[None], &none).places, [Place::Free]);
        // Another part's undercut is not this one's.
        let post = Bounds { min: [0.0; 3], max: [49.0, 50.0, 20.0] };
        assert_eq!(look(&hook(15.0), &post, |_, _| (0.0, 0.0, 0.0), Closeness::flat(0.0, 0.05), &[None], &none).places, [Place::Free]);
    }

    #[test]
    fn each_place_goes_to_its_own_finding_and_none_is_lost() {
        // Two hooks at the ends of a post, the one at +u taken out by a side action.
        let m = Mesh::merged(&[cuboid([0.0; 3], [50.0, 50.0, 20.0]), cuboid([50.0, 20.0, 15.0], [51.0, 30.0, 17.0]), cuboid([-0.5, 20.0, 15.0], [0.0, 30.0, 17.0])]);
        let slide = |u: f64, _: f64, _: Gap| u > 49.0;
        let see = |at: &[Option<[f64; 3]>], freed: &dyn Fn(f64, f64, Gap) -> bool| look(&m, &bounds(&m), |_, _| (0.0, 0.0, 0.0), Closeness::flat(0.0, 0.05), at, freed).places;
        let (right, left, neither) = (Some([50.5, 25.0, 15.0]), Some([-0.2, 25.0, 15.0]), Some([25.0, 25.0, 0.0]));
        assert_eq!(see(&[right, left], &slide), [Place::Freed, Place::Held]);
        assert_eq!(see(&[right, left, neither], &slide), [Place::Freed, Place::Held, Place::Free]);
        // A finding that is at neither: the hooks are not lost.
        assert_eq!(see(&[neither], &slide), [Place::Held]);
        assert_eq!(see(&[None], &slide), [Place::Held]);
        assert_eq!(see(&[neither], &|_, _, _| true), [Place::Freed]);
        assert!(see(&[], &none).is_empty());
    }

    #[test]
    fn a_window_that_is_freed_is_not_held_by_the_rounding_in_the_corners() {
        // The box of issue 16, open at the top, a window 10 x 6 in its +v wall. The parting runs in the
        // middle of the walls and drops to the floor inside them, round the corners.
        let m = Mesh::merged(&[
            cuboid([-28.0, -18.0, 0.0], [28.0, 18.0, 2.0]),
            cuboid([-30.0, -20.0, 0.0], [-28.0, 20.0, 20.0]),
            cuboid([28.0, -20.0, 0.0], [30.0, 20.0, 20.0]),
            cuboid([-28.0, -20.0, 0.0], [28.0, -18.0, 20.0]),
            cuboid([-28.0, 18.0, 0.0], [-5.0, 20.0, 20.0]),
            cuboid([5.0, 18.0, 0.0], [28.0, 20.0, 20.0]),
            cuboid([-5.0, 18.0, 0.0], [5.0, 20.0, 8.0]),
            cuboid([-5.0, 18.0, 14.0], [5.0, 20.0, 20.0]),
        ]);
        let slide = |u: f64, v: f64, g: Gap| u.abs() < 5.3 && v > 17.7 && g.0 > 7.7 && g.1 < 14.3;
        let at = [Some([0.0, 19.152, 10.923])];
        for walls in [parting::Walls::Middle, parting::Walls::Top] {
            let line = Outline::follow(&m, 36, 8, walls).unwrap();
            let see = |freed: &dyn Fn(f64, f64, Gap) -> bool| look(&m, &bounds(&m), &line, Closeness::following(line.span(), 0.05), &at, freed).places[0];
            assert_eq!(see(&slide), Place::Freed, "{walls:?}");
            assert_eq!(see(&none), Place::Held, "{walls:?}");
        }
    }

    #[test]
    fn a_freed_hole_is_not_held_by_the_bead_in_the_wall_across_from_it() {
        // A box open at 0 with a hole in its +v wall that a slide takes, and a bead along the -v wall. The
        // parting comes down from the roof in the corners, over the bead's ends.
        let m = Mesh::merged(&[
            cuboid([-30.0, -20.0, 0.0], [-28.0, 20.0, 20.0]),
            cuboid([28.0, -20.0, 0.0], [30.0, 20.0, 20.0]),
            cuboid([-28.0, -20.0, 0.0], [28.0, -18.0, 20.0]),
            cuboid([-28.0, 18.0, 0.0], [-2.5, 20.0, 20.0]),
            cuboid([2.5, 18.0, 0.0], [28.0, 20.0, 20.0]),
            cuboid([-2.5, 18.0, 0.0], [2.5, 20.0, 7.5]),
            cuboid([-2.5, 18.0, 12.5], [2.5, 20.0, 20.0]),
            cuboid([-28.0, -18.0, 18.0], [28.0, 18.0, 20.0]),
            cuboid([-15.0, -18.0, 1.0], [15.0, -17.2, 2.5]),
        ]);
        let slide = |u: f64, v: f64, g: Gap| u.abs() < 3.1 && v > 17.7 && g.0 > 6.9 && g.1 < 13.1;
        let at = [Some([0.0, 18.444, 9.975]), Some([0.112, -17.911, 9.799])];
        for walls in [parting::Walls::Middle, parting::Walls::Top, parting::Walls::Bottom] {
            let line = Outline::follow(&m, 36, 8, walls).unwrap();
            let l = look(&m, &bounds(&m), &line, Closeness::following(line.span(), 0.05), &at, &slide);
            assert_eq!(l.places, [Place::Freed, Place::Held], "{walls:?}");
        }
    }

    #[test]
    fn a_side_action_must_take_all_that_holds_there() {
        // A bead 30 mm long, and a slide over its first 20 mm.
        let m = Mesh::merged(&[cuboid([0.0; 3], [50.0, 50.0, 20.0]), cuboid([50.0, 10.0, 15.0], [50.5, 40.0, 17.0])]);
        let half = |_: f64, v: f64, _: Gap| v < 30.0;
        let see = |freed: &dyn Fn(f64, f64, Gap) -> bool| look(&m, &bounds(&m), |_, _| (0.0, 0.0, 0.0), Closeness::flat(0.0, 0.05), &[Some([50.2, 25.0, 15.0])], freed).places[0];
        assert_eq!(see(&half), Place::Held);
        assert_eq!(see(&|_, _, _| true), Place::Freed);
    }

    /// A rod along u from `-long` to `long`, 2 `r` across, its first corner turned by `by` facets, then
    /// tilted by `degrees`.
    fn rod(r: f64, long: f64, facets: usize, by: f64, degrees: f64) -> Mesh {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut m = Mesh { points: Vec::new(), triangles: Vec::new(), shift: [0.0; 3] };
        let mut add = |along: f64, v: f64, w: f64| m.points.push([along * cos - w * sin, v, along * sin + w * cos]);
        for k in 0..facets {
            let (w, v) = ((k as f64 + by) / facets as f64 * std::f64::consts::TAU).sin_cos();
            add(-long, r * v, r * w);
            add(long, r * v, r * w);
        }
        add(-long, 0.0, 0.0);
        add(long, 0.0, 0.0);
        for k in 0..facets {
            let (p, q) = (2 * k, 2 * ((k + 1) % facets));
            m.triangles.extend([[p, p + 1, q], [q, p + 1, q + 1], [2 * facets, p, q], [2 * facets + 1, q + 1, p + 1]]);
        }
        m
    }

    #[test]
    fn a_round_part_split_through_its_axis_is_free_whatever_its_facets() {
        // From 32 facets on they stand off the round by under 0.05 mm, as the mesh of a small part does.
        for facets in 32..90 {
            let m = rod(10.0, 25.0, facets, 0.37, 0.0);
            assert_eq!(flat(&m, 0.0, [0.0; 3]), Place::Free, "{facets}");
            assert_eq!(flat(&m, 3.0, [0.0; 3]), Place::Held, "{facets}");
        }
    }

    #[test]
    fn the_rounding_of_a_parting_between_its_rays_is_not_called_a_hook() {
        let m = rod(8.0, 20.0, 64, 0.0, 20.0);
        let at = [Some([0.0; 3])];
        for rays in [24, 28, 32, 36] {
            let line = Outline::follow(&m, rays, 8, parting::Walls::Middle).unwrap();
            let l = look(&m, &bounds(&m), &line, Closeness::following(line.span(), 0.05), &at, &none);
            // A flat parting through it does hold, and far wider.
            let f = look(&m, &bounds(&m), |_, _| (0.0, 0.0, 0.0), Closeness::flat(0.0, 0.05), &at, &none);
            assert!(l.places[0] == Place::Unsure && l.only_rounding(&f, 0), "{rays}: {l:?} {f:?}");
        }
    }

    #[test]
    fn a_clip_between_two_rays_is_never_called_free() {
        // Low on the outside of a box, where the parting runs in the middle of the wall.
        let m = Mesh::merged(&[cuboid([0.0; 3], [200.0, 120.0, 30.0]), cuboid([60.0, 120.0, 3.0], [64.0, 121.0, 5.0])]);
        let line = Outline::follow(&m, 36, 8, parting::Walls::Middle).unwrap();
        let at = [Some([62.0, 120.5, 4.0])];
        let l = look(&m, &bounds(&m), &line, Closeness::following(line.span(), 0.05), &at, &none);
        let f = look(&m, &bounds(&m), |_, _| (15.0, 15.0, 15.0), Closeness::flat(15.0, 0.05), &at, &none);
        assert!(l.places[0] == Place::Unsure && f.places[0] == Place::Held && !l.only_rounding(&f, 0), "{l:?} {f:?}");
    }

    #[test]
    fn the_halves_as_cut_settle_what_the_parting_leaves_open() {
        let m = Mesh::merged(&[cuboid([0.0; 3], [200.0, 120.0, 30.0]), cuboid([60.0, 120.0, 3.0], [64.0, 121.0, 5.0])]);
        let line = Outline::follow(&m, 36, 8, parting::Walls::Middle).unwrap();
        let at = [Some([62.0, 120.5, 4.0])];
        let see = |cut: &Cut| super::look(&m, &bounds(&m), &line, Closeness::following(line.span(), 0.05), &at, &none, cut).places[0];
        // The clip is in the bottom half's way.
        let over_clip = |p: &[f64; 3]| (60.0..64.0).contains(&p[0]) && (120.0..121.0).contains(&p[1]) && (5.0..5.5).contains(&p[2]);
        assert_eq!(see(&|top, points| Some(points.iter().map(|p| !top && over_clip(p)).collect())), Place::Unsure);
        assert_eq!(see(&|_, points| Some(vec![false; points.len()])), Place::Free);
        assert_eq!(see(&|_, points| { assert!((8..=POINTS).contains(&points.len())); None }), Place::Unsure);
        // A film along the wall is no hook, whatever is in it.
        let film = |p: &[f64; 3]| p[1] < 120.04;
        assert_eq!(see(&|_, points| Some(points.iter().map(film).collect())), Place::Free);
        // Mold shut in between two layers is in one half or the other: they are not asked.
        let m = lid([60.0, 40.0, 15.0], 0.5, 30.0);
        let line = Outline::follow(&m, 36, 8, parting::Walls::Middle).unwrap();
        let l = super::look(&m, &bounds(&m), &line, Closeness::following(line.span(), 0.05), &[Some([30.0, 37.75, 2.5])], &none, &|_, points| Some(vec![false; points.len()]));
        assert_eq!(l.places[0], Place::Held);
    }

    #[test]
    fn what_a_coarse_mesh_can_hide_is_said() {
        let m = cuboid([0.0; 3], [50.0, 50.0, 20.0]);
        let l = look(&m, &bounds(&m), |_, _| (0.0, 0.0, 0.0), Closeness::flat(0.0, 1.2), &[None], &none);
        assert_eq!((l.places[0], l.sees), (Place::Free, 1.2));
    }
}
