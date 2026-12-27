//! Wooden frames for sand casting (a flask): the cope on top and the drag below, sized round a
//! part. Each is a plain frame of boards, open at the top and the bottom, with grooves round the
//! inside that the rammed sand grips, and locks on the two X ends: two blocks on the drag with a
//! slot between them, and one long block (the tongue) on the cope that drops into the slot. One
//! lock is off center and its tongue is narrower, so the cope does not close turned end for end:
//! off center alone is not enough, because equal tongues swap slots when the turned cope is slid
//! over by the offset. Nothing stops a quarter turn: the letters C and D on the front boards tell.
//!
//! As a choice, two round pins take the locks' place ([`Pins`]): a block on each end of both frames, the
//! pins tight in the drag's, a round hole in the cope's on the -X end and a slot along X on the +X end. The
//! slot takes up what the pins' distance is off, so any cope and any pattern board fits any drag. The pin in
//! the slot is thinner, so the cope does not close turned end for end.
//!
//! The sizes are worked out from numbers alone ([`layout`]), and so are the boxes the frames are
//! made of ([`Layout::boxes`]), their volumes and the cut list; [`make`] builds them, then reads
//! the bodies back (volume, overlap, openings) before it reports anything.

use crate::casting::{self, flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run, step};
use crate::invalid;
use crate::plan::{self, Bounds, Frame, Parting};
use crate::ports::{self, Direction};
use crate::survey::Survey;
use serde_json::{Value, json};
use std::f64::consts::PI;

const INCH: f64 = 25.4;

/// Standard boards, by nominal name and dressed dry width: US Forest Products Laboratory, "Wood
/// Handbook" (USDA Agriculture Handbook 72, 1974), table 5-5, page 5-12. The common even widths
/// from 4 in up; the 1 x 4 is the board of the frames this tool is based on.
const BOARDS: [(&str, f64); 5] =
    [("1 x 4", 3.5 * INCH), ("1 x 6", 5.5 * INCH), ("1 x 8", 7.25 * INCH), ("1 x 10", 9.25 * INCH), ("1 x 12", 11.25 * INCH)];
/// The dressed dry thickness of all of them (the same table).
const THICKNESS: f64 = 0.75 * INCH;

/// The one tolerance (mm) for rounding a size up: a need this little over a size still fits it,
/// so noise in a measured part doesn't take the next size.
const ROUND_UP_TOLERANCE: f64 = 1e-6;
/// The inside length and width go up to a whole number of these, so the boards are cut to marks
/// on a tape. Our choice.
const LENGTH_STEP: f64 = 0.25 * INCH;
/// How far off center the +X lock is, unless the lock blocks are narrower ([`Sizes::lock_offset`]):
/// the offset in the script this tool is based on.
const LOCK_OFFSET: f64 = INCH;
/// The tongues' widths over the drag's blocks': the wide one in the middle of the -X end, the
/// narrow one off center on the +X end. Together they are two blocks wide, so the frames have the
/// wood of two equal tongues. Our choice.
const WIDE_TONGUE: f64 = 4.0 / 3.0;
const NARROW_TONGUE: f64 = 2.0 / 3.0;
/// Extra sand to have ready, in percent of what the frames hold: for what is spilled and struck
/// off. Our choice.
const SAND_ALLOWANCE: f64 = 10.0;

/// The thinner pin's diameter over the thicker one's, how far a pin can be off along the slot each way (mm),
/// and the least wood round a hole (mm). Our choices.
const THIN_PIN: f64 = 2.0 / 3.0;
const SLOT_ROOM: f64 = 3.0;
const PIN_WOOD: f64 = 6.0;
/// How much shorter than its two holes a pin is at each end (mm). Our choice.
const PIN_SHORT: f64 = 1.0;

/// The marks (C and D) on the front (-Y) board: height, width, stroke and depth. Our choice.
const MARK_HEIGHT: f64 = INCH;
const MARK_WIDTH: f64 = 0.7 * INCH;
const MARK_STROKE: f64 = 0.2 * INCH;
pub const MARK_DEPTH: f64 = 0.1 * THICKNESS;

const GRID: usize = 32;
const MAX_GROOVES: u64 = 6;
const COPE_COLOUR: &str = "#d9b27c";
const DRAG_COLOUR: &str = "#a9793f";
const PIN_COLOUR: &str = "#8a8f98";

/// A setting that can't work: its field, and the reason with the fix.
type Refusal = (&'static str, String);

#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    pub side: f64,
    pub above: f64,
    pub below: f64,
    pub grooves: usize,
    pub groove_width: f64,
    pub groove_depth: f64,
    pub block_width: f64,
    pub block_height: f64,
    pub play: f64,
    pub screw: Option<f64>,
    /// The thicker pin's diameter, when pins take the locks' place.
    pub pin: Option<f64>,
}

impl Sizes {
    /// How far off center the +X lock is: well over the play, and little enough that the cope
    /// turned end for end has to be slid over by more than a board's thickness before its tongues
    /// pass outside the drag's blocks.
    fn lock_offset(&self) -> f64 {
        LOCK_OFFSET.min(NARROW_TONGUE * self.block_width)
    }

    /// How far what lines the frames up reaches into each frame from where they meet: a pin is shorter than its
    /// holes.
    pub fn reach(&self) -> f64 {
        self.block_height - if self.pin.is_some() { PIN_SHORT } else { 0.0 }
    }

    fn wide_tongue(&self) -> f64 {
        WIDE_TONGUE * self.block_width
    }

    fn narrow_tongue(&self) -> f64 {
        NARROW_TONGUE * self.block_width
    }
}

/// The two pins, the thick one on the -X end first, and what they go into above the drag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pins {
    pub at: [[f64; 2]; 2],
    pub diameter: [f64; 2],
    /// The round hole's diameter, and the slot's length (X) and width (Y).
    pub hole: f64,
    pub slot: [f64; 2],
}

#[derive(Clone, Debug)]
pub struct Options {
    pub body: Vec<String>,
    pub parting: Parting,
    pub sizes: Sizes,
    pub density: f64,
}

