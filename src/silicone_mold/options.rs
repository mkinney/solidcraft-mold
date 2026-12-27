//! The Silicone Mold's settings, read from the dialog.

use super::{
    BACKING_MM, MAX_VENTS, Method, OutlineDensity, PegDensity, PegLength, PegLock, PegRootMode, Second, Splits, SupportFootprint,
    SupportStyle,
};
use crate::casting::{self, flag, num, positive};
use crate::craft::plugin::types::PluginError;
use crate::host;
use crate::invalid;
use crate::plan::{self, Frame, Parting};
use crate::ports::{Direction, End};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct Options {
    /// The part is a mesh: [`super::make`] sets it, so messages leave out the exact offset.
    pub(super) on_mesh: bool,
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

#[cfg(test)]
mod tests {
    use super::Options;
    use serde_json::json;

    #[test]
    fn the_wall_rule_alone_limits_the_support_offset_keys_on_or_off() {
        for keys in [true, false] {
            let e = format!("{:?}", Options::read(&json!({"keys": keys, "support_offset": 8.0, "shell_wall": 10.0})).unwrap_err());
            assert!(e.contains("support_offset") && e.contains("would leave only 2 mm of wall") && e.contains("7 mm or less"), "{e}");
            // Past the 2.1 mm that keeps every key, but inside the wall rule: allowed.
            assert!(Options::read(&json!({"keys": keys, "support_offset": 3.0, "shell_wall": 10.0})).is_ok());
        }
    }
}
