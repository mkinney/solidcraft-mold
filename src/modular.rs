//! A mold box planned from a reusable, snap-together kit (issue #5): the BBDINO adjustable mold
//! housing kit first, with room for a second kit beside it in [`KITS`]. The part stands on the
//! base plate, the box's open side down, up is +Z. The tool picks the smallest box in each
//! direction from the kit's pieces and the number of layers for the fill height, makes the box
//! walls as plain bodies (no snap ridges) and the silicone block with the part cut out, and says
//! the pieces, the layers, the kits and how much silicone to mix. The layout is worked out from
//! numbers alone ([`layout`]) and unit tested natively.

use crate::blocks;
use crate::casting::{flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run, step};
use crate::plan;
use serde_json::{Value, json};

/// One reusable, snap-together mold box kit: its pieces and their sizes, in mm.
#[derive(Clone, Copy, Debug)]
pub struct Kit {
    /// What the reply calls it.
    pub name: &'static str,
    /// Corners in one kit; every layer needs its own four.
    pub corners: usize,
    /// Two-inch blocks in one kit.
    pub two_inch_blocks: usize,
    /// One-inch blocks in one kit.
    pub one_inch_blocks: usize,
    /// The inside height of one layer (published 2.5 in).
    pub layer_height: f64,
    /// A two-inch block's width (measured 50.43 to 50.61).
    pub two_inch: f64,
    /// A one-inch block's width (measured 25.32 to 25.46).
    pub one_inch: f64,
    /// A corner's length along each side (published 1 in).
    pub corner: f64,
    /// The blocks' depth, smooth face to back edge (measured).
    pub depth: f64,
}

/// The presets. The first is the BBDINO adjustable mold housing kit, measured with calipers for
/// the issue; a second kit is another entry here, and the reply names the one used.
pub const KITS: &[Kit] = &[Kit {
    name: "BBDINO adjustable mold housing kit",
    corners: 4,
    two_inch_blocks: 8,
    one_inch_blocks: 4,
    layer_height: 63.5,
    two_inch: 50.5,
    one_inch: 25.4,
    corner: 25.4,
    depth: 18.1,
}];

/// The inside length of a side: two corners, then the blocks between them.
pub fn side_length(kit: &Kit, two: usize, one: usize) -> f64 {
    2.0 * kit.corner + kit.two_inch * two as f64 + kit.one_inch * one as f64
}

/// One side of a box: its inside length and the blocks it is built from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Side {
    length: f64,
    two: usize,
    one: usize,
}

impl Side {
    fn pieces(self) -> usize {
        self.two + self.one
    }
}

/// One small tolerance (mm) wherever a size is rounded up to whole pieces or layers, so a
/// measurement a hair over a whole number (127.00000000000003 mm for two 63.5 mm layers) does
/// not add a piece.
const EPS: f64 = 1e-6;

/// Every side of the kit at least `need` long. Opposite sides use the same blocks, so the blocks
/// go in pairs: a side is one of a pair.
fn sides(kit: &Kit, need: f64) -> Vec<Side> {
    let mut found = Vec::new();
    for two in 0..=kit.two_inch_blocks {
        for one in 0..=kit.one_inch_blocks {
            let length = side_length(kit, two, one);
            if length + EPS >= need {
                found.push(Side { length, two, one });
            }
        }
    }
    found
}

/// The box: the smallest sides that fit the part, and the layers for the fill height. One kit
/// makes one layer (its own four corners, whatever blocks are left over).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub inside_x: f64,
    pub inside_y: f64,
    pub layers: usize,
    pub box_height: f64,
    pub corners: usize,
    pub two_inch_blocks: usize,
    pub one_inch_blocks: usize,
    pub kits: usize,
}

