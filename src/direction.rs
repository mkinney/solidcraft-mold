//! Suggestions for how to lay a part in a two-part mold: the opening direction with the least undercut,
//! and the flat base to pour through. Only said in the reply: nothing is turned or changed.
//!
//! Nothing here makes host calls: tested natively.

use crate::mesh::{Mesh, cross, dot, sub};
use crate::plan::{self, Bounds, Frame};
use crate::survey::Survey;
use serde_json::{Value, json};

/// Columns each way, and slices looked at for the widest section: as the casting mold's own survey.
const GRID: usize = 32;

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
    /// The part's area seen along the axis, and how much of it has mold locked over or under it, mm².
    pub seen: f64,
    pub locked: f64,
}

impl Tried {
    /// `local` and `bounds` are in the frame's coordinates.
    pub fn new(frame: Frame, local: &Mesh, bounds: Bounds, heights: usize) -> Tried {
        let survey = Survey::new(local, bounds, GRID);
        let h = survey.widest(heights);
        let mut columns: Vec<usize> = survey.undercuts(|_, _| h).iter().map(|x| x.column).collect();
        columns.dedup();
        let cell = bounds.size(0) * bounds.size(1) / survey.grid.columns() as f64;
        let filled = survey.runs.iter().filter(|r| !r.is_empty()).count();
        Tried { frame, seen: filled as f64 * cell, locked: columns.len() as f64 * cell }
    }

    fn share(&self) -> f64 {
        if self.seen > 0.0 { 100.0 * self.locked / self.seen } else { 0.0 }
    }
}

/// The directions for the reply, with the numbers of each; and what to suggest, if the part would lock
/// clearly less along another than along the `chosen` one.
pub fn suggest(tried: &[Tried], chosen: Frame) -> (Value, Option<String>) {
    let list: Vec<Value> = tried
        .iter()
        .map(|t| json!({"opens_along": t.frame.axis_name(), "undercut_mm2": plan::round(t.locked), "undercut_percent": plan::round(t.share())}))
        .collect();
    let now = tried.iter().find(|t| t.frame == chosen);
    let least = tried.iter().map(|t| t.locked).fold(f64::INFINITY, f64::min);
    let better: Vec<&Tried> = match now {
        Some(now) if least < LESS * now.locked => tried.iter().filter(|t| t.locked <= least).collect(),
        _ => Vec::new(),
    };
    let names: Vec<&str> = better.iter().map(|t| t.frame.axis_name()).collect();
    let note = (!better.is_empty()).then(|| {
        let each = tried.iter().map(|t| format!("{} {:.0} mm² ({:.0}% of what is seen from there)", t.frame.axis_name(), t.locked, t.share()));
        format!(
            "opening along {} would lock less: undercut, each parted flat at the part's widest: {}. Set Opens along to try it; nothing was changed",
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
        // Each triangle's outward normal, its area and its middle.
        let turn = if mesh.signed_volume() < 0.0 { -1.0 } else { 1.0 };
        let faces: Vec<([f64; 3], f64, [f64; 3])> = mesh
            .triangles
            .iter()
            .filter_map(|t| {
                let [a, b, c] = t.map(|i| mesh.points[i]);
                let n = cross(sub(b, a), sub(c, a));
                let long = dot(n, n).sqrt();
                (long > 1e-12).then(|| (n.map(|x| turn * x / long), long / 2.0, [0, 1, 2].map(|i| (a[i] + b[i] + c[i]) / 3.0)))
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
            let height = dot(n, at);
            if mesh.points.iter().any(|&p| dot(n, p) > height + FLAT) {
                continue;
            }
            let on = faces.iter().filter(|f| dot(f.0, n) >= LEVEL && (dot(n, f.2) - height).abs() <= FLAT);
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
        assert_eq!(t[2].seen, 1600.0);
        let (reply, note) = suggest(&t, Frame::new(2));
        assert_eq!(reply["least"], json!(["X", "Y"]));
        assert_eq!(reply["tried"][2], json!({"opens_along": "Z", "undercut_mm2": 1200.0, "undercut_percent": 75.0}));
        let note = note.unwrap();
        for words in ["opening along X or Y would lock less", "X 0 mm² (0%", "Z 1200 mm² (75%"] {
            assert!(note.contains(words), "{note}");
        }
        // Already the best: the numbers, and nothing to suggest.
        let (reply, note) = suggest(&t, Frame::new(1));
        assert!(note.is_none() && reply["least"].is_null() && reply["tried"].as_array().unwrap().len() == 3);
    }

    #[test]
    fn a_little_less_undercut_is_not_worth_a_suggestion() {
        let at = |w, locked| Tried { frame: Frame::new(w), seen: 1000.0, locked };
        assert!(suggest(&[at(0, 90.0), at(1, 100.0), at(2, 100.0)], Frame::new(2)).1.is_none());
        assert!(suggest(&[at(0, 89.9), at(1, 100.0), at(2, 100.0)], Frame::new(2)).1.unwrap().contains("along X would"));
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
