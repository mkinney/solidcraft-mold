#!/usr/bin/env python3
"""Draws the ribbon icons in assets/icons/: isometric, in SolidCraft's icon style and colour roles.

The app accepts only its own SVG subset (64 x 64 view box, absolute paths, colours by role), so
these are written from boxes and polygons rather than drawn by hand. Run it again after a change:
    python3 tools/make_icons.py
"""
import math
import os

INK = "#34465b"
P1, P2, P3 = "#e2e8ef", "#b8c3cf", "#8e9faf"   # passive faces: top, left, right
A1, A2, A3 = "#b9ddf8", "#328bd3", "#236ead"   # active (result) faces
STROKE = 'fill="none" stroke="%s" stroke-width="2.55" stroke-linejoin="round" stroke-linecap="round"'

K = math.cos(math.radians(30))


class Icon:
    def __init__(self, title, scale, ox, oy):
        self.title, self.s, self.ox, self.oy = title, scale, ox, oy
        self.items = []

    def p(self, x, y, z):
        return (self.ox + (x - y) * K * self.s, self.oy + (x + y) * 0.5 * self.s - z * self.s)

    def path(self, pts, attrs, close=True):
        self.items.append((pts, attrs, close))

    def poly(self, pts3, fill):
        self.path([self.p(*q) for q in pts3], 'fill="%s"' % fill)

    def outline(self, pts3, close=True, colour=INK):
        self.path([self.p(*q) for q in pts3], STROKE % colour, close)

    def box(self, x0, y0, z0, dx, dy, dz, faces=(P1, P2, P3), top=True):
        x1, y1, z1 = x0 + dx, y0 + dy, z0 + dz
        t, l, r = faces
        self.poly([(x0, y1, z0), (x1, y1, z0), (x1, y1, z1), (x0, y1, z1)], l)   # +y face, left
        self.poly([(x1, y0, z0), (x1, y1, z0), (x1, y1, z1), (x1, y0, z1)], r)   # +x face, right
        if top:
            self.poly([(x0, y0, z1), (x1, y0, z1), (x1, y1, z1), (x0, y1, z1)], t)
        self.outline([(x0, y0, z1), (x1, y0, z1), (x1, y0, z0), (x1, y1, z0), (x0, y1, z0), (x0, y1, z1)])
        self.outline([(x0, y1, z1), (x1, y1, z1), (x1, y0, z1)], close=False)
        self.outline([(x1, y1, z1), (x1, y1, z0)], close=False)

    def svg(self):
        # Fit the drawing to the view box, 4 units in from each edge (room for the strokes).
        xs = [x for pts, _, _ in self.items for x, _ in pts]
        ys = [y for pts, _, _ in self.items for _, y in pts]
        f = min(56 / (max(xs) - min(xs)), 56 / (max(ys) - min(ys)))
        dx = 32 - (max(xs) + min(xs)) / 2 * f
        dy = 32 - (max(ys) + min(ys)) / 2 * f
        lines = []
        for pts, attrs, close in self.items:
            d = "M" + "L".join("%.2f %.2f" % (x * f + dx, y * f + dy) for x, y in pts) + ("Z" if close else "")
            lines.append('<path d="%s" %s/>' % (d, attrs))
        body = "\n  ".join(lines)
        return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">\n  <title>%s</title>\n  %s\n</svg>\n'
                % (self.title, body))


