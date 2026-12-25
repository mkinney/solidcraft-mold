//! Pure geometry for the silicone pour box: which shape the box takes, and the right-handed frame
//! that puts a chosen face of the part down. Its `w` runs up, away from the face on the floor, so
//! the box opens toward +w and a projected prism is the part's shadow seen along w.

use crate::mesh::Mesh;
use crate::plan::Bounds;
use crate::ports::Direction;

/// The shape of the pour box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxShape {
    /// A rectangular box round the part's bounding box (the default).
    Square,
    /// A prism following the part's projected outline, grown by the silicone thickness.
    Prism,
}

impl BoxShape {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "square" => BoxShape::Square,
            "prism" => BoxShape::Prism,
            _ => return None,
        })
    }

    /// The choice's value in the schema and the reply.
    pub fn key(self) -> &'static str {
        match self {
            BoxShape::Square => "square",
            BoxShape::Prism => "prism",
        }
    }
}

/// A right-handed orthonormal frame in world coordinates: `u` and `v` span the floor plane and `w`
/// points up, away from the chosen face-down side, so `u × v = w`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame3 {
    pub u: [f64; 3],
    pub v: [f64; 3],
    pub w: [f64; 3],
}

impl Frame3 {
    /// The frame whose `w` is opposite `down`. Every assignment of world axes stays right-handed
    /// (no mirroring), and face down `-Z` gives plain `(X, Y, Z)`.
    pub fn from_face_down(down: Direction) -> Self {
        let a = down.axis;
        let up = -down.sign;
        let mut u = [0.0; 3];
        let mut v = [0.0; 3];
        let mut w = [0.0; 3];
        u[(a + 1) % 3] = up;
        v[(a + 2) % 3] = 1.0;
        w[a] = up;
        Frame3 { u, v, w }
    }

    /// The world point at local `(u, v, w)`.
    pub fn world(self, u: f64, v: f64, w: f64) -> [f64; 3] {
        [0, 1, 2].map(|i| self.u[i] * u + self.v[i] * v + self.w[i] * w)
    }

    /// The local `(u, v, w)` of a world point.
    pub fn local(self, p: [f64; 3]) -> [f64; 3] {
        [dot(self.u, p), dot(self.v, p), dot(self.w, p)]
    }

    /// The part's triangles in local coordinates.
    pub fn local_mesh(self, mesh: &Mesh) -> Mesh {
        Mesh {
            points: mesh.points.iter().map(|&p| self.local(p)).collect(),
            triangles: mesh.triangles.clone(),
            shift: [0.0; 3],
        }
    }

