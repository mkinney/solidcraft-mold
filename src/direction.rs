//! Suggestions for how to lay a part in a two-part mold: the opening direction with the least undercut,
//! and the flat base to pour through. Only said in the reply: nothing is turned or changed.
//!
//! Nothing here makes host calls: tested natively.

use crate::mesh::{Columns, Mesh, cross, dot, sub};
use crate::plan::{self, Bounds, Frame};
use crate::survey::Survey;
use serde_json::{Value, json};

/// Columns each way for the widest section: as the casting mold's own survey, so that both part at the same height.
const GRID: usize = 32;

/// Columns that the areas are counted in, and the step between them one way for each step the other: a lattice
/// as even as a grid, but with every column at a u and a v of its own, so that no row of grooves or plates falls
/// between them or on all of them at once. (4096 over the golden ratio is 2531.5.)
const COLUMNS: usize = 4096;
const STEP: usize = 2531;

/// The widest gap that is not counted, mm: a sliver of mold that a rounded edge or the facets leave, not one to
/// lock a casting (our choice). It is the same for a part of any length, and what it leaves out is said.
pub const LEAST_GAP: f64 = 0.3;

/// Another direction is suggested when it has less than this share of the chosen one's undercut. Our
/// choice: a smaller difference may be only the grid.
const LESS: f64 = 0.9;

/// How far a triangle's plane may be off its base's, mm, and how far its normal may lean (a cosine: 0.8°).
const FLAT: f64 = 0.01;
const LEVEL: f64 = 0.9999;

/// The most flat faces looked at, largest first.
const MOST: usize = 64;

/// What opening along one axis would lock, parted flat where the part is widest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tried {
    pub frame: Frame,
    /// Where it is parted.
    height: f64,
    /// The part's area seen along the axis, and how much of it has mold locked over or under it, mm².
    pub seen: f64,
    pub locked: f64,
    /// How much of it has mold there only in gaps up to [`LEAST_GAP`], mm²: not looked at any closer.
    pub thin: f64,
}

impl Tried {
    /// `local` and `bounds` are in the frame's coordinates.
    pub fn new(frame: Frame, local: &Mesh, bounds: Bounds, heights: usize) -> Tried {
        let h = Survey::new(local, bounds, GRID).widest(heights);
        let columns = Columns::new(local);
        let (mut seen, mut locked, mut thin) = (0, 0, 0);
        for i in 0..COLUMNS {
            let at = |k: usize, axis: usize| bounds.min[axis] + (k as f64 + 0.5) / COLUMNS as f64 * bounds.size(axis);
            let runs = columns.runs(at(i, 0), at(i * STEP % COLUMNS, 1));
            seen += !runs.is_empty() as usize;
            match shut_in(&runs, h) {
                gap if gap > LEAST_GAP => locked += 1,
                // (The parting is within `LEVEL` of the part's own face.)
                gap if gap > 1.1 * plan::LEVEL => thin += 1,
                _ => {}
            }
        }
        let cell = bounds.size(0) * bounds.size(1) / COLUMNS as f64;
        Tried { frame, height: h, seen: seen as f64 * cell, locked: locked as f64 * cell, thin: thin as f64 * cell }
    }

    fn share(&self) -> f64 {
        if self.seen > 0.0 { 100.0 * self.locked / self.seen } else { 0.0 }
    }

    /// The most that can lock: what was not looked at as well.
    fn most(&self) -> f64 {
        self.locked + self.thin
    }
}

/// The widest gap in a column that mold is shut into, parted at `h`: between two runs of material on one side of
/// the parting, or between it and the first of them.
fn shut_in(runs: &[(f64, f64)], h: f64) -> f64 {
    let above = runs.iter().filter(|r| r.1 > h).fold((0.0_f64, h), |(gap, from), r| (gap.max(r.0 - from), r.1));
    let below = runs.iter().rev().filter(|r| r.0 < h).fold((0.0_f64, h), |(gap, from), r| (gap.max(from - r.1), r.0));
    above.0.max(below.0)
}