def injection():
    # Core insert below, cavity insert lifted off it, the part (blue) between them and the
    # nozzle coming down into the sprue at the top.
    i = Icon("Injection mold", 2.55, 32, 22)
    i.box(0, 0, -9, 12, 12, 5)                                  # core insert
    i.box(3, 3, -4, 6, 6, 3.5, faces=(A1, A2, A3))          # the part
    i.box(0, 0, 2.5, 12, 12, 5)                                 # cavity insert, lifted
    # Sprue hole in the top and the nozzle above it.
    cx, cy, z = 6, 6, 7.5
    hole = [(cx - 1.2, cy, z), (cx, cy - 1.2, z), (cx + 1.2, cy, z), (cx, cy + 1.2, z)]
    i.poly(hole, P3)
    i.outline(hole)
    nx, ny = i.p(cx, cy, z)
    tip = ny - 1.5
    i.path([(nx - 7, tip - 18), (nx + 7, tip - 18), (nx + 2.2, tip - 3), (nx - 2.2, tip - 3)], 'fill="%s"' % A2)
    i.path([(nx - 7, tip - 18), (nx + 7, tip - 18), (nx + 2.2, tip - 3), (nx - 2.2, tip - 3)], STROKE % INK)
    i.path([(nx - 2.2, tip - 3), (nx + 2.2, tip - 3), (nx, tip)], 'fill="%s"' % A3)
    i.path([(nx - 2.2, tip - 3), (nx + 2.2, tip - 3), (nx, tip)], STROKE % INK)
    return i


def casting():
    # A two-part block mold, the halves side by side along the split, with resin (blue) pouring
    # into the spout in the top.
    i = Icon("Casting mold", 2.7, 30, 25)
    i.box(0, 0, -9, 6, 12, 10)                                  # back half
    i.box(7.2, 0, -9, 6, 12, 10)                                # front half
    cx, cy, z = 6.6, 6, 1
    spout = [(cx - 1.8, cy, z), (cx, cy - 1.8, z), (cx + 1.8, cy, z), (cx, cy + 1.8, z)]
    i.poly(spout, A3)
    i.outline(spout)
    sx, sy = i.p(cx, cy, z)
    # The stream from above and a drop.
    top = sy - 16
    i.path([(sx - 1.8, top), (sx + 1.8, top), (sx + 1.8, sy), (sx - 1.8, sy)], 'fill="%s"' % A2)
    i.path([(sx - 1.8, top), (sx - 1.8, sy)], STROKE % A3, close=False)
    i.path([(sx + 1.8, top), (sx + 1.8, sy)], STROKE % A3, close=False)
    return i


def silicone():
    # An open pour box, silicone (blue) filling it, the part standing up out of it.
    i = Icon("Silicone pour box", 2.75, 32, 26)
    w, t, h = 13, 1.4, 8
    x0 = y0 = 0
    # Outer walls (no top) and the rim.
    i.box(x0, y0, -h, w, w, h, top=False)
    rim_o = [(0, 0, 0), (w, 0, 0), (w, w, 0), (0, w, 0)]
    rim_i = [(t, t, 0), (w - t, t, 0), (w - t, w - t, 0), (t, w - t, 0)]
    i.poly(rim_o, P1)
    # Silicone surface a little below the rim, seen through the opening.
    i.poly(rim_i, P3)
    fill = [(t, t, -1.6), (w - t, t, -1.6), (w - t, w - t, -1.6), (t, w - t, -1.6)]
    i.poly([(t, t, 0), (t, t, -1.6), (w - t, t, -1.6), (w - t, t, 0)], P2)
    i.poly([(t, t, 0), (t, t, -1.6), (t, w - t, -1.6), (t, w - t, 0)], P3)
    i.poly(fill, A1)
    i.outline(rim_o)
    i.outline(rim_i)
    # The part: a post standing out of the silicone.
    i.box(w / 2 - 1.8, w / 2 - 1.8, -1.6, 3.6, 3.6, 7, faces=(P1, P2, P3))
    return i


def modular():
    # A box built from a snap-together kit: corner posts and blocks in two layers, open at the
    # top. The seams show the pieces; the preview only needs plain walls of the right size.
    i = Icon("Modular box", 2.75, 32, 26)
    w, h = 13, 9
    i.box(0, 0, -h, w, w, h, top=False)
    # The layer seam, halfway up the two faces seen.
    i.path([i.p(0, w, -h / 2), i.p(w, w, -h / 2)], STROKE % INK, close=False)
    i.path([i.p(w, 0, -h / 2), i.p(w, w, -h / 2)], STROKE % INK, close=False)
    # The block seams: a corner post at each end of a side, a block between.
    for t in (w / 4, 3 * w / 4):
        i.path([i.p(w, t, -h), i.p(w, t, 0)], STROKE % INK, close=False)
        i.path([i.p(t, w, -h), i.p(t, w, 0)], STROKE % INK, close=False)
    return i


