//! The modular box's walls drawn as the kit's pieces: the "Show the blocks" option of the modular
//! box tool. Every corner and every straight block of the parts list, as its own body at its own
//! place and layer, named so a person can find it ("Corner 1, layer 1", "Long block 3, layer 2").
//!
//! The sizes are the kit's measured ones and nothing else: a corner is its own length along each
//! side by the layer's height, a block its measured width by the kit's depth by the layer's
//! height. In the hand the kit's corner is an L; drawn as a plain rectangle it stands as a square
//! post at the box's corner, so each straight block meets a gap where the kit's L would reach
//! round it: measured, not a duplicate, and no piece here can be printed into a working copy of
//! the kit. With the option off, or when a box needs more pieces than one run's host calls allow,
//! the walls are the plain ring the tool has always drawn.
//!
//! The layout of the pieces ([`plan`]) is pure and unit tested natively; [`make_walls`] makes the
//! bodies with host calls.

use crate::craft::plugin::types::PluginError;
use crate::host::{self, run};
use crate::modular::{Kit, Layout, side_length};
use serde_json::{Value, json};

/// The host calls a run may make at most.
const RUN_CALLS: usize = 256;
/// The host calls the rest of the modular box's run needs beside the pieces: reading the part and
/// its box, the silicone block and its cut and the pieces a hollow under the part can leave, the
/// two colours, the selection and the framing. Pieces past this reserve are not drawn.
const REST_OF_RUN: usize = 24;

/// One piece of the wall as it is drawn: a plain box at its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// What a person sees in the design: "Corner 1, layer 1".
    pub name: String,
    /// The piece's box in world coordinates.
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Piece {
    /// The piece's volume in mm3.
    #[cfg(test)]
    pub fn volume(&self) -> f64 {
        (self.max[0] - self.min[0]) * (self.max[1] - self.min[1]) * (self.max[2] - self.min[2])
    }
}

/// How many pieces a box draws: the parts list, exactly.
pub fn count(lay: &Layout) -> usize {
    lay.corners + lay.two_inch_blocks + lay.one_inch_blocks
}

/// Whether a run can draw `n` pieces and still make the rest of the box.
pub fn fits(n: usize) -> bool {
    n + REST_OF_RUN <= RUN_CALLS
}

/// Which walls a run draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Draw {
    /// The pieces of the parts list, as bodies.
    Pieces,
    /// The plain ring of the kit's depth, as one body.
    Plain,
}

/// The choice: the pieces when the option is on and they fit a run's host calls, the plain ring
/// otherwise.
pub fn choose(blocks: bool, pieces: usize) -> Draw {
    if blocks && fits(pieces) {
        Draw::Pieces
    } else {
        Draw::Plain
    }
}

/// The reply's note when the pieces did not fit and the plain walls were drawn instead.
pub fn too_many_note(n: usize) -> String {
    format!(
        "the box needs {n} pieces to draw as the kit's blocks, more than one run can draw: the walls are plain this time"
    )
}

/// The blocks one side of one layer is built from, from the side's inside length: a side is two
/// corners plus its blocks, so its length finds its own blocks.
fn side_blocks(kit: &Kit, length: f64) -> (usize, usize) {
    for two in 0..=kit.two_inch_blocks {
        for one in 0..=kit.one_inch_blocks {
            if (side_length(kit, two, one) - length).abs() < 1e-6 {
                return (two, one);
            }
        }
    }
    (0, 0)
}