/// A number that has to lie in a range.
fn within(p: &Value, k: &str, d: f64, lo: f64, hi: f64) -> Result<f64, PluginError> {
    let x = num(p, k, d);
    if (lo..=hi).contains(&x) { Ok(x) } else { Err(invalid(k, format!("must be between {lo} and {hi}"))) }
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let parting = match p.get("parting").and_then(Value::as_str).unwrap_or("widest") {
            "widest" => Parting::Widest,
            "middle" => Parting::Middle,
            "height" => Parting::Height(num(p, "parting_height", 10.0)),
            other => return Err(invalid("parting", format!("`{other}` is not widest, middle or height"))),
        };
        let pin = match p.get("align").and_then(Value::as_str).unwrap_or("locks") {
            "locks" => None,
            "pins" => Some(within(p, "pin_diameter", 12.0, 5.0, 30.0)?),
            other => return Err(invalid("align", format!("`{other}` is not locks or pins"))),
        };
        if pin.is_some() && flag(p, "screw_holes", false) {
            return Err(invalid("screw_holes", "the screws go through the locks, and pins take the locks' place: turn the screw holes off, and clamp or weight the frames"));
        }
        Ok(Options {
            body: host::picked_bodies(p, "body")?,
            parting,
            sizes: Sizes {
                side: within(p, "sand_side", 50.8, 10.0, 1000.0)?,
                above: within(p, "sand_above", 50.8, 10.0, 1000.0)?,
                below: within(p, "sand_below", 50.8, 10.0, 1000.0)?,
                grooves: within(p, "grooves", 2.0, 0.0, MAX_GROOVES as f64)? as usize,
                groove_width: within(p, "groove_width", 6.35, 1.0, 50.0)?,
                groove_depth: positive(p, "groove_depth", 6.35)?,
                block_width: within(p, "block_width", 38.1, 15.0, 200.0)?,
                block_height: within(p, "block_height", 50.8, 10.0, 300.0)?,
                play: within(p, "play", 0.508, 0.1, 3.0)?,
                screw: if flag(p, "screw_holes", false) { Some(positive(p, "screw_hole_diameter", 4.5)?) } else { None },
                pin,
            },
            density: within(p, "sand_density", 1.6, 0.5, 5.0)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Half {
    Drag,
    Cope,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    New,
    Join,
    Cut,
}

/// One box of a frame, in world coordinates.
#[derive(Clone, Copy, Debug)]
struct Piece {
    half: Half,
    op: Op,
    min: [f64; 3],
    max: [f64; 3],
}

/// A place that must be open (or solid) in a frame as made.
#[derive(Clone, Debug)]
struct Probe {
    half: Half,
    what: String,
    at: [f64; 3],
    open: bool,
}

/// One line of the cut list: finished sizes, thickness x width x length.
#[derive(Clone, Debug, PartialEq)]
struct Cut {
    piece: &'static str,
    count: usize,
    board: &'static str,
    size: [f64; 3],
}

/// A lock: where its blocks start and end along X, the middle of its tongue in Y, and the
/// tongue's width.
#[derive(Clone, Copy, Debug)]
struct Lock {
    x: (f64, f64),
    y: f64,
    tongue: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    s: Sizes,
    /// The middle of the frames, in X and Y.
    centre: [f64; 2],
    /// The inside length (X) and width (Y).
    inside: [f64; 2],
    parting: f64,
    drag: (&'static str, f64),
    cope: (&'static str, f64),
    /// The width was made bigger than the sand asks for, so the locks fit on the end boards.
    widened: bool,
}

/// `x` up to a whole number of `size`s.
fn round_up(x: f64, size: f64) -> f64 {
    ((x - ROUND_UP_TOLERANCE) / size).ceil() * size
}

/// A largest size as a message gives it: rounded down, so the size it says is accepted.
fn at_most(x: f64) -> f64 {
    plan::round(((x + ROUND_UP_TOLERANCE) * 1000.0).floor() / 1000.0)
}

/// The lowest board at least `need` high.
fn board(need: f64) -> Option<(&'static str, f64)> {
    BOARDS.into_iter().find(|b| need <= b.1 + ROUND_UP_TOLERANCE)
}

/// The frames round a part's box, parted at the height `parting`.
pub fn layout(s: Sizes, min: [f64; 3], max: [f64; 3], parting: f64) -> Result<Layout, Refusal> {
    let r = plan::round;
    let half = |field, name: &str, part: f64, sand: f64| {
        board(part + sand).ok_or_else(|| {
            let (tallest, height) = BOARDS[BOARDS.len() - 1];
            (field, format!(
                "the {name} needs {} mm of height ({} mm of the part and {} mm of sand), and the widest standard board, a {tallest}, gives {} mm: use less sand there, part at another height, or turn the part so it is less tall",
                r(part + sand), r(part), r(sand), r(height)
            ))
        })
    };
    let drag = half("sand_below", "drag", parting - min[2], s.below)?;
    let cope = half("sand_above", "cope", max[2] - parting, s.above)?;
    let lowest = drag.1.min(cope.1);

    if s.grooves > 0 {
        // Our choice: at least a groove's width of wood beside each groove, and half the board
        // behind it.
        let most = lowest / (2.0 * (s.grooves + 1) as f64);
        if s.groove_width > most + ROUND_UP_TOLERANCE {
            return Err(("groove_width", format!(
                "{} grooves of {} mm leave too little wood between them in a board {} mm high: make them at most {} mm wide, or use fewer",
                s.grooves, r(s.groove_width), r(lowest), at_most(most)
            )));
        }
        if s.groove_depth > THICKNESS / 2.0 + ROUND_UP_TOLERANCE {
            return Err(("groove_depth", format!("the boards are {} mm thick: make the grooves at most half of that, {} mm, deep", r(THICKNESS), r(THICKNESS / 2.0))));
        }
    }
    if s.block_height > lowest + ROUND_UP_TOLERANCE {
        return Err(("block_height", format!("the lock blocks are higher than the lowest frame: make them at most {} mm high", r(lowest))));
    }
    if let Some(d) = s.pin {
        // The blocks stick out by two boards. Along X the slot is the longest, across them the round hole the widest.
        let (out, room) = (2.0 * THICKNESS, 2.0 * (s.play + PIN_WOOD));
        let most = (s.block_width - room).min(out - room).min((out - room - 2.0 * SLOT_ROOM) / THIN_PIN);
        if d > most + ROUND_UP_TOLERANCE {
            return Err(("pin_diameter", format!("a {} mm pin leaves less than {PIN_WOOD} mm of wood round its hole or slot, in a block {} x {} mm: use at most {} mm", r(d), r(out), r(s.block_width), at_most(most))));
        }
        // Turned end for end, the thick pin must not go into the slot.
        let loose = d * (1.0 - THIN_PIN) / 2.0 - 0.1;
        if s.play > loose + ROUND_UP_TOLERANCE {
            return Err(("play", format!("with so much play the {} mm pin would also go into the slot for the thinner one, and the cope would close turned end for end: use at most {} mm", r(d), at_most(loose))));
        }
    }
    // Each piece is cut from its own frame's board: the blocks from the drag's, the tongues from
    // the cope's. With pins, both frames have blocks.
    let (from_drag, from_cope) = (drag.1, if s.pin.is_some() { cope.1 } else { cope.1 / WIDE_TONGUE });
    if s.block_width > from_drag.min(from_cope) + ROUND_UP_TOLERANCE {
        return Err(("block_width", if s.pin.is_some() {
            format!("the pin blocks are wider than the lowest frame's board, which they are cut from: make them at most {} mm wide", at_most(from_drag.min(from_cope)))
        } else if from_drag < from_cope {
            format!("the lock blocks are wider than the drag's board, which they are cut from: make them at most {} mm wide", at_most(from_drag))
        } else {
            format!("the cope's wide tongue, a third wider than the lock blocks, is wider than the cope's board, which it is cut from: make the blocks at most {} mm wide", at_most(from_cope))
        }));
    }
    if let Some(d) = s.screw {
        let most = s.narrow_tongue().min(s.block_height) / 3.0;
        if d > most + ROUND_UP_TOLERANCE {
            return Err(("screw_hole_diameter", format!("too big for the cope's narrow tongue: at most {} mm, a third of the tongue, or make the lock blocks bigger", at_most(most))));
        }
    }

    // Both locks have to fit on the end boards, which are as long as the inside is wide.
    let wanted = round_up(max[1] - min[1] + 2.0 * s.side, LENGTH_STEP);
    let reach = (s.wide_tongue() / 2.0).max(s.lock_offset() + s.narrow_tongue() / 2.0);
    let locks = round_up(if s.pin.is_some() { s.block_width } else { 2.0 * (reach + s.play + s.block_width) }, LENGTH_STEP);
    Ok(Layout {
        s,
        centre: [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0],
        inside: [round_up(max[0] - min[0] + 2.0 * s.side, LENGTH_STEP), wanted.max(locks)],
        parting,
        drag,
        cope,
        widened: locks > wanted,
    })
}

/// The widest standard board and how high it is (mm).
pub fn tallest() -> (&'static str, f64) {
    BOARDS[BOARDS.len() - 1]
}

/// What has to fit these frames from outside this file: the sand pattern's board.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub centre: [f64; 2],
    /// The inside length (X) and width (Y).
    pub inside: [f64; 2],
    /// From the middle to the outside of the lock blocks (X) and of the side boards (Y).
    pub outer: [f64; 2],
    /// The cope's two tongues where they pass the parting: lower and upper corner in X and Y.
    pub tongues: [([f64; 2], [f64; 2]); 2],
    /// The pins, when they take the tongues' place.
    pub pins: Option<Pins>,
    /// The boards of the drag and the cope, and how high they are.
    pub boards: [&'static str; 2],
    pub heights: [f64; 2],
    /// Sand to have ready round a pattern of the volume given, rammed, spare included (liters).
    pub ready: f64,
}

impl Layout {
    pub fn fit(&self, pattern: f64) -> Fit {
        Fit {
            centre: self.centre,
            inside: self.inside,
            outer: [self.inside[0] / 2.0 + if self.s.pin.is_some() { 3.0 } else { 2.0 } * THICKNESS, self.inside[1] / 2.0 + THICKNESS],
            tongues: self.locks().map(|l| ([l.x.0, l.y - l.tongue / 2.0], [l.x.1, l.y + l.tongue / 2.0])),
            pins: self.pins(),
            boards: [self.drag.0, self.cope.0],
            heights: [self.drag.1, self.cope.1],
            ready: self.sand(pattern) * (1.0 + SAND_ALLOWANCE / 100.0) / 1e6,
        }
    }

    fn height(&self, half: Half) -> f64 {
        if half == Half::Drag { self.drag.1 } else { self.cope.1 }
    }

    fn bottom(&self, half: Half) -> f64 {
        if half == Half::Drag { self.parting - self.drag.1 } else { self.parting }
    }

    /// The heights of the grooves' middles above a frame's bottom edge, evenly spaced.
    fn groove_heights(&self, half: Half) -> Vec<f64> {
        let n = self.s.grooves;
        (1..=n).map(|i| self.height(half) * i as f64 / (n + 1) as f64).collect()
    }

    /// The two locks: the wide one on the -X end, the narrow one on the +X end.
    fn locks(&self) -> [Lock; 2] {
        let out = self.inside[0] / 2.0 + THICKNESS;
        let [cx, cy] = self.centre;
        [
            Lock { x: (cx - out - THICKNESS, cx - out), y: cy, tongue: self.s.wide_tongue() },
            Lock { x: (cx + out, cx + out + THICKNESS), y: cy + self.s.lock_offset(), tongue: self.s.narrow_tongue() },
        ]
    }

    /// The pins, on the frames' middle line along X, in the middle of their blocks.
    fn pins(&self) -> Option<Pins> {
        let d = self.s.pin?;
        let ([cx, cy], out, thin) = (self.centre, self.inside[0] / 2.0 + 2.0 * THICKNESS, d * THIN_PIN);
        let wide = thin + 2.0 * self.s.play;
        Some(Pins { at: [[cx - out, cy], [cx + out, cy]], diameter: [d, thin], hole: d + 2.0 * self.s.play, slot: [wide + 2.0 * SLOT_ROOM, wide] })
    }

    /// The pins' lower end and length.
    fn pin_reach(&self) -> (f64, f64) {
        (self.parting - self.s.reach(), 2.0 * self.s.reach())
    }

    /// The pins' round holes: the frame, the middle, the height each starts at and its diameter. Each goes
    /// right through its block, and 1 mm past it both ways.
    fn pin_holes(&self) -> Vec<(Half, [f64; 2], f64, f64)> {
        let Some(p) = self.pins() else { return Vec::new() };
        let low = self.parting - self.s.block_height - 1.0;
        vec![(Half::Drag, p.at[0], low, p.diameter[0]), (Half::Drag, p.at[1], low, p.diameter[1]), (Half::Cope, p.at[0], self.parting - 1.0, p.hole)]
    }

    /// A box centred on the frames, `grow` bigger than the inside on each side.
    fn ring(&self, half: Half, op: Op, grow: f64, z: (f64, f64)) -> Piece {
        let [cx, cy] = self.centre;
        let (x, y) = (self.inside[0] / 2.0 + grow, self.inside[1] / 2.0 + grow);
        Piece { half, op, min: [cx - x, cy - y, z.0], max: [cx + x, cy + y, z.1] }
    }

    /// Every box the frames are made of, in order.
    fn boxes(&self) -> Vec<Piece> {
        let s = &self.s;
        let mut all = Vec::new();
        for half in [Half::Drag, Half::Cope] {
            let (z0, z1) = (self.bottom(half), self.bottom(half) + self.height(half));
            all.push(self.ring(half, Op::New, THICKNESS, (z0, z1)));
            all.push(self.ring(half, Op::Cut, 0.0, (z0 - 1.0, z1 + 1.0)));
            for h in self.groove_heights(half) {
                all.push(self.ring(half, Op::Cut, s.groove_depth, (z0 + h - s.groove_width / 2.0, z0 + h + s.groove_width / 2.0)));
            }
        }
        if let Some(p) = self.pins() {
            let h = s.block_height;
            for (half, z) in [(Half::Drag, (self.parting - h, self.parting)), (Half::Cope, (self.parting, self.parting + h))] {
                for [x, y] in p.at {
                    all.push(Piece { half, op: Op::Join, min: [x - THICKNESS, y - s.block_width / 2.0, z.0], max: [x + THICKNESS, y + s.block_width / 2.0, z.1] });
                }
            }
            let ([x, y], [long, wide]) = (p.at[1], p.slot);
            all.push(Piece { half: Half::Cope, op: Op::Cut, min: [x - long / 2.0, y - wide / 2.0, self.parting - 1.0], max: [x + long / 2.0, y + wide / 2.0, self.parting + h + 1.0] });
        }
        for Lock { x, y, tongue } in self.locks().into_iter().filter(|_| s.pin.is_none()) {
            let mut join = |half, y0: f64, width: f64, z1: f64| {
                all.push(Piece { half, op: Op::Join, min: [x.0, y0, self.parting - s.block_height], max: [x.1, y0 + width, z1] });
            };
            join(Half::Drag, y - tongue / 2.0 - s.play - s.block_width, s.block_width, self.parting);
            join(Half::Drag, y + tongue / 2.0 + s.play, s.block_width, self.parting);
            join(Half::Cope, y - tongue / 2.0, tongue, self.parting + s.block_height);
        }
        let front = self.centre[1] - self.inside[1] / 2.0 - THICKNESS;
        for half in [Half::Drag, Half::Cope] {
            let (x, z) = (self.centre[0] - MARK_WIDTH / 2.0, self.bottom(half) + (self.height(half) - MARK_HEIGHT) / 2.0);
            for (a, b) in mark(half) {
                all.push(Piece { half, op: Op::Cut, min: [x + a[0], front - 1.0, z + a[1]], max: [x + b[0], front + MARK_DEPTH, z + b[1]] });
            }
        }
        all
    }

    /// What the locks stop, and what they don't.
    fn lock_note(&self) -> String {
        if let Some(p) = self.pins() {
            return format!(
                "two round pins, tight in the drag's blocks: {} in a round hole of the cope, and {} in a slot along the frames' length. The slot takes up what the pins' distance is off, so any cope and any pattern board of these sizes fits any drag. Each pin is {} long. The pin in the slot is thinner, so the cope does not close turned end for end. Pins do not tell a quarter turn: keep the C and the D on the same side. One founder's practice: a hole and a slot (https://youtu.be/TEcmhvR2tOE?t=1376) and 12 mm pins (https://youtu.be/cX2u6S5qV3Q?t=52). The thinner pin and the slot's length are our choice",
                length(p.diameter[0]), length(p.diameter[1]), length(self.pin_reach().1)
            );
        }
        format!("the lock on the +X end is {} off center and its tongue is narrower ({}, the other {}), so the cope does not close turned end for end. The locks do not stop a quarter turn: keep the C and the D on the same side", length(self.s.lock_offset()), length(self.s.narrow_tongue()), length(self.s.wide_tongue()))
    }

    /// The screw holes' middles: through each tongue, half way down the part below the parting.
    fn screw_holes(&self) -> Vec<[f64; 3]> {
        if self.s.screw.is_none() {
            return Vec::new();
        }
        self.locks().iter().map(|l| [(l.x.0 + l.x.1) / 2.0, l.y, self.parting - self.s.block_height / 2.0]).collect()
    }

    /// What the grooves of a frame take out of its wood, mm³.
    fn groove_volume(&self) -> f64 {
        let ([x, y], d) = (self.inside, 2.0 * self.s.groove_depth);
        self.s.grooves as f64 * self.s.groove_width * ((x + d) * (y + d) - x * y)
    }

    /// A finished frame's volume, mm³.
    fn volume(&self, half: Half) -> f64 {
        let [x, y] = self.inside;
        let s = &self.s;
        let boards = ((x + 2.0 * THICKNESS) * (y + 2.0 * THICKNESS) - x * y) * self.height(half);
        if let Some(p) = self.pins() {
            // Two blocks each, two boards thick; the drag's holes are the pins' own.
            let round = |d: f64| PI / 4.0 * d * d;
            let open = if half == Half::Drag { round(p.diameter[0]) + round(p.diameter[1]) } else { round(p.hole) + p.slot[0] * p.slot[1] };
            return boards - self.groove_volume() + (4.0 * THICKNESS * s.block_width - open) * s.block_height - mark_area(half) * MARK_DEPTH;
        }
        // The same wood in both: four blocks, or two tongues, two blocks wide together and twice
        // as long.
        let locks = 4.0 * THICKNESS * s.block_width * s.block_height;
        let holes = if half == Half::Cope { self.screw_holes().len() as f64 * PI / 4.0 * s.screw.unwrap_or(0.0).powi(2) * THICKNESS } else { 0.0 };
        boards - self.groove_volume() + locks - holes - mark_area(half) * MARK_DEPTH
    }

    /// The sand that fills both frames round a part of this volume, mm³.
    fn sand(&self, part: f64) -> f64 {
        self.inside[0] * self.inside[1] * (self.drag.1 + self.cope.1) + 2.0 * self.groove_volume() - part
    }

    fn cut_list(&self) -> Vec<Cut> {
        let long = self.inside[0] + 2.0 * THICKNESS;
        let (w, h) = (self.s.block_width, self.s.block_height);
        let cut = |piece, count, (board, height): (&'static str, f64), length| Cut { piece, count, board, size: [THICKNESS, height, length] };
        let mut all = vec![
            cut("drag side", 2, self.drag, long),
            cut("drag end", 2, self.drag, self.inside[1]),
            cut("cope side", 2, self.cope, long),
            cut("cope end", 2, self.cope, self.inside[1]),
        ];
        if self.s.pin.is_some() {
            // Two boards glued face to face make a block.
            all.extend([cut("drag pin block piece", 4, (self.drag.0, w), h), cut("cope pin block piece", 4, (self.cope.0, w), h)]);
            return all;
        }
        all.extend([
            cut("drag lock block", 4, (self.drag.0, w), h),
            cut("wide cope lock tongue", 1, (self.cope.0, self.s.wide_tongue()), 2.0 * h),
            cut("narrow cope lock tongue", 1, (self.cope.0, self.s.narrow_tongue()), 2.0 * h),
        ]);
        all
    }

    /// The places to read back from the finished bodies.
    fn probes(&self) -> Vec<Probe> {
        let [cx, cy] = self.centre;
        let mut all = Vec::new();
        let mut probe = |half, what: String, at, open| all.push(Probe { half, what, at, open });
        for half in [Half::Drag, Half::Cope] {
            let (z, h) = (self.bottom(half), self.height(half));
            probe(half, "top opening".into(), [cx, cy, z + h], true);
            probe(half, "bottom opening".into(), [cx, cy, z], true);
            for (i, g) in self.groove_heights(half).into_iter().enumerate() {
                let x = cx + self.inside[0] / 2.0 + self.s.groove_depth / 2.0;
                probe(half, format!("sand groove {}", i + 1), [x, cy, z + g], true);
            }
        }
        if let Some(p) = self.pins() {
            let half = self.s.block_height / 2.0;
            for ([x, y], what) in p.at.into_iter().zip(["round pin hole", "pin slot"]) {
                probe(Half::Cope, what.into(), [x, y, self.parting + half], true);
                // The wood beside it.
                probe(Half::Cope, format!("block round the {what}"), [x, y + (p.hole + self.s.block_width) / 4.0, self.parting + half], false);
                probe(Half::Drag, format!("pin hole below the {what}"), [x, y, self.parting - half], true);
            }
        }
        for (i, Lock { x, y, .. }) in self.locks().into_iter().enumerate().filter(|_| self.s.pin.is_none()) {
            let at = [(x.0 + x.1) / 2.0, y, self.parting - 0.25 * self.s.block_height];
            probe(Half::Drag, format!("lock slot {}", i + 1), at, true);
            probe(Half::Cope, format!("lock tongue {}", i + 1), at, false);
        }
        for (i, at) in self.screw_holes().into_iter().enumerate() {
            probe(Half::Cope, format!("screw hole {}", i + 1), at, true);
        }
        all
    }
}

/// The strokes of a frame's letter, as rectangles from its lower left corner. The D's right
/// stroke stops half a stroke short at the top and bottom, which tells it from an O.
fn mark(half: Half) -> Vec<([f64; 2], [f64; 2])> {
    let (h, w, s) = (MARK_HEIGHT, MARK_WIDTH, MARK_STROKE);
    let bar = if half == Half::Drag { w - s / 2.0 } else { w };
    let mut strokes = vec![([0.0, 0.0], [s, h]), ([0.0, 0.0], [bar, s]), ([0.0, h - s], [bar, h])];
    if half == Half::Drag {
        strokes.push(([w - s, s / 2.0], [w, h - s / 2.0]));
    }
    strokes
}

/// The D for something flat that lies between the frames, seen from below, where the drag is: its strokes round
/// `middle`, 25.4 mm along X and 17.8 along Y, and its area.
pub fn drag_mark(middle: [f64; 2]) -> (Vec<([f64; 2], [f64; 2])>, f64) {
    let at = |p: [f64; 2]| [middle[0] + p[1] - MARK_HEIGHT / 2.0, middle[1] + p[0] - MARK_WIDTH / 2.0];
    (mark(Half::Drag).into_iter().map(|(a, b)| (at(a), at(b))).collect(), mark_area(Half::Drag))
}

/// The area of a frame's letter, its strokes' overlaps counted once.
fn mark_area(half: Half) -> f64 {
    let (h, w, s) = (MARK_HEIGHT, MARK_WIDTH, MARK_STROKE);
    match half {
        Half::Cope => s * h + 2.0 * s * (w - s),
        Half::Drag => s * h + 2.0 * s * (w - 1.5 * s) + s * (h - s) - s * s / 2.0,
    }
}

/// A length in mm and inches.
fn length(mm: f64) -> String {
    format!("{} mm ({} in)", plan::round(mm), plan::round(mm / INCH))
}

/// Where the frames meet when the part's box alone tells: halfway or at a height. `None` for the
/// widest section, the one choice that needs the part's triangles. SolidCraft refuses to give those
/// of a very detailed part, and that ends the run, so they are read for nothing else.
fn parting_from_box(parting: Parting, bounds: &Bounds) -> Option<Result<f64, PluginError>> {
    match parting {
        Parting::Widest => None,
        Parting::Middle | Parting::Height(_) => Some(plan::parting_height(parting, bounds, &[], &[], |h| h, |h| h).map_err(|e| invalid("parting_height", e))),
    }
}

/// A refusal to read the part's triangles, with the way round it that this tool has.
fn or_meet_elsewhere(e: PluginError) -> PluginError {
    match e {
        PluginError::Unsupported(why) => PluginError::Unsupported(format!(
            "{why}. Or set Frames meet to \"Halfway up the part\" or \"At a height\": those do not read the triangles, so they work without this limit"
        )),
        other => other,
    }
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let r = plan::round;
    let parts = host::parts(&o.body, false)?;
    let part = &parts[0];
    step(0.0, "Reading the part")?;
    let (min, max, part_volume) = host::solid_box(part)?;
    let bounds = Bounds { min, max };
    let parting = match parting_from_box(o.parting, &bounds) {
        Some(height) => height?,
        None => {
            let survey = Survey::new(&host::part_mesh(part, min, max).map_err(or_meet_elsewhere)?, bounds, GRID);
            casting::flat_height(o.parting, &None, Frame::new(2), &survey)?
        }
    };
    let lay = layout(o.sizes, min, max, parting).map_err(|(field, why)| invalid(field, why))?;

    step(0.2, "Making the frames")?;
    let (mut drag, mut cope) = (String::new(), String::new());
    for b in lay.boxes() {
        let (body, name) = if b.half == Half::Drag { (&mut drag, "Drag") } else { (&mut cope, "Cope") };
        if b.op == Op::New {
            // A box asked for a taken name comes out "Body1": the rename gives it "Drag (2)".
            *body = host::rename(&host::block(b.min, b.max, name)?, name)?;
            continue;
        }
        run("solid.box", json!({
            "length": b.max[0] - b.min[0], "width": b.max[1] - b.min[1], "height": b.max[2] - b.min[2], "corner": b.min,
            "operation": if b.op == Op::Join { "join" } else { "cut" }, "targets": [body]
        }))?;
    }
    if let Some(d) = o.sizes.screw {
        let along_x = Direction { axis: 0, sign: 1.0 };
        for at in lay.screw_holes() {
            // From 1 mm before the tongue to 1 mm past it, which the cut adds itself.
            let [y, z, x] = along_x.local(at);
            ports::cut_port(&[&cope], along_x, (y, z), x - THICKNESS / 2.0 - 1.0, x + THICKNESS / 2.0, d, false)?;
        }
    }
    for (half, [x, y], z, d) in lay.pin_holes() {
        run("solid.cylinder", json!({"diameter": d, "height": o.sizes.block_height + 2.0, "base": [x, y, z], "axis": "Z", "operation": "cut", "targets": [if half == Half::Drag { &drag } else { &cope }]}))?;
    }
    let mut pins: Vec<String> = Vec::new();
    if let Some(p) = lay.pins() {
        let (z, long) = lay.pin_reach();
        for ([x, y], d) in p.at.into_iter().zip(p.diameter) {
            let reply = run("solid.cylinder", json!({"diameter": d, "height": long, "base": [x, y, z], "axis": "Z", "body_name": format!("Frame pin {} mm", r(d))}))?;
            pins.push(host::created(&reply, "solid.cylinder")?);
        }
    }

    step(0.8, "Checking the frames")?;
    let (volumes, open) = read_back(&lay, &drag, &cope, &pins)?;
    for pin in &pins {
        host::colour(pin, PIN_COLOUR)?;
    }
    host::colour(&drag, DRAG_COLOUR)?;
    host::colour(&cope, COPE_COLOUR)?;
    step(1.0, "Done")?;
    host::reveal(&[&drag, &cope].into_iter().chain(&pins).map(String::as_str).collect::<Vec<_>>())?;

    let cuts = lay.cut_list();
    let ready = lay.sand(part_volume) * (1.0 + SAND_ALLOWANCE / 100.0) / 1e6;
    let tenth_up = |x: f64| r(round_up(x, 0.1));
    let grooves = |half| lay.groove_heights(half).into_iter().map(r).collect::<Vec<_>>();

    let mut notes = vec![format!(
        "cut list, finished sizes: {}. The ends fit between the sides. The boards are taken as {} thick and as wide as USDA Agriculture Handbook 72, table 5-5, gives them dressed and dry: measure yours",
        cuts.iter()
            .map(|c| format!("{} {}{} from {}, {} x {}", c.count, c.piece, if c.count > 1 { "s" } else { "" }, c.board, length(c.size[1]), length(c.size[2])))
            .collect::<Vec<_>>()
            .join("; "),
        length(THICKNESS)
    )];
    if o.sizes.grooves > 0 {
        let at = |half| lay.groove_heights(half).into_iter().map(length).collect::<Vec<_>>().join(", ");
        notes.push(format!(
            "sand grooves round the inside of each frame, {} wide and {} deep, so the rammed sand grips. Their middles above the bottom edge: drag {}; cope {}. In the side boards they run as far past the end boards' inner faces as they are deep",
            length(o.sizes.groove_width), length(o.sizes.groove_depth), at(Half::Drag), at(Half::Cope)
        ));
    }
    notes.push(lay.lock_note());
    if lay.widened {
        notes.push(format!("the frames are {} wide inside, more than the sand you asked for, so that the {} fit on the end boards", length(lay.inside[1]), if pins.is_empty() { "locks" } else { "pin blocks" }));
    }
    let screw_under = o.sizes.screw.map(|_| 2.0 * THICKNESS - if o.sizes.grooves > 0 { o.sizes.groove_depth } else { 0.0 });
    if let Some(under) = screw_under {
        notes.push(format!("the screws go through the cope's tongues into the drag's end boards: use screws shorter than {}, so they stay out of the sand", length(under)));
    }
    notes.push("the frames hold only the sand: metal must never touch wood, so keep enough sand on every side. The sand thicknesses are your settings, not a checked rule".into());
    notes.push("clamp or weight the frames before pouring, because they can lift, and stand the mold on fire bricks, not on plywood (from a user's own castings)".into());

    let mut reply = json!({
        "summary": format!(
            "Made {drag} and {cope} round {part}, {} x {} mm inside, the drag from {} and the cope from {} boards. Have about {} kg of sand ready ({} liters rammed; that includes {SAND_ALLOWANCE}% spare, our choice).",
            r(lay.inside[0]), r(lay.inside[1]), lay.drag.0, lay.cope.0, tenth_up(ready * o.density), tenth_up(ready)
        ),
        "part": part,
        "host_calls": host::calls(),
        "drag": {"body": drag, "board": lay.drag.0, "height_mm": r(lay.drag.1), "groove_heights_mm": grooves(Half::Drag), "volume_mm3": r(volumes[0])},
        "cope": {"body": cope, "board": lay.cope.0, "height_mm": r(lay.cope.1), "groove_heights_mm": grooves(Half::Cope), "volume_mm3": r(volumes[1])},
        "inside_mm": lay.inside.map(r),
        "parting_z": r(parting),
        "cut_list": cuts.iter().map(|c| json!({"piece": c.piece, "count": c.count, "board": c.board, "size_mm": c.size.map(r), "size_in": c.size.map(|x| r(x / INCH))})).collect::<Vec<_>>(),
        "screws_shorter_than_mm": screw_under.map(r),
        "sand_ready": {"kg": tenth_up(ready * o.density), "liters_rammed": tenth_up(ready), "allowance_percent": SAND_ALLOWANCE},
        "checked": {"overlap": false, "open": open},
        "notes": notes,
    });
    if let Some(p) = lay.pins() {
        reply["pins"] = json!({"bodies": pins, "diameters_mm": p.diameter.map(r), "length_mm": r(lay.pin_reach().1), "round_hole_mm": r(p.hole), "slot_mm": p.slot.map(r)});
    }
    Ok(reply)
}

/// Reads the two frames back: each has the volume worked out for it, they share none, and every
/// opening is open. Gives the volumes measured and the openings by name; anything else is an
/// error, so a wrong frame is never reported as made.
fn read_back(lay: &Layout, drag: &str, cope: &str, pins: &[String]) -> Result<([f64; 2], Vec<String>), PluginError> {
    let wrong = |what: String| PluginError::Trap(format!("the frames did not come out right: {what}"));
    let halves = [(Half::Drag, drag), (Half::Cope, cope)];
    let m = run("inspect.measure", json!({"bodies": [drag, cope]}))?;
    let mut volumes = [0.0; 2];
    for (i, (half, name)) in halves.into_iter().enumerate() {
        let body = m["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == name);
        let made = body.and_then(|b| b["volume_mm3"].as_f64()).ok_or_else(|| wrong(format!("`{name}` has no volume")))?;
        let meant = lay.volume(half);
        if (made - meant).abs() > 1e-5 * meant {
            return Err(wrong(format!("`{name}` is {made} mm³, not {meant}")));
        }
        volumes[i] = made;
    }
    let all: Vec<&str> = [drag, cope].into_iter().chain(pins.iter().map(String::as_str)).collect();
    let shared = run("inspect.interference", json!({"bodies": all}))?;
    // A pin fills its hole in the drag exactly: touching is not sharing.
    let clear = shared["count"] == 0 || (!pins.is_empty() && shared["interferences"].as_array().is_some_and(|i| i.iter().all(|p| p["volume_mm3"].as_f64().is_some_and(|v| v < 0.01))));
    if !clear || shared["unchecked"].as_array().is_none_or(|u| !u.is_empty()) {
        return Err(wrong(format!("`{drag}` and `{cope}` overlap, or could not be checked")));
    }
    let probes = lay.probes();
    let mut open = Vec::new();
    for (half, name) in halves {
        let here: Vec<&Probe> = probes.iter().filter(|p| p.half == half).collect();
        let points: Vec<[f64; 3]> = here.iter().map(|p| p.at).collect();
        let reply = run("inspect.classify_points", json!({"body": name, "points": points}))?;
        for (i, p) in here.iter().enumerate() {
            if reply["results"][i]["class"] != if p.open { "outside" } else { "inside" } {
                return Err(wrong(format!("the {} of `{name}` is {}", p.what, if p.open { "not open" } else { "missing" })));
            }
            if p.open {
                open.push(format!("{name} {}", p.what));
            }
        }
    }
    Ok((volumes, open))
}

#[cfg(test)]
mod tests {
    use super::*;

    const IN3: f64 = INCH * INCH * INCH;

    fn sizes() -> Sizes {
        Options::read(&json!({})).unwrap().sizes
    }

    /// A 7 x 7 x 1 in plaque parted half way up: 2 in of sand round it gives the 11 in square
    /// inside of the frames the tool is based on.
    fn plaque(s: Sizes) -> Result<Layout, Refusal> {
        layout(s, [0.0; 3], [7.0 * INCH, 7.0 * INCH, INCH], INCH / 2.0)
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} is not {b}");
    }

    #[test]
    fn the_default_frames_have_the_volume_worked_out_by_hand() {
        let l = plaque(sizes()).unwrap();
        assert_eq!((l.drag.0, l.cope.0, l.widened), ("1 x 4", "1 x 4", false));
        close(l.inside[0], 11.0 * INCH);
        close(l.inside[1], 11.0 * INCH);
        // Boards (12.5² - 11²) x 3.5 = 123.375, two grooves (11.5² - 11²) x 1/4 = 2.8125 each,
        // locks 4 x 3/4 x 1.5 x 2 = 9: 126.75 in³ each. Then the marks, 0.075 in deep:
        // C is 0.2 x 1 + 2 x 0.5 x 0.2 = 0.4 in², D is 0.2 + 2 x 0.4 x 0.2 + 0.2 x 0.8 - 0.02 = 0.5 in².
        close(l.volume(Half::Cope), (126.75 - 0.4 * 0.075) * IN3);
        close(l.volume(Half::Drag), (126.75 - 0.5 * 0.075) * IN3);
        // Sand: 11 x 11 x 7 = 847, four grooves 11.25, less the plaque's 49 in³.
        close(l.sand(49.0 * IN3), 809.25 * IN3);
    }

    /// JSON has one kind of number: 0.0 is as good a whole number as 0.
    #[test]
    fn a_groove_count_written_as_a_float_is_taken() {
        let grooves = |v: Value| Options::read(&json!({ "grooves": v })).map(|o| o.sizes.grooves).ok();
        assert_eq!([json!(0), json!(0.0), json!(3.0), json!(6.0)].map(grooves), [Some(0), Some(0), Some(3), Some(6)]);
        assert_eq!([json!(7), json!(7.0), json!(-1.0)].map(grooves), [None; 3]);
        assert_eq!(sizes().grooves, 2);
    }

    #[test]
    fn the_cut_list_adds_up_to_the_frames() {
        let l = plaque(sizes()).unwrap();
        let cuts = l.cut_list();
        let inches: Vec<[f64; 3]> = cuts.iter().map(|c| c.size.map(|x| plan::round(x / INCH))).collect();
        assert_eq!(inches, [[0.75, 3.5, 12.5], [0.75, 3.5, 11.0], [0.75, 3.5, 12.5], [0.75, 3.5, 11.0], [0.75, 1.5, 2.0], [0.75, 2.0, 4.0], [0.75, 1.0, 4.0]]);
        assert_eq!(cuts.iter().map(|c| c.count).collect::<Vec<_>>(), [2, 2, 2, 2, 4, 1, 1]);
        let wood: f64 = cuts.iter().map(|c| c.count as f64 * c.size.iter().product::<f64>()).sum();
        let marks = (mark_area(Half::Cope) + mark_area(Half::Drag)) * MARK_DEPTH;
        close(wood - 2.0 * l.groove_volume() - marks, l.volume(Half::Drag) + l.volume(Half::Cope));
    }

    #[test]
    fn sizes_go_up_to_the_next_one_but_not_for_noise() {
        assert_eq!(board(88.9).unwrap().0, "1 x 4");
        assert_eq!(board(88.9 + 1e-9).unwrap().0, "1 x 4");
        assert_eq!(board(88.91).unwrap().0, "1 x 6");
        assert_eq!(board(285.75).unwrap().0, "1 x 12");
        assert!(board(285.76).is_none());
        close(round_up(279.4 + 1e-9, LENGTH_STEP), 279.4);
        close(round_up(279.41, LENGTH_STEP), 285.75);
    }

    #[test]
    fn each_frame_gets_its_own_board() {
        // Parted 0.5 in up a 4 in tall part: 2.5 in in the drag (1 x 4), 5.5 in in the cope, which
        // a 1 x 6 gives exactly.
        let l = layout(sizes(), [0.0; 3], [180.0, 180.0, 4.0 * INCH], INCH / 2.0).unwrap();
        assert_eq!((l.drag.0, l.cope.0), ("1 x 4", "1 x 6"));
    }

    #[test]
    fn a_part_too_tall_for_the_boards_is_refused_with_the_fix() {
        let (field, why) = layout(sizes(), [0.0; 3], [100.0, 100.0, 500.0], 250.0).unwrap_err();
        assert_eq!(field, "sand_below");
        assert!(why.contains("300.8 mm") && why.contains("285.75 mm") && why.contains("less sand"), "{why}");
        assert_eq!(layout(sizes(), [0.0; 3], [100.0, 100.0, 500.0], 0.0).unwrap_err().0, "sand_above");
    }

    #[test]
    fn grooves_blocks_and_holes_that_do_not_fit_are_refused() {
        // Two grooves in 3.5 in: at most 88.9 / 6 = 14.817 mm wide.
        assert!(plaque(Sizes { groove_width: 14.8, ..sizes() }).is_ok());
        assert_eq!(plaque(Sizes { groove_width: 14.9, ..sizes() }).unwrap_err().0, "groove_width");
        assert_eq!(plaque(Sizes { groove_depth: 9.6, ..sizes() }).unwrap_err().0, "groove_depth");
        assert_eq!(plaque(Sizes { block_height: 89.0, ..sizes() }).unwrap_err().0, "block_height");
        // The wide tongue, 4/3 of a block, from a board 88.9 mm wide: blocks up to 66.675 mm.
        assert!(plaque(Sizes { block_width: 66.675, ..sizes() }).is_ok());
        assert_eq!(plaque(Sizes { block_width: 66.7, ..sizes() }).unwrap_err().0, "block_width");
        // A third of the narrow tongue's 25.4 mm: 8.467.
        assert!(plaque(Sizes { screw: Some(8.4), ..sizes() }).is_ok());
        assert_eq!(plaque(Sizes { screw: Some(8.5), ..sizes() }).unwrap_err().0, "screw_hole_diameter");
        assert!(Options::read(&json!({"block_width": 14.9})).is_err());
    }

    #[test]
    fn a_narrow_part_gets_room_for_the_locks_on_the_end_boards() {
        let l = layout(sizes(), [0.0; 3], [40.0, 30.0, 20.0], 10.0).unwrap();
        // 30 + 101.6 asks for 131.6; the off-center lock needs 2 x (25.4 + 12.7 + 0.508 + 38.1)
        // = 153.416, so 158.75.
        assert!(l.widened);
        close(l.inside[1], 158.75);
        let ends = (l.centre[1] - l.inside[1] / 2.0, l.centre[1] + l.inside[1] / 2.0);
        assert!(l.boxes().iter().filter(|b| b.op == Op::Join).all(|b| b.min[1] >= ends.0 && b.max[1] <= ends.1));
    }

    /// The blocks are cut from the drag's board and the tongues from the cope's, so each is checked
    /// against its own, whichever of the two is the narrower.
    #[test]
    fn lock_pieces_are_checked_against_the_board_they_are_cut_from() {
        // A 120 mm tall part parted at its base: 50.8 mm in the drag (1 x 4, 88.9), 170.8 in the
        // cope (1 x 8, 184.15). Blocks up to 88.9 fit; their tongue, 118.533, is far under 184.15.
        // Parted at its top the boards swap, and the tongue stops the blocks at 88.9 x 3/4 = 66.675.
        for (parting, boards, most, piece) in [(0.0, ("1 x 4", "1 x 8"), 88.9, "the drag's board"), (120.0, ("1 x 8", "1 x 4"), 66.675, "the cope's board")] {
            let post = |block_width| layout(Sizes { block_width, ..sizes() }, [0.0; 3], [40.0, 30.0, 120.0], parting);
            let l = post(most).unwrap();
            assert_eq!((l.drag.0, l.cope.0), boards);
            for c in l.cut_list() {
                let width = BOARDS.iter().find(|b| b.0 == c.board).unwrap().1;
                assert!(c.size[1] <= width + ROUND_UP_TOLERANCE, "{c:?}");
            }
            let (field, why) = post(most + 0.01).unwrap_err();
            assert_eq!(field, "block_width");
            assert!(why.contains(piece) && why.contains(&format!("at most {most} mm")), "{why}");
        }
    }

    /// Turned half a turn about Z and slid along the end boards by anything up to a board's
    /// thickness (past that the frames are plainly not on each other), or by the lock's offset,
    /// where two equal tongues would swap slots, a tongue still hits a block.
    #[test]
    fn the_cope_does_not_close_turned_end_for_end() {
        for block_width in [15.0, 16.0, 20.0, 25.4, 38.1, 66.675, 88.9, 200.0] {
            for play in [0.1, 0.508, 3.0] {
                // 18 in tall, so both frames are a 1 x 12, which has room for the widest blocks.
                let l = layout(Sizes { block_width, play, ..sizes() }, [0.0; 3], [7.0 * INCH, 7.0 * INCH, 18.0 * INCH], 9.0 * INCH).unwrap();
                let joins = |half| l.boxes().into_iter().filter(|b| b.half == half && b.op == Op::Join).collect::<Vec<_>>();
                let (blocks, tongues) = (joins(Half::Drag), joins(Half::Cope));
                let closes = |turned: bool, shift: f64| {
                    !tongues.iter().any(|t| {
                        let span = |i: usize| if turned { (2.0 * l.centre[i] - t.max[i], 2.0 * l.centre[i] - t.min[i]) } else { (t.min[i], t.max[i]) };
                        let (x, y) = (span(0), span(1));
                        blocks.iter().any(|b| {
                            let shared = |i: usize, (lo, hi): (f64, f64)| hi.min(b.max[i]) - lo.max(b.min[i]);
                            shared(0, x) > 1.0 && shared(1, (y.0 + shift, y.1 + shift)) > 0.05
                        })
                    })
                };
                assert!(closes(false, 0.0));
                let offset = l.s.lock_offset();
                let steps = (THICKNESS / 0.1).ceil() as i32;
                for shift in (-steps..=steps).map(|i| i as f64 * 0.1).chain([offset, -offset]) {
                    assert!(!closes(true, shift), "blocks {block_width} wide with {play} play, slid {shift}");
                }
            }
        }
    }

    /// Frames as long as they are wide go together a quarter turn round, clear of both locks, so
    /// nothing may say that they close one way only: the letters have to be matched.
    #[test]
    fn the_locks_are_not_said_to_stop_a_quarter_turn() {
        let note = plaque(sizes()).unwrap().lock_note();
        assert!(!note.contains("one way only") && note.contains("quarter turn") && note.contains("the C and the D on the same side"), "{note}");
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let entries = manifest.to_string();
        let field = &entries[entries.find("Two blocks on each end of the drag").unwrap()..];
        let hint = &field[..field.find('"').unwrap()];
        assert!(!hint.contains("one way only") && hint.contains("C and D"), "{hint}");
    }

    /// Pins: the volumes by hand, the wood in the cut list, and a cope that does not close turned end for end.
    #[test]
    fn pins_take_the_locks_place() {
        let with = |pin: f64, play: f64| Sizes { pin: Some(pin), play, ..sizes() };
        let l = plaque(with(12.0, 0.5)).unwrap();
        let p = l.pins().unwrap();
        // In the middle of blocks two boards thick, past the 11 in inside and the end boards.
        close(p.at[1][0] - p.at[0][0], (11.0 + 1.5 + 1.5) * INCH);
        assert_eq!((p.diameter, p.hole, p.slot), ([12.0, 8.0], 13.0, [15.0, 9.0]));
        // The default frames' boards and grooves, 117.75 in³, and two blocks of 1.5 x 1.5 x 2 in.
        let wood = (117.75 + 9.0) * IN3;
        close(l.volume(Half::Drag), wood - 0.5 * 0.075 * IN3 - PI / 4.0 * (144.0 + 64.0) * 50.8);
        close(l.volume(Half::Cope), wood - 0.4 * 0.075 * IN3 - (PI / 4.0 * 169.0 + 135.0) * 50.8);
        let blocks: f64 = l.cut_list()[4..].iter().map(|c| c.count as f64 * c.size.iter().product::<f64>()).sum();
        close(blocks, 18.0 * IN3);
        assert!(l.lock_note().contains("quarter turn") && !l.widened);
        close(l.s.reach(), 49.8);
        close(l.pin_reach().1, 2.0 * 49.8);
        close(sizes().reach(), 50.8);
        // Turned end for end the thick pin meets the slot, which is narrower.
        assert!(p.diameter[0] > p.slot[1]);
        let most = |r: Refusal| (r.0, r.1.split("at most ").nth(1).unwrap().split(' ').next().unwrap().parse::<f64>().unwrap());
        let (field, d) = most(plaque(with(28.0, 0.5)).unwrap_err());
        assert!(field == "pin_diameter" && plaque(with(d, 0.5)).is_ok(), "{field} {d}");
        let (field, play) = most(plaque(with(12.0, 3.0)).unwrap_err());
        assert!(field == "play" && plaque(with(12.0, play)).is_ok(), "{field} {play}");
        assert!(Options::read(&json!({"align": "pins", "screw_holes": true})).is_err() && Options::read(&json!({"align": "glue"})).is_err());
        assert_eq!(sizes().pin, None);
    }

    /// The size a refusal gives as the most has to be taken when the user types it in.
    #[test]
    fn the_most_a_refusal_gives_is_accepted() {
        let most = |why: &str| why.split("at most ").nth(1).unwrap().split(' ').next().unwrap().parse::<f64>().unwrap();
        for part in [1.0, 3.0, 5.0, 8.0, 12.0] {
            for grooves in 1..=MAX_GROOVES as usize {
                let try_width = |groove_width| layout(Sizes { grooves, groove_width, ..sizes() }, [0.0; 3], [180.0, 180.0, part * INCH], part * INCH / 2.0);
                let (field, why) = try_width(80.0).unwrap_err();
                assert_eq!(field, "groove_width");
                assert!(try_width(most(&why)).is_ok(), "{why}");
            }
        }
        for block_width in [15.0, 20.0, 38.1] {
            let try_screw = |d| plaque(Sizes { block_width, screw: Some(d), ..sizes() });
            let (field, why) = try_screw(40.0).unwrap_err();
            assert_eq!(field, "screw_hole_diameter");
            assert!(try_screw(most(&why)).is_ok(), "{why}");
        }
    }

    #[test]
    fn the_locks_have_the_play_on_each_side_and_no_box_of_one_frame_is_in_the_other() {
        let l = plaque(sizes()).unwrap();
        let joins = |half| l.boxes().into_iter().filter(move |b| b.half == half && b.op == Op::Join).collect::<Vec<_>>();
        let (blocks, tongues) = (joins(Half::Drag), joins(Half::Cope));
        assert_eq!((blocks.len(), tongues.len()), (4, 2));
        for (i, t) in tongues.iter().enumerate() {
            close(t.min[1] - blocks[2 * i].max[1], 0.508);
            close(blocks[2 * i + 1].min[1] - t.max[1], 0.508);
            // Outside the drag's boards, which end where the tongue starts.
            let outer = l.inside[0] / 2.0 + THICKNESS;
            assert!(t.max[0] <= l.centre[0] - outer + 1e-9 || t.min[0] >= l.centre[0] + outer - 1e-9);
        }
    }

    /// Only the widest section needs the triangles; the other two come from the part's box.
    #[test]
    fn halfway_and_at_a_height_need_only_the_box() {
        let bounds = Bounds { min: [0.0, 0.0, -4.5], max: [150.0, 150.0, 24.5] };
        let at = |parting| parting_from_box(parting, &bounds).map(|h| h.ok());
        assert_eq!(at(Parting::Widest), None);
        assert_eq!(at(Parting::Middle), Some(Some(10.0)));
        assert_eq!(at(Parting::Height(10.0)), Some(Some(5.5)));
        assert_eq!(at(Parting::Height(29.1)), Some(None));
    }

    /// The choices that work without the triangles are named as the dialog names them, in this
    /// tool's refusal and in the field's own text: SolidCraft's own refusal can't be reworded.
    #[test]
    fn a_part_with_too_many_triangles_is_told_what_works_without_them() {
        let PluginError::Unsupported(why) = or_meet_elsewhere(PluginError::Unsupported("too detailed".into())) else { panic!("another error") };
        assert!(why.starts_with("too detailed. "), "{why}");
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let entry = manifest["runtime"]["entries"].as_array().unwrap().iter().find(|e| e["name"] == "sand-frames").unwrap();
        let field = &entry["input_schema"]["properties"]["parting"];
        let hint = field["description"].as_str().unwrap();
        assert!(hint.contains("16,384 triangles"), "{hint}");
        assert!(why.contains(field["title"].as_str().unwrap()), "{why}");
        for choice in field["oneOf"].as_array().unwrap().iter().filter(|c| c["const"] != "widest") {
            let title = choice["title"].as_str().unwrap();
            assert!(why.contains(title) && hint.contains(title), "{title}");
        }
    }

    #[test]
    fn a_run_stays_far_under_the_host_call_limit() {
        let l = plaque(Sizes { grooves: MAX_GROOVES as usize, groove_width: 2.0, screw: Some(4.5), ..sizes() }).unwrap();
        // The boxes and screw holes, and at most 20 calls more: 4 progress steps, 8 to read the part
        // (2 of them for a part in a component) and name the frames, 4 to check, 4 to colour and show.
        assert!(l.boxes().len() + l.screw_holes().len() + 20 < 64);
    }
}