def mold_ports():
    # A mold block seen from above with a funnel pour hole in the middle and two air vents.
    i = Icon("Pour and vent holes", 2.7, 32, 27)
    i.box(0, 0, -9, 13, 13, 7)
    z = -2.0
    cx, cy = 6.5, 6.5
    # Ring of the pour hole on the top face.
    def ring(r, zz, n=10):
        return [(cx + r * math.cos(2 * math.pi * k / n), cy + r * math.sin(2 * math.pi * k / n), zz) for k in range(n)]
    hole = ring(2.2, z)
    i.poly(hole, A3)
    i.outline(hole)
    # The funnel above it: a wider ring at the top joined to the hole.
    r0, r1, z1 = 2.2, 4.2, z + 9.0
    lo, hi = ring(r0, z), ring(r1, z1)
    for k in range(len(lo)):
        a, b = k, (k + 1) % len(lo)
        i.poly([lo[a], lo[b], hi[b], hi[a]], A2)
        i.outline([lo[a], lo[b], hi[b], hi[a]])
    i.poly(hi, A1)
    i.outline(hi)
    # Two thin vents at opposite corners of the top face.
    for (vx, vy) in ((2.6, 3.0), (10.4, 10.0)):
        vent = [(vx + 0.9 * math.cos(2 * math.pi * k / 8), vy + 0.9 * math.sin(2 * math.pi * k / 8), z) for k in range(8)]
        i.poly(vent, A3)
        i.outline(vent)
    return i


def blow_mold():
    # The two halves opened wide apart along x, and the bottle (blue) standing taller between.
    i = Icon("Blow mold", 2.6, 32, 26)
    i.box(0, 0, -8, 3.5, 12, 13)                                  # back half
    i.box(6.0, 3.2, -8, 5.6, 5.6, 11, faces=(A1, A2, A3))         # the bottle's body
    i.box(7.6, 4.8, 3, 2.4, 2.4, 3.5, faces=(A1, A2, A3))         # its neck
    i.box(14.5, 0, -8, 3.5, 12, 13)                               # front half
    return i


def vacuum_form():
    # A male plug (blue) on its base, the sheet (thin, light) drawn down over it and the base.
    i = Icon("Vacuum form", 2.6, 32, 26)
    i.box(0, 0, -6, 16, 16, 3)                                    # the base
    i.box(4, 4, -3, 8, 8, 6, faces=(A1, A2, A3))                  # the plug
    i.box(0, 0, 4.2, 16, 16, 0.6)                                 # the sheet above, coming down
    return i


def sand_frames():
    # The cope lifted off the drag, both open frames, the drag full of sand with the part (blue)
    # in it, and a lock on the near side: two blocks on the drag, the tongue on the cope.
    i = Icon("Sand casting frames", 2.6, 32, 26)
    w, t, h = 13, 1.5, 4.5

    def frame(z, inside):
        i.box(0, 0, z, w, w, h, top=False)
        rim_o = [(0, 0, z + h), (w, 0, z + h), (w, w, z + h), (0, w, z + h)]
        rim_i = [(t, t, z + h), (w - t, t, z + h), (w - t, w - t, z + h), (t, w - t, z + h)]
        i.poly(rim_o, P1)
        i.poly(rim_i, inside)
        i.outline(rim_o)
        i.outline(rim_i)

    frame(-h, P2)
    i.box(4.2, 4.2, 0, 4.6, 4.6, 1.6, faces=(A1, A2, A3))       # the part
    i.box(w, 3.2, -3, 1.3, 2, 3)                                # the drag's blocks
    i.box(w, 7.8, -3, 1.3, 2, 3)
    frame(10, P3)
    i.box(w, 5.5, 7, 1.3, 2, 6)                                 # the cope's tongue
    return i