/// The pieces of the box, in the order they are drawn: each layer's four corners from the
/// north-west round, then the long blocks and the short ones along the sides (north, south, east,
/// west), each side's blocks butting end to end in the middle of the side. The corners stand as
/// square posts at the box's corners, the corner's own length along each side; the blocks are the
/// kit's measured widths by its depth. Nothing lies in the box's inside: the silicone keeps its
/// volume.
pub fn plan(kit: &Kit, lay: &Layout, cx: f64, cy: f64, z0: f64) -> Vec<Piece> {
    let (hx, hy) = (lay.inside_x / 2.0, lay.inside_y / 2.0);
    let (c, d, h) = (kit.corner, kit.depth, kit.layer_height);
    let (sx_two, sx_one) = side_blocks(kit, lay.inside_x);
    let (sy_two, sy_one) = side_blocks(kit, lay.inside_y);
    let mut pieces = Vec::with_capacity(count(lay));
    for layer in 0..lay.layers {
        let (z, up) = (z0 + layer as f64 * h, z0 + (layer as f64 + 1.0) * h);
        let n = layer + 1;
        // The four corners: square posts at the box's corners, from the north-west round.
        for (i, corner) in
            [(-1.0f64, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)].into_iter().enumerate()
        {
            let x = if corner.0 < 0.0 { cx - hx - c } else { cx + hx };
            let y = if corner.1 < 0.0 { cy - hy - c } else { cy + hy };
            pieces.push(Piece {
                name: format!("Corner {}, layer {n}", i + 1),
                min: [x, y, z],
                max: [x + c, y + c, up],
            });
        }
        // The straight blocks: each side is one run of its long blocks then its short blocks,
        // laid end to end and centred in the side as a whole. North and south run along x,
        // east and west along y.
        let (mut next_two, mut next_one) = (1, 1);
        for side in 0..4 {
            let (along0, along1, across0, across1) = match side {
                0 => (cx - hx, cx + hx, cy + hy, cy + hy + d),
                1 => (cx - hx, cx + hx, cy - hy - d, cy - hy),
                2 => (cy - hy, cy + hy, cx + hx, cx + hx + d),
                _ => (cy - hy, cy + hy, cx - hx - d, cx - hx),
            };
            let (two, one) = if side < 2 { (sx_two, sx_one) } else { (sy_two, sy_one) };
            let run = two as f64 * kit.two_inch + one as f64 * kit.one_inch;
            let mut a0 = (along0 + along1) / 2.0 - run / 2.0;
            for (kind, width, taken, next) in [
                ("Long", kit.two_inch, two, &mut next_two),
                ("Short", kit.one_inch, one, &mut next_one),
            ] {
                for _ in 0..taken {
                    let (min, max) = if side < 2 {
                        ([a0, across0, z], [a0 + width, across1, up])
                    } else {
                        ([across0, a0, z], [across1, a0 + width, up])
                    };
                    pieces.push(Piece {
                        name: format!("{kind} block {next}, layer {n}"),
                        min,
                        max,
                    });
                    *next += 1;
                    a0 += width;
                }
            }
        }
    }
    pieces
}

/// The walls a run made: the plain ring, or the pieces of the parts list, and any note the reply
/// carries.
pub struct Walls {
    /// The plain wall body's name, when the plain ring was drawn.
    pub plain: Option<String>,
    /// The pieces' body names, when the blocks were drawn.
    pub pieces: Vec<String>,
    /// Notes for the reply (the fallback, when the pieces did not fit).
    pub note: Vec<String>,
}

impl Walls {
    /// Every body the walls are.
    pub fn all(&self) -> Vec<String> {
        let mut all = self.pieces.clone();
        if let Some(plain) = &self.plain {
            all.push(plain.clone());
        }
        all
    }

    /// The reply's `walls`: the one plain body, or the pieces.
    pub fn value(&self) -> Value {
        match &self.plain {
            Some(plain) => json!(plain),
            None => json!(self.pieces),
        }
    }
}

/// The walls: the pieces as bodies when the option is on and they fit a run's host calls, and the
/// plain ring of the kit's depth (open at the top and the bottom) otherwise, with the note saying
/// so and how many pieces the box needed when the pieces did not fit.
pub fn make_walls(
    kit: &Kit,
    blocks: bool,
    lay: &Layout,
    cx: f64,
    cy: f64,
    z0: f64,
    top: f64,
) -> Result<Walls, PluginError> {
    let pieces = plan(kit, lay, cx, cy, z0);
    match choose(blocks, count(lay)) {
        Draw::Pieces => {
            let mut names = Vec::with_capacity(pieces.len());
            for piece in &pieces {
                names.push(host::block(piece.min, piece.max, &piece.name)?);
            }
            Ok(Walls { plain: None, pieces: names, note: Vec::new() })
        }
        Draw::Plain => {
            let (hx, hy) = (lay.inside_x / 2.0, lay.inside_y / 2.0);
            let walls = host::block(
                [cx - hx - kit.depth, cy - hy - kit.depth, z0],
                [cx + hx + kit.depth, cy + hy + kit.depth, top],
                "Mold box",
            )?;
            let inside = host::block(
                [cx - hx, cy - hy, z0 - 1.0],
                [cx + hx, cy + hy, top + 1.0],
                "Mold box inside",
            )?;
            host::cut(&walls, &[&inside])?;
            let note = blocks.then(|| too_many_note(count(lay))).into_iter().collect();
            Ok(Walls { plain: Some(walls), pieces: Vec::new(), note })
        }
    }
}