/// The directions for the reply, with the numbers of each; and what to suggest, if the part would lock
/// clearly less along another than along the `chosen` one. What was not looked at counts as locked there.
pub fn suggest(tried: &[Tried], chosen: Frame) -> (Value, Option<String>) {
    let list: Vec<Value> = tried
        .iter()
        .map(|t| json!({"opens_along": t.frame.axis_name(), "undercut_mm2": plan::round(t.locked), "undercut_percent": plan::round(t.share()), "not_looked_at_mm2": plan::round(t.thin)}))
        .collect();
    let now = tried.iter().find(|t| t.frame == chosen);
    let least = tried.iter().map(Tried::most).fold(f64::INFINITY, f64::min);
    let better: Vec<&Tried> = match now {
        Some(now) if least < LESS * now.locked => tried.iter().filter(|t| t.most() <= least).collect(),
        _ => Vec::new(),
    };
    let names: Vec<&str> = better.iter().map(|t| t.frame.axis_name()).collect();
    let note = (!better.is_empty()).then(|| {
        let each = tried.iter().map(|t| format!("{} {:.0} mm² ({:.0}% of what is seen from there)", t.frame.axis_name(), t.locked, t.share()));
        let thin: Vec<String> = tried.iter().filter(|t| t.thin >= 0.5).map(|t| format!("{} {:.0} mm²", t.frame.axis_name(), t.thin)).collect();
        let thin = if thin.is_empty() { String::new() } else { format!(". Gaps up to {LEAST_GAP} mm were not looked at: {}", thin.join(", ")) };
        format!(
            "opening along {} would lock less: undercut, each parted flat at the part's widest: {}{thin}. Set Opens along to try it; nothing was changed",
            names.join(" or "),
            each.collect::<Vec<_>>().join(", ")
        )
    });
    (json!({"tried": list, "least": if names.is_empty() { Value::Null } else { json!(names) }}), note)
}

/// A flat face that the whole part lies behind, as it would stand on a table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Base {
    pub area: f64,
    /// Outward.
    pub normal: [f64; 3],
    pub middle: [f64; 3],
}

impl Base {
    /// The largest such face, if it has at least `least` mm². Of two as large, the one nearer up.
    pub fn of(mesh: &Mesh, least: f64) -> Option<Base> {
        // Each triangle's normal, its area and its middle. Which way is out is told by where the part is, not by
        // the triangle: an inserted mesh can have some turned. Here all of a plane's point the same way.
        let faces: Vec<([f64; 3], f64, [f64; 3])> = mesh
            .triangles
            .iter()
            .filter_map(|t| {
                let [a, b, c] = t.map(|i| mesh.points[i]);
                let n = cross(sub(b, a), sub(c, a));
                let long = dot(n, n).sqrt();
                (long > 1e-12).then(|| (one_way(n.map(|x| x / long)), long / 2.0, [0, 1, 2].map(|i| (a[i] + b[i] + c[i]) / 3.0)))
            })
            .collect();
        // Triangles in one plane found by rounding, then each such face added up exactly.
        let mut planes: std::collections::HashMap<[i64; 4], (f64, usize)> = std::collections::HashMap::new();
        for (k, (n, area, middle)) in faces.iter().enumerate() {
            let key = [n[0] * 1e3, n[1] * 1e3, n[2] * 1e3, dot(*n, *middle) * 20.0].map(|x| x.round() as i64);
            planes.entry(key).or_insert((0.0, k)).0 += area;
        }
        let mut planes: Vec<(f64, usize)> = planes.into_values().collect();
        planes.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut best: Option<Base> = None;
        for &(_, k) in planes.iter().take(MOST) {
            let (n, _, at) = faces[k];
            let behind = |n: [f64; 3]| mesh.points.iter().all(|&p| dot(n, p) <= dot(n, at) + FLAT);
            let Some(n) = [n, n.map(|x| -x)].into_iter().find(|&n| behind(n)) else { continue };
            let height = dot(n, at);
            let on = faces.iter().filter(|f| dot(f.0, n).abs() >= LEVEL && (dot(n, f.2) - height).abs() <= FLAT);
            let (mut area, mut sum) = (0.0, [0.0; 3]);
            for f in on {
                area += f.1;
                sum = [0, 1, 2].map(|i| sum[i] + f.1 * f.2[i]);
            }
            let larger = best.is_none_or(|b| area > 1.001 * b.area || (area > 0.999 * b.area && n[2] > b.normal[2]));
            if area >= least && larger {
                best = Some(Base { area, normal: n, middle: sum.map(|x| x / area) });
            }
        }
        best
    }