def sand_core():
    # The bottom half of the core box, its groove open at the near end, and the core (blue) lifted
    # out over it.
    i = Icon("Sand core and its box", 2.6, 32, 26)
    w, d, r, y = 15, 11, 2.6, 5.5
    arc = lambda x, z, a, b, n=12: [(x, y + r * math.cos(math.radians(a + (b - a) * k / n)),
                                     z + r * math.sin(math.radians(a + (b - a) * k / n))) for k in range(n + 1)]
    i.box(0, 0, -5, w, d, 5)
    groove = [(1.8, y - r, 0), (w, y - r, 0)] + arc(w, 0, 180, 360) + [(1.8, y + r, 0)]
    i.poly(groove, P3)
    i.outline(groove)
    # The core: its side, seen from above, and its near end.
    z, x0, x1 = 7.5, 0.5, w + 1
    side = arc(x0, z, 135, -45) + arc(x1, z, -45, -225)
    i.poly(side, A1)
    i.outline(side)
    end = arc(x1, z, 0, 360, 24)[:-1]
    i.poly(end, A2)
    i.outline(end)
    return i


def sand_pattern():
    # A board with a notch in its near end, and the pattern's halves (blue) on its two sides.
    i = Icon("Sand pattern", 2.6, 32, 26)
    i.box(4, 4, -6, 6, 6, 4, faces=(A1, A2, A3))                  # the drag half, under the board
    i.box(0, 0, -2, 14, 14, 1.8)                                  # the board
    notch = [(11.8, 5, -0.2), (14, 5, -0.2), (14, 9, -0.2), (11.8, 9, -0.2)]
    i.poly(notch, P3)
    i.outline(notch)
    i.box(4, 4, -0.2, 6, 6, 5, faces=(A1, A2, A3))                # the cope half
    return i


def shell():
    # A thin shell in two halves, apart, each with its flange; the part (blue) between them.
    i = Icon("Rotocasting shell mold", 2.7, 32, 26)
    i.box(2.5, 2.5, -13, 8, 8, 5)                               # bottom half's shell
    i.box(0, 0, -8, 13, 13, 1.6)                                # its flange
    i.box(3.5, 3.5, -6.4, 6, 6, 4.5, faces=(A1, A2, A3))        # the part
    i.box(0, 0, 1.5, 13, 13, 1.6)                               # top half's flange, lifted
    i.box(2.5, 2.5, 3.1, 8, 8, 5)                               # its shell
    return i


def color_amounts():
    # A mixing cup of colored resin (blue) and a scoop of powder tipping into it.
    i = Icon("Color amounts", 2.7, 32, 28)
    w, t, h = 10, 1.2, 9
    i.box(0, 0, -h, w, w, h, top=False)
    rim_o = [(0, 0, 0), (w, 0, 0), (w, w, 0), (0, w, 0)]
    rim_i = [(t, t, 0), (w - t, t, 0), (w - t, w - t, 0), (t, w - t, 0)]
    i.poly(rim_o, P1)
    i.poly(rim_i, P3)
    fill = [(t, t, -2), (w - t, t, -2), (w - t, w - t, -2), (t, w - t, -2)]
    i.poly([(t, t, 0), (t, t, -2), (w - t, t, -2), (w - t, t, 0)], P2)
    i.poly([(t, t, 0), (t, t, -2), (t, w - t, -2), (t, w - t, 0)], P3)
    i.poly(fill, A2)
    i.outline(fill)
    i.outline(rim_o)
    i.outline(rim_i)
    # The scoop above the cup, and three grains falling from it.
    i.box(1, 3.5, 7, 6, 3, 1.6, faces=(A1, A2, A3))
    for gx, gy, gz in ((4.5, 5, 4.6), (5.4, 5.6, 2.8), (4.8, 4.6, 1.2)):
        grain = [(gx + 0.6 * math.cos(2 * math.pi * k / 6), gy + 0.6 * math.sin(2 * math.pi * k / 6), gz) for k in range(6)]
        i.poly(grain, A3)
        i.outline(grain)
    return i

