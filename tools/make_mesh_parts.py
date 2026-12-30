#!/usr/bin/env python3
"""Writes the mesh test parts, a sphere on a foot, as OBJ files for the scripts in tools/parts/.

    python3 tools/make_mesh_parts.py OUTDIR             # the parts tools/make_test_parts.sh needs
    python3 tools/make_mesh_parts.py OUT.obj SIDES RINGS  # one of 2 x SIDES x RINGS triangles

The part is one closed surface turned about Z: a foot (radius 10, 6 mm high), a neck of radius 7
and a sphere of radius 15 centred at Z 22. All of it is our own geometry.
"""
import math
import os
import sys

FOOT_RADIUS, FOOT_HEIGHT, NECK_RADIUS = 10.0, 6.0, 7.0
SPHERE_RADIUS, SPHERE_Z = 15.0, 22.0


def profile(rings):
    """The outline's (radius, z) points, from the foot up, `rings` of them; the pole is apart."""
    points = [(FOOT_RADIUS, 0.0), (FOOT_RADIUS, FOOT_HEIGHT), (NECK_RADIUS, FOOT_HEIGHT)]
    start = math.asin(NECK_RADIUS / SPHERE_RADIUS)
    on_sphere = rings - len(points)
    for i in range(on_sphere):
        a = start + (math.pi - start) * i / on_sphere
        points.append((SPHERE_RADIUS * math.sin(a), SPHERE_Z - SPHERE_RADIUS * math.cos(a)))
    return points


def figure(sides, rings):
    """Vertices and triangles, 2 x sides x rings of them, facing outward."""
    outline = profile(rings)
    vertices = [(0.0, 0.0, 0.0)]
    for r, z in outline:
        for j in range(sides):
            t = 2 * math.pi * j / sides
            vertices.append((r * math.cos(t), r * math.sin(t), z))
    vertices.append((0.0, 0.0, SPHERE_Z + SPHERE_RADIUS))
    pole = len(vertices) - 1

    def at(ring, side):
        return 1 + ring * sides + side % sides

    triangles = []
    for j in range(sides):
        triangles.append((0, at(0, j + 1), at(0, j)))
        for i in range(rings - 1):
            triangles.append((at(i, j), at(i, j + 1), at(i + 1, j + 1)))
            triangles.append((at(i, j), at(i + 1, j + 1), at(i + 1, j)))
        triangles.append((at(rings - 1, j), at(rings - 1, j + 1), pole))
    return vertices, triangles


def without_base(mesh):
    """The figure with its flat base left out: an open mesh."""
    vertices, triangles = mesh
    return vertices, [t for t in triangles if t[0] != 0]


def cube(low, high, inward=False):
    corners = [tuple(high if i >> axis & 1 else low for axis in range(3)) for i in range(8)]
    quads = [(0, 2, 3, 1), (4, 5, 7, 6), (0, 1, 5, 4), (2, 6, 7, 3), (0, 4, 6, 2), (1, 3, 7, 5)]
    triangles = [t for a, b, c, d in quads for t in ((a, b, c), (a, c, d))]
    return corners, [(a, c, b) if inward else (a, b, c) for a, b, c in triangles]


def hollow_cube():
    """A 20 mm cube with a 10 mm hollow closed up inside it."""
    (outer, faces), (inner, inside) = cube(0.0, 20.0), cube(5.0, 15.0, inward=True)
    return outer + inner, faces + [tuple(i + len(outer) for i in t) for t in inside]


def opposite_cubes():
    """Two 20 mm cubes 20 mm apart, the second inside out: their signed volumes cancel."""
    (first, faces), (second, inside_out) = cube(0.0, 20.0), cube(0.0, 20.0, inward=True)
    moved = [(x + 40.0, y, z) for x, y, z in second]
    return first + moved, faces + [tuple(i + len(first) for i in t) for t in inside_out]


def edge_cubes():
    """Two 20 mm cubes that touch along one edge and share its two corners: four faces meet there."""
    (first, faces), (second, others) = cube(0.0, 20.0), cube(0.0, 20.0)
    moved = [(x + 20.0, y + 20.0, z) for x, y, z in second]
    corners = first + [p for p in moved if p not in first]
    return corners, faces + [tuple(corners.index(moved[i]) for i in t) for t in others]


def prism():
    """A 32-sided prism, 10 mm in radius and 20 mm high: its facets are 0.048 mm off a cylinder."""
    n = 32
    ring = [(10 * math.cos(2 * math.pi * i / n), 10 * math.sin(2 * math.pi * i / n)) for i in range(n)]
    corners = [(x, y, z) for z in (0.0, 20.0) for x, y in ring]
    ends = [t for i in range(1, n - 1) for t in ((0, i + 1, i), (n, n + i, n + i + 1))]
    sides = [t for i in range(n) for j in [(i + 1) % n] for t in ((i, j, n + j), (i, n + j, n + i))]
    return corners, ends + sides