    /// The local box round a world box.
    pub fn local_bounds(self, min: [f64; 3], max: [f64; 3]) -> Bounds {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for i in 0..8 {
            let p = [
                if i & 1 == 0 { min[0] } else { max[0] },
                if i & 2 == 0 { min[1] } else { max[1] },
                if i & 4 == 0 { min[2] } else { max[2] },
            ];
            let q = self.local(p);
            for k in 0..3 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        Bounds { min: lo, max: hi }
    }

    /// The world box round a local box.
    pub fn world_box(self, min: [f64; 3], max: [f64; 3]) -> ([f64; 3], [f64; 3]) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for i in 0..8 {
            let (u, v, w) = (
                if i & 1 == 0 { min[0] } else { max[0] },
                if i & 2 == 0 { min[1] } else { max[1] },
                if i & 4 == 0 { min[2] } else { max[2] },
            );
            let q = self.world(u, v, w);
            for k in 0..3 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        (lo, hi)
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Host calls the projected-prism pour box needs after its outlines are planned, from the box step
/// to the final reveal: the box step, four calls per inside/outside outline loop (sketch create,
/// line, finish and extrude), a join per body with several loops, the cut, stalk, split, colours,
/// hide, final step and reveal. Splitting into halves can make extra pieces with extra bodies to
/// colour, so 12 calls are reserved when `halves` is set.
pub fn prism_tail_calls(inside_loops: usize, outside_loops: usize, halves: bool) -> usize {
    let joins = usize::from(inside_loops > 1) + usize::from(outside_loops > 1);
    12 + 4 * (inside_loops + outside_loops) + joins + if halves { 12 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prism_tail_calls_counts_prism_bodies_joins_and_half_split_colours() {
        assert_eq!(prism_tail_calls(1, 1, false), 20);
        assert_eq!(prism_tail_calls(1, 1, true), 32);
        assert_eq!(prism_tail_calls(2, 3, true), 46);
        assert_eq!(prism_tail_calls(2, 1, false), 25);
    }

    fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    }

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-12)
    }

    #[test]
    fn every_face_down_gives_a_right_handed_frame_whose_up_is_opposite() {
        for label in ["-X", "+X", "-Y", "+Y", "-Z", "+Z"] {
            let down = Direction::parse(label).unwrap();
            let f = Frame3::from_face_down(down);
            assert!(close(cross(f.u, f.v), f.w), "{label}: u x v is not w");
            assert!(close(f.w, down.outward().map(|x| -x)), "{label}: w is not opposite face down");
            for (a, b) in [(f.u, f.v), (f.u, f.w), (f.v, f.w)] {
                assert!((dot(a, b)).abs() < 1e-12);
                assert!((dot(a, a) - 1.0).abs() < 1e-12 && (dot(b, b) - 1.0).abs() < 1e-12);
            }
            let p = [3.0, -7.0, 11.0];
            let q = f.world(3.0, -4.0, 5.0);
            let local = f.local(q);
            assert!((local[0] - 3.0).abs() < 1e-12 && (local[1] + 4.0).abs() < 1e-12 && (local[2] - 5.0).abs() < 1e-12);
            // local -> world -> local is the identity for any point.
            let (u, v, w) = (f.local(p)[0], f.local(p)[1], f.local(p)[2]);
            assert!(close(f.world(u, v, w), p));
        }
    }

    #[test]
    fn bottom_face_down_is_the_plain_xyz_frame() {
        let f = Frame3::from_face_down(Direction::parse("-Z").unwrap());
        assert_eq!(f.u, [1.0, 0.0, 0.0]);
        assert_eq!(f.v, [0.0, 1.0, 0.0]);
        assert_eq!(f.w, [0.0, 0.0, 1.0]);
        let b = f.local_bounds([-14.0, -10.0, 0.0], [14.0, 10.0, 30.0]);
        assert_eq!((b.min, b.max), ([-14.0, -10.0, 0.0], [14.0, 10.0, 30.0]));
        assert_eq!(f.world_box([-16.5, -12.5, -3.0], [17.5, 13.5, 5.0]), ([-16.5, -12.5, -3.0], [17.5, 13.5, 5.0]));
    }

    #[test]
    fn left_face_down_puts_x_up_and_bottom_face_down_flips_z_up() {
        // Left (-X) face down: +X is up, with +Y across and +Z the other way across.
        let left = Frame3::from_face_down(Direction::parse("-X").unwrap());
        assert_eq!((left.u, left.v, left.w), ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
        let b = left.local_bounds([-14.0, -10.0, 0.0], [14.0, 10.0, 30.0]);
        assert_eq!((b.min, b.max), ([-10.0, 0.0, -14.0], [10.0, 30.0, 14.0]));
        // Top (+Z) face down: -Z is up, and the part's world Z range becomes a negative local w.
        let top = Frame3::from_face_down(Direction::parse("+Z").unwrap());
        assert_eq!((top.u, top.v, top.w), ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]));
        let t = top.local_bounds([-14.0, -10.0, 0.0], [14.0, 10.0, 30.0]);
        assert_eq!((t.min, t.max), ([-14.0, -10.0, -30.0], [14.0, 10.0, 0.0]));
        // A local box maps to the world box round it, whichever side is down.
        let (lo, hi) = left.world_box([-12.5, -3.0, -16.5], [13.5, 33.0, 17.5]);
        assert_eq!((lo, hi), ([-16.5, -12.5, -3.0], [17.5, 13.5, 33.0]));
    }
}
