//! What SolidCraft's round offset refuses or gets wrong, told from the part's faces and triangles
//! before it is asked: a refused command ends the run, so the silicone mold's Automatic layer has
//! to know first. No host calls. Each rule is measured on SolidCraft 0.68.0 (#39):
//!
//! - **A tapered hole tighter than the layer** ("the edge bends more tightly"). The rim's radius
//!   has to be more than the layer; a pit that ends in a tip has only its outer rim.
//!   (Straight holes are the caller's: it asks SolidCraft which side their material is.) A tight inside fillet is fine, and so is the hole of a ring.
//! - **A round post just twice the layer from a wall or another post**: the two grown faces touch
//!   along a line and the body comes out "not a manifold solid". 0.02 mm more or less is fine, and
//!   so are flat faces, balls and cones at that distance.
//! - **A closed hollow narrower than twice the layer**: the layers inside it meet, and mostly come
//!   out "not a manifold solid".
//!
//! [`least_layer`] is for what no rule foresees: an offset that is wrong without an error.

use crate::host::triple;
use crate::mesh::{Columns, Mesh, cross, dot, sub};
use serde_json::Value;

/// How far a triangle's corner may be from the curved face it is on, mm.
const ON_FACE: f64 = 1e-3;
/// How near to twice the layer a gap has to be for the grown faces to touch, mm.
const TOUCH: f64 = 0.015;
/// The most directions a closed hollow's width is measured in.
const HOLLOW_WAYS: usize = 200;

/// A cylinder face: its axis, radius, whether the material is outside it, and how far it goes along
/// the axis.
struct Round {
    origin: [f64; 3],
    axis: [f64; 3],
    radius: f64,
    hollow: bool,
    span: (f64, f64),
}

/// Whether the offset by `r` is known to fail on a part with these faces (`model.faces`).
pub fn refused(faces: &[Value], mesh: &Mesh, r: f64) -> bool {
    narrow_hollow(mesh, r) || tapered_hole(faces, mesh, r) || touching_posts(faces, mesh, r)
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let l = dot(v, v).sqrt();
    (l > 1e-12).then(|| v.map(|x| x / l))
}

/// The triangles in the part's own place (without [`Mesh::shift`]), each with its outward normal.
fn triangles(mesh: &Mesh) -> impl Iterator<Item = ([[f64; 3]; 3], [f64; 3])> + '_ {
    let out = if mesh.signed_volume() < 0.0 { -1.0 } else { 1.0 };
    mesh.triangles.iter().filter_map(move |t| {
        let p = t.map(|i| sub(mesh.points[i], mesh.shift));
        let n = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])))?;
        Some((p, n.map(|x| x * out)))
    })
}

/// A point's height along an axis and its offset from it.
fn about(p: [f64; 3], origin: [f64; 3], axis: [f64; 3]) -> (f64, [f64; 3]) {
    let d = sub(p, origin);
    let along = dot(d, axis);
    (along, sub(d, axis.map(|x| x * along)))
}