def flat_tetrahedron():
    """A tetrahedron whose four corners lie on one slanted plane: closed, with nothing inside."""
    corners = [(0.0, 0.0, 0.0), (20.0, 0.0, 10.0), (0.0, 20.0, 0.0), (20.0, 20.0, 10.0)]
    return corners, [(0, 2, 1), (0, 1, 3), (0, 3, 2), (1, 2, 3)]


def pyramid():
    """A leaning pyramid, 20,000 mm3: half a turn about X, Y or Z keeps the size of its box."""
    corners = [(0.0, 0.0, 0.0), (40.0, 0.0, 0.0), (40.0, 30.0, 0.0), (0.0, 30.0, 0.0), (10.0, 8.0, 50.0)]
    return corners, [(0, 2, 1), (0, 3, 2), (0, 1, 4), (1, 2, 4), (2, 3, 4), (3, 0, 4)]


def block(x, y, z):
    """A box from the origin, x * y * z mm3."""
    corners, triangles = cube(0.0, 1.0)
    return [(x * a, y * b, z * c) for a, b, c in corners], triangles


def fine_block(n, x, y, z):
    """A box of x * y * z mm3 whose top and bottom are n x n squares of two triangles, and its sides n
    strips: 4 n n + 8 n triangles that 12 could do."""
    corners = [(x * i / n, y * j / n, h) for h in (0.0, z) for i in range(n + 1) for j in range(n + 1)]
    top = (n + 1) ** 2

    def at(i, j):
        return i * (n + 1) + j

    triangles = []
    for i in range(n):
        for j in range(n):
            a, b, c, d = at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)
            triangles += [(a, c, b), (a, d, c), (top + a, top + b, top + c), (top + a, top + c, top + d)]
        for a, b in ((at(i, 0), at(i + 1, 0)), (at(n, i), at(n, i + 1)), (at(i + 1, n), at(i, n)), (at(0, i + 1), at(0, i))):
            triangles += [(a, b, top + b), (a, top + b, top + a)]
    return corners, triangles


def bowl(n=48):
    """An open bowl turned about Z, n-sided: 60 mm high, 100 mm wide at its mouth, with a 6 mm floor."""
    outline = [(0.0, 0.0), (30.0, 0.0), (50.0, 60.0), (44.0, 60.0), (25.0, 6.0), (0.0, 6.0)]
    corners, triangles, rows = [], [], []
    for r, z in outline:
        around = [2 * math.pi * k / n for k in range(n if r else 1)]
        rows.append([len(corners) + k % len(around) for k in range(n)])
        corners += [(r * math.cos(t), r * math.sin(t), z) for t in around]
    for a, b in zip(rows, rows[1:]):
        for k in range(n):
            m = (k + 1) % n
            triangles += [t for t in ((a[k], a[m], b[m]), (a[k], b[m], b[k])) if len(set(t)) == 3]
    return corners, triangles


def write(path, vertices, triangles):
    with open(path, "w") as f:
        f.write("o Figure\n")
        for v in vertices:
            f.write("v %.6f %.6f %.6f\n" % v)
        for t in triangles:
            f.write("f %d %d %d\n" % tuple(i + 1 for i in t))


def volume(sides, rings):
    """The part's volume, by hand: frustums on a regular polygon, and the cone at the pole."""
    share = sides / 2 * math.sin(2 * math.pi / sides)
    outline = profile(rings) + [(0.0, SPHERE_Z + SPHERE_RADIUS)]
    return sum(share * (z1 - z0) * (r0 * r0 + r0 * r1 + r1 * r1) / 3
               for (r0, z0), (r1, z1) in zip(outline, outline[1:]))


def main():
    if len(sys.argv) == 4:
        sides, rings = int(sys.argv[2]), int(sys.argv[3])
        write(sys.argv[1], *figure(sides, rings))
        print("%d triangles, %.3f mm3" % (2 * sides * rings, volume(sides, rings)))
        return
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    for name, mesh in (
        ("mesh-figure-800", figure(20, 20)),
        ("mesh-figure-5000", figure(50, 50)),
        ("mesh-figure-20000", figure(100, 100)),
        ("mesh-figure-open", without_base(figure(20, 20))),
        ("mesh-hollow-cube", hollow_cube()),
        ("mesh-opposite-cubes", opposite_cubes()),
        ("mesh-edge-cubes", edge_cubes()),
        ("mesh-cube", cube(0.0, 20.0)),
        ("mesh-prism", prism()),
        ("mesh-flat", flat_tetrahedron()),
        ("mesh-pyramid", pyramid()),
        # A box of 2 x 1 x 0.5 inches, and one of 50 x 40 x 30 mm: read as mm and as inches.
        ("mesh-box-2-x-1-inches", block(2.0, 1.0, 0.5)),
        ("mesh-box-50-x-40", block(50.0, 40.0, 30.0)),
        # 16,896 triangles and 8,450 corners: a little over what a plugin can read.
        ("mesh-bowl", bowl()),
        ("mesh-box-too-fine", fine_block(64, 50.0, 40.0, 30.0)),
    ):
        write(os.path.join(out, name + ".obj"), *mesh)


if __name__ == "__main__":
    main()