    pub fn faces_up(&self) -> bool {
        self.normal[2] >= LEVEL
    }

    /// Which way it faces, as an axis if it does.
    fn way(&self) -> String {
        for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            if self.normal[i].abs() >= LEVEL {
                return format!("{}{axis}", if self.normal[i] > 0.0 { "+" } else { "-" });
            }
        }
        let n = self.normal.map(plan::round);
        format!("({}, {}, {})", n[0], n[1], n[2])
    }

    pub fn json(&self, part: &str) -> Value {
        json!({"part": part, "area_mm2": plan::round(self.area), "faces": self.way(), "middle": self.middle.map(plan::round), "faces_up": self.faces_up()})
    }

    /// The suggestion, when the base does not face up already.
    pub fn note(&self, part: &str) -> Option<String> {
        if self.faces_up() {
            return None;
        }
        let m = self.middle.map(plan::round);
        Some(format!(
            "`{part}` has a flat base of {:.0} mm² round ({}, {}, {}), facing {}. The mold is poured from the top (+Z): with the part turned so that its base faces up, the spout would leave its mark there and not on the shape. Nothing was turned",
            self.area, m[0], m[1], m[2], self.way()
        ))
    }
}

/// A normal, or its opposite: the one whose largest part is positive.
fn one_way(n: [f64; 3]) -> [f64; 3] {
    let largest = n.into_iter().fold(0.0_f64, |a, x| if x.abs() > a.abs() { x } else { a });
    if largest < 0.0 { n.map(|x| -x) } else { n }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;

    fn tried(m: &Mesh) -> Vec<Tried> {
        let (a, b) = m.bounds();
        (0..3)
            .map(|w| {
                let f = Frame::new(w);
                Tried::new(f, &m.local(f), Bounds { min: f.local(a), max: f.local(b) }, 48)
            })
            .collect()
    }

    /// An I-beam 40 mm long along Y: flanges 40 x 10 mm at the bottom and the top, and a web 10 mm thick.
    /// One closed surface, as in tools/make_mesh_parts.py: boxes stacked would leave faces inside it.
    fn beam() -> Mesh {
        let outline = [[0, 0], [40, 0], [40, 10], [25, 10], [25, 30], [40, 30], [40, 40], [0, 40], [0, 30], [15, 30], [15, 10], [0, 10]];
        let end = [[0, 1, 2], [0, 2, 3], [0, 3, 10], [0, 10, 11], [10, 3, 4], [10, 4, 9], [7, 8, 9], [7, 9, 4], [7, 4, 5], [7, 5, 6]];
        let n = outline.len();
        let points = [0.0, 40.0].iter().flat_map(|&y| outline.iter().map(move |p| [p[0] as f64, y, p[1] as f64])).collect();
        let mut triangles: Vec<[usize; 3]> = end.iter().flat_map(|&[a, b, c]| [[a, b, c], [a + n, c + n, b + n]]).collect();
        triangles.extend((0..n).flat_map(|i| {
            let j = (i + 1) % n;
            [[i, i + n, j + n], [i, j + n, j]]
        }));
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    #[test]
    fn a_beam_locks_between_its_flanges_and_not_along_its_length_or_across_it() {
        // Seen from above it is 40 x 40 = 1,600 mm²; the web takes 10 x 40, so 1,200 mm² has mold shut in
        // between the flanges (75%). Along Y it is a prism; along X the halves meet in the web.
        let t = tried(&beam());
        assert_eq!([t[0].locked, t[1].locked, t[2].locked], [0.0, 0.0, 1200.0]);
        assert!(t.iter().all(|t| t.thin == 0.0));
        assert_eq!(t[2].seen, 1600.0);
        let (reply, note) = suggest(&t, Frame::new(2));
        assert_eq!(reply["least"], json!(["X", "Y"]));
        assert_eq!(reply["tried"][2], json!({"opens_along": "Z", "undercut_mm2": 1200.0, "undercut_percent": 75.0, "not_looked_at_mm2": 0.0}));
        let note = note.unwrap();
        for words in ["opening along X or Y would lock less", "X 0 mm² (0%", "Z 1200 mm² (75%"] {
            assert!(note.contains(words), "{note}");
        }
        // Already the best: the numbers, and nothing to suggest.
        let (reply, note) = suggest(&t, Frame::new(1));
        assert!(note.is_none() && reply["least"].is_null() && reply["tried"].as_array().unwrap().len() == 3);
    }

    /// The surface of the filled cells between the planes `at` each way: closed, with no faces inside it.
    fn cells(at: &[Vec<f64>; 3], filled: impl Fn(usize, usize, usize) -> bool) -> Mesh {
        let n = [0, 1, 2].map(|i| at[i].len() - 1);
        let is = |c: [isize; 3]| (0..3).all(|i| c[i] >= 0 && c[i] < n[i] as isize) && filled(c[0] as usize, c[1] as usize, c[2] as usize);
        let mut m = Mesh { points: Vec::new(), triangles: Vec::new(), shift: [0.0; 3] };
        let mut known = std::collections::HashMap::new();
        for c in (0..n[0] * n[1] * n[2]).map(|k| [k / (n[1] * n[2]), k / n[2] % n[1], k % n[2]]) {
            if !filled(c[0], c[1], c[2]) {
                continue;
            }
            for (w, high) in (0..3).flat_map(|w| [(w, false), (w, true)]) {
                let mut beside = c.map(|x| x as isize);
                beside[w] += if high { 1 } else { -1 };
                if is(beside) {
                    continue;
                }
                let corner = |u: usize, v: usize| {
                    let mut k = c;
                    k[w] += high as usize;
                    k[(w + 1) % 3] += u;
                    k[(w + 2) % 3] += v;
                    k
                };
                let mut quad = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)].map(|k| {
                    *known.entry(k).or_insert_with(|| {
                        m.points.push([0, 1, 2].map(|i| at[i][k[i]]));
                        m.points.len() - 1
                    })
                });
                if !high {
                    quad.reverse();
                }
                m.triangles.extend([[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]]);
            }
        }
        m
    }

    /// Edges from 0, each so far from the one before.
    fn steps(by: impl IntoIterator<Item = f64>) -> Vec<f64> {
        by.into_iter().fold(vec![0.0], |mut at, d| {
            at.push(at[at.len() - 1] + d);
            at
        })
    }

    /// 21 plates of 40 x 40 x 10 mm, 2.5 mm apart on a core of 20 x 20 mm: 260 mm long, with a notch of
    /// 9 x 9 mm and 5 mm high in two sides of the last plate.
    fn plates() -> Mesh {
        let across = steps([9.0, 1.0, 20.0, 1.0, 9.0]);
        let along = steps((0..20).flat_map(|_| [10.0, 2.5]).chain([2.5, 5.0, 2.5]));
        cells(&[across.clone(), across, along], |i, j, k| {
            let (core, last) = (i == 2 && j == 2, k >= 40);
            let notch = k == 41 && ((i == 0 && j == 2) || (i == 2 && j == 0));
            core || (last && !notch) || (!last && k % 2 == 0)
        })
    }

    /// A rod 300 mm long and 12 mm square, with grooves 2.5 mm wide and 2 mm deep all round every 7.5 mm.
    fn rod() -> Mesh {
        let across = steps([2.0, 8.0, 2.0]);
        let along = steps((0..40).flat_map(|_| [5.0, 2.5]));
        cells(&[across.clone(), across, along], |i, j, k| k % 2 == 0 || (i == 1 && j == 1))
    }

    #[test]
    fn gaps_in_a_long_part_are_seen_as_in_a_short_one() {
        // Seen along the core a plate is 40 x 40 = 1,600 mm², and all of it but the core's 400 has mold shut in
        // between the plates: 1,200 mm². They are 2.5 mm apart: less than 1% of 260 mm.
        let m = plates();
        let volume = 21.0 * 16000.0 + 20.0 * 2.5 * 400.0 - 2.0 * 9.0 * 20.0 * 5.0;
        assert!((m.signed_volume() - volume).abs() < 1e-6);
        let t = tried(&m);
        assert!((t[2].locked - 1200.0).abs() < 20.0 && (t[2].seen - 1600.0).abs() < 1.0, "{t:?}");
        for chosen in [0, 1] {
            let (_, note) = suggest(&t, Frame::new(chosen));
            assert!(note.is_none(), "{note:?}");
        }
        assert!(suggest(&t, Frame::new(2)).1.is_some());
        // The grooves of a rod, seen along it: 12 x 12 less 8 x 8 = 80 mm².
        let t = tried(&rod());
        assert!((t[2].locked - 80.0).abs() < 1.0, "{t:?}");
        assert!(suggest(&t, Frame::new(0)).1.is_none_or(|n| !n.contains("along Z would") && !n.contains("or Z would")));
    }

    /// Exact areas of a shape of filled cells, worked out from the cells alone: seen along `w`, and of that
    /// with mold shut in over or under it by a gap of more than `least`, parted at `h`.
    fn judge(at: &[Vec<f64>; 3], filled: &dyn Fn([usize; 3]) -> bool, w: usize, h: f64, least: f64) -> (f64, f64) {
        let (u, v) = ((w + 1) % 3, (w + 2) % 3);
        let (mut seen, mut locked) = (0.0, 0.0);
        for (i, j) in (0..at[u].len() - 1).flat_map(|i| (0..at[v].len() - 1).map(move |j| (i, j))) {
            let full: Vec<bool> = (0..at[w].len() - 1)
                .map(|k| {
                    let mut c = [0; 3];
                    (c[u], c[v], c[w]) = (i, j, k);
                    filled(c)
                })
                .collect();
            if !full.contains(&true) {
                continue;
            }
            let area = (at[u][i + 1] - at[u][i]) * (at[v][j + 1] - at[v][j]);
            seen += area;
            // Mold at every empty height between the parting and the farthest material on its side.
            let shut = |low: f64, high: f64| {
                let (mut widest, mut now) = (0.0_f64, 0.0);
                for k in 0..full.len() {
                    let (a, b) = (at[w][k].max(low), at[w][k + 1].min(high));
                    if b > a {
                        now = if full[k] { 0.0 } else { now + b - a };
                        widest = widest.max(now);
                    }
                }
                widest > least
            };
            let top = (0..full.len()).filter(|&k| full[k]).map(|k| at[w][k + 1]).fold(f64::MIN, f64::max);
            let bottom = (0..full.len()).filter(|&k| full[k]).map(|k| at[w][k]).fold(f64::MAX, f64::min);
            if shut(h, top) || shut(bottom, h) {
                locked += area;
            }
        }
        (seen, locked)
    }

    #[test]
    fn no_suggestion_for_a_random_shape_is_worse_than_the_chosen_way() {
        let mut seed = 11_u64;
        let mut random = move |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let (mut suggested, mut unseen, mut worst) = (0, 0, 0.0_f64);
        for shape in 0..360 {
            // Lumps of cells; plates stacked on a core; and long rods with grooves all round.
            let mut sizes = |n: usize, least: usize, more: usize| steps((0..n).map(|_| (least + random(more)) as f64 / 20.0).collect::<Vec<_>>());
            let (at, kind) = match shape % 3 {
                0 => ([sizes(5, 2, 300), sizes(5, 2, 300), sizes(5, 2, 300)], 0),
                1 => ([sizes(5, 40, 200), sizes(5, 40, 200), sizes(25, 2, 200)], 1),
                _ => {
                    let along: Vec<f64> = sizes(81, 2, 60).windows(2).enumerate().map(|(k, x)| (x[1] - x[0]) * if k % 2 == 0 { 3.0 } else { 1.0 }).collect();
                    ([sizes(5, 20, 100), sizes(5, 20, 100), steps(along)], 1)
                }
            };
            let n = [0, 1, 2].map(|i| at[i].len() - 1);
            let mut full: Vec<bool> = (0..n[0] * n[1] * n[2]).map(|_| random(10) < 6).collect();
            let ring = random(2);
            for k in 0..full.len() {
                let c = [k / (n[1] * n[2]), k / n[2] % n[1], k % n[2]];
                if kind == 1 {
                    // A plate now and then lacks a corner or a side piece.
                    let core = (0..2).all(|i| c[i] > ring && c[i] < n[i] - 1 - ring);
                    full[k] = core || (c[2] % 2 == 0 && random(40) > 0);
                }
            }
            // Turned to lie along each axis in turn.
            let lie = shape / 3 % 3;
            let turned = [0, 1, 2].map(|i| at[(i + lie) % 3].clone());
            let filled = move |c: [usize; 3]| {
                let mut o = [0; 3];
                (0..3).for_each(|i| o[(i + lie) % 3] = c[i]);
                full[o[0] * n[1] * n[2] + o[1] * n[2] + o[2]]
            };
            let m = cells(&turned, |i, j, k| filled([i, j, k]));
            if m.triangles.is_empty() {
                continue;
            }
            // (An empty layer at an end: the shape does not start at 0.)
            let t = tried(&m);
            let seen: Vec<(f64, f64)> = t.iter().map(|t| judge(&turned, &filled, t.frame.w, t.height, LEAST_GAP)).collect();
            let all: Vec<(f64, f64)> = t.iter().map(|t| judge(&turned, &filled, t.frame.w, t.height, 1.2 * plan::LEVEL)).collect();
            for (t, s) in t.iter().zip(&seen) {
                assert!((t.seen - s.0).abs() < 0.02 * s.0 && (t.locked - s.1).abs() < 0.02 * s.0, "shape {shape}: {t:?}, and by the cells {s:?}");
            }
            for chosen in 0..3 {
                let (reply, note) = suggest(&t, Frame::new(chosen));
                let Some(note) = note else { continue };
                for w in reply["least"].as_array().unwrap().iter().map(|x| ["X", "Y", "Z"].iter().position(|a| x == a).unwrap()) {
                    suggested += 1;
                    // Every gap counted, however thin: worse by so much of the area.
                    let worse = (all[w].1 - all[chosen].1) / all[w].0;
                    worst = worst.max(worse);
                    unseen += note.contains("not looked at") as usize;
                    assert!(worse <= 0.02, "shape {shape}, {chosen} chosen: {note}; by the cells {all:?}");
                }
            }
        }
        assert!(suggested > 200 && unseen > 20, "{suggested} {unseen} {worst}");
    }

    #[test]
    fn a_little_less_undercut_is_not_worth_a_suggestion() {
        let at = |w, locked| Tried { frame: Frame::new(w), height: 0.0, seen: 1000.0, locked, thin: 0.0 };
        assert!(suggest(&[at(0, 90.0), at(1, 100.0), at(2, 100.0)], Frame::new(2)).1.is_none());
        assert!(suggest(&[at(0, 89.9), at(1, 100.0), at(2, 100.0)], Frame::new(2)).1.unwrap().contains("along X would"));
    }

    #[test]
    fn gaps_too_thin_to_look_at_count_against_a_direction_and_are_said() {
        // Plates 40 x 40 x 3 mm on a core of 20 x 20 mm, so far apart, seen along the core: 1,200 mm² beside it.
        let stack = |gap: f64| {
            let across = steps([10.0, 20.0, 10.0]);
            cells(&[across.clone(), across, steps((0..15).flat_map(|k| if k < 14 { vec![3.0, gap] } else { vec![3.0] }))], |i, j, k| k % 2 == 0 || (i == 1 && j == 1))
        };
        let t = tried(&stack(0.31));
        assert!((t[2].locked - 1200.0).abs() < 1.0 && t[2].thin == 0.0, "{t:?}");
        let t = tried(&stack(0.29));
        assert!(t[2].locked == 0.0 && (t[2].thin - 1200.0).abs() < 1.0, "{t:?}");
        // The other way locks 100 mm²: 0 mm² with 1,200 not looked at is no better.
        let other = Tried { frame: Frame::new(0), height: 0.0, seen: 1000.0, locked: 100.0, thin: 0.0 };
        let (reply, note) = suggest(&[other, t[2]], Frame::new(0));
        assert!(note.is_none() && reply["tried"][1]["not_looked_at_mm2"] == plan::round(t[2].thin), "{reply} {note:?}");
        // Where another way is better all the same, the note says what was not looked at.
        let some = |w, locked, thin| Tried { frame: Frame::new(w), height: 0.0, seen: 1000.0, locked, thin };
        let note = suggest(&[some(0, 100.0, 0.0), some(1, 0.0, 89.0)], Frame::new(0)).1.unwrap();
        assert!(note.contains("along Y would") && note.contains("Gaps up to 0.3 mm were not looked at: Y 89 mm²"), "{note}");
        assert!(suggest(&[some(0, 100.0, 0.0), some(1, 0.0, 90.0)], Frame::new(0)).1.is_none());
    }

    #[test]
    fn a_base_with_turned_triangles_is_still_the_base() {
        // A block whose sides slope in: its base is 40 x 30 = 1,200 mm². Turned triangles, one or both, hid it.
        let mut m = cuboid([0.0; 3], [40.0, 30.0, 12.0]);
        m.points.iter_mut().filter(|p| p[2] > 0.0).for_each(|p| *p = [20.0 + 0.7 * (p[0] - 20.0), 15.0 + 0.7 * (p[1] - 15.0), p[2]]);
        let base: Vec<usize> = (0..m.triangles.len()).filter(|&t| m.triangles[t].iter().all(|&i| m.points[i][2] == 0.0)).collect();
        assert_eq!(base.len(), 2);
        for turned in [&base[..0], &base[..1], &base[..]] {
            let mut m = m.clone();
            turned.iter().for_each(|&t| m.triangles[t].swap(1, 2));
            let b = Base::of(&m, 64.0).unwrap();
            assert!((b.area - 1200.0).abs() < 1e-9 && b.normal == [0.0, 0.0, -1.0], "{b:?}");
        }
    }

    #[test]
    fn the_base_is_the_largest_flat_face_that_the_part_lies_behind() {
        // A foot of 30 x 20 x 10 mm under a post of 10 x 10 x 40: it stands on 600 mm² facing down. The
        // foot's top is flat too, but the post is before it.
        let m = Mesh::merged(&[cuboid([0.0; 3], [30.0, 20.0, 10.0]), cuboid([10.0, 5.0, 9.0], [20.0, 15.0, 50.0])]);
        let b = Base::of(&m, 64.0).unwrap();
        assert_eq!((b.area, b.normal, b.faces_up()), (600.0, [0.0, 0.0, -1.0], false));
        assert_eq!(b.json("Figure"), json!({"part": "Figure", "area_mm2": 600.0, "faces": "-Z", "middle": [15.0, 10.0, 0.0], "faces_up": false}));
        assert!(b.note("Figure").unwrap().contains("a flat base of 600 mm² round (15, 10, 0), facing -Z"));
        // Asked for a little more than it has: no base.
        assert_eq!(Base::of(&m, 600.1).map(|b| b.area), None);
        // Inside out, the same face the same way.
        let mut out = m.clone();
        out.triangles.iter_mut().for_each(|t| t.swap(1, 2));
        assert_eq!(Base::of(&out, 64.0).unwrap().normal, [0.0, 0.0, -1.0]);
    }

    #[test]
    fn a_base_that_faces_up_already_needs_no_turning() {
        // A box's top is as large as its bottom, and is the one to pour through.
        let b = Base::of(&cuboid([0.0; 3], [30.0, 20.0, 10.0]), 64.0).unwrap();
        assert!(b.faces_up() && b.note("Figure").is_none());
    }
}