fn narrow_hollow(mesh: &Mesh, r: f64) -> bool {
    mesh.hollows().iter().any(|h| {
        // Its width along the axes and square to its own sides, for one that lies at an angle.
        let mut ways = vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        for (_, n) in triangles(h) {
            if ways.len() >= HOLLOW_WAYS {
                break;
            }
            if ways.iter().all(|w| dot(*w, n).abs() < 0.9999) {
                ways.push(n);
            }
        }
        ways.iter().any(|&w| {
            let (lo, hi) = h.points.iter().map(|&p| dot(p, w)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
            hi - lo < 2.0 * r + TOUCH
        })
    })
}

fn tapered_hole(faces: &[Value], mesh: &Mesh, r: f64) -> bool {
    faces.iter().any(|f| {
        let c = &f["cone"];
        let (Some(apex), Some(axis), Some(half)) = (triple(&c["apex"]), triple(&c["axis"]).and_then(unit), c["half_angle_deg"].as_f64()) else {
            return false;
        };
        let (sin, cos) = half.to_radians().sin_cos();
        let mut rim = (f64::INFINITY, 0.0f64);
        for (p, n) in triangles(mesh) {
            let at = p.map(|p| about(p, apex, axis));
            let rho = at.map(|(_, out)| dot(out, out).sqrt());
            let on = (0..3).all(|i| (rho[i] * cos - at[i].0.abs() * sin).abs() < ON_FACE);
            // Not a flat face that only has its rim on the cone.
            let mid = [0, 1, 2].map(|i| at.iter().map(|(_, o)| o[i]).sum::<f64>() / 3.0);
            let inward = unit(mid).is_some_and(|m| dot(m, n) < -0.5 * cos);
            if on && inward {
                rim = rho.iter().fold(rim, |(lo, hi), &q| (lo.min(q), hi.max(q)));
            }
        }
        // A tip has no edge to round, so a pit that ends in one only counts at its rim.
        let narrow = if rim.0 < 0.05 { rim.1 } else { rim.0 };
        narrow > 0.0 && narrow / cos < r
    })
}

fn rounds(faces: &[Value], mesh: &Mesh) -> Vec<Round> {
    let mut out = Vec::new();
    for f in faces {
        let c = &f["cylinder"];
        let (Some(origin), Some(axis), Some(radius)) = (triple(&c["origin"]), triple(&c["axis"]).and_then(unit), c["radius"].as_f64()) else {
            continue;
        };
        // One face for each side: a pin and a hole of the same size can stand on one axis.
        let mut spans: [Option<(f64, f64)>; 2] = [None, None];
        for (p, n) in triangles(mesh) {
            let at = p.map(|p| about(p, origin, axis));
            if dot(n, axis).abs() > 0.1 || at.iter().any(|(_, o)| (dot(*o, *o).sqrt() - radius).abs() > ON_FACE) {
                continue;
            }
            let mid = [0, 1, 2].map(|i| at.iter().map(|(_, o)| o[i]).sum::<f64>());
            let span = spans[usize::from(dot(mid, n) < 0.0)].get_or_insert((f64::INFINITY, f64::NEG_INFINITY));
            for (h, _) in at {
                *span = (span.0.min(h), span.1.max(h));
            }
        }
        for (k, span) in spans.into_iter().enumerate() {
            out.extend(span.map(|span| Round { origin, axis, radius, hollow: k == 1, span }));
        }
    }
    out
}

fn touching_posts(faces: &[Value], mesh: &Mesh, r: f64) -> bool {
    let touch = |gap: f64| (gap - 2.0 * r).abs() < TOUCH;
    let meet = |a: (f64, f64), b: (f64, f64)| a.0.max(b.0) < a.1.min(b.1);
    let all = rounds(faces, mesh);
    if all.iter().all(|p| p.hollow) {
        return false;
    }
    let columns = Columns::new(mesh);
    let inside = |p: [f64; 3]| {
        // A hair to the side, off the edges of the triangles.
        let q = [0, 1, 2].map(|i| p[i] + mesh.shift[i]);
        columns.runs(q[0] + 1.3e-4, q[1] + 0.7e-4).iter().any(|&(a, b)| a < q[2] && q[2] < b)
    };
    // Whether a post's own side looks across open space at what is `2 r` from it that way: the
    // rounded corners of one block, or the round ends of a bar, have the block between them.
    let open = |p: &Round, way: [f64; 3], heights: (f64, f64)| {
        [0.25, 0.5, 0.75].iter().any(|t| {
            let h = heights.0 + (heights.1 - heights.0) * t;
            let at = |out: f64| [0, 1, 2].map(|i| p.origin[i] + p.axis[i] * h + way[i] * out);
            // Just under the surface, as the post can be a tube with a thin wall.
            inside(at(p.radius - (p.radius / 2.0).min(0.1))) && !inside(at(p.radius + r))
        })
    };
    all.iter().filter(|p| !p.hollow).any(|p| {
        let post = all.iter().any(|q| {
            let along = dot(p.axis, q.axis);
            if along.abs() < 1.0 - 1e-9 {
                return false;
            }
            let (h, off) = about(q.origin, p.origin, p.axis);
            let (a, b) = (h + along * q.span.0, h + along * q.span.1);
            let apart = dot(off, off).sqrt();
            let span = (a.min(b), a.max(b));
            if !meet(p.span, span) || !touch(if q.hollow { q.radius - apart - p.radius } else { apart - p.radius - q.radius }) {
                return false;
            }
            // In a hole on the same axis every way is the nearest.
            let way = unit(off).unwrap_or_else(|| unit(cross(p.axis, if p.axis[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] })).unwrap_or(p.axis));
            let way = if q.hollow && apart > 1e-9 { way.map(|x| -x) } else { way };
            open(p, way, (p.span.0.max(span.0), p.span.1.min(span.1)))
        });
        post || triangles(mesh).any(|(t, n)| {
            // A wall along the post, facing it: seen along the axis it is a line.
            if dot(n, p.axis).abs() > 1e-6 {
                return false;
            }
            let at = t.map(|x| about(x, p.origin, p.axis));
            let span = at.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |s, (h, _)| (s.0.min(*h), s.1.max(*h)));
            let away = -dot(at[0].1, n);
            if away <= 0.0 || !touch(away - p.radius) || !meet(p.span, span) {
                return false;
            }
            // The wall reaches the place nearest the post.
            let side = cross(p.axis, n);
            let s = at.map(|(_, o)| dot(o, side));
            s.iter().any(|x| *x <= TOUCH) && s.iter().any(|x| *x >= -TOUCH) && open(p, n.map(|x| -x), (p.span.0.max(span.0), p.span.1.min(span.1)))
        })
    })
}