/// The smallest box in each direction that fits, chosen over every combination the kit can build
/// (the obvious choice per direction can use blocks the pairs do not have). Refused, with the
/// reason and the fix, when one kit's blocks cannot make a layer.
pub fn layout(kit: &Kit, need_x: f64, need_y: f64, fill: f64) -> Result<Layout, String> {
    let r = plan::round;
    let mut best: Option<(Layout, Side, Side)> = None;
    let mut best_key = (f64::INFINITY, f64::INFINITY, usize::MAX);
    for sx in sides(kit, need_x) {
        for sy in sides(kit, need_y) {
            // The blocks go in pairs, and one kit makes one layer.
            if 2 * (sx.two + sy.two) > kit.two_inch_blocks
                || 2 * (sx.one + sy.one) > kit.one_inch_blocks
            {
                continue;
            }
            let layers = (((fill - EPS) / kit.layer_height).ceil() as usize).max(1);
            // Every layer needs its own four corners, and one kit makes one layer: a kit with
            // fewer corners than that needs more than one kit a layer.
            let kits_per_layer = 4_usize.div_ceil(kit.corners);
            let lay = Layout {
                inside_x: sx.length,
                inside_y: sy.length,
                layers,
                box_height: layers as f64 * kit.layer_height,
                corners: 4 * layers,
                two_inch_blocks: 2 * (sx.two + sy.two) * layers,
                one_inch_blocks: 2 * (sx.one + sy.one) * layers,
                kits: layers * kits_per_layer,
            };
            // The smallest box in each direction: the least area, then the shorter pair of sides,
            // then the fewest blocks.
            let key = (
                sx.length * sy.length,
                sx.length + sy.length,
                sx.pieces() + sy.pieces(),
            );
            let better = key.0 < best_key.0 - 1e-9
                || ((key.0 - best_key.0).abs() <= 1e-9
                    && (key.1, key.2) < (best_key.1, best_key.2));
            if better {
                best_key = key;
                best = Some((lay, sx, sy));
            }
        }
    }
    let (lay, _, _) = best.ok_or_else(|| {
        format!(
            "the box needs sides of {} mm and {} mm inside: a side of the {} is two corners ({} mm) plus its blocks, opposite sides use the same blocks so the blocks go in pairs, and one kit makes one layer with {} two-inch and {} one-inch blocks, so one kit cannot make this box: use a smaller silicone thickness, or a kit with longer sides",
            r(need_x), r(need_y), kit.name, r(2.0 * kit.corner), kit.two_inch_blocks, kit.one_inch_blocks
        )
    })?;
    Ok(lay)
}

/// The silicone to mix: the inside area up to the fill height, less the part, in ml.
pub fn silicone_ml(inside_x: f64, inside_y: f64, fill: f64, part_volume: f64) -> f64 {
    (inside_x * inside_y * fill - part_volume).max(0.0) / 1000.0
}