/// Colours every wall body the one colour.
pub fn colour(walls: &Walls, colour: &str) -> Result<(), PluginError> {
    let bodies = walls.all();
    if bodies.is_empty() {
        return Ok(());
    }
    run("appearance.assign", json!({"bodies": bodies, "color": colour})).map(|_| ())
}

/// Selects what the run made and frames it: the walls and the silicone.
pub fn reveal(walls: &Walls, silicone: &str) -> Result<(), PluginError> {
    let all = walls.all();
    let mut shown: Vec<&str> = all.iter().map(String::as_str).collect();
    shown.push(silicone);
    host::reveal(&shown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modular::{KITS, layout};
    use serde_json::Value;

    fn kit() -> Kit {
        KITS[0]
    }

    // The cup of the issue's worked example: 101.3 mm square inside, 2 layers, 8 corners and 8
    // two-inch blocks (the parts list), so 24 pieces.
    fn cup() -> Layout {
        layout(&kit(), 61.0 + 2.0 * 12.7, 61.0 + 2.0 * 12.7, 70.0 + 12.7).unwrap()
    }

    #[test]
    fn the_pieces_match_the_parts_list() {
        let lay = cup();
        let pieces = plan(&kit(), &lay, 0.0, 0.0, 0.0);
        let has = |head: &str| pieces.iter().filter(|p| p.name.starts_with(head)).count();
        assert_eq!(has("Corner"), lay.corners);
        assert_eq!(has("Long block"), lay.two_inch_blocks);
        assert_eq!(has("Short block"), lay.one_inch_blocks);
        assert_eq!(pieces.len(), count(&lay));
        // Every piece is its own body, named so a person can find it.
        let mut names: Vec<&str> = pieces.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        let unique = names.len();
        names.dedup();
        assert_eq!(names.len(), unique, "two pieces share a name");
        assert!(pieces.iter().any(|p| p.name == "Corner 1, layer 1"));
        assert!(pieces.iter().any(|p| p.name == "Long block 4, layer 2"));
        // A box with short blocks too: the plate's box (126.7 x 50.8 inside, 1 layer) draws 4
        // corners, 2 long and 2 short blocks.
        let plate = layout(&kit(), 110.0, 48.0, 12.0).unwrap();
        let plate_pieces = plan(&kit(), &plate, 0.0, 0.0, 0.0);
        assert_eq!(count(&plate), 8);
        assert_eq!(plate_pieces.len(), 8);
        assert!(plate_pieces.iter().any(|p| p.name == "Short block 2, layer 1"));
    }

    #[test]
    fn the_pieces_volume_is_the_walls_volume() {
        let (kit, lay) = (kit(), cup());
        let pieces = plan(&kit, &lay, 10.0, -5.0, 3.0);
        let sum: f64 = pieces.iter().map(Piece::volume).sum();
        // The walls' volume is the parts list's: every corner and every block, once each, at its
        // measured size.
        let h = kit.layer_height;
        let expected = lay.corners as f64 * kit.corner * kit.corner * h
            + lay.two_inch_blocks as f64 * kit.two_inch * kit.depth * h
            + lay.one_inch_blocks as f64 * kit.one_inch * kit.depth * h;
        assert!((sum - expected).abs() < 1e-6, "{sum} is not {expected}");
        // No two pieces overlap ...
        for (i, a) in pieces.iter().enumerate() {
            for b in &pieces[i + 1..] {
                let overlap = (0..3).all(|k| a.min[k] < b.max[k] && b.min[k] < a.max[k]);
                assert!(!overlap, "{} overlaps {}", a.name, b.name);
            }
        }
        // ... and none lies in the box's inside, so the silicone keeps its volume.
        let (hx, hy) = (lay.inside_x / 2.0, lay.inside_y / 2.0);
        let (x0, x1, y0, y1) = (10.0 - hx, 10.0 + hx, -5.0 - hy, -5.0 + hy);
        for p in &pieces {
            let in_x = p.min[0] < x1 && x0 < p.max[0];
            let in_y = p.min[1] < y1 && y0 < p.max[1];
            assert!(
                !(in_x && in_y),
                "{} lies in the silicone's space",
                p.name
            );
        }
    }

    #[test]
    fn a_mixed_side_lays_its_blocks_end_to_end() {
        // The plate's box (126.7 x 50.8 inside, 1 layer) has a long and a short block on each
        // x side: the side is one run of the two blocks end to end, centred as a whole, so no
        // piece lies inside another and the pieces are still the walls' volume.
        let kit = kit();
        let lay = layout(&kit, 110.0, 48.0, 12.0).unwrap();
        let pieces = plan(&kit, &lay, 0.0, 0.0, 0.0);
        assert_eq!((lay.two_inch_blocks, lay.one_inch_blocks), (2, 2));
        // No two pieces overlap ...
        for (i, a) in pieces.iter().enumerate() {
            for b in &pieces[i + 1..] {
                let overlap = (0..3).all(|k| a.min[k] < b.max[k] && b.min[k] < a.max[k]);
                assert!(!overlap, "{} overlaps {}", a.name, b.name);
            }
        }
        // ... and the pieces' volume is the walls' volume: every corner and every block, once
        // each, at its measured size.
        let h = kit.layer_height;
        let sum: f64 = pieces.iter().map(Piece::volume).sum();
        let expected = lay.corners as f64 * kit.corner * kit.corner * h
            + lay.two_inch_blocks as f64 * kit.two_inch * kit.depth * h
            + lay.one_inch_blocks as f64 * kit.one_inch * kit.depth * h;
        assert!((sum - expected).abs() < 1e-6, "{sum} is not {expected}");
    }

    #[test]
    fn off_draws_the_plain_walls_of_today() {
        // "Show the blocks" is a tick box off by default: the dialog says so, the option reads
        // false when it is not there, and with it off the walls are the plain ring whatever the
        // box needs.
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let entry = manifest["runtime"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "modular-box")
            .unwrap();
        let blocks = &entry["input_schema"]["properties"]["blocks"];
        assert_eq!(blocks["type"], "boolean");
        assert_eq!(blocks["default"], false);
        let o = crate::modular::Options::read(&json!({"gap": 12.7, "density": 1.08})).unwrap();
        assert!(!o.blocks);
        assert_eq!(choose(false, 4), Draw::Plain);
        assert_eq!(choose(false, count(&cup())), Draw::Plain);
        // The plain walls are the ring the tool has always drawn: the kit's depth round the
        // inside, open at the top and the bottom.
        let lay = cup();
        let walls = make_walls_pure(&kit(), &lay);
        assert_eq!(walls.0, [-50.65 - 18.1, -50.65 - 18.1, 0.0]);
        assert_eq!(walls.1, [50.65 + 18.1, 50.65 + 18.1, 127.0]);
    }

    /// The plain ring's corners, as [`make_walls`] works them out (no host calls here).
    fn make_walls_pure(kit: &Kit, lay: &Layout) -> ([f64; 3], [f64; 3]) {
        let (hx, hy) = (lay.inside_x / 2.0, lay.inside_y / 2.0);
        (
            [-hx - kit.depth, -hy - kit.depth, 0.0],
            [hx + kit.depth, hy + kit.depth, lay.box_height],
        )
    }

    #[test]
    fn too_many_pieces_falls_back_to_the_plain_walls() {
        // A run may make at most 256 host calls; the rest of the run needs a reserve, so the
        // pieces stop where the reserve ends.
        assert!(fits(232));
        assert!(!fits(233));
        // The option on with pieces that fit draws them; past the reserve, the plain walls, and
        // the reply says how many pieces the box needed.
        assert_eq!(choose(true, 24), Draw::Pieces);
        assert_eq!(choose(true, 233), Draw::Plain);
        let note = too_many_note(240);
        assert!(note.contains("240"), "{note}");
        // The issue's cup at 15 layers (a fill of 950 mm) needs 240 pieces: past the reserve.
        let big = layout(&kit(), 170.0, 170.0, 950.0).unwrap();
        assert_eq!(big.layers, 15);
        assert_eq!(count(&big), 240);
        assert_eq!(choose(true, count(&big)), Draw::Plain);
    }
}
