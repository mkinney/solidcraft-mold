//! The silicone mold: a rigid mother mold that hugs the part with a layer of silicone between
//! them, so a flexible mold takes a fraction of the silicone a pour box does.
//!
//! 1. read the part and find the parting plane (the casting mold's choices);
//! 2. box the part in (the silicone layer, then the rigid wall) and cut the part out of the block
//!    with the layer as an offset: the mother mold's cavity is the part grown by the layer;
//! 3. the silicone is what is between: the cavity less the part, a body of its own (its volume
//!    says how much to mix);
//! 4. pour from `pour_from` (world +Z by default): a pour hole and vents through the mother mold
//!    (automatic, or at picked sketch/face points), or an open side;
//! 5. split the mother mold on the parting plane and add registration keys.
//!
//! The mother mold is the box less the offset part, built by SolidCraft's own offset, so the part
//! must be a clean solid the kernel can offset. Supported faces may get a different silicone
//! thickness (`support_offset`, more or less than the layer), a backing insert cut by an oriented
//! slab parallel to the face, and retention pegs along the face normal, perpendicular to it.
//!
//! When the exact offset will not take the part (or the user picks another layer), the layer is
//! grown from the part's mesh instead: stacked outlines (20 or 32 slabs, optionally lofted smooth
//! or chosen as Smooth / loft) or the simplified prism (`shell_method: prism`), one extruded shadow
//! of the part grown by the layer thickness. Automatic uses the exact offset on parts it should
//! take, and the stacked outlines on meshes, tight hollow curves, the shapes `offset_guard` knows
//! and heavy B-reps (more than `AUTO_OFFSET_MAX_FACES` faces); the prism is only built when picked.

use crate::casting::{self, flag, num, positive};
use crate::check::{self, Asked, Check, Kind, Own};
use crate::craft::plugin::types::PluginError;
use crate::features;
use crate::host::{self, run, step};
use crate::injection::free_ways;
use crate::mesh_part;
use crate::offset_guard;
use crate::invalid;
use crate::keepout;
use crate::layout::{self, Way};
use crate::mesh::{Columns, Mesh};
use crate::outline;
use crate::plan::{self, Bounds, Frame, Parting};
use crate::ports::{self, Direction, End};
use crate::ring::{self, point_segment_distance, triangle_distance};
use crate::survey::Survey;
use serde_json::{Value, json};

const GRID: usize = 32;
/// Columns across the part when looking for where to pour and vent.
const POUR_GRID: usize = 20;
/// How far a pour hole or vent starts inside the cavity, so it opens into it.
const INTO_CAVITY: f64 = 1.0;
const TOP_COLOUR: &str = "#5b8def";
const BOTTOM_COLOUR: &str = "#e8a33d";
const SILICONE_COLOUR: &str = "#9aa5b1";
const DOOR_COLOUR: &str = "#6fbf73";
const LID_COLOUR: &str = "#c58af9";
const INSERT_COLOUR: &str = "#e5c07b";
const SUPPORT_COLOUR: &str = "#e06c75";
/// The most retention pegs one run gets in all: each peg takes 2 to 5 host calls (ribs, a head or
/// both, and a stake). One insert's most is `PegDensity::most`.
const MAX_PEGS_RUN: usize = 40;
/// The least change in the silicone over supported faces that is made, mm.
const CHANGES_LAYER: f64 = 0.05;
/// The least mold wall left outside the silicone over a supported face, or under its rectangle, mm.
const LEAST_WALL: f64 = 3.0;
/// How thick a backing insert that follows a curved face is by default, mm (see `support_depth`).
const BACKING_MM: f64 = 3.0;
/// How far a retention peg's root reaches into the insert by default, mm (clamped pegs).
const PEG_ROOT_BITE: f64 = 1.0;
/// How far a staked peg reaches into the mold body behind the insert plate, mm.
const STAKE_BITE: f64 = 1.5;
/// Least material kept between a clamped peg root and the back of a plate insert, mm.
const PEG_BACK_MARGIN: f64 = 0.1;
/// The least share of a backing insert's place that must be mold (`backed`). Behind a 4 mm layer and
/// a 1.5 mm plate, a 3.5 mm rim round a tall boss keeps 1 % at most, in slivers; a 6 mm rim, or a
/// 2 mm rim round a 1 mm boss, keeps a third, in one piece.
const MIN_BACKED_SHARE: f64 = 0.15;
/// How many points of its place are looked at in the mold (a call takes up to 256).
const BACKING_POINTS: usize = 240;
/// The lid's plate, and how far its lip reaches down into the opening, mm.
const LID_PLATE: f64 = 3.0;
const LID_LIP: f64 = 2.0;
/// How far inside an exposed face the silicone's box ends, mm.
const EXPOSED_HAIR: f64 = 0.01;
/// Margin beyond a registration key's radius the placement probe checks has material round it,
/// mm: shared by the key-placement probe and the key-aware support-offset bound.
const KEY_PROBE_MARGIN: f64 = 0.1;
/// Extra guard kept beyond the key probe's reach in the suggested support offset, mm, so the
/// suggestion stays clear of the boundary where the probe drops the key.
const KEY_BOUND_EXTRA: f64 = 0.1;
/// The most kernel faces a part may have for Automatic to try the exact offset: heavier B-reps
/// (a 202-face prism or a 1,286-face pad plate) make the kernel's round offset take minutes or
/// refuse; Automatic sends them to the stacked outlines instead. Pick Exact offset or Simplified
/// prism to override.
const AUTO_OFFSET_MAX_FACES: usize = 100;
/// How many times the silicone of the stacked outlines the prism may take before the reply says so.
const PRISM_MUCH: f64 = 1.5;

/// How the silicone layer is built.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Method {
    /// The offset when the part looks like one it will take, else the outline.
    Auto,
    /// SolidCraft's exact offset of the part: smooth, but it refuses a part with tiny curved faces.
    Offset,
    /// A stack of thin slabs grown from the part's mesh: any part, but in steps.
    Outline,
    /// Stacked outlines lofted smooth (the Smooth / loft choice): sections sampled round the part's
    /// middle, one middle inside all loops, or each loop's centroid or perimeter, in guarded runs.
    Loft,
    /// One extruded prism: the part's shadow across the pull, grown by the layer thickness. The
    /// cheapest layer in host calls, with more silicone where the part narrows.
    Prism,
}

/// How a retention peg locks into the silicone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PegLock {
    Ribs,
    Head,
    Both,
}

/// How far a retention peg reaches into the silicone: 2/3 of its thickness (standard), or 1/2
/// (short). Both leave the tip short of the part, so a cover of silicone stays over the face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PegLength {
    Normal,
    Short,
}

impl PegLength {
    pub fn fraction(self) -> f64 {
        match self {
            PegLength::Normal => 2.0 / 3.0,
            PegLength::Short => 0.5,
        }
    }
}

/// How close together the retention pegs of one backing insert stand, and the most it gets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PegDensity {
    Sparse,
    Standard,
    Dense,
}

impl PegDensity {
    /// Centre to centre, in peg diameters. A flared head is 1.8 diameters across, so dense still
    /// leaves 0.7 of a diameter of silicone between two heads.
    fn pitch(self) -> f64 {
        match self {
            PegDensity::Sparse => 4.5,
            PegDensity::Standard => 3.0,
            PegDensity::Dense => 2.5,
        }
    }

    /// The most pegs on one insert.
    fn most(self) -> usize {
        match self {
            PegDensity::Sparse => 6,
            PegDensity::Standard => 12,
            PegDensity::Dense => 24,
        }
    }

    fn label(self) -> &'static str {
        match self {
            PegDensity::Sparse => "sparse",
            PegDensity::Standard => "standard",
            PegDensity::Dense => "dense",
        }
    }
}

/// What kind of backing insert a supported face gets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SupportStyle {
    /// The monolithic block: on a flat face the insert runs from the silicone out through the mold
    /// wall (the existing behaviour).
    Block,
    /// A thin face-depth plate (default 3 mm, 1.5 to 5 mm) sitting outside the silicone, pocketed
    /// into the mold body, so the wall stays behind it and the plate can be lifted out and reused.
    Plate,
}

/// How a flat supported face's insert footprint is shaped on the part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SupportFootprint {
    /// Tight to the real face outline on the part mesh (like the symbol shape).
    Tight,
    /// A rectangular plate whose face is the bounding rectangle around the face.
    Plate,
}

/// Where the root of a retention peg ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PegRootMode {
    /// Clamped inside the insert: the root stops short of the insert's back face.
    Clamped,
    /// Staked: the root passes through the insert and into a matching hole in the mold body behind
    /// it, so the insert is held in position in the mold before the pour (plate style).
    Stake,
}

/// How many slabs the stacked-outline layer uses: standard (20), or high density (32: finer steps;
/// each slab costs host calls, so high density is checked against the run's budget).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OutlineDensity {
    Standard,
    High,
}

impl OutlineDensity {
    pub fn slabs(self) -> usize {
        match self {
            OutlineDensity::Standard => SLABS,
            OutlineDensity::High => 32,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            OutlineDensity::Standard => "standard",
            OutlineDensity::High => "high",
        }
    }
}

/// The secondary parting: a second plane that cuts the halves into more pieces.
#[derive(Clone, Debug)]
pub enum Second {
    None,
    /// The plane through a picked flat face of the part.
    Face(Value),
    /// A plane square to a world axis, this far from the part's low side.
    Axis(usize, f64),
}

/// Which halves the secondary parting cuts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Splits {
    Top,
    Bottom,
    Both,
}

/// How many slabs the outline method stacks.
const SLABS: usize = 20;

#[derive(Clone, Debug)]
pub struct Options {
    /// The part is a mesh: [`make`] sets it, so messages leave out the exact offset.
    on_mesh: bool,
    pub method: Method,
    /// Slabs in the stacked-outline layer: standard or high density.
    pub outline_density: OutlineDensity,
    /// Loft the outline layer through smoothed slab sections instead of stacking the steps.
    pub outline_smooth: bool,
    pub body: Vec<String>,
    /// Faces of the part (index, or a point on them) that need solid support: the silicone over them
    /// is thicker or thinner by `support_offset`, and a backing insert holds its outside.
    pub support: Vec<Value>,
    /// Offset, mm, from the layer's thickness over the supported faces: positive adds silicone,
    /// negative thins it. The result stays within 1..20 mm.
    pub support_offset: f64,
    /// A backing insert over each supported face that lifts out of the mold and stays with the
    /// cured silicone.
    pub support_insert: bool,
    /// Monolithic block (existing flat-face behaviour) or a face-depth plate pocketed into the mold.
    pub support_style: SupportStyle,
    /// Tight to the real face outline, or its bounding rectangle: the insert's shape, or without an
    /// insert how far the extra silicone reaches (`support_rectangles`).
    pub support_footprint: SupportFootprint,
    /// Thickness of a plate insert behind the silicone (and of the conformal backing on a curved
    /// face), mm: 1.5 to 5, default 3.
    pub support_depth: f64,
    /// Retention pegs on the backing insert, sunk into the silicone, and how they lock and reach.
    pub pegs: bool,
    pub peg_lock: PegLock,
    pub peg_length: PegLength,
    pub peg_density: PegDensity,
    /// Clamped inside the insert, or staked through into the mold body behind a plate.
    pub peg_anchor: PegRootMode,
    /// Cut a finger notch in the edge of a plate insert (flat faces), to help lift it out.
    pub finger_notch: bool,
    pub second: Second,
    pub second_splits: Splits,
    /// Faces of the part where the user wants a loose insert (to free a lock), and the way it
    /// comes out (world axis and sign), or `None` for the way the face points.
    pub insert_faces: Vec<Value>,
    pub insert_direction: Option<(usize, f64)>,
    /// The silicone layer's thickness, mm.
    pub silicone: f64,
    /// The mother mold's wall outside the layer, mm.
    pub shell: f64,
    pub frame: Frame,
    pub parting: Parting,
    pub parting_face: Option<(String, [f64; 3])>,
    /// No roof on the pour side: the mold stands open there, to pour into.
    pub open_top: bool,
    /// A side of the part left exposed (world axis, sign): the mold stops at the part's face there,
    /// with no silicone or wall beyond it, so the part can be taken out and the silicone poured
    /// with that side up.
    pub exposed: Option<(usize, f64)>,
    /// A rigid fused floor over the exposed face on this side (axis, sign), with its thickness:
    /// the silicone keeps its exposed surface flush with the part, and the floor closes the mold.
    pub floor: Option<(usize, f64)>,
    pub floor_thickness: f64,
    /// With an open top: a lid that closes it after the pour.
    pub lid: bool,
    /// The side pouring comes from (outward direction), world +Z by default.
    pub pour_from: Direction,
    /// Manual pour points: when any are given they replace the automatic spout.
    pub pour_at: Vec<Value>,
    /// Manual vent points: when any are given they replace the automatic vents.
    pub vents_at: Vec<Value>,
    /// Where manual ports end, and the margin above the part for `End::Part`.
    pub port_end: End,
    /// Automatic ports move clear of inserts instead of passing through them.
    pub ports_clear_inserts: bool,
    pub pour: f64,
    pub vents: usize,
    pub vent_diameter: f64,
    pub keys: Option<(f64, f64)>,
    /// A removable piece for each place the mother mold would lock on the part.
    pub doors: bool,
    /// The most pieces in all (the two halves and the doors).
    pub max_pieces: usize,
    /// The gap round a door in its pocket, mm, so a printed door still slides.
    pub door_gap: f64,
    pub density: f64,
    /// Ask Moldability about the part (#16).
    pub check_first: bool,
    pub hide_part: bool,
    pub lay_out: bool,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let silicone = num(p, "silicone_wall", 5.0);
        if !(3.0..=10.0).contains(&silicone) {
            return Err(invalid("silicone_wall", "must be between 3 and 10 mm"));
        }
        let shell = num(p, "shell_wall", 10.0);
        if !(shell.is_finite() && shell >= 3.0) {
            return Err(invalid("shell_wall", "must be at least 3 mm"));
        }
        let support_offset = num(p, "support_offset", 0.0);
        if !(support_offset.is_finite() && (-9.0..=9.0).contains(&support_offset)) {
            return Err(invalid("support_offset", "must be between -9 and 9 mm"));
        }
        let support_layer = silicone + support_offset;
        if !(1.0..=20.0).contains(&support_layer) {
            let lo = (1.0 - silicone).max(-9.0);
            let hi = (20.0 - silicone).min(9.0);
            return Err(invalid(
                "support_offset",
                format!("with a {} mm silicone layer the offset must be between {} and {} mm, so the silicone over supported faces stays between 1 and 20 mm", plan::round(silicone), plan::round(lo), plan::round(hi)),
            ));
        }
        if support_offset >= shell - 3.0 + 1e-9 {
            let most = (shell - 3.0).max(0.0);
            return Err(invalid(
                "support_offset",
                format!(
                    "a {} mm support offset in a {} mm mold wall would leave only {} mm of wall: keep the offset to {} mm or less (at least 3 mm of wall is needed), or make the mold wall thicker",
                    plan::round(support_offset),
                    plan::round(shell),
                    plan::round((shell - support_offset).max(0.0)),
                    plan::round(most)
                ),
            ));
        }
        let peg_lock = match p.get("peg_lock").and_then(Value::as_str).unwrap_or("ribs") {
            "ribs" => PegLock::Ribs,
            "head" => PegLock::Head,
            "both" => PegLock::Both,
            other => return Err(invalid("peg_lock", format!("`{other}` is not ribs, head or both"))),
        };
        let peg_length = match p.get("peg_length").and_then(Value::as_str).unwrap_or("normal") {
            "normal" => PegLength::Normal,
            "short" => PegLength::Short,
            other => return Err(invalid("peg_length", format!("`{other}` is not normal or short"))),
        };
        let peg_density = match p.get("peg_density").and_then(Value::as_str).unwrap_or("standard") {
            "sparse" => PegDensity::Sparse,
            "standard" => PegDensity::Standard,
            "dense" => PegDensity::Dense,
            other => return Err(invalid("peg_density", format!("`{other}` is not sparse, standard or dense"))),
        };
        let support_style = match p.get("support_style").and_then(Value::as_str).unwrap_or("block") {
            "block" => SupportStyle::Block,
            "plate" => SupportStyle::Plate,
            other => return Err(invalid("support_style", format!("`{other}` is not block or plate"))),
        };
        let support_footprint = match p.get("support_footprint").and_then(Value::as_str).unwrap_or("tight") {
            "tight" => SupportFootprint::Tight,
            "plate" => SupportFootprint::Plate,
            other => return Err(invalid("support_footprint", format!("`{other}` is not tight or plate"))),
        };
        let support_depth = num(p, "support_depth", BACKING_MM);
        if !(support_depth.is_finite() && (1.5..=5.0).contains(&support_depth)) {
            return Err(invalid("support_depth", "must be between 1.5 and 5 mm"));
        }
        let peg_anchor = match p.get("peg_anchor").and_then(Value::as_str).unwrap_or("clamped") {
            "clamped" => PegRootMode::Clamped,
            "stake" => PegRootMode::Stake,
            other => return Err(invalid("peg_anchor", format!("`{other}` is not clamped or stake"))),
        };
        let finger_notch = flag(p, "finger_notch", false);
        let support_insert = flag(p, "support_insert", true);
        let pegs = flag(p, "pegs", true);
        let has_support_faces = p.get("support_faces").and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        if has_support_faces && !support_insert && support_footprint == SupportFootprint::Plate && support_offset < 0.0 {
            return Err(invalid(
                "support_footprint",
                "without a backing insert, Rectangular only adds silicone: set Change in silicone over supported faces above 0.05 mm, or set Reinforcement footprint to Tight to thin the silicone over the face itself",
            ));
        }
        if has_support_faces && support_insert && pegs && peg_anchor == PegRootMode::Stake && support_style == SupportStyle::Block {
            return Err(invalid(
                "peg_anchor",
                "stake pegs need the plate insert style: the monolithic block has no mold body behind it to anchor into; set Support insert style to Plate, or use clamped pegs",
            ));
        }
        let insert_direction = match p.get("insert_direction").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => None,
            "-X" => Some((0, -1.0)),
            "+X" => Some((0, 1.0)),
            "-Y" => Some((1, -1.0)),
            "+Y" => Some((1, 1.0)),
            "-Z" => Some((2, -1.0)),
            "+Z" => Some((2, 1.0)),
            other => return Err(invalid("insert_direction", format!("`{other}` is not auto or one of -X, +X, -Y, +Y, -Z, +Z"))),
        };
        let vents = p.get("vents").and_then(Value::as_u64).unwrap_or(2);
        if vents > 8 {
            return Err(invalid("vents", "at most 8"));
        }
        let (parting, parting_face) = casting::flat_parting(p, p.get("parting").and_then(Value::as_str).unwrap_or("widest"))?;
        let open_top = match p.get("top").and_then(Value::as_str).unwrap_or("closed") {
            "closed" => false,
            "open" => true,
            other => return Err(invalid("top", format!("`{other}` is not closed or open"))),
        };
        let method = match p.get("shell_method").and_then(Value::as_str).unwrap_or("auto") {
            "auto" => Method::Auto,
            "offset" => Method::Offset,
            "outline" => Method::Outline,
            "loft" => Method::Loft,
            "prism" => Method::Prism,
            other => return Err(invalid("shell_method", format!("`{other}` is not auto, offset, outline, loft or prism"))),
        };
        let outline_density = match p.get("outline_density").and_then(Value::as_str).unwrap_or("standard") {
            "standard" => OutlineDensity::Standard,
            "high" => OutlineDensity::High,
            other => return Err(invalid("outline_density", format!("`{other}` is not standard or high"))),
        };
        let outline_smooth = flag(p, "outline_smooth", false);
        let max_pieces = p.get("max_pieces").and_then(Value::as_u64).unwrap_or(6);
        if !(2..=8).contains(&max_pieces) {
            return Err(invalid("max_pieces", "2 to 8"));
        }
        let pour_from = match p.get("pour_from").and_then(Value::as_str) {
            None => Direction::TOP,
            Some(s) => Direction::parse(s).ok_or_else(|| invalid("pour_from", format!("`{s}` is not one of -X, +X, -Y, +Y, -Z, +Z")))?,
        };
        let mut exposed = match p.get("exposed_face").and_then(Value::as_str).unwrap_or("none") {
            "none" => None,
            other => Some(Direction::parse(other).ok_or_else(|| invalid("exposed_face", format!("`{other}` is not none or one of -X, +X, -Y, +Y, -Z, +Z")))?.as_side()),
        };
        let floor_on = flag(p, "floor", false);
        let floor_face = match p.get("floor_face").and_then(Value::as_str) {
            None => Direction { axis: 2, sign: -1.0 },
            Some(s) => Direction::parse(s).ok_or_else(|| invalid("floor_face", format!("`{s}` is not one of -X, +X, -Y, +Y, -Z, +Z")))?,
        };
        let floor_thickness = num(p, "floor_thickness", 3.0);
        if !(floor_thickness.is_finite() && floor_thickness >= 0.8) {
            return Err(invalid("floor_thickness", "must be at least 0.8 mm"));
        }
        let floor = if floor_on {
            let fs = floor_face.as_side();
            match exposed {
                None => {
                    exposed = Some(fs);
                    Some(fs)
                }
                Some(e) if e == fs => Some(fs),
                Some(e) => {
                    let name = |(a, s): (usize, f64)| format!("{}{}", if s < 0.0 { "-" } else { "+" }, ["X", "Y", "Z"][a]);
                    return Err(invalid(
                        "floor_face",
                        format!("the floor is on {} but Exposed face is {}: set Floor side to {}, or set Exposed face to None to expose the floor side", floor_face.label(), name(e), name(e)),
                    ));
                }
            }
        } else {
            None
        };
        if open_top && exposed == Some(pour_from.as_side()) {
            return Err(invalid(
                "top",
                format!("the {} side is both the exposed face and the side pouring comes from, with Top set Open, which leaves no roof: set Top to Closed, set Pour from to another side, or pick another Exposed face", pour_from.label()),
            ));
        }
        let second = match p.get("second_parting").and_then(Value::as_str).unwrap_or("none") {
            "none" => Second::None,
            "face" => match p.get("second_face").and_then(Value::as_array).and_then(|a| a.first()) {
                Some(item) => Second::Face(item.clone()),
                None => return Err(invalid("second_face", "pick the flat face the secondary parting runs through")),
            },
            "axis" => {
                let axis = match p.get("second_axis").and_then(Value::as_str).unwrap_or("Y") {
                    "X" => 0,
                    "Y" => 1,
                    "Z" => 2,
                    other => return Err(invalid("second_axis", format!("`{other}` is not X, Y or Z"))),
                };
                let position = num(p, "second_position", 10.0);
                if !(position.is_finite() && position >= 0.0) {
                    return Err(invalid("second_position", "must be 0 or more: how far from the part's low side"));
                }
                Second::Axis(axis, position)
            }
            other => return Err(invalid("second_parting", format!("`{other}` is not none, face or axis"))),
        };
        let second_splits = match p.get("second_splits").and_then(Value::as_str).unwrap_or("both") {
            "top" => Splits::Top,
            "bottom" => Splits::Bottom,
            "both" => Splits::Both,
            other => return Err(invalid("second_splits", format!("`{other}` is not top, bottom or both"))),
        };
        let pour_at = p.get("pour_at").and_then(Value::as_array).cloned().unwrap_or_default();
        let vents_at = p.get("vents_at").and_then(Value::as_array).cloned().unwrap_or_default();
        if pour_at.len() > 1 {
            return Err(invalid("pour_at", "at most one pour point (the automatic spout is one hole)"));
        }
        if vents_at.len() > MAX_VENTS {
            return Err(invalid("vents_at", "at most 8 vent points"));
        }
        let port_margin = num(p, "port_margin", 0.5);
        if !(port_margin.is_finite() && port_margin >= 0.05) {
            return Err(invalid("port_margin", "must be at least 0.05 mm"));
        }
        let port_end = match p.get("port_depth").and_then(Value::as_str).unwrap_or("part") {
            "part" => End::Part { margin: port_margin },
            "through" => End::Through { extra: 1.0 },
            other => return Err(invalid("port_depth", format!("`{other}` is not part or through"))),
        };
        let ports_clear_inserts = match p.get("ports_at_inserts").and_then(Value::as_str).unwrap_or("through") {
            "through" => false,
            "clear" => true,
            other => return Err(invalid("ports_at_inserts", format!("`{other}` is not through or clear"))),
        };
        Ok(Options {
            second,
            second_splits,
            exposed,
            floor,
            floor_thickness,
            pour_from,
            pour_at,
            vents_at,
            port_end,
            ports_clear_inserts,
            method,
            outline_density,
            outline_smooth,
            body: host::picked_bodies(p, "body")?,
            support: p.get("support_faces").and_then(Value::as_array).cloned().unwrap_or_default(),
            support_offset,
            support_insert,
            support_style,
            support_footprint,
            support_depth,
            pegs,
            peg_lock,
            peg_length,
            peg_density,
            peg_anchor,
            finger_notch,
            insert_faces: p.get("insert_faces").and_then(Value::as_array).cloned().unwrap_or_default(),
            insert_direction,
            silicone,
            shell,
            frame: casting::frame(p)?,
            parting,
            parting_face,
            on_mesh: false,
            open_top,
            lid: open_top && flag(p, "lid", false),
            pour: positive(p, "pour_diameter", 10.0)?,
            vents: vents as usize,
            vent_diameter: positive(p, "vent_diameter", 3.0)?,
            keys: casting::keys(p, true, 5.0, 0.2)?,
            doors: flag(p, "doors", true),
            max_pieces: max_pieces as usize,
            door_gap: num(p, "door_gap", 0.3).clamp(0.0, 2.0),
            density: num(p, "density", 1.1).clamp(0.5, 3.0),
            check_first: flag(p, "check_first", true),
            hide_part: flag(p, "hide_part", true),
            lay_out: flag(p, "lay_out", false),
        })
    }
}

/// The largest support offset, mm, that still leaves room for the registration keys in a `shell`
/// mm wall: the keys sit at the wall's middle (`shell / 2` from the nominal silicone box), their
/// top socket reaches `d / 2 + clearance` back from there, the placement probe checks
/// `KEY_PROBE_MARGIN` beyond that, and `KEY_BOUND_EXTRA` keeps the suggestion off that boundary.
/// Never negative. A thicker offset is not refused: a key it reaches is left out, and the note
/// names this offset.
fn key_offset_bound(shell: f64, d: f64, clearance: f64) -> f64 {
    (shell / 2.0 - d / 2.0 - clearance - KEY_PROBE_MARGIN - KEY_BOUND_EXTRA).max(0.0)
}

/// Whether a supported face can reach the registration keys when the silicone over it is made
/// thicker. Keys sit on the walls across the pull axis, so a curved face, a face with no flat
/// normal, or a plane whose normal is not parallel to the pull axis (`abs(n . pull) < 0.999`) can;
/// a flat top or bottom face square to the pull keeps the wall-only limit.
fn face_key_constrained(face: &Value, pull: [f64; 3]) -> bool {
    if face["surface_type"] != "plane" {
        return true;
    }
    let Some(n) = host::triple(&face["plane_normal"]).and_then(unit) else {
        return true;
    };
    dot(n, pull).abs() < 0.999
}

/// The keys the mold gets, of the places found sound: any three of the four walls key the halves
/// one way only. With all four sound, the wall facing the pour side is left out when there is one,
/// so the pour hole and vent need not move off the middle of the part for a wall key.
fn placed_keys(sound: &[bool], toward_pour: &[bool; 4]) -> Vec<usize> {
    let mut valid: Vec<usize> = (0..sound.len()).filter(|&i| sound[i]).collect();
    if valid.len() > 3
        && let Some(pos) = valid.iter().position(|&i| toward_pour[i])
    {
        valid.remove(pos);
    }
    valid.truncate(3);
    valid
}

/// Whether thinner silicone over the supported faces would bring a key back: one of those it alone
/// has taken would be among the keys placed with it sound.
fn silicone_costs_a_key(sound: &[bool], by_silicone: &[bool], toward_pour: &[bool; 4]) -> bool {
    let would: Vec<bool> = sound.iter().zip(by_silicone).map(|(&a, &b)| a || b).collect();
    placed_keys(&would, toward_pour).into_iter().any(|i| by_silicone[i])
}

/// The triangles of the picked faces over which thicker silicone can reach a registration key
/// (`face_key_constrained`). A free-form face's triangles can't be told apart, so it gives none.
fn side_face_triangles(mesh: &Mesh, list: &[Value], support_idx: &[usize], pull: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
    support_idx
        .iter()
        .filter_map(|&i| list.get(i))
        .filter(|face| face_key_constrained(face, pull))
        .filter_map(|face| curved_patch(mesh, list.len(), face, host::triple(&face["point"])?))
        .flat_map(|(_, _, patch)| patch.into_iter().map(|t| mesh.triangles[t].map(|v| mesh.points[v])))
        .collect()
}

/// The part's mesh with some faces, each given as its triangles, moved `by` along their normals (out
/// for more): what a layer with another thickness over those faces is grown from. The faces beside
/// them stretch or shrink along, as every corner at a moved corner's place moves with it.
fn with_faces_moved(mesh: &Mesh, faces: &[Vec<usize>], by: f64) -> Mesh {
    let place = |p: [f64; 3]| p.map(|x| (x * 1e5).round() as i64);
    let mut shift: std::collections::HashMap<[i64; 3], [f64; 3]> = std::collections::HashMap::new();
    for face in faces {
        let mut normals: std::collections::HashMap<[i64; 3], [f64; 3]> = std::collections::HashMap::new();
        for &t in face {
            let [a, b, c] = mesh.triangles[t].map(|i| mesh.points[i]);
            let side = |to: [f64; 3]| [0, 1, 2].map(|i| to[i] - a[i]);
            let Some(n) = unit(cross(side(b), side(c))) else { continue };
            for p in [a, b, c] {
                let sum = normals.entry(place(p)).or_default();
                *sum = [0, 1, 2].map(|i| sum[i] + n[i]);
            }
        }
        for (at, n) in normals {
            let Some(n) = unit(n) else { continue };
            let sum = shift.entry(at).or_default();
            *sum = [0, 1, 2].map(|i| sum[i] + by * n[i]);
        }
    }
    let points = mesh.points.iter().map(|&p| shift.get(&place(p)).map_or(p, |s| [0, 1, 2].map(|i| p[i] + s[i]))).collect();
    Mesh { points, triangles: mesh.triangles.clone(), shift: mesh.shift }
}

/// Whether every one of `points` lies within `reach` of the `triangles`: a key whose failed probe
/// points all do was taken by the silicone over those faces, and by nothing else.
fn all_within(points: &[[f64; 3]], triangles: &[[[f64; 3]; 3]], reach: f64) -> bool {
    points.iter().all(|&p| triangles.iter().any(|t| triangle_distance(p, t) <= reach))
}

/// Whether SolidCraft's offset will take the part at this layer. A refused command ends the run, so
/// `Auto` has to look first: a part with faces that are neither planes nor the usual curves (made
/// from a mesh, say) is sent to the outline method, and so is one with a hollow curve (a hole, an
/// inside fillet) tighter than the layer, where the offset folds, one with a shape
/// [`offset_guard::refused`] knows, and a heavy B-rep with more than `AUTO_OFFSET_MAX_FACES` faces,
/// where the kernel's round offset grinds or refuses. The prism is never chosen automatically: it
/// is only built when picked.
fn offset_will_work(o: &Options, part: &str, mesh: &Mesh) -> Result<bool, PluginError> {
    match o.method {
        Method::Offset => return Ok(true),
        Method::Outline | Method::Loft | Method::Prism => return Ok(false),
        Method::Auto => {}
    }
    let faces = run("model.faces", json!({"body": part}))?;
    let list = faces["faces"].as_array().cloned().unwrap_or_default();
    if list.iter().any(|f| f["surface_type"] == "other") || list.len() > AUTO_OFFSET_MAX_FACES || offset_guard::refused(&list, mesh, o.silicone) {
        return Ok(false);
    }
    let mut probes: Vec<Value> = Vec::new();
    for f in &list {
        let (radius, centre, axis) = if let Some(r) = f["cylinder"]["radius"].as_f64() {
            (r, host::triple(&f["cylinder"]["origin"]), host::triple(&f["cylinder"]["axis"]))
        } else if let Some(r) = f["sphere"]["radius"].as_f64() {
            (r, host::triple(&f["sphere"]["center"]), None)
        } else {
            continue;
        };
        // A slot with round ends exactly as tight as the layer is refused too.
        if radius > o.silicone + 1e-3 {
            continue;
        }
        let (Some(p), Some(c)) = (host::triple(&f["point"]), centre) else { continue };
        let mut radial = [0, 1, 2].map(|i| p[i] - c[i]);
        if let Some(a) = axis {
            let along: f64 = (0..3).map(|i| radial[i] * a[i]).sum();
            radial = [0, 1, 2].map(|i| radial[i] - along * a[i]);
        }
        let len = radial.iter().map(|x| x * x).sum::<f64>().sqrt();
        if len > 1e-9 && probes.len() < 250 {
            probes.push(json!([0, 1, 2].map(|i| p[i] + radial[i] / len * 0.3)));
        }
    }
    if probes.is_empty() {
        return Ok(true);
    }
    // A probe just off the face, away from its axis, that is inside the part means the part's
    // material is outside the curve: a hollow one.
    let r = run("inspect.classify_points", json!({"body": part, "points": probes}))?;
    let hollow = r["results"].as_array().into_iter().flatten().any(|x| x["class"] == "inside");
    Ok(!hollow)
}

/// The index in `list` (the part's faces from `model.faces`) of each picked face: by its `index`,
/// else the face whose own point is where the pick is.
fn pick_indices(items: &[Value], list: &[Value], field: &str) -> Result<Vec<usize>, PluginError> {
    let mut out: Vec<usize> = Vec::new();
    for item in items {
        let index = item["index"].as_u64().map(|i| i as usize).or_else(|| {
            let at = host::triple(&item["point"])?;
            list.iter().position(|f| host::triple(&f["point"]).is_some_and(|p| (0..3).all(|i| (p[i] - at[i]).abs() < 1e-3)))
        });
        match index {
            Some(i) if i < list.len() => {
                if !out.contains(&i) {
                    out.push(i);
                }
            }
            _ => return Err(invalid(field, "pick faces of the part itself")),
        }
    }
    Ok(out)
}

/// [`combine_merge`] on the mother mold, setting `lumps` when the cut left it in separate lumps,
/// which stay in its one body. Gives whether more than specks came off.
fn mold_combine(mold: &str, lumps: &mut bool, args: Value) -> Result<bool, PluginError> {
    let reply = combine_merge(mold, args)?;
    *lumps |= split_reply(&reply);
    Ok(split_in_earnest(mold, &reply))
}

/// The offset cut of the mother mold when the silicone over some faces is to be thicker or thinner
/// than the layer: the cut is made with a copy of the part whose picked faces are moved by the
/// offset (in for less, out for more), so the whole copy's offset by the layer leaves exactly the
/// asked thickness over them. Gives what `mold_combine` does.
fn cut_with_support(o: &Options, mold: &str, lumps: &mut bool, part: &str, list: &[Value], picked: &[usize]) -> Result<bool, PluginError> {
    if picked.len() >= list.len() {
        return Err(invalid("support_faces", "leave some faces unpicked: those get the full layer"));
    }
    let points = support_face_points(list, picked)?;
    let tool = host::copy(part, "Support tool")?;
    run("solid.offset_face", json!({"body": tool, "faces": points, "distance": o.support_offset}))?;
    let split = mold_combine(mold, lumps, json!({"target": mold, "tools": [tool], "operation": "cut", "keep_tools": true, "offset": o.silicone, "offset_edges": "round"}))?;
    run("solid.remove", json!({"bodies": [tool]}))?;
    Ok(split)
}

/// Points on the picked faces, for `solid.offset_face`.
fn support_face_points(list: &[Value], picked: &[usize]) -> Result<Vec<[f64; 3]>, PluginError> {
    picked
        .iter()
        .map(|&i| host::triple(&list[i]["point"]).ok_or_else(|| PluginError::Trap(format!("face {i} has no point"))))
        .collect()
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = dot(v, v).sqrt();
    (len > 1e-12).then(|| v.map(|x| x / len))
}

/// A flat face's frame: centre `c`, outward unit normal `n`, and in-plane axes `e1`, `e2` with
/// `e1 x e2 = n`.
#[derive(Clone, Copy, Debug)]
struct FacePlane {
    c: [f64; 3],
    n: [f64; 3],
    e1: [f64; 3],
    e2: [f64; 3],
}

impl FacePlane {
    /// The point at (u, v) from the face's centre.
    fn at(&self, u: f64, v: f64) -> [f64; 3] {
        [0, 1, 2].map(|i| self.c[i] + self.e1[i] * u + self.e2[i] * v)
    }

    /// `p` moved `w` along the outward normal.
    fn along(&self, p: [f64; 3], w: f64) -> [f64; 3] {
        [0, 1, 2].map(|i| p[i] + self.n[i] * w)
    }

    fn axis_aligned(&self) -> bool {
        fn one(x: f64) -> bool {
            x.abs() < 1e-9 || (x.abs() - 1.0).abs() < 1e-9
        }
        [self.n, self.e1, self.e2].iter().all(|v| v.iter().all(|&x| one(x)))
    }
}

/// The frame of a flat face of the part. Curved faces are refused: pegs and the backing insert are
/// cut square to a plane.
fn face_plane(face: &Value, centre: [f64; 3]) -> Result<FacePlane, PluginError> {
    let n = host::triple(&face["plane_normal"]).and_then(unit).ok_or_else(|| invalid("support_faces", "pick a face: a flat face, or a curved one with the exact offset method"))?;
    let c = host::triple(&face["centroid"]).or_else(|| host::triple(&face["point"])).unwrap_or(centre);
    // The rotation taking +Z to n, applied to +X, gives e1; e2 = n x e1 so e1 x e2 = n.
    let u = cross([0.0, 0.0, 1.0], n);
    let s = dot(u, u).sqrt();
    let (e1, e2) = if s < 1e-9 {
        if n[2] >= 0.0 {
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        } else {
            ([1.0, 0.0, 0.0], [0.0, -1.0, 0.0])
        }
    } else {
        let axis = u.map(|x| x / s);
        let angle = n[2].clamp(-1.0, 1.0).acos();
        let (c0, sn) = (angle.cos(), angle.sin());
        let x = [1.0, 0.0, 0.0];
        let ax = cross(axis, x);
        let ad = dot(axis, x);
        let e1 = [0, 1, 2].map(|i| x[i] * c0 + ax[i] * sn + axis[i] * ad * (1.0 - c0));
        (e1, cross(n, e1))
    };
    Ok(FacePlane { c, n, e1, e2 })
}

/// A flat face's reach in its own plane, from the mesh points on the face near its middle, or a
/// square about the middle as big as its area. (low, high) on `e1`, `e2` from the face's centre.
fn plane_footprint(mesh: &Mesh, fp: &FacePlane, area: f64) -> ([f64; 2], [f64; 2]) {
    let reach = 1.5 * area.sqrt() + 1.0;
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut found = 0;
    for p in &mesh.points {
        let d = [0, 1, 2].map(|i| p[i] - fp.c[i]);
        if dot(d, fp.n).abs() < 0.08 {
            let (u, v) = (dot(d, fp.e1), dot(d, fp.e2));
            if u.hypot(v) <= reach {
                lo = [lo[0].min(u), lo[1].min(v)];
                hi = [hi[0].max(u), hi[1].max(v)];
                found += 1;
            }
        }
    }
    if found < 3 {
        let half = 0.6 * area.sqrt();
        return ([-half, -half], [half, half]);
    }
    (lo, hi)
}

/// How far a backing-insert slab reaches past the mold block (h), from the plane `t` outside the
/// face.
fn slab_height(fp: &FacePlane, t: f64, wmin: [f64; 3], wmax: [f64; 3]) -> f64 {
    let plane = fp.along(fp.c, t);
    let mut far = f64::NEG_INFINITY;
    for k in 0..8 {
        let corner = [0, 1, 2].map(|i| if k >> i & 1 == 0 { wmin[i] } else { wmax[i] });
        let rel = [0, 1, 2].map(|i| corner[i] - plane[i]);
        far = far.max(dot(rel, fp.n));
    }
    (far + 1.0).max(1.0)
}

/// The world box of a slab of height `h` from the plane `t` outside a flat face, over the footprint
/// `[u0, u1] x [v0, v1]`.
#[allow(clippy::too_many_arguments)]
fn slab_bounds_span(fp: &FacePlane, u0: f64, u1: f64, v0: f64, v1: f64, t: f64, h: f64) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for &(u, v, w) in &[(u0, v0, 0.0), (u1, v0, 0.0), (u1, v1, 0.0), (u0, v1, 0.0), (u0, v0, h), (u1, v0, h), (u1, v1, h), (u0, v1, h)] {
        let p = fp.along(fp.at(u, v), t + w);
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    (lo, hi)
}

/// A slab of height `h` standing on the plane `t` outside a flat face: the tool that cuts a backing
/// insert whose inner surface is parallel to the face, either the monolithic block (reaching past
/// the mold block) or a face-depth plate of `h` mm. Gives the body and its world box. Axis-aligned
/// faces take one box; tilted faces a box turned to the normal.
#[allow(clippy::too_many_arguments)]
fn oriented_slab_span(fp: &FacePlane, u0: f64, u1: f64, v0: f64, v1: f64, t: f64, h: f64) -> Result<(String, [f64; 3], [f64; 3]), PluginError> {
    let (lo, hi) = slab_bounds_span(fp, u0, u1, v0, v1, t, h);
    let plane = fp.along(fp.c, t);
    let slab = if fp.axis_aligned() {
        host::block(lo, hi, "Support slab")?
    } else {
        let body = host::block([u0, v0, 0.0], [u1, v1, h], "Support slab")?;
        // Right-handed rotation taking +X, +Y, +Z to e1, e2, n.
        let axis = unit(cross([0.0, 0.0, 1.0], fp.n)).unwrap_or([1.0, 0.0, 0.0]);
        let angle = fp.n[2].clamp(-1.0, 1.0).acos().to_degrees();
        run(
            "solid.move",
            json!({"bodies": [body], "axis": axis, "angle": format!("{angle:.9} deg"), "origin": [0.0, 0.0, 0.0], "translate": plane}),
        )?;
        body
    };
    Ok((slab, lo, hi))
}

/// A supported face's frame and footprint on the part. A flat face keeps its plane frame and its
/// true outline (the boundary loops of the face on the part mesh, in plane coordinates from the
/// face centroid); a curved face has no plane frame and is backed by a piece that follows it
/// (`surface.unstitch` + `surface.thicken`), with its own footprint `None`.
#[derive(Clone)]
struct SupportGeom {
    fp: Option<FacePlane>,
    lo: [f64; 2],
    hi: [f64; 2],
    /// The face's area, mm².
    area: f64,
    /// Boundary loops of the flat face (outer first in size, holes after), counter-clockwise outer.
    outline: Vec<Vec<(f64, f64)>>,
    /// Where the outline layer over the face is made flat (`flatten_footprint`); empty when it is
    /// not.
    flatten: Vec<Vec<(f64, f64)>>,
}

impl SupportGeom {
    fn is_flat(&self) -> bool {
        self.fp.is_some()
    }
}

fn support_geoms(list: &[Value], support_idx: &[usize], mesh: &Mesh, centre: [f64; 3]) -> Result<Vec<SupportGeom>, PluginError> {
    support_idx
        .iter()
        .map(|&i| {
            let face = &list[i];
            let flat = face["surface_type"] == "plane" || face.get("plane_normal").is_some_and(|n| !n.is_null());
            if !flat {
                // A face that gives no area counts as a big one.
                let area = face["area"].as_f64().unwrap_or(f64::INFINITY);
                return Ok(SupportGeom { fp: None, lo: [0.0; 2], hi: [0.0; 2], area, outline: Vec::new(), flatten: Vec::new() });
            }
            let fp = face_plane(face, centre)?;
            let area = face["area"].as_f64().unwrap_or(1.0).max(1.0);
            let (lo, hi) = plane_footprint(mesh, &fp, area);
            let seed = host::triple(&face["point"]).or_else(|| host::triple(&face["centroid"])).unwrap_or(fp.c);
            let outline = face_outline(mesh, &fp, seed).unwrap_or_default();
            Ok(SupportGeom { fp: Some(fp), lo, hi, area, outline, flatten: Vec::new() })
        })
        .collect()
}

fn poly_area(p: &[(f64, f64)]) -> f64 {
    let n = p.len();
    (0..n).map(|k| p[k].0 * p[(k + 1) % n].1 - p[(k + 1) % n].0 * p[k].1).sum::<f64>() / 2.0
}

/// Whether (u, v) lies inside a face outline: in its largest loop, and not in a hole loop.
fn inside_outline(outline: &[Vec<(f64, f64)>], u: f64, v: f64) -> bool {
    fn in_loop(loop_: &[(f64, f64)], u: f64, v: f64) -> bool {
        let n = loop_.len();
        let mut inside = false;
        let mut j = n - 1;
        for i in 0..n {
            let (xi, yi) = loop_[i];
            let (xj, yj) = loop_[j];
            if (yi > v) != (yj > v) && u < (xj - xi) * (v - yi) / (yj - yi) + xi {
                inside = !inside;
            }
            j = i;
        }
        inside
    }
    let Some((outer, rest)) = outline.split_first() else { return true };
    in_loop(outer, u, v) && !rest.iter().any(|h| in_loop(h, u, v))
}

/// How far a mesh point may lie from a flat face's plane and still be on it.
fn plane_tolerance(mesh: &Mesh) -> f64 {
    let (lo, hi) = mesh.bounds();
    let size = (0..3).map(|i| hi[i] - lo[i]).fold(0.0f64, f64::max).max(1.0);
    (2e-3 * size).max(0.02)
}

/// How far above a flat face's plane mesh may sit and still be taken as on the face when working
/// out what rises from it. Bounded (unlike `plane_tolerance`, which grows with the part size to
/// absorb its tessellation): a 1 mm boss on a 1 m face must still count as rising.
fn raised_tolerance(mesh: &Mesh) -> f64 {
    plane_tolerance(mesh).min(0.05)
}

/// The boundary loops of the flat face of the part lying in `fp`'s plane, taken from the part's
/// mesh triangles on that plane (the connected patch at `seed`). Returns plane coordinates (u, v)
/// from the face centroid, the largest loop first and counter-clockwise, any holes after it.
/// `None` when the mesh has no usable patch there (the caller falls back to a rectangle).
fn face_outline(mesh: &Mesh, fp: &FacePlane, seed: [f64; 3]) -> Option<Vec<Vec<(f64, f64)>>> {
    // Undo host::part_mesh's bbox-alignment shift: on a tessellated face it moves the outline's
    // centre and sets one side flush with the true face edge, where it can stick to a cavity wall.
    let pts: Vec<[f64; 3]> = mesh
        .points
        .iter()
        .map(|p| [0, 1, 2].map(|i| p[i] - mesh.shift[i]))
        .collect();
    let (bmin, bmax) = mesh.bounds();
    let size = (0..3).map(|i| bmax[i] - bmin[i]).fold(0.0f64, f64::max).max(1.0);
    let plane_tol = plane_tolerance(mesh);
    let on_plane: Vec<usize> = (0..mesh.triangles.len())
        .filter(|&k| {
            mesh.triangles[k].iter().all(|&vi| {
                let p = pts[vi];
                dot([0, 1, 2].map(|i| p[i] - fp.c[i]), fp.n).abs() <= plane_tol
            })
        })
        .collect();
    if on_plane.is_empty() {
        return None;
    }
    let centroid_of = |k: usize| {
        let ps = mesh.triangles[k].map(|vi| pts[vi]);
        [0, 1, 2].map(|i| (ps[0][i] + ps[1][i] + ps[2][i]) / 3.0)
    };
    let seed_tri = *on_plane.iter().min_by(|&&a, &&b| {
        let ca = centroid_of(a);
        let cb = centroid_of(b);
        let da: f64 = (0..3).map(|i| (ca[i] - seed[i]).powi(2)).sum();
        let db: f64 = (0..3).map(|i| (cb[i] - seed[i]).powi(2)).sum();
        da.total_cmp(&db)
    })?;
    // Connected patch through shared edges.
    let mut edge_tris: std::collections::HashMap<(usize, usize), Vec<usize>> = std::collections::HashMap::new();
    for &k in &on_plane {
        let [a, b, c] = mesh.triangles[k];
        for (p, q) in [(a, b), (b, c), (c, a)] {
            edge_tris.entry((p.min(q), p.max(q))).or_default().push(k);
        }
    }
    let mut in_patch: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut stack = vec![seed_tri];
    in_patch.insert(seed_tri);
    while let Some(k) = stack.pop() {
        let [a, b, c] = mesh.triangles[k];
        for (p, q) in [(a, b), (b, c), (c, a)] {
            if let Some(adj) = edge_tris.get(&(p.min(q), p.max(q))) {
                for &t in adj {
                    if in_patch.insert(t) {
                        stack.push(t);
                    }
                }
            }
        }
    }
    // Count edges in the patch to find the boundary, keeping each boundary edge's direction.
    let mut edge_count: std::collections::HashMap<(usize, usize), usize> = std::collections::HashMap::new();
    for &k in &in_patch {
        let [a, b, c] = mesh.triangles[k];
        for (p, q) in [(a, b), (b, c), (c, a)] {
            *edge_count.entry((p.min(q), p.max(q))).or_default() += 1;
        }
    }
    let mut next: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    let mut edge_total = 0usize;
    for &k in &in_patch {
        let [a, b, c] = mesh.triangles[k];
        for (p, q) in [(a, b), (b, c), (c, a)] {
            if edge_count.get(&(p.min(q), p.max(q))) == Some(&1) {
                next.entry(p).or_default().push(q);
                edge_total += 1;
            }
        }
    }
    let mut visited = 0usize;
    let mut loops: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut starts: Vec<usize> = next.keys().copied().collect();
    starts.sort_unstable();
    while visited < edge_total {
        let Some((&start, _)) = starts.iter().find_map(|s| next.get(s).filter(|v| !v.is_empty()).map(|v| (s, v))) else { break };
        let mut ring: Vec<usize> = Vec::new();
        let mut cur = start;
        loop {
            let Some(list) = next.get_mut(&cur) else { break };
            let Some(nx) = list.pop() else { break };
            visited += 1;
            ring.push(cur);
            cur = nx;
            if cur == start || visited > edge_total {
                break;
            }
        }
        if ring.len() < 3 {
            continue;
        }
        // Simplify: drop repeated and collinear points.
        let mut simp: Vec<usize> = Vec::with_capacity(ring.len());
        for &vi in &ring {
            while simp.len() >= 2 {
                let a = pts[simp[simp.len() - 2]];
                let b = pts[simp[simp.len() - 1]];
                let c = pts[vi];
                let ab = [0, 1, 2].map(|i| b[i] - a[i]);
                let bc = [0, 1, 2].map(|i| c[i] - b[i]);
                let cr = cross(ab, bc);
                if dot(cr, cr).sqrt() < 1e-9 * size {
                    simp.pop();
                } else {
                    break;
                }
            }
            if simp.last() != Some(&vi) {
                simp.push(vi);
            }
        }
        while simp.len() >= 2 && simp.first() == simp.last() {
            simp.pop();
        }
        if simp.len() >= 3 {
            let pts: Vec<(f64, f64)> = simp
                .iter()
                .map(|&vi| {
                    let d = [0, 1, 2].map(|i| pts[vi][i] - fp.c[i]);
                    (dot(d, fp.e1), dot(d, fp.e2))
                })
                .collect();
            if pts.iter().map(|p| p.0 * p.0 + p.1 * p.1).sum::<f64>() > 1e-12 {
                loops.push(pts);
            }
        }
    }
    if loops.is_empty() {
        return None;
    }
    // Counter-clockwise orientation relative to the face normal; the largest loop is the outer one.
    loops.sort_by(|a, b| poly_area(b).abs().total_cmp(&poly_area(a).abs()));
    if poly_area(&loops[0]) < 0.0 {
        for l in &mut loops {
            l.reverse();
        }
    }
    Some(loops)
}

/// A prism over a flat face's outline: its sketch on the plane at `start` outside the face, extruded
/// `height` along the face normal. Each region (an outer loop with its holes, by the sketch's
/// even-odd nesting) gets its own sketch and extrusion, one body each, so its history belongs only
/// to that body and is removed: a single extrusion of several regions would share its feature
/// between bodies and the host refuses to remove it. The tool leaves nothing behind in the design.
fn outline_prism(f: Frame, fp: &FacePlane, outline: &[Vec<(f64, f64)>], start: f64, height: f64, name: &str) -> Result<Vec<String>, PluginError> {
    let _ = f;
    let regions = keepout::grouped(outline);
    let many = regions.len() > 1;
    let mut bodies = Vec::with_capacity(regions.len());
    for (r, region) in regions.into_iter().enumerate() {
        let tag = if many { format!(" {}", r + 1) } else { String::new() };
        let reply = run("sketch.create", json!({
            "plane": {"origin": fp.along(fp.c, start), "x_dir": fp.e1, "y_dir": fp.e2},
            "name": format!("{name} outline{tag}")
        }))?;
        let id = reply["sketch"].clone();
        for ring in &region {
            let points: Vec<[f64; 2]> = ring.iter().map(|&(u, v)| [u, v]).collect();
            run("sketch.line", json!({"points": points, "closed": true}))?;
        }
        run("sketch.finish", json!({}))?;
        let made = run("solid.extrude", json!({"sketch": id, "distance": height, "operation": "new", "body_name": format!("{name}{tag}")}))?;
        let first = host::created(&made, "solid.extrude")?;
        let body = made["created_bodies"].as_array().into_iter().flatten().find_map(|v| v.as_str()).map(str::to_string).unwrap_or(first);
        run("body.remove_history", json!({"body": body}))?;
        bodies.push(body);
    }
    Ok(bodies)
}

/// The bodies a combine reply says it created, beyond its target.
fn created_bodies(reply: &Value) -> Vec<String> {
    reply["created_bodies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect()
}

/// Whether a combine reply says it split the target into separate bodies: extra `created_bodies`
/// or a split `note`. A missing or short reply field is no signal.
fn split_reply(reply: &Value) -> bool {
    reply["created_bodies"].as_array().is_some_and(|a| !a.is_empty()) || reply["note"].as_str().is_some_and(|n| n.contains("split"))
}

/// Whether a combine reply says it split the `target` into bodies of which two or more are more
/// than specks; so too when it gives no volumes.
fn split_in_earnest(target: &str, reply: &Value) -> bool {
    let created = created_bodies(reply);
    let names: Vec<&str> = std::iter::once(target).chain(created.iter().map(String::as_str)).collect();
    split_reply(reply) && (created.is_empty() || noted_volumes(reply, &names).is_none_or(|mm3| mm3.iter().filter(|&&v| v >= layout::DEBRIS_MM3).count() > 1))
}

/// The start of the note for a silicone layer cut into separate pieces, which `split_note_end`
/// ends. `pieces` is the total number of pieces and `split_ml` the volume of the pieces cut off,
/// when known (a host that only gives a split note leaves them unknown).
fn silicone_split_note(pieces: Option<usize>, split_ml: Option<f64>) -> String {
    let detail = match (pieces, split_ml) {
        (Some(n), Some(ml)) => format!("into {n} separate pieces ({ml:.1} ml split off)"),
        (Some(n), None) => format!("into {n} separate pieces"),
        (None, Some(ml)) => format!("into separate pieces ({ml:.1} ml split off)"),
        (None, None) => "into separate pieces".to_string(),
    };
    format!("the silicone was cut {detail}")
}

/// What is known of the holes of a silicone layer's separate pieces.
enum Filled {
    /// Every one of so many pieces has a pour hole and a vent, or is open.
    All(usize),
    /// Some have not: `unfilled_pieces_note`.
    Not(String),
    /// Nothing, of so many pieces when that is known.
    Unknown(Option<usize>),
    /// There is one piece, and specks.
    OnePiece,
}

/// The end of the note for a silicone layer cut into separate pieces.
fn split_note_end(filled: &Filled) -> String {
    match filled {
        Filled::All(n) => format!(": it comes out in {n} pieces"),
        Filled::Not(which) => {
            format!(": the mold as made cannot be poured or released as one piece; open the enclosed space to the outside or add a core; {which}")
        }
        Filled::Unknown(n) => {
            let count = n.map_or("separate".to_string(), |n| n.to_string());
            format!(": it comes out in {count} pieces; check that each piece has a pour hole and a vent, as a piece without them cannot be filled")
        }
        Filled::OnePiece => ": all but one of them are specks".into(),
    }
}

/// The note for a mold with an exposed face and no floor there, when `loose` lumps of it came off
/// as the layer was cut: only a hollow of the part can keep a lump from the mold round it, and with
/// a side open nothing holds it there. In a closed hollow (`closed`) nothing can.
fn loose_mold_note(closed: bool) -> String {
    let (how, held) = if closed { ("may stand", ". Outside a closed hollow, hold it") } else { ("stands", ": hold it") };
    format!("part of the mold {how} loose inside the part, with only silicone round it{held} in place for the pour")
}

/// The informational note for a mold half that is one body with more than one closed shell. A shell
/// more is a closed hollow the part cannot be pulled out of, unless the run joined separate `lumps`
/// into the mold: then it may as well be a loose one, and nothing measured tells which.
fn mold_shells_note(half: &str, lumps: bool) -> String {
    if lumps {
        return format!("the {half} half of the mold is in more than one piece, or may hold a closed hollow: look at it before printing, as a loose piece will not stay in place and a closed hollow stops the part being released");
    }
    format!("the {half} half of the mold has a closed hollow inside it (more than one closed shell): the part cannot be released from the mold as made; open the hollow to the outside or add a core")
}

/// How many closed shells a silicone layer normally has: one when a face is exposed (the layer is
/// open there), two when it encloses the part's cavity (outer skin and cavity surface).
fn normal_silicone_shells(exposed: bool) -> u64 {
    if exposed { 1 } else { 2 }
}

/// The volume, mm³, of each of the `names` as a combine's split note gives them ("`Silicone (1)`
/// (15,512 mm³)"). `None` when the note does not list every one of them.
fn noted_volumes(reply: &Value, names: &[&str]) -> Option<Vec<f64>> {
    let note = reply["note"].as_str()?;
    names
        .iter()
        .map(|name| {
            let (_, after) = note.split_once(&format!("`{name}` ("))?;
            let (number, _) = after.split_once(')')?;
            number.strip_suffix(" mm³")?.replace(',', "").parse().ok()
        })
        .collect()
}

/// One separate piece of the silicone: its volume, and where it is beside the part when known.
#[derive(Clone, Debug, PartialEq)]
struct SiliconePiece {
    mm3: f64,
    region: Option<usize>,
}

/// The silicone-creation cuts tracked before `merge_created` joins the pieces back into one body:
/// whether the host split the silicone, and into what.
#[derive(Default)]
struct SiliconeSplit {
    split: bool,
    /// The pieces the last cut that split it left; none when they are not known (a split signalled
    /// only by the host's `note`, or a piece that was not measured).
    pieces: Vec<SiliconePiece>,
}

impl SiliconeSplit {
    /// Runs one silicone-creation cut, records the pieces when it split the silicone, and then
    /// merges them back into `target` exactly as `combine_merge` does. The reply's note gives the
    /// pieces' volumes, which mostly tell which of the `regions` each is in; only when they don't
    /// does one `inspect.measure` call measure them.
    fn cut(&mut self, target: &str, args: Value, regions: &ring::Regions) -> Result<(), PluginError> {
        let reply = run("solid.combine", args)?;
        if split_reply(&reply) {
            self.split = true;
            self.pieces.clear();
            let created = created_bodies(&reply);
            if !created.is_empty() {
                let names: Vec<&str> = std::iter::once(target).chain(created.iter().map(String::as_str)).collect();
                let noted = noted_volumes(&reply, &names).and_then(|mm3| {
                    let of = regions.of_volumes(&mm3.iter().copied().filter(|&v| v >= layout::DEBRIS_MM3).collect::<Vec<_>>())?;
                    Some(placed_pieces(&mm3, Some(of)))
                });
                self.pieces = match noted {
                    Some(pieces) => pieces,
                    None => {
                        let m = run("inspect.measure", json!({"bodies": names, "summary": true}))?;
                        measured_pieces(&m, &names, regions).unwrap_or_default()
                    }
                };
            }
        }
        merge_created(target, &reply)
    }

    /// The note to add for what the cuts split off, if anything.
    fn note(&self) -> Option<String> {
        if !self.split {
            return None;
        }
        let volumes = || self.pieces.iter().map(|p| p.mm3);
        let known = !self.pieces.is_empty();
        let off = volumes().sum::<f64>() - volumes().fold(0.0, f64::max);
        Some(silicone_split_note(known.then_some(self.pieces.len()), known.then_some(off / 1000.0)))
    }

    /// The pieces that are more than a speck.
    fn sizeable(&self) -> impl Iterator<Item = &SiliconePiece> {
        self.pieces.iter().filter(|p| p.mm3 >= layout::DEBRIS_MM3)
    }

    /// The volume and region of each sizeable piece, when there are several and it is known where
    /// they all are.
    fn placed(&self) -> Option<Vec<(f64, usize)>> {
        if self.sizeable().count() < 2 { None } else { self.sizeable().map(|p| Some((p.mm3, p.region?))).collect() }
    }
}

/// The pieces of the given volumes, those that are more than a speck in the regions `of`, in order.
fn placed_pieces(mm3: &[f64], of: Option<Vec<usize>>) -> Vec<SiliconePiece> {
    let mut of = of.unwrap_or_default().into_iter();
    mm3.iter().map(|&mm3| SiliconePiece { mm3, region: if mm3 >= layout::DEBRIS_MM3 { of.next() } else { None } }).collect()
}

/// The pieces with the `names` from an `inspect.measure` reply, placed by their boxes; `None` when
/// one is missing.
fn measured_pieces(reply: &Value, names: &[&str], regions: &ring::Regions) -> Option<Vec<SiliconePiece>> {
    let (mut mm3, mut boxes) = (Vec::new(), Vec::new());
    for name in names {
        let b = reply["bodies"].as_array()?.iter().find(|b| b["name"] == *name)?;
        mm3.push(b["volume_mm3"].as_f64()?);
        if mm3.last() >= Some(&layout::DEBRIS_MM3) {
            boxes.push((host::triple(&b["bbox"]["min"])?, host::triple(&b["bbox"]["max"])?));
        }
    }
    Some(placed_pieces(&mm3, regions.of_pieces(&boxes)))
}

/// Which holes a separate piece of silicone has.
#[derive(Clone, Copy, Debug)]
struct PieceHoles {
    mm3: f64,
    pour: bool,
    vent: bool,
    /// Whether it is in a closed hollow of the part, which no hole reaches.
    closed: bool,
    /// Whether a picked vent fits over it beside the pour hole.
    vent_fits: bool,
}

/// The most vent points one run takes.
const MAX_VENTS: usize = 8;

/// How a mold is poured, for what to do about a piece of silicone without a pour hole or a vent.
struct PouredFrom {
    /// The exposed side as the dialog names it ("Bottom (-Z)").
    exposed: Option<&'static str>,
    /// Whether a floor closes that side.
    floor: bool,
    /// Whether the pour side is that side.
    capped: bool,
    /// Whether the pour side is open, for Top set to Open.
    open_top: bool,
    /// Whether the pour hole is at a picked point, and so stays where it is.
    picked: bool,
    /// Whether part of the mold is in a hollow of the part, so that only the floor holds it.
    held_by_floor: bool,
}

/// What the note about separate pieces of silicone adds when some have no pour hole or no vent:
/// which, and what fills them. `None` when every piece has both.
fn unfilled_pieces_note(pieces: &[PieceHoles], from: &PouredFrom) -> Option<String> {
    let lacking: Vec<&PieceHoles> = pieces.iter().filter(|p| !(p.pour && p.vent)).collect();
    let mut said: Vec<String> = Vec::new();
    for (closed, pour, vent, what) in [
        (false, false, true, "no pour hole"),
        (false, true, false, "no vent"),
        (false, false, false, "no pour hole and no vent"),
        (true, false, false, "no pour hole and no vent"),
    ] {
        let mut mm3: Vec<f64> = lacking.iter().filter(|p| (p.closed, p.pour, p.vent) == (closed, pour, vent)).map(|p| p.mm3).collect();
        mm3.sort_by(|a, b| b.total_cmp(a));
        let sizes: Vec<String> = mm3.iter().map(|v| if *v < 50.0 { "under 0.1 ml".to_string() } else { format!("{:.1} ml", v / 1000.0) }).collect();
        let sizes: Vec<&str> = sizes.iter().map(String::as_str).collect();
        let place = if closed { ", in a closed hollow of the part," } else { "" };
        match sizes.len() {
            0 => {}
            1 => said.push(format!("the {} piece{place} has {what}", sizes[0])),
            n if sizes.iter().all(|s| s == &sizes[0]) => said.push(format!("the {n} pieces of {} each{place} have {what}", sizes[0])),
            _ => said.push(format!("the {} pieces{place} have {what}", listed(&sizes))),
        }
    }
    if said.is_empty() {
        return None;
    }
    let mut text = said.join("; ");
    if let (Some(side), true) = (from.exposed, lacking.iter().any(|p| !p.closed)) {
        // One run cuts one pour hole, so a piece without one is only filled through the exposed side.
        let mut steps = Vec::new();
        if from.floor {
            steps.extend([format!("set Exposed face to {side}"), "turn Base / floor over the exposed face off".into()]);
        }
        if !from.capped {
            steps.push(format!("set Pour from to {side}"));
        }
        if from.open_top {
            steps.push("set Top to Closed".into());
        }
        let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
        let which = if pieces.iter().any(|p| p.closed) { "every piece outside a closed hollow" } else { "every piece" };
        text.push_str(&format!(": to fill {which}, {}", listed(&steps)));
        if from.floor && from.held_by_floor {
            let stands = if pieces.iter().any(|p| p.closed) { "may then stand" } else { "then stands" };
            text.push_str(&format!(" (part of the mold {stands} loose inside the part: hold it in place for the pour)"));
        }
        if from.capped && from.picked && pieces.len() <= MAX_VENTS && pieces.iter().all(|p| p.pour && p.vent_fits) {
            text.push_str(", or, as picked vents replace the automatic ones, pick a point over every piece for Vents at");
        }
    }
    Some(text)
}

/// A hole cut in the mold for pouring or for air, along the pour direction from `start` outward.
struct DrilledHole {
    at: (f64, f64),
    start: f64,
    radius: f64,
    pour: bool,
}

/// The dialog's name of a side of the part.
fn side_label((axis, sign): (usize, f64)) -> &'static str {
    match (axis, sign < 0.0) {
        (0, true) => "Left (-X)",
        (0, false) => "Right (+X)",
        (1, true) => "Front (-Y)",
        (1, false) => "Back (+Y)",
        (_, true) => "Bottom (-Z)",
        (_, false) => "Top (+Z)",
    }
}

/// Joins any extra bodies a combine made (it splits a result into bodies when the solids are
/// disconnected) back into `target` as one body, keeping separate lumps in it.
fn merge_created(target: &str, reply: &Value) -> Result<(), PluginError> {
    let created = created_bodies(reply);
    if created.is_empty() {
        return Ok(());
    }
    let tools: Vec<&str> = created.iter().map(String::as_str).collect();
    run("solid.combine", json!({"target": target, "tools": tools, "operation": "join", "touching": "one_body"}))?;
    Ok(())
}

/// Runs a boolean combine and keeps every lump SolidCraft made from it in the target body (a cut
/// can split a hollow mold or silicone into a second body); the run keeps one logical body per
/// target instead of leaving unmentioned `Name (1)` bodies around.
fn combine_merge(target: &str, args: Value) -> Result<Value, PluginError> {
    let reply = run("solid.combine", args)?;
    merge_created(target, &reply)?;
    Ok(reply)
}

/// The outline a flat supported face's insert is cut to (or, without one, its silicone changes over):
/// the real face outline for the tight footprint, or its exact bounding rectangle in the face plane
/// for the plate footprint.
fn support_insert_footprint(g: &SupportGeom, footprint: SupportFootprint) -> (Vec<Vec<(f64, f64)>>, [f64; 2], [f64; 2]) {
    if footprint == SupportFootprint::Plate && !g.outline.is_empty() {
        let mut u0 = f64::INFINITY;
        let mut u1 = f64::NEG_INFINITY;
        let mut v0 = f64::INFINITY;
        let mut v1 = f64::NEG_INFINITY;
        for &(u, v) in g.outline.iter().flatten() {
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(v);
            v1 = v1.max(v);
        }
        (vec![vec![(u0, v0), (u1, v0), (u1, v1), (u0, v1)]], [u0, v0], [u1, v1])
    } else {
        (g.outline.clone(), g.lo, g.hi)
    }
}

/// Host calls the backing insert's slab takes: the outline prism draws and extrudes every region
/// on its own and a line per loop (`4 * regions + loops`), and an empty footprint (no mesh
/// outline) is boxed directly by `oriented_slab_span` in one call, and one more to turn the box on
/// a tilted face.
fn support_insert_prism_calls(g: &SupportGeom, footprint: SupportFootprint) -> usize {
    let (loops, _, _) = support_insert_footprint(g, footprint);
    if loops.is_empty() {
        return 1 + usize::from(g.fp.is_some_and(|fp| !fp.axis_aligned()));
    }
    4 * keepout::grouped(&loops).len() + loops.len()
}

/// Where the stacked-outline layer over a flat supported face is made flat: the insert's footprint
/// (on the rectangular plate, with a thin halo round it, so the pocket's clearance offset never
/// meets a stair step just outside the plate corner), less the silicone layer's reach round any of
/// the part that rises above the face: the layer there belongs to that boss or wall, not the face.
/// Without an insert it is always the face itself: a rectangle would trim the layer over geometry
/// that rises beside the face (`support_rectangles` adds the rest, and never trims).
/// A face with nothing left outside the keep-out is legitimately left as grown (no flattening);
/// one whose masked outline cannot be drawn cleanly, or takes more than is left of the run's `work`,
/// is refused with a reason and a fix.
fn flatten_footprint(o: &Options, mesh: &Mesh, g: &SupportGeom, label: &str, work: &mut keepout::Work) -> Result<Vec<Vec<(f64, f64)>>, PluginError> {
    let Some(fp) = g.fp.as_ref() else { return Ok(Vec::new()) };
    if g.outline.is_empty() {
        return Ok(Vec::new());
    }
    let shape = if o.support_insert { o.support_footprint } else { SupportFootprint::Tight };
    let (mut footprint, lo, hi) = support_insert_footprint(g, shape);
    if shape == SupportFootprint::Plate {
        let m = o.door_gap + 0.2;
        footprint = vec![vec![(lo[0] - m, lo[1] - m), (hi[0] + m, lo[1] - m), (hi[0] + m, hi[1] + m), (lo[0] - m, hi[1] + m)]];
    }
    let raised = keepout::above(mesh, fp.c, fp.n, fp.e1, fp.e2, raised_tolerance(mesh));
    flatten_outline(label, keepout::mask(&footprint, &raised, o.silicone, work))
}

/// Turns a keep-out result into the outline to flatten: the masked loops, none when everything of
/// the footprint is protected (the layer stays as grown), or an actionable refusal when no clean
/// sketch outline could be made round the raised geometry.
fn flatten_outline(label: &str, masked: keepout::Mask) -> Result<Vec<Vec<(f64, f64)>>, PluginError> {
    match masked {
        keepout::Mask::Keep(loops) => Ok(loops),
        keepout::Mask::Protected => Ok(Vec::new()),
        keepout::Mask::Unbuildable => Err(invalid(
            "support_faces",
            format!(
                "the silicone layer over {label} cannot be flattened cleanly round the part geometry rising from it: its protected edge leaves a loop too narrow or touching itself. Use the exact offset layer, or pick a face whose raised features are spaced farther apart"
            ),
        )),
        keepout::Mask::TooDetailed => Err(invalid(
            "support_faces",
            format!(
                "the silicone layer over {label} cannot be flattened in one run: the part geometry rising from the face is too detailed. Set Silicone layer built by to Exact offset, leave the face out of Faces needing solid support, or take fine detail off the part there"
            ),
        )),
    }
}

/// Host calls flattening one flat supported face takes: a trim prism and a fill prism. Each prism
/// draws and extrudes every region on its own (a sketch create, finish, extrusion and history
/// clean-up per region, and a line per loop), runs its combine, and may need one join if that
/// combine splits `grown` into extra bodies (`merge_created`).
fn flatten_face_calls(g: &SupportGeom) -> Calls {
    if g.flatten.is_empty() {
        return sure(0);
    }
    let loops = g.flatten.len();
    let regions = keepout::grouped(&g.flatten).len().max(1);
    sure(2 * (4 * regions + loops + 1)) + maybe(2)
}

/// The host calls flattening every supported flat face of a run takes: the faces', and once for them
/// all the mold's re-cut by the part, which can need a join (`merge_created`).
fn flatten_run_calls(support_geom: &[SupportGeom]) -> Calls {
    let faces = support_geom.iter().map(flatten_face_calls).fold(sure(0), |a, b| a + b);
    if faces.most > 0 { faces + sure(1) + maybe(1) } else { faces }
}

/// Whether an outline run flattens the layer over its picked flat supported faces: only when a
/// support offset changes the layer thickness or a backing insert is made, and only on the outline
/// method. A no-op `support_faces` pick (zero offset, no insert) leaves the grown layer alone and
/// never works out a flatten footprint (which can refuse an unbuildable mask).
fn outline_flattens_support(o: &Options, support_idx: &[usize], by_offset: bool) -> bool {
    !by_offset && !support_idx.is_empty() && (o.support_offset.abs() > 0.05 || o.support_insert)
}

/// Flattens the stacked-outline layer over each flat supported face to the nominal support plane
/// `support_layer`: trims the staircase peaks beyond it and fills the valleys up to it, within the
/// face's `flatten_footprint`. The silicone then has the exact requested thickness over the face and
/// its front is one plane, so the backing insert is a clean prism touching the silicone over its
/// whole face instead of a stair-notched plate that the silicone appears to penetrate.
fn flatten_support_faces(o: &Options, f: Frame, support_geom: &[SupportGeom], wmin: [f64; 3], wmax: [f64; 3], grown: &str) -> Result<bool, PluginError> {
    let t = support_layer(o);
    let mut any = false;
    for (k, g) in support_geom.iter().enumerate() {
        let Some(fp) = g.fp.as_ref() else { continue };
        if g.flatten.is_empty() {
            continue;
        }
        let reach = slab_height(fp, t, wmin, wmax);
        let trim = outline_prism(f, fp, &g.flatten, t, reach, &format!("Support trim {}", k + 1))?;
        combine_merge(grown, json!({"target": grown, "tools": trim, "operation": "cut"}))?;
        let fill = outline_prism(f, fp, &g.flatten, 0.0, t, &format!("Support fill {}", k + 1))?;
        combine_merge(grown, json!({"target": grown, "tools": fill, "operation": "join"}))?;
        any = true;
    }
    Ok(any)
}

/// Refuses an exact offset that came out wrong without an error (a block with a gutter and a slot
/// leaves 0.01 ml of silicone), from the silicone it leaves and the layer where it is `thinnest`.
fn check_offset_layer(o: &Options, named: &str, silicone_mm3: f64, part_mm3: f64, thinnest: f64) -> Result<(), PluginError> {
    // A tenth of the least there can be allows for an exposed face.
    let least = 0.1 * offset_guard::least_layer(part_mm3, thinnest);
    if silicone_mm3 >= least {
        return Ok(());
    }
    Err(PluginError::Unsupported(format!(
        "SolidCraft's offset of `{named}` came out wrong: it leaves {} ml of silicone, where a {} mm layer takes several times {} ml. Set Silicone layer built by to Stacked outlines, or try another silicone thickness",
        plan::round(silicone_mm3.max(0.0) / 1000.0),
        plan::round(o.silicone),
        plan::round(least / 1000.0)
    )))
}

/// Whether the run adds silicone over the bounding rectangles of its flat supported faces: the
/// rectangular footprint with no backing insert, and more silicone over the faces.
fn adds_rectangles(o: &Options) -> bool {
    !o.support_insert && o.support_footprint == SupportFootprint::Plate && o.support_offset > CHANGES_LAYER
}

/// Host calls the rectangles take, on every layer method: a prism (sketch, line, finish, extrude,
/// history) and a combine (with a join if it splits) for each flat face, and the looks at a mold in
/// one piece and at the doors. The other looks for loose mold measure pieces that are measured anyway.
fn rectangle_calls(o: &Options, cuts: &RunCuts) -> Calls {
    if !adds_rectangles(o) {
        return sure(0);
    }
    let flat = cuts.support_geom.iter().filter(|g| g.is_flat()).count();
    (sure(6) + maybe(1)) * flat + maybe(1 + usize::from(cuts.doors.is_some_and(|n| n > 0)))
}

/// The bounding rectangle of a flat supported face, as a loop in the face's plane.
fn support_rectangle(g: &SupportGeom) -> Vec<(f64, f64)> {
    let (_, lo, hi) = support_insert_footprint(g, SupportFootprint::Plate);
    vec![(lo[0], lo[1]), (hi[0], lo[1]), (hi[0], hi[1]), (lo[0], hi[1])]
}

/// The least distance from a flat supported face's rectangle, `t` thick, to the outside of the mold
/// block, and the side (axis, sign) it is on. `open` is a side with no wall to keep: the exposed
/// face, where the block ends the silicone anyway.
fn rectangle_wall(g: &SupportGeom, fp: &FacePlane, t: f64, wmin: [f64; 3], wmax: [f64; 3], open: Option<(usize, f64)>) -> (f64, (usize, f64)) {
    let mut least = (f64::INFINITY, (0, 1.0));
    for (u, v) in support_rectangle(g) {
        for w in [0.0, t] {
            let p = fp.along(fp.at(u, v), w);
            for i in 0..3 {
                for (sign, gap) in [(-1.0, p[i] - wmin[i]), (1.0, wmax[i] - p[i])] {
                    if open != Some((i, sign)) && gap < least.0 {
                        least = (gap, (i, sign));
                    }
                }
            }
        }
    }
    least
}

/// What is under a flat supported face's rectangle.
#[derive(Debug, Default, PartialEq)]
struct UnderRectangle {
    /// Rigid mold reaches under the rectangle: the part drops away there by more than the layer.
    overhangs: bool,
    /// Some of that mold is thinner than the least wall: how thick it is downwards, or infinite where
    /// it is an upright blade.
    thin: Option<f64>,
    /// Another flat supported face lies under the rectangle, near enough for it to thicken the layer
    /// there.
    covers: Option<usize>,
}

/// Whether a flat supported face is its own bounding rectangle, so that nothing is added beside it.
fn fills_rectangle(g: &SupportGeom) -> bool {
    let (_, lo, hi) = support_insert_footprint(g, SupportFootprint::Plate);
    let face = g.outline.iter().map(|l| poly_area(l).abs()).enumerate().fold(0.0, |a, (i, x)| if i == 0 { x } else { a - x });
    (hi[0] - lo[0]) * (hi[1] - lo[1]) - face < 1.0
}

/// A grid over a rectangle and a margin round it.
struct RectangleGrid {
    lo: [f64; 2],
    cell: [f64; 2],
    /// Cells along each side of the rectangle, and in the margin at each end.
    n: [usize; 2],
    pad: [usize; 2],
}

impl RectangleGrid {
    /// Cells of about `step` over the rectangle, and at least `margin` round it.
    fn new(lo: [f64; 2], hi: [f64; 2], step: f64, margin: f64) -> Self {
        let size = [hi[0] - lo[0], hi[1] - lo[1]];
        let n = size.map(|s| (s / step).ceil().max(1.0) as usize);
        let cell = [size[0] / n[0] as f64, size[1] / n[1] as f64];
        RectangleGrid { lo, cell, n, pad: cell.map(|c| (margin / c).ceil() as usize + 1) }
    }
    fn across(&self, a: usize) -> usize {
        self.n[a] + 2 * self.pad[a]
    }
    fn len(&self) -> usize {
        self.across(0) * self.across(1)
    }
    fn split(&self, k: usize) -> [usize; 2] {
        [k / self.across(1), k % self.across(1)]
    }
    /// The middle of a cell, in the face's plane.
    fn place(&self, k: usize) -> (f64, f64) {
        let ij = self.split(k);
        let [u, v] = [0, 1].map(|a| self.lo[a] + (ij[a] as f64 + 0.5 - self.pad[a] as f64) * self.cell[a]);
        (u, v)
    }
    /// Whether a cell is in the rectangle itself, not its margin.
    fn within(&self, k: usize) -> bool {
        let ij = self.split(k);
        (0..2).all(|a| ij[a] >= self.pad[a] && ij[a] < self.pad[a] + self.n[a])
    }
    /// The up to four cells beside one.
    fn beside(&self, k: usize) -> impl Iterator<Item = usize> {
        let ([i, j], [ni, nj]) = (self.split(k), [self.across(0), self.across(1)]);
        [(i > 0).then(|| k - nj), (i + 1 < ni).then(|| k + nj), (j > 0).then(|| k - 1), (j + 1 < nj).then(|| k + 1)].into_iter().flatten()
    }
    /// Calls `visit` with every cell whose middle is within `radius` of cell `k`'s, and the square of
    /// that distance.
    fn disc(&self, k: usize, radius: f64, mut visit: impl FnMut(usize, f64)) {
        let (ij, wide) = (self.split(k), self.across(1));
        let d = self.cell.map(|c| (radius / c) as usize);
        for i in ij[0].saturating_sub(d[0])..(ij[0] + d[0] + 1).min(self.across(0)) {
            let x = i.abs_diff(ij[0]) as f64 * self.cell[0];
            for j in ij[1].saturating_sub(d[1])..(ij[1] + d[1] + 1).min(wide) {
                let y = j.abs_diff(ij[1]) as f64 * self.cell[1];
                let q = x * x + y * y;
                if q <= radius * radius {
                    visit(i * wide + j, q);
                }
            }
        }
    }
    /// The cells within `radius` of a marked one. Only cells at the edge of a marked patch are looked
    /// round: from any other, the way out passes nearer to one of those.
    fn near(&self, marked: &[bool], radius: f64) -> Vec<bool> {
        let mut out = marked.to_vec();
        for k in (0..marked.len()).filter(|&k| marked[k] && self.beside(k).any(|b| !marked[b])) {
            self.disc(k, radius, |b, _| out[b] = true);
        }
        out
    }
}

/// Looks at what is under the rectangle of flat supported face `k`, before any edit: a map, over the
/// rectangle and the layer's width round it, of how high the silicone on the part reaches. The map is
/// coarse, to stay well inside the plugin's fuel whatever the part, and takes the layer for an exact
/// offset, so what it says of the mold is for a note, not a refusal.
fn under_rectangle(geoms: &[SupportGeom], k: usize, mesh: &Mesh, silicone: f64, support: f64) -> UnderRectangle {
    let mut found = UnderRectangle::default();
    let g = &geoms[k];
    let Some(fp) = g.fp.as_ref() else { return found };
    let (_, lo, hi) = support_insert_footprint(g, SupportFootprint::Plate);
    let size = [hi[0] - lo[0], hi[1] - lo[1]];
    let reach = silicone.max(support);
    // At most some 125 by 125 cells, each looking at most 13 cells round it.
    let step = (silicone / 10.0).max(reach / 12.0).max(size[0].max(size[1]) / 96.0);
    // A sliver has no room for any mold.
    if fills_rectangle(g) || size[0].min(size[1]) < step {
        return found;
    }
    let points = mesh
        .points
        .iter()
        .map(|p| {
            let d = [0, 1, 2].map(|i| p[i] - mesh.shift[i] - fp.c[i]);
            [dot(d, fp.e1), dot(d, fp.e2), dot(d, fp.n)]
        })
        .collect();
    let flat = Mesh { points, triangles: mesh.triangles.clone(), shift: [0.0; 3] };
    let columns = Columns::new(&flat);
    let grid = RectangleGrid::new(lo, hi, step, reach);
    // The part's top in each cell, no higher than the face, and the thickness of the layer over it.
    // Material that starts above the face hangs over the rectangle, not under it.
    let tops: Vec<Option<(f64, f64)>> = (0..grid.len())
        .map(|c| {
            let (u, v) = grid.place(c);
            let runs = columns.runs(u, v);
            let top = runs.iter().rfind(|r| r.0 < 0.01)?.1.min(0.0);
            if top > -CHANGES_LAYER {
                return Some((top, silicone));
            }
            let p = fp.along(fp.at(u, v), top);
            let other = geoms.iter().enumerate().position(|(m, h)| {
                m != k
                    && h.fp.as_ref().is_some_and(|hp| {
                        let d = [0, 1, 2].map(|a| p[a] - hp.c[a]);
                        dot(d, hp.n).abs() < 0.05 && dot(hp.n, fp.n) > 0.1 && inside_outline(&h.outline, dot(d, hp.e1), dot(d, hp.e2))
                    })
            });
            // Its own layer reaching the rectangle's underside counts: the two then make one.
            if grid.within(c) && top > -support - 0.01 {
                found.covers = found.covers.or(other);
            }
            Some((top, if other.is_some() { support } else { silicone }))
        })
        .collect();
    // How far the mold goes down from the face's plane before it meets the layer, in each cell. On a
    // level patch only the cells at its edge reach past it.
    let mut depth = vec![f64::INFINITY; grid.len()];
    for c in 0..grid.len() {
        let Some((top, layer)) = tops[c] else { continue };
        if grid.beside(c).all(|b| tops[b].is_some_and(|(z, l)| (z - top).abs() < 1e-6 && l == layer)) {
            depth[c] = depth[c].min(-top - layer);
        } else {
            grid.disc(c, layer, |b, q| depth[b] = depth[b].min(-top - (layer * layer - q).sqrt()));
        }
    }
    let mold: Vec<bool> = depth.iter().map(|&d| d > 0.01).collect();
    let under: Vec<usize> = (0..grid.len()).filter(|&c| mold[c] && grid.within(c)).collect();
    // The tip of a corner just past the layer holds nothing.
    found.overhangs = under.len() as f64 * grid.cell[0] * grid.cell[1] > 1.0;
    // Mold thick enough every way: as deep, and as wide, as the least wall. Edges and corners taper
    // off beside it; mold further from any is a fin or a blade.
    let shallow: Vec<bool> = (0..grid.len()).map(|c| !mold[c] || (grid.within(c) && depth[c] < LEAST_WALL - 0.01)).collect();
    let middle: Vec<bool> = grid.near(&shallow, LEAST_WALL / 2.0).iter().map(|x| !x).collect();
    let sound = grid.near(&grid.near(&middle, LEAST_WALL / 2.0), LEAST_WALL + step);
    found.thin = under.iter().filter(|&&c| !sound[c]).map(|&c| if shallow[c] { depth[c] } else { f64::INFINITY }).reduce(f64::min);
    found
}

/// Looks for mold that a rectangle cut loose, in the pieces of the finished mold: whether it is depends
/// on the partings, the exposed side and the other rectangles together.
struct LooseCheck<'a> {
    support_geom: &'a [SupportGeom],
    support: f64,
    /// The mold block, its exposed side, and whether a floor closes that.
    wmin: [f64; 3],
    wmax: [f64; 3],
    exposed: Option<(usize, f64)>,
    floor: bool,
    /// Whether the mold was in one piece before the rectangles. Otherwise its shells tell nothing.
    whole: bool,
}

impl LooseCheck<'_> {
    /// Whether a piece reaches the outside of the block, where the rest of the mold is or a hand can
    /// hold it. The exposed side is open: only a floor there holds anything.
    fn reaches_outside(&self, lo: &[f64; 3], hi: &[f64; 3]) -> bool {
        (0..3).any(|i| {
            [(-1.0, self.wmin[i] - lo[i]), (1.0, hi[i] - self.wmax[i])].into_iter().any(|(sign, past)| if self.exposed == Some((i, sign)) { self.floor && past > 0.05 } else { past > -0.05 })
        })
    }
    /// Whether a piece lies at a rectangle, looked at both square to the world and in the face's plane.
    fn at_rectangle(&self, lo: &[f64; 3], hi: &[f64; 3]) -> bool {
        self.support_geom.iter().filter(|g| !fills_rectangle(g)).any(|g| {
            let Some(fp) = g.fp.as_ref() else { return false };
            let (_, a, b) = support_insert_footprint(g, SupportFootprint::Plate);
            let (rlo, rhi) = slab_bounds_span(fp, a[0], b[0], a[1], b[1], 0.0, self.support);
            let (mut plo, mut phi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for k in 0..8 {
                let d = [0, 1, 2].map(|i| if k >> i & 1 == 0 { lo[i] } else { hi[i] } - fp.c[i]);
                for (i, e) in [fp.e1, fp.e2, fp.n].iter().enumerate() {
                    plo[i] = plo[i].min(dot(d, *e));
                    phi[i] = phi[i].max(dot(d, *e));
                }
            }
            let (flo, fhi) = ([a[0], a[1], 0.0], [b[0], b[1], self.support]);
            (0..3).all(|i| lo[i] < rhi[i] + 0.1 && hi[i] > rlo[i] - 0.1 && plo[i] < fhi[i] + 0.1 && phi[i] > flo[i] - 0.1)
        })
    }
    /// Refuses the run when one of the `pieces` is loose: a body at a rectangle that does not reach the
    /// outside, or a lump inside a body, which gives it a second shell.
    fn refuse(&self, pieces: &[BoxAndShells]) -> Result<(), PluginError> {
        let loose = pieces.iter().any(|BoxAndShells { lo, hi, shells, .. }| {
            let speck = (0..3).map(|i| hi[i] - lo[i]).product::<f64>() < layout::DEBRIS_MM3;
            !speck && (self.whole && shells.is_some_and(|n| n > 1) || !self.reaches_outside(lo, hi) && self.at_rectangle(lo, hi))
        });
        if loose {
            return Err(invalid(
                "support_footprint",
                "with a rectangle round a supported face, a piece of the mold comes loose, where nothing holds it for the pour: set Reinforcement footprint to Tight, or try another parting or Exposed face",
            ));
        }
        Ok(())
    }
}

/// The extra silicone of the rectangular footprint without a backing insert: a prism over each flat
/// supported face's bounding rectangle, from the face out to the support layer, which `combine`
/// joins to the grown layer or cuts from the mold. It only ever adds silicone,
/// so the layer over anything that rises inside the rectangle never gets thinner.
fn support_rectangles(o: &Options, f: Frame, support_geom: &[SupportGeom], mut combine: impl FnMut(&[String]) -> Result<(), PluginError>) -> Result<(), PluginError> {
    for (k, g) in support_geom.iter().enumerate() {
        let Some(fp) = g.fp.as_ref() else { continue };
        combine(&outline_prism(f, fp, &[support_rectangle(g)], 0.0, support_layer(o), &format!("Support rectangle {}", k + 1))?)?;
    }
    Ok(())
}

/// The world box of the backing insert over a supported face, for keeping automatic ports clear.
fn support_slab_box(o: &Options, fp: &FacePlane, lo: [f64; 2], hi: [f64; 2], wmin: [f64; 3], wmax: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let t = support_layer(o);
    let h = if o.support_style == SupportStyle::Plate { o.support_depth } else { slab_height(fp, t, wmin, wmax) };
    slab_bounds_span(fp, lo[0], hi[0], lo[1], hi[1], t, h)
}

/// The world box of a placed (hand-directed) insert over a face, along world axis `axis` on
/// `sign`'s side.
#[allow(clippy::too_many_arguments)]
fn placed_insert_box(mesh: &Mesh, face: &Value, centre: [f64; 3], axis: usize, sign: f64, thickness: f64, extent_uv: f64, door_gap: f64, wmin: [f64; 3], wmax: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let c = host::triple(&face["centroid"]).unwrap_or(centre);
    let (b, d2) = across(axis);
    let (flo, fhi) = footprint(mesh, face, centre, axis);
    let margin = extent_uv + door_gap;
    let (mut lo, mut hi) = ([0.0; 3], [0.0; 3]);
    lo[b] = flo[0] - margin;
    hi[b] = fhi[0] + margin;
    lo[d2] = flo[1] - margin;
    hi[d2] = fhi[1] + margin;
    if sign > 0.0 {
        lo[axis] = c[axis] + thickness;
        hi[axis] = wmax[axis] + 1.0;
    } else {
        lo[axis] = wmin[axis] - 1.0;
        hi[axis] = c[axis] - thickness;
    }
    (lo, hi)
}

/// A world box as a range of (u, v) in the pour direction.
fn uv_rect(dir: Direction, lo: [f64; 3], hi: [f64; 3]) -> ([f64; 2], [f64; 2]) {
    let mut a = [f64::INFINITY; 2];
    let mut b = [f64::NEG_INFINITY; 2];
    for k in 0..8 {
        let p = [0, 1, 2].map(|i| if k >> i & 1 == 0 { lo[i] } else { hi[i] });
        let l = dir.local(p);
        a = [a[0].min(l[0]), a[1].min(l[1])];
        b = [b[0].max(l[0]), b[1].max(l[1])];
    }
    (a, b)
}

/// Whether `(u, v)` is at least `clear` away from every insert rectangle.
fn clear_of(rects: &[([f64; 2], [f64; 2])], at: (f64, f64), clear: f64) -> bool {
    rects.iter().all(|&(a, b)| {
        let dx = (a[0] - at.0).max(0.0).max(at.0 - b[0]);
        let dy = (a[1] - at.1).max(0.0).max(at.1 - b[1]);
        dx.hypot(dy) > clear
    })
}

/// The first two of the holes `(centre, radius)` that run into each other, with how far apart their
/// centres must be: the sum of their radii. Holes that only touch do not.
fn holes_that_meet(holes: &[((f64, f64), f64)]) -> Option<(usize, usize, f64)> {
    (0..holes.len()).flat_map(|i| (i + 1..holes.len()).map(move |j| (i, j))).find_map(|(i, j)| {
        let ((a, ra), (b, rb)) = (holes[i], holes[j]);
        ((a.0 - b.0).hypot(a.1 - b.1) < ra + rb - 1e-6).then_some((i, j, ra + rb))
    })
}

/// Whether a hole along the pour passes beside the `block`, given in the pour's coordinates, and
/// cuts none of it. One that only grazes it does too.
fn hole_misses(block: &Bounds, (u, v): (f64, f64), radius: f64) -> bool {
    let past = |x: f64, i: usize| (block.min[i] - x).max(x - block.max[i]).max(0.0);
    past(u, 0).hypot(past(v, 1)) > radius - EXPOSED_HAIR
}

/// Refuses a picked pour or vent point whose hole through the mold would miss it: nothing would be
/// cut, and the reply would still name the hole.
fn check_picked_through(o: &Options, block: &Bounds, pours: &[[f64; 3]], vents: &[[f64; 3]]) -> Result<(), PluginError> {
    let holes = [("pour_at", "pour", "Pour spout at", o.pour, pours), ("vents_at", "vent", "Vents at", o.vent_diameter, vents)];
    for (field, kind, title, diameter, points) in holes {
        let columns = ports::picked_columns(points, o.pour_from);
        if let Some(k) = columns.iter().position(|&at| hole_misses(block, at, diameter / 2.0)) {
            return Err(invalid(
                field,
                format!(
                    "the {kind} point {} is beside the mold: seen from the {} side its {} mm hole would miss it. Pick a point over the mold for {title}, or leave {title} empty for an automatic one",
                    point_words(points[k]),
                    o.pour_from.label(),
                    plan::round(diameter)
                ),
            ));
        }
    }
    Ok(())
}

/// A point as a message gives it: "(15, 10, 13)".
fn point_words(p: [f64; 3]) -> String {
    format!("({})", p.map(|x| plan::round(x).to_string()).join(", "))
}

/// How far an automatic pour hole of the diameter `pour` keeps from a picked vent: its funnel opens
/// to twice the hole's width (`ports::cut_port`) and must not take the vent.
fn pour_to_vent(pour: f64, vent: f64) -> f64 {
    pour + vent / 2.0
}

/// Whether a hole at `at` is at least `least` from every one of `points`.
fn away_from(points: &[(f64, f64)], at: (f64, f64), least: f64) -> bool {
    points.iter().all(|p| (p.0 - at.0).hypot(p.1 - at.1) >= least - 1e-6)
}

/// Of the key boxes `(footprint, top)` along the pour, the footprints of those a hole that starts at
/// `start` and runs outward reaches: a key wholly below its start is out of its way.
fn keys_reached(keys: &[(([f64; 2], [f64; 2]), f64)], start: f64) -> Vec<([f64; 2], [f64; 2])> {
    keys.iter().filter(|(_, top)| *top > start).map(|&(rect, _)| rect).collect()
}

/// Words in a row: "a", "a and b", "a, b and c".
fn listed(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_string(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// What keeps a capped side's holes off the silicone beside the part, in the order `ring::in_the_way`
/// is asked about them.
const PORT_OBSTACLES: [&str; 3] = ["the walls", "the keys", "the inserts"];

/// " clear of the walls and the keys", or nothing when none is in the way.
fn clear_of_words(blocks: [bool; 3]) -> String {
    let names: Vec<&str> = PORT_OBSTACLES.into_iter().zip(blocks).filter_map(|(name, on)| on.then_some(name)).collect();
    if names.is_empty() { String::new() } else { format!(" clear of {}", listed(&names)) }
}

/// The note of a capped side that got `made` of the `asked` vents: whether the other holes are too
/// near (`near`) and what else is in the way of the places left on the silicone they go to (`beside`).
fn capped_vents_note(made: usize, asked: usize, near: bool, blocks: [bool; 3], beside: &str) -> String {
    let clear = clear_of_words(blocks);
    let what = match (near, clear.is_empty()) {
        (true, true) => "places far enough apart".to_string(),
        (true, false) => format!("places far enough apart and{clear}"),
        (false, true) => "open places".to_string(),
        (false, false) => format!("places{clear}"),
    };
    format!("{made} of {asked} vents: no more {what} were found on {beside}")
}

fn support_layer(o: &Options) -> f64 {
    o.silicone + o.support_offset
}

/// The two world axes across `axis`.
fn across(axis: usize) -> (usize, usize) {
    ((axis + 1) % 3, (axis + 2) % 3)
}

/// The world axis a direction mostly points along, and its sign.
fn axis_of(n: [f64; 3]) -> (usize, f64) {
    let a = (0..3).max_by(|&x, &y| n[x].abs().total_cmp(&n[y].abs())).unwrap_or(2);
    (a, if n[a] < 0.0 { -1.0 } else { 1.0 })
}

/// The way a face of the part points: its plane's outward normal, else from the part's middle to
/// the face's.
fn outward(face: &Value, centre: [f64; 3]) -> [f64; 3] {
    if let Some(n) = host::triple(&face["plane_normal"]) {
        return n;
    }
    let c = host::triple(&face["centroid"]).unwrap_or(centre);
    [0, 1, 2].map(|i| c[i] - centre[i])
}

/// The face's reach across `axis`: the mesh's points on its plane near its middle for a flat face,
/// else a square about its middle as big as its area. (low, high) in the two axes across.
fn footprint(mesh: &Mesh, face: &Value, centre: [f64; 3], axis: usize) -> ([f64; 2], [f64; 2]) {
    let c = host::triple(&face["centroid"]).unwrap_or(centre);
    let area = face["area"].as_f64().unwrap_or(1.0).max(1.0);
    let (b, d) = across(axis);
    let flat = host::triple(&face["plane_normal"]);
    let reach = 1.5 * area.sqrt() + 1.0;
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut found = 0;
    if let Some(n) = flat {
        for p in &mesh.points {
            let off: f64 = (0..3).map(|i| (p[i] - c[i]) * n[i]).sum();
            if off.abs() < 0.08 && (p[b] - c[b]).hypot(p[d] - c[d]) <= reach {
                lo = [lo[0].min(p[b]), lo[1].min(p[d])];
                hi = [hi[0].max(p[b]), hi[1].max(p[d])];
                found += 1;
            }
        }
    }
    if found < 3 {
        let half = 0.6 * area.sqrt();
        return ([c[b] - half, c[d] - half], [c[b] + half, c[d] + half]);
    }
    (lo, hi)
}

/// A piece of the mother mold taken out as its own body with `tool` (a box or an oriented slab):
/// what lies in the tool, with the mold cut by the tool grown by `gap`, so the piece slides in
/// its pocket. The piece's (working) name; the tool is used up by the cut.
fn cut_piece_with(mold: &str, lumps: &mut bool, tool: &str, gap: f64, name: &str) -> Result<String, PluginError> {
    let piece = host::copy(mold, name)?;
    // A tool that cuts the piece into separate lumps (a pour hole through a narrow support block,
    // say) comes back with those lumps as extra bodies: join them back so the insert stays one
    // body the run names, colours and reports, as a support insert must be.
    combine_merge(&piece, json!({"target": piece, "tools": [tool], "operation": "intersect", "keep_tools": true}))?;
    mold_combine(mold, lumps, json!({"target": mold, "tools": [tool], "operation": "cut", "offset": gap}))?;
    Ok(piece)
}

/// A piece of the mother mold taken out as its own body: what lies in the box, with the mold cut
/// by the box grown by `gap`, so the piece slides in its pocket. The piece's (working) name.
fn cut_piece(mold: &str, lumps: &mut bool, lo: [f64; 3], hi: [f64; 3], gap: f64, name: &str) -> Result<String, PluginError> {
    let boxed = host::block(lo, hi, "Piece box")?;
    cut_piece_with(mold, lumps, &boxed, gap, name)
}

/// A world box as a box in the frame's coordinates.
fn local_box(f: Frame, lo: [f64; 3], hi: [f64; 3]) -> Bounds {
    let (a, b) = (f.local(lo), f.local(hi));
    Bounds { min: [0, 1, 2].map(|i| a[i].min(b[i])), max: [0, 1, 2].map(|i| a[i].max(b[i])) }
}

/// Where retention pegs go on a face's footprint: a grid `3 d` apart, at least `d` in from its
/// edges, centred, at most `most` of them (every other point of the grid when there are more).
fn peg_points(lo: [f64; 2], hi: [f64; 2], d: f64, most: usize) -> Vec<(f64, f64)> {
    let (w, h) = (hi[0] - lo[0] - 2.0 * d, hi[1] - lo[1] - 2.0 * d);
    if w < 0.0 || h < 0.0 || most == 0 {
        return Vec::new();
    }
    let pitch = 3.0 * d;
    let (nx, ny) = ((w / pitch).floor() as usize + 1, (h / pitch).floor() as usize + 1);
    // Thin the grid evenly until it fits.
    let (mut stride_x, mut stride_y) = (1, 1);
    while nx.div_ceil(stride_x) * ny.div_ceil(stride_y) > most {
        if nx.div_ceil(stride_x) >= ny.div_ceil(stride_y) {
            stride_x += 1;
        } else {
            stride_y += 1;
        }
    }
    let mid = ((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
    let mut out = Vec::new();
    for i in (0..nx).step_by(stride_x) {
        for j in (0..ny).step_by(stride_y) {
            let x = mid.0 + (i as f64 - (nx as f64 - 1.0) / 2.0) * pitch;
            let y = mid.1 + (j as f64 - (ny as f64 - 1.0) / 2.0) * pitch;
            out.push((x, y));
        }
    }
    out
}

/// The most points of a grid that are looked at one by one: a huge face has millions.
const GRID_POINTS: usize = 2000;

/// How far a point on a face is from the nearest edge of its outline.
fn edge_distance(outline: &[Vec<(f64, f64)>], u: f64, v: f64) -> f64 {
    let mut nearest = f64::INFINITY;
    for ring in outline {
        for (k, &(ax, ay)) in ring.iter().enumerate() {
            let (bx, by) = ring[(k + 1) % ring.len()];
            nearest = nearest.min(point_segment_distance([u, v, 0.0], [ax, ay, 0.0], [bx, by, 0.0]));
        }
    }
    nearest
}

/// A flat face as sparse and dense pegs see it: its footprint, its outline when the mesh gave one,
/// and the peg diameter `d`, which is also how far a peg's centre stays from every edge. (A flared
/// head reaches 0.9 `d` out, so nothing of a peg passes the edge.)
struct PegFace<'a> {
    lo: [f64; 2],
    hi: [f64; 2],
    outline: &'a [Vec<(f64, f64)>],
    d: f64,
}

impl<'a> PegFace<'a> {
    /// The footprint is the outline's own bounds: the one read near the face's middle misses the
    /// ends of a long face.
    fn new(lo: [f64; 2], hi: [f64; 2], outline: &'a [Vec<(f64, f64)>], d: f64) -> Self {
        let Some(outer) = outline.first() else { return PegFace { lo, hi, outline, d } };
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for &(u, v) in outer {
            (lo, hi) = ([lo[0].min(u), lo[1].min(v)], [hi[0].max(u), hi[1].max(v)]);
        }
        PegFace { lo, hi, outline, d }
    }

    /// The length pegs' centres have along `e1` or `e2` (below zero: none fits).
    fn side(&self, i: usize) -> f64 {
        self.hi[i] - self.lo[i] - 2.0 * self.d
    }

    fn holds(&self, u: f64, v: f64) -> bool {
        // The outline comes from the mesh, so allow it a hair.
        self.outline.is_empty() || (inside_outline(self.outline, u, v) && edge_distance(self.outline, u, v) >= self.d - 1e-3)
    }

    /// How many pegs `pitch` apart go along each side, both ends included.
    fn counts(&self, pitch: f64) -> [usize; 2] {
        [0, 1].map(|i| if self.side(i) < 0.0 { 0 } else { (self.side(i) / pitch + 1e-9).floor() as usize + 1 })
    }

    /// The points on the face of a centred grid with `n` pegs along each side, looking at every
    /// `every`th along each.
    fn grid(&self, pitch: f64, n: [usize; 2], every: [usize; 2]) -> Vec<(f64, f64)> {
        let at = |i: usize, k: usize| (self.lo[i] + self.hi[i]) / 2.0 + (k as f64 - (n[i] as f64 - 1.0) / 2.0) * pitch;
        let mut points = Vec::new();
        for i in (0..n[0]).step_by(every[0]) {
            for j in (0..n[1]).step_by(every[1]) {
                let (u, v) = (at(0, i), at(1, j));
                if self.holds(u, v) {
                    points.push((u, v));
                }
            }
        }
        points
    }

    /// About how many pegs `pitch` apart the face has room for: counted, or on a huge face judged
    /// from an even sample of the grid.
    fn room(&self, pitch: f64) -> usize {
        let n = self.counts(pitch);
        if n[0].saturating_mul(n[1]) <= GRID_POINTS {
            return self.grid(pitch, n, [1, 1]).len();
        }
        let every = n.map(|n| n.div_ceil(40));
        self.grid(pitch, n, every).len().saturating_mul(every[0] * every[1])
    }

    /// At most `most` points for pegs at least `pitch` apart. The grid at that pitch when it fits;
    /// or else, of the wider pitches that put the outer pegs at the edges, the one that keeps the
    /// most pegs, and the widest of those. A face that every centred grid misses (a ring, an L)
    /// takes what fits from a fine grid and from points just clear of its edges.
    fn spots(&self, pitch: f64, most: usize) -> Vec<(f64, f64)> {
        let (w, h) = (self.side(0), self.side(1));
        if most == 0 || w < 0.0 || h < 0.0 {
            return Vec::new();
        }
        let whole = |p: f64| {
            let n = self.counts(p);
            (n[0].saturating_mul(n[1]) <= GRID_POINTS).then(|| self.grid(p, n, [1, 1])).filter(|points| points.len() <= most)
        };
        if let Some(points) = whole(pitch).filter(|points| !points.is_empty()) {
            return points;
        }
        let mut wider: Vec<f64> = [w, h].iter().flat_map(|side| (1..=2 * most).map(move |k| side / k as f64)).filter(|&p| p > pitch).collect();
        wider.sort_by(f64::total_cmp);
        let best = wider.into_iter().filter_map(whole).fold(Vec::new(), |best, points| if points.len() >= best.len() { points } else { best });
        if !best.is_empty() {
            return best;
        }
        let fine = (self.d / 2.0).max((w + h) / GRID_POINTS as f64 * 2.0).max((w * h / GRID_POINTS as f64).sqrt());
        let mut points = self.grid(fine, self.counts(fine), [1, 1]);
        points.extend(self.along_edges(pitch));
        spaced(&points, pitch, most)
    }

    /// Points on the face a peg diameter in from its edges, about `pitch` apart along each: a narrow
    /// band can have room for a peg that every grid steps over.
    fn along_edges(&self, pitch: f64) -> Vec<(f64, f64)> {
        let edges: Vec<_> = self.outline.iter().flat_map(|ring| (0..ring.len()).map(move |k| (ring[k], ring[(k + 1) % ring.len()]))).collect();
        let mut points = Vec::new();
        for &((ax, ay), (bx, by)) in edges.iter().step_by(edges.len().div_ceil(GRID_POINTS).max(1)) {
            let (x, y) = (bx - ax, by - ay);
            let long = x.hypot(y);
            if long < 1e-9 {
                continue;
            }
            let n = ((long / pitch).ceil() as usize).clamp(1, PegDensity::Dense.most());
            for k in 0..n {
                let t = (k as f64 + 0.5) / n as f64;
                for side in [self.d, -self.d] {
                    let (u, v) = (ax + x * t - y / long * side, ay + y * t + x / long * side);
                    if self.holds(u, v) {
                        points.push((u, v));
                    }
                }
            }
        }
        points
    }
}

/// Of some points, in order, those at least `pitch` from every one taken before, at most `most`.
fn spaced(points: &[(f64, f64)], pitch: f64, most: usize) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for &(u, v) in points {
        if out.len() < most && out.iter().all(|&(a, b)| (a - u).hypot(b - v) >= pitch - 1e-9) {
            out.push((u, v));
        }
    }
    out
}

/// Where the pegs go on a flat face at a density, at most `most`. Standard thins its grid to fit
/// (`peg_points`) and keeps the pegs whose centre is on the face; sparse and dense are laid out by
/// `PegFace`.
fn peg_spots(lo: [f64; 2], hi: [f64; 2], outline: &[Vec<(f64, f64)>], d: f64, density: PegDensity, most: usize) -> Vec<(f64, f64)> {
    let on_face = |mut points: Vec<(f64, f64)>| {
        if !outline.is_empty() {
            points.retain(|&(u, v)| inside_outline(outline, u, v));
        }
        points
    };
    if density == PegDensity::Standard {
        return on_face(peg_points(lo, hi, d, most));
    }
    let face = PegFace::new(lo, hi, outline, d);
    let best = face.spots(density.pitch() * d, most);
    // An odd outline can suit the standard grid better. Its pegs count here only where they are
    // clear of the edges and far enough apart for this density.
    let mut usual = on_face(peg_points(face.lo, face.hi, d, PegDensity::Standard.most()));
    usual.retain(|&(u, v)| face.holds(u, v));
    let usual = spaced(&usual, density.pitch() * d, most);
    if usual.len() > best.len() && (density == PegDensity::Dense || best.is_empty()) { usual } else { best }
}

/// About how many pegs a flat face has room for at a density, whatever the limits.
fn peg_room(lo: [f64; 2], hi: [f64; 2], outline: &[Vec<(f64, f64)>], d: f64, density: PegDensity) -> usize {
    let pitch = density.pitch() * d;
    if density != PegDensity::Standard {
        return PegFace::new(lo, hi, outline, d).room(pitch);
    }
    // Standard asks only that a peg's centre is on the face, so count its grid that way.
    let (w, h) = (hi[0] - lo[0] - 2.0 * d, hi[1] - lo[1] - 2.0 * d);
    if w < 0.0 || h < 0.0 {
        return 0;
    }
    let n = [w, h].map(|side| (side / pitch).floor() as usize + 1);
    let every = if n[0].saturating_mul(n[1]) <= GRID_POINTS { [1, 1] } else { n.map(|n| n.div_ceil(40)) };
    let at = |i: usize, k: usize| (lo[i] + hi[i]) / 2.0 + (k as f64 - (n[i] as f64 - 1.0) / 2.0) * pitch;
    let mut found = 0usize;
    for i in (0..n[0]).step_by(every[0]) {
        for j in (0..n[1]).step_by(every[1]) {
            found += usize::from(outline.is_empty() || inside_outline(outline, at(0, i), at(1, j)));
        }
    }
    found.saturating_mul(every[0] * every[1])
}

/// How many pegs a curved face of this area has room for at a density: one to each square of the
/// pitch, and at least one.
fn curved_room(area: f64, d: f64, density: PegDensity) -> usize {
    let pitch = density.pitch() * d;
    ((area / (pitch * pitch)).round() as usize).max(1)
}

/// The most pegs to expect on a curved face of this area before the run. The run counts them from the
/// face's mesh, whose area can come out a little over the real one, so this leans high.
fn curved_most(area: f64, d: f64, density: PegDensity) -> usize {
    let pitch = density.pitch() * d;
    ((1.05 * area / (pitch * pitch)).ceil() as usize).max(1)
}

/// A retention peg's length into a silicone layer `t` thick, and its diameter.
fn peg_size(t: f64, fraction: f64) -> (f64, f64) {
    let length = fraction * t;
    (length, (2.0 * length / 3.0).clamp(1.2, 6.0))
}

/// Where retention pegs go and how big they are: the grid points (kept inside the real face outline
/// when it is known, so a peg is never placed off a non-rectangular face), their length into the
/// silicone and their diameter.
fn peg_layout(lo: [f64; 2], hi: [f64; 2], outline: &[Vec<(f64, f64)>], t: f64, fraction: f64, density: PegDensity, most: usize) -> (Vec<(f64, f64)>, f64, f64) {
    let (length, d) = peg_size(t, fraction);
    (peg_spots(lo, hi, outline, d, density, most), length, d)
}

/// The distance between the two closest of some points, if there are two.
fn closest(points: &[[f64; 3]]) -> Option<f64> {
    let apart = |a: &[f64; 3], b: &[f64; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt();
    points.iter().enumerate().flat_map(|(k, a)| points[k + 1..].iter().map(move |b| apart(a, b))).min_by(f64::total_cmp)
}

/// Says that an insert with room for `room` pegs at its density was kept to `available`, and by
/// which limit: the insert's own, or what was left of the run's.
fn peg_limit_note(insert: &str, room: usize, available: usize, density: PegDensity) -> Option<String> {
    if room <= available {
        return None;
    }
    let limit = if available < density.most() {
        format!("only {available} were left of the {MAX_PEGS_RUN} one run may make")
    } else {
        format!("{available} is the most for one insert at that density")
    };
    Some(format!("{insert} has room for about {room} retention pegs at {} density, but {limit}", density.label()))
}

/// The pegs an insert got: where on the face they stand, how many were laid out, and how many of
/// those had insert behind them too thin to hold a root.
struct PegsMade {
    at: Vec<[f64; 3]>,
    laid: usize,
    thin: usize,
}

/// Says that some of an insert's pegs were left off, and why.
fn pegs_left_off(insert: &str, pegs: &PegsMade) -> Option<String> {
    let (made, laid) = (pegs.at.len(), pegs.laid);
    if made >= laid {
        return None;
    }
    let bare = "where it has no material behind the face, such as a pour hole or a vent";
    let why = match pegs.thin {
        0 => format!("the others would stand {bare}"),
        thin if made + thin >= laid => "it is too thin behind the face to hold a peg's root".to_string(),
        _ => format!("the others would stand {bare}, or where it is too thin to hold a peg's root"),
    };
    Some(format!("{insert} got {made} of {laid} retention pegs: {why}"))
}

/// Says that an insert came after the run's last peg.
fn no_pegs_left(insert: &str) -> String {
    format!("{insert} has no retention pegs: the inserts before it took all {MAX_PEGS_RUN} one run may make")
}

/// How a peg's root ends: clamped inside the insert, or staked through it into the mold body.
#[derive(Clone, Copy)]
struct PegRootSpec<'a> {
    anchor: PegRootMode,
    t: f64,
    /// Distance of the insert's back face from the supported face along the normal, when known
    /// (plate inserts and curved inserts). `None` for the endless monolithic block.
    back: Option<f64>,
    /// Back distance follows the real inner surface at the peg (outline-layer plate).
    follow_back: Option<f64>,
    /// Gap behind the insert plate in its pocket, crossed by a stake.
    gap: f64,
    /// Radial clearance of a stake hole in the mold body, and of the plate in its pocket.
    door_gap: f64,
    /// Mold body the stake holes are cut in.
    mold: Option<&'a str>,
}

/// The root distance (along the outward normal from the face) of one peg: inside the insert for a
/// clamped peg, or through the insert back, the pocket gap and `STAKE_BITE` into the mold for a
/// staked one. `inner` is the real insert inner surface distance at the peg (on a stepped outline
/// it can lie outside the nominal layer `t`); the bite is clamped so a clamped root never leaves
/// the insert's back.
fn peg_root_base(spec: &PegRootSpec, inner: f64) -> f64 {
    let back = spec.follow_back.map(|d| inner + d).or(spec.back);
    match spec.anchor {
        PegRootMode::Clamped => match back {
            Some(back) => {
                let room = back - inner;
                if room <= PEG_BACK_MARGIN {
                    inner + (room * 0.5).max(0.0)
                } else {
                    inner + PEG_ROOT_BITE.min(room - PEG_BACK_MARGIN).max(0.05)
                }
            }
            None => inner + PEG_ROOT_BITE,
        },
        PegRootMode::Stake => back.unwrap_or(spec.t) + spec.gap + STAKE_BITE,
    }
}

/// For a flat stepped (stacked-outline) layer, finds the real insert inner surface distance at
/// each peg point by classifying points along the face normal in the mold: the first sample inside
/// the mold. The slab's inner plane is at `t`, so the result is never below `t`.
fn stepped_surface_inners(mold: &str, fp: &FacePlane, points: &[(f64, f64)], t: f64, cell: f64) -> Result<Vec<f64>, PluginError> {
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let samples = (240 / points.len()).clamp(4, 16);
    let low = (t - 3.0 * cell).max(0.05);
    let high = t + 4.0 * cell;
    let mut probes = Vec::with_capacity(points.len() * samples);
    for &(u, v) in points {
        let p = fp.at(u, v);
        for i in 0..samples {
            let d = low + (high - low) * i as f64 / (samples - 1) as f64;
            probes.push(fp.along(p, d));
        }
    }
    let reply = run("inspect.classify_points", json!({"body": mold, "points": probes}))?;
    let results = reply["results"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::with_capacity(points.len());
    for k in 0..points.len() {
        let mut found = None;
        for i in 0..samples {
            if results.get(k * samples + i).is_some_and(|x| x["class"] == "inside") {
                found = Some(low + (high - low) * i as f64 / (samples - 1) as f64);
                break;
            }
        }
        out.push(found.unwrap_or(t).max(t));
    }
    Ok(out)
}

/// Retention pegs on a flat backing insert: round pegs that point straight at the supported face,
/// along its normal (`fp.n`), perpendicular to it. Each reaches `fraction` of the silicone's
/// thickness `t` into the silicone (the tip's cover stays `t - length`), is rooted into the insert
/// (or staked through it, per `root`), and is locked with ribs, a flared head, or both. `inners`
/// holds the real insert inner distance per peg for a stepped layer, empty for nominal `t`. Gives
/// back the pegs made.
#[allow(clippy::too_many_arguments)]
fn add_pegs(insert: &str, fp: &FacePlane, lo: [f64; 2], hi: [f64; 2], outline: &[Vec<(f64, f64)>], t: f64, lock: PegLock, fraction: f64, density: PegDensity, most: usize, inners: &[f64], root: &PegRootSpec) -> Result<PegsMade, PluginError> {
    let (points, length, d) = peg_layout(lo, hi, outline, t, fraction, density, most);
    // Only keep pegs whose root really lands in the insert: where a port or a projecting
    // neighbour's cavity has left the insert with no material behind the face, a peg there
    // would float loose in the silicone.
    let mut cands: Vec<((f64, f64), f64)> = Vec::new();
    let mut probes: Vec<[f64; 3]> = Vec::new();
    for (k, &(u, v)) in points.iter().enumerate() {
        let inner = inners.get(k).copied().unwrap_or(t).max(t);
        let base_w = peg_root_base(root, inner);
        if base_w > inner + 0.05 {
            probes.push(fp.along(fp.at(u, v), (inner + base_w) / 2.0));
            cands.push(((u, v), base_w));
        }
    }
    let thin = points.len() - cands.len();
    let keep = if probes.is_empty() {
        Vec::new()
    } else {
        let reply = run("inspect.classify_points", json!({"body": insert, "points": probes}))?;
        let results = reply["results"].as_array().cloned().unwrap_or_default();
        cands
            .into_iter()
            .enumerate()
            .filter(|(i, _)| results.get(*i).is_some_and(|r| r["class"] == "inside"))
            .map(|(_, c)| c)
            .collect::<Vec<_>>()
    };
    let mut parts: Vec<String> = Vec::new();
    for (n, &((u, v), base_w)) in keep.iter().enumerate() {
        parts.extend(add_peg_at(insert, &format!("peg {n}"), fp.at(u, v), fp.n, t, lock, length, d, base_w, root)?);
    }
    merge_parts(insert, &parts)?;
    Ok(PegsMade { at: keep.iter().map(|&((u, v), _)| fp.at(u, v)).collect(), laid: points.len(), thin })
}

/// Retention pegs at exact points on a face, each along the face's outward normal there. The
/// conformal insert's inner surface over the face is at distance `t` along the normal. Gives back
/// the pegs made.
fn add_pegs_on(insert: &str, anchors: &[PegAnchor], t: f64, lock: PegLock, fraction: f64, root: &PegRootSpec) -> Result<PegsMade, PluginError> {
    let length = fraction * t;
    let d = (2.0 * length / 3.0).clamp(1.2, 6.0);
    let base_w = peg_root_base(root, t);
    let probes: Vec<[f64; 3]> = anchors.iter().map(|&(p, n)| [0, 1, 2].map(|i| p[i] + n[i] * (t + base_w) / 2.0)).collect();
    let thin = if base_w <= t + 0.05 { anchors.len() } else { 0 };
    let keep: Vec<PegAnchor> = if probes.is_empty() || thin > 0 {
        Vec::new()
    } else {
        let reply = run("inspect.classify_points", json!({"body": insert, "points": probes}))?;
        let results = reply["results"].as_array().cloned().unwrap_or_default();
        anchors
            .iter()
            .enumerate()
            .filter(|(i, _)| results.get(*i).is_some_and(|r| r["class"] == "inside"))
            .map(|(_, &a)| a)
            .collect()
    };
    let mut parts: Vec<String> = Vec::new();
    for (k, &(p, dir)) in keep.iter().enumerate() {
        parts.extend(add_peg_at(insert, &format!("peg {k}"), p, dir, t, lock, length, d, base_w, root)?);
    }
    merge_parts(insert, &parts)?;
    Ok(PegsMade { at: keep.iter().map(|&(p, _)| p).collect(), laid: anchors.len(), thin })
}

/// Joins the peg cylinders standing on an insert (their roots bite into it) into the insert body,
/// keeping every piece in the one body even if a port has left the insert in separate lumps, so
/// the insert stays one body instead of SolidCraft's join splitting it into new ones.
fn merge_parts(insert: &str, parts: &[String]) -> Result<(), PluginError> {
    if parts.is_empty() {
        return Ok(());
    }
    let tools: Vec<&str> = parts.iter().map(String::as_str).collect();
    run("solid.combine", json!({"target": insert, "tools": tools, "operation": "join", "touching": "one_body"}))?;
    Ok(())
}

/// One peg and its locking features, standing from `p` on the supported face along `n`. The tip
/// is `length` short of the nominal silicone outer surface (`t`), so `t - length` of silicone
/// stays over the face; the root reaches `base_w` along the normal into the insert (and, staked,
/// on into the mold body through a matching clearance hole). Masses the peg pieces as new bodies
/// and gives back their names for merging into the insert.
#[allow(clippy::too_many_arguments)]
fn add_peg_at(insert: &str, tag: &str, p: [f64; 3], n: [f64; 3], t: f64, lock: PegLock, length: f64, d: f64, base_w: f64, root: &PegRootSpec) -> Result<Vec<String>, PluginError> {
    let along = |s: f64| [0, 1, 2].map(|i| p[i] + n[i] * s);
    let toward_insert = n;
    let toward_face = n.map(|x| -x);
    let rib_h = 0.15 * d;
    let rib_t = (0.3 * d).max(0.4);
    let base = along(base_w);
    let tip = along(t - length);
    let height = (base_w - t + length).max(0.05);
    let mut made: Vec<String> = Vec::new();
    let mut add = |name: String, args: Value| -> Result<(), PluginError> {
        let mut args = args;
        args["operation"] = json!("new");
        args["body_name"] = json!(name);
        let reply = run("solid.cylinder", args)?;
        made.push(host::created(&reply, "solid.cylinder")?);
        Ok(())
    };
    add(format!("{insert} {tag}"), json!({
        "diameter": d, "height": height, "base": base, "axis": toward_face
    }))?;
    if matches!(lock, PegLock::Ribs | PegLock::Both) {
        for (r, frac) in [0.35, 0.7].into_iter().enumerate() {
            let centre = along(t - length + frac * length);
            let rb = [0, 1, 2].map(|i| centre[i] - n[i] * rib_t / 2.0);
            add(format!("{insert} {tag} rib {r}"), json!({
                "diameter": d + 2.0 * rib_h, "height": rib_t, "base": rb, "axis": toward_insert
            }))?;
        }
    }
    if matches!(lock, PegLock::Head | PegLock::Both) {
        add(format!("{insert} {tag} head"), json!({
            "diameter": 1.8 * d, "height": 0.2 * length, "base": tip, "axis": toward_insert
        }))?;
    }
    if root.anchor == PegRootMode::Stake
        && let Some(mold) = root.mold
    {
        // The matching hole in the mold body behind the plate: it starts just inside the pocket
        // and runs to the stake's root, with clearance round it so a printed stake fits. The
        // plate back is where the root leaves it: base_w less the pocket gap and the stake bite.
        let back_w = base_w - root.gap - STAKE_BITE;
        let hole_start = (back_w - 0.2).max(0.0);
        let hole_h = (base_w - hole_start).max(0.2);
        let hole_base = along(base_w);
        run("solid.cylinder", json!({
            "diameter": d + 2.0 * root.door_gap, "height": hole_h, "base": hole_base, "axis": toward_face,
            "operation": "cut", "targets": [mold]
        }))?;
    }
    Ok(made)
}

/// A finger notch through the edge of a flat-face plate insert: a round bite at the middle of its
/// rightmost (+e1) edge, so a nail or tool can lift the plate out of its pocket.
fn cut_finger_notch(piece: &str, fp: &FacePlane, outline: &[Vec<(f64, f64)>], lo: [f64; 2], hi: [f64; 2], from: f64, to: f64) -> Result<(), PluginError> {
    let r = (((hi[1] - lo[1]).min(hi[0] - lo[0])) * 0.25).clamp(1.2, 3.0);
    // On a real face outline put the bite at the middle of the edge furthest along +e1; on a
    // rectangle that is simply the middle of the right edge.
    let centre_uv = if let Some(outer) = outline.first() {
        let n = outer.len();
        let mut best: Option<((f64, f64), f64)> = None;
        for k in 0..n {
            let a = outer[k];
            let b = outer[(k + 1) % n];
            let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            if best.is_none_or(|(_, u)| mid.0 > u) {
                best = Some((mid, mid.0));
            }
        }
        best.map(|(m, _)| m).unwrap_or((hi[0], (lo[1] + hi[1]) / 2.0))
    } else {
        (hi[0], (lo[1] + hi[1]) / 2.0)
    };
    let centre = fp.at(centre_uv.0, centre_uv.1);
    let base = fp.along(centre, from);
    run("solid.cylinder", json!({
        "diameter": 2.0 * r, "height": (to - from).max(0.1), "base": base, "axis": fp.n,
        "operation": "cut", "targets": [piece]
    }))?;
    Ok(())
}

/// The analytic surface of a curved support face, for sampling exact peg points on its trimmed
/// mesh and projecting them back onto the true surface. Anything else (a B-spline patch or a mesh
/// face) has no closed form here; it can still be backed, or followed, without pegs.
#[derive(Clone, Copy, Debug)]
enum CurveKind {
    Plane { origin: [f64; 3], normal: [f64; 3] },
    Cylinder { origin: [f64; 3], axis: [f64; 3], radius: f64 },
    Sphere { center: [f64; 3], radius: f64 },
    Cone { apex: [f64; 3], axis: [f64; 3], tan_half: f64 },
    Torus { center: [f64; 3], axis: [f64; 3], major: f64, minor: f64 },
}

fn curve_kind(face: &Value) -> Option<CurveKind> {
    if face["surface_type"] == "plane" || face.get("plane_normal").is_some_and(|n| !n.is_null()) {
        let normal = unit(host::triple(&face["plane_normal"])?)?;
        let origin = host::triple(&face["centroid"]).or_else(|| host::triple(&face["point"]))?;
        return Some(CurveKind::Plane { origin, normal });
    }
    match face["surface_type"].as_str()? {
        "cylinder" => {
            let c = &face["cylinder"];
            let origin = host::triple(&c["origin"])?;
            let axis = unit(host::triple(&c["axis"])?)?;
            let radius = c["radius"].as_f64()?;
            (radius > 0.0).then_some(CurveKind::Cylinder { origin, axis, radius })
        }
        "sphere" => {
            let s = &face["sphere"];
            let center = host::triple(&s["center"])?;
            let radius = s["radius"].as_f64()?;
            (radius > 0.0).then_some(CurveKind::Sphere { center, radius })
        }
        "cone" => {
            let c = &face["cone"];
            let apex = host::triple(&c["apex"])?;
            let axis = unit(host::triple(&c["axis"])?)?;
            let half = c["half_angle_deg"].as_f64()?.to_radians();
            let tan_half = half.tan();
            (tan_half > 0.0 && half < std::f64::consts::FRAC_PI_2).then_some(CurveKind::Cone { apex, axis, tan_half })
        }
        "torus" => {
            let t = &face["torus"];
            let center = host::triple(&t["center"])?;
            let axis = unit(host::triple(&t["axis"])?)?;
            let major = t["major"].as_f64()?;
            let minor = t["minor"].as_f64()?;
            (major > 0.0 && minor > 0.0).then_some(CurveKind::Torus { center, axis, major, minor })
        }
        _ => None,
    }
}

impl CurveKind {
    fn near(self, p: [f64; 3], tol: f64) -> bool {
        match self {
            CurveKind::Plane { origin, normal } => {
                let v = [0, 1, 2].map(|i| p[i] - origin[i]);
                dot(v, normal).abs() <= tol
            }
            CurveKind::Cylinder { origin, axis, radius } => {
                let v = [0, 1, 2].map(|i| p[i] - origin[i]);
                let radial = [0, 1, 2].map(|i| v[i] - axis[i] * dot(v, axis));
                (dot(radial, radial).sqrt() - radius).abs() <= tol
            }
            CurveKind::Sphere { center, radius } => {
                let v = [0, 1, 2].map(|i| p[i] - center[i]);
                (dot(v, v).sqrt() - radius).abs() <= tol
            }
            CurveKind::Cone { apex, axis, tan_half } => {
                let v = [0, 1, 2].map(|i| p[i] - apex[i]);
                let s = dot(v, axis);
                if s <= 0.0 {
                    return false;
                }
                let radial = [0, 1, 2].map(|i| v[i] - axis[i] * s);
                (dot(radial, radial).sqrt() - s * tan_half).abs() <= tol
            }
            CurveKind::Torus { center, axis, major, minor } => {
                let v = [0, 1, 2].map(|i| p[i] - center[i]);
                let h = dot(v, axis);
                let q = [0, 1, 2].map(|i| v[i] - axis[i] * h);
                let rho = dot(q, q).sqrt();
                ((rho - major).hypot(h) - minor).abs() <= tol
            }
        }
    }

    /// The nearest point on the infinite analytic surface, if one can be taken from `p`.
    fn project(self, p: [f64; 3]) -> Option<[f64; 3]> {
        match self {
            CurveKind::Plane { origin, normal } => {
                let v = [0, 1, 2].map(|i| p[i] - origin[i]);
                let d = dot(v, normal);
                Some([0, 1, 2].map(|i| p[i] - normal[i] * d))
            }
            CurveKind::Cylinder { origin, axis, radius } => {
                let v = [0, 1, 2].map(|i| p[i] - origin[i]);
                let s = dot(v, axis);
                let radial = [0, 1, 2].map(|i| v[i] - axis[i] * s);
                let u = unit(radial)?;
                Some([0, 1, 2].map(|i| origin[i] + axis[i] * s + u[i] * radius))
            }
            CurveKind::Sphere { center, radius } => {
                let v = [0, 1, 2].map(|i| p[i] - center[i]);
                let u = unit(v)?;
                Some([0, 1, 2].map(|i| center[i] + u[i] * radius))
            }
            CurveKind::Cone { apex, axis, tan_half } => {
                let v = [0, 1, 2].map(|i| p[i] - apex[i]);
                let s = dot(v, axis);
                if s <= 1e-9 {
                    return None;
                }
                let radial = [0, 1, 2].map(|i| v[i] - axis[i] * s);
                let u = unit(radial)?;
                let r = s * tan_half;
                Some([0, 1, 2].map(|i| apex[i] + axis[i] * s + u[i] * r))
            }
            CurveKind::Torus { center, axis, major, minor } => {
                let v = [0, 1, 2].map(|i| p[i] - center[i]);
                let q = [0, 1, 2].map(|i| v[i] - axis[i] * dot(v, axis));
                let qdir = unit(q)?;
                let ring = [0, 1, 2].map(|i| center[i] + qdir[i] * major);
                let tube = [0, 1, 2].map(|i| p[i] - ring[i]);
                let tdir = unit(tube)?;
                Some([0, 1, 2].map(|i| ring[i] + tdir[i] * minor))
            }
        }
    }
}

/// A peg anchor on a supported face: the point on the face and its outward unit normal.
type PegAnchor = ([f64; 3], [f64; 3]);

/// The mesh triangles of a face that lies on a plane or a usual curve: the connected patch on that
/// surface nearest `point`, with the surface and how far the mesh may lie from it. `faces` is how
/// many faces the part has. `None` for a free-form face, or when no triangle lies on the surface.
fn curved_patch(mesh: &Mesh, faces: usize, face: &Value, point: [f64; 3]) -> Option<(CurveKind, f64, Vec<usize>)> {
    let kind = curve_kind(face)?;
    let (lo, hi) = mesh.bounds();
    let size = (0..3).map(|i| hi[i] - lo[i]).fold(0.0f64, f64::max);
    let base_tol = match faces {
        0..=60 => 0.05,
        61..=250 => 0.12,
        251..=800 => 0.3,
        _ => 0.6,
    };
    let tol = base_tol * (size / 50.0).clamp(1.0, 4.0);
    let near_tol = tol + 1e-4;
    // Triangles whose corners and middle all lie on this surface.
    let mut selected: Vec<usize> = Vec::new();
    for (ti, t) in mesh.triangles.iter().enumerate() {
        let ps = t.map(|i| mesh.points[i]);
        let mid = [0, 1, 2].map(|k| (ps[0][k] + ps[1][k] + ps[2][k]) / 3.0);
        if ps.iter().all(|&p| kind.near(p, near_tol)) && kind.near(mid, near_tol) {
            selected.push(ti);
        }
    }
    if selected.is_empty() {
        return None;
    }
    // The connected patch of those triangles nearest the picked point (other faces on the same
    // analytic surface are left out).
    let mut by_vertex: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for (k, &ti) in selected.iter().enumerate() {
        for &v in &mesh.triangles[ti] {
            by_vertex.entry(v).or_default().push(k);
        }
    }
    let seed = selected
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = mesh.triangles[**a].iter().map(|&i| {
                let v = [0, 1, 2].map(|k| mesh.points[i][k] - point[k]);
                dot(v, v)
            }).fold(f64::INFINITY, f64::min);
            let db = mesh.triangles[**b].iter().map(|&i| {
                let v = [0, 1, 2].map(|k| mesh.points[i][k] - point[k]);
                dot(v, v)
            }).fold(f64::INFINITY, f64::min);
            da.total_cmp(&db)
        })
        .map(|(k, _)| k)
        .unwrap_or(0);
    let mut seen = vec![false; selected.len()];
    let mut queue = std::collections::VecDeque::from([seed]);
    seen[seed] = true;
    let mut comp: Vec<usize> = Vec::new();
    while let Some(k) = queue.pop_front() {
        let ti = selected[k];
        comp.push(ti);
        for &v in &mesh.triangles[ti] {
            if let Some(adj) = by_vertex.get(&v) {
                for &j in adj {
                    if !seen[j] {
                        seen[j] = true;
                        queue.push_back(j);
                    }
                }
            }
        }
    }
    Some((kind, tol, comp))
}

/// Exact peg anchors on a flat or curved supported face (points on the true trimmed face and its
/// outward normals). Mesh triangles lying on the analytic surface around the picked point give the
/// face's extent; candidate points are projected onto the exact surface, kept `d` in from the
/// face's edges, spread evenly, and each is confirmed and given its exact outward normal by the host.
/// Also gives about how many the face has room for at this density.
#[allow(clippy::too_many_arguments)]
fn curved_peg_anchors(
    part: &str,
    mesh: &Mesh,
    list: &[Value],
    face: &Value,
    point: [f64; 3],
    d: f64,
    density: PegDensity,
    most: usize,
) -> Result<(Vec<PegAnchor>, usize), PluginError> {
    let Some((kind, tol, comp)) = curved_patch(mesh, list.len(), face, point) else { return Ok((Vec::new(), 0)) };
    // Boundary edges of the patch, and its area.
    let mut edge_count: std::collections::HashMap<(usize, usize), usize> = std::collections::HashMap::new();
    let mut area = 0.0;
    for &ti in &comp {
        let [a, b, c] = mesh.triangles[ti];
        for (u, v) in [(a, b), (b, c), (c, a)] {
            *edge_count.entry((u.min(v), u.max(v))).or_default() += 1;
        }
        let (pa, pb, pc) = (mesh.points[a], mesh.points[b], mesh.points[c]);
        let ab = [0, 1, 2].map(|i| pb[i] - pa[i]);
        let ac = [0, 1, 2].map(|i| pc[i] - pa[i]);
        area += dot(cross(ab, ac), cross(ab, ac)).sqrt() / 2.0;
    }
    let boundary: Vec<([f64; 3], [f64; 3])> = edge_count
        .iter()
        .filter(|(_, n)| **n == 1)
        .map(|(&(u, v), _)| (mesh.points[u], mesh.points[v]))
        .collect();
    // Candidate exact points inside the trimmed patch, at least d in from its edges.
    let sub = if comp.len() > 1500 { 1 } else if comp.len() > 300 { 2 } else { 3 };
    let mut candidates: Vec<[f64; 3]> = Vec::new();
    for &ti in &comp {
        let [a, b, c] = mesh.triangles[ti];
        let (pa, pb, pc) = (mesh.points[a], mesh.points[b], mesh.points[c]);
        for i in 0..=sub {
            for j in 0..=sub - i {
                let k = sub - i - j;
                let (wi, wj, wk) = (i as f64 / sub as f64, j as f64 / sub as f64, k as f64 / sub as f64);
                let q = [0, 1, 2].map(|m| pa[m] * wi + pb[m] * wj + pc[m] * wk);
                let Some(p) = kind.project(q) else { continue };
                let off = [0, 1, 2].map(|m| p[m] - q[m]);
                if dot(off, off).sqrt() > 3.0 * tol + 0.2 {
                    continue;
                }
                if boundary.iter().any(|&(e0, e1)| point_segment_distance(p, e0, e1) < d) {
                    continue;
                }
                candidates.push(p);
            }
        }
    }
    if candidates.is_empty() {
        return Ok((Vec::new(), 0));
    }
    // Thin very dense meshes evenly before choosing anchors.
    if candidates.len() > 4000 {
        let stride = candidates.len().div_ceil(4000);
        candidates = candidates.into_iter().step_by(stride).collect();
    }
    let pitch = density.pitch() * d;
    let wanted = curved_room(area, d, density);
    let target = wanted.min(most);
    // Farthest-point spread from the candidate nearest the pick.
    let mut chosen: Vec<[f64; 3]> = Vec::with_capacity(target);
    let seed_c = candidates
        .iter()
        .min_by(|a, b| {
            let da = (0..3).map(|i| (a[i] - point[i]).powi(2)).sum::<f64>();
            let db = (0..3).map(|i| (b[i] - point[i]).powi(2)).sum::<f64>();
            da.total_cmp(&db)
        })
        .copied();
    if let Some(first) = seed_c {
        chosen.push(first);
        while chosen.len() < target {
            let best = candidates.iter().max_by(|a, b| {
                let da = chosen.iter().map(|q| (0..3).map(|i| (a[i] - q[i]).powi(2)).sum::<f64>()).fold(f64::INFINITY, f64::min);
                let db = chosen.iter().map(|q| (0..3).map(|i| (b[i] - q[i]).powi(2)).sum::<f64>()).fold(f64::INFINITY, f64::min);
                da.total_cmp(&db)
            });
            let Some(best) = best.copied() else { break };
            if chosen.iter().any(|q| (0..3).map(|i| (best[i] - q[i]).powi(2)).sum::<f64>() < (0.8 * pitch).powi(2)) {
                break;
            }
            chosen.push(best);
        }
    }
    // Short of the target, the face itself had no more room.
    let room = if chosen.len() < target { chosen.len() } else { wanted };
    // Confirm each point is on the picked face and read its exact outward normal.
    let reply = run("inspect.classify_points", json!({"body": part, "points": chosen}))?;
    let face_name = face["name"].as_str().unwrap_or("");
    let mut out = Vec::new();
    for (p, r) in chosen.into_iter().zip(reply["results"].as_array().into_iter().flatten()) {
        if r["class"] != "on" {
            continue;
        }
        if !face_name.is_empty() && r["face"].as_str().is_some_and(|f| f != face_name) {
            continue;
        }
        if let Some(n) = host::triple(&r["normal"]).and_then(unit) {
            out.push((p, n));
        }
    }
    Ok((out, room))
}

/// What a run spends host calls on. `method` is `None` for the exact offset.
struct Spending {
    method: Option<Method>,
    on_mesh: bool,
    high_slabs: bool,
    smooth: bool,
    supported: bool,
    pegs: Option<PegDensity>,
    costly_pegs: bool,
    extras: bool,
    pieces: usize,
}

/// The settings that would save calls, leaving out any already at their lowest or not on offer.
fn ways_to_save(s: &Spending) -> String {
    let mut ways: Vec<&str> = Vec::new();
    if matches!(s.method, Some(m) if m != Method::Prism) {
        if s.high_slabs {
            ways.push("use standard slab density");
        }
        if s.method == Some(Method::Loft) {
            ways.push("choose Stacked outlines without smoothing");
        } else {
            if s.smooth {
                ways.push("turn smoothing off");
            }
            // The simplified prism takes no supported faces.
            if !s.supported {
                ways.push("use Simplified prism");
            }
        }
        // The offset seldom takes a mesh.
        if !s.on_mesh {
            ways.push("use the exact offset");
        }
    }
    if s.method == Some(Method::Prism) {
        ways.push("choose Stacked outlines");
    }
    if s.supported {
        ways.push("pick fewer supported faces");
    }
    match s.pegs {
        Some(PegDensity::Sparse) => ways.push("turn Retention pegs off"),
        Some(_) => ways.push("choose a lower Peg density or turn Retention pegs off"),
        None => {}
    }
    if s.pegs.is_some() && s.costly_pegs {
        ways.push("use a simpler peg lock or clamped roots");
    }
    if s.extras {
        ways.push("turn off doors, keys or the lid");
    }
    if s.pieces > 2 {
        ways.push("set fewer pieces");
    }
    match ways.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{}, or {last}", rest.join(", ")),
        _ => ways.concat(),
    }
}

/// The pegs to count for a curved face before the run. Standard has always counted the most; sparse
/// and dense count the most the face's area can take.
fn curved_pegs(o: &Options, g: &SupportGeom, available: usize) -> usize {
    if o.peg_density == PegDensity::Standard {
        return available;
    }
    let (_, d) = peg_size(support_layer(o), o.peg_length.fraction());
    curved_most(g.area, d, o.peg_density).min(available)
}

/// Where a backing insert would be cut from, to be looked at in the mold before the cut.
struct BackingProbe {
    /// Points spread evenly over the insert's footprint on the face, each with the way out of the
    /// part there and how far through the insert's depth to look (0 to 1).
    at: Vec<(PegAnchor, f64)>,
    /// Whether some of the part rises from the face, so that silicone can stand behind it.
    rises: bool,
}

/// The `k`th of an endless row of points that fill the unit cube evenly, whatever part of it is
/// looked at: a grid could miss a narrow rim or lie along it.
fn spread(k: usize) -> [f64; 3] {
    // The powers of the root of x^4 = x + 1.
    const STEP: f64 = 0.819_172_513_396_164_4;
    [STEP, STEP * STEP, STEP * STEP * STEP].map(|a| (0.5 + a * (k + 1) as f64).fract())
}

/// The rectangle round a flat face's outline. `lo` and `hi` of `SupportGeom` can be too small on a
/// face that is only a narrow rim (`plane_footprint`), so they serve only a face with no outline.
fn outline_box(g: &SupportGeom) -> ([f64; 2], [f64; 2]) {
    let (_, lo, hi) = support_insert_footprint(g, SupportFootprint::Plate);
    (lo, hi)
}

/// Points over the footprint of a flat face's insert.
fn flat_backing_points(fp: &FacePlane, g: &SupportGeom, shape: SupportFootprint) -> Vec<(PegAnchor, f64)> {
    let (outline, _, _) = support_insert_footprint(g, shape);
    let (lo, hi) = outline_box(g);
    (0..20_000)
        .filter_map(|k| {
            let [a, b, w] = spread(k);
            let (u, v) = (lo[0] + a * (hi[0] - lo[0]), lo[1] + b * (hi[1] - lo[1]));
            inside_outline(&outline, u, v).then(|| ((fp.at(u, v), fp.n), w))
        })
        .take(BACKING_POINTS)
        .collect()
}

/// Points over a curved face, by its triangles' areas. None for a face whose triangles are not
/// known (`curved_patch`).
fn curved_backing_points(mesh: &Mesh, faces: usize, face: &Value) -> Option<Vec<(PegAnchor, f64)>> {
    let (_, _, patch) = curved_patch(mesh, faces, face, host::triple(&face["point"])?)?;
    let mut upto = Vec::with_capacity(patch.len());
    let mut total = 0.0;
    for &t in &patch {
        let [a, b, c] = mesh.triangles[t].map(|i| mesh.points[i]);
        let n = cross([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
        let Some(out) = unit(n) else { continue };
        let area = dot(n, n).sqrt() / 2.0;
        total += area;
        upto.push((total, area, [a, b, c], out));
    }
    let points = (0..BACKING_POINTS).filter_map(|k| {
        let [s, y, w] = spread(k);
        let (end, area, [a, b, c], out) = *upto.get(upto.partition_point(|t| t.0 < s * total))?;
        let x = 1.0 - (end - s * total) / area;
        let (x, y) = if x + y > 1.0 { (1.0 - x, 1.0 - y) } else { (x, y) };
        Some((([0, 1, 2].map(|i| a[i] + x * (b[i] - a[i]) + y * (c[i] - a[i])), out), w))
    });
    Some(points.collect()).filter(|p: &Vec<_>| !p.is_empty())
}

/// Whether the mold is sure to be whole enough behind a flat supported face without looking:
/// nothing of the part rises past the face, no side of the mold is open, and all the pour and vent
/// holes side by side, however they run through the footprint, and the pockets of the inserts cut
/// before this one could not take too much of it. `pockets` is how far those can reach in from the
/// footprint's edge, or `None` when one of them can reach anywhere (`backing_probes`).
fn surely_backed(o: &Options, g: &SupportGeom, conformal: bool, rises: bool, pockets: Option<f64>) -> bool {
    let Some(pocket) = pockets else { return false };
    let Some((outer, holes)) = g.outline.split_first() else { return false };
    let rectangle = o.support_footprint == SupportFootprint::Plate && !conformal;
    if rises || rectangle || o.open_top || o.exposed.is_some() {
        return false;
    }
    let area = poly_area(outer).abs() - holes.iter().map(|h| poly_area(h).abs()).sum::<f64>();
    let (lo, hi) = outline_box(g);
    let across = (hi[0] - lo[0]).hypot(hi[1] - lo[1]);
    let ports = o.pour + o.vent_diameter * o.vents.max(o.vents_at.len()) as f64;
    let edge = |l: &[(f64, f64)]| (0..l.len()).map(|k| (l[k].0 - l[(k + 1) % l.len()].0).hypot(l[k].1 - l[(k + 1) % l.len()].1)).sum::<f64>();
    // A strip inside every edge, and the rounds a hole's corners add to it.
    let strips = pocket * g.outline.iter().map(|l| edge(l)).sum::<f64>() + std::f64::consts::PI * pocket * pocket * holes.len() as f64;
    ports * across + strips <= (1.0 - MIN_BACKED_SHARE) * area
}

/// The probe each supported face's backing insert needs, worked out before the first edit. None for
/// a face whose insert is sure to have mold behind it, whose insert is not cut from the mold
/// (thinner silicone on the way that follows the face, where it fills the cavity), or whose
/// triangles are not known (a free-form face).
///
/// Inserts are cut in the order the faces were picked, each taking its place from the mold. When
/// nothing of the part rises past either of two faces, what lies straight out from one never lies
/// straight out from the other (each such point has its own nearest point on the part's hull), so an
/// earlier insert takes at most the gap round its pocket from the edge of a later one's place.
/// Something rising from the earlier face, or an earlier face that is curved or has no outline,
/// leaves that open, and the later face is looked at.
fn backing_probes(o: &Options, mesh: &Mesh, list: &[Value], support_idx: &[usize], support_geom: &[SupportGeom]) -> Vec<Option<BackingProbe>> {
    let conformal = support_geom.iter().any(|g| !g.is_flat());
    let from_mold = o.support_insert && !(conformal && o.support_offset < -0.05);
    let mut pockets = Some(0.0);
    support_idx
        .iter()
        .zip(support_geom)
        .map(|(&idx, g)| {
            if !from_mold {
                return None;
            }
            let Some(fp) = g.fp.as_ref() else {
                pockets = None;
                return Some(BackingProbe { at: curved_backing_points(mesh, list.len(), &list[idx])?, rises: true });
            };
            let rises = !keepout::above(mesh, fp.c, fp.n, fp.e1, fp.e2, raised_tolerance(mesh)).is_empty();
            let sure = surely_backed(o, g, conformal, rises, pockets);
            pockets = pockets.filter(|_| !rises && !g.outline.is_empty()).map(|_| o.door_gap);
            if sure {
                return None;
            }
            let shape = if conformal { SupportFootprint::Tight } else { o.support_footprint };
            Some(BackingProbe { at: flat_backing_points(fp, g, shape), rises })
        })
        .collect()
}

/// Whether enough of a backing insert's place is mold, with `inside` of the `probed` points through
/// `depth` mm in the mold: on average over the footprint, `MIN_BACKED_SHARE` of the depth, or of the
/// insert's usual thickness (`usual`) when the depth looked through is more: a block can run far out
/// through a deep mold, and an insert that follows its face is looked for from the face on. Where
/// nothing `rises` from the face it is the user's own holes that thin the insert (automatic ports
/// may pass through it), so any mold at all will do.
fn backed(inside: usize, probed: usize, depth: f64, usual: f64, rises: bool) -> bool {
    inside > 0 && (!rises || inside as f64 / probed as f64 * depth >= MIN_BACKED_SHARE * depth.min(usual))
}

/// How many of the points lie inside a body.
fn points_inside(body: &str, points: &[[f64; 3]]) -> Result<usize, PluginError> {
    let reply = run("inspect.classify_points", json!({"body": body, "points": points}))?;
    Ok(reply["results"].as_array().into_iter().flatten().filter(|r| r["class"] == "inside").count())
}

/// Looks at the mold where a backing insert is about to be cut from it, `depth` mm from the
/// silicone out, and refuses the run when too little is there: cutting nothing would end the run
/// inside SolidCraft, and what the silicone round a boss leaves can be an insert of slivers.
/// `earlier` are the backing inserts already cut, in the order of their faces, which come first.
fn check_backing(o: &Options, mold: &str, probe: &BackingProbe, earlier: &[String], depth: f64, conformal: bool) -> Result<(), PluginError> {
    let layer = support_layer(o);
    // An insert that follows its face is cut from everything past the face.
    let (start, through, usual) = if conformal { (0.0, layer + depth, depth) } else { (layer, depth, o.shell) };
    let points: Vec<[f64; 3]> = probe.at.iter().map(|&((p, n), w)| [0, 1, 2].map(|i| p[i] + n[i] * (start + w * through))).collect();
    let inside = if points.is_empty() { 0 } else { points_inside(mold, &points)? };
    let enough = |inside: usize| backed(inside, points.len(), through, usual, probe.rises);
    if enough(inside) {
        return Ok(());
    }
    // The run is refused now; these calls only find out why. One that would pass the call limit
    // tells nothing, and the refusal then names no insert.
    let mut taken = Vec::with_capacity(earlier.len());
    for body in earlier.iter().filter(|_| !points.is_empty()) {
        taken.push(points_inside(body, &points).unwrap_or(0));
    }
    let cause = match takers(inside, &taken, enough) {
        Some(faces) => NoBacking::Inserts(faces),
        None if probe.rises => NoBacking::Silicone,
        None => NoBacking::Opening,
    };
    Err(no_backing_error(o, earlier.len() + 1, cause, conformal))
}

/// The supported faces, by number, whose inserts left too little mold behind the next one: `taken`
/// has how many of its points each took, in the order cut, and `inside` are still in the mold. One
/// alone when what it took would have been `enough`, else as many as it needs, the biggest first.
/// `None` when they did not take enough between them.
fn takers(inside: usize, taken: &[usize], enough: impl Fn(usize) -> bool) -> Option<Vec<usize>> {
    let mut by_size: Vec<usize> = (0..taken.len()).filter(|&k| taken[k] > 0).collect();
    by_size.sort_by_key(|&k| std::cmp::Reverse(taken[k]));
    let mut left = inside;
    let needed = by_size.iter().position(|&k| {
        left += taken[k];
        enough(left)
    })?;
    let mut faces: Vec<usize> = by_size[..=needed].iter().map(|k| k + 1).collect();
    faces.sort_unstable();
    Some(faces)
}

/// What leaves too little mold behind a supported face.
#[derive(Clone, Debug)]
enum NoBacking {
    /// The silicone round what rises from the face.
    Silicone,
    /// The inserts behind the supported faces of these numbers, cut before (`takers`).
    Inserts(Vec<usize>),
    /// A hole or an open side, as far as is known.
    Opening,
}

/// The refusal of a backing insert with too little mold behind supported face `number`. The block
/// reaches the wall past the silicone, so it is a way out where that silicone is the trouble; the
/// way that follows a face has no block.
fn no_backing_error(o: &Options, number: usize, cause: NoBacking, conformal: bool) -> PluginError {
    let why = match cause {
        NoBacking::Silicone => {
            let block = if conformal || o.support_style == SupportStyle::Block { "" } else { block_way(o) };
            format!("too little mold behind it for a backing insert: the silicone round what rises from the face fills the space behind it. Turn Backing insert off, {block}or pick another face")
        }
        NoBacking::Inserts(faces) => {
            let last = faces.len() - 1;
            let (whose, that, those) = if last == 0 {
                (format!("insert behind supported face {} takes", faces[0]), "that one", "that one")
            } else {
                let but_last: Vec<String> = faces[..last].iter().map(usize::to_string).collect();
                (format!("inserts behind supported faces {} and {} take", but_last.join(", "), faces[last]), "those", "them")
            };
            // Without the insert cut just before this one, this one finds the mold as it was. Without
            // an earlier one, those cut in between could take the same mold.
            let out = if faces == [number - 1] { "one of the two" } else { "this face" };
            format!(
                "too little mold behind it for a backing insert: the {whose} the space behind it. Leave {out} out of Faces needing solid support, or turn Backing insert off. Picking this face before {that} can also work, if enough mold is then left behind {those}"
            )
        }
        NoBacking::Opening => "no mold behind it for a backing insert: a hole, an open side or another insert takes the space behind it. Turn Backing insert off, or pick another face".into(),
    };
    invalid("support_faces", format!("supported face {number} has {why}"))
}

/// How to change a plate insert to a block, which takes no staked pegs.
fn block_way(o: &Options) -> &'static str {
    if o.pegs && o.peg_anchor == PegRootMode::Stake {
        "set Support insert style to Monolithic block and Peg root to Clamped inside the insert, "
    } else {
        "set Support insert style to Monolithic block, "
    }
}

/// Refuses, before any edit, a backing insert over a flat face on the exposed side, or on the open
/// top when what it is cut from does not reach past where it starts. On the exposed side there is no
/// silicone for an insert to back, with a floor or without: the floor lies against the face. On the
/// open top the mold ends at the opening, a full layer past the face, so only thinner silicone leaves
/// some.
fn check_support_sides(o: &Options, support_geom: &[SupportGeom], min: [f64; 3], max: [f64; 3]) -> Result<(), PluginError> {
    if !o.support_insert {
        return Ok(());
    }
    let on = |g: &SupportGeom, (axis, sign): (usize, f64)| {
        let end = if sign > 0.0 { max[axis] } else { min[axis] };
        g.fp.is_some_and(|fp| fp.n[axis] * sign > 0.999 && (fp.c[axis] - end).abs() < 0.05)
    };
    for (k, g) in support_geom.iter().enumerate() {
        let (why, ways) = if o.exposed.is_some_and(|side| on(g, side)) {
            ("on the exposed side of the part, where there is no silicone over it for an insert to back".into(), "")
        } else if o.open_top && on(g, o.pour_from.as_side()) && o.support_offset >= -0.05 {
            (
                format!(
                    "on the open top, where the opening starts {} mm past the face, inside the {} mm of silicone over it, so there is no mold to cut a backing insert from",
                    plan::round(o.silicone),
                    plan::round(support_layer(o))
                ),
                "make Change in silicone over supported faces negative, ",
            )
        } else {
            continue;
        };
        return Err(invalid("support_faces", format!("supported face {} is {why}: turn Backing insert off, {ways}or pick another face", k + 1)));
    }
    Ok(())
}

/// Host calls of a part of a run: the `least` it makes whenever the run is finished, and the `most`
/// it can make. What turns on the geometry (a join after a cut that splits, a peg or key that is
/// left out where there is no material for it) is only in the second.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Calls {
    least: usize,
    most: usize,
}

/// Calls that are always made.
const fn sure(n: usize) -> Calls {
    Calls { least: n, most: n }
}

/// Calls that may be made, all or some or none of them.
const fn maybe(n: usize) -> Calls {
    Calls { least: 0, most: n }
}

/// Calls that are always made when `certain`, and may be otherwise.
const fn sure_if(certain: bool, n: usize) -> Calls {
    if certain { sure(n) } else { maybe(n) }
}

impl std::ops::Add for Calls {
    type Output = Calls;
    fn add(self, other: Calls) -> Calls {
        Calls { least: self.least + other.least, most: self.most + other.most }
    }
}

impl std::ops::AddAssign for Calls {
    fn add_assign(&mut self, other: Calls) {
        *self = *self + other;
    }
}

impl std::ops::Mul<usize> for Calls {
    type Output = Calls;
    fn mul(self, n: usize) -> Calls {
        Calls { least: self.least * n, most: self.most * n }
    }
}

/// What a run will cut, all known before its first edit: what its host calls are counted from.
#[derive(Clone, Copy)]
struct RunCuts<'a> {
    support_geom: &'a [SupportGeom],
    /// Loose inserts the user placed.
    placed: usize,
    /// Places that get a door or a loose insert (`door_regions`); `None` when the run looks for none.
    doors: Option<usize>,
    /// Backing inserts whose place in the mold is looked at first (`backing_probes`).
    probed: usize,
    by_offset: bool,
}

impl RunCuts<'_> {
    /// Whether the supported faces are backed by pieces that follow them (`make`'s `conformal`): one
    /// curved face sends all of them that way.
    fn conformal(&self) -> bool {
        self.support_geom.iter().any(|g| !g.is_flat())
    }
}

/// The columns the mother mold locks on with the heights each traps, and those columns grouped into
/// the pieces that free them, for a run with `inserts` inserts. `None` when the run cuts no doors:
/// Doors off, or the halves and the inserts already are the most pieces allowed. `make` works this
/// out once, for the host-call budget and for the cuts themselves.
fn door_regions(o: &Options, survey: &Survey, undercuts: &[plan::Undercut], inserts: usize) -> Option<(Vec<(plan::Undercut, f64, f64)>, Vec<layout::Trapped>)> {
    let pieces_used = 2 + inserts;
    if !o.doors || o.max_pieces <= pieces_used {
        return None;
    }
    let locked: Vec<(plan::Undercut, f64, f64)> = undercuts
        .iter()
        .map(|u| {
            let (w0, w1) = Survey::gap(&survey.runs[u.column], u.height, u.top);
            (*u, w0, w1)
        })
        .collect();
    let regions = layout::trapped(&survey.grid, &locked, o.max_pieces - pieces_used);
    Some((locked, regions))
}

/// Host calls the door loop takes: its step, then a door or loose insert is a box, a copy, an
/// intersection and a cut (each with a join if it splits), a rename and a colour. A place that
/// nothing can free gets none.
fn door_calls(doors: Option<usize>) -> Calls {
    doors.map_or(sure(0), |n| sure(1) + maybe(8) * n)
}

/// Host calls the pour side takes: the picked points' sketches (one read each, for the pour point
/// and for the vents), then an open top's box and cut (and its join), or the mold's size, a pour
/// hole of two cuts, a cut a vent, and the probes that place them.
fn port_calls(o: &Options, cuts: &RunCuts) -> Calls {
    let sketches = |items: &[Value]| {
        let unplaced = items.iter().filter(|i| host::triple(i).is_none() && host::triple(&i["point"]).is_none());
        let ids: std::collections::HashSet<u64> = unplaced.filter_map(|i| i.get("sketch").and_then(Value::as_u64)).collect();
        ids.len()
    };
    let mut n = sure(sketches(&o.pour_at) + sketches(&o.vents_at));
    let capped = o.floor == Some(o.pour_from.as_side());
    let exposed_on_pour = o.exposed == Some(o.pour_from.as_side()) && !capped;
    if o.open_top && !exposed_on_pour {
        n += sure(2) + maybe(1);
    }
    if o.open_top || exposed_on_pour {
        return n;
    }
    // Automatic holes are left out where there is no room for them; under a floor the pour hole is
    // cut or the run refused.
    n += sure(1) + sure_if(capped || !o.pour_at.is_empty(), 2);
    n += if o.vents_at.is_empty() { maybe(o.vents) } else { sure(o.vents_at.len()) };
    if capped {
        n += capped_port_calls(o);
    } else if !cuts.support_geom.is_empty() && o.support_offset < -0.05 {
        // Thinner silicone: one probe for the automatic pour hole and one for the automatic vents.
        n += maybe(usize::from(o.pour_at.is_empty()) + usize::from(o.vents_at.is_empty() && o.vents > 0));
    }
    n
}

/// Host calls one retention peg takes: its shaft, two ribs, a head, and a stake's hole.
fn peg_calls(o: &Options) -> usize {
    1 + if matches!(o.peg_lock, PegLock::Ribs | PegLock::Both) { 2 } else { 0 }
        + if matches!(o.peg_lock, PegLock::Head | PegLock::Both) { 1 } else { 0 }
        + if o.peg_anchor == PegRootMode::Stake { 1 } else { 0 }
}

/// Host calls the inserts take: a backing piece for each supported face, the placed inserts, and
/// the filler that makes thinner silicone over a curved face without an insert.
fn insert_calls(o: &Options, cuts: &RunCuts) -> Calls {
    // Placed: step, box, copy, intersection and cut (each with a join if it splits), rename, colour.
    let mut n = (sure(7) + maybe(2)) * cuts.placed;
    let changing = o.support_offset.abs() > 0.05;
    let thinner = o.support_offset < -0.05;
    let conformal = cuts.conformal();
    if conformal && (o.support_insert || changing) {
        // The faces' surfaces are removed together at the end.
        n += sure(1);
    }
    if !o.support_insert {
        if conformal && thinner {
            // Copy, unstitch, two thickenings, copy, intersection and cut (each with a join), the
            // cut out of the silicone, and the join to the mold (with a join of its own).
            n += (sure(9) + maybe(3)) * cuts.support_geom.len();
        }
        return n;
    }
    n += sure(cuts.probed);
    let t = support_layer(o);
    let (_, d) = peg_size(t, o.peg_length.fraction());
    let plate = o.support_style == SupportStyle::Plate;
    let mut peg_budget = MAX_PEGS_RUN;
    for g in cuts.support_geom {
        n += if conformal {
            // Step, rename, colour and size; the trim off the part (with a join), which thinner
            // silicone only needs with pegs; and the piece: thinner is the filler above without its
            // join to the mold; thicker is a copy, intersection and cut (each with a join) with the
            // tool the layer made; the same thickness makes that tool first (copy, unstitch, thicken).
            let piece = if thinner { 8 } else if changing { 3 } else { 6 };
            sure(4) + sure_if(!thinner, 1) + maybe(1) + sure(piece) + maybe(2)
        } else {
            // Step, the slab, copy, intersection and cut (each with a join), rename, colour.
            sure(6 + support_insert_prism_calls(g, o.support_footprint)) + maybe(2)
        };
        if o.finger_notch && plate && g.is_flat() {
            n += sure(1);
        }
        if !o.pegs {
            continue;
        }
        // The probe that keeps the pegs with material behind them and the join of what they are
        // made of, and one more probe for where they start (on a curved face, or on a face with no
        // mesh outline over the stepped layer).
        n += maybe(2 + usize::from(conformal || (!cuts.by_offset && g.outline.is_empty())));
        // The most pegs: the face's own layout while the run's peg limit is far off. Near it the
        // layout depends on how many pegs the earlier faces really got, so what may be left counts.
        let most = o.peg_density.most();
        let available = most.min(peg_budget);
        let standard = o.peg_density == PegDensity::Standard;
        let pegs = if !g.is_flat() {
            curved_pegs(o, g, available)
        } else if available == most && !(conformal && standard) {
            peg_layout(g.lo, g.hi, &g.outline, t, o.peg_length.fraction(), o.peg_density, available).0.len()
        } else if conformal || !standard {
            available
        } else {
            peg_points(g.lo, g.hi, d, most).len().min(available)
        };
        peg_budget -= pegs;
        n += maybe(pegs * peg_calls(o));
    }
    n
}

/// Whether a stacked layer's outlines are read from a copy of the part with its supported faces
/// moved, which is only made after the budget check.
fn shifted_outlines(o: &Options, cuts: &RunCuts) -> bool {
    !cuts.by_offset && !cuts.support_geom.is_empty() && o.support_offset.abs() > 0.05
}

/// Host calls between the budget check and the layer: the mold's block, and the copy the outlines
/// are read from (copy, move its faces, size, two calls for its mesh, and two more when it is in a
/// component).
fn before_layer_calls(o: &Options, cuts: &RunCuts) -> Calls {
    sure(1) + if shifted_outlines(o, cuts) { sure(5) + maybe(2) } else { sure(0) }
}

/// Host calls the exact offset layer takes, to the finished silicone body.
fn offset_layer_calls(o: &Options, cuts: &RunCuts) -> Calls {
    let changing = !cuts.support_geom.is_empty() && o.support_offset.abs() > 0.05;
    // The cut, with a join if it splits.
    let mut n = sure(1) + maybe(1);
    if changing && !cuts.conformal() {
        // It is made with a copy: copy, move its faces, remove the copy.
        n += sure(3);
    } else if changing && o.support_offset > 0.05 {
        // Per face: copy, unstitch, thicken, cut (with a join), and the insert's tool.
        n += (sure(4 + usize::from(o.support_insert)) + maybe(1)) * cuts.support_geom.len();
    }
    if adds_rectangles(o) && !cuts.support_geom.is_empty() {
        // The look at the mold before its rectangles.
        n += sure(1);
    }
    if o.method == Method::Auto && !changing {
        // The mold is measured, to tell a wrong offset, when there is a call to spare.
        n += maybe(1);
    }
    // Step, box, then the mold and the part cut from it, each with a measure and a join if it splits.
    n + sure(2) + (sure(1) + maybe(2)) * 2
}

/// Host calls kept back for everything after the silicone layer is grown: cutting it out of the
/// mold, the floor, pour holes and vents, inserts and pegs, splitting, doors, keys, the second
/// parting and framing. Both layer methods' estimates and the outline's slab choice use it, so a
/// cut added to `make` is added here once.
fn outline_tail_reserve(o: &Options, cuts: &RunCuts) -> Calls {
    let mut tail = sure(0);
    if !cuts.by_offset {
        // The mold cut by the layer (with a join if it splits), a step, the layer cut by the part
        // (with a measure and a join), and its rename.
        tail += sure(1) + maybe(1) + sure(1) + sure(1) + maybe(2) + sure(1);
        if o.exposed.is_some() {
            // The box the layer is kept inside, and that intersection with its measure and join.
            tail += sure(2) + maybe(2);
        }
        if shifted_outlines(o, cuts) {
            // The shifted copy is removed.
            tail += sure(1);
        }
        tail += flatten_run_calls(cuts.support_geom);
    }
    if o.floor.is_some() {
        // Slab, join, and a join of its own if the mold was in pieces.
        tail += sure(2) + maybe(1);
    }
    tail += rectangle_calls(o, cuts);
    // The step before the pour hole.
    tail += sure(1) + port_calls(o, cuts);
    tail += insert_calls(o, cuts);
    // The silicone's volume and a step. Then the split, the pieces' sizes and two names, unless the
    // parting is at an exposed face with no floor: that mold can be one piece.
    let halves = o.floor.is_some() || o.exposed.is_none_or(|(axis, _)| axis != o.frame.w);
    tail += sure(2) + sure_if(halves, 4);
    tail += door_calls(cuts.doors);
    if o.keys.is_some() {
        // Step, two probes, and a bump and a socket for each of up to three keys.
        tail += sure_if(halves, 1) + maybe(8);
    }
    if o.lid {
        // Step, plate, lip, colour, and its name if that was taken.
        tail += sure(4) + maybe(1);
    }
    if !matches!(o.second, Second::None) {
        // A step, then per half: size, and unless the plane misses it split, name, colour and size
        // of the new piece. A picked face is looked up first.
        let cut = if o.second_splits == Splits::Both { 2 } else { 1 };
        tail += sure(1) + (sure_if(halves, 1) + maybe(4)) * cut;
        tail += sure(usize::from(matches!(o.second, Second::Face(_))));
    }
    // The halves' and the silicone's colours, hiding the part, laying out, looking for specks and
    // removing them, the last step, and selecting and framing what was made.
    tail += sure(2) + sure_if(halves, 1);
    tail += sure(usize::from(o.hide_part)) + sure_if(halves, usize::from(o.lay_out));
    // A mesh's solid copy is removed.
    tail += sure(usize::from(o.on_mesh));
    tail + sure(1) + maybe(1) + sure(1) + sure(2)
}

/// Host calls the silicone layer may take, with `made` calls behind the budget check: `least` when
/// the rest of the run makes all it can, `most` when it makes only what is certain. The slabs are
/// picked to fit the first, so a run seldom comes near the limit; only a layer over the second is
/// refused. The estimate and the layer itself both use these numbers, so they pick the same slabs.
fn layer_budget(o: &Options, cuts: &RunCuts, made: usize) -> Calls {
    let rest = sure(made) + before_layer_calls(o, cuts) + outline_tail_reserve(o, cuts);
    Calls { least: host::MAX_CALLS.saturating_sub(rest.most), most: host::MAX_CALLS.saturating_sub(rest.least) }
}

/// The points of a smooth layer's sections, unless only denser ones follow the outline.
const RING_POINTS: usize = 96;

/// Split smooth sections into runs for multi-section lofts. A run spans at most `max_span` section
/// gaps (3: four sections per loft); a jump above 6 cells isolates that one gap as its own
/// two-section run. Runs share their boundary section. Gives the runs, the biggest jump and its
/// 1-based section index, and all jumps.
fn smooth_runs(sections: &[(f64, Vec<(f64, f64)>)], cell: f64, max_span: usize) -> (Vec<(usize, usize)>, f64, usize, Vec<f64>) {
    let n = sections.len();
    let mut jumps: Vec<f64> = Vec::with_capacity(n - 1);
    for k in 0..n - 1 {
        let mut far: f64 = 0.0;
        for (p, q) in sections[k].1.iter().zip(&sections[k + 1].1) {
            far = far.max((q.0 - p.0).hypot(q.1 - p.1));
        }
        jumps.push(far);
    }
    let (mut at, mut biggest) = (0usize, 0.0f64);
    for (k, &d) in jumps.iter().enumerate() {
        if d > biggest {
            (at, biggest) = (k, d);
        }
    }
    let big = 6.0 * cell;
    // SolidCraft refuses many lofts through several rings of more points than this (7 of 18 with
    // 384 points in runs of three gaps, none of 20 gap by gap, and none of 160 with 96 points).
    let max_span = if sections[0].1.len() > RING_POINTS { 1 } else { max_span };
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut s = 0usize;
    while s < n - 1 {
        if jumps[s] > big {
            runs.push((s, s + 1));
            s += 1;
            continue;
        }
        let mut e = (s + max_span.max(1)).min(n - 1);
        for k in (s + 1)..e {
            if jumps[k] > big {
                e = k;
                break;
            }
        }
        runs.push((s, e));
        s = e;
    }
    (runs, biggest, at + 1, jumps)
}

/// The host calls the guarded multi-section lofts take: four per section, one per run, one join
/// when there are several runs, and the history clean-up.
fn smooth_cost(tracks: &[outline::Track], cell: f64) -> usize {
    let sections: usize = tracks.iter().map(Vec::len).sum();
    let runs: usize = tracks.iter().map(|t| smooth_runs(t, cell, 3).0.len()).sum();
    lofts_cost(sections, runs)
}

/// The host calls of `runs` lofts through `sections` in all ([`smooth_cost`]).
fn lofts_cost(sections: usize, runs: usize) -> usize {
    4 * sections + runs + usize::from(runs > 1) + 1
}

/// The advice to use the exact offset, left out for a mesh, which it seldom takes.
fn or_offset(o: &Options, advice: &'static str) -> &'static str {
    if o.on_mesh { "" } else { advice }
}

/// An outline layer worked out: see [`outline_layer`].
type Layout = (Vec<outline::Slab>, Option<Vec<outline::Track>>, bool);

/// The slabs of an outline layer; the tracks to loft when a smooth one is asked for and its
/// outlines can be lofted; and whether the steps had to use the wider trace ([`stepped_slabs`]).
/// Refuses `Method::Loft` when they can't.
fn outline_layer(o: &Options, mesh: &Mesh, bounds: &Bounds, calls_left: usize) -> Result<Layout, PluginError> {
    let count = o.outline_density.slabs();
    if !o.outline_smooth && o.method != Method::Loft {
        let (slabs, wider) = stepped_slabs(o, mesh, bounds, count, calls_left);
        return Ok((slabs, None, wider));
    }
    let layers = outline::loft_layers(mesh, bounds, o.silicone, count);
    // Each loop of each slab takes a section of its own: with too many for a run, sampling them all
    // could use up the plugin's fuel before the refusal.
    let least = 4 * layers.slabs.iter().map(|s| s.loops.len()).sum::<usize>();
    if least > host::MAX_CALLS {
        if o.method == Method::Loft {
            return Err(PluginError::Unsupported(format!(
                "the smooth / loft layer needs at least {least} host calls here, more than the 256 a run may make, as the part has many separate branches side by side: {}thicken the layer so they merge, or choose Simplified prism{}",
                if o.outline_density.slabs() > SLABS { "use standard slab density, " } else { "" },
                or_offset(o, ", or Exact offset")
            )));
        }
        return Ok((layers.slabs, None, false));
    }
    let tracks = outline::smooth_tracks(&layers, bounds, RING_POINTS, outline::cell(bounds, o.silicone));
    if tracks.is_none() && o.method == Method::Loft {
        return Err(PluginError::Unsupported(format!(
            "the smooth / loft layer lofts each outline from slab to slab, and here that can't be done within the layer tolerance (a slab's outline is too slender or notched to sample without cutting into the layer, or an outline changes too sharply between slabs): pick Stacked outlines for a stepped layer, or Simplified prism{}",
            or_offset(o, " or Exact offset")
        )));
    }
    Ok((layers.slabs, tracks, false))
}

/// The host calls a stepped outline layout takes: four per loop (step, sketch, line, finish,
/// extrude less the shared step accounting), one per slab, their join, and the history clean-up.
fn stepped_cost(slabs: &[crate::outline::Slab], count: usize) -> usize {
    let loops: usize = slabs.iter().map(|s| s.loops.len()).sum();
    4 * loops + count + usize::from(loops > 1) + 1
}

/// Stepped slabs for an unsmoothed layer: the trimmed [`outline::layer_slabs`] unless their outline
/// loops would need more host calls than `calls_left` allows; then the wider loft-padded
/// [`outline::slabs`] when it needs fewer calls (close-set teeth can merge under the wider
/// padding). The flag is true when the wider trace was picked. If neither fits, the cheaper
/// layout is returned so the refusal reports its count.
fn stepped_slabs(o: &Options, mesh: &Mesh, bounds: &Bounds, count: usize, calls_left: usize) -> (Vec<crate::outline::Slab>, bool) {
    let trimmed = outline::layer_slabs(mesh, bounds, o.silicone, count);
    let trimmed_cost = stepped_cost(&trimmed, count);
    if trimmed_cost <= calls_left {
        return (trimmed, false);
    }
    let wide = outline::slabs(mesh, bounds, o.silicone, count);
    if stepped_cost(&wide, count) < trimmed_cost {
        (wide, true)
    } else {
        (trimmed, false)
    }
}

/// The grown part as a body, by the outline method. Gives the body and whether it was lofted
/// smooth. Smooth: guarded multi-section lofts between the slab sections (short runs of up to four
/// sections, a ring jump over six cells isolated), resampled round the part's middle for convex
/// loops, else round one middle inside them all, each loop's own centroid, or equal arc length
/// round its perimeter; each ring is aligned to the ring below and checked against its raw slab loop (chords
/// and vertices cutting over `CHORD_CELLS` into the raw loop, or a paired jump over 20 cells,
/// reject that sampling), then lightly smoothed when the checks still hold; otherwise the steps
/// are kept. `Method::Loft` refuses
/// before reaching here when the slabs cannot be lofted within that tolerance, and again here as a
/// backstop (including the shifted support copy). Stepped: each slab extruded and joined, at
/// standard or high density. Refuses when it needs more host calls than the rest of the run can
/// leave it (`layer_budget`). `ready` is the layout when the estimate already made it.
fn grown_by_outline(o: &Options, f: Frame, local: &Mesh, bounds: &Bounds, budget: Calls, ready: Option<Layout>) -> Result<(String, bool, bool), PluginError> {
    if !outline::resolution_ok(bounds, o.silicone) {
        return Err(PluginError::Unsupported(format!(
            "this part is too large for the outline grid at a {} mm layer (cells would be about {} mm, over half the layer): thicken the layer{}",
            plan::round(o.silicone),
            plan::round(outline::cell(bounds, o.silicone)),
            or_offset(o, ", or set Silicone layer built by to Exact offset")
        )));
    }
    let count = o.outline_density.slabs();
    let cell = outline::cell(bounds, o.silicone);
    let (slabs, tracks, wider) = match ready {
        Some(layout) => layout,
        None => outline_layer(o, local, bounds, budget.least)?,
    };
    if let Some(tracks) = tracks {
        // Guarded multi-section lofts: a run spans at most three section gaps (four sections); a
        // ring jump above 6 cells isolates that gap as its own two-section run. Each run is one
        // loft, then the runs of all tracks are joined.
        let cost = smooth_cost(&tracks, cell);
        if cost > budget.most {
            let (_, ways) = budget_ways(o, false, !o.support.is_empty());
            return Err(PluginError::Unsupported(format!(
                "the smooth {} outline layer needs about {cost} host calls, leaving too few of the 256 a run may make for the rest of the mold: {ways}",
                o.outline_density.label()
            )));
        }
        let n: usize = tracks.iter().map(Vec::len).sum();
        let mut drawn = 0;
        let mut bands: Vec<String> = Vec::new();
        for track in &tracks {
            let mut ids: Vec<Value> = Vec::with_capacity(track.len());
            for (w, ring) in track {
                step(0.3 + 0.2 * drawn as f32 / n as f32, "Growing the silicone layer")?;
                drawn += 1;
                let reply = run("sketch.create", json!({
                    "plane": {"origin": f.world(0.0, 0.0, *w), "x_dir": f.world(1.0, 0.0, 0.0), "y_dir": f.world(0.0, 1.0, 0.0)},
                    "name": format!("Layer section {drawn}")
                }))?;
                let id = reply["sketch"].clone();
                let points: Vec<[f64; 2]> = ring.iter().map(|&(u, v)| [u, v]).collect();
                run("sketch.line", json!({"points": points, "closed": true}))?;
                run("sketch.finish", json!({}))?;
                ids.push(json!({"sketch": id}));
            }
            for (a, b) in smooth_runs(track, cell, 3).0 {
                let made = run("solid.loft", json!({"sections": &ids[a..=b], "body_name": "Layer"}))?;
                bands.push(host::created(&made, "solid.loft")?);
            }
        }
        let first = bands.first().cloned().ok_or_else(|| PluginError::Trap("the smooth layer made no band".into()))?;
        if bands.len() > 1 {
            let joined = run("solid.combine", json!({"target": first, "tools": &bands[1..], "operation": "join", "touching": "one_body"}))?;
            if joined["created_bodies"].as_array().is_some_and(|b| !b.is_empty()) {
                return Err(PluginError::Unsupported("the smooth layer came out in separate pieces here: choose Stacked outlines without smoothing".into()));
            }
        }
        // The sections' sketches would clutter the design (and a plugin's sketches can't be hidden).
        run("body.remove_history", json!({"body": first}))?;
        return Ok((first, true, false));
    }
    let loops: usize = slabs.iter().map(|s| s.loops.len()).sum();
    let cost = stepped_cost(&slabs, count);
    if cost > budget.most {
        let (_, ways) = budget_ways(o, false, !o.support.is_empty());
        return Err(PluginError::Unsupported(format!(
            "the {} outline layer needs {} slabs ({} loops), about {cost} host calls, leaving too few of the 256 a run may make for the rest of the mold: {ways}",
            o.outline_density.label(),
            count,
            loops
        )));
    }
    let mut bodies: Vec<String> = Vec::new();
    for (k, s) in slabs.iter().enumerate() {
        step(0.3 + 0.2 * k as f32 / slabs.len() as f32, "Growing the silicone layer")?;
        // Each slab but the last runs a little into the next, so they join across a face, not
        // along one; the last ends at the layer's top.
        let extra = if k + 1 < slabs.len() { 0.2 } else { 0.0 };
        for (r, ring) in s.loops.iter().enumerate() {
            let label = if s.loops.len() > 1 { format!("Layer {}-{}", k + 1, r + 1) } else { format!("Layer {}", k + 1) };
            let reply = run("sketch.create", json!({
                "plane": {"origin": f.world(0.0, 0.0, s.w0), "x_dir": f.world(1.0, 0.0, 0.0), "y_dir": f.world(0.0, 1.0, 0.0)},
                "name": label
            }))?;
            let id = reply["sketch"].clone();
            let points: Vec<[f64; 2]> = ring.iter().map(|&(u, v)| [u, v]).collect();
            run("sketch.line", json!({"points": points, "closed": true}))?;
            run("sketch.finish", json!({}))?;
            let made = run("solid.extrude", json!({"sketch": id, "distance": s.w1 - s.w0 + extra, "operation": "new", "body_name": "Layer"}))?;
            bodies.push(host::created(&made, "solid.extrude")?);
        }
    }
    let first = bodies.first().cloned().ok_or_else(|| PluginError::Unsupported("the part has no material to grow a layer round".into()))?;
    if bodies.len() > 1 {
        run("solid.combine", json!({"target": first, "tools": &bodies[1..], "operation": "join", "touching": "one_body"}))?;
    }
    // The slabs' sketches would clutter the design (and a plugin's sketches can't be hidden).
    run("body.remove_history", json!({"body": first}))?;
    Ok((first, false, wider))
}

/// Host calls the prism layer takes for `loops` outlines: a progress step, sketch, line, finish and
/// extrude each, then the history clean-up (and one join when there are several).
fn prism_cost(loops: usize) -> usize {
    5 * loops + 1 + usize::from(loops > 1)
}

/// The grown part as the simplified prism, for `Method::Prism`: the part's shadow across (u, v),
/// grown by the layer thickness, extruded from `silicone` below the part to `silicone` above it.
/// Gives the body and how many outline points it was built from. One piece and a handful of host
/// calls, whatever the part's faces; refuses up front when the host calls would leave too few for
/// the rest of the run.
fn grown_by_prism(o: &Options, f: Frame, bounds: &Bounds, local: &Mesh, budget: Calls) -> Result<(String, usize), PluginError> {
    if !outline::resolution_ok(bounds, o.silicone) {
        return Err(PluginError::Unsupported(format!(
            "this part is too large for the outline grid at a {} mm layer (cells would be about {} mm, over half the layer): thicken the layer{}",
            plan::round(o.silicone),
            plan::round(outline::cell(bounds, o.silicone)),
            or_offset(o, ", or set Silicone layer built by to Exact offset")
        )));
    }
    let loops = outline::prism(local, bounds, o.silicone);
    if loops.is_empty() {
        return Err(PluginError::Unsupported("the part has no material to grow a layer round".into()));
    }
    let cost = prism_cost(loops.len());
    if cost > budget.most {
        return Err(PluginError::Unsupported(format!(
            "the simplified prism layer needs about {cost} host calls, leaving too few of the 256 a run may make for the rest of the mold: turn off features the rest of the mold needs (pegs, doors, keys, lid), pick fewer pieces, or choose Stacked outlines"
        )));
    }
    let (w0, w1) = (bounds.min[2] - o.silicone, bounds.max[2] + o.silicone);
    let mut bodies: Vec<String> = Vec::with_capacity(loops.len());
    for (k, ring) in loops.iter().enumerate() {
        step(0.3 + 0.2 * (k + 1) as f32 / loops.len() as f32, "Growing the silicone layer")?;
        let label = if loops.len() > 1 { format!("Layer prism {}", k + 1) } else { "Layer prism".to_string() };
        let reply = run("sketch.create", json!({
            "plane": {"origin": f.world(0.0, 0.0, w0), "x_dir": f.world(1.0, 0.0, 0.0), "y_dir": f.world(0.0, 1.0, 0.0)},
            "name": label
        }))?;
        let id = reply["sketch"].clone();
        let points: Vec<[f64; 2]> = ring.iter().map(|&(u, v)| [u, v]).collect();
        run("sketch.line", json!({"points": points, "closed": true}))?;
        run("sketch.finish", json!({}))?;
        let made = run("solid.extrude", json!({"sketch": id, "distance": w1 - w0, "operation": "new", "body_name": "Layer"}))?;
        bodies.push(host::created(&made, "solid.extrude")?);
    }
    let first = bodies.first().cloned().ok_or_else(|| PluginError::Unsupported("the part has no material to grow a layer round".into()))?;
    if bodies.len() > 1 {
        run("solid.combine", json!({"target": first, "tools": &bodies[1..], "operation": "join", "touching": "one_body"}))?;
    }
    // The sketch would clutter the design (and a plugin's sketches can't be hidden).
    run("body.remove_history", json!({"body": first}))?;
    let points = loops.iter().map(Vec::len).sum();
    Ok((first, points))
}

/// A body's volume in mm³ and its closed shell count from the kernel, when the host reply reports
/// `kernel.shells` (a missing field is no signal).
fn measure_body(body: &str) -> Result<(f64, Option<u64>), PluginError> {
    let m = run("inspect.measure", json!({"bodies": [body], "summary": true}))?;
    let b = &m["bodies"][0];
    let v = b["volume_mm3"].as_f64().ok_or_else(|| PluginError::Trap(format!("`{body}` could not be measured")))?;
    Ok((v, b["kernel"]["shells"].as_u64()))
}

/// A body's world box, its volume and, when the host reports it, its kernel closed-shell count.
struct BoxAndShells {
    lo: [f64; 3],
    hi: [f64; 3],
    mm3: f64,
    shells: Option<u64>,
}

/// World boxes, volumes and kernel closed-shell counts of each named body, from one `inspect.measure`
/// call. A missing `kernel.shells` field is no signal.
fn boxes_and_shells(bodies: &[&str]) -> Result<Vec<BoxAndShells>, PluginError> {
    let m = run("inspect.measure", json!({"bodies": bodies}))?;
    bodies
        .iter()
        .map(|name| {
            let lost = || PluginError::Trap(format!("`{name}` could not be measured"));
            let b = m["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == *name).ok_or_else(lost)?;
            let lo = host::triple(&b["bbox"]["min"]).ok_or_else(lost)?;
            let hi = host::triple(&b["bbox"]["max"]).ok_or_else(lost)?;
            let mm3 = b["volume_mm3"].as_f64().ok_or_else(lost)?;
            Ok(BoxAndShells { lo, hi, mm3, shells: b["kernel"]["shells"].as_u64() })
        })
        .collect()
}

/// Extra `inspect.classify_points` calls a floor-capped exposed pour side makes: two to probe the
/// automatic spout's ring candidates and score the best bottom discs, one more to score others when
/// none of those passes, one to probe automatic vent candidates (when there are any), and one to
/// verify manual pour/vent points.
fn capped_port_calls(o: &Options) -> Calls {
    let manual = !o.pour_at.is_empty() || !o.vents_at.is_empty();
    let mut n = sure(usize::from(manual));
    if o.pour_at.is_empty() {
        n += sure(2) + maybe(1);
    }
    if o.vents_at.is_empty() && o.vents > 0 {
        n += maybe(1);
    }
    n
}

/// Where a pour hole or vent starts: just inside the silicone layer over `top` (w toward the pour
/// side). Over a supported face the layer is `silicone + support_offset` thick; the hole still
/// reaches the cavity and stays above the part.
fn hole_start(o: &Options, top: f64, supported: bool) -> f64 {
    let layer = if supported { support_layer(o) } else { o.silicone };
    top + layer - INTO_CAVITY.min(0.5 * layer)
}

/// Where a port starts under a floor-capped exposed pour side: 0.5 mm inside the exposed plane
/// (the silicone top sits `EXPOSED_HAIR` short of it), so the hole cuts the floor and opens into
/// the silicone ring beside the part.
fn capped_hole_start(exposed_w: f64) -> f64 {
    exposed_w - 0.5
}

/// A preflight estimate of the host calls a run will make, before any edit: the `made` calls before
/// it, the layer, and what comes before and after the layer. A run whose `least` is over the limit
/// can't fit and is refused with suggestions. One that may or may not fit is made, and
/// `host::limit_calls` ends it with the plugin's own refusal if it doesn't.
///
/// Two things are not in `most`, as they can't be known yet: outlines read from a shifted copy can
/// have more loops than the part's own, and the partings can leave more pieces to size, name
/// and colour.
///
/// Also gives the outline layer worked out here, which takes much of the plugin's fuel to do twice,
/// unless its outlines are to be read from a shifted copy.
fn estimate_run_calls(o: &Options, cuts: &RunCuts, made: usize, local: &Mesh, bounds: &Bounds) -> Result<(Calls, Option<Layout>), PluginError> {
    let mut layout = None;
    let mut est = sure(made) + before_layer_calls(o, cuts) + outline_tail_reserve(o, cuts);
    if cuts.by_offset {
        est += offset_layer_calls(o, cuts);
    } else {
        if !outline::resolution_ok(bounds, o.silicone) {
            return Err(invalid(
                "silicone_wall",
                format!(
                    "this part is too large for the outline grid at a {} mm layer (cells would be about {} mm, over half the layer): thicken the layer{}",
                    plan::round(o.silicone),
                    plan::round(outline::cell(bounds, o.silicone)),
                    or_offset(o, ", or set Silicone layer built by to Exact offset")
                ),
            ));
        }
        let cost = if o.method == Method::Prism {
            let loops = outline::prism(local, bounds, o.silicone);
            if loops.is_empty() {
                return Err(PluginError::Unsupported("the part has no material to grow a layer round".into()));
            }
            sure(prism_cost(loops.len()))
        } else {
            let count = o.outline_density.slabs();
            let want_smooth = o.outline_smooth || o.method == Method::Loft;
            let ready = outline_layer(o, local, bounds, layer_budget(o, cuts, made).least)?;
            let cost = match &ready.1 {
                Some(tracks) => smooth_cost(tracks, outline::cell(bounds, o.silicone)),
                None => stepped_cost(&ready.0, count),
            };
            if shifted_outlines(o, cuts) {
                // Of a copy still to be made only the least is certain: one loop a slab, or one
                // track with a section at each end and where its slabs meet.
                let least = if want_smooth { lofts_cost(count + 1, count.div_ceil(3)) } else { 5 * count + 2 };
                Calls { least: cost.min(least), most: cost }
            } else {
                layout = Some(ready);
                sure(cost)
            }
        };
        est += cost;
    }
    Ok((est, layout))
}

/// The ways a run over the host-call limit can be made to fit, by how its layer is built, and the
/// option they are shown at. Both refusals give them, so an option a layer method does not take is
/// never in its list.
fn budget_ways(o: &Options, by_offset: bool, supported: bool) -> (&'static str, String) {
    let field = match o.method {
        _ if by_offset => "support_faces",
        Method::Prism => "silicone_wall",
        _ => "outline_density",
    };
    let ways = ways_to_save(&Spending {
        method: (!by_offset).then_some(o.method),
        on_mesh: o.on_mesh,
        high_slabs: o.outline_density != OutlineDensity::Standard,
        smooth: o.outline_smooth,
        supported,
        pegs: (supported && o.support_insert && o.pegs).then_some(o.peg_density),
        costly_pegs: o.peg_lock == PegLock::Both || o.peg_anchor == PegRootMode::Stake,
        extras: o.keys.is_some() || o.doors || o.lid,
        // The pieces allowed cost nothing when no door is cut.
        pieces: if o.doors { o.max_pieces } else { 2 },
    });
    (field, ways)
}

/// The refusal of a run that turns out not to fit once it is under way (`host::limit_calls`): the
/// `ways` of the refusal up front, and fewer vents where the run cuts any.
fn late_budget_refusal(o: &Options, ways: &str) -> String {
    let pour = Some(o.pour_from.as_side());
    let pour_open = o.open_top || (o.exposed == pour && o.floor != pour);
    let vents = if !pour_open && (o.vents > 0 || !o.vents_at.is_empty()) { "; or set fewer vents" } else { "" };
    format!("this mold needs too many commands for one run, more than the 256 it may make: {ways}{vents}. Nothing was changed")
}

/// A world box in the pour direction's coordinates.
fn port_box(dir: Direction, u0: f64, u1: f64, v0: f64, v1: f64, w0: f64, w1: f64) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for &(u, v, w) in &[(u0, v0, w0), (u1, v0, w0), (u1, v1, w0), (u0, v1, w0), (u0, v1, w1), (u1, v1, w1), (u1, v0, w1), (u0, v0, w1)] {
        let p = dir.world(u, v, w);
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    (lo, hi)
}

/// Takes one picked face of the part off a copy as its own surface body: (the rest of the part,
/// the face surface).
fn expose_face(part: &str, point: [f64; 3]) -> Result<(String, String), PluginError> {
    let rest = host::copy(part, "Support face source")?;
    let reply = run("surface.unstitch", json!({"body": rest, "faces": [point]}))?;
    let surface = reply["created_bodies"][0]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| PluginError::Trap("surface.unstitch made no face body".into()))?;
    Ok((rest, surface))
}

fn thicken_face(surface: &str, thickness: f64, name: &str) -> Result<String, PluginError> {
    let reply = run("surface.thicken", json!({"bodies": [surface], "thickness": thickness, "body_name": name}))?;
    host::created(&reply, "surface.thicken")
}

/// The part of the base silicone over one face that lies beyond `layer` along the face's normals:
/// the piece that backs thinner silicone, or fills the mold when fused. `reach` must pass the
/// farthest cavity wall from the face. The piece follows the real cavity all round, including
/// bulges the offset round a neighbouring wider face makes.
fn conformal_fill(silicone: &str, surface: &str, layer: f64, reach: f64) -> Result<String, PluginError> {
    let inner = thicken_face(surface, layer, "Support layer tool")?;
    let outer = thicken_face(surface, reach, "Support reach tool")?;
    let piece = host::copy(silicone, "Support fill")?;
    combine_merge(&piece, json!({"target": piece, "tools": [outer], "operation": "intersect"}))?;
    combine_merge(&piece, json!({"target": piece, "tools": [inner], "operation": "cut"}))?;
    Ok(piece)
}

/// Cuts a backing piece out of the silicone. A support that would pinch the silicone into separate
/// bodies is refused (the run rolls back) rather than leaving a mold that cannot be poured.
fn subtract_support(silicone: &str, piece: &str) -> Result<(), PluginError> {
    let reply = run("solid.combine", json!({"target": silicone, "tools": [piece], "operation": "cut", "keep_tools": true}))?;
    if split_reply(&reply) {
        return Err(PluginError::Unsupported(
            "thinner silicone over this face would pinch the silicone into separate pieces: use a smaller offset, pick a less wrapping face, or leave this face at the full layer".into(),
        ));
    }
    Ok(())
}

fn remove_bodies(names: &[String]) -> Result<(), PluginError> {
    if !names.is_empty() {
        run("solid.remove", json!({"bodies": names}))?;
    }
    Ok(())
}

/// The outward normal of a curved face near `point`, from its mesh triangle (winding outward).
fn mesh_outward(mesh: &Mesh, point: [f64; 3], kind: CurveKind, tol: f64) -> Option<[f64; 3]> {
    let mut best: Option<(f64, [f64; 3])> = None;
    for t in &mesh.triangles {
        let ps = t.map(|i| mesh.points[i]);
        let mid = [0, 1, 2].map(|k| (ps[0][k] + ps[1][k] + ps[2][k]) / 3.0);
        let d = (0..3).map(|k| (mid[k] - point[k]).powi(2)).sum::<f64>();
        if best.as_ref().is_some_and(|(b, _)| *b <= d) {
            continue;
        }
        if !ps.iter().all(|&p| kind.near(p, tol + 1e-3)) {
            continue;
        }
        let ab = [0, 1, 2].map(|i| ps[1][i] - ps[0][i]);
        let ac = [0, 1, 2].map(|i| ps[2][i] - ps[0][i]);
        if let Some(n) = unit(cross(ab, ac)) {
            best = Some((d, n));
        }
    }
    best.map(|(_, n)| n)
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let f = o.frame;
    plan::check_wall(o.shell, o.keys, None).map_err(|e| invalid("shell_wall", e))?;
    // Calls made already, when Automatic comes here again after a wrong offset.
    let again = host::calls() > 0;
    let parts = host::parts(&o.body, false)?;
    let before = host::names()?;
    let named = &parts[0];
    step(0.0, "Reading the part")?;
    // A mesh can't be cut with: a copy of it made into a solid is, and is taken away at the end.
    let measured = host::measured(named)?;
    let picked_mesh = mesh_part::find(named, &measured)?;
    let picked_faces = [
        ("support_faces", !o.support.is_empty()),
        ("insert_faces", !o.insert_faces.is_empty()),
        ("parting_face", o.parting_face.is_some()),
        ("second_face", matches!(o.second, Second::Face(_))),
    ];
    if picked_mesh.is_some() && let Some((field, _)) = picked_faces.iter().find(|f| f.1) {
        return Err(invalid(
            field,
            format!("`{named}` is a mesh, which has no faces to pick: clear the picked faces, or make it a solid first with Convert Mesh and pick that"),
        ));
    }
    let o = &Options { on_mesh: picked_mesh.is_some(), ..o.clone() };
    let (solid, mesh, (min, max, part_mm3)) = match &picked_mesh {
        Some(m) => {
            let (copy, mesh) = mesh_part::solid_copy(m, "Mesh as a solid")?;
            let solid = host::measured(&copy)?;
            // Every facet that isn't flat with its neighbours is a face of the copy.
            let faces = solid["faces"].as_u64().unwrap_or(0) as usize;
            if o.method == Method::Offset && faces > AUTO_OFFSET_MAX_FACES {
                return Err(invalid(
                    "shell_method",
                    format!("`{named}` is a mesh, and as a solid it has {faces} faces: Exact offset takes {AUTO_OFFSET_MAX_FACES} at most on a mesh. Set Silicone layer built by to Automatic or Stacked outlines"),
                ));
            }
            let size = host::solid_box_of(&copy, &solid)?;
            (copy, mesh, size)
        }
        None => {
            let size = host::solid_box_of(named, &measured)?;
            (named.clone(), host::part_mesh(named, size.0, size.1)?, size)
        }
    };
    let part = &solid;
    let solids = mesh.solid_pieces();
    if solids > 1 {
        return Err(invalid(
            "body",
            format!(
                "`{named}` is one body with {solids} separate solids; a silicone mold needs one connected part: join them into one solid, or split the body and make one mold for each"
            ),
        ));
    }

    // The part in the pull's frame.
    let (a, b) = (f.local(min), f.local(max));
    let bounds = Bounds { min: [0, 1, 2].map(|i| a[i].min(b[i])), max: [0, 1, 2].map(|i| a[i].max(b[i])) };
    step(0.15, "Finding the parting plane")?;
    let local = mesh.local(f);
    let survey = Survey::new(&local, bounds, GRID);
    let parting = casting::flat_height(o.parting, &o.parting_face, f, &survey)?;
    let undercuts = survey.undercuts(|_, _| parting);
    let centre = [0, 1, 2].map(|i| (min[i] + max[i]) / 2.0);

    // A floor on the pull axis: when the parting is at the exposed face, the floor splits off as
    // a base plate and carries the registration keys; check it is thick enough for them first.
    if let (Some((fa, fs)), Some((d, clearance))) = (o.floor, o.keys) {
        let splits_off = fa == f.w && if fs < 0.0 { parting <= min[fa] + 0.5 } else { parting >= max[fa] - 0.5 };
        if splits_off {
            let need = d / 2.0 + clearance + 0.3;
            if o.floor_thickness < need {
                return Err(invalid(
                    "floor_thickness",
                    format!(
                        "the floor splits off as a base plate at the parting and carries the alignment keys: make it at least {} mm thick for {} mm keys, or turn Keys off",
                        plan::round(need),
                        plan::round(d)
                    ),
                ));
            }
        }
    }

    step(0.3, "Making the mold")?;
    let by_offset = if o.method == Method::Auto && picked_mesh.is_some() { false } else { offset_will_work(o, part, &mesh)? };
    let by_prism = o.method == Method::Prism;
    if by_prism && (!o.support.is_empty() || !o.insert_faces.is_empty()) {
        return Err(PluginError::Unsupported(
            "the simplified prism layer does not take picked support or insert faces: set Silicone layer built by to Automatic, Exact offset, Stacked outlines or Smooth / loft, or clear Faces needing solid support and Faces to free with an insert".into(),
        ));
    }
    let list: Vec<Value> = if o.support.is_empty() && o.insert_faces.is_empty() {
        Vec::new()
    } else {
        run("model.faces", json!({"body": part}))?["faces"].as_array().cloned().unwrap_or_default()
    };
    let support_idx = pick_indices(&o.support, &list, "support_faces")?;
    let insert_idx = pick_indices(&o.insert_faces, &list, "insert_faces")?;
    // Curved supported faces are backed and shaped by tools that follow the face; flat ones keep
    // the original square-cut slab. Check the method and face count before any edit.
    let thickness_changes = !support_idx.is_empty() && o.support_offset.abs() > 0.05;
    let mut support_geom = support_geoms(&list, &support_idx, &mesh, centre)?;
    if !o.support_insert && o.support_footprint == SupportFootprint::Plate && !support_idx.is_empty() && support_geom.iter().all(|g| !g.is_flat()) {
        return Err(invalid(
            "support_footprint",
            "without a backing insert, Rectangular needs a flat supported face: pick a flat face, or set Reinforcement footprint to Tight, which follows a curved one",
        ));
    }
    check_support_sides(o, &support_geom, min, max)?;
    let flattens_support = outline_flattens_support(o, &support_idx, by_offset);
    if flattens_support {
        let mut work = keepout::Work::new(keepout::Work::PER_RUN);
        for (k, g) in support_geom.iter_mut().enumerate() {
            let label = format!("supported face {}", k + 1);
            g.flatten = flatten_footprint(o, &mesh, g, &label, &mut work)?;
        }
    }
    let inserts = insert_idx.len() + if o.support_insert { support_idx.len() } else { 0 };
    let door_cuts = door_regions(o, &survey, &undercuts, inserts);
    let probes = backing_probes(o, &mesh, &list, &support_idx, &support_geom);
    let cuts = RunCuts {
        support_geom: &support_geom,
        placed: insert_idx.len(),
        doors: door_cuts.as_ref().map(|(_, regions)| regions.len()),
        probed: probes.iter().flatten().count(),
        by_offset,
    };
    let made_before = host::calls();
    let (estimate, layout) = estimate_run_calls(o, &cuts, made_before, &local, &bounds)?;
    let (field, ways) = budget_ways(o, by_offset, !support_idx.is_empty());
    let after_wrong_offset = || {
        invalid(
            "shell_method",
            format!("SolidCraft's offset of `{named}` came out wrong, and too few of the 256 host calls a run may make are left to build the layer another way: set Silicone layer built by to Stacked outlines"),
        )
    };
    if estimate.least > host::MAX_CALLS {
        if again {
            return Err(after_wrong_offset());
        }
        return Err(invalid(
            field,
            format!(
                "this run needs about {} host calls, more than the 256 it may make: {ways}",
                estimate.least
            ),
        ));
    }
    // What is left turns on the geometry: a run that turns out not to fit says so itself.
    host::limit_calls(if again { after_wrong_offset() } else { invalid(field, late_budget_refusal(o, &ways)) });
    let curved_support = support_geom.iter().any(|g| !g.is_flat());
    let rectangles = adds_rectangles(o) && !support_idx.is_empty();
    let conformal = by_offset && curved_support && !support_idx.is_empty();
    if !by_offset && curved_support && (thickness_changes || o.support_insert) {
        return Err(PluginError::Unsupported(
            "solid support for a curved face needs the exact offset layer: set Silicone layer built by to Exact offset, or pick flat faces for Stacked outlines or Smooth / loft (Simplified prism takes no picked support faces)".into(),
        ));
    }
    if conformal && (thickness_changes || o.support_insert) && support_idx.len() >= list.len() {
        return Err(invalid("support_faces", "leave some faces unpicked: those get the full layer"));
    }
    if conformal && o.support_insert && o.pegs {
        for (k, &idx) in support_idx.iter().enumerate() {
            if !support_geom[k].is_flat() && curve_kind(&list[idx]).is_none() {
                let ty = list[idx]["surface_type"].as_str().unwrap_or("free-form");
                return Err(invalid(
                    "support_faces",
                    format!("face {idx} is a {ty} surface, where retention pegs cannot be placed reliably: turn Retention pegs off to follow it with the backing insert, or pick a flat, cylinder, cone, sphere or torus face"),
                ));
            }
        }
    }
    let plate_style = o.support_style == SupportStyle::Plate;
    if plate_style && o.support_insert && !support_idx.is_empty() {
        let need = o.support_depth + o.door_gap + 0.5;
        let available = o.shell - o.support_offset.max(0.0);
        if need > available + 1e-9 {
            let most = (available - o.door_gap - 0.5).max(0.0);
            return Err(invalid(
                "support_depth",
                format!(
                    "a {} mm support plate and its pocket do not fit in the wall behind the supported face (about {} mm left of the {} mm mold wall with a {} mm support offset): set Support plate depth to {} mm or less, or thicken the mold wall",
                    plan::round(o.support_depth),
                    plan::round(available.max(0.0)),
                    plan::round(o.shell),
                    plan::round(o.support_offset),
                    plan::round(most)
                ),
            ));
        }
    }
    let extent_uv = if by_offset { o.silicone } else { outline::extent(&bounds, o.silicone) };
    let extent = |i: usize| if i == f.w { o.silicone } else { extent_uv };

    // The block, in world coordinates: the layer all round, then the wall. With an open pour side
    // the walls stand 2 mm above the silicone's fill line there.
    let mut wmin = [0, 1, 2].map(|i| min[i] - extent(i) - o.shell);
    let mut wmax = [0, 1, 2].map(|i| max[i] + extent(i) + o.shell);
    let dir = o.pour_from;
    let pour = dir.as_side();
    let part_port = dir.local_mesh(&mesh);
    let part_port_bounds = ports::port_bounds(dir, &[(min, max)]);
    let fill_w = part_port_bounds.max[2] + o.silicone;
    if o.open_top {
        // The walls stand 2 mm above the layer's outermost reach along the pour side, while the
        // opening starts at the nominal fill line (`max + silicone`): on a side pour the outline
        // layer's grid padding reaches further than `silicone`, and starting the opening at that
        // padding would leave a roof of mold over the silicone.
        let outer = dir.world(0.0, 0.0, part_port_bounds.max[2] + extent(dir.axis) + 2.0);
        if dir.sign > 0.0 {
            wmax[dir.axis] = outer[dir.axis];
        } else {
            wmin[dir.axis] = outer[dir.axis];
        }
    }
    // The silicone's own box stops a hair inside an exposed face, so the part's face and the box's
    // never lie on each other (that fails booleans); the mold's block ends at the face itself.
    let (mut sil_min, mut sil_max) = (wmin, wmax);
    if let Some((ea, es)) = o.exposed {
        if es < 0.0 {
            wmin[ea] = min[ea];
            sil_min[ea] = min[ea] + EXPOSED_HAIR;
        } else {
            wmax[ea] = max[ea];
            sil_max[ea] = max[ea] - EXPOSED_HAIR;
        }
    }
    if plate_style && o.support_insert && !support_idx.is_empty() {
        let need = o.support_depth + o.door_gap + 0.5;
        for g in &support_geom {
            let Some(fp) = g.fp.as_ref() else { continue };
            let plane = fp.along(fp.c, support_layer(o));
            let mut far = f64::NEG_INFINITY;
            for k in 0..8 {
                let corner = [0, 1, 2].map(|i| if k >> i & 1 == 0 { wmin[i] } else { wmax[i] });
                far = far.max(dot([0, 1, 2].map(|i| corner[i] - plane[i]), fp.n));
            }
            if far + 1e-9 < need {
                let most = (far - o.door_gap - 0.5).max(0.0);
                return Err(invalid(
                    "support_depth",
                    format!(
                        "a {} mm support plate and its pocket need about {} mm of mold behind the supported face, but only {} mm is there: set Support plate depth to {} mm or less, or thicken the mold wall",
                        plan::round(o.support_depth),
                        plan::round(need),
                        plan::round(far.max(0.0)),
                        plan::round(most)
                    ),
                ));
            }
        }
    }
    let mut notes: Vec<String> = Vec::new();
    if rectangles {
        let t = support_layer(o);
        for (k, (g, &idx)) in support_geom.iter().zip(&support_idx).enumerate() {
            let Some(fp) = g.fp.as_ref() else { continue };
            let refuse = |why: String| Err(invalid("support_footprint", format!("the rectangle round supported face {idx}, with {} mm of silicone, would {why}", plan::round(t))));
            if g.outline.is_empty() {
                return Err(invalid("support_footprint", format!("the outline of supported face {idx} could not be read, so it has no rectangle: set Reinforcement footprint to Tight")));
            }
            if let Some((axis, sign)) = o.exposed {
                let side = if sign < 0.0 { wmin[axis] } else { wmax[axis] };
                if fp.n[axis] * sign > 0.999 && (fp.c[axis] - side) * sign > -0.01 {
                    return Err(invalid("support_footprint", format!("supported face {idx} lies on the exposed side, which has no silicone to add to: pick another face, or another Exposed face")));
                }
            }
            let (wall, side) = rectangle_wall(g, fp, t, wmin, wmax, o.exposed);
            if wall < LEAST_WALL - 1e-6 {
                let what = if wall < 0.0 { "reach out of the mold".to_string() } else { format!("leave only {} mm of mold round it (at least {} mm is needed)", plan::round(wall), plan::round(LEAST_WALL)) };
                let way = if o.open_top && side == pour { "close the mold's top" } else { "lower Change in silicone over supported faces" };
                return refuse(format!("{what}: set Reinforcement footprint to Tight, or {way}"));
            }
            let under = under_rectangle(&support_geom, k, &mesh, o.silicone, t);
            if let Some(m) = under.covers {
                return refuse(format!("also thicken the silicone over supported face {}, which lies lower: set Reinforcement footprint to Tight, or leave one of the two unpicked", support_idx[m]));
            }
            if under.overhangs {
                notes.push(format!(
                    "the rectangle round supported face {idx} reaches past the part, with rigid mold under its edge: the silicone must flex there to let the mold go. Set Reinforcement footprint to Tight if it holds too fast"
                ));
            }
            // The stacked outlines fill narrow gaps themselves, so a blade there is not one to warn of.
            if let Some(thin) = under.thin.filter(|x| x.is_finite() || by_offset) {
                let what = if thin.is_finite() { format!("about {} mm thick", plan::round(thin)) } else { "standing as a thin upright blade".into() };
                notes.push(format!(
                    "under the rectangle round supported face {idx}, some of the mold is thin ({what}; under {} mm may not print, or may snap): set Reinforcement footprint to Tight, or thicken Silicone layer to fill the gap",
                    plan::round(LEAST_WALL)
                ));
            }
        }
        if curved_support {
            notes.push("Rectangular is for flat faces: the extra silicone over the curved ones follows the face, and is thicker where a rectangle covers one".into());
        }
    } else if !o.support_insert && o.support_footprint == SupportFootprint::Plate && !support_idx.is_empty() {
        notes.push("Rectangular changed nothing: without a backing insert it needs Change in silicone over supported faces above 0.05 mm".into());
    }
    // How the pour side is closed, and the holes picked for it. A floor caps it; it is open when the
    // top is, or when it is the exposed face with no floor there.
    let capped = o.floor == Some(pour);
    let exposed_on_pour = o.exposed == Some(pour) && !capped;
    let pour_open = o.open_top || exposed_on_pour;
    let pour_world = ports::resolve_picks(&o.pour_at, "pour_at")?;
    let vent_world = ports::resolve_picks(&o.vents_at, "vents_at")?;
    if !pour_open && !capped && matches!(o.port_end, End::Through { .. }) {
        let (mut lo, mut hi) = (wmin, wmax);
        if let Some((fa, fs)) = o.floor {
            if fs < 0.0 {
                lo[fa] -= o.floor_thickness;
            } else {
                hi[fa] += o.floor_thickness;
            }
        }
        check_picked_through(o, &ports::port_bounds(dir, &[(lo, hi)]), &pour_world, &vent_world)?;
    }
    let mold = host::block(wmin, wmax, "Mold")?;
    // Set once a cut leaves the mold in separate lumps: its shells then no longer count hollows.
    let mut mold_lumps = false;
    // Whether cutting the layer left part of the mold apart from the rest, in a hollow of the part.
    let mut loose = false;
    let silicone;
    let mut silicone_split = SiliconeSplit::default();
    let regions = ring::Regions::new(&mesh, o.exposed);
    // Where the note about separate pieces of silicone is, to add which of them have no holes.
    let mut split_note: Option<usize> = None;
    let mut rectangle_check = LooseCheck { support_geom: &support_geom, support: support_layer(o), wmin, wmax, exposed: o.exposed, floor: o.floor.is_some(), whole: true };
    let mut outline_smoothed = false;
    let mut outline_wider = false;
    let mut prism_points = 0usize;
    // Temporary face surfaces and tools used by the conformal support path, removed before the
    // run finishes; insert tools already thickened for the thicker-silicone case.
    let mut support_temps: Vec<String> = Vec::new();
    let mut conformal_tools: Vec<Option<String>> = vec![None; support_geom.len()];
    if by_offset {
        if thickness_changes && !conformal {
            loose |= cut_with_support(o, &mold, &mut mold_lumps, part, &list, &support_idx)?;
        } else {
            loose |= mold_combine(&mold, &mut mold_lumps, json!({"target": mold, "tools": [part], "operation": "cut", "keep_tools": true, "offset": o.silicone, "offset_edges": "round"}))?;
            if conformal && thickness_changes && o.support_offset > 0.05 {
                // Thicker silicone over picked faces: cut each face's cap out to the support layer.
                for k in 0..support_idx.len() {
                    let pt = host::triple(&list[support_idx[k]]["point"])
                        .ok_or_else(|| PluginError::Trap("supported face has no point".into()))?;
                    let (rest, surface) = expose_face(part, pt)?;
                    support_temps.push(rest);
                    support_temps.push(surface.clone());
                    let cap = thicken_face(&surface, support_layer(o), "Support cap")?;
                    loose |= mold_combine(&mold, &mut mold_lumps, json!({"target": mold, "tools": [cap], "operation": "cut"}))?;
                    if o.support_insert {
                        let tool = thicken_face(&surface, support_layer(o) + o.support_depth, "Support insert tool")?;
                        conformal_tools[k] = Some(tool);
                    }
                }
            }
        }
        if rectangles {
            // The block's outside, and the cavity closed inside it unless a side is exposed: any more
            // shells are lumps the layer leaves without a rectangle too.
            let before = &boxes_and_shells(&[&mold])?[0];
            // Now, as a rectangle's silicone would hide that there is hardly any round the part.
            let block: f64 = (0..3).map(|i| wmax[i] - wmin[i]).product();
            check_offset_layer(o, named, block - before.mm3 - part_mm3, part_mm3, o.silicone)?;
            rectangle_check.whole = before.shells.is_none_or(|n| n <= normal_silicone_shells(o.exposed.is_some()));
            support_rectangles(o, f, &support_geom, |prism| {
                loose |= mold_combine(&mold, &mut mold_lumps, json!({"target": mold, "tools": prism, "operation": "cut"}))?;
                Ok(())
            })?;
        }
        // A wrong offset is found here, while another layer can still be built. A run that may need its
        // last call for the mold itself leaves it to the check of the finished silicone.
        if o.method == Method::Auto && !thickness_changes && estimate.most <= host::MAX_CALLS {
            let block: f64 = (0..3).map(|i| wmax[i] - wmin[i]).product();
            if block - measure_body(&mold)?.0 - part_mm3 < 0.1 * offset_guard::least_layer(part_mm3, o.silicone) {
                run("solid.remove", json!({"bodies": [mold]}))?;
                let mut made = make(&Options { method: Method::Outline, ..o.clone() })?;
                if let Some(notes) = made["notes"].as_array_mut() {
                    notes.push(json!("SolidCraft's offset of this part came out wrong, so the layer is built from stacked outlines"));
                }
                return Ok(made);
            }
        }
        // The silicone: what the cavity holds beside the part.
        step(0.5, "Working out the silicone")?;
        silicone = host::block(sil_min, sil_max, "Silicone")?;
        silicone_split.cut(&silicone, json!({"target": silicone, "tools": [mold], "operation": "cut", "keep_tools": true}), &regions)?;
        silicone_split.cut(&silicone, json!({"target": silicone, "tools": [part], "operation": "cut", "keep_tools": true}), &regions)?;
    } else {
        let budget = layer_budget(o, &cuts, made_before);
        let grown = if thickness_changes {
            if support_idx.len() >= list.len() {
                return Err(invalid("support_faces", "leave some faces unpicked: those get the full layer"));
            }
            // The stacked outlines grow from the mesh: shift the picked faces on a copy first, so
            // the outline over them sits at the support thickness.
            let points = support_face_points(&list, &support_idx)?;
            let tool = host::copy(part, "Support tool")?;
            run("solid.offset_face", json!({"body": tool, "faces": points, "distance": o.support_offset}))?;
            let (tmin, tmax, _) = host::solid_box(&tool)?;
            let tmesh = host::part_mesh(&tool, tmin, tmax)?;
            let tloc = tmesh.local(f);
            let (ta, tb) = (f.local(tmin), f.local(tmax));
            let tbounds = Bounds { min: [0, 1, 2].map(|i| ta[i].min(tb[i])), max: [0, 1, 2].map(|i| ta[i].max(tb[i])) };
            let (g, smooth, wider) = grown_by_outline(o, f, &tloc, &tbounds, budget, None)?;
            run("solid.remove", json!({"bodies": [tool]}))?;
            outline_smoothed = smooth;
            outline_wider = wider;
            g
        } else if by_prism {
            let (g, points) = grown_by_prism(o, f, &bounds, &local, budget)?;
            prism_points = points;
            g
        } else {
            let (g, smooth, wider) = grown_by_outline(o, f, &local, &bounds, budget, layout)?;
            outline_smoothed = smooth;
            outline_wider = wider;
            g
        };
        if !by_prism && outline_wider {
            notes.push("the trimmed stepped layer needs too many host calls here: built with the wider padding, which takes more silicone".into());
        }
        if !by_prism && (o.outline_smooth || o.method == Method::Loft) && !outline_smoothed {
            notes.push("the outline layer could not be lofted smooth (a slab's outline is too slender or notched to sample without cutting into the layer, or an outline changes too sharply between slabs): built as steps instead".into());
        }
        if by_prism {
            notes.push("simplified prism layer: grown from the part's shadow across the pull, so it keeps the layer thickness at the widest silhouette and uses more silicone where the part narrows or is hollow".into());
        }
        // Supported flat faces: make the layer over each face a true flat contact plane at the
        // requested support thickness, so the backing insert is a clean prism in full contact with
        // the silicone over its footprint instead of a stair-notched piece cut by the slab steps.
        let flattened = if flattens_support {
            flatten_support_faces(o, f, &support_geom, wmin, wmax, &grown)?
        } else {
            false
        };
        if rectangles {
            support_rectangles(o, f, &support_geom, |prism| combine_merge(&grown, json!({"target": grown, "tools": prism, "operation": "join"})).map(|_| ()))?;
        }
        loose |= mold_combine(&mold, &mut mold_lumps, json!({"target": mold, "tools": [grown], "operation": "cut", "keep_tools": true}))?;
        if flattened {
            // Trimming the layer to the contact plane can shave part of the part volume from the
            // grown body; cut that from the mold again so the cavity still clears the whole part.
            loose |= mold_combine(&mold, &mut mold_lumps, json!({"target": mold, "tools": [part], "operation": "cut", "keep_tools": true}))?;
        }
        step(0.5, "Working out the silicone")?;
        if o.exposed.is_some() {
            // The grown part reaches past the exposed face: keep what is inside the block.
            let clip = host::block(sil_min, sil_max, "Silicone clip")?;
            silicone_split.cut(&grown, json!({"target": grown, "tools": [clip], "operation": "intersect"}), &regions)?;
        }
        silicone_split.cut(&grown, json!({"target": grown, "tools": [part], "operation": "cut", "keep_tools": true}), &regions)?;
        silicone = host::rename(&grown, "Silicone")?;
    }
    if let Some(note) = silicone_split.note() {
        split_note = Some(notes.len());
        notes.push(note);
    }
    // A fused floor over the exposed face: a plain slab under the silicone's exposed surface, joined
    // to the mold (the parting cuts it along with the mold, so a parting at the face splits it off
    // as a base plate carrying the registration keys). The silicone is untouched: its exposed face
    // stays flush with the part's.
    if let Some((fa, fs)) = o.floor {
        let mut flo = wmin;
        let mut fhi = wmax;
        if fs < 0.0 {
            flo[fa] = min[fa] - o.floor_thickness;
            fhi[fa] = min[fa];
        } else {
            flo[fa] = max[fa];
            fhi[fa] = max[fa] + o.floor_thickness;
        }
        let slab = host::block(flo, fhi, "Floor")?;
        mold_combine(&mold, &mut mold_lumps, json!({"target": mold, "tools": [slab], "operation": "join"}))?;
        for i in 0..3 {
            wmin[i] = wmin[i].min(flo[i]);
            wmax[i] = wmax[i].max(fhi[i]);
        }
    }

    // The mold block and the silicone's inner box in the pull frame, used for port keep-out and
    // the key wall checks.
    let (ba, bb) = (f.local(wmin), f.local(wmax));
    let blk = Bounds {
        min: [0, 1, 2].map(|i| ba[i].min(bb[i])),
        max: [0, 1, 2].map(|i| ba[i].max(bb[i])),
    };
    let inner = Bounds {
        min: [bounds.min[0] - extent_uv, bounds.min[1] - extent_uv, bounds.min[2] - o.silicone],
        max: [bounds.max[0] + extent_uv, bounds.max[1] + extent_uv, bounds.max[2] + o.silicone],
    };
    // With a face exposed along the pull, no floor, and the parting at (or past) that face, one
    // half would be empty: the mold is a single piece, open on that side. With a floor the floor
    // itself is the piece beyond the parting (a base plate when the parting is at the face).
    let at_face = o.floor.is_none()
        && o.exposed.is_some_and(|(ea, es)| ea == f.w && if es < 0.0 { parting <= bounds.min[2] + 0.5 } else { parting >= bounds.max[2] - 0.5 });

    // Insert areas and registration-key places, when automatic ports must keep clear of them.
    let mut insert_rects: Vec<([f64; 2], [f64; 2])> = Vec::new();
    if o.ports_clear_inserts {
        if o.support_insert {
            for g in &support_geom {
                if let Some(fp) = g.fp.as_ref() {
                    let (lo, hi) = support_slab_box(o, fp, g.lo, g.hi, wmin, wmax);
                    insert_rects.push(uv_rect(dir, lo, hi));
                }
            }
        }
        for &idx in &insert_idx {
            let face = &list[idx];
            let (ia, is) = match o.insert_direction {
                Some(d) => d,
                None => axis_of(outward(face, centre)),
            };
            let (lo, hi) = placed_insert_box(&mesh, face, centre, ia, is, o.silicone, extent_uv, o.door_gap, wmin, wmax);
            insert_rects.push(uv_rect(dir, lo, hi));
        }
    }
    // The keys' footprints, each with how far the key reaches along the pour.
    let mut key_boxes: Vec<(([f64; 2], [f64; 2]), f64)> = Vec::new();
    if let Some((d, clearance)) = o.keys
        && !at_face
    {
        let key_margin = d / 2.0 + clearance + 0.3;
        for (u, v) in plan::key_candidates(&inner, o.shell) {
            if u < blk.min[0] + key_margin || u > blk.max[0] - key_margin || v < blk.min[1] + key_margin || v > blk.max[1] - key_margin {
                continue;
            }
            let c = f.world(u, v, parting);
            let reach = d / 2.0 + clearance + 0.5;
            let lo = [0, 1, 2].map(|i| c[i] - reach);
            let hi = [0, 1, 2].map(|i| c[i] + reach);
            key_boxes.push((uv_rect(dir, lo, hi), dir.local(lo)[2].max(dir.local(hi)[2])));
        }
    }
    let key_rects: Vec<([f64; 2], [f64; 2])> = key_boxes.iter().map(|k| k.0).collect();

    // The separate pieces of silicone, when the part cuts the layer apart, and the region round the
    // part, which a capped side's automatic pour hole opens into. On any other side the holes are
    // over the part's high points, so always in that piece.
    let pieces = silicone_split.placed();
    let apart = silicone_split.split && silicone_split.sizeable().count() != 1 && regions.count() > 1;
    let region_map = apart.then(|| ring::RegionMap::new(&part_port, &regions));
    let main_piece = region_map.as_ref().and_then(|map| Some((map, regions.main(pieces.as_deref())?)));
    let mut drilled: Vec<DrilledHole> = Vec::new();
    // Whether a picked vent fits over each region beside the pour hole.
    let mut vent_fits = vec![false; regions.count()];

    // Pouring: from `pour_from` (world +Z by default). The side is open when the top is open or the
    // pour side is the exposed face (with no floor capping it); then there is no pour hole or
    // vents. Otherwise the pour hole and vents are cut through the mother mold: manual points
    // replace the automatic selection in their own kind, and both go through the shared
    // `ports::cut_port`.
    step(0.6, "Cutting the pour hole and vents")?;
    let mut spout = Value::Null;
    let mut vents = 0usize;
    let block_top_w = if dir.sign > 0.0 { wmax[dir.axis] } else { -wmin[dir.axis] };
    if exposed_on_pour {
        notes.push(format!("poured through the exposed {} face: no pour hole or vents", dir.label()));
    }
    if o.open_top && !exposed_on_pour {
        // The opening: everything above the fill line within the part's footprint and layer, out
        // past the wall on the pour side.
        let u_idx = dir.u_axis();
        let v_idx = dir.v_axis();
        let u0 = min[u_idx] - extent(u_idx);
        let u1 = max[u_idx] + extent(u_idx);
        let v0 = min[v_idx] - extent(v_idx);
        let v1 = max[v_idx] + extent(v_idx);
        let (lo, hi) = port_box(dir, u0, u1, v0, v1, fill_w, block_top_w + 1.0);
        let opening = host::block(lo, hi, "Opening")?;
        mold_combine(&mold, &mut mold_lumps, json!({"target": mold, "tools": [opening], "operation": "cut"}))?;
    }
    let manual_pours = ports::picked_columns(&pour_world, dir);
    let manual_vents = ports::picked_columns(&vent_world, dir);
    if pour_open {
        if !manual_pours.is_empty() || !manual_vents.is_empty() {
            notes.push("the pour side is open: manual pour and vent points were not used".into());
        }
    } else {
        // Two picked holes that run into each other are one opening.
        let picked: Vec<[f64; 3]> = pour_world.iter().chain(&vent_world).copied().collect();
        let holes: Vec<((f64, f64), f64)> =
            manual_pours.iter().map(|&at| (at, o.pour / 2.0)).chain(manual_vents.iter().map(|&at| (at, o.vent_diameter / 2.0))).collect();
        if let Some((i, j, least)) = holes_that_meet(&holes) {
            let first = if i < manual_pours.len() { "the pour point" } else { "the vent point" };
            return Err(invalid(
                "vents_at",
                format!(
                    "{first} {} and the vent point {} would open into one hole: seen from the {} side their centres must be at least {} mm apart; move one of them, or take it away",
                    point_words(picked[i]),
                    point_words(picked[j]),
                    dir.label(),
                    plan::round(least)
                ),
            ));
        }
        let off_vents = |at: (f64, f64)| away_from(&manual_vents, at, pour_to_vent(o.pour, o.vent_diameter));
        // An automatic pour hole with no place left but in or beside a picked vent.
        let vents_in_the_way = |place: &str| {
            invalid(
                "vents_at",
                format!(
                    "{place} is at least {} mm from every picked vent, which the {} mm pour hole's funnel needs to leave the vents open: move the vent points, pick a point for Pour spout at, or set a smaller Pour hole diameter",
                    plan::round(pour_to_vent(o.pour, o.vent_diameter)),
                    plan::round(o.pour)
                ),
            )
        };
        let target_boxes = host::boxes(&[mold.as_str()])?;
        let target_port = ports::port_bounds(dir, &target_boxes);
        let thinner = thickness_changes && o.support_offset < -0.05;
        let sv = Survey::new(&part_port, part_port_bounds, POUR_GRID);
        let tops = sv.tops();
        let middle = (sv.grid.bounds.mid(0), sv.grid.bounds.mid(1));
        let clear = |at: (f64, f64), d: f64| clear_of(&insert_rects, at, d / 2.0 + 1.5) && clear_of(&key_rects, at, d / 2.0 + 1.5);
        let columns = Columns::new(&part_port);
        let top_at = |(x, y): (f64, f64)| columns.runs(x, y).last().map(|r| r.1);
        let manual_spout = manual_pours.first().copied();
        let spacing = (o.pour / 2.0 + o.vent_diameter / 2.0 + 3.0).max(o.vent_diameter + 3.0);
        if capped {
            // The exposed pour side is capped by a floor: the part's face is exposed there, so the
            // silicone touches that side only in a ring beside the part. Verify ring points against
            // the silicone body just below the exposed plane and open the hole there.
            let exposed_w = part_port_bounds.max[2];
            let w_probe = exposed_w - 0.25;
            let start_w = capped_hole_start(exposed_w);
            let block_port = ports::port_bounds(dir, &[(wmin, wmax)]);
            // Read from the part only when a hole's opening has to be estimated.
            let layer_map = std::cell::OnceCell::new();
            let layer_map = || {
                layer_map.get_or_init(|| {
                    if !thickness_changes {
                        return ring::LayerMap::new(&columns, &columns, &part_port_bounds, w_probe, o.silicone);
                    }
                    let patches: Vec<Vec<usize>> = support_idx
                        .iter()
                        .filter_map(|&i| curved_patch(&mesh, list.len(), &list[i], host::triple(&list[i]["point"])?))
                        .map(|(_, _, patch)| patch)
                        .collect();
                    let moved = dir.local_mesh(&with_faces_moved(&mesh, &patches, o.support_offset));
                    let (lo, hi) = moved.bounds();
                    ring::LayerMap::new(&columns, &Columns::new(&moved), &Bounds { min: lo, max: hi }, w_probe, o.silicone)
                })
            };
            let region_at = |(u, v): (f64, f64)| main_piece.and_then(|(map, _)| map.at([u, v, w_probe], f64::INFINITY));
            // Whether a point beside the part is in the piece the pour hole is meant for.
            let in_main = |p: (f64, f64)| main_piece.is_none_or(|(_, main)| region_at(p) == Some(main));
            let ring_all = ring::ring_candidates(&sv, &tops, &columns, exposed_w, o.silicone);
            // Places round one piece's own rim: the nearest to the middle of the others are beside a
            // pocket or against a thin rim, and the survey can miss a rim altogether.
            let round = |region: usize| -> Vec<(f64, f64)> {
                let mut rim = main_piece.map_or(Vec::new(), |(map, _)| map.rim_candidates(region, exposed_w, o.silicone));
                rim.retain(|&p| region_at(p) == Some(region));
                rim
            };
            let main_rim = main_piece.map_or(Vec::new(), |(_, main)| round(main));
            let everywhere: Vec<(f64, f64)> = main_rim.iter().chain(&ring_all).copied().collect();
            let classify_inside = |points: &[(f64, f64)]| -> Result<Vec<bool>, PluginError> {
                let mut out = vec![false; points.len()];
                if !points.is_empty() {
                    let probes: Vec<[f64; 3]> = points.iter().map(|&(u, v)| dir.world(u, v, w_probe)).collect();
                    let r = run("inspect.classify_points", json!({"body": silicone, "points": probes}))?;
                    let results = r["results"].as_array().cloned().unwrap_or_default();
                    for (k, flag) in out.iter_mut().enumerate() {
                        *flag = results.get(k).is_some_and(|x| x["class"] == "inside");
                    }
                }
                Ok(out)
            };
            // The holes start just under the exposed face, so they only have to miss the keys that
            // reach up there. Places clear of every key are still taken first, so a mold that has
            // one keeps its holes there.
            let reached = keys_reached(&key_boxes, start_w);
            // What turns a hole of the diameter `d` down at a point: `PORT_OBSTACLES`.
            let blocked = |at: (f64, f64), d: f64| -> [bool; 3] {
                [!ring::inside_block(at, d / 2.0, &block_port), !clear_of(&reached, at, d / 2.0 + 1.5), !clear_of(&insert_rects, at, d / 2.0 + 1.5)]
            };
            // The points of `from` a hole of the diameter `d` fits at: those clear of every key, and the
            // others.
            let places = |from: &[(f64, f64)], d: f64| -> [Vec<(f64, f64)>; 2] {
                let fits = from.iter().copied().filter(|&p| blocked(p, d) == [false; 3]);
                let (clear_of_keys, beside_keys) = fits.partition(|&p| clear(p, d));
                [clear_of_keys, beside_keys]
            };
            // How open a hole of the diameter `d` should be, of its bottom-disc samples.
            let samples = ring::disc_samples(o.pour / 2.0);
            let estimate = |p: (f64, f64)| {
                let all = layer_map().open_count(p, &samples, |_| true);
                ring::Opening { wanted: if main_piece.is_some() { layer_map().open_count(p, &samples, in_main) } else { all }, all }
            };
            let refuse = |why: String, blocks: [bool; 3]| -> PluginError {
                let mut ways = vec!["pour from another side", "pick a point on the silicone beside the part for Pour spout at"];
                if blocks[0] {
                    ways.push("set a thicker Mold wall");
                }
                if blocks[1] {
                    ways.push("turn Registration keys off");
                }
                if blocks[2] {
                    ways.push("let Automatic ports at inserts pass through the insert");
                }
                invalid(
                    "pour_from",
                    format!("the floor on {} caps the pour side and {why}: {}, or set a smaller Pour hole diameter", dir.label(), ways.join(", ")),
                )
            };
            let bad_manual = |field: &str, at: (f64, f64)| -> PluginError {
                invalid(
                    field,
                    format!(
                        "the floor on {} caps the pour side and the point ({:.2}, {:.2}) does not open into the silicone beside the part: pick a point on the silicone beside the part, or pour from another side",
                        dir.label(),
                        at.0,
                        at.1
                    ),
                )
            };

            // Manual points under a capped pour side: accept only points that open into silicone,
            // and use the same start just below the exposed plane so they cannot leave a blind pocket.
            let mut spout_spec: Option<(f64, f64, f64, f64)> = None;
            let mut vent_specs: Vec<(f64, f64, f64, f64)> = Vec::new();
            if !manual_pours.is_empty() || !manual_vents.is_empty() {
                let mut all: Vec<(f64, f64)> = Vec::new();
                all.extend(manual_pours.iter().copied());
                all.extend(manual_vents.iter().copied());
                let centres = all.len();
                if let Some(at) = manual_spout {
                    all.extend(ring::disc_samples(o.pour / 2.0).iter().map(|s| (at.0 + s.0, at.1 + s.1)));
                }
                let inside = classify_inside(&all)?;
                let mut k = 0;
                if let Some(&(u, v)) = manual_pours.first() {
                    if !inside[k] {
                        return Err(bad_manual("pour_at", (u, v)));
                    }
                    let disc = &inside[centres..];
                    let open = disc.iter().filter(|&&x| x).count();
                    if !ring::open_enough(open, disc.len()) {
                        notes.push(format!(
                            "only {}% of the {} mm pour hole at the picked point opens into the silicone beside the part, so it fills slowly: set a smaller Pour hole diameter, or move the Pour spout at point to where more of the hole is over the silicone",
                            open * 100 / disc.len(),
                            plan::round(o.pour)
                        ));
                    }
                    spout_spec = Some((u, v, start_w, block_top_w));
                    k += 1;
                }
                for &(u, v) in &manual_vents {
                    if !inside[k] {
                        return Err(bad_manual("vents_at", (u, v)));
                    }
                    vent_specs.push((u, v, start_w, block_top_w));
                    k += 1;
                }
            }

            // Automatic spout: probe ring centres on the silicone, then score the best bottom discs.
            let mut spout_at = manual_spout;
            // The piece the pour hole opens into: its middle's, or the one an automatic hole is meant for
            // when enough of it, or half of what is open, opens there.
            let mut poured = manual_spout.and_then(region_at);
            if spout_spec.is_none() {
                // Those of the piece the hole is meant for come first.
                let tiers: Vec<Vec<(f64, f64)>> = [&main_rim, &ring_all].into_iter().flat_map(|from| places(from, o.pour)).collect();
                let fits = tiers.concat();
                if fits.is_empty() {
                    let blocks = ring::in_the_way(&everywhere.iter().map(|&p| blocked(p, o.pour)).collect::<Vec<_>>());
                    return Err(refuse(
                        format!("no point on the silicone beside the part fits a {} mm pour hole{}", plan::round(o.pour), clear_of_words(blocks)),
                        blocks,
                    ));
                }
                if !fits.iter().any(|&p| off_vents(p)) {
                    return Err(vents_in_the_way("no point on the silicone beside the part that fits the pour hole"));
                }
                let first = tiers.iter().find(|t| !t.is_empty()).unwrap_or(&fits);
                let search = ring::PourSearch { first, fits: &fits, radius: o.pour / 2.0, middle };
                let found = ring::find_pour(&search, off_vents, estimate, classify_inside, in_main)?;
                let Some((best, open)) = found.filter(|(_, open)| open.is_enough()) else {
                    let roomy_at = |p: (f64, f64)| estimate(p).is_enough();
                    if fits.iter().any(|&p| !off_vents(p) && roomy_at(p)) {
                        return Err(vents_in_the_way("no point where enough of the pour hole opens into the silicone beside the part"));
                    }
                    // What keeps the hole from the places that would be open enough for it.
                    let blocks = ring::in_the_way(&everywhere.iter().filter(|&&p| roomy_at(p)).map(|&p| blocked(p, o.pour)).collect::<Vec<_>>());
                    let clear = clear_of_words(blocks);
                    let why = match found {
                        Some((_, open)) => format!(
                            "the best point found on the silicone beside the part{clear} leaves only {}% of the {} mm pour hole opening into silicone (at least {}% is needed)",
                            open.all * 100 / samples.len(),
                            plan::round(o.pour),
                            ring::MIN_OPEN_PERCENT
                        ),
                        None => format!("no point found on the silicone beside the part{clear} is open for a {} mm pour hole", plan::round(o.pour)),
                    };
                    return Err(refuse(why, blocks));
                };
                spout_spec = Some((best.0, best.1, start_w, block_top_w));
                spout_at = Some(best);
                poured = open.piece(main_piece.map(|(_, main)| main), region_at(best));
            }

            // Automatic vents: ring candidates that open into the piece the pour hole opens into,
            // spaced from it and from each other, clear of inserts/keys.
            let in_poured = |p: (f64, f64)| poured.is_none_or(|k| region_at(p) == Some(k));
            let vent_ring: Vec<(f64, f64)> = match poured {
                Some(k) => round(k).into_iter().chain(ring_all.iter().copied().filter(|&p| in_poured(p))).collect(),
                None => ring_all.clone(),
            };
            if manual_vents.is_empty() && o.vents > 0 {
                let candidates = ring::take_probes(&places(&vent_ring, o.vent_diameter).concat(), |_| true);
                let inside = classify_inside(&candidates)?;
                let survivors: Vec<(f64, f64)> = candidates.into_iter().zip(inside).filter_map(|(p, ok)| ok.then_some(p)).collect();
                for (u, v) in ring::spaced(&survivors, spout_at, spacing, o.vents) {
                    vent_specs.push((u, v, start_w, block_top_w));
                }
            }

            if let Some((u, v, start, top)) = spout_spec {
                ports::cut_port(&[&mold], dir, (u, v), start, top, o.pour, true)?;
                drilled.push(DrilledHole { at: (u, v), start, radius: o.pour / 2.0, pour: true });
                spout = json!({"at": dir.world(u, v, block_top_w).map(plan::round), "diameter": o.pour});
            }
            let vent_at: Vec<(f64, f64)> = vent_specs.iter().map(|&(u, v, _, _)| (u, v)).collect();
            for (u, v, start, top) in vent_specs {
                ports::cut_port(&[&mold], dir, (u, v), start, top, o.vent_diameter, false)?;
                drilled.push(DrilledHole { at: (u, v), start, radius: o.vent_diameter / 2.0, pour: false });
                vents += 1;
            }
            if manual_vents.is_empty() && vents < o.vents {
                // The places that should open into silicone, by what turns each down.
                let taken: Vec<(f64, f64)> = spout_at.into_iter().chain(vent_at.iter().copied()).collect();
                let left: Vec<[bool; 4]> = vent_ring
                    .iter()
                    .filter(|&&p| layer_map().open(p))
                    .map(|&p| {
                        let [walls, keys, inserts] = blocked(p, o.vent_diameter);
                        [!away_from(&taken, p, spacing), walls, keys, inserts]
                    })
                    .collect();
                let [near, blocks @ ..] = ring::in_the_way(&left);
                let beside = if poured.is_some() { "the piece of silicone the pour hole opens into" } else { "the silicone beside the part" };
                notes.push(capped_vents_note(vents, o.vents, near, blocks, beside));
            }
            if let (Some(_), Some(at)) = (main_piece, spout_at) {
                let least = (o.pour + o.vent_diameter) / 2.0;
                for (k, fits) in vent_fits.iter_mut().enumerate() {
                    *fits = round(k).into_iter().any(|p| layer_map().open(p) && away_from(&[at], p, least));
                }
            }
        } else {
        // Automatic spout: over the allowed columns, centred when the middle is free too.
        let auto_spout: Option<(f64, f64, f64)> = if manual_spout.is_some() {
            None
        } else {
            let place = |free: &dyn Fn((f64, f64)) -> bool| {
                plan::spout_column_allowed(&sv.grid, &tops, middle, |c| free(sv.grid.column(c))).map(|c| {
                    let col = sv.grid.column(c);
                    let ((u, v), top) = if free(middle) { plan::centred_spout(col, tops[c], top_at(middle), middle) } else { (col, tops[c]) };
                    (u, v, top.unwrap_or(part_port_bounds.max[2]))
                })
            };
            let mut placed = place(&|at| clear(at, o.pour));
            // It only gives way where it would take a picked vent.
            if placed.is_some_and(|(u, v, _)| !off_vents((u, v))) {
                placed = place(&|at| clear(at, o.pour) && off_vents(at));
                if placed.is_none() {
                    return Err(vents_in_the_way("no high point left for the pour hole"));
                }
            }
            if placed.is_none() {
                notes.push(if insert_rects.is_empty() {
                    if key_rects.is_empty() {
                        "no pour hole: no high point was found".into()
                    } else {
                        "no pour hole: every high point is under a key".into()
                    }
                } else if key_rects.is_empty() {
                    "no pour hole: every high point is under an insert".into()
                } else {
                    "no pour hole: every high point is under an insert or a key".into()
                });
            }
            placed
        };
        let spout_anchor = manual_spout.or(auto_spout.map(|(u, v, _)| (u, v)));
        // Automatic vents, clear of the spout (manual or automatic) and the inserts.
        let auto_vents: Vec<usize> = if manual_vents.is_empty() {
            plan::vent_columns_allowed(&sv.grid, &tops, spout_anchor, o.vents, spacing, |c| clear(sv.grid.column(c), o.vent_diameter))
        } else {
            Vec::new()
        };

        // Whether the silicone over a point is the thinner supported thickness, by asking the mold
        // at mid-way between the supported and the full layer.
        let supported_flags = |points: &[(f64, f64, f64)]| -> Result<Vec<bool>, PluginError> {
            let mut out = vec![false; points.len()];
            if thinner && !points.is_empty() {
                let mid = 0.5 * (support_layer(o) + o.silicone);
                let probes: Vec<[f64; 3]> = points.iter().map(|&(u, v, top)| dir.world(u, v, top + mid)).collect();
                let r = run("inspect.classify_points", json!({"body": mold, "points": probes}))?;
                let results = r["results"].as_array().cloned().unwrap_or_default();
                for (k, flag) in out.iter_mut().enumerate() {
                    *flag = results.get(k).is_some_and(|x| x["class"] == "inside");
                }
            }
            Ok(out)
        };

        // The pour hole.
        let spout_spec: Option<(f64, f64, f64, f64)> = if let Some((u, v)) = manual_spout {
            let (start, top) = match o.port_end {
                End::Part { margin } => match ports::part_surface(&part_port, (u, v)) {
                    Some(surface) => (surface + margin, target_port.max[2]),
                    None => return Err(invalid("pour_at", "the pour point is not over the part: pick a point whose line along the pour direction meets the part, or set manual depth to through the mold")),
                },
                End::Through { extra } => (target_port.min[2] - extra, target_port.max[2]),
            };
            Some((u, v, start, top))
        } else if let Some((u, v, top)) = auto_spout {
            let supported = supported_flags(&[(u, v, top)])?[0];
            Some((u, v, hole_start(o, top, supported), block_top_w))
        } else {
            None
        };
        if let Some((u, v, start, top)) = spout_spec {
            ports::cut_port(&[&mold], dir, (u, v), start, top, o.pour, true)?;
            drilled.push(DrilledHole { at: (u, v), start, radius: o.pour / 2.0, pour: true });
            spout = json!({"at": dir.world(u, v, block_top_w).map(plan::round), "diameter": o.pour});
        }

        // The vents: manual points, else the automatic columns.
        let mut vent_specs: Vec<(f64, f64, f64, f64)> = Vec::new();
        if !manual_vents.is_empty() {
            for &(u, v) in &manual_vents {
                let (start, top) = match o.port_end {
                    End::Part { margin } => match ports::part_surface(&part_port, (u, v)) {
                        Some(surface) => (surface + margin, target_port.max[2]),
                        None => return Err(invalid("vents_at", "a vent point is not over the part: pick a point whose line along the pour direction meets the part, or set manual depth to through the mold")),
                    },
                    End::Through { extra } => (target_port.min[2] - extra, target_port.max[2]),
                };
                vent_specs.push((u, v, start, top));
            }
        } else {
            let auto: Vec<(f64, f64, f64)> = auto_vents
                .iter()
                .map(|&c| {
                    let (u, v) = sv.grid.column(c);
                    (u, v, tops[c].unwrap_or(part_port_bounds.max[2]))
                })
                .collect();
            let flags = supported_flags(&auto)?;
            for (k, &(u, v, top)) in auto.iter().enumerate() {
                vent_specs.push((u, v, hole_start(o, top, flags[k]), block_top_w));
            }
        }
        for (u, v, start, top) in vent_specs {
            ports::cut_port(&[&mold], dir, (u, v), start, top, o.vent_diameter, false)?;
            drilled.push(DrilledHole { at: (u, v), start, radius: o.vent_diameter / 2.0, pour: false });
            vents += 1;
        }
        if manual_vents.is_empty() && vents < o.vents {
            notes.push(if insert_rects.is_empty() {
                format!("{vents} of {} vents: the part has no more high points far enough apart", o.vents)
            } else {
                format!("{vents} of {} vents: the part has no more high points far enough apart and clear of the inserts", o.vents)
            });
        }
        }
    }

    // Which piece of silicone each hole opens into, and which are left without.
    let closed_hollow = (0..regions.count()).any(|k| regions.closed(k));
    if let Some(note) = split_note.map(|at| &mut notes[at]) {
        let sizeable = silicone_split.sizeable().count();
        let filled = if let (Some(pieces), Some(region_map)) = (&pieces, &region_map) {
            let columns = Columns::new(&part_port);
            // Silicone can only be inside the block, and above or below all of the part that a hole
            // meets: past the part's first face the hole is out of the mold.
            let silicone_at = |p: [f64; 3]| {
                let at = dir.world(p[0], p[1], p[2]);
                let runs = columns.runs(p[0], p[1]);
                (0..3).all(|i| (sil_min[i]..=sil_max[i]).contains(&at[i]))
                    && (runs.first().is_none_or(|r| p[2] < r.0) || runs.last().is_none_or(|r| p[2] > r.1))
            };
            // A capped hole's middle is in the silicone for sure, however far from the part.
            let beside = extent_uv.max(o.silicone) + o.support_offset.max(0.0);
            let reach = ring::Reach { middle: if capped { f64::INFINITY } else { beside }, beside };
            let top_w = part_port_bounds.max[2];
            let opened = |pour: bool| -> Vec<bool> {
                let mut open = vec![false; regions.count()];
                if exposed_on_pour {
                    open.clone_from(&regions.at_face);
                } else if o.open_top {
                    // The opening is over the part's highest point.
                    let top = part_port.points.iter().copied().max_by(|a, b| a[2].total_cmp(&b[2]));
                    if let Some(k) = top.and_then(|p| region_map.at([p[0], p[1], p[2] + 0.01], f64::INFINITY)) {
                        open[k] = true;
                    }
                }
                for hole in drilled.iter().filter(|h| h.pour == pour) {
                    let from = hole.start + 0.05;
                    let steps = ((top_w + extent(dir.axis) - from) / (o.silicone / 4.0)).ceil().max(0.0) as usize;
                    let heights: Vec<f64> = (0..=steps).map(|k| from + k as f64 * o.silicone / 4.0).collect();
                    for (all, one) in open.iter_mut().zip(region_map.opened(hole.at, hole.radius, &heights, reach, silicone_at)) {
                        *all |= one;
                    }
                }
                open
            };
            let (pours, vented) = (opened(true), opened(false));
            let holes: Vec<PieceHoles> =
                pieces.iter().map(|&(mm3, k)| PieceHoles { mm3, pour: pours[k], vent: vented[k], closed: regions.closed(k), vent_fits: vent_fits[k] }).collect();
            let from = PouredFrom { exposed: o.exposed.map(side_label), floor: o.floor.is_some(), capped, open_top: o.open_top, picked: !manual_pours.is_empty(), held_by_floor: loose };
            unfilled_pieces_note(&holes, &from).map_or(Filled::All(sizeable), Filled::Not)
        } else if sizeable == 1 {
            Filled::OnePiece
        } else {
            Filled::Unknown((sizeable > 1).then_some(sizeable))
        };
        note.push_str(&split_note_end(&filled));
    }
    if loose && o.exposed.is_some() && o.floor.is_none() {
        notes.push(loose_mold_note(closed_hollow));
    }

    // Inserts cut out of the whole mold before it is split: a backing insert over each supported
    // face (oriented square to the face, with retention pegs along its normal, so it stays on the
    // cured silicone) and the loose inserts the user placed, each out along the way its face
    // points, or the way chosen.
    let second_plane: Option<([f64; 3], [f64; 3])> = match &o.second {
        Second::None => None,
        Second::Axis(a, position) => {
            let mut origin = centre;
            origin[*a] = min[*a] + position;
            let mut normal = [0.0; 3];
            normal[*a] = 1.0;
            Some((origin, normal))
        }
        Second::Face(item) => {
            let faces = run("model.faces", json!({"body": part}))?["faces"].as_array().cloned().unwrap_or_default();
            let at = pick_indices(std::slice::from_ref(item), &faces, "second_face")?;
            let face = &faces[at[0]];
            let normal = host::triple(&face["plane_normal"]).ok_or_else(|| invalid("second_face", "pick a flat face"))?;
            let point = host::triple(&face["point"]).ok_or_else(|| PluginError::Trap("the face has no point".into()))?;
            Some((point, normal))
        }
    };
    let mut insert_list: Vec<Value> = Vec::new();
    // Where the inserts and doors are, each with the words the note uses for a key left out there.
    let mut insert_boxes: Vec<(Bounds, &str)> = Vec::new();
    let mut insert_bodies: Vec<String> = Vec::new();
    let mut peg_budget: usize = MAX_PEGS_RUN;
    let outline_cell = outline::cell(&bounds, o.silicone);
    if o.finger_notch && plate_style && curved_support {
        notes.push("the finger notch is only cut on flat-face plates".into());
    }
    // Thinner silicone with no separate insert: the conformal filler is joined to the mold here,
    // since it is not an insert and never enters the insert job list.
    let reach = ((wmax[0] - wmin[0]).powi(2) + (wmax[1] - wmin[1]).powi(2) + (wmax[2] - wmin[2]).powi(2)).sqrt() + 2.0;
    if conformal && !o.support_insert && thickness_changes && o.support_offset < -0.05 {
        let layer = support_layer(o);
        for &idx in &support_idx {
            let pt = host::triple(&list[idx]["point"]).ok_or_else(|| PluginError::Trap("supported face has no point".into()))?;
            let (rest, surface) = expose_face(part, pt)?;
            support_temps.push(rest);
            support_temps.push(surface.clone());
            let piece = conformal_fill(&silicone, &surface, layer, reach)?;
            subtract_support(&silicone, &piece)?;
            mold_combine(&mold, &mut mold_lumps, json!({"target": mold, "tools": [piece], "operation": "join"}))?;
        }
    }
    let backing: Vec<usize> = if o.support_insert { support_idx.clone() } else { Vec::new() };
    let jobs: Vec<(usize, bool)> = backing.iter().map(|&i| (i, true)).chain(insert_idx.iter().map(|&i| (i, false))).collect();
    for (k, &(idx, is_support)) in jobs.iter().enumerate() {
        step(0.7, "Cutting the inserts")?;
        let face = &list[idx];
        let support_pos = if is_support { support_idx.iter().position(|&i| i == idx) } else { None };
        let geom = support_pos.map(|pos| &support_geom[pos]);
        let thickness = if is_support { support_layer(o) } else { o.silicone };
        let kind = if is_support { "Support insert" } else { "Placed insert" };
        if let Some((pos, probe)) = support_pos.and_then(|pos| Some((pos, probes[pos].as_ref()?))) {
            let depth = match support_geom[pos].fp.as_ref() {
                // The block's slab reaches 1 mm past the mold.
                Some(fp) if !conformal && !plate_style => (slab_height(fp, thickness, wmin, wmax) - 1.0).max(0.1),
                _ => o.support_depth,
            };
            check_backing(o, &mold, probe, &insert_bodies, depth, conformal)?;
        }
        // With any curved supported face the run uses the conformal support path for all its
        // supported faces, flat and curved alike, so their pegs stay within their own footprints.
        // Flat-only support runs keep the original square-cut slab geometry.
        if let (true, Some(pos), Some(g)) = (is_support, support_pos, geom) && conformal {
            let pt = host::triple(&face["point"]).ok_or_else(|| PluginError::Trap("supported face has no point".into()))?;
            let normal = if let Some(fp) = g.fp.as_ref() {
                fp.n
            } else {
                curve_kind(face)
                    .and_then(|kind| {
                        let (lo, hi) = mesh.bounds();
                        let size = (0..3).map(|i| hi[i] - lo[i]).fold(0.0f64, f64::max);
                        let base_tol = match list.len() {
                            0..=60 => 0.05,
                            61..=250 => 0.12,
                            251..=800 => 0.3,
                            _ => 0.6,
                        };
                        let tol = base_tol * (size / 50.0).clamp(1.0, 4.0);
                        mesh_outward(&mesh, pt, kind, tol)
                    })
                    .unwrap_or_else(|| outward(face, centre))
            };
            let (a, s) = axis_of(normal);
            if o.support_insert {
                let piece = if thickness_changes && o.support_offset < -0.05 {
                    // Thinner silicone: the backing piece fills the cavity from the support layer
                    // out to the real cavity wall (which may bulge round a wider neighbour), and
                    // the silicone loses that volume.
                    let (rest, surface) = expose_face(part, pt)?;
                    support_temps.push(rest);
                    support_temps.push(surface.clone());
                    let piece = conformal_fill(&silicone, &surface, thickness, reach)?;
                    subtract_support(&silicone, &piece)?;
                    piece
                } else if thickness_changes {
                    // Thicker silicone: the tool already spans from the face out through the
                    // backing; cut it out of the mold wall and cut its pocket (no offset on the
                    // pocket, so the kernel does not offset the curved tool again).
                    let tool = conformal_tools[pos].clone().ok_or_else(|| PluginError::Trap("lost the support insert tool".into()))?;
                    let piece = host::copy(&mold, kind)?;
                    combine_merge(&piece, json!({"target": piece, "tools": [tool], "operation": "intersect", "keep_tools": true}))?;
                    mold_combine(&mold, &mut mold_lumps, json!({"target": mold, "tools": [tool], "operation": "cut"}))?;
                    conformal_tools[pos] = None;
                    piece
                } else {
                    // Same thickness: a finite backing layer behind the real silicone surface.
                    let (rest, surface) = expose_face(part, pt)?;
                    support_temps.push(rest);
                    support_temps.push(surface.clone());
                    let tool = thicken_face(&surface, o.silicone + o.support_depth, kind)?;
                    let piece = host::copy(&mold, kind)?;
                    combine_merge(&piece, json!({"target": piece, "tools": [tool], "operation": "intersect", "keep_tools": true}))?;
                    mold_combine(&mold, &mut mold_lumps, json!({"target": mold, "tools": [tool], "operation": "cut"}))?;
                    piece
                };
                let thinner_piece = thickness_changes && o.support_offset < -0.05;
                let back_w = if thinner_piece { o.silicone } else { thickness + o.support_depth };
                if plate_style
                    && o.finger_notch
                    && let Some(fp) = g.fp.as_ref()
                {
                    // The conformal piece covers the face itself (no rim margin).
                    cut_finger_notch(&piece, fp, &g.outline, g.lo, g.hi, thickness - 1.0, back_w + 1.0)?;
                }
                let root = PegRootSpec {
                    anchor: o.peg_anchor,
                    t: thickness,
                    back: Some(back_w),
                    follow_back: None,
                    gap: o.door_gap,
                    door_gap: o.door_gap,
                    mold: Some(mold.as_str()),
                };
                let pegs = if o.pegs && peg_budget > 0 {
                    let available = o.peg_density.most().min(peg_budget);
                    let (_, d_peg) = peg_size(thickness, o.peg_length.fraction());
                    // The curved layout picks from points on the face's mesh, and a flat face has
                    // too few of those for a density to show: lay it out as a flat run does.
                    let (anchors, room) = match g.fp.as_ref() {
                        Some(fp) if o.peg_density != PegDensity::Standard => (
                            peg_spots(g.lo, g.hi, &g.outline, d_peg, o.peg_density, available).iter().map(|&(u, v)| (fp.at(u, v), fp.n)).collect(),
                            peg_room(g.lo, g.hi, &g.outline, d_peg, o.peg_density),
                        ),
                        _ => curved_peg_anchors(part, &mesh, &list, face, pt, d_peg, o.peg_density, available)?,
                    };
                    let name = format!("{kind} {}", k + 1);
                    notes.extend(peg_limit_note(&name, room, available, o.peg_density));
                    let made = add_pegs_on(&piece, &anchors, thickness, o.peg_lock, o.peg_length.fraction(), &root)?;
                    notes.extend(pegs_left_off(&name, &made));
                    peg_budget = peg_budget.saturating_sub(made.at.len());
                    made.at
                } else {
                    if o.pegs {
                        notes.push(no_pegs_left(&format!("{kind} {}", k + 1)));
                    }
                    Vec::new()
                };
                // Trim any peg (or the backing face) that grazes the part, so insert and part never
                // overlap. A thinner backing piece without pegs is already cut from the cavity
                // outside the part, so only a face or pegs with the insert need this pass.
                let thinner = thickness_changes && o.support_offset < -0.05;
                if !thinner || !pegs.is_empty() {
                    combine_merge(&piece, json!({"target": piece, "tools": [part], "operation": "cut", "keep_tools": true}))?;
                }
                let piece = host::rename(&piece, &format!("{kind} {}", k + 1))?;
                host::colour(&piece, SUPPORT_COLOUR)?;
                let (plo, phi, _) = host::solid_box(&piece)?;
                insert_list.push(json!({
                    "body": piece, "kind": kind.to_lowercase(), "face": idx,
                    "comes_out": format!("{}{}", if s > 0.0 { "+" } else { "-" }, ["X", "Y", "Z"][a]),
                    "silicone_mm": plan::round(thickness), "pegs": pegs.len(), "peg_spacing_mm": closest(&pegs).map(plan::round)
                }));
                insert_boxes.push((local_box(f, plo, phi), "a backing insert is"));
                insert_bodies.push(piece);
            }
            continue;
        }
        let (a, s) = match (is_support, geom) {
            (true, Some(g)) => axis_of(g.fp.as_ref().map(|fp| fp.n).unwrap_or([0.0, 0.0, 1.0])),
            _ => match o.insert_direction {
                Some(d) => d,
                None => axis_of(outward(face, centre)),
            },
        };
        let (piece, lo, hi, pegs) = if is_support {
            let Some(g) = geom else {
                return Err(PluginError::Trap("lost the supported face of an insert".into()));
            };
            let fp = g.fp.as_ref().ok_or_else(|| PluginError::Trap("curved support reached the flat insert path".into()))?;
            // Both styles take just the real face footprint (the face's outline on the part mesh,
            // not a rectangle round it), so an insert never reaches into neighbouring geometry or
            // overlaps the mold/silicone beyond its face.
            let available = o.peg_density.most().min(peg_budget);
            // Tight follows the real face outline; Plate uses its bounding rectangle.
            let (footprint, fb_lo, fb_hi) = support_insert_footprint(g, o.support_footprint);
            let outline_flat = !by_offset && !g.outline.is_empty();
            // The exact offset layer meets the face's offset plane cleanly, and the outline layer
            // over a supported flat face was flattened to that same nominal plane `thickness`;
            // both put the slab's front there. Only a face with no mesh outline keeps the old
            // face-plane slab through the stepped layer.
            let start = if by_offset || outline_flat { thickness } else { 0.0 };
            let height = if plate_style { o.support_depth } else { slab_height(fp, thickness, wmin, wmax) };
            let h = if start == thickness { height.max(0.1) } else { (thickness + height).max(0.1) };
            let slab = if footprint.is_empty() {
                let margin = if plate_style { 0.0 } else { extent_uv + o.door_gap };
                oriented_slab_span(fp, g.lo[0] - margin, g.hi[0] + margin, g.lo[1] - margin, g.hi[1] + margin, start, h)?.0
            } else {
                // A face's outline is one patch, so one body.
                outline_prism(f, fp, &footprint, start, h, "Support slab")?.swap_remove(0)
            };
            let (lo, hi) = slab_bounds_span(fp, fb_lo[0], fb_hi[0], fb_lo[1], fb_hi[1], start, h);
            let piece = cut_piece_with(&mold, &mut mold_lumps, &slab, o.door_gap, kind)?;
            if plate_style && o.finger_notch {
                cut_finger_notch(&piece, fp, &footprint, fb_lo, fb_hi, thickness - 1.0, thickness + o.support_depth + 1.0)?;
            }
            let root = PegRootSpec {
                anchor: o.peg_anchor,
                t: thickness,
                back: if plate_style { Some(thickness + o.support_depth) } else { None },
                follow_back: None,
                gap: o.door_gap,
                door_gap: o.door_gap,
                mold: Some(mold.as_str()),
            };
            let inners = if o.pegs && available > 0 && !by_offset && !outline_flat {
                // A face with no mesh outline still ends at the stepped layer: find each peg's
                // real root plane in the mold before placing it.
                let (points, _, _) = peg_layout(g.lo, g.hi, &g.outline, thickness, o.peg_length.fraction(), o.peg_density, available);
                stepped_surface_inners(&mold, fp, &points, thickness, outline_cell)?
            } else {
                Vec::new()
            };
            let pegs = if o.pegs && available > 0 {
                let name = format!("{kind} {}", k + 1);
                let (_, d_peg) = peg_size(thickness, o.peg_length.fraction());
                notes.extend(peg_limit_note(&name, peg_room(g.lo, g.hi, &g.outline, d_peg, o.peg_density), available, o.peg_density));
                let made = add_pegs(&piece, fp, g.lo, g.hi, &g.outline, thickness, o.peg_lock, o.peg_length.fraction(), o.peg_density, available, &inners, &root)?;
                notes.extend(pegs_left_off(&name, &made));
                made.at
            } else {
                if o.pegs {
                    notes.push(no_pegs_left(&format!("{kind} {}", k + 1)));
                }
                Vec::new()
            };
            peg_budget = peg_budget.saturating_sub(pegs.len());
            (piece, lo, hi, pegs)
        } else {
            let (lo, hi) = placed_insert_box(&mesh, face, centre, a, s, thickness, extent_uv, o.door_gap, wmin, wmax);
            let piece = cut_piece(&mold, &mut mold_lumps, lo, hi, o.door_gap, kind)?;
            (piece, lo, hi, Vec::new())
        };
        let piece = host::rename(&piece, &format!("{kind} {}", k + 1))?;
        host::colour(&piece, if is_support { SUPPORT_COLOUR } else { INSERT_COLOUR })?;
        insert_list.push(json!({
            "body": piece, "kind": kind.to_lowercase(), "face": idx,
            "comes_out": format!("{}{}", if s > 0.0 { "+" } else { "-" }, ["X", "Y", "Z"][a]),
            "silicone_mm": plan::round(thickness), "pegs": pegs.len(), "peg_spacing_mm": closest(&pegs).map(plan::round)
        }));
        insert_boxes.push((local_box(f, lo, hi), if is_support { "a backing insert is" } else { "an insert is" }));
        insert_bodies.push(piece);
    }
    // Drop the temporary face surfaces and any tools the conformal support path no longer needs.
    for tool in conformal_tools.into_iter().flatten() {
        support_temps.push(tool);
    }
    remove_bodies(&support_temps)?;
    let (silicone_mm3, silicone_shells) = measure_body(&silicone)?;
    // The cut reply is the primary split signal; the kernel's closed-shell count is the cheap
    // backstop when the host reply stayed silent (a split layer has more shells than a whole one).
    if let Some(shells) = silicone_shells
        && shells > normal_silicone_shells(o.exposed.is_some())
        && split_note.is_none()
    {
        notes.push(silicone_split_note(None, None) + &split_note_end(&Filled::Unknown(None)));
    }
    if matches!(o.method, Method::Prism) {
        // What the steps would take, from the outlines alone: no host call.
        let slabs = outline::layer_slabs(&local, &bounds, o.silicone, o.outline_density.slabs());
        let steps = slabs.iter().map(|s| outline::loops_area(&s.loops) * (s.w1 - s.w0)).sum::<f64>() - part_mm3;
        if silicone_mm3 > PRISM_MUCH * steps {
            notes.push(format!("the prism takes about {} ml of silicone here, and Stacked outlines would take about {} ml", (silicone_mm3 / 1000.0).round(), (steps / 1000.0).round()));
        }
    }
    if !by_offset {
        let shut = mesh.hollows().iter().map(|h| h.signed_volume().abs()).sum::<f64>();
        if shut > 1.0 {
            notes.push(format!("the part has a closed hollow inside, which no silicone gets into: the amount counts {} ml for it that you don't need", plan::round(shut / 1000.0)));
        }
    }
    if by_offset {
        let thinnest = if support_idx.is_empty() { o.silicone } else { o.silicone.min(support_layer(o)) };
        check_offset_layer(o, named, silicone_mm3, part_mm3, thinnest)?;
    }

    step(0.75, "Splitting the mold")?;
    let (uc, vc) = (bounds.mid(0), bounds.mid(1));
    let mut extra_top: Vec<String> = Vec::new();
    let mut extra_bottom: Vec<String> = Vec::new();
    let (top, bottom): (String, Option<String>) = if at_face {
        notes.push("the parting is at the exposed face, so the mold is one piece".into());
        if rectangles {
            let all: Vec<&str> = std::iter::once(&mold).chain(&insert_bodies).map(String::as_str).collect();
            rectangle_check.refuse(&boxes_and_shells(&all)?)?;
        }
        (host::rename(&mold, "Mold")?, None)
    } else {
        let reply = run("solid.split_body", json!({"body": mold, "plane": {"origin": f.world(uc, vc, parting), "normal": f.normal()}}))?;
        let created: Vec<String> = reply["created_bodies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        if created.is_empty() {
            return Err(PluginError::Trap("solid.split_body made no new body".into()));
        }
        // A split may leave more than two bodies when a cut has left a detached piece in a half
        // (a non-convex support insert through the wall, say): keep every piece with its half,
        // the largest piece on each side taking the half's name.
        let mut pieces: Vec<String> = vec![mold.clone()];
        pieces.extend(created);
        let mut refs: Vec<&str> = pieces.iter().map(String::as_str).collect();
        if rectangles {
            refs.extend(insert_bodies.iter().map(String::as_str));
        }
        let measured = boxes_and_shells(&refs)?;
        if rectangles {
            rectangle_check.refuse(&measured)?;
        }
        let mut top_side: Vec<(String, f64, Option<u64>)> = Vec::new();
        let mut bottom_side: Vec<(String, f64, Option<u64>)> = Vec::new();
        for (name, b) in pieces.into_iter().zip(measured) {
            let mid_w = f.local([0, 1, 2].map(|i| (b.lo[i] + b.hi[i]) / 2.0))[2];
            let size: f64 = (0..3).map(|i| (b.hi[i] - b.lo[i]).max(0.0)).product();
            if mid_w >= parting {
                top_side.push((name, size, b.shells));
            } else {
                bottom_side.push((name, size, b.shells));
            }
        }
        let pick = |side: &mut Vec<(String, f64, Option<u64>)>| -> Option<(String, Option<u64>)> {
            if side.is_empty() {
                return None;
            }
            let best = side.iter().enumerate().max_by(|a, b| a.1.1.total_cmp(&b.1.1)).map(|(i, _)| i).unwrap_or(0);
            let (name, _, shells) = side.remove(best);
            Some((name, shells))
        };
        let Some((top_main, top_shells)) = pick(&mut top_side) else {
            return Err(PluginError::Trap("solid.split_body left nothing on the top side".into()));
        };
        let bottom_main = pick(&mut bottom_side);
        let mut extra_i = 0usize;
        for (name, _, _) in top_side.into_iter().chain(bottom_side) {
            extra_i += 1;
            let (lo, hi) = host::boxes(&[name.as_str()])?[0];
            let mid = f.local([0, 1, 2].map(|i| (lo[i] + hi[i]) / 2.0))[2];
            let is_top_piece = mid >= parting;
            let role = if is_top_piece { "Mold top extra" } else { "Mold bottom extra" };
            let named = host::rename(&name, &format!("{role} {extra_i}"))?;
            if is_top_piece {
                extra_top.push(named);
            } else {
                extra_bottom.push(named);
            }
        }
        let bottom_shells = bottom_main.as_ref().and_then(|(_, s)| *s);
        let top = host::rename(&top_main, "Mold top")?;
        let bottom = match bottom_main {
            Some((b, _)) => Some(host::rename(&b, "Mold bottom")?),
            None => None,
        };
        if extra_i > 0 {
            notes.push(format!("the parting left {extra_i} detached mold piece{} beside the halves", if extra_i == 1 { "" } else { "s" }));
        }
        if top_shells.is_some_and(|n| n > 1) {
            notes.push(mold_shells_note("top", mold_lumps));
        }
        if bottom_shells.is_some_and(|n| n > 1) {
            notes.push(mold_shells_note("bottom", mold_lumps));
        }
        (top, bottom)
    };

    // Doors: where the mother mold would lock on the part, a piece that pulls out sideways.
    let mut door_list: Vec<Value> = Vec::new();
    let mut door_boxes = insert_boxes;
    let mut top_doors: Vec<String> = Vec::new();
    if let Some((locked, regions)) = &door_cuts {
        step(0.8, "Cutting the doors")?;
        let tol = 1e-3 * survey.grid.bounds.size(2).max(1.0);
        let cell = (survey.grid.bounds.size(0) / survey.grid.n as f64, survey.grid.bounds.size(1) / survey.grid.n as f64);
        let reach = (0.02 * survey.grid.bounds.size(2)).max(0.5);
        for t in regions {
            let b = &t.bounds;
            let near = f.world(b.mid(0), b.mid(1), b.mid(2)).map(plan::round);
            let travel = |w: &Way| if w.sign > 0.0 { blk.max[w.axis] - b.max[w.axis] } else { b.min[w.axis] - blk.min[w.axis] };
            let Some(way) = free_ways(&local, b, tol).into_iter().min_by(|x, y| travel(x).total_cmp(&travel(y))) else {
                // No way out sideways: a loose insert that comes out through the parting plane, if
                // nothing of the part is between the locked region and that plane.
                let along = t.members.iter().all(|&m| {
                    let (u, w0, w1) = locked[m];
                    if u.top { w0 - parting < 0.3 } else { parting - w1 < 0.3 }
                });
                if !along {
                    notes.push(format!("nothing frees the undercut near {near:?}: it cannot go sideways, and the part is in the way along the opening"));
                    continue;
                }
                let margin = 0.5 * cell.0.max(cell.1) + extent_uv;
                let mut lo = [b.min[0] - margin, b.min[1] - margin, 0.0];
                let mut hi = [b.max[0] + margin, b.max[1] + margin, 0.0];
                if t.top {
                    lo[2] = parting;
                    hi[2] = b.max[2];
                } else {
                    lo[2] = b.min[2];
                    hi[2] = parting;
                }
                let (p, q) = (f.world(lo[0], lo[1], lo[2]), f.world(hi[0], hi[1], hi[2]));
                let (wl, wh) = ([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])));
                let half = if t.top { &top } else { bottom.as_ref().unwrap_or(&top) };
                let piece = cut_piece(half, &mut mold_lumps, wl, wh, o.door_gap, "Loose insert")?;
                let piece = host::rename(&piece, &format!("Insert {}", door_list.len() + 1))?;
                host::colour(&piece, INSERT_COLOUR)?;
                door_list.push(json!({
                    "body": piece, "kind": "loose insert", "pulls": format!("{}{}", if t.top { "-" } else { "+" }, f.axis_name()),
                    "near": near, "locks_mm3": plan::round(t.volume), "in": if t.top { "top half" } else { "bottom half" }
                }));
                door_boxes.push((Bounds { min: lo, max: hi }, "a loose insert is"));
                if t.top {
                    top_doors.push(piece);
                }
                continue;
            };
            // The door's box: the region and the silicone layer round it, out through the wall.
            let (a, c) = (way.axis, 1 - way.axis);
            let across = if c == 0 { cell.0 } else { cell.1 } / 2.0 + extent_uv;
            let mut lo = [b.min[0], b.min[1], b.min[2] - reach - o.silicone];
            let mut hi = [b.max[0], b.max[1], b.max[2] + reach + o.silicone];
            lo[c] -= across;
            hi[c] += across;
            if way.sign > 0.0 {
                lo[a] -= extent_uv;
                hi[a] = blk.max[a] + 1.0;
            } else {
                lo[a] = blk.min[a] - 1.0;
                hi[a] += extent_uv;
            }
            let (p, q) = (f.world(lo[0], lo[1], lo[2]), f.world(hi[0], hi[1], hi[2]));
            let boxed = host::block([0, 1, 2].map(|i| p[i].min(q[i])), [0, 1, 2].map(|i| p[i].max(q[i])), "Door box")?;
            let half = if t.top { &top } else { bottom.as_ref().unwrap_or(&top) };
            let door = host::copy(half, "Door")?;
            combine_merge(&door, json!({"target": door, "tools": [boxed], "operation": "intersect", "keep_tools": true}))?;
            combine_merge(half, json!({"target": half, "tools": [boxed], "operation": "cut", "offset": o.door_gap}))?;
            let door = host::rename(&door, &format!("Door {}", door_list.len() + 1))?;
            host::colour(&door, DOOR_COLOUR)?;
            let sign = if way.sign > 0.0 { "+" } else { "-" };
            door_list.push(json!({"body": door, "kind": "door", "pulls": format!("{sign}{}", if a == 0 { "u" } else { "v" }), "near": near, "locks_mm3": plan::round(t.volume), "in": if t.top { "top half" } else { "bottom half" }}));
            door_boxes.push((Bounds { min: lo, max: hi }, "a door is"));
            if t.top {
                top_doors.push(door);
            }
        }
        if door_list.iter().any(|d| d["kind"] == "door") {
            notes.push("a door that closes round an undercut may catch on the flexible silicone as it slides out: ease it free or flex the silicone".into());
        }
    }

    if let (Some((d, clearance)), Some(bottom)) = (o.keys, bottom.as_ref()) {
        step(0.9, "Adding the registration keys")?;
        let reach_key = d / 2.0 + clearance + 1.0;
        let key_margin = d / 2.0 + clearance + 0.3;
        let before_keys = plan::key_candidates(&inner, o.shell);
        let keys_in_wall: Vec<(f64, f64)> = before_keys
            .iter()
            .copied()
            .filter(|&(u, v)| {
                let l = f.local(f.world(u, v, parting));
                l[0] >= blk.min[0] + key_margin && l[0] <= blk.max[0] - key_margin && l[1] >= blk.min[1] + key_margin && l[1] <= blk.max[1] - key_margin
            })
            .collect();
        if keys_in_wall.len() < before_keys.len() {
            notes.push("a key left out where the wall is cut away".into());
        }
        let mut key_candidates: Vec<(f64, f64)> = Vec::new();
        for &(u, v) in &keys_in_wall {
            let taken = door_boxes.iter().find(|(x, _)| u > x.min[0] - reach_key && u < x.max[0] + reach_key && v > x.min[1] - reach_key && v < x.max[1] + reach_key);
            let Some((_, what)) = taken else {
                key_candidates.push((u, v));
                continue;
            };
            let note = format!("a key left out where {what}");
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
        // A key sphere must lie wholly on one side of the secondary parting, or that cut would
        // slice the bump or its socket in two.
        if let Some((origin, normal)) = second_plane {
            let before = key_candidates.len();
            let key_r = d / 2.0 + clearance + 0.4;
            key_candidates.retain(|&(u, v)| {
                let c = f.world(u, v, parting);
                let dist = (0..3).map(|i| (c[i] - origin[i]) * normal[i]).sum::<f64>().abs();
                dist >= key_r
            });
            if key_candidates.len() < before {
                notes.push("a key left out where the secondary parting splits it".into());
            }
        }
        // Probe real material round both the bump and its socket: a key in a pour hole, vent, door
        // pocket or other void would float loose or make a socket open to nothing.
        let up = f.normal();
        let e1 = f.u_axis();
        let e2 = f.v_axis();
        // Sphere probes for the round keys, plus a tetragonal (square block) envelope for the first
        // key of the set: all its faces, edges and corners must have solid material beyond the
        // socket clearance in the top half and around the bump in the bottom half.
        let sample = |c: [f64; 3], r: f64, sign: f64| -> Vec<[f64; 3]> {
            let mut pts = Vec::with_capacity(30);
            for (angle, azimuths) in [(0.0_f64, 0usize), (45.0, 4), (75.0, 4)] {
                let (s, co) = angle.to_radians().sin_cos();
                if azimuths == 0 {
                    pts.push([0, 1, 2].map(|i| c[i] + up[i] * sign * r * co));
                } else {
                    for a in 0..azimuths {
                        let (sa, ca) = (std::f64::consts::FRAC_PI_2 * a as f64).sin_cos();
                        pts.push([0, 1, 2].map(|i| c[i] + up[i] * sign * r * co + (e1[i] * ca + e2[i] * sa) * r * s));
                    }
                }
            }
            for i in -1..=1 {
                for j in -1..=1 {
                    let (fi, fj) = (i as f64, j as f64);
                    pts.push([0, 1, 2].map(|k| c[k] + up[k] * sign * r + e1[k] * fi * r + e2[k] * fj * r));
                }
            }
            for t in [-1.0, 0.0, 1.0] {
                for side in [-1.0, 1.0] {
                    let base = [0, 1, 2].map(|k| c[k] + up[k] * sign * 0.5 * r);
                    pts.push([0, 1, 2].map(|k| base[k] + e1[k] * side * r + e2[k] * t * r));
                    pts.push([0, 1, 2].map(|k| base[k] + e2[k] * side * r + e1[k] * t * r));
                }
            }
            pts
        };
        let rb = d / 2.0 + KEY_PROBE_MARGIN;
        let rt = d / 2.0 + clearance + KEY_PROBE_MARGIN;
        let per = 30usize;
        let mut top_pts: Vec<[f64; 3]> = Vec::with_capacity(per * key_candidates.len());
        let mut bot_pts: Vec<[f64; 3]> = Vec::with_capacity(per * key_candidates.len());
        for &(u, v) in &key_candidates {
            let c = f.world(u, v, parting);
            top_pts.extend(sample(c, rt, 1.0));
            bot_pts.extend(sample(c, rb, -1.0));
        }
        let mut probed_ok = vec![false; key_candidates.len()];
        let (ua, va) = (f.u_axis(), f.v_axis());
        let pv = dir.world(0.0, 0.0, 1.0);
        let toward_pour = [ua.map(|x| -x), va.map(|x| -x), va, ua].map(|outward| dot(outward, pv) > 0.9);
        if !key_candidates.is_empty() {
            let tr = run("inspect.classify_points", json!({"body": top, "points": top_pts}))?;
            let br = run("inspect.classify_points", json!({"body": bottom, "points": bot_pts}))?;
            let tres = tr["results"].as_array().cloned().unwrap_or_default();
            let bres = br["results"].as_array().cloned().unwrap_or_default();
            // A thicker layer over a picked side face can reach into the wall the keys sit in.
            let bound = key_offset_bound(o.shell, d, clearance);
            let mut thicker = if o.support_offset > bound + 1e-9 { side_face_triangles(&mesh, &list, &support_idx, f.normal()) } else { Vec::new() };
            if rectangles && o.support_offset > bound + 1e-9 {
                thicker.extend(support_geom.iter().filter_map(|g| Some((g, g.fp?))).filter(|(_, fp)| dot(fp.n, f.normal()).abs() < 0.999).flat_map(|(g, fp)| {
                    let [a, b, c, d] = support_insert_footprint(g, SupportFootprint::Plate).0[0][..] else { return Vec::new() };
                    let [a, b, c, d] = [a, b, c, d].map(|(u, v)| fp.at(u, v));
                    vec![[a, b, c], [a, c, d]]
                }));
            }
            let reach_silicone = extent_uv + o.support_offset + 0.1;
            let mut by_silicone = vec![false; key_candidates.len()];
            let mut by_void = false;
            for (i, ok) in probed_ok.iter_mut().enumerate() {
                let range = i * per..(i + 1) * per;
                let missed: Vec<[f64; 3]> = range
                    .clone()
                    .filter(|&j| tres.get(j).is_none_or(|r| r["class"] != "inside"))
                    .map(|j| top_pts[j])
                    .chain(range.filter(|&j| bres.get(j).is_none_or(|r| r["class"] != "inside")).map(|j| bot_pts[j]))
                    .collect();
                *ok = missed.is_empty();
                if !*ok {
                    if all_within(&missed, &thicker, reach_silicone) {
                        by_silicone[i] = true;
                    } else {
                        by_void = true;
                    }
                }
            }
            if silicone_costs_a_key(&probed_ok, &by_silicone, &toward_pour) {
                notes.push(format!(
                    "a key left out where the thicker silicone over a supported face reaches it: set Change in silicone over supported faces to {} mm or less to keep it",
                    plan::round(bound)
                ));
            }
            if by_void {
                notes.push("a key left out where a hole or thin wall leaves no material for it".into());
            }
        }
        let valid = placed_keys(&probed_ok, &toward_pour);
        let key_at: Vec<(f64, f64)> = valid.into_iter().map(|i| key_candidates[i]).collect();
        features::keys(&top, bottom, f, &key_at, |_, _| parting, d, clearance)?;
    }

    // A lid for an open pour side: a plate over the whole block with a lip that fits the opening.
    let mut lid: Option<String> = None;
    if o.lid {
        step(0.95, "Making the lid")?;
        let gap = o.door_gap.max(0.2);
        let u_idx = dir.u_axis();
        let v_idx = dir.v_axis();
        let (w0, w1) = (block_top_w, block_top_w + LID_PLATE);
        let (plo, phi) = port_box(dir, wmin[u_idx], wmax[u_idx], wmin[v_idx], wmax[v_idx], w0, w1);
        let plate = host::block(plo, phi, "Lid")?;
        let lip_u0 = min[u_idx] - extent(u_idx) + gap;
        let lip_u1 = max[u_idx] + extent(u_idx) - gap;
        let lip_v0 = min[v_idx] - extent(v_idx) + gap;
        let lip_v1 = max[v_idx] + extent(v_idx) - gap;
        let (l0, l1) = (block_top_w - LID_LIP, block_top_w + 0.5);
        let (llo, lhi) = port_box(dir, lip_u0, lip_u1, lip_v0, lip_v1, l0, l1);
        run("solid.box", json!({
            "length": lhi[0] - llo[0], "width": lhi[1] - llo[1], "height": lhi[2] - llo[2], "corner": llo,
            "operation": "join", "targets": [plate]
        }))?;
        let name = host::rename(&plate, "Lid")?;
        host::colour(&name, LID_COLOUR)?;
        lid = Some(name);
    }

    // A door with a lump in it: it may be one the door's box cut off, so only say so.
    if rectangles {
        let doors: Vec<&str> = door_list.iter().filter_map(|d| d["body"].as_str()).collect();
        if !doors.is_empty() {
            for (door, at) in doors.iter().zip(boxes_and_shells(&doors)?) {
                if at.shells.is_some_and(|n| n > 1) {
                    notes.push(format!("`{door}` is in separate pieces: set Reinforcement footprint to Tight, or turn Doors off, if one of them is loose"));
                }
            }
        }
    }

    // The secondary parting cuts the chosen halves in two along its plane; a half it misses is left
    // as it is (a split that takes nothing ends the run, so it is checked first).
    let mut second_list: Vec<Value> = Vec::new();
    let mut extra_pieces: Vec<String> = Vec::new();
    let mut top_extra: Vec<String> = Vec::new();
    if let Some((origin, normal)) = second_plane {
        step(0.97, "Splitting on the secondary parting")?;
        let mut halves: Vec<(&String, bool)> = Vec::new();
        if o.second_splits != Splits::Bottom {
            halves.push((&top, true));
        }
        if o.second_splits != Splits::Top
            && let Some(b) = bottom.as_ref()
        {
            halves.push((b, false));
        }
        for (half, is_top) in halves {
            let boxes = host::boxes(&[half.as_str()])?;
            let (lo, hi) = boxes[0];
            let side = |p: [f64; 3]| -> f64 { (0..3).map(|i| (p[i] - origin[i]) * normal[i]).sum() };
            let corners = (0..8).map(|k| side([0, 1, 2].map(|i| if k >> i & 1 == 0 { lo[i] } else { hi[i] })));
            let (dmin, dmax) = corners.fold((f64::INFINITY, f64::NEG_INFINITY), |a, d| (a.0.min(d), a.1.max(d)));
            if !(dmin < -0.3 && dmax > 0.3) {
                notes.push(format!("the secondary parting misses `{half}`: it was not split"));
                continue;
            }
            let reply = run("solid.split_body", json!({"body": half, "plane": {"origin": origin, "normal": normal}}))?;
            host::created(&reply, "solid.split_body")?;
            let made: Vec<&str> = reply["created_bodies"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let all: Vec<&str> = std::iter::once(half.as_str()).chain(made.iter().copied()).collect();
            let there = boxes_and_shells(&all)?;
            if rectangles {
                rectangle_check.refuse(&there)?;
            }
            // Usually one more piece; where the plane crosses a hollow half, several, the largest first.
            let size = |b: &BoxAndShells| (0..3).map(|i| b.hi[i] - b.lo[i]).product::<f64>();
            let mut others: Vec<(&str, BoxAndShells)> = made.into_iter().zip(there.into_iter().skip(1)).collect();
            others.sort_by(|a, b| size(&b.1).total_cmp(&size(&a.1)));
            for (n, (other, at)) in others.iter().enumerate() {
                if n > 0 && size(at) < layout::DEBRIS_MM3 {
                    continue;
                }
                let other = host::rename(other, &format!("{half} {}", n + 2))?;
                host::colour(&other, if is_top { TOP_COLOUR } else { BOTTOM_COLOUR })?;
                let mid = [0, 1, 2].map(|i| (at.lo[i] + at.hi[i]) / 2.0);
                let sign = if side(mid) >= 0.0 { 1.0 } else { -1.0 };
                second_list.push(json!({"body": other, "from": half, "slides": normal.map(|x| plan::round(x * sign))}));
                if is_top {
                    top_extra.push(other.clone());
                }
                extra_pieces.push(other);
            }
        }
    }

    host::colour(&top, TOP_COLOUR)?;
    if let Some(b) = &bottom {
        host::colour(b, BOTTOM_COLOUR)?;
    }
    for b in &extra_top {
        host::colour(b, TOP_COLOUR)?;
    }
    for b in &extra_bottom {
        host::colour(b, BOTTOM_COLOUR)?;
    }
    run("appearance.assign", json!({"bodies": [silicone], "color": SILICONE_COLOUR, "opacity": 0.55}))?;
    if o.hide_part {
        host::hide(&[named])?;
    }
    if picked_mesh.is_some() {
        notes.extend(mesh_part::report(picked_mesh.as_slice()).1);
    }
    let mut made: Vec<&str> = vec![&top, &silicone];
    made.extend(bottom.as_deref());
    made.extend(extra_top.iter().map(String::as_str));
    made.extend(extra_bottom.iter().map(String::as_str));
    made.extend(door_list.iter().filter_map(|d| d["body"].as_str()));
    made.extend(insert_bodies.iter().map(String::as_str));
    made.extend(lid.as_deref());
    made.extend(extra_pieces.iter().map(String::as_str));
    if o.lay_out && bottom.is_some() {
        let mut moving: Vec<&str> = vec![&top];
        moving.extend(extra_top.iter().map(String::as_str));
        moving.extend(top_doors.iter().map(String::as_str));
        moving.extend(top_extra.iter().map(String::as_str));
        features::lay_out_bodies(&moving, f, &blk, parting)?;
    }
    // Specks the kernel leaves where cuts meet are not pieces of the mold: take them away.
    let copy = picked_mesh.as_ref().map(|_| part.as_str());
    let keep: Vec<&str> = made.iter().copied().chain(copy).collect();
    let specks = host::specks(&before, layout::DEBRIS_MM3, &keep)?;
    if !specks.is_empty() {
        notes.push(format!("{} speck{} of under {} mmÂ³ left by the cuts removed", specks.len(), if specks.len() == 1 { "" } else { "s" }, layout::DEBRIS_MM3));
    }
    // Last, with the host calls that are left over: the stacked layer takes all it can get, and the
    // mold must come out the same with and without the check.
    let at = check::on_part(parting, bounds.min[2], bounds.max[2], 0.0);
    // No look: a silicone mold tells every undercut as a note anyway.
    let mut first = Check::new(o.check_first, Asked { parts: vec![(named.clone(), at)], solid_copy: copy.map(str::to_string), frame: f, kind: Kind::Silicone, own: Own::AsAsked, draft: None }, |_, _, _| Vec::new());
    first.last_then_remove_copy(0.98, 3)?;
    step(1.0, "Done")?;
    host::reveal(&made)?;

    let (undercut_reply, undercut_note) = features::undercut_report(&survey.grid, f, &undercuts);
    notes.extend(undercut_note.map(|n| n.replace(
        "a rigid casting would lock in the mold there. Cast in a flexible material, try another Opens along or parting, or split the part",
        "the flexible silicone can pull past them, but the rigid mother mold can lock there: try another Opens along or parting, turn on Doors, or split the part",
    )));
    let r = plan::round;
    let ml = silicone_mm3 / 1000.0;
    let side_name = |(a, s): (usize, f64)| format!("{}{}", if s < 0.0 { "-" } else { "+" }, ["X", "Y", "Z"][a]);
    let mut reply = json!({
        "summary": format!(
            "Made {}{} round {named}, with a {} mm silicone layer ({} ml, about {} g to mix){}{}.",
            top, bottom.as_ref().map(|b| format!(" and {b}")).unwrap_or_default(),
            r(o.silicone), r(ml), (ml * o.density * 1.1).ceil(),
            o.exposed.map(|e| format!(", the part's {} face exposed", side_name(e))).unwrap_or_default(),
            o.floor.map(|_| format!(", with a {} mm floor", r(o.floor_thickness))).unwrap_or_default()
        ),
        "part": named,
        "halves": {"top": top, "bottom": bottom},
        "extra_mold_pieces": extra_top.iter().chain(extra_bottom.iter()).collect::<Vec<_>>(),
        "exposed_face": o.exposed.map(side_name),
        "floor": o.floor.map(|e| json!({"side": side_name(e), "thickness": r(o.floor_thickness), "fused": true})),
        "shell_method": if by_offset { "offset" } else if by_prism { "prism" } else if o.method == Method::Loft { "loft" } else { "outline" },
        "outline": if by_offset || by_prism { Value::Null } else { json!({
            "slabs": o.outline_density.slabs(),
            "density": o.outline_density.label(),
            "smooth": outline_smoothed
        }) },
        "prism": if by_prism { json!({"points": prism_points}) } else { Value::Null },
        "silicone": {"body": silicone, "layer_mm": o.silicone, "ml": r(ml), "g": (ml * o.density).round(), "mix_g": (ml * o.density * 1.1).ceil()},
        "opens_along": f.axis_name(),
        "parting_plane": {"origin": f.world(r(uc), r(vc), r(parting)).map(r), "normal": f.normal()},
        "block_mm": [r(wmax[0] - wmin[0]), r(wmax[1] - wmin[1]), r(wmax[2] - wmin[2])],
        "top": if o.open_top { "open" } else { "closed" },
        "pour_from": dir.label(),
        "pour_hole": spout,
        "vents": vents,
        "doors": door_list,
        "inserts": insert_list,
        "support": if o.support.is_empty() { Value::Null } else { json!({
            "style": if plate_style { "plate" } else { "block" },
            "footprint": if o.support_footprint == SupportFootprint::Plate && (o.support_insert || rectangles) { "plate" } else { "tight" },
            "depth_mm": r(o.support_depth),
            "peg_density": o.peg_density.label(),
            "peg_root": if o.peg_anchor == PegRootMode::Stake { "stake" } else { "clamped" },
            "finger_notch": o.finger_notch
        }) },
        "secondary_parting": second_plane.map(|(origin, normal)| json!({"plane": {"origin": origin.map(plan::round), "normal": normal.map(plan::round)}, "pieces": second_list})),
        "lid": lid,
        "undercuts": undercut_reply,
        "notes": notes,
        "host_calls": host::calls(),
    });
    first.tell(&mut reply, &check::none_taken);
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_direction_is_its_biggest_axis_and_sign() {
        assert_eq!(axis_of([0.1, -0.2, -0.9]), (2, -1.0));
        assert_eq!(axis_of([0.0, 1.0, 0.1]), (1, 1.0));
        assert_eq!(axis_of([-0.7, 0.2, 0.1]), (0, -1.0));
    }

    #[test]
    fn the_axes_across_an_axis_are_the_other_two() {
        assert_eq!(across(0), (1, 2));
        assert_eq!(across(2), (0, 1));
    }

    #[test]
    fn pegs_sit_on_a_grid_inside_the_face_and_never_exceed_the_most() {
        // A 30 x 20 face, 2 mm pegs: pitch 6, edges kept 2 mm clear.
        let pts = peg_points([0.0, 0.0], [30.0, 20.0], 2.0, 100);
        assert!(!pts.is_empty());
        for &(x, y) in &pts {
            assert!(x >= 2.0 - 1e-9 && x <= 28.0 + 1e-9 && y >= 2.0 - 1e-9 && y <= 18.0 + 1e-9, "({x}, {y})");
        }
        // Centred: the middle of the points is the middle of the face.
        let (cx, cy) = (pts.iter().map(|p| p.0).sum::<f64>() / pts.len() as f64, pts.iter().map(|p| p.1).sum::<f64>() / pts.len() as f64);
        assert!((cx - 15.0).abs() < 1e-9 && (cy - 10.0).abs() < 1e-9);
        // The cap thins the grid.
        let few = peg_points([0.0, 0.0], [30.0, 20.0], 2.0, 4);
        assert!(!few.is_empty() && few.len() <= 4);
        // A face too small for even one peg gets none.
        assert!(peg_points([0.0, 0.0], [3.0, 3.0], 2.0, 12).is_empty());
    }

    #[test]
    fn peg_density_sets_the_pitch_and_the_most_pegs_of_an_insert() {
        let grid = |size: [f64; 2], density: PegDensity| {
            let at: Vec<[f64; 3]> = peg_spots([0.0, 0.0], size, &[], 2.0, density, density.most()).into_iter().map(|(x, y)| [x, y, 0.0]).collect();
            (at.len(), closest(&at).unwrap())
        };
        // 2 mm pegs on a 24 x 14 face have 20 x 10 for their centres. Sparse, 9 mm apart: 3 x 2.
        // Standard, 6 mm: 4 x 2. Dense, 5 mm: 5 x 3.
        assert_eq!(grid([24.0, 14.0], PegDensity::Sparse), (6, 9.0));
        assert_eq!(grid([24.0, 14.0], PegDensity::Standard), (8, 6.0));
        assert_eq!(grid([24.0, 14.0], PegDensity::Dense), (15, 5.0));
        // A big square plate, 100 x 100 for the centres: sparse is one peg in each corner, and
        // dense the 4 x 4 that fits under 24 (5 x 5 does not), both out to the edges.
        assert_eq!(grid([104.0, 104.0], PegDensity::Sparse), (4, 100.0));
        let (n, apart) = grid([104.0, 104.0], PegDensity::Dense);
        assert!(n == 16 && (apart - 100.0 / 3.0).abs() < 1e-9, "{n} pegs {apart} mm apart");
    }

    #[test]
    fn a_denser_setting_never_gives_fewer_pegs_and_none_breaks_its_limit() {
        for w in (5..200).step_by(3) {
            for h in (5..200).step_by(3) {
                let counts = [PegDensity::Sparse, PegDensity::Standard, PegDensity::Dense].map(|density| {
                    let pts = peg_spots([0.0, 0.0], [w as f64, h as f64], &[], 2.0, density, density.most());
                    assert!(!pts.is_empty() && pts.len() <= density.most(), "{w} x {h} {density:?}: {}", pts.len());
                    assert!(pts.iter().all(|&(x, y)| x >= 2.0 - 1e-6 && x <= w as f64 - 2.0 + 1e-6 && y >= 2.0 - 1e-6 && y <= h as f64 - 2.0 + 1e-6));
                    pts.len()
                });
                assert!(counts[0] <= counts[1] && counts[1] <= counts[2], "{w} x {h}: {counts:?}");
            }
        }
    }

    fn circle(r: f64) -> Vec<(f64, f64)> {
        (0..48).map(|k| (k as f64 * std::f64::consts::TAU / 48.0).sin_cos()).map(|(y, x)| (r * x, r * y)).collect()
    }

    fn ell(size: f64, arm: f64) -> Vec<(f64, f64)> {
        vec![(0.0, 0.0), (size, 0.0), (size, arm), (arm, arm), (arm, size), (0.0, size)]
    }

    #[test]
    fn sparse_and_dense_pegs_keep_their_spacing_and_stay_off_every_edge() {
        let d = 2.0;
        let mut faces: Vec<(String, Vec<Vec<(f64, f64)>>)> = Vec::new();
        for r in 4..60 {
            let r = r as f64;
            faces.push((format!("disc {r}"), vec![circle(r)]));
            faces.push((format!("ring {r}"), vec![circle(r), circle(0.4 * r)]));
            faces.push((format!("ell {r}"), vec![ell(2.0 * r, 0.45 * 2.0 * r)]));
        }
        for (name, outline) in &faces {
            let outer = &outline[0];
            let lo = [0, 1].map(|i| outer.iter().map(|p| [p.0, p.1][i]).fold(f64::INFINITY, f64::min));
            let hi = [0, 1].map(|i| outer.iter().map(|p| [p.0, p.1][i]).fold(f64::NEG_INFINITY, f64::max));
            for density in [PegDensity::Sparse, PegDensity::Dense] {
                for most in [0, 1, 4, density.most()] {
                    let pts = peg_spots(lo, hi, outline, d, density, most);
                    assert!(pts.len() <= most, "{name} {density:?}: {} of {most}", pts.len());
                    for &(u, v) in &pts {
                        assert!(inside_outline(outline, u, v) && edge_distance(outline, u, v) >= d - 0.01, "{name} {density:?}: ({u}, {v})");
                    }
                    let at: Vec<[f64; 3]> = pts.iter().map(|&(x, y)| [x, y, 0.0]).collect();
                    assert!(closest(&at).is_none_or(|x| x >= density.pitch() * d - 1e-6), "{name} {density:?}: {:?}", closest(&at));
                }
            }
            // A face wide enough for a peg gets some, and dense no fewer than sparse.
            let [sparse, dense] = [PegDensity::Sparse, PegDensity::Dense].map(|density| peg_spots(lo, hi, outline, d, density, density.most()).len());
            let wide = match name.split(' ').next() {
                Some("disc") => hi[0] > 2.1,
                Some("ring") => 0.6 * hi[0] > 5.0,
                _ => 0.45 * hi[0] > 5.0,
            };
            assert!(!wide || (sparse > 0 && dense >= sparse), "{name}: {sparse} sparse, {dense} dense");
        }
    }

    #[test]
    fn sparse_and_dense_pegs_reach_the_ends_of_a_long_face() {
        // The footprint read near the middle of a 200 x 20 face stops well short of its ends.
        let bar = vec![vec![(-100.0, -10.0), (100.0, -10.0), (100.0, 10.0), (-100.0, 10.0)]];
        for density in [PegDensity::Sparse, PegDensity::Dense] {
            let pts = peg_spots([-38.0, -10.0], [38.0, 10.0], &bar, 3.0, density, density.most());
            let reach = pts.iter().map(|p| p.0).fold(0.0, f64::max);
            assert!(reach > 80.0, "{density:?} reaches {reach}");
        }
    }

    #[test]
    fn the_room_on_a_face_is_counted_at_its_density_and_a_huge_face_is_no_trouble() {
        // 100 x 100 for the centres: 12 x 12 at 9 mm, 17 x 17 at 6 mm, 21 x 21 at 5 mm.
        let room = |density| peg_room([0.0, 0.0], [104.0, 104.0], &[], 2.0, density);
        assert_eq!([room(PegDensity::Sparse), room(PegDensity::Standard), room(PegDensity::Dense)], [144, 289, 441]);
        // A disc has room for fewer than the square round it.
        assert!(peg_room([-20.0; 2], [20.0; 2], &[circle(20.0)], 2.0, PegDensity::Dense) < peg_room([-20.0; 2], [20.0; 2], &[], 2.0, PegDensity::Dense));
        for density in [PegDensity::Sparse, PegDensity::Standard, PegDensity::Dense] {
            let (lo, hi) = ([0.0; 2], [1e6; 2]);
            let across = 1e6 / (density.pitch() * 1.2);
            let room = peg_room(lo, hi, &[], 1.2, density) as f64;
            assert!((room / (across * across) - 1.0).abs() < 0.1, "{density:?}: {room}");
            assert!((4..=density.most()).contains(&peg_spots(lo, hi, &[], 1.2, density, density.most()).len()));
        }
    }

    #[test]
    fn a_curved_face_counts_the_pegs_its_area_holds() {
        // 5 mm apart on 250 mm² is 10 pegs; 9 mm apart, 3. The smallest face still takes one.
        assert_eq!(curved_room(250.0, 2.0, PegDensity::Dense), 10);
        assert_eq!(curved_room(250.0, 2.0, PegDensity::Sparse), 3);
        assert_eq!(curved_room(1.0, 2.0, PegDensity::Dense), 1);
        // The count before the run leans high: a mesh a little over the real area adds no peg to it.
        for area in 1..2000 {
            let area = area as f64;
            for density in [PegDensity::Sparse, PegDensity::Dense] {
                assert!(curved_most(area, 2.0, density) >= curved_room(1.04 * area, 2.0, density), "{area}");
            }
        }
        assert!(curved_most(f64::INFINITY, 2.0, PegDensity::Dense) > 40);
    }

    #[test]
    fn a_peg_is_two_thirds_as_thick_as_it_is_long_within_its_limits() {
        let close = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9;
        assert!(close(peg_size(4.5, 2.0 / 3.0), (3.0, 2.0)));
        assert!(close(peg_size(3.0, 0.5), (1.5, 1.2)));
        assert!(close(peg_size(30.0, 0.5), (15.0, 6.0)));
    }

    #[test]
    fn a_narrow_ring_gets_a_peg_where_one_fits() {
        let ring = |r: f64| -> Vec<(f64, f64)> { (0..96).map(|k| (k as f64 * std::f64::consts::TAU / 96.0).sin_cos()).map(|(y, x)| (r * x, r * y)).collect() };
        for r in 8..=100 {
            let r = r as f64;
            for spare in [0.1, 0.25, 0.5] {
                let outline = [ring(r), ring(r - 4.0 - spare)];
                for density in [PegDensity::Sparse, PegDensity::Dense] {
                    let pts = peg_spots([-r; 2], [r; 2], &outline, 2.0, density, density.most());
                    assert!(!pts.is_empty() && pts.len() <= density.most(), "{r} mm, {spare} to spare, {density:?}: {}", pts.len());
                    assert!(pts.iter().all(|&(u, v)| inside_outline(&outline, u, v) && edge_distance(&outline, u, v) >= 1.99));
                }
            }
        }
    }

    #[test]
    fn a_run_over_budget_is_only_told_of_settings_it_can_lower() {
        let base = || Spending { method: Some(Method::Loft), on_mesh: false, high_slabs: false, smooth: false, supported: true, pegs: Some(PegDensity::Dense), costly_pegs: false, extras: false, pieces: 2 };
        let dense = ways_to_save(&base());
        assert!(dense.contains("a lower Peg density") && !dense.contains("slab density") && !dense.contains("lid") && !dense.contains("pieces"), "{dense}");
        let sparse = ways_to_save(&Spending { pegs: Some(PegDensity::Sparse), high_slabs: true, extras: true, pieces: 4, ..base() });
        assert!(!sparse.contains("lower Peg density") && sparse.contains("turn Retention pegs off") && sparse.contains("standard slab density") && sparse.contains("lid") && sparse.contains("fewer pieces"), "{sparse}");
        let bare = ways_to_save(&Spending { method: Some(Method::Outline), supported: false, pegs: None, ..base() });
        assert!(!bare.to_lowercase().contains("peg") && !bare.contains("supported") && bare.contains("Simplified prism"), "{bare}");
        for method in [Method::Loft, Method::Outline, Method::Auto] {
            let ways = |on_mesh: bool| ways_to_save(&Spending { method: Some(method), on_mesh, ..base() });
            assert!(ways(false).contains("exact offset") && !ways(true).contains("exact offset"), "{}", ways(true));
        }
        let offset = ways_to_save(&Spending { method: None, costly_pegs: true, ..base() });
        assert!(!offset.contains("exact offset") && !offset.contains("outlines") && offset.contains("clamped roots"), "{offset}");
    }

    #[test]
    fn a_limited_insert_says_which_limit_and_an_unlimited_one_says_nothing() {
        assert_eq!(peg_limit_note("Support insert 1", 20, 24, PegDensity::Dense), None);
        assert_eq!(peg_limit_note("Support insert 1", 24, 24, PegDensity::Dense), None);
        let note = |made, laid, thin| pegs_left_off("Support insert 1", &PegsMade { at: vec![[0.0; 3]; made], laid, thin });
        assert_eq!(note(12, 12, 0), None);
        let hole = note(10, 12, 0).unwrap();
        assert!(hole.contains("10 of 12") && hole.contains("pour hole") && !hole.contains("thin"), "{hole}");
        let thin = note(0, 12, 12).unwrap();
        assert!(thin.contains("0 of 12") && thin.contains("too thin") && !thin.contains("pour hole"), "{thin}");
        let both = note(4, 12, 3).unwrap();
        assert!(both.contains("pour hole") && both.contains("too thin"), "{both}");
        let own = peg_limit_note("Support insert 1", 48, 24, PegDensity::Dense).unwrap();
        assert!(own.contains("about 48") && own.contains("24") && own.contains("one insert"), "{own}");
        let run = peg_limit_note("Support insert 2", 48, 16, PegDensity::Dense).unwrap();
        assert!(run.contains("16") && run.contains("40"), "{run}");
    }

    #[test]
    fn plate_footprint_is_the_bounding_rectangle_of_the_face_outline() {
        let outline = vec![vec![(-1.0, -2.0), (3.0, -2.0), (2.0, 4.0), (-1.0, 3.5)]];
        let g = SupportGeom { fp: None, lo: [-1.0, -2.0], hi: [3.0, 4.0], area: 24.0, outline: outline.clone(), flatten: Vec::new() };
        let (plate, lo, hi) = support_insert_footprint(&g, SupportFootprint::Plate);
        assert_eq!((lo, hi), ([-1.0, -2.0], [3.0, 4.0]));
        assert_eq!(plate, vec![vec![(-1.0, -2.0), (3.0, -2.0), (3.0, 4.0), (-1.0, 4.0)]]);
        let (tight, _, _) = support_insert_footprint(&g, SupportFootprint::Tight);
        assert_eq!(tight, outline);
    }

    #[test]
    fn the_insert_slab_budget_prices_every_outline_loop_and_region() {
        let fp = Some(FacePlane { c: [0.0; 3], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] });
        let square = |u: f64, v: f64| vec![(u, v), (u + 1.0, v), (u + 1.0, v + 1.0), (u, v + 1.0)];
        let geom = |outline: Vec<Vec<(f64, f64)>>| SupportGeom { fp, lo: [0.0; 2], hi: [80.0, 5.0], area: 1.0, outline, flatten: Vec::new() };
        // One outer loop: sketch create, one line, finish, extrude and history clean-up.
        let single = geom(vec![square(0.0, 0.0)]);
        assert_eq!(support_insert_prism_calls(&single, SupportFootprint::Tight), 5);
        // Outer loop with one hole: one region, two lines.
        let ring = geom(vec![vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)], vec![(3.0, 3.0), (3.0, 7.0), (7.0, 7.0), (7.0, 3.0)]]);
        assert_eq!(support_insert_prism_calls(&ring, SupportFootprint::Tight), 6);
        // Two disjoint outer loops: two regions, each with its own sketch/extrusion/history.
        let split = geom(vec![square(0.0, 0.0), square(5.0, 0.0)]);
        assert_eq!(support_insert_prism_calls(&split, SupportFootprint::Tight), 4 * 2 + 2);
        // A 12-pin face: outer plus 12 hole loops, one region: 4 + 13 calls (17, not 5).
        let pins: Vec<_> = (0..12)
            .map(|k| {
                let u = k as f64 * 5.0 + 1.0;
                vec![(u, 1.0), (u, 2.0), (u + 1.0, 2.0), (u + 1.0, 1.0)]
            })
            .collect();
        let mut studded = vec![vec![(0.0, 0.0), (80.0, 0.0), (80.0, 5.0), (0.0, 5.0)]];
        studded.extend(pins);
        let studded = geom(studded);
        assert_eq!((studded.outline.len(), keepout::grouped(&studded.outline).len()), (13, 1));
        assert_eq!(support_insert_prism_calls(&studded, SupportFootprint::Tight), 17);
        // The Plate footprint is always one bounding rectangle loop.
        assert_eq!(support_insert_prism_calls(&studded, SupportFootprint::Plate), 5);
        // No mesh outline: the slab is cut as one box.
        let empty = geom(Vec::new());
        assert_eq!(support_insert_prism_calls(&empty, SupportFootprint::Tight), 1);
        assert_eq!(support_insert_prism_calls(&empty, SupportFootprint::Plate), 1);
        // On a tilted face that box is turned to the face too.
        let (n, e1) = ([0.6, 0.0, 0.8], [0.8, 0.0, -0.6]);
        let tilted = SupportGeom { fp: Some(FacePlane { c: [0.0; 3], n, e1, e2: [0.0, 1.0, 0.0] }), ..empty };
        assert_eq!(support_insert_prism_calls(&tilted, SupportFootprint::Tight), 2);
    }

    #[test]
    fn both_call_budgets_follow_the_multi_loop_insert_slab_cost() {
        let o = Options::read(&json!({
            "shell_method": "outline",
            "silicone_wall": 4,
            "keys": false,
            "doors": false,
            "pegs": false
        }))
        .unwrap();
        let fp = Some(FacePlane { c: [15.0, 10.0, 10.0], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] });
        let geom = |outline: Vec<Vec<(f64, f64)>>| SupportGeom { fp, lo: [-15.0, -10.0], hi: [15.0, 10.0], area: 1.0, outline, flatten: Vec::new() };
        let single = geom(vec![vec![(-15.0, -10.0), (15.0, -10.0), (15.0, 10.0), (-15.0, 10.0)]]);
        let pins: Vec<_> = (0..12)
            .map(|k| {
                let u = k as f64 * 2.0 - 12.0;
                vec![(u, -1.0), (u + 0.5, -1.0), (u + 0.5, 1.0), (u, 1.0)]
            })
            .collect();
        let mut studded = vec![vec![(-15.0, -10.0), (15.0, -10.0), (15.0, 10.0), (-15.0, 10.0)]];
        studded.extend(pins);
        let studded = geom(studded);
        let mesh = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let local = mesh.local(o.frame);
        let (lo, hi) = local.bounds();
        let bounds = Bounds { min: lo, max: hi };
        let delta = support_insert_prism_calls(&studded, SupportFootprint::Tight) - support_insert_prism_calls(&single, SupportFootprint::Tight);
        assert_eq!(delta, 12);
        fn one(g: &SupportGeom) -> RunCuts<'_> {
            RunCuts { support_geom: std::slice::from_ref(g), placed: 0, doors: None, probed: 0, by_offset: false }
        }
        let tail = |g: &SupportGeom| outline_tail_reserve(&o, &one(g)).most;
        assert_eq!(tail(&studded) - tail(&single), delta);
        let estimate = |g: &SupportGeom| estimate_run_calls(&o, &one(g), 9, &local, &bounds).unwrap().0.most;
        assert_eq!(estimate(&studded) - estimate(&single), delta);
        // The rectangular Plate footprint keeps the single-round slab cost in both budgets.
        let mut plate_o = o.clone();
        plate_o.support_footprint = SupportFootprint::Plate;
        let plate = geom(studded.outline.clone());
        let plate_tail = outline_tail_reserve(&plate_o, &one(&plate)).most;
        assert_eq!(plate_tail, tail(&single));
        let plate_estimate = estimate_run_calls(&plate_o, &one(&plate), 9, &local, &bounds).unwrap().0.most;
        assert_eq!(plate_estimate, estimate(&single));
    }

    /// A box part from the origin and its faces as `model.faces` lists a box: +Z, +Y, -X, -Y, +X, -Z.
    fn box_part(size: [f64; 3]) -> (Mesh, Bounds, Vec<Value>) {
        let mesh = crate::mesh::tests::cuboid([0.0; 3], size);
        let faces = [(2, 1.0), (1, 1.0), (0, -1.0), (1, -1.0), (0, 1.0), (2, -1.0)]
            .into_iter()
            .map(|(axis, sign): (usize, f64)| {
                let (mut n, mut c) = ([0.0; 3], size.map(|s| s / 2.0));
                n[axis] = sign;
                c[axis] = if sign > 0.0 { size[axis] } else { 0.0 };
                let (a, b) = across(axis);
                json!({"surface_type": "plane", "plane_normal": n, "centroid": c, "point": c, "area": size[a] * size[b]})
            })
            .collect();
        (mesh, Bounds { min: [0.0; 3], max: size }, faces)
    }

    /// The estimate `make` works out for a box part, with the `made` calls it has made by then.
    fn box_estimate(size: [f64; 3], params: &Value, faces: &[usize], by_offset: bool, made: usize) -> Calls {
        let o = Options::read(params).unwrap();
        let (mesh, bounds, list) = box_part(size);
        let mut geoms = support_geoms(&list, faces, &mesh, [0, 1, 2].map(|i| bounds.mid(i))).unwrap();
        if outline_flattens_support(&o, faces, by_offset) {
            for g in &mut geoms {
                g.flatten = flatten_footprint(&o, &mesh, g, "supported face", &mut work()).unwrap();
            }
        }
        let local = mesh.local(o.frame);
        let (min, max) = local.bounds();
        let bounds = Bounds { min, max };
        let survey = Survey::new(&local, bounds, GRID);
        let undercuts = survey.undercuts(|_, _| bounds.mid(2));
        let inserts = if o.support_insert { faces.len() } else { 0 };
        let doors = door_regions(&o, &survey, &undercuts, inserts).map(|(_, regions)| regions.len());
        let probed = backing_probes(&o, &mesh, &list, faces, &geoms).iter().flatten().count();
        let cuts = RunCuts { support_geom: &geoms, placed: 0, doors, probed, by_offset };
        estimate_run_calls(&o, &cuts, made, &local, &bounds).unwrap().0
    }

    /// The size of a part in tests/ that is a plain box.
    fn box_size(design: &str) -> Option<[f64; 3]> {
        match design {
            "block.sc" => Some([30.0, 20.0, 10.0]),
            "big-block.sc" => Some([100.0, 90.0, 80.0]),
            _ => None,
        }
    }

    #[test]
    fn every_pinned_call_count_lies_between_the_certain_and_the_most_calls() {
        // What the estimate is worked out from in each case that pins its `host_calls`, read from
        // the run: the calls made before the estimate, the places that lock, and the calls a layer
        // that is not by offset takes. The estimate of a box part works out the last two itself.
        let facts: &[(&str, usize, Option<usize>, Option<usize>)] = &[
            ("big-block-support-both-locks", 10, Some(0), None),
            ("big-block-support-doors-off", 10, None, None),
            ("big-block-support-four-faces-vents", 10, None, None),
            ("big-block-support-six-faces", 10, None, None),
            ("block-20-prism", 8, Some(0), Some(6)),
            ("block-blind-pocket-exposed-top-floor", 9, Some(0), None),
            ("block-exposed-top-floor-pour-16", 9, Some(0), None),
            ("block-exposed-top-floor-manual-pour-16", 9, Some(0), None),
            ("block-exposed-top-floor-thicker-side-pour-24", 10, None, None),
            ("block-open-top-offset-support-plate-thinner", 9, None, None),
            ("block-open-top-offset-support-thinner", 9, None, None),
            ("block-open-top-outline-support-plate-thinner", 9, None, Some(102)),
            ("block-open-top-outline-support-thinner", 9, None, Some(102)),
            ("block-loft-defaults", 8, Some(0), Some(93)),
            ("block-loft-dense", 8, Some(0), Some(145)),
            ("block-loft-support-thick", 9, Some(0), Some(93)),
            ("block-loft", 8, Some(0), Some(93)),
            ("block-outline-dense-floor-max-pieces", 8, Some(0), Some(162)),
            ("block-outline-dense-support-doors-off", 9, None, Some(162)),
            ("block-outline-support-notch", 9, Some(0), Some(102)),
            ("block-prism-defaults", 8, Some(0), Some(6)),
            ("block-prism", 8, Some(0), Some(6)),
            ("block-side-pour-open", 8, Some(0), Some(102)),
            ("channel-one-wall-support", 9, None, None),
            ("comb-outline", 8, Some(0), Some(102)),
            ("cone-curved-support", 10, Some(0), None),
            ("cone-prism", 8, None, Some(6)),
            ("cup-exposed-floor-pour-minus-z", 9, None, None),
            ("cylinder-floor-3-curved-support", 9, None, None),
            ("cylinder-open-top-curved-support-thinner", 9, None, None),
            ("figure-sphere-support", 11, Some(1), None),
            ("hollow-box-prism", 8, Some(1), Some(6)),
            ("l-block-insert-rectangle-thicker", 10, None, None),
            ("l-block-no-insert-rectangle", 10, None, None),
            ("l-block-no-insert-rectangle-exposed", 10, None, None),
            ("l-block-no-insert-rectangle-exposed-outline", 9, None, Some(102)),
            ("l-block-no-insert-rectangle-least-wall", 10, None, None),
            ("l-block-no-insert-rectangle-two-faces", 10, None, None),
            ("pawn-curved-sphere-support", 10, Some(1), None),
            ("pawn-curved-support-no-insert", 10, Some(1), None),
            ("pawn-curved-support-no-pegs", 10, Some(1), None),
            ("pawn-curved-support-thicker", 10, Some(1), None),
            ("pawn-curved-support-thinner", 10, Some(1), None),
            ("pawn-curved-support-zero", 10, Some(1), None),
            ("pawn-mixed-support-thinner", 10, Some(1), None),
            ("pawn-mixed-support", 10, Some(1), None),
            ("prism-200-auto-outline", 9, Some(0), Some(102)),
            ("prism-200-prism", 8, Some(0), Some(6)),
            ("raw-sweep-corner-loft", 10, Some(4), Some(106)),
            ("raw-sweep-corner-outline-smooth-high", 10, Some(4), Some(166)),
            ("raw-sweep-corner-outline-smooth", 10, Some(4), Some(106)),
            ("raw-sweep-corner-outline", 10, Some(4), Some(102)),
            ("raw-sweep-corner-prism", 10, Some(4), Some(6)),
            ("raw-sweep-corner", 11, Some(4), Some(102)),
            ("ring-torus-support", 10, Some(3), None),
            ("support-offset-keys-build", 10, None, None),
            ("slant-then-step-offset-support", 9, None, None),
            ("slant-then-step-outline-support", 9, None, Some(102)),
            ("sweep-corner-loft", 8, Some(0), Some(93)),
            ("thin-fin-outline-smooth-fallback", 8, Some(0), Some(162)),
            ("thin-fin-prism", 8, Some(0), Some(6)),
            ("tube-curved-support", 10, Some(3), None),
            ("chess-pawn-auto-offset", 9, Some(4), None),
            ("conical-pit-auto-offset", 9, Some(0), None),
            ("drafted-fin-loft", 8, Some(0), Some(106)),
            ("drafted-fin-outline", 8, Some(0), Some(102)),
            ("figure-loft", 8, Some(1), Some(95)),
            ("flange-loft", 8, Some(0), Some(94)),
            ("game-pawn-loft", 8, Some(1), Some(93)),
            ("gutter-block-auto-outline", 21, Some(1), Some(102)),
            ("hollow-box-auto-outline", 9, Some(1), Some(102)),
            ("lid-auto-outline", 9, Some(0), Some(102)),
            ("mesh-figure", 13, Some(1), Some(102)),
            ("posts-10-apart-auto-outline", 9, Some(0), Some(102)),
            ("round-ended-bar-auto-offset", 10, Some(0), None),
            ("round-ended-slot-auto-outline", 10, Some(0), Some(102)),
            ("tapered-hole-auto-outline", 9, Some(0), Some(102)),
            ("tubes-10-apart-auto-outline", 9, Some(0), Some(102)),
            ("two-legs-loft", 8, Some(0), Some(146)),
            ("two-legs-outline-smooth", 8, Some(0), Some(146)),
        ];
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        let mut checked = Vec::new();
        for file in std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()) {
            if file.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let case: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
            let Some(pinned) = case["expect"]["reply"]["result"]["host_calls"].as_u64().filter(|_| case["entry"] == "silicone-mold") else { continue };
            let (pinned, file) = (pinned as usize, file.file_stem().unwrap().to_string_lossy().into_owned());
            let name = file.strip_prefix("silicone-mold-").unwrap();
            let &(_, made, doors, layer) = facts.iter().find(|f| f.0 == name).unwrap_or_else(|| panic!("{name} pins host_calls: add what its run is made of here"));
            let o = Options::read(&case["params"]).unwrap();
            let faces: Vec<usize> = o.support.iter().map(|f| f["index"].as_u64().unwrap() as usize).collect();
            let calls = if let Some(size) = box_size(case["design"].as_str().unwrap()) {
                box_estimate(size, &case["params"], &faces, layer.is_none(), made)
            } else {
                // The supported faces of the other parts are curved, or backed as if they were, but
                // for the flat step and slant, the channel's wall and the L block's sides: a loop each,
                // and only the last face picked is probed.
                let mut geom = SupportGeom { fp: None, lo: [0.0; 2], hi: [0.0; 2], area: 1.0, outline: Vec::new(), flatten: Vec::new() };
                let mut probed = if o.support_insert && o.support_offset >= 0.0 { faces.len() } else { 0 };
                if ["step-beside-a-slant.sc", "channel-23-wide.sc", "l-block.sc"].iter().any(|d| case["design"] == *d) {
                    geom.fp = Some(FacePlane { c: [0.0; 3], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] });
                    geom.outline = vec![vec![(-5.0, -30.0), (5.0, -30.0), (5.0, 30.0), (-5.0, 30.0)]];
                    geom.flatten = if layer.is_some() { geom.outline.clone() } else { Vec::new() };
                    probed = usize::from(o.support_insert);
                }
                let cuts = RunCuts { support_geom: &vec![geom; faces.len()], placed: 0, doors, probed, by_offset: layer.is_none() };
                let grown = layer.map_or_else(|| offset_layer_calls(&o, &cuts), sure);
                sure(made) + before_layer_calls(&o, &cuts) + grown + outline_tail_reserve(&o, &cuts)
            };
            assert!(calls.least <= pinned && pinned <= calls.most, "{name}: {pinned} is not in {calls:?}");
            checked.push(name.to_string());
        }
        assert_eq!(checked.len(), facts.len());
    }

    #[test]
    fn a_backing_insert_needs_a_share_of_its_place_to_be_mold() {
        // A 1.5 mm plate, from the measured shares: slivers round a 3.5 mm rim (0.6 %), then the
        // boundary, then a face under a 1 mm boss and a 6 mm rim (33 % and more).
        let plate = |inside: usize| backed(inside, 240, 1.5, 10.0, true);
        assert!(!plate(0) && !plate(2) && !plate(35));
        assert!(plate(36) && plate(80) && plate(240));
        // Nothing to look at is nothing to cut.
        assert!(!backed(0, 0, 1.5, 10.0, true));
        // One that follows its face is looked for from the face on, 8 mm for a 3 mm insert.
        assert!(backed(14, 240, 8.0, 3.0, true) && !backed(13, 240, 8.0, 3.0, true));
        // With nothing rising from the face, only a hole that takes all of it counts.
        assert!(backed(1, 240, 1.5, 10.0, false) && !backed(0, 240, 1.5, 10.0, false));
        // A block behind a tall boss runs 40 mm out, through silicone, to a 10 mm wall: it needs the
        // same 1.5 mm of it as one that is only as deep as the wall.
        assert!(backed(9, 240, 40.0, 10.0, true) && !backed(8, 240, 40.0, 10.0, true));
        assert!(backed(36, 240, 10.0, 10.0, true) && !backed(35, 240, 10.0, 10.0, true));
    }

    #[test]
    fn a_narrow_rim_is_looked_at_all_round_and_through_the_depth() {
        let fp = FacePlane { c: [30.0, 20.0, 10.0], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] };
        let rect = |x: f64, y: f64| vec![(-x, -y), (x, -y), (x, y), (-x, y)];
        // As `plane_footprint` leaves a face whose corners are all far from its middle.
        let (lo, hi) = ([-11.8; 2], [11.8; 2]);
        let g = SupportGeom { fp: Some(fp), lo, hi, area: 1.0, outline: vec![rect(30.0, 20.0), rect(28.0, 18.0)], flatten: Vec::new() };
        let at = flat_backing_points(&fp, &g, SupportFootprint::Tight);
        assert_eq!(at.len(), BACKING_POINTS);
        let count = |on: &dyn Fn([f64; 3], f64) -> bool| at.iter().filter(|((p, _), w)| on(*p, *w)).count() as f64 / at.len() as f64;
        assert_eq!(count(&|p, _| (p[0] - 30.0).abs() >= 28.0 || (p[1] - 20.0).abs() >= 18.0), 1.0);
        // The four sides by their areas, corners counted with both, and a third of the depth.
        for (share, want) in [
            (count(&|p, _| p[0] < 2.0), 80.0 / 384.0),
            (count(&|p, _| p[0] > 58.0), 80.0 / 384.0),
            (count(&|p, _| p[1] < 2.0), 120.0 / 384.0),
            (count(&|p, _| p[1] > 38.0), 120.0 / 384.0),
            (count(&|_, w| w > 2.0 / 3.0), 1.0 / 3.0),
        ] {
            assert!((share - want).abs() < 0.05, "{share} is not near {want}");
        }
    }

    #[test]
    fn a_curved_face_is_looked_at_over_its_own_triangles() {
        // The side of a cylinder 6 mm in radius and 8 mm high, and nothing else.
        let ring = |z: f64| (0..48).map(move |k| (k as f64 * std::f64::consts::TAU / 48.0).sin_cos()).map(move |(s, c)| [6.0 * c, 6.0 * s, z]);
        let mesh = Mesh {
            points: ring(4.0).chain(ring(12.0)).collect(),
            triangles: (0..48).flat_map(|k| [[k, (k + 1) % 48, 48 + k], [(k + 1) % 48, 48 + (k + 1) % 48, 48 + k]]).collect(),
            shift: [0.0; 3],
        };
        let side = json!({"surface_type": "cylinder", "point": [6.0, 0.0, 8.0], "cylinder": {"origin": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0], "radius": 6.0}});
        let at = curved_backing_points(&mesh, 3, &side).unwrap();
        assert_eq!(at.len(), BACKING_POINTS);
        for ((p, n), _) in &at {
            assert!((p[0].hypot(p[1]) - 6.0).abs() < 0.05 && (4.0..=12.0).contains(&p[2]), "{p:?}");
            assert!(n[2].abs() < 1e-9 && (n[0] * p[0] + n[1] * p[1]) / p[0].hypot(p[1]) > 0.99, "{n:?}");
        }
        let low = at.iter().filter(|((p, _), _)| p[2] < 6.0).count();
        let front = at.iter().filter(|((p, _), _)| p[1] < 0.0).count();
        assert!((48..=72).contains(&low) && (108..=132).contains(&front), "{low} {front}");
        // A free-form face's triangles can't be told apart.
        assert!(curved_backing_points(&mesh, 3, &json!({"surface_type": "other", "point": [6.0, 0.0, 8.0]})).is_none());
    }

    #[test]
    fn only_a_face_the_silicone_a_hole_or_an_open_side_can_reach_is_looked_at() {
        let probed = |size: [f64; 3], boss: Option<f64>, params: Value| {
            let o = Options::read(&params).unwrap();
            let (mut mesh, bounds, list) = box_part(size);
            if let Some(h) = boss {
                let top = size[2];
                mesh = Mesh::merged(&[mesh, crate::mesh::tests::cuboid([10.0, 10.0, top], [20.0, 20.0, top + h])]);
            }
            let geoms = support_geoms(&list, &[0], &mesh, [0, 1, 2].map(|i| bounds.mid(i))).unwrap();
            backing_probes(&o, &mesh, &list, &[0], &geoms).remove(0).map(|p| (p.at.len(), p.rises))
        };
        let big = [100.0, 90.0, 80.0];
        assert_eq!(probed(big, None, json!({})), None);
        assert_eq!(probed(big, Some(1.0), json!({})), Some((BACKING_POINTS, true)));
        assert_eq!(probed(big, Some(1.0), json!({"support_insert": false})), None);
        for open in [json!({"top": "open"}), json!({"exposed_face": "-Z"}), json!({"support_footprint": "plate"}), json!({"pour_diameter": 60})] {
            assert_eq!(probed(big, None, open), Some((BACKING_POINTS, false)));
        }
        // The pour hole alone can take the whole of a small face.
        assert_eq!(probed([5.0; 3], None, json!({})), Some((BACKING_POINTS, false)));
    }

    #[test]
    fn a_backing_insert_on_the_open_or_exposed_side_needs_silicone_to_back_and_mold_to_be_cut_from() {
        let (mesh, _, list) = box_part([30.0, 20.0, 10.0]);
        let part = [30.0, 20.0, 10.0];
        let curved = SupportGeom { fp: None, lo: [0.0; 2], hi: [0.0; 2], area: 1.0, outline: Vec::new(), flatten: Vec::new() };
        let says = |params: Value, face: usize, with_curved: bool, max: [f64; 3]| {
            let mut geoms = support_geoms(&list, &[face], &mesh, [15.0, 10.0, 5.0]).unwrap();
            if with_curved {
                geoms.push(curved.clone());
            }
            check_support_sides(&Options::read(&params).unwrap(), &geoms, [0.0; 3], max).err().map(|e| format!("{e:?}"))
        };
        let flat = |params: Value, face: usize| says(params, face, false, part);
        let refused = |text: Option<String>, why: &str| assert!(text.as_ref().is_some_and(|t| t.contains(why)), "{text:?} does not say {why}");
        // The open top: only thinner silicone leaves mold under the opening.
        let open = |offset: f64| json!({"top": "open", "support_offset": offset, "keys": false});
        refused(flat(open(0.0), 0), "make Change in silicone over supported faces negative");
        refused(flat(open(2.0), 0), "inside the 7 mm of silicone");
        refused(flat(open(-0.04), 0), "open top");
        assert_eq!(flat(open(-1.0), 0), None);
        assert_eq!(says(open(-1.0), 0, true, part), None);
        refused(flat(json!({"top": "open", "pour_from": "+X"}), 4), "open top");
        // The exposed side has no silicone to back, whatever closes it and however the insert is made.
        for offset in [-4, 0, 2] {
            refused(flat(json!({"exposed_face": "-Z", "support_offset": offset, "keys": false}), 5), "no silicone over it for an insert to back");
            for (thickness, style) in [(3, "block"), (12, "block"), (12, "plate")] {
                let floor = json!({"floor": true, "floor_face": "-Z", "floor_thickness": thickness, "support_offset": offset, "support_style": style, "keys": false});
                refused(flat(floor.clone(), 5), "no silicone over it for an insert to back");
                refused(says(floor.clone(), 5, true, part), "no silicone over it for an insert to back");
                assert_eq!(says(floor, 4, true, part), None);
            }
        }
        // Another side, no insert, or a step below the top of a higher part.
        assert_eq!(flat(open(0.0), 4), None);
        assert_eq!(flat(json!({"exposed_face": "-Z"}), 0), None);
        assert_eq!(flat(json!({"top": "open", "support_insert": false}), 0), None);
        assert_eq!(says(open(0.0), 0, false, [30.0, 20.0, 16.0]), None);
    }

    #[test]
    fn a_face_is_left_unlooked_at_only_when_nothing_can_take_its_mold() {
        let square = |r: f64| vec![(-r, -r), (r, -r), (r, r), (-r, r)];
        let geom = |outline: Vec<Vec<(f64, f64)>>| SupportGeom { fp: None, lo: [-1.0; 2], hi: [1.0; 2], area: 1.0, outline, flatten: Vec::new() };
        let sure = |params: Value, g: &SupportGeom, conformal: bool, rises: bool| surely_backed(&Options::read(&params).unwrap(), g, conformal, rises, Some(0.0));
        // Pour 10 and two vents of 3 take at most 16 mm across the 141 mm diagonal: 23 % of the face.
        let big = geom(vec![square(50.0)]);
        assert!(sure(json!({}), &big, false, false));
        assert!(!sure(json!({}), &big, false, true), "something rises");
        assert!(!sure(json!({}), &geom(Vec::new()), false, false), "no outline");
        assert!(!sure(json!({"top": "open"}), &big, false, false), "open top");
        assert!(!sure(json!({"exposed_face": "-X"}), &big, false, false), "exposed side");
        assert!(!sure(json!({"floor": true}), &big, false, false), "floor");
        // The rectangle can reach past the face; an insert that follows the face never uses it.
        assert!(!sure(json!({"support_footprint": "plate"}), &big, false, false), "rectangle");
        assert!(sure(json!({"support_footprint": "plate"}), &big, true, false));
        // The holes, over the outline's own diagonal and area: 85 % of 10,000 mm2 is 60.1 mm across.
        assert!(sure(json!({"pour_diameter": 60, "vents": 0}), &big, false, false));
        assert!(!sure(json!({"pour_diameter": 61, "vents": 0}), &big, false, false), "pour hole");
        assert!(sure(json!({"vents": 8, "vent_diameter": 6}), &big, false, false));
        assert!(!sure(json!({"vents": 8, "vent_diameter": 7}), &big, false, false), "vents");
        let picked = vec![json!([0, 0, 0]); 8];
        assert!(!sure(json!({"vents": 0, "vents_at": picked, "vent_diameter": 7}), &big, false, false), "picked vents");
        assert!(!sure(json!({}), &geom(vec![square(50.0), square(45.0)]), false, false), "a rim's area");
    }

    #[test]
    fn the_refusal_names_the_cause_and_offers_only_what_helps() {
        let text = |params: Value, cause: NoBacking, conformal: bool| {
            let text = format!("{:?}", no_backing_error(&Options::read(&params).unwrap(), 2, cause, conformal));
            assert!(text.contains("supported face 2 has") && text.to_lowercase().contains("turn backing insert off"), "{text}");
            text
        };
        let offers = |params: Value, cause: NoBacking, conformal: bool| {
            let t = text(params, cause, conformal);
            (t.contains("Monolithic block"), t.contains("Peg root"))
        };
        let plate = json!({"support_style": "plate"});
        assert_eq!(offers(plate.clone(), NoBacking::Silicone, false), (true, false));
        assert_eq!(offers(json!({"support_style": "plate", "peg_anchor": "stake"}), NoBacking::Silicone, false), (true, true));
        assert_eq!(offers(plate.clone(), NoBacking::Opening, false), (false, false));
        assert_eq!(offers(plate.clone(), NoBacking::Silicone, true), (false, false));
        assert_eq!(offers(json!({}), NoBacking::Silicone, false), (false, false));
        // Another insert's fault: it is named, and the silicone is not blamed. What always works comes
        // first; the other order only may, as that face can want the same mold.
        let insert = |number: usize, faces: &[usize]| {
            let error = no_backing_error(&Options::read(&plate).unwrap(), number, NoBacking::Inserts(faces.to_vec()), false);
            let text = format!("{error:?}");
            assert!(!text.contains("rises") && !text.contains("Monolithic block"), "{text}");
            let (cause, ways) = text.split_once("backing insert: the ").unwrap().1.split_once(". Leave ").unwrap();
            let (leave, order) = ways.split_once(" out of Faces needing solid support, or turn Backing insert off. Picking this face before ").unwrap();
            (cause.to_string(), leave.to_string(), order.split('"').next().unwrap().to_string())
        };
        let one = "that one can also work, if enough mold is then left behind that one";
        let more = "those can also work, if enough mold is then left behind them";
        let says = |cause: &str, leave: &str, order: &str| (cause.to_string(), leave.to_string(), order.to_string());
        assert_eq!(insert(2, &[1]), says("insert behind supported face 1 takes the space behind it", "one of the two", one));
        assert_eq!(insert(3, &[2]), says("insert behind supported face 2 takes the space behind it", "one of the two", one));
        // With face 1 left out, face 2's insert could take what it took.
        assert_eq!(insert(3, &[1]), says("insert behind supported face 1 takes the space behind it", "this face", one));
        assert_eq!(insert(3, &[1, 2]), says("inserts behind supported faces 1 and 2 take the space behind it", "this face", more));
        assert_eq!(insert(5, &[1, 2, 4]), says("inserts behind supported faces 1, 2 and 4 take the space behind it", "this face", more));
    }

    #[test]
    fn the_inserts_named_are_those_that_took_enough_mold() {
        // Three faces picked, something rising from the third, 240 points through a 1.5 mm plate: it
        // needs 36 of them in the mold.
        let enough = |inside: usize| backed(inside, 240, 1.5, 10.0, true);
        assert_eq!(takers(10, &[5, 30], enough), Some(vec![2]));
        assert_eq!(takers(10, &[30, 5], enough), Some(vec![1]));
        assert_eq!(takers(10, &[27, 26], enough), Some(vec![1]));
        // Neither gives enough back alone, so both are named.
        assert_eq!(takers(10, &[15, 20], enough), Some(vec![1, 2]));
        assert_eq!(takers(0, &[20, 3, 20], enough), Some(vec![1, 3]));
        // Not enough between them: the silicone's fault.
        assert_eq!(takers(10, &[10, 15], enough), None);
        assert_eq!(takers(10, &[], enough), None);
        // With nothing rising, an insert that took any of it is enough to name; one that took none is not.
        let any = |inside: usize| backed(inside, 240, 1.5, 10.0, false);
        assert_eq!(takers(0, &[0, 1], any), Some(vec![2]));
        assert_eq!(takers(0, &[0, 0], any), None);
    }

    #[test]
    fn a_face_is_looked_at_when_an_earlier_insert_can_take_its_mold() {
        // A step with a wall up from it to a slant, 60 mm long: nothing rises past the slant, but
        // the block behind the step runs up past it.
        let plane = |c: [f64; 3], n: [f64; 3], e1: [f64; 3], half: f64| {
            let r = vec![(-half, -30.0), (half, -30.0), (half, 30.0), (-half, 30.0)];
            let fp = FacePlane { c, n, e1, e2: cross(n, e1) };
            SupportGeom { fp: Some(fp), lo: [-half, -30.0], hi: [half, 30.0], area: 1.0, outline: vec![r], flatten: Vec::new() }
        };
        let mesh = Mesh::merged(&[
            crate::mesh::tests::cuboid([-13.0, 0.0, -10.0], [35.0, 60.0, 0.0]),
            crate::mesh::tests::cuboid([-13.0, 0.0, 0.0], [0.0, 60.0, 35.0]),
        ]);
        let h = std::f64::consts::FRAC_1_SQRT_2;
        let step = plane([17.5, 30.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], 17.5);
        let slant = plane([-3.5, 30.0, 38.5], [h, 0.0, h], [h, 0.0, -h], 4.95);
        let o = Options::read(&json!({"silicone_wall": 10, "pour_diameter": 6, "vents": 0})).unwrap();
        let probed = |geoms: &[SupportGeom]| -> Vec<bool> {
            let faces: Vec<usize> = (0..geoms.len()).collect();
            let list = vec![json!({"surface_type": "other"}); geoms.len()];
            backing_probes(&o, &mesh, &list, &faces, geoms).iter().map(Option::is_some).collect()
        };
        assert_eq!(probed(&[slant.clone()]), [false]);
        assert_eq!(probed(&[slant.clone(), step.clone()]), [false, true]);
        assert_eq!(probed(&[step.clone(), slant.clone()]), [true, true]);
        // It need not be the one just before.
        let back = plane([-13.0, 30.0, 12.5], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], 22.5);
        assert_eq!(probed(&[back.clone(), slant.clone()]), [false, false]);
        assert_eq!(probed(&[step, back, slant.clone()]), [true, true, true]);
        // An earlier face with no outline is boxed, past its edges.
        let boxed = SupportGeom { outline: Vec::new(), ..slant.clone() };
        assert_eq!(probed(&[boxed, slant]), [true, true]);
    }

    #[test]
    fn a_narrow_face_is_looked_at_when_the_pockets_beside_it_can_meet() {
        // 1 mm wide with next to no pour hole: nothing takes its mold but a pocket 0.6 mm in from
        // each side, cut behind the faces beside it.
        let strip = SupportGeom {
            fp: None,
            lo: [-30.0, -0.5],
            hi: [30.0, 0.5],
            area: 1.0, outline: vec![vec![(-30.0, -0.5), (30.0, -0.5), (30.0, 0.5), (-30.0, 0.5)]],
            flatten: Vec::new(),
        };
        let o = Options::read(&json!({"pour_diameter": 0.1, "vents": 0})).unwrap();
        assert!(surely_backed(&o, &strip, false, false, Some(0.0)));
        assert!(surely_backed(&o, &strip, false, false, Some(0.3)));
        assert!(!surely_backed(&o, &strip, false, false, Some(0.6)));
        assert!(!surely_backed(&o, &strip, false, false, None));
    }

    #[test]
    fn looking_behind_an_insert_is_charged_in_both_counts() {
        let o = Options::read(&json!({"shell_method": "outline"})).unwrap();
        let (mesh, _, list) = box_part([30.0, 20.0, 10.0]);
        let geoms = support_geoms(&list, &[0, 1], &mesh, [15.0, 10.0, 5.0]).unwrap();
        for by_offset in [true, false] {
            let cuts = |probed: usize| RunCuts { support_geom: &geoms, placed: 0, doors: None, probed, by_offset };
            assert_eq!(insert_calls(&o, &cuts(2)), insert_calls(&o, &cuts(0)) + sure(2));
            assert_eq!(outline_tail_reserve(&o, &cuts(2)), outline_tail_reserve(&o, &cuts(0)) + sure(2));
        }
    }

    #[test]
    fn a_run_is_refused_up_front_only_when_its_certain_calls_pass_the_limit() {
        let big = [100.0, 90.0, 80.0];
        // silicone-mold-big-block-support-six-faces is made in 231 calls, and
        // silicone-mold-big-block-support-over-budget-late turns out to need more than 256.
        for (params, faces) in [(json!({}), 0..6), (json!({"peg_lock": "both", "max_pieces": 2, "vents": 6}), 0..4)] {
            let calls = box_estimate(big, &params, &faces.collect::<Vec<_>>(), true, 10);
            assert!(calls.least <= 256 && calls.most > 256, "{calls:?}");
        }
        // silicone-mold-block-outline-dense-support-over-budget can't fit.
        let dense = json!({"shell_method": "outline", "outline_density": "high", "silicone_wall": 4, "support_style": "plate", "pegs": false});
        assert!(box_estimate([30.0, 20.0, 10.0], &dense, &[1, 2, 3, 4], false, 9).least > 256);
        // The pieces allowed cost nothing when no door is cut.
        let capped = |pieces: usize| {
            let params = json!({
                "shell_method": "outline", "outline_density": "high", "floor": true, "floor_face": "+Z", "floor_thickness": 4, "max_pieces": pieces
            });
            box_estimate([30.0, 20.0, 10.0], &params, &[], false, 8)
        };
        assert_eq!((capped(3), capped(7)), (capped(8), capped(8)));
    }

    #[test]
    fn a_budget_refusal_gives_each_layer_method_its_own_ways_once() {
        let late = |params: Value, by_offset: bool, supported: bool| {
            let o = Options::read(&params).unwrap();
            let (_, ways) = budget_ways(&o, by_offset, supported);
            let text = late_budget_refusal(&o, &ways);
            let ways = text.strip_prefix("this mold needs too many commands for one run, more than the 256 it may make: ").unwrap();
            ways.strip_suffix(". Nothing was changed").unwrap().to_string()
        };
        assert_eq!(
            late(json!({}), true, true),
            "pick fewer supported faces, choose a lower Peg density or turn Retention pegs off, turn off doors, keys or the lid, or set fewer pieces; or set fewer vents"
        );
        assert_eq!(
            late(json!({"shell_method": "loft"}), false, true),
            "choose Stacked outlines without smoothing, use the exact offset, pick fewer supported faces, choose a lower Peg density or turn Retention pegs off, turn off doors, keys or the lid, or set fewer pieces; or set fewer vents"
        );
        assert_eq!(
            late(json!({"shell_method": "outline", "outline_smooth": true}), false, true),
            "turn smoothing off, use the exact offset, pick fewer supported faces, choose a lower Peg density or turn Retention pegs off, turn off doors, keys or the lid, or set fewer pieces; or set fewer vents"
        );
        // The prism takes no supported faces, so its list has none.
        let prism = "choose Stacked outlines, turn off doors, keys or the lid, or set fewer pieces";
        assert_eq!(late(json!({"shell_method": "prism"}), false, false), format!("{prism}; or set fewer vents"));
        // Vents only where the run cuts them: not with none asked for, nor on an open pour side.
        for none in [json!({"vents": 0}), json!({"top": "open"}), json!({"exposed_face": "+Z"})] {
            let mut params = json!({"shell_method": "prism"});
            params.as_object_mut().unwrap().extend(none.as_object().unwrap().clone());
            assert_eq!(late(params, false, false), prism);
        }
        for some in [json!({"vents": 0, "vents_at": [[1, 2, 3]]}), json!({"floor": true, "floor_face": "+Z"})] {
            let mut params = json!({"shell_method": "prism"});
            params.as_object_mut().unwrap().extend(some.as_object().unwrap().clone());
            assert_eq!(late(params, false, false), format!("{prism}; or set fewer vents"));
        }
    }

    #[test]
    fn a_layer_is_picked_by_the_most_calls_and_refused_by_the_certain_ones() {
        let o = Options::read(&json!({"shell_method": "outline", "vents": 8})).unwrap();
        let cuts = RunCuts { support_geom: &[], placed: 0, doors: Some(4), probed: 0, by_offset: false };
        let (budget, rest) = (layer_budget(&o, &cuts, 8), before_layer_calls(&o, &cuts) + outline_tail_reserve(&o, &cuts));
        assert_eq!(budget, Calls { least: 256 - 8 - rest.most, most: 256 - 8 - rest.least });
        assert!(budget.least < budget.most);
        // With no room by the most calls the smallest layer is still given.
        let (mesh, bounds, _) = box_part([30.0, 20.0, 10.0]);
        let (slabs, _) = stepped_slabs(&o, &mesh, &bounds, SLABS, 0);
        assert_eq!(stepped_cost(&slabs, SLABS), 102);
    }

    #[test]
    fn a_placed_insert_is_charged_its_seven_calls_and_a_join_for_each_of_its_cuts() {
        let o = Options::read(&json!({})).unwrap();
        let calls = insert_calls(&o, &RunCuts { support_geom: &[], placed: 3, doors: None, probed: 0, by_offset: true });
        assert_eq!(calls, Calls { least: 21, most: 27 });
    }

    #[test]
    fn doors_are_charged_for_the_places_that_lock_and_only_with_doors_on() {
        // An I-beam on its foot, parted half way up: the mold locks in the gap at each side of the web.
        let mesh = Mesh::merged(&[
            crate::mesh::tests::cuboid([0.0, 15.0, 8.0], [60.0, 25.0, 32.0]),
            crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [60.0, 40.0, 8.0]),
            crate::mesh::tests::cuboid([0.0, 0.0, 32.0], [60.0, 40.0, 40.0]),
        ]);
        let survey = Survey::new(&mesh, Bounds { min: [0.0; 3], max: [60.0, 40.0, 40.0] }, GRID);
        let undercuts = survey.undercuts(|_, _| 20.0);
        let count = |params: Value, inserts: usize| {
            let o = Options::read(&params).unwrap();
            door_regions(&o, &survey, &undercuts, inserts).map(|(_, regions)| regions.len())
        };
        let all = count(json!({"max_pieces": 8}), 0).unwrap();
        assert_eq!(all, 2);
        assert_eq!(count(json!({"max_pieces": 3}), 0), Some(1));
        // Inserts use up the pieces allowed, and Doors off cuts none.
        assert_eq!(count(json!({"max_pieces": 4}), 1), Some(1));
        assert_eq!(count(json!({"max_pieces": 4}), 2), None);
        assert_eq!(count(json!({"max_pieces": 8, "doors": false}), 0), None);
        assert_eq!((door_calls(None), door_calls(Some(0)), door_calls(Some(all))), (sure(0), sure(1), sure(1) + maybe(16)));
        // Both budgets carry them.
        let o = Options::read(&json!({"max_pieces": 8})).unwrap();
        let bounds = Bounds { min: [0.0; 3], max: [60.0, 40.0, 40.0] };
        let with = |doors: Option<usize>| RunCuts { support_geom: &[], placed: 0, doors, probed: 0, by_offset: true };
        let estimate = |doors| estimate_run_calls(&o, &with(doors), 9, &mesh, &bounds).unwrap().0.most;
        assert_eq!(estimate(Some(all)) - estimate(None), 17);
        assert_eq!(outline_tail_reserve(&o, &with(Some(all))).most - outline_tail_reserve(&o, &with(None)).most, 17);
    }

    #[test]
    fn vents_and_sketch_picks_are_charged_on_a_closed_pour_side_only() {
        let calls = |params: Value| port_calls(&Options::read(&params).unwrap(), &RunCuts { support_geom: &[], placed: 0, doors: None, probed: 0, by_offset: true });
        // An automatic pour hole or vent with no room for it is left out.
        assert_eq!(calls(json!({"vents": 0})), sure(1) + maybe(2));
        assert_eq!(calls(json!({"vents": 8})), sure(1) + maybe(10));
        // Manual vents take the place of the automatic ones; a sketch is read once for them all.
        let at = |id: &str| json!({"sketch": 4, "id": id});
        assert_eq!(calls(json!({"vents": 8, "vents_at": [at("a"), at("b")]})), sure(4) + maybe(2));
        assert_eq!(calls(json!({"vents": 8, "vents_at": [[1, 2, 3]]})), sure(2) + maybe(2));
        assert_eq!(calls(json!({"vents": 8, "top": "open"})), sure(2) + maybe(1));
        assert_eq!(calls(json!({"vents": 8, "exposed_face": "+Z"})), sure(0));
    }

    #[test]
    fn a_picked_hole_through_the_mold_has_to_meet_it() {
        let block = Bounds { min: [-20.0, -15.0, 0.0], max: [50.0, 35.0, 40.0] };
        for (at, misses) in [((15.0, 10.0), false), ((-24.0, 10.0), false), ((54.9, 10.0), false), ((55.0, 10.0), true), ((15.0, -20.5), true), ((1000.0, 1000.0), true)] {
            assert_eq!(hole_misses(&block, at, 5.0), misses, "{at:?}");
        }
        // Off a corner by 4 mm each way: 5.7 mm from it.
        assert!(hole_misses(&block, (54.0, 39.0), 5.0) && !hole_misses(&block, (53.0, 38.0), 5.0));
        let o = Options::read(&json!({"port_depth": "through", "pour_from": "-Y"})).unwrap();
        let says = |pours: &[[f64; 3]], vents: &[[f64; 3]]| {
            let world = Bounds { min: [0.0; 3], max: [30.0, 20.0, 10.0] };
            check_picked_through(&o, &ports::port_bounds(o.pour_from, &[(world.min, world.max)]), pours, vents).err().map(|e| format!("{e:?}"))
        };
        // How far out along the pour a point is does not matter.
        assert_eq!(says(&[[15.0, -500.0, 5.0]], &[[2.0, 900.0, 2.0]]), None);
        let text = says(&[[15.0, 0.0, 60.0]], &[]).unwrap();
        assert!(text.contains("pour_at") && text.contains("the pour point (15, 0, 60) is beside the mold: seen from the -Y side its 10 mm hole"), "{text}");
        let text = says(&[], &[[2.0, 0.0, 2.0], [-7.5, 0.0, 5.0]]).unwrap();
        assert!(text.contains("vents_at") && text.contains("the vent point (-7.5, 0, 5)") && text.contains("its 3 mm hole"), "{text}");
    }

    /// All the work a run has for its keep-out masks.
    fn work() -> keepout::Work {
        keepout::Work::new(keepout::Work::PER_RUN)
    }

    #[test]
    fn flattening_keeps_off_a_boss_on_the_face_with_either_footprint() {
        // A 60 x 40 face at z = 10 with a 10 x 10 boss in its middle, the outline with its hole.
        let mesh = Mesh::merged(&[
            crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [60.0, 40.0, 10.0]),
            crate::mesh::tests::cuboid([25.0, 15.0, 10.0], [35.0, 25.0, 16.0]),
        ]);
        let fp = FacePlane { c: [30.0, 20.0, 10.0], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] };
        let outline = vec![
            vec![(-30.0, -20.0), (30.0, -20.0), (30.0, 20.0), (-30.0, 20.0)],
            vec![(-5.0, -5.0), (-5.0, 5.0), (5.0, 5.0), (5.0, -5.0)],
        ];
        let g = SupportGeom { fp: Some(fp), lo: [-30.0, -20.0], hi: [30.0, 20.0], area: 1.0, outline, flatten: Vec::new() };
        let mut o = Options::read(&json!({"silicone_wall": 4})).unwrap();
        for (footprint, outer) in [(SupportFootprint::Tight, 2400.0), (SupportFootprint::Plate, 61.0 * 41.0)] {
            o.support_footprint = footprint;
            let flat = flatten_footprint(&o, &mesh, &g, "supported face 1", &mut work()).unwrap();
            assert_eq!(flat.len(), 2);
            assert!((poly_area(&flat[0]) - outer).abs() < 1e-6, "{}", poly_area(&flat[0]));
            // The hole is the boss grown by the 4 mm layer (plus the margin and grid bound), not
            // just the boss.
            assert!((-335.0..-315.0).contains(&poly_area(&flat[1])), "{}", poly_area(&flat[1]));
            let face = SupportGeom { flatten: flat, ..g.clone() };
            assert_eq!(flatten_face_calls(&face).most, 16);
            assert_eq!(flatten_run_calls(&[face]).most, 18);
        }
        // With no boss the tight footprint is the face's own outline and the plate its rectangle.
        let plain = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [60.0, 40.0, 10.0]);
        o.support_footprint = SupportFootprint::Tight;
        assert_eq!(flatten_footprint(&o, &plain, &g, "supported face 1", &mut work()).unwrap(), g.outline);
        o.support_footprint = SupportFootprint::Plate;
        let flat = flatten_footprint(&o, &plain, &g, "supported face 1", &mut work()).unwrap();
        assert_eq!(flat, vec![vec![(-30.5, -20.5), (30.5, -20.5), (30.5, 20.5), (-30.5, 20.5)]]);
    }

    #[test]
    fn a_low_boss_on_a_large_face_still_stays_out_of_the_flattened_area() {
        // A 1000 mm face: the face outline tolerance is about 2 mm, which would hide a 1 mm boss
        // from the keep-out; the raised tolerance is bounded so the boss still protects its cap.
        let mesh = Mesh::merged(&[
            crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [1000.0, 1000.0, 10.0]),
            crate::mesh::tests::cuboid([400.0, 400.0, 10.0], [420.0, 420.0, 11.0]),
        ]);
        let fp = FacePlane { c: [500.0, 500.0, 10.0], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] };
        let outline = vec![
            vec![(-500.0, -500.0), (500.0, -500.0), (500.0, 500.0), (-500.0, 500.0)],
            vec![(-100.0, -100.0), (-100.0, -80.0), (-80.0, -80.0), (-80.0, -100.0)],
        ];
        let g = SupportGeom { fp: Some(fp), lo: [-500.0, -500.0], hi: [500.0, 500.0], area: 1.0, outline, flatten: Vec::new() };
        assert!(plane_tolerance(&mesh) > 1.9, "{}", plane_tolerance(&mesh));
        assert!(raised_tolerance(&mesh) <= 0.05 + 1e-12, "{}", raised_tolerance(&mesh));
        let mut o = Options::read(&json!({"silicone_wall": 4})).unwrap();
        for (footprint, outer) in [(SupportFootprint::Tight, 1e6), (SupportFootprint::Plate, 1001.0 * 1001.0)] {
            o.support_footprint = footprint;
            let flat = flatten_footprint(&o, &mesh, &g, "supported face 1", &mut work()).unwrap();
            assert_eq!(flat.len(), 2, "{footprint:?}");
            assert!((poly_area(&flat[0]) - outer).abs() < 1e-3, "{}", poly_area(&flat[0]));
            let hole = &flat[1];
            assert!(poly_area(hole) < -700.0, "{}", poly_area(hole));
            let (mut u0, mut u1, mut v0, mut v1) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
            for &(u, v) in hole {
                (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
            }
            assert!((-107.0..=-104.0).contains(&u0) && (-76.0..=-73.0).contains(&u1), "u {u0}..{u1}");
            assert!((-107.0..=-104.0).contains(&v0) && (-76.0..=-73.0).contains(&v1), "v {v0}..{v1}");
        }
    }

    #[test]
    fn a_protected_face_is_skipped_and_an_unbuildable_mask_is_refused_with_a_fix() {
        assert!(flatten_outline("supported face 1", keepout::Mask::Protected).unwrap().is_empty());
        let refused = flatten_outline("supported face 2", keepout::Mask::Unbuildable).unwrap_err();
        let msg = format!("{refused:?}");
        assert!(msg.contains("supported face 2"), "{msg}");
        assert!(msg.contains("cannot be flattened cleanly") && msg.contains("exact offset"), "{msg}");
    }

    #[test]
    fn a_face_too_detailed_to_flatten_is_refused_in_the_dialogs_words() {
        let msg = format!("{:?}", flatten_outline("supported face 2", keepout::Mask::TooDetailed).unwrap_err());
        assert!(msg.contains("over supported face 2 cannot be flattened in one run") && msg.contains("too detailed"), "{msg}");
        let manifest = include_str!("../plugin.json");
        for name in ["Silicone layer built by", "Exact offset", "Faces needing solid support"] {
            assert!(msg.contains(name) && manifest.contains(&format!("\"{name}\"")), "{name}: {msg}");
        }
    }

    #[test]
    fn a_no_op_support_pick_on_outline_does_not_work_out_flattening() {
        let no_op = Options::read(&json!({"silicone_wall": 4, "shell_method": "outline", "support_insert": false})).unwrap();
        assert!(!outline_flattens_support(&no_op, &[0], false));
        assert!(!outline_flattens_support(&no_op, &[], false));
        let insert = Options::read(&json!({"silicone_wall": 4, "shell_method": "outline"})).unwrap();
        assert!(outline_flattens_support(&insert, &[0], false));
        let thicker = Options::read(&json!({"silicone_wall": 4, "shell_method": "outline", "support_offset": 2, "support_insert": false})).unwrap();
        assert!(outline_flattens_support(&thicker, &[0], false));
        let thinner = Options::read(&json!({"silicone_wall": 4, "shell_method": "outline", "support_offset": -1, "support_insert": false})).unwrap();
        assert!(outline_flattens_support(&thinner, &[0], false));
        // Offsets within the 0.05 mm dead band count as no thickness change.
        let tiny = Options::read(&json!({"silicone_wall": 4, "shell_method": "outline", "support_offset": 0.04, "support_insert": false})).unwrap();
        assert!(!outline_flattens_support(&tiny, &[0], false));
        // The exact-offset method never flattens the stacked outline.
        assert!(!outline_flattens_support(&insert, &[0], true));
        assert!(!outline_flattens_support(&thicker, &[0], true));
    }

    #[test]
    fn the_flatten_budget_counts_each_face_and_the_shared_recut_once() {
        let one = |flatten: Vec<Vec<(f64, f64)>>, fp: Option<FacePlane>| SupportGeom { fp, lo: [0.0; 2], hi: [1.0; 2], area: 1.0, outline: Vec::new(), flatten };
        let fp = Some(FacePlane { c: [0.0; 3], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] });
        let square = |u: f64, v: f64| vec![(u, v), (u + 1.0, v), (u + 1.0, v + 1.0), (u, v + 1.0)];
        // Nothing to flatten: no calls at all.
        assert_eq!(flatten_face_calls(&one(Vec::new(), fp)), sure(0));
        assert_eq!(flatten_run_calls(&[one(Vec::new(), fp)]), sure(0));
        // One loop, one body: two prisms with a join each (14), plus the shared re-cut and its
        // join (2).
        let simple = one(vec![square(0.0, 0.0)], fp);
        assert_eq!(flatten_face_calls(&simple), Calls { least: 12, most: 14 });
        assert_eq!(flatten_run_calls(&[simple.clone(), simple]).most, 14 + 14 + 2);
        // Two regions (disjoint outer loops): each region has its own sketch and extrusion, so a
        // prism is 4 + 2 lines + 4 = 10, with combine and join 12: two prisms 24, plus 2 shared.
        let split = one(vec![square(0.0, 0.0), square(5.0, 0.0)], fp);
        assert_eq!((keepout::regions(&split.flatten), flatten_face_calls(&split).most), (2, 24));
        assert_eq!(flatten_run_calls(&[split]).most, 26);
        // Many protected pins are kept as loops for the preflight to price, not silently skipped:
        // outer loop plus 12 holes is one region, 13 loops, 38 calls for the face and 2 shared.
        let pins: Vec<_> = (0..12)
            .map(|k| {
                let u = k as f64 * 5.0 + 1.0;
                vec![(u, 1.0), (u, 2.0), (u + 1.0, 2.0), (u + 1.0, 1.0)]
            })
            .collect();
        let mut studded = vec![vec![(0.0, 0.0), (80.0, 0.0), (80.0, 5.0), (0.0, 5.0)]];
        studded.extend(pins);
        let studded = one(studded, fp);
        assert_eq!((studded.flatten.len(), keepout::regions(&studded.flatten), flatten_face_calls(&studded).most), (13, 1, 38));
        assert_eq!(flatten_run_calls(&[studded]).most, 40);
    }

    #[test]
    fn a_world_box_is_the_same_box_in_the_frame() {
        let b = local_box(Frame::new(0), [1.0, 2.0, 3.0], [4.0, 6.0, 9.0]);
        // Frame along X: u is Y, v is Z, w is X.
        assert_eq!((b.min, b.max), ([2.0, 3.0, 1.0], [6.0, 9.0, 4.0]));
    }

    #[test]
    fn a_face_plane_is_orthonormal_and_right_handed_for_any_normal() {
        let face = json!({
            "centroid": [10.0, 5.0, 3.0],
            "plane_normal": [-0.31622776601683794, 0.0, -0.9486832980505139],
            "point": [10.0, 5.0, 3.0]
        });
        let fp = face_plane(&face, [0.0, 0.0, 0.0]).unwrap();
        for v in [fp.n, fp.e1, fp.e2] {
            assert!((dot(v, v) - 1.0).abs() < 1e-12);
        }
        assert!(dot(fp.n, fp.e1).abs() < 1e-12 && dot(fp.n, fp.e2).abs() < 1e-12 && dot(fp.e1, fp.e2).abs() < 1e-12);
        // e1 x e2 = n: the peg frame keeps its handedness.
        let c = cross(fp.e1, fp.e2);
        assert!((0..3).all(|i| (c[i] - fp.n[i]).abs() < 1e-12));
        assert!(!fp.axis_aligned());
        // A peg along the normal is perpendicular to the face's in-plane axes.
        let base = fp.along(fp.at(2.0, -1.0), 4.6);
        let tip = fp.along(fp.at(2.0, -1.0), 4.0 - 2.0);
        let peg = [0, 1, 2].map(|i| base[i] - tip[i]);
        assert!(dot(peg, fp.e1).abs() < 1e-12 && dot(peg, fp.e2).abs() < 1e-12);
        assert!((dot(peg, fp.n) - (0.6 + 2.0)).abs() < 1e-12);
    }

    #[test]
    fn a_face_plane_refuses_a_curved_face_and_accepts_an_axis_aligned_one() {
        assert!(face_plane(&json!({"plane_normal": null, "point": [0.0, 0.0, 0.0]}), [0.0; 3]).is_err());
        let fp = face_plane(&json!({"centroid": [1.0, 2.0, 3.0], "plane_normal": [0.0, 0.0, 1.0]}), [0.0; 3]).unwrap();
        assert!(fp.axis_aligned());
        assert_eq!((fp.e1, fp.e2, fp.n), ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]));
    }

    #[test]
    fn analytic_surfaces_project_onto_themselves_and_reject_far_points() {
        let plane = CurveKind::Plane { origin: [1.0, 2.0, 5.0], normal: [0.0, 0.0, 1.0] };
        let q = plane.project([4.0, 5.0, 9.0]).unwrap();
        assert!((0..3).all(|i| (q[i] - [4.0, 5.0, 5.0][i]).abs() < 1e-12));
        assert!(plane.near(q, 1e-12) && !plane.near([4.0, 5.0, 6.0], 0.5));

        let cyl = CurveKind::Cylinder { origin: [0.0, 1.0, 0.0], axis: [0.0, 0.0, 1.0], radius: 10.0 };
        let q = cyl.project([12.0, 1.0, 5.0]).unwrap();
        assert!((0..3).all(|i| (q[i] - [10.0, 1.0, 5.0][i]).abs() < 1e-12));
        assert!(cyl.near(q, 1e-12) && !cyl.near([11.0, 1.0, 5.0], 0.5));

        let ball = CurveKind::Sphere { center: [0.0, 0.0, 0.0], radius: 5.0 };
        let q = ball.project([10.0, 0.0, 0.0]).unwrap();
        assert!((q[0] - 5.0).abs() < 1e-12 && ball.near(q, 1e-12) && !ball.near([6.0, 0.0, 0.0], 0.5));

        let cone = CurveKind::Cone { apex: [0.0, 0.0, 10.0], axis: [0.0, 0.0, -1.0], tan_half: 1.0 };
        let q = cone.project([4.0, 0.0, 5.0]).unwrap();
        assert!((q[0] - 5.0).abs() < 1e-12 && (q[2] - 5.0).abs() < 1e-12);
        assert!(cone.near(q, 1e-12) && !cone.near([4.0, 0.0, 5.0], 0.5));

        let torus = CurveKind::Torus { center: [0.0, 0.0, 0.0], axis: [0.0, 0.0, 1.0], major: 10.0, minor: 3.0 };
        let q = torus.project([14.0, 0.0, 1.0]).unwrap();
        let s = 17.0f64.sqrt();
        assert!((q[0] - (10.0 + 12.0 / s)).abs() < 1e-12 && q[1].abs() < 1e-12 && (q[2] - 3.0 / s).abs() < 1e-12);
        assert!(torus.near(q, 1e-12) && !torus.near([14.0, 0.0, 1.0], 0.5));
    }

    #[test]
    fn a_face_outline_is_the_real_face_polygon_not_its_bounding_box() {
        let mesh = crate::mesh::tests::cuboid([0.0, 0.0, 0.0], [30.0, 20.0, 10.0]);
        let fp = FacePlane { c: [15.0, 10.0, 10.0], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] };
        let loops = face_outline(&mesh, &fp, [15.0, 10.0, 10.0]).unwrap();
        assert_eq!(loops.len(), 1);
        assert!((poly_area(&loops[0]) - 600.0).abs() < 1e-6);
        assert!(inside_outline(&loops, 10.0, 5.0));
        assert!(!inside_outline(&loops, 16.0, 0.0));
        // A hole loop excludes its interior.
        let ring = vec![
            vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
            vec![(3.0, 3.0), (3.0, 7.0), (7.0, 7.0), (7.0, 3.0)],
        ];
        assert!(inside_outline(&ring, 1.0, 1.0));
        assert!(!inside_outline(&ring, 5.0, 5.0));
        // A mesh shifted by host::part_mesh to touch the body's exact box still gives the true
        // face outline (shift undone), not one moved off centre onto the face edge.
        let mut shifted = mesh.clone();
        shifted.translate([0.5, -0.25, 0.1]);
        let loops = face_outline(&shifted, &fp, [15.5, 9.75, 10.1]).unwrap();
        assert_eq!(loops.len(), 1);
        let min_u = loops[0].iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let max_u = loops[0].iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        assert!((min_u + 15.0).abs() < 1e-9 && (max_u - 15.0).abs() < 1e-9);
    }

    #[test]
    fn a_clamped_peg_root_stays_inside_a_plate_and_a_stake_goes_through_it() {
        let plate = |depth: f64| PegRootSpec { anchor: PegRootMode::Clamped, t: 4.0, back: Some(4.0 + depth), follow_back: None, gap: 0.3, door_gap: 0.3, mold: None };
        // Plenty of room: the root bites 1 mm into the insert, never out of the back.
        let b = peg_root_base(&plate(3.0), 4.0);
        assert!((b - 5.0).abs() < 1e-12 && b < 7.0);
        // A thin plate clamps the bite short of its back face.
        let thin = plate(1.5);
        let b = peg_root_base(&thin, 4.0);
        assert!(b > 4.0 && b <= 5.5 - 0.1 + 1e-12);
        // A stepped surface sitting near the back clamps inside the little room left.
        let b = peg_root_base(&thin, 5.3);
        assert!(b > 5.3 && b < 5.5);
        // A monolithic block has no back face to clamp against.
        let block = PegRootSpec { anchor: PegRootMode::Clamped, t: 4.0, back: None, follow_back: None, gap: 0.0, door_gap: 0.3, mold: None };
        let b = peg_root_base(&block, 4.6);
        assert!((b - 5.6).abs() < 1e-12);
        // Staked: through the insert back, the pocket gap and the stake depth.
        let stake = PegRootSpec { anchor: PegRootMode::Stake, t: 4.0, back: Some(7.0), follow_back: None, gap: 0.3, door_gap: 0.3, mold: None };
        assert!((peg_root_base(&stake, 4.0) - (7.0 + 0.3 + STAKE_BITE)).abs() < 1e-12);
    }

    #[test]
    fn ports_keep_clear_of_insert_rectangles_by_the_requested_distance() {
        let rects = [([0.0, 0.0], [10.0, 10.0])];
        assert!(!clear_of(&rects, (5.0, 5.0), 1.0));
        assert!(!clear_of(&rects, (10.5, 5.0), 1.0));
        assert!(clear_of(&rects, (12.0, 5.0), 1.5));
        assert!(clear_of(&rects, (14.0, 15.0), 2.5));
    }

    #[test]
    fn picked_holes_meet_only_when_closer_than_their_radii_together() {
        let (pour, vent) = (|u: f64| ((u, 0.0), 5.0), |u: f64| ((u, 0.0), 1.5));
        // A vent on the pour point, two equal vents, and one that reaches into another.
        assert_eq!(holes_that_meet(&[pour(0.0), vent(0.0)]), Some((0, 1, 6.5)));
        assert_eq!(holes_that_meet(&[vent(4.0), vent(4.0)]), Some((0, 1, 3.0)));
        assert_eq!(holes_that_meet(&[pour(0.0), vent(20.0), vent(9.0), vent(11.9)]), Some((2, 3, 3.0)));
        // Touching is far enough, and one hole or none has nothing to meet.
        assert_eq!(holes_that_meet(&[pour(0.0), vent(6.5), vent(9.5)]), None);
        assert_eq!(holes_that_meet(&[pour(0.0)]), None);
        assert_eq!(holes_that_meet(&[]), None);
    }

    #[test]
    fn an_automatic_pour_hole_keeps_its_funnel_off_the_picked_vents() {
        // A 10 mm hole's funnel is 20 mm wide at the mold's face, and the vent 3 mm.
        let least = pour_to_vent(10.0, 3.0);
        assert_eq!(least, 11.5);
        let vents = [(0.0, 0.0), (40.0, 0.0)];
        assert!(!away_from(&vents, (11.4, 0.0), least) && !away_from(&vents, (30.0, 0.0), least));
        assert!(away_from(&vents, (11.5, 0.0), least) && away_from(&vents, (20.0, 0.0), least));
        assert!(away_from(&[], (0.0, 0.0), least));
    }

    /// The share of a 24 mm pour hole at each of `at` estimated to open into a 3 mm layer round a
    /// 30 x 20 x 10 block, with `by` more silicone over its +X face.
    fn estimated_shares(by: f64, at: &[(f64, f64)]) -> Vec<usize> {
        // Each triangle with its own corners, as a mesh with split edges has them.
        let whole = crate::mesh::tests::cuboid([0.0; 3], [30.0, 20.0, 10.0]);
        let points: Vec<[f64; 3]> = whole.triangles.iter().flatten().map(|&i| whole.points[i]).collect();
        let triangles: Vec<[usize; 3]> = (0..whole.triangles.len()).map(|t| [3 * t, 3 * t + 1, 3 * t + 2]).collect();
        let part = Mesh { points, triangles, shift: [0.0; 3] };
        let side: Vec<usize> = (0..part.triangles.len()).filter(|&t| part.triangles[t].iter().all(|&i| part.points[i][0] == 30.0)).collect();
        let moved = with_faces_moved(&part, &[side], by);
        let (lo, hi) = moved.bounds();
        assert_eq!((lo, hi), ([0.0; 3], [30.0 + by, 20.0, 10.0]));
        let columns = Columns::new(&part);
        let map = ring::LayerMap::new(&columns, &Columns::new(&moved), &Bounds { min: lo, max: hi }, 9.75, 3.0);
        let samples = ring::disc_samples(12.0);
        at.iter().map(|&p| 100 * map.open_count(p, &samples, |_| true) / samples.len()).collect()
    }

    #[test]
    fn thicker_silicone_over_a_side_leaves_a_pour_hole_more_room_there() {
        let (thick, other) = ((31.95, 9.5), (-1.95, 9.5));
        let same = estimated_shares(0.0, &[thick, other]);
        assert!(same[0] < ring::MIN_OPEN_PERCENT && same[0] == same[1], "{same:?}");
        let more = estimated_shares(4.0, &[thick, other]);
        assert!(more[0] >= ring::MIN_OPEN_PERCENT && more[1] == same[1], "{more:?}");
    }

    #[test]
    fn thinner_silicone_over_a_side_leaves_a_pour_hole_less_room_there() {
        let (thin, other) = ((31.95, 9.5), (-1.95, 9.5));
        let same = estimated_shares(0.0, &[thin, other]);
        let less = estimated_shares(-2.0, &[thin, other]);
        assert!(less[0] < same[0] && less[1] == same[1], "{same:?} {less:?}");
    }

    #[test]
    fn a_hole_only_has_to_miss_the_keys_that_reach_its_start() {
        let (low, high) = (([0.0, 0.0], [6.0, 6.0]), ([20.0, 0.0], [26.0, 6.0]));
        let keys = [(low, 8.2), (high, 12.7)];
        assert_eq!(keys_reached(&keys, 9.5), [high]);
        assert_eq!(keys_reached(&keys, 8.2), [high]);
        assert_eq!(keys_reached(&keys, 4.5), [low, high]);
        assert!(keys_reached(&keys, 13.0).is_empty());
    }

    #[test]
    fn the_capped_side_names_what_is_in_the_way_of_its_holes() {
        let note = |near, blocks| capped_vents_note(1, 2, near, blocks, "the silicone beside the part");
        let end = "were found on the silicone beside the part";
        assert_eq!(note(true, [false; 3]), format!("1 of 2 vents: no more places far enough apart {end}"));
        assert_eq!(note(false, [false, true, false]), format!("1 of 2 vents: no more places clear of the keys {end}"));
        assert_eq!(note(true, [true, true, true]), format!("1 of 2 vents: no more places far enough apart and clear of the walls, the keys and the inserts {end}"));
        assert_eq!(note(false, [false; 3]), format!("1 of 2 vents: no more open places {end}"));
        assert_eq!(clear_of_words([true, false, true]), " clear of the walls and the inserts");
        assert_eq!(clear_of_words([false; 3]), "");
    }

    #[test]
    fn a_capped_pour_hole_starts_just_below_the_exposed_plane() {
        assert_eq!(capped_hole_start(10.0), 9.5);
        assert_eq!(capped_hole_start(0.0), -0.5);
    }

    #[test]
    fn a_capped_pour_side_reserves_its_extra_probe_calls() {
        let mut o = Options::read(&json!({"floor": true, "floor_face": "+Z", "pour_from": "+Z"})).unwrap();
        // The pour hole's second look and the vents' probe may not be made.
        assert_eq!(capped_port_calls(&o), sure(2) + maybe(2));
        o.vents = 0;
        assert_eq!(capped_port_calls(&o), sure(2) + maybe(1));
        o.pour_at = vec![json!([15.0, -2.5, 13.0])];
        assert_eq!(capped_port_calls(&o).most, 1);
        o.vents = 2;
        assert_eq!(capped_port_calls(&o).most, 2);
        o.vents_at = vec![json!([5.0, -2.5, 13.0])];
        assert_eq!(capped_port_calls(&o).most, 1);
    }

    #[test]
    fn a_silicone_split_is_read_from_created_bodies_or_the_host_note() {
        // The cup's cut reply: a created body and the split note.
        let cup = json!({"created_bodies": ["Silicone (1)"], "note": "`Silicone` was split into 2 bodies: `Silicone` (30,211 mm^3) and `Silicone (1)` (15,468 mm^3)."});
        assert!(split_reply(&cup));
        assert_eq!(created_bodies(&cup), vec!["Silicone (1)".to_string()]);
        // A silent split with no created list still signals by its note.
        assert!(split_reply(&json!({"note": "`Silicone` was split into 2 bodies"})));
        // An ordinary cut made no new body and has no split note; missing or short fields are no signal.
        assert!(!split_reply(&json!({"created_bodies": [], "note": "the cut took nothing"})));
        assert!(!split_reply(&json!({})));
        assert!(!split_reply(&json!({"created_bodies": "Silicone (1)", "note": null})));
        assert!(created_bodies(&json!({})).is_empty());
    }

    #[test]
    fn the_silicone_split_note_says_the_pieces_and_how_much() {
        assert_eq!(silicone_split_note(Some(2), Some(15.468)), "the silicone was cut into 2 separate pieces (15.5 ml split off)");
        assert_eq!(silicone_split_note(Some(3), None), "the silicone was cut into 3 separate pieces");
        assert_eq!(silicone_split_note(None, Some(4.2)), "the silicone was cut into separate pieces (4.2 ml split off)");
        assert_eq!(silicone_split_note(None, None), "the silicone was cut into separate pieces");
    }

    #[test]
    fn only_silicone_with_an_unfilled_piece_cannot_be_poured() {
        let cannot = "cannot be poured or released as one piece; open the enclosed space to the outside or add a core";
        assert_eq!(split_note_end(&Filled::Not("the 2.0 ml piece has no vent".into())), format!(": the mold as made {cannot}; the 2.0 ml piece has no vent"));
        assert_eq!(split_note_end(&Filled::All(2)), ": it comes out in 2 pieces");
        let check = "check that each piece has a pour hole and a vent, as a piece without them cannot be filled";
        assert_eq!(split_note_end(&Filled::Unknown(Some(3))), format!(": it comes out in 3 pieces; {check}"));
        assert_eq!(split_note_end(&Filled::Unknown(None)), format!(": it comes out in separate pieces; {check}"));
        assert_eq!(split_note_end(&Filled::OnePiece), ": all but one of them are specks");
    }

    #[test]
    fn mold_that_only_a_floor_holds_is_said_to_come_loose_without_it() {
        let piece = |ml: f64, open: bool| PieceHoles { mm3: ml * 1000.0, pour: open, vent: open, closed: false, vent_fits: true };
        let from = PouredFrom { exposed: Some("Bottom (-Z)"), floor: true, capped: true, open_top: false, picked: false, held_by_floor: true };
        let both = [piece(30.2, true), piece(15.5, false)];
        let start = "the 15.5 ml piece has no pour hole and no vent: to fill every piece, ";
        assert_eq!(
            unfilled_pieces_note(&both, &from).unwrap(),
            format!("{start}set Exposed face to Bottom (-Z) and turn Base / floor over the exposed face off (part of the mold then stands loose inside the part: hold it in place for the pour)")
        );
        // Without a floor it is loose already, and has a note of its own.
        assert_eq!(unfilled_pieces_note(&both, &PouredFrom { floor: false, capped: false, ..from }).unwrap(), format!("{start}set Pour from to Bottom (-Z)"));
        assert_eq!(loose_mold_note(false), "part of the mold stands loose inside the part, with only silicone round it: hold it in place for the pour");
        // It can as well be in the closed hollow, where it is loose with a floor too.
        let closed = [both[0], both[1], PieceHoles { closed: true, ..piece(2.0, false) }];
        assert!(unfilled_pieces_note(&closed, &from).unwrap().ends_with("off (part of the mold may then stand loose inside the part: hold it in place for the pour)"));
        assert_eq!(loose_mold_note(true), "part of the mold may stand loose inside the part, with only silicone round it. Outside a closed hollow, hold it in place for the pour");
    }

    #[test]
    fn a_speck_cut_from_the_mold_is_no_loose_part_of_it() {
        let reply = |mm3: &str| json!({"created_bodies": ["Mold (1)"], "note": format!("`Mold` was split into 2 bodies: `Mold` (30,211 mm³) and `Mold (1)` ({mm3} mm³).")});
        assert!(split_in_earnest("Mold", &reply("1,468")));
        assert!(!split_in_earnest("Mold", &reply("0.01")));
        // No volumes to go by.
        assert!(split_in_earnest("Mold", &json!({"created_bodies": ["Mold (1)"]})));
        assert!(split_in_earnest("Mold", &json!({"note": "`Mold` was split into 2 bodies"})));
        assert!(!split_in_earnest("Mold", &json!({"created_bodies": []})));
    }

    /// A 12 mm cube with a 3 mm closed hollow: two regions, the outside first.
    fn hollow_cube() -> Mesh {
        let mut inside = crate::mesh::tests::cuboid([5.0; 3], [8.0; 3]);
        inside.triangles.iter_mut().for_each(|t| t.reverse());
        Mesh::merged(&[crate::mesh::tests::cuboid([0.0; 3], [12.0; 3]), inside])
    }

    #[test]
    fn split_piece_volumes_are_read_from_the_combine_note() {
        let reply = json!({"note": "`A` was split into 3 bodies: `A` (30,730 mm³), `A (1)` (1,020,041 mm³) and `A (2)` (13 mm³)."});
        assert_eq!(noted_volumes(&reply, &["A", "A (1)", "A (2)"]), Some(vec![30_730.0, 1_020_041.0, 13.0]));
        // A piece the note leaves out, another unit or no note: the caller measures instead.
        assert_eq!(noted_volumes(&reply, &["A (1)", "A (3)"]), None);
        assert_eq!(noted_volumes(&json!({"note": "`A (1)` (2 in³)"}), &["A (1)"]), None);
        assert_eq!(noted_volumes(&json!({"note": "`A` was split into 2 bodies"}), &["A (1)"]), None);
        assert_eq!(noted_volumes(&json!({}), &["A (1)"]), None);
    }

    #[test]
    fn the_pieces_of_a_split_are_placed_by_their_boxes_or_not_known() {
        let regions = ring::Regions::new(&hollow_cube(), None);
        let body = |name: &str, mm3: f64, lo: f64, hi: f64| json!({"name": name, "volume_mm3": mm3, "bbox": {"min": [lo, lo, lo], "max": [hi, hi, hi]}});
        let reply = json!({"bodies": [body("S (1)", 5_000.0, -5.0, 17.0), body("S", 27.0, 5.0, 8.0), body("S (2)", 0.02, 0.0, 0.1)]});
        let names = ["S", "S (1)", "S (2)"];
        let pieces = measured_pieces(&reply, &names, &regions).unwrap();
        assert_eq!(pieces.iter().map(|p| (p.mm3, p.region)).collect::<Vec<_>>(), [(27.0, Some(1)), (5_000.0, Some(0)), (0.02, None)]);
        // Whatever name the largest has, the others are what was split off; a speck is no piece to fill.
        let split = SiliconeSplit { split: true, pieces };
        assert_eq!(split.note(), Some(silicone_split_note(Some(3), Some(0.02702))));
        assert_eq!(split.placed(), Some(vec![(27.0, 1), (5_000.0, 0)]));
        assert!(measured_pieces(&reply, &["S", "S (3)"], &regions).is_none());
        // More pieces than places they could be: how many and how much, but not where.
        let three = json!({"bodies": [body("S (1)", 5_000.0, -5.0, 17.0), body("S", 27.0, 5.0, 8.0), body("S (2)", 9.0, 0.0, 3.0)]});
        let split = SiliconeSplit { split: true, pieces: measured_pieces(&three, &names, &regions).unwrap() };
        assert_eq!(split.note(), Some(silicone_split_note(Some(3), Some(0.036))));
        assert_eq!(split.placed(), None);
        let unknown = SiliconeSplit { split: true, pieces: Vec::new() };
        assert_eq!(unknown.note(), Some(silicone_split_note(None, None)));
        assert_eq!(unknown.placed(), None);
        assert_eq!(SiliconeSplit::default().note(), None);
        // One piece and a speck: nothing to choose from, and nothing left unfilled.
        let speck = SiliconeSplit { split: true, pieces: placed_pieces(&[5_000.0, 0.02], Some(vec![0])) };
        assert_eq!((speck.sizeable().count(), speck.placed()), (1, None));
    }

    #[test]
    fn the_note_names_each_piece_without_a_pour_hole_or_a_vent_and_the_way_to_fill_it() {
        let piece = |ml: f64, pour, vent| PieceHoles { mm3: ml * 1000.0, pour, vent, closed: false, vent_fits: true };
        let capped = PouredFrom { exposed: Some("Bottom (-Z)"), floor: true, capped: true, open_top: false, picked: false, held_by_floor: false };
        let note = |pieces: &[PieceHoles], from: &PouredFrom| unfilled_pieces_note(pieces, from).unwrap();
        let (outer, inner) = (piece(30.2, true, true), piece(15.468, false, false));
        assert_eq!(unfilled_pieces_note(&[outer, piece(15.5, true, true)], &capped), None);
        // One run cuts one pour hole, so opening the exposed side is the way.
        assert_eq!(
            note(&[outer, inner], &capped),
            "the 15.5 ml piece has no pour hole and no vent: to fill every piece, set Exposed face to Bottom (-Z) and turn Base / floor over the exposed face off"
        );
        // A picked pour point can leave the other piece without one.
        let picked = PouredFrom { picked: true, ..capped };
        assert_eq!(
            note(&[piece(30.2, false, true), piece(15.5, true, false)], &picked),
            "the 30.2 ml piece has no pour hole; the 15.5 ml piece has no vent: to fill every piece, set Exposed face to Bottom (-Z) and turn Base / floor over the exposed face off"
        );
        assert!(
            note(&[piece(0.04, false, false), piece(21.9, true, true), piece(0.7, false, false), piece(0.7, false, false)], &capped)
                .starts_with("the 0.7 ml, 0.7 ml and under 0.1 ml pieces have no pour hole and no vent: to fill every piece, ")
        );
        assert!(note(&[outer, piece(0.3, false, false), piece(0.3, false, false)], &capped).starts_with("the 2 pieces of 0.3 ml each have no pour hole and no vent: "));
        // Vents can be picked where the pour hole opens into every piece and stays there.
        let vents = "or, as picked vents replace the automatic ones, pick a point over every piece for Vents at";
        let astride = [outer, piece(15.5, true, false)];
        assert_eq!(
            note(&astride, &picked),
            format!("the 15.5 ml piece has no vent: to fill every piece, set Exposed face to Bottom (-Z) and turn Base / floor over the exposed face off, {vents}")
        );
        assert!(!note(&astride, &capped).contains("Vents at"));
        assert!(!note(&[outer, PieceHoles { vent_fits: false, ..astride[1] }], &picked).contains("Vents at"));
        assert!(!note(&[astride[1]; 9], &picked).contains("Vents at"));
        // Poured from another side than the exposed one, closed or open, with a floor and without.
        let across = PouredFrom { capped: false, ..capped };
        let start = "the 15.5 ml piece has no pour hole and no vent: to fill every piece, ";
        assert_eq!(
            note(&[outer, inner], &across),
            format!("{start}set Exposed face to Bottom (-Z), turn Base / floor over the exposed face off and set Pour from to Bottom (-Z)")
        );
        assert_eq!(
            note(&[outer, inner], &PouredFrom { open_top: true, ..across }),
            format!("{start}set Exposed face to Bottom (-Z), turn Base / floor over the exposed face off, set Pour from to Bottom (-Z) and set Top to Closed")
        );
        assert_eq!(note(&[outer, inner], &PouredFrom { floor: false, ..across }), format!("{start}set Pour from to Bottom (-Z)"));
        assert_eq!(note(&[outer, inner], &PouredFrom { floor: false, open_top: true, ..across }), format!("{start}set Pour from to Bottom (-Z) and set Top to Closed"));
        // No hole reaches a closed hollow, and no way of pouring does.
        let hollow = PieceHoles { closed: true, vent_fits: false, ..piece(2.0, false, false) };
        assert_eq!(note(&[outer, hollow], &capped), "the 2.0 ml piece, in a closed hollow of the part, has no pour hole and no vent");
        assert_eq!(
            note(&[outer, inner, hollow], &capped),
            "the 15.5 ml piece has no pour hole and no vent; the 2.0 ml piece, in a closed hollow of the part, has no pour hole and no vent: to fill every piece outside a closed hollow, set Exposed face to Bottom (-Z) and turn Base / floor over the exposed face off"
        );
        // With no side exposed there is nothing to advise.
        assert_eq!(note(&[piece(30.2, false, true), hollow], &PouredFrom { exposed: None, floor: false, ..across }), "the 30.2 ml piece has no pour hole; the 2.0 ml piece, in a closed hollow of the part, has no pour hole and no vent");
    }

    #[test]
    fn a_side_is_named_as_in_the_dialog() {
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let text = manifest.to_string();
        for side in [(0, -1.0), (0, 1.0), (1, -1.0), (1, 1.0), (2, -1.0), (2, 1.0)] {
            assert!(text.contains(&format!("\"{}\"", side_label(side))), "{}", side_label(side));
        }
        for field in ["Pour from", "Top", "Closed, with a pour hole", "Vents at (optional)", "Exposed face", "Base / floor over the exposed face"] {
            assert!(text.contains(&format!("\"{field}\"")), "{field}");
        }
    }

    #[test]
    fn a_closed_mold_half_and_extra_silicone_shells_have_their_own_wording() {
        assert_eq!(
            mold_shells_note("top", false),
            "the top half of the mold has a closed hollow inside it (more than one closed shell): the part cannot be released from the mold as made; open the hollow to the outside or add a core"
        );
        assert!(mold_shells_note("bottom", false).contains("the bottom half of the mold"));
        // Where the run joined separate lumps into the mold, the shells may be those lumps.
        assert_eq!(
            mold_shells_note("top", true),
            "the top half of the mold is in more than one piece, or may hold a closed hollow: look at it before printing, as a loose piece will not stay in place and a closed hollow stops the part being released"
        );
        assert!(mold_shells_note("bottom", true).contains("the bottom half of the mold"));
        // A silicone layer is open with a face exposed (1 shell) and encloses the part cavity otherwise (2).
        assert_eq!(normal_silicone_shells(true), 1);
        assert_eq!(normal_silicone_shells(false), 2);
    }

    #[test]
    fn the_key_offset_bound_leaves_room_beyond_the_key_probe() {
        // Defaults: 10 mm wall, 5 mm keys, 0.2 mm clearance -> 2.1 mm suggested limit.
        assert!((key_offset_bound(10.0, 5.0, 0.2) - 2.1).abs() < 1e-9, "{}", key_offset_bound(10.0, 5.0, 0.2));
        // No clearance lets the offset go a little further.
        assert!((key_offset_bound(10.0, 5.0, 0.0) - 2.3).abs() < 1e-9);
        // Small keys in a thick wall leave more room; large keys in the same wall leave less.
        assert!((key_offset_bound(20.0, 2.0, 0.2) - 8.6).abs() < 1e-9);
        assert!((key_offset_bound(20.0, 12.0, 0.5) - 3.3).abs() < 1e-9);
        // At the thinnest wall `check_wall` allows, the bound is 1.3 mm for any key and clearance.
        for (d, c) in [(5.0, 0.2), (2.0, 0.0), (8.0, 1.0)] {
            let shell = d + 2.0 * c + 2.0 * plan::MIN_MATERIAL;
            assert!(plan::check_wall(shell, Some((d, c)), None).is_ok());
            assert!((key_offset_bound(shell, d, c) - 1.3).abs() < 1e-9, "d={d} c={c}");
        }
        // A wall too thin for the keys clamps at zero instead of going negative.
        assert_eq!(key_offset_bound(5.0, 5.0, 0.2), 0.0);
        assert_eq!(key_offset_bound(3.0, 8.0, 1.0), 0.0);
    }

    #[test]
    fn the_key_constraint_only_applies_to_faces_that_can_reach_the_key_walls() {
        let pull = Frame::new(2).normal();
        let plane = |n: Value| json!({"surface_type": "plane", "plane_normal": n});
        // Top and bottom faces square to the pull keep the wall-only rule.
        assert!(!face_key_constrained(&plane(json!([0.0, 0.0, 1.0])), pull));
        assert!(!face_key_constrained(&plane(json!([0.0, 0.0, -1.0])), pull));
        // Side faces across the pull reach the walls the keys sit in.
        assert!(face_key_constrained(&plane(json!([-1.0, 0.0, 0.0])), pull));
        assert!(face_key_constrained(&plane(json!([0.0, 1.0, 0.0])), pull));
        // A tilted plane is not parallel to the pull either.
        assert!(face_key_constrained(&plane(json!([0.1, 0.0, 0.9949])), pull));
        assert!(!face_key_constrained(&plane(json!([0.01, 0.0, 0.9999])), pull));
        // Curved faces and faces without a plane normal are treated as able to reach the keys.
        assert!(face_key_constrained(&json!({"surface_type": "cylinder"}), pull));
        assert!(face_key_constrained(&json!({"surface_type": "other"}), pull));
        assert!(face_key_constrained(&json!({"surface_type": "plane"}), pull));
        assert!(face_key_constrained(&json!({"surface_type": "plane", "plane_normal": null}), pull));
        // The pull axis turns with the frame: a +Z face is a side wall when pulling along X.
        assert!(face_key_constrained(&plane(json!([0.0, 0.0, 1.0])), Frame::new(0).normal()));
        assert!(!face_key_constrained(&plane(json!([1.0, 0.0, 0.0])), Frame::new(0).normal()));
    }

    #[test]
    fn the_wall_rule_alone_limits_the_support_offset_keys_on_or_off() {
        for keys in [true, false] {
            let e = format!("{:?}", Options::read(&json!({"keys": keys, "support_offset": 8.0, "shell_wall": 10.0})).unwrap_err());
            assert!(e.contains("support_offset") && e.contains("would leave only 2 mm of wall") && e.contains("7 mm or less"), "{e}");
            // Past the 2.1 mm that keeps every key, but inside the wall rule: allowed.
            assert!(Options::read(&json!({"keys": keys, "support_offset": 3.0, "shell_wall": 10.0})).is_ok());
        }
    }

    #[test]
    fn a_key_is_put_down_to_thicker_silicone_only_near_a_picked_side_face() {
        let (mesh, _, list) = box_part([30.0, 20.0, 10.0]);
        let pull = Frame::new(2).normal();
        // Face 2 is the -X side: points up to 8 mm out from it are in a 5 + 3 mm layer.
        let side = side_face_triangles(&mesh, &list, &[2], pull);
        assert_eq!(side.len(), 2);
        assert!(all_within(&[[-7.2, 10.0, 5.0], [-7.9, 0.0, 10.0]], &side, 8.1));
        // One point out of its reach (a hole across the box, say) and the face is not the reason.
        assert!(!all_within(&[[-7.2, 10.0, 5.0], [37.2, 10.0, 5.0]], &side, 8.1));
        assert!(!all_within(&[[-8.5, 10.0, 5.0]], &side, 8.1));
        // A top face square to the pull is not counted, and nothing is in reach of no face.
        let top = side_face_triangles(&mesh, &list, &[0], pull);
        assert!(top.is_empty() && !all_within(&[[15.0, 10.0, 12.0]], &top, 8.1));
    }

    #[test]
    fn the_thicker_silicone_is_named_only_when_a_thinner_one_brings_a_key_back() {
        // Walls in the order -u, -v, +v, +u; `T` is a sound key, or one the silicone alone has taken.
        const T: bool = true;
        const F: bool = false;
        let top_pour = [F; 4];
        let from_first_wall = [T, F, F, F];
        assert_eq!(placed_keys(&[T, T, T, T], &top_pour), [0, 1, 2]);
        assert_eq!(placed_keys(&[T, T, T, T], &from_first_wall), [1, 2, 3]);
        assert_eq!(placed_keys(&[T, F, T, T], &from_first_wall), [0, 2, 3]);
        // The key taken would be placed: say so.
        assert!(silicone_costs_a_key(&[F, T, T, T], &[T, F, F, F], &top_pour));
        // With all four sound its wall faces the pour side and is left out anyway: say nothing.
        assert!(!silicone_costs_a_key(&[F, T, T, T], &[T, F, F, F], &from_first_wall));
        // Or it is the fourth of four with no wall facing the pour side.
        assert!(!silicone_costs_a_key(&[T, T, T, F], &[F, F, F, T], &top_pour));
        // One of each: the second would be placed.
        assert!(silicone_costs_a_key(&[F, F, T, T], &[T, T, F, F], &from_first_wall));
        // Facing the pour side but with another key lost to a hole, it is one of only three.
        assert!(silicone_costs_a_key(&[F, F, T, T], &[T, F, F, F], &from_first_wall));
        assert!(!silicone_costs_a_key(&[F, T, T, T], &[F; 4], &top_pour));
    }

    #[test]
    fn guarded_smooth_runs_span_at_most_three_gaps_and_share_boundary_sections() {
        // Rings moving 1 mm per gap with a 0.5 mm cell: jumps stay under 6 cells (3 mm), so runs are
        // cut only by the 3-gap span: (0,3), (3,6), (6,8) for 9 sections.
        let sections: Vec<(f64, Vec<(f64, f64)>)> = (0..9)
            .map(|k| (k as f64, vec![(k as f64, 0.0), (k as f64 + 0.5, 0.0), (k as f64 + 0.5, 1.0)]))
            .collect();
        let (runs, biggest, _, jumps) = smooth_runs(&sections, 0.5, 3);
        assert_eq!(runs, vec![(0, 3), (3, 6), (6, 8)]);
        assert_eq!(jumps.len(), 8);
        assert!((biggest - 1.0).abs() < 1e-9);
        // Four calls per section, one loft per run, one join, one history clean-up.
        assert_eq!(runs.len(), 3);
        assert_eq!(smooth_cost(std::slice::from_ref(&sections), 0.5), 4 * 9 + 3 + 1 + 1);
        assert_eq!(smooth_cost(&[sections.clone(), sections], 0.5), 2 * (4 * 9 + 3) + 1 + 1, "two tracks share the join and the clean-up");
    }

    #[test]
    fn a_big_move_or_dense_rings_are_lofted_gap_by_gap() {
        let runs = |jump: f64, points: usize| {
            let ring = |x: f64| (0..points).map(|k| (k as f64 / points as f64 * std::f64::consts::TAU).sin_cos()).map(|(s, c)| (x + 9.0 * c, 9.0 * s)).collect();
            let sections: Vec<(f64, Vec<(f64, f64)>)> = [0.0, 0.0, jump, jump].iter().enumerate().map(|(k, &x)| (k as f64, ring(x))).collect();
            smooth_runs(&sections, 0.5, 3).0
        };
        assert_eq!(runs(2.95, 96), vec![(0, 3)]);
        assert_eq!(runs(3.05, 96), vec![(0, 1), (1, 2), (2, 3)]);
        assert_eq!(runs(0.0, 192), vec![(0, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn guarded_smooth_runs_isolate_one_big_jump() {
        // One ring leaps 20 mm at gap 3 (over 6 cells of 0.6 mm = 3.6 mm): that gap is its own run.
        let sections: Vec<(f64, Vec<(f64, f64)>)> = (0..7)
            .map(|k| {
                let x = if k >= 4 { 20.0 } else { 0.0 };
                (k as f64, vec![(x, 0.0), (x + 1.0, 0.0), (x + 1.0, 1.0)])
            })
            .collect();
        let (runs, biggest, at, _) = smooth_runs(&sections, 0.6, 3);
        assert!((biggest - 20.0).abs() < 1e-9);
        assert_eq!(at, 4);
        assert_eq!(runs, vec![(0, 3), (3, 4), (4, 6)]);
        assert_eq!(smooth_cost(std::slice::from_ref(&sections), 0.6), 4 * 7 + 3 + 1 + 1);
    }

    /// A flat face at z = 0 looking up, `outline` its loop, on a part whose mesh is `mesh`.
    fn face_up(outline: Vec<(f64, f64)>) -> (SupportGeom, FacePlane) {
        let fp = FacePlane { c: [0.0; 3], n: [0.0, 0.0, 1.0], e1: [1.0, 0.0, 0.0], e2: [0.0, 1.0, 0.0] };
        (SupportGeom { fp: Some(fp), lo: [0.0; 2], hi: [40.0; 2], area: 1600.0, outline: vec![outline], flatten: Vec::new() }, fp)
    }

    /// The triangles of a box.
    fn box_mesh(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
        let points = (0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 0 { lo[i] } else { hi[i] })).collect();
        let triangles = vec![
            [0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4],
            [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5],
        ];
        Mesh { points, triangles, shift: [0.0; 3] }
    }

    fn l_outline() -> Vec<(f64, f64)> {
        vec![(0.0, 0.0), (40.0, 0.0), (40.0, 15.0), (15.0, 15.0), (15.0, 40.0), (0.0, 40.0)]
    }

    #[test]
    fn a_rectangle_keeps_its_distance_to_the_outside_of_the_mold() {
        let (g, fp) = face_up(l_outline());
        let (lo, hi) = ([-14.0, -14.0, -34.0], [54.0, 54.0, 14.0]);
        // 6 mm of silicone under a block that ends 14 mm up: 8 mm of wall, on that side.
        let (wall, side) = rectangle_wall(&g, &fp, 6.0, lo, hi, None);
        assert!((wall - 8.0).abs() < 1e-9 && side == (2, 1.0));
        // A block flush with the face's edge leaves none, unless that side is the exposed one.
        let flush = [0.0, -14.0, -34.0];
        assert_eq!(rectangle_wall(&g, &fp, 6.0, flush, hi, None), (0.0, (0, -1.0)));
        assert!((rectangle_wall(&g, &fp, 6.0, flush, hi, Some((0, -1.0))).0 - 8.0).abs() < 1e-9);
        // The face's own plane counts as well as the silicone's.
        assert!((rectangle_wall(&g, &fp, 6.0, [-14.0, -14.0, -2.0], hi, None).0 - 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_rectangle_overhangs_only_where_the_part_drops_away_by_more_than_the_layer() {
        let l = [face_up(l_outline()).0];
        let arms = [box_mesh([0.0, 0.0, -20.0], [40.0, 15.0, 0.0]), box_mesh([0.0, 15.0, -20.0], [15.0, 40.0, 0.0])];
        let on = |z: f64| Mesh::merged(&[arms[0].clone(), arms[1].clone(), box_mesh([15.0, 15.0, -20.0], [40.0, 40.0, z])]);
        let look = |mesh: &Mesh| under_rectangle(&l, 0, mesh, 4.0, 6.0);
        let overhangs = UnderRectangle { overhangs: true, ..Default::default() };
        // The L alone, or with a floor 7.5 mm down in its corner: mold under a 4 mm layer's edge.
        assert_eq!(look(&Mesh::merged(&arms)), overhangs);
        assert_eq!(look(&on(-7.5)), overhangs);
        // Less than 3 mm of it is a fin, however thin.
        for (z, thick) in [(-6.5, 2.5), (-4.3, 0.3), (-4.04, 0.04)] {
            assert!((look(&on(z)).thin.unwrap() - thick).abs() < 1e-6, "{z}");
        }
        // A floor 4 mm down: the layer on it reaches the rectangle.
        assert_eq!(look(&on(-4.0)), UnderRectangle::default());
        // A face that is its own rectangle has nothing beside it.
        let whole = [face_up(vec![(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)]).0];
        assert_eq!(under_rectangle(&whole, 0, &box_mesh([0.0, 0.0, -20.0], [40.0, 40.0, 0.0]), 4.0, 6.0), UnderRectangle::default());
    }

    #[test]
    fn the_finished_mold_tells_a_loose_piece() {
        let whole = face_up(vec![(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)]).0;
        let l = [face_up(l_outline()).0];
        let check = LooseCheck { support_geom: &l, support: 6.0, wmin: [-14.0, -14.0, -34.0], wmax: [54.0, 54.0, 16.0], exposed: None, floor: false, whole: true };
        let piece = |lo, hi, shells| BoxAndShells { lo, hi, mm3: 0.0, shells: Some(shells) };
        let half = |shells: u64| piece([-14.0, -14.0, -10.0], [54.0, 54.0, 16.0], shells);
        assert!(check.refuse(&[half(1), half(1)]).is_ok());
        assert!(check.refuse(&[half(1), half(2)]).is_err());
        // Lumps the mold had already are not the rectangle's.
        assert!(LooseCheck { whole: false, ..check }.refuse(&[half(2)]).is_ok());
        // A further piece is loose at a rectangle, unless it is a speck or reaches the outside.
        let plug = |hi: f64, z: f64| [piece([20.0, 20.0, z - 8.0], [hi, 30.0, z], 1)];
        assert!(check.refuse(&plug(30.0, 0.0)).is_err());
        assert!(check.refuse(&plug(30.0, -5.0)).is_ok());
        assert!(check.refuse(&plug(20.001, 0.0)).is_ok());
        assert!(check.refuse(&plug(54.0, 0.0)).is_ok());
        // The exposed side holds nothing without a floor.
        let open = |floor: bool| LooseCheck { exposed: Some((0, 1.0)), floor, ..check };
        assert!(open(false).refuse(&plug(54.0, 0.0)).is_err());
        assert!(open(true).refuse(&plug(54.0, 0.0)).is_err());
        assert!(open(true).refuse(&plug(59.0, 0.0)).is_ok());
        // A face that is its own rectangle adds nothing to cut with.
        assert!(LooseCheck { support_geom: &[whole], ..check }.refuse(&plug(30.0, 0.0)).is_ok());
        // Nor is a piece beside a tilted rectangle at it, though their boxes meet.
        let (mut g, mut fp) = face_up(l_outline());
        let s = std::f64::consts::FRAC_1_SQRT_2;
        (fp.n, fp.e1) = ([-s, 0.0, s], [s, 0.0, s]);
        g.fp = Some(fp);
        let tilted = LooseCheck { support_geom: &[g], wmin: [-50.0; 3], wmax: [80.0; 3], ..check };
        assert!(tilted.refuse(&[piece([18.0, 10.0, 0.0], [26.0, 20.0, 6.0], 1)]).is_ok());
        assert!(tilted.refuse(&[piece([12.0, 10.0, 6.0], [20.0, 20.0, 14.0], 1)]).is_err());
    }

    #[test]
    fn a_rectangle_tells_a_thin_blade_of_mold() {
        // Two 15 mm bars level with the face, a slot between them right across, 20 mm deep.
        let look = |slot: f64| {
            let mut g = face_up(vec![(0.0, 0.0), (15.0, 0.0), (15.0, 60.0), (0.0, 60.0)]).0;
            // One U-shaped face: the bars joined at one end.
            g.outline = vec![vec![(0.0, 0.0), (30.0 + slot, 0.0), (30.0 + slot, 60.0), (15.0 + slot, 60.0), (15.0 + slot, 10.0), (15.0, 10.0), (15.0, 60.0), (0.0, 60.0)]];
            let mesh = Mesh::merged(&[
                box_mesh([0.0, 0.0, -30.0], [15.0, 60.0, 0.0]),
                box_mesh([15.0 + slot, 0.0, -30.0], [30.0 + slot, 60.0, 0.0]),
                box_mesh([15.0, 0.0, -30.0], [15.0 + slot, 10.0, 0.0]),
                box_mesh([15.0, 10.0, -30.0], [15.0 + slot, 60.0, -20.0]),
            ]);
            under_rectangle(&[g], 0, &mesh, 4.0, 6.0)
        };
        assert_eq!(look(10.0).thin, Some(f64::INFINITY));
        assert_eq!(look(12.0), UnderRectangle { overhangs: true, ..Default::default() });
        assert_eq!(look(7.5), UnderRectangle::default());
    }

    #[test]
    fn a_rectangle_looks_under_itself_only() {
        // A bridge over the L's corner, clear of the face: the mold under it is still there.
        let l = [face_up(l_outline()).0];
        let mesh = Mesh::merged(&[box_mesh([0.0, 0.0, -20.0], [40.0, 15.0, 0.0]), box_mesh([0.0, 15.0, -20.0], [15.0, 40.0, 0.0]), box_mesh([15.0, 15.0, 5.0], [40.0, 40.0, 8.0])]);
        assert!(under_rectangle(&l, 0, &mesh, 4.0, 6.0).overhangs);
    }

    #[test]
    fn a_rectangle_knows_the_other_supported_faces_under_it() {
        let arms = [box_mesh([0.0, 0.0, -20.0], [40.0, 15.0, 0.0]), box_mesh([0.0, 15.0, -20.0], [15.0, 40.0, 0.0])];
        let look = |z: f64| {
            let mesh = Mesh::merged(&[arms[0].clone(), arms[1].clone(), box_mesh([15.0, 15.0, -20.0], [40.0, 40.0, z])]);
            let (mut floor, mut fp) = face_up(vec![(15.0, 15.0), (40.0, 15.0), (40.0, 40.0), (15.0, 40.0)]);
            fp.c[2] = z;
            floor.fp = Some(fp);
            under_rectangle(&[face_up(l_outline()).0, floor], 0, &mesh, 4.0, 6.0)
        };
        // A picked floor near enough to be thickened, level with the face, and out of reach: its own
        // 6 mm layer (not 4) then leaves a fin, or enough mold.
        assert_eq!(look(-3.0).covers, Some(1));
        assert_eq!(look(-6.0).covers, Some(1));
        assert_eq!(look(0.0), UnderRectangle::default());
        assert!(look(-6.3).covers.is_none() && (look(-6.3).thin.unwrap() - 0.3).abs() < 1e-6);
        assert_eq!(look(-9.5), UnderRectangle { overhangs: true, ..Default::default() });
    }

    #[test]
    fn the_estimate_counts_rectangles_on_every_layer() {
        let mesh = box_mesh([0.0, 0.0, -20.0], [40.0, 40.0, 0.0]);
        let bounds = Bounds { min: [0.0, 0.0, -20.0], max: [40.0, 40.0, 0.0] };
        let est = |footprint: &str, curved: bool, by_offset: bool| {
            let o = Options::read(&json!({"support_faces": [0, 1], "support_insert": false, "support_offset": 2, "support_footprint": footprint})).unwrap();
            let mut geoms = vec![face_up(l_outline()).0, face_up(l_outline()).0];
            if curved {
                geoms[1].fp = None;
            }
            let cuts = RunCuts { support_geom: &geoms, placed: 0, doors: Some(1), probed: 0, by_offset };
            estimate_run_calls(&o, &cuts, 9, &mesh, &bounds).unwrap().0
        };
        let more = |curved, by_offset| {
            let (plate, tight) = (est("plate", curved, by_offset), est("tight", curved, by_offset));
            (plate.least - tight.least, plate.most - tight.most)
        };
        // Six a rectangle and a join each, a look at a mold in one piece and one at the doors; the
        // exact offset looks at the mold before them too.
        assert_eq!(more(false, false), (12, 16));
        assert_eq!(more(false, true), (13, 17));
        assert_eq!(more(true, true), (7, 10));
    }

    #[test]
    fn without_an_insert_the_layer_is_made_flat_over_the_face_only() {
        let g = face_up(l_outline()).0;
        let mesh = box_mesh([0.0, 0.0, -20.0], [40.0, 40.0, 0.0]);
        let flat = |insert: bool| {
            let o = Options::read(&json!({"support_faces": [0], "support_insert": insert, "support_offset": 2, "support_footprint": "plate"})).unwrap();
            let loops = flatten_footprint(&o, &mesh, &g, "the face", &mut keepout::Work::new(keepout::Work::PER_RUN)).unwrap();
            loops.iter().map(|l| poly_area(l)).sum::<f64>()
        };
        assert!((flat(false) - poly_area(&l_outline())).abs() < 1e-6);
        assert!(flat(true) > 1600.0);
    }

    #[test]
    fn rectangular_without_an_insert_refuses_any_thinning() {
        let read = |offset: f64, insert: bool| Options::read(&json!({"support_faces": [0], "support_insert": insert, "support_offset": offset, "support_footprint": "plate"}));
        assert!(read(-0.01, false).is_err());
        assert!(read(0.0, false).is_ok_and(|o| !adds_rectangles(&o)));
        assert!(read(2.0, false).is_ok_and(|o| adds_rectangles(&o)));
        // With an insert, the footprint is the insert's.
        assert!(read(-0.01, true).is_ok());
        assert!(read(2.0, true).is_ok_and(|o| !adds_rectangles(&o)));
    }
}