/// The least silicone (mm³) a layer `r` thick round `part` (mm³) can hold: a ball has the thinnest
/// layer for its volume (Brunn-Minkowski).
pub fn least_layer(part: f64, r: f64) -> f64 {
    let ball = (part * 3.0 / (4.0 * std::f64::consts::PI)).cbrt();
    4.0 / 3.0 * std::f64::consts::PI * ((ball + r).powi(3) - ball.powi(3))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::cuboid;
    use serde_json::json;

    /// A frustum standing at `at`, `r0` at `z0` and `r1` at `z1`, 48 sides; inside out for a hole.
    fn frustum(at: [f64; 2], (z0, r0): (f64, f64), (z1, r1): (f64, f64), hole: bool) -> Mesh {
        let n = 48;
        let mut points = vec![[at[0], at[1], z0], [at[0], at[1], z1]];
        for (z, r) in [(z0, r0), (z1, r1)] {
            points.extend((0..n).map(|k| {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                [at[0] + r * a.cos(), at[1] + r * a.sin(), z]
            }));
        }
        let mut triangles = Vec::new();
        for k in 0..n {
            let (a, b) = (2 + k, 2 + (k + 1) % n);
            triangles.extend([[a, b, b + n], [a, b + n, a + n], [0, b, a], [1, a + n, b + n]]);
        }
        if hole {
            triangles.iter_mut().for_each(|t| t.swap(0, 1));
        }
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    fn cylinder(at: [f64; 2], radius: f64) -> Value {
        json!({"surface_type": "cylinder", "cylinder": {"origin": [at[0], at[1], 0.0], "axis": [0.0, 0.0, -1.0], "radius": radius}})
    }

    #[test]
    fn posts_are_refused_only_at_twice_the_layer() {
        for (x, bad) in [(8.98, false), (9.0, true), (9.02, false)] {
            let mesh = Mesh::merged(&[frustum([-9.0, 0.0], (0.0, 4.0), (20.0, 4.0), false), frustum([x, 0.0], (0.0, 4.0), (12.0, 4.0), false)]);
            let faces = [cylinder([-9.0, 0.0], 4.0), cylinder([x, 0.0], 4.0)];
            assert_eq!(refused(&faces, &mesh, 5.0), bad, "second post at {x}");
        }
    }

    #[test]
    fn a_post_and_a_wall_count_only_where_the_wall_faces_it() {
        let post = frustum([0.0, 0.0], (0.0, 4.0), (20.0, 4.0), false);
        let faces = [cylinder([0.0, 0.0], 4.0)];
        let beside = |wall: Mesh| refused(&faces, &Mesh::merged(&[post.clone(), wall]), 5.0);
        assert!(beside(cuboid([14.0, -20.0, 5.0], [24.0, 20.0, 25.0])));
        assert!(!beside(cuboid([14.1, -20.0, 5.0], [24.0, 20.0, 25.0])), "a little farther");
        assert!(!beside(cuboid([14.0, 3.0, 5.0], [24.0, 20.0, 25.0])), "past the post");
        assert!(!beside(cuboid([14.0, -20.0, 30.0], [24.0, 20.0, 40.0])), "above the post");
    }

    #[test]
    fn a_post_in_a_round_hole_counts_by_the_gap_round_it() {
        for (hole, bad) in [(14.0, true), (13.9, false)] {
            let mesh = Mesh::merged(&[cuboid([-30.0, -30.0, -5.0], [30.0, 30.0, 25.0]), frustum([0.0, 0.0], (0.0, hole), (20.0, hole), true), frustum([0.0, 0.0], (1.0, 4.0), (19.0, 4.0), false)]);
            assert_eq!(touching_posts(&[cylinder([0.0, 0.0], hole), cylinder([0.0, 0.0], 4.0)], &mesh, 5.0), bad, "hole {hole}");
        }
    }

    #[test]
    fn a_tapered_hole_needs_a_rim_wider_than_the_layer_and_a_tapered_post_does_not() {
        // From 2 mm at z = 0 to 8 at z = 12: 26.57 degrees, the tip at z = -4.
        let cone = json!({"surface_type": "cone", "cone": {"apex": [0.0, 0.0, -4.0], "axis": [0.0, 0.0, 1.0], "half_angle_deg": 0.5f64.atan().to_degrees()}});
        let block = cuboid([-20.0, -20.0, -1.0], [20.0, 20.0, 13.0]);
        let hole = Mesh::merged(&[block, frustum([0.0, 0.0], (0.0, 2.0), (12.0, 8.0), true)]);
        assert!(tapered_hole(std::slice::from_ref(&cone), &hole, 5.0));
        assert!(!tapered_hole(std::slice::from_ref(&cone), &hole, 2.2), "2 / cos 26.57 = 2.236");
        assert!(!tapered_hole(&[cone], &frustum([0.0, 0.0], (0.0, 2.0), (12.0, 8.0), false), 5.0));
    }

    #[test]
    fn round_ends_of_one_bar_are_not_two_posts() {
        // A bar 10 mm wide with round ends, their axes 20 mm apart: 10 mm between them, all bar.
        let n = 24;
        let mut rim: Vec<[f64; 2]> = Vec::new();
        for (x, from) in [(20.0, -0.5), (0.0, 0.5)] {
            rim.extend((0..=n).map(|k| {
                let a = std::f64::consts::PI * (from + k as f64 / n as f64);
                [x + 5.0 * a.cos(), 5.0 * a.sin()]
            }));
        }
        let m = rim.len();
        let mut points: Vec<[f64; 3]> = [0.0, 10.0].iter().flat_map(|&z| rim.iter().map(move |p| [p[0], p[1], z])).collect();
        points.extend([[10.0, 0.0, 0.0], [10.0, 0.0, 10.0]]);
        let triangles = (0..m).flat_map(|k| {
            let q = (k + 1) % m;
            [[k, q, q + m], [k, q + m, k + m], [2 * m, q, k], [2 * m + 1, k + m, q + m]]
        });
        let mesh = Mesh { triangles: triangles.collect(), points, shift: [0.0; 3] };
        let faces = [cylinder([0.0, 0.0], 5.0), cylinder([20.0, 0.0], 5.0)];
        assert!(!refused(&faces, &mesh, 5.0));
    }

    #[test]
    fn tubes_count_as_posts() {
        // 20 mm outside with a 17 mm bore, 10 mm apart, then 11.
        for (at, bad) in [(30.0, true), (31.0, false)] {
            let tube = |x: f64| Mesh::merged(&[frustum([x, 0.0], (0.0, 10.0), (20.0, 10.0), false), frustum([x, 0.0], (-0.1, 8.5), (20.1, 8.5), true)]);
            let mesh = Mesh::merged(&[tube(0.0), tube(at)]);
            let faces = [cylinder([0.0, 0.0], 10.0), cylinder([0.0, 0.0], 8.5), cylinder([at, 0.0], 10.0), cylinder([at, 0.0], 8.5)];
            assert_eq!(touching_posts(&faces, &mesh, 5.0), bad, "{at} between the axes");
        }
    }

    #[test]
    fn a_closed_hollow_needs_room_for_the_layer_on_both_sides() {
        let mut inside = cuboid([5.0, 5.0, 5.0], [25.0, 25.0, 15.0]);
        inside.triangles.iter_mut().for_each(|t| t.swap(0, 1));
        let mesh = Mesh::merged(&[cuboid([0.0, 0.0, 0.0], [30.0, 30.0, 20.0]), inside]);
        assert!(refused(&[], &mesh, 5.0));
        assert!(!refused(&[], &mesh, 4.9));
        // A slot 2 mm wide standing at 45 degrees is wider than that along every axis.
        let mut slot = cuboid([-20.0, -7.0, -1.0], [20.0, 7.0, 1.0]);
        slot.triangles.iter_mut().for_each(|t| t.swap(0, 1));
        let s = 0.5f64.sqrt();
        slot.points.iter_mut().for_each(|p| *p = [40.0 + s * (p[0] - p[2]), 30.0 + p[1], 30.0 + s * (p[0] + p[2])]);
        let mesh = Mesh::merged(&[cuboid([0.0; 3], [80.0, 60.0, 60.0]), slot]);
        assert!(refused(&[], &mesh, 5.0));
        assert!(!refused(&[], &mesh, 0.9));
    }

    #[test]
    fn the_least_layer_is_that_of_a_ball() {
        let v = |r: f64| 4.0 / 3.0 * std::f64::consts::PI * r.powi(3);
        assert!((least_layer(v(10.0), 5.0) - (v(15.0) - v(10.0))).abs() < 1e-6);
        // A 20 mm cube with a 5 mm layer: 8000 + 6*400*5 + 3*pi*25*20 + v(5), less the cube.
        let cube = 12000.0 + 1500.0 * std::f64::consts::PI + v(5.0);
        assert!(least_layer(8000.0, 5.0) < cube);
    }
}