/// The layers a box needs to be twice the height of the silicone, for degassing it in the box.
pub fn degas_layers(kit: &Kit, fill: f64) -> usize {
    (((2.0 * fill - EPS) / kit.layer_height).ceil() as usize).max(1)
}

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    pub gap: f64,
    pub density: f64,
    pub blocks: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        Ok(Options {
            body: host::picked_bodies(p, "body")?,
            gap: positive(p, "gap", 12.7)?,
            density: num(p, "density", 1.08).clamp(0.5, 3.0),
            blocks: flag(p, "blocks", false),
        })
    }
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let kit = &KITS[0];
    let parts = host::parts(&o.body, false)?;
    let part = &parts[0];
    step(0.0, "Reading the part")?;
    let (min, max, part_volume) = host::solid_box(part)?;

    // The part stands on the base plate: the box's inside is the silicone thickness all round and
    // over it, and the layers follow the fill height.
    let need = [max[0] - min[0] + 2.0 * o.gap, max[1] - min[1] + 2.0 * o.gap];
    let fill = max[2] - min[2] + o.gap;
    let lay = layout(kit, need[0], need[1], fill).map_err(PluginError::Unsupported)?;

    let (cx, cy) = ((min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0);
    let (hx, hy) = (lay.inside_x / 2.0, lay.inside_y / 2.0);
    let z0 = min[2];
    let top = z0 + lay.box_height;

    step(0.3, "Making the box walls")?;
    let mut walls = blocks::make_walls(kit, o.blocks, &lay, cx, cy, z0, top)?;

    step(0.6, "Making the silicone")?;
    // The silicone from the part's base (the base plate) to the fill height, with the part cut
    // out of it (the part stays where it is): no silicone lies under the part.
    let mut silicone = host::block(
        [cx - hx, cy - hy, z0],
        [cx + hx, cy + hy, z0 + fill],
        "Silicone",
    )?;
    // The cut can leave pieces of silicone that open only onto the base plate (a hollow under the
    // part): silicone cannot flow into them when the box is poured. The pieces' names are not
    // fixed: the cut can leave the block's name on a piece that is not the one that can be
    // poured, and a body that is gone cannot be coloured. Read the names back, measure the
    // pieces, and pick the body that is the pourable silicone by what it is (the one that
    // reaches the top of the fill), not by its name: delete the others, and use the survivor's
    // own name for everything after (colour, rename, report).
    let names_before = run("inspect.measure", json!({"names_only": true}))?;
    run(
        "solid.combine",
        json!({"target": silicone, "tools": [part], "operation": "cut", "keep_tools": true}),
    )?;
    let names_after = run("inspect.measure", json!({"names_only": true}))?;
    let listed = |m: &Value| -> Vec<String> {
        m["bodies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|b| b["name"].as_str().map(str::to_string))
            .collect()
    };
    let before = listed(&names_before);
    let after = listed(&names_after);
    let pieces: Vec<String> = after.iter().filter(|n| !before.contains(n)).cloned().collect();
    let mut removed_ml = 0.0;
    if !pieces.is_empty() {
        // The block's own name may now belong to a piece that is not the survivor, or to no
        // piece at all: measure the pieces that are there, whatever they are named.
        let mut measured = vec![silicone.clone()];
        measured.extend(pieces);
        measured.retain(|n| after.contains(n));
        let m = run("inspect.measure", json!({"bodies": measured}))?;
        let mut kept: Option<String> = None;
        for name in &measured {
            let b = m["bodies"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|b| b["name"] == *name);
            let top = b.and_then(|b| host::triple(&b["bbox"]["max"])).map(|t| t[2]);
            match top {
                Some(top) if top >= z0 + fill - 1e-6 => {
                    if kept.is_none() {
                        kept = Some(name.clone());
                    }
                }
                Some(_) => {
                    removed_ml += b.and_then(|b| b["volume_mm3"].as_f64()).unwrap_or(0.0) / 1000.0;
                    run("solid.remove", json!({"bodies": [name]}))?;
                }
                None => {
                    return Err(PluginError::Trap(format!("`{name}` could not be measured")));
                }
            }
        }
        // The pourable silicone is the piece that reaches the top of the fill: whatever name the
        // cut left on it, that body is the one the run keeps, and the others are gone.
        silicone = kept.ok_or_else(|| {
            PluginError::Unsupported(
                "the silicone came out in pieces that do not reach the top of the fill, so nothing can be poured from the box: this should not happen for a part with silicone round it; re-run the tool, and if it happens again, report it".into(),
            )
        })?;
        // The survivor may carry any name the cut gave it: give it the name the report uses (the
        // pieces deleted above are gone, so the name is free; a body already named so keeps it).
        silicone = host::rename(&silicone, "Silicone")?;
    }

    blocks::colour(&walls, "#9aa5b1")?;
    host::colour(&silicone, "#b9ddf8")?;
    step(1.0, "Done")?;
    blocks::reveal(&walls, &silicone)?;

    let r = plan::round;
    let ml = (silicone_ml(lay.inside_x, lay.inside_y, fill, part_volume) - removed_ml).max(0.0);
    let in_box = (ml * 10.0).round() / 10.0;
    let grams = (ml * o.density).round();
    let mixed = (ml * 1.1).ceil() as usize;
    let mixed_grams = (mixed as f64 * o.density).round();
    let part_ml = (part_volume / 100.0).round() / 10.0;
    let mut notes = vec![
        format!(
            "{} ml in the box (about {} g); mix {} ml, about {} g (10 % extra), and pour it to {} mm above the part",
            in_box,
            grams,
            mixed,
            mixed_grams,
            r(o.gap)
        ),
        format!("the box holds {in_box} ml of silicone round a {part_ml} ml part"),
        "the box has no bottom: set it on tape, film or a board, sealed well, before you pour"
            .to_string(),
    ];
    if removed_ml > 0.0 {
        notes.push(format!(
            "the hollow under the part stays empty: silicone cannot flow into a hollow that opens only onto the base plate, so about {} ml under the part stays empty: turn the part over, or plug the hollow with clay before you pour",
            r(removed_ml)
        ));
    }
    notes.extend(std::mem::take(&mut walls.note));
    let degas = degas_layers(kit, fill);
    if degas > lay.layers {
        notes.push(format!(
            "if you degas the silicone in the box, the maker's leaflet asks for a box twice the height of the silicone: {} mm, so {} layers (this box is {} layers, {} mm high)",
            r(2.0 * fill), degas, lay.layers, r(lay.box_height)
        ));
    }
    // One plain hint when the box is more than an inch longer than the part and its gap need in
    // a direction: the empty side can be filled with a block to save silicone.
    if lay.inside_x - need[0] > kit.one_inch + EPS || lay.inside_y - need[1] > kit.one_inch + EPS {
        notes.push("You can fill the empty side with a block to save silicone.".to_string());
    }
    Ok(json!({
        "summary": format!(
            "Made a {} x {} mm box, {} layers ({} mm high), round {part}: {} corners, {} two-inch blocks, {} one-inch blocks, {} kits; mix {} ml (10 % extra) of silicone",
            r(lay.inside_x), r(lay.inside_y), lay.layers, r(lay.box_height), lay.corners, lay.two_inch_blocks, lay.one_inch_blocks, lay.kits, mixed
        ),
        "part": part,
        "kit": kit.name,
        "host_calls": host::calls(),
        "bodies": {"walls": walls.value(), "silicone": silicone},
        "inside_mm": [r(lay.inside_x), r(lay.inside_y), r(lay.box_height)],
        "fill_to": r(fill),
        "layers": lay.layers,
        "pieces": {
            "corners": lay.corners,
            "two_inch_blocks": lay.two_inch_blocks,
            "one_inch_blocks": lay.one_inch_blocks,
            "kits": lay.kits,
        },
        "silicone_ml": in_box,
        "silicone_g": (ml * o.density).round(),
        "notes": notes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit() -> Kit {
        KITS[0]
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} is not {b}");
    }

    #[test]
    fn a_side_is_two_corners_plus_its_blocks() {
        close(side_length(&kit(), 0, 0), 50.8);
        close(side_length(&kit(), 1, 0), 101.3);
        close(side_length(&kit(), 0, 1), 76.2);
        close(side_length(&kit(), 2, 1), 177.2);
    }

    #[test]
    fn the_smallest_sides_that_fit() {
        // 40 mm needs no blocks: just the two corners of a side.
        let lay = layout(&kit(), 40.0, 40.0, 30.0).unwrap();
        close(lay.inside_x, 50.8);
        close(lay.inside_y, 50.8);
        assert_eq!((lay.two_inch_blocks, lay.one_inch_blocks), (0, 0));
        assert_eq!((lay.layers, lay.kits), (1, 1));
        // 60 mm: one one-inch block a side beats a two-inch one.
        let lay = layout(&kit(), 60.0, 60.0, 30.0).unwrap();
        close(lay.inside_x, 76.2);
        assert_eq!((lay.two_inch_blocks, lay.one_inch_blocks), (0, 4));
        // 160 by 60: a two-inch and a one-inch block along x, one one-inch along y.
        let lay = layout(&kit(), 160.0, 60.0, 30.0).unwrap();
        close(lay.inside_x, 177.2);
        close(lay.inside_y, 76.2);
        assert_eq!((lay.two_inch_blocks, lay.one_inch_blocks), (4, 4));
    }

    #[test]
    fn the_worked_example_of_the_issue() {
        // A fluted cup, 61 mm across and 70 mm tall, 93.8 cm3, with 12.7 mm of silicone round it
        // and above it: it needs 86.4 mm inside. A 3 inch side (76.2) is too small, so 4 x 4 in:
        // 101.3 mm square. Fill height 82.7 mm, so 2 layers: 8 corners and 8 two-inch blocks,
        // which is 2 kits.
        let lay = layout(&kit(), 61.0 + 2.0 * 12.7, 61.0 + 2.0 * 12.7, 70.0 + 12.7).unwrap();
        close(lay.inside_x, 101.3);
        close(lay.inside_y, 101.3);
        assert_eq!(lay.layers, 2);
        close(lay.box_height, 127.0);
        assert_eq!(
            (
                lay.corners,
                lay.two_inch_blocks,
                lay.one_inch_blocks,
                lay.kits
            ),
            (8, 8, 0, 2)
        );
        // Silicone: 101.3 x 101.3 x 82.7 mm less the cup: about 755 ml, or about 815 g at 1.08.
        let ml = silicone_ml(lay.inside_x, lay.inside_y, 82.7, 93_800.0);
        close(ml, 754.841763);
        close(ml * 1.08, 815.229104);
    }

    #[test]
    fn the_layers_follow_the_fill_height() {
        // One layer is exactly 63.5 mm; a hair more is two.
        assert_eq!(layout(&kit(), 40.0, 40.0, 63.5).unwrap().layers, 1);
        assert_eq!(layout(&kit(), 40.0, 40.0, 63.51).unwrap().layers, 2);
        // Degassing wants a box twice the height of the silicone.
        assert_eq!(degas_layers(&kit(), 82.7), 3);
        assert_eq!(degas_layers(&kit(), 30.0), 1);
    }

    #[test]
    fn a_hair_over_a_whole_number_does_not_add_a_layer() {
        // The kernel measures the cup 70.00000000000003 mm tall: with 57 mm of silicone over
        // it the fill is 127.00000000000003 mm, which is two layers exactly, not three, and
        // degassing it wants four layers, not five.
        let fill = 70.00000000000003 + 57.0;
        assert_eq!(fill, 127.00000000000003);
        let lay = layout(&kit(), 61.0 + 2.0 * 57.0, 61.0 + 2.0 * 57.0, fill).unwrap();
        assert_eq!(lay.layers, 2);
        close(lay.box_height, 127.0);
        assert_eq!(degas_layers(&kit(), fill), 4);
    }

    #[test]
    fn the_search_finds_a_box_the_obvious_choice_misses() {
        // 127 mm a side: the smallest side that fits is three one-inch blocks (127.0), but the
        // pairs do not have six of them; two two-inch blocks a side (151.8) do.
        let lay = layout(&kit(), 127.0, 127.0, 30.0).unwrap();
        close(lay.inside_x, 151.8);
        close(lay.inside_y, 151.8);
        assert_eq!((lay.two_inch_blocks, lay.one_inch_blocks), (8, 0));
    }

    #[test]
    fn a_box_too_big_for_one_kit_is_refused() {
        // 250 mm a side needs three two-inch blocks a side (six in all), or four one-inch ones
        // (eight), and the pairs only have four two-inch and two one-inch blocks a layer.
        let err = layout(&kit(), 250.0, 250.0, 30.0).unwrap_err();
        assert!(err.contains("one kit cannot make this box"), "{err}");
        // 400 mm a side is past what any layer of the kit can build.
        assert!(layout(&kit(), 400.0, 400.0, 30.0).is_err());
    }
}