def support_shell():
    # An open-top cradle with a foot flange, holding the cured silicone (blue) in its pocket;
    # the rim has two round finger notches.
    i = Icon("Support shell", 2.7, 32, 27)
    i.box(-1.6, -1.6, -9.5, 16.2, 16.2, 1.8)                  # foot flange
    w, t, h = 13, 1.7, 8
    i.box(0, 0, -7.7, w, w, h, top=False)
    rim_o = [(0, 0, 0.3), (w, 0, 0.3), (w, w, 0.3), (0, w, 0.3)]
    rim_i = [(t, t, 0.3), (w - t, t, 0.3), (w - t, w - t, 0.3), (t, w - t, 0.3)]
    i.poly(rim_o, P1)
    depth = 1.5
    inner = [(t, t, 0.3 - depth), (w - t, t, 0.3 - depth), (w - t, w - t, 0.3 - depth), (t, w - t, 0.3 - depth)]
    i.poly([(t, t, 0.3), (t, t, 0.3 - depth), (w - t, t, 0.3 - depth), (w - t, t, 0.3)], P2)
    i.poly([(t, t, 0.3), (t, t, 0.3 - depth), (t, w - t, 0.3 - depth), (t, w - t, 0.3)], P3)
    i.poly(inner, A1)
    i.outline(rim_o)
    i.outline(rim_i)
    return i


def mold_base():
    # A mold base opened: clamp plate, two risers and the B plate below with its guide pins (blue)
    # standing in it, and the A plate lifted off.
    i = Icon("Mold base", 2.6, 32, 26)
    i.box(0, 0, -14, 13, 13, 2)                                 # bottom clamp plate
    i.box(0, 0, -12, 3, 13, 4)                                  # risers
    i.box(10, 0, -12, 3, 13, 4)
    i.box(0, 0, -8, 13, 13, 5)                                  # B plate
    for x, y in ((1.5, 1.5), (9.5, 1.5), (1.5, 9.5), (9.5, 9.5)):
        i.box(x, y, -3, 2, 2, 4, faces=(A1, A2, A3))            # guide pins
    i.box(0, 0, 5, 13, 13, 5)                                   # A plate, lifted
    return i


def check_part():
    # The part (blue) under a magnifying glass: looked at before any mold is made.
    i = Icon("Check the part first", 2.7, 32, 27)
    i.box(0, 0, -8, 12, 12, 7, faces=(A1, A2, A3))
    cx, cy = i.p(8, 8, 3)
    ring = [(cx + 13 * math.cos(2 * math.pi * k / 20), cy + 13 * math.sin(2 * math.pi * k / 20)) for k in range(20)]
    c = math.cos(math.radians(45))
    x, y, w = cx + 13 * c, cy + 13 * c, 2.2
    grip = [(x + w * c, y - w * c), (x + 13 + w * c, y + 13 - w * c), (x + 13 - w * c, y + 13 + w * c), (x - w * c, y + w * c)]
    i.path(grip, 'fill="%s"' % P3)
    i.path(grip, STROKE % INK)
    i.path(ring, 'fill="%s"' % P1)
    i.path(ring, STROKE % INK)
    # A tick in the glass.
    i.path([(cx - 5.5, cy), (cx - 1.5, cy + 4.5), (cx + 6, cy - 5)], STROKE % A3, close=False)
    return i


def main():
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets", "icons")
    os.makedirs(out, exist_ok=True)
    for name, make in (("injection-mold", injection), ("casting-mold", casting), ("silicone-box", silicone), ("modular-box", modular), ("mold-ports", mold_ports),
                         ("blow-mold", blow_mold), ("vacuum-form", vacuum_form), ("sand-frames", sand_frames), ("sand-core", sand_core), ("sand-pattern", sand_pattern), ("shell-mold", shell),
                         ("color-amounts", color_amounts), ("support-shell", support_shell), ("check-part", check_part),
                         ("mold-base", mold_base)):
        with open(os.path.join(out, name + ".svg"), "w") as f:
            f.write(make().svg())


if __name__ == "__main__":
    main()
