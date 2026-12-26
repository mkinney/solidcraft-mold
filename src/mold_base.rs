//! Mold Base: the plates, risers, guide pins and clamping screws of a mold base, with every size a
//! user parameter of the design (#74). A changed parameter moves the steel without this tool.
//!
//! The size comes from a row of the mold maker's own table ([`crate::mold_table`]) or from the
//! fields. MoldCraft brings no catalog: the default sizes are made up. [`update_fields`] fills the
//! dialog's lists from the tables, and the tables can be kept for the next mold.
//!
//! [`steps`] says once what the base is made of, in expressions ([`E`]) over the sizes, and
//! [`make`] draws it as sketches and extrudes that keep the expressions.
//!
//! SolidCraft rebuilds without asking whether the base still makes sense: a riser moved off its
//! screws is drilled beside the hole and nothing is said. So [`checks`] are used twice: they refuse
//! a run, and each one is left in the design as a parameter, the square root of the room left, which
//! can't be worked out with no room left. A parameter in error is easy to miss, so an empty sketch
//! named `CHECK ...` stands on it and fails in the timeline. (Several parameters changed in one
//! command are refused together instead, with the name of the check's parameter.)
//!
//! X runs along the mold's length and Y across it, from the middle of the mold. The risers lie along
//! X: the clamping screws stand in rows along X and all go through the risers, so a screw in the
//! middle (X 0) needs a riser there. Z 0 is the underside of the bottom clamp plate.

use crate::casting::flag;
use crate::craft::plugin::types::PluginError;
use crate::craft::plugin::user_storage;
use crate::host::{self, run, step};
use crate::invalid;
use crate::mold_table::{Screws, Table};
use crate::plan::round;
use serde_json::{Map, Value, json};
use std::f64::consts::PI;
use std::ops::{Add, Sub};

/// The sizes: the parameter (and field), its made-up default in mm, and its note in the design's
/// parameter table. A base has those its plates and screws need ([`Kind::has`]).
const SIZES: [(&str, f64, &str); 23] = [
    ("mold_width", 200.0, "Width of all plates, along Y"),
    ("mold_length", 240.0, "Length of all plates, along X"),
    ("plate_a", 50.0, "Thickness of the A plate"),
    ("plate_b", 60.0, "Thickness of the B plate"),
    ("riser", 70.0, "Height of the risers"),
    ("stripper_plate", 22.0, "Thickness of the stripper plate, on the B plate"),
    ("support_plate", 30.0, "Thickness of the support plate, under the B plate"),
    ("plate_x1", 20.0, "Thickness of the X-1 plate, under the A plate"),
    ("clamp_top", 25.0, "Thickness of the top clamp plate"),
    ("clamp_bottom", 25.0, "Thickness of the bottom clamp plate"),
    ("riser_width", 35.0, "Width of each riser, along Y"),
    ("guide_pin_dia", 18.0, "Diameter of the guide pins"),
    ("guide_pin_x", 98.0, "Guide pins, from the middle along X"),
    ("guide_pin_y", 78.0, "Guide pins, from the middle along Y"),
    ("screw_dia", 12.0, "Diameter of the clamping screws"),
    ("screw_head_dia", 18.0, "Diameter of the screw heads"),
    ("screw_head_height", 12.0, "Height of the screw heads, sunk in the bottom clamp plate"),
    ("screw_depth", 24.0, "How far the screws go into the B plate"),
    ("screw_x1", 60.0, "Clamping screws, first place from the middle along X"),
    ("screw_x2", 20.0, "Clamping screws, second place from the middle along X"),
    ("screw_x3", -60.0, "Clamping screws, third place from the middle along X"),
    ("screw_y", 82.0, "Clamping screws, from the middle along Y"),
    ("hole_clear", 0.1, "Gap round the guide pins and screws, each side"),
];

/// The least steel or room a check asks for, mm: enough that no wall comes out as nothing. It is
/// no rule for strength.
const ROOM: f64 = 1.0;

/// The least a size may be, mm: a gap may be nothing, and a place may be on the other side.
fn least(name: &str) -> f64 {
    match name {
        "hole_clear" => 0.0,
        "screw_x2" | "screw_x3" => f64::NEG_INFINITY,
        _ => 0.1,
    }
}

/// The thicknesses that can be picked from the table of plates in stock: the column, the field of
/// the pick, and the size.
const STOCK: [(&str, &str, &str); 4] =
    [("A", "plate_a_pick", "plate_a"), ("B", "plate_b_pick", "plate_b"), ("Riser", "riser_pick", "riser"), ("X-1", "plate_x1_pick", "plate_x1")];

const PINS: [&str; 4] = ["Guide pin 1", "Guide pin 2", "Guide pin 3", "Guide pin 4"];
const SCREWS: [&str; 8] = [
    "Clamping screw 1", "Clamping screw 2", "Clamping screw 3", "Clamping screw 4",
    "Clamping screw 5", "Clamping screw 6", "Clamping screw 7", "Clamping screw 8",
];

/// Which plates and how many screws a base has. This is fixed when it is made.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kind {
    screws: Screws,
    stripper: bool,
    support: bool,
    x1: bool,
}

impl Kind {
    fn has(&self, size: &str) -> bool {
        match size {
            "stripper_plate" => self.stripper,
            "support_plate" => self.support,
            "plate_x1" => self.x1,
            "screw_x2" => self.screws != Screws::Four,
            "screw_x3" => self.screws == Screws::Six,
            _ => true,
        }
    }

    fn sizes(&self) -> impl Iterator<Item = (&'static str, f64, &'static str)> {
        let kind = *self;
        SIZES.into_iter().filter(move |s| kind.has(s.0))
    }

    /// The names of those of these plates the base has.
    fn plates(&self, names: &[&'static str]) -> Vec<&'static str> {
        let has = |n: &str| match n {
            "Stripper plate" => self.stripper,
            "Support plate" => self.support,
            "X-1 plate" => self.x1,
            _ => true,
        };
        names.iter().copied().filter(|n| has(n)).collect()
    }

    /// The sum of those of these thicknesses the base has.
    fn stack(&self, thicknesses: &[&'static str]) -> E {
        thicknesses.iter().filter(|t| self.has(t)).map(|t| P(t)).reduce(E::add).unwrap_or(Mm(0.0))
    }

    /// Where the screws stand along X (#74): at X1 on both sides; at X1, X2 (the middle) and X3; or
    /// at X1 and X2 on both sides. Each place has a screw at +Y and one at -Y.
    fn screw_places(&self) -> Vec<E> {
        let (x1, x2) = (|| P("screw_x1"), || P("screw_x2"));
        match self.screws {
            Screws::Four => vec![x1(), neg(x1())],
            Screws::Six => vec![x1(), x2(), P("screw_x3")],
            Screws::Eight => vec![x1(), x2(), neg(x2()), neg(x1())],
        }
    }

    fn screw_names(&self) -> Vec<&'static str> {
        SCREWS[..self.screws.count()].to_vec()
    }
}

#[derive(Clone, Debug)]
struct Sizes([f64; SIZES.len()]);

impl Sizes {
    fn index(name: &str) -> usize {
        SIZES.iter().position(|s| s.0 == name).expect("a size of the base")
    }

    fn get(&self, name: &str) -> f64 {
        self.0[Self::index(name)]
    }

    fn set(&mut self, name: &str, value: f64) {
        self.0[Self::index(name)] = value;
    }
}

/// An expression over the sizes: text for SolidCraft, a number here.
#[derive(Clone, Debug)]
enum E {
    Mm(f64),
    P(&'static str),
    Sum(Box<E>, Box<E>),
    Less(Box<E>, Box<E>),
    Half(Box<E>),
    Twice(Box<E>),
    Neg(Box<E>),
    Min(Vec<E>),
    Max(Vec<E>),
    Hypot(Box<E>, Box<E>),
}
use E::{Max, Min, Mm, P};

impl Add for E {
    type Output = E;
    fn add(self, b: E) -> E {
        E::Sum(self.into(), b.into())
    }
}

impl Sub for E {
    type Output = E;
    fn sub(self, b: E) -> E {
        E::Less(self.into(), b.into())
    }
}

fn half(e: E) -> E {
    E::Half(e.into())
}
fn twice(e: E) -> E {
    E::Twice(e.into())
}
fn neg(e: E) -> E {
    E::Neg(e.into())
}
fn hypot(a: E, b: E) -> E {
    E::Hypot(a.into(), b.into())
}
/// How far something is from the middle, or from something else, whichever side it is on.
fn off(e: E) -> E {
    Max(vec![e.clone(), neg(e)])
}

impl E {
    fn value(&self, s: &Sizes) -> f64 {
        match self {
            Mm(x) => *x,
            P(name) => s.get(name),
            E::Sum(a, b) => a.value(s) + b.value(s),
            E::Less(a, b) => a.value(s) - b.value(s),
            E::Half(a) => a.value(s) / 2.0,
            E::Twice(a) => a.value(s) * 2.0,
            E::Neg(a) => -a.value(s),
            Min(all) => all.iter().map(|e| e.value(s)).fold(f64::INFINITY, f64::min),
            Max(all) => all.iter().map(|e| e.value(s)).fold(f64::NEG_INFINITY, f64::max),
            E::Hypot(a, b) => a.value(s).hypot(b.value(s)),
        }
    }

    fn text(&self) -> String {
        let tight = |e: &E| if matches!(e, E::Sum(..) | E::Less(..) | E::Neg(..)) { format!("({})", e.text()) } else { e.text() };
        let list = |all: &[E]| all.iter().map(E::text).collect::<Vec<_>>().join(", ");
        match self {
            Mm(x) => format!("{x} mm"),
            P(name) => name.to_string(),
            E::Sum(a, b) => format!("{} + {}", a.text(), b.text()),
            E::Less(a, b) => format!("{} - {}", a.text(), tight(b)),
            E::Half(a) => format!("{}/2", tight(a)),
            E::Twice(a) => format!("2*{}", tight(a)),
            E::Neg(a) => format!("-{}", tight(a)),
            Min(all) => format!("min({})", list(all)),
            Max(all) => format!("max({})", list(all)),
            E::Hypot(a, b) => format!("hypot({}, {})", a.text(), b.text()),
        }
    }
}

#[derive(Clone, Debug)]
enum Shape {
    /// Two opposite corners.
    Rect([E; 2], [E; 2]),
    /// The middle and the diameter.
    Circle([E; 2], E),
}

#[derive(Clone, Debug)]
enum Op {
    /// A new body of each shape, with these names.
    New(Vec<&'static str>),
    /// Each shape joined to the body with the same place in the list.
    Join(Vec<&'static str>),
    /// All shapes cut out of all these bodies.
    Cut(Vec<&'static str>),
}

/// One sketch and its extrude.
#[derive(Clone, Debug)]
struct Step {
    name: &'static str,
    shapes: Vec<Shape>,
    from: E,
    height: E,
    op: Op,
}

/// The thicknesses from the bottom up, to the underside of B and to the top clamp plate.
const UNDER_B: [&str; 3] = ["clamp_bottom", "riser", "support_plate"];
const TOP_OF_A: [&str; 7] = ["clamp_bottom", "riser", "support_plate", "plate_b", "stripper_plate", "plate_x1", "plate_a"];
/// The plates the guide pins go through, from the bottom up, and their thicknesses.
const PINNED: [&str; 4] = ["B plate", "Stripper plate", "X-1 plate", "A plate"];
const PIN_LENGTH: [&str; 4] = ["plate_b", "stripper_plate", "plate_x1", "plate_a"];

/// What the base is made of, in the order of the timeline.
fn steps(k: &Kind) -> Vec<Step> {
    let (x, y) = (|| half(P("mold_length")), || half(P("mold_width")));
    let plate = || vec![Shape::Rect([neg(x()), neg(y())], [x(), y()])];
    let risers = vec![
        Shape::Rect([neg(x()), neg(y())], [x(), P("riser_width") - y()]),
        Shape::Rect([neg(x()), y() - P("riser_width")], [x(), y()]),
    ];
    let clear = |d| P(d) + twice(P("hole_clear"));
    // A circle at each place along X, at +Y and at -Y.
    let circles = |places: Vec<E>, y: &'static str, d: E| -> Vec<Shape> {
        places.into_iter().flat_map(|x| [P(y), neg(P(y))].map(|y| Shape::Circle([x.clone(), y], d.clone()))).collect()
    };
    let pins = |d| circles(vec![P("guide_pin_x"), neg(P("guide_pin_x"))], "guide_pin_y", d);
    let screws = |d| circles(k.screw_places(), "screw_y", d);
    let head = || P("screw_head_height");
    let under_b = || k.stack(&UNDER_B);
    let new = |name, shapes, from, height, bodies| Step { name, shapes, from, height, op: Op::New(bodies) };
    let cut = |name, shapes, from, height, bodies| Step { name, shapes, from, height, op: Op::Cut(bodies) };
    let mut all = vec![
        new("Bottom clamp plate", plate(), Mm(0.0), P("clamp_bottom"), vec!["Bottom clamp plate"]),
        new("Risers", risers, P("clamp_bottom"), P("riser"), vec!["Riser front", "Riser back"]),
    ];
    for (name, below, thickness) in [
        ("Support plate", &TOP_OF_A[..2], "support_plate"),
        ("B plate", &TOP_OF_A[..3], "plate_b"),
        ("Stripper plate", &TOP_OF_A[..4], "stripper_plate"),
        ("X-1 plate", &TOP_OF_A[..5], "plate_x1"),
        ("A plate", &TOP_OF_A[..6], "plate_a"),
        ("Top clamp plate", &TOP_OF_A[..], "clamp_top"),
    ] {
        if k.has(thickness) {
            all.push(new(name, plate(), k.stack(below), P(thickness), vec![name]));
        }
    }
    all.extend([
        new("Guide pins", pins(P("guide_pin_dia")), under_b(), k.stack(&PIN_LENGTH), PINS.to_vec()),
        cut("Guide pin holes", pins(clear("guide_pin_dia")), under_b(), k.stack(&PIN_LENGTH), k.plates(&PINNED)),
        new("Screw heads", screws(P("screw_head_dia")), Mm(0.0), head(), k.screw_names()),
        Step { name: "Screw shanks", shapes: screws(P("screw_dia")), from: head(), height: under_b() - head() + P("screw_depth"), op: Op::Join(k.screw_names()) },
        cut("Screw head holes", screws(clear("screw_head_dia")), Mm(0.0), head(), vec!["Bottom clamp plate"]),
        cut("Screw holes", screws(clear("screw_dia")), head(), under_b() - head(), k.plates(&["Bottom clamp plate", "Riser front", "Riser back", "Support plate"])),
        cut("Screw threads", screws(P("screw_dia")), under_b(), P("screw_depth"), vec!["B plate"]),
    ]);
    all
}

/// Something that must hold for the base to make sense: the room there is, which must be more than
/// [`ROOM`], the field to change first, and what to do.
struct Check {
    /// The parameter's name.
    parameter: &'static str,
    /// The sketch's name.
    name: &'static str,
    room: E,
    field: &'static str,
    fix: &'static str,
}

fn checks(k: &Kind) -> Vec<Check> {
    let radius = |d| half(P(d)) + P("hole_clear");
    let (x, y) = (|| half(P("mold_length")), || half(P("mold_width")));
    let places = k.screw_places();
    // The places on one side are enough where the other side is their mirror image.
    let side: Vec<E> = match k.screws {
        Screws::Four => places[..1].to_vec(),
        Screws::Six => places.clone(),
        Screws::Eight => places[..2].to_vec(),
    };
    let to_the_end = |r: E| Min(side.iter().map(|p| x() - off(p.clone())).collect()) - r;
    // How far the middles of any two screws in a row are apart, half of it.
    let mut apart = Vec::new();
    for (i, a) in side.iter().enumerate() {
        apart.extend(side[i + 1..].iter().map(|b| half(off(a.clone() - b.clone()))));
        if k.screws != Screws::Six {
            apart.push(off(a.clone()));
        }
    }
    if k.screws == Screws::Eight {
        // The first place and the mirror image of the second.
        apart.push(half(off(side[0].clone() + side[1].clone())));
    }
    // More than ROOM when the size is more than its least.
    let sizes = k.sizes().filter(|s| least(s.0).is_finite()).map(|s| P(s.0) + Mm(ROOM + 0.001 - least(s.0))).collect();
    vec![
        Check { parameter: "check_sizes", name: "CHECK every size is above 0", room: Min(sizes), field: "mold_width", fix: "make every size bigger" },
        Check {
            parameter: "check_risers", name: "CHECK the risers leave room between them",
            room: P("mold_width") - twice(P("riser_width")),
            field: "riser_width",
            fix: "make the risers narrower",
        },
        Check {
            parameter: "check_guide_pins", name: "CHECK the guide pins stay inside the plates",
            room: Min(vec![x() - P("guide_pin_x"), y() - P("guide_pin_y"), P("guide_pin_x"), P("guide_pin_y")]) - radius("guide_pin_dia"),
            field: "guide_pin_x",
            fix: "move the guide pins, or make them thinner",
        },
        Check {
            parameter: "check_screws_risers", name: "CHECK the screws go through the risers",
            room: Min(vec![P("screw_y") - (y() - P("riser_width")) - radius("screw_dia"), y() - P("screw_y") - radius("screw_dia"), to_the_end(radius("screw_dia"))]),
            field: "screw_y",
            fix: "move the screws over the risers, or make the risers wider",
        },
        Check {
            parameter: "check_screw_heads", name: "CHECK the screw heads fit the bottom clamp plate",
            room: Min(vec![
                y() - P("screw_y") - radius("screw_head_dia"),
                to_the_end(radius("screw_head_dia")),
                P("clamp_bottom") - P("screw_head_height"),
                half(P("screw_head_dia")) - half(P("screw_dia")) - P("hole_clear"),
            ]),
            field: "screw_head_height",
            fix: "make the clamp plate thicker than the heads, keep the heads inside it, and make them wider than the screws",
        },
        Check {
            parameter: "check_screws_apart", name: "CHECK the screws stay clear of each other",
            room: Min(apart.into_iter().chain([P("screw_y")]).collect()) - radius("screw_head_dia"),
            field: "screw_x1",
            fix: "move the screws apart, or make their heads smaller",
        },
        Check {
            parameter: "check_screws_guide_pins", name: "CHECK the screws stay clear of the guide pins",
            room: Min(side.iter().map(|p| hypot(P("guide_pin_x") - off(p.clone()), P("guide_pin_y") - P("screw_y"))).collect()) - radius("guide_pin_dia") - half(P("screw_dia")),
            field: "screw_x1",
            fix: "move the screws away from the guide pins",
        },
        Check {
            parameter: "check_screw_ends", name: "CHECK the screws end in the B plate",
            room: P("plate_b") - P("screw_depth"),
            field: "screw_depth",
            fix: "make the screws less deep in the B plate",
        },
    ]
}

/// The first size that is too small, else the first check that does not hold.
fn refuse(k: &Kind, s: &Sizes) -> Result<(), (&'static str, String)> {
    for (name, _, note) in k.sizes() {
        if s.get(name) < least(name) {
            return Err((name, format!("`{name}` ({note}) is {} mm: it must be at least {} mm", round(s.get(name)), least(name))));
        }
    }
    for c in checks(k) {
        let room = c.room.value(s);
        if room.is_nan() || room <= ROOM {
            let what = c.name.trim_start_matches("CHECK ");
            return Err((c.field, format!("this must hold, with more than {ROOM} mm to spare: {what}. Now there is {} mm: {}", round(room), c.fix)));
        }
    }
    Ok(())
}

/// Each body's volume worked out by hand, mm³, for sizes that pass the checks.
fn volumes(k: &Kind, s: &Sizes) -> Vec<(&'static str, f64)> {
    let g = |n| if k.has(n) { s.get(n) } else { 0.0 };
    let round_of = |d: f64| PI / 4.0 * d * d;
    let n = k.screws.count() as f64;
    let (plate, gap) = (g("mold_width") * g("mold_length"), 2.0 * g("hole_clear"));
    let pinned = plate - 4.0 * round_of(g("guide_pin_dia") + gap);
    let screw_hole = round_of(g("screw_dia") + gap);
    let head = g("screw_head_height");
    let riser = (g("riser_width") * g("mold_length") - n / 2.0 * screw_hole) * g("riser");
    let pin = round_of(g("guide_pin_dia")) * (g("plate_a") + g("plate_x1") + g("stripper_plate") + g("plate_b"));
    let screw = round_of(g("screw_head_dia")) * head + round_of(g("screw_dia")) * (g("clamp_bottom") + g("riser") + g("support_plate") - head + g("screw_depth"));
    let mut all = vec![
        ("Bottom clamp plate", plate * g("clamp_bottom") - n * round_of(g("screw_head_dia") + gap) * head - n * screw_hole * (g("clamp_bottom") - head)),
        ("Riser front", riser),
        ("Riser back", riser),
        ("Support plate", (plate - n * screw_hole) * g("support_plate")),
        ("B plate", pinned * g("plate_b") - n * round_of(g("screw_dia")) * g("screw_depth")),
        ("Stripper plate", pinned * g("stripper_plate")),
        ("X-1 plate", pinned * g("plate_x1")),
        ("A plate", pinned * g("plate_a")),
        ("Top clamp plate", plate * g("clamp_top")),
    ];
    let there = k.plates(&all.iter().map(|v| v.0).collect::<Vec<_>>());
    all.retain(|v| there.contains(&v.0));
    all.extend(PINS.map(|n| (n, pin)));
    all.extend(k.screw_names().into_iter().map(|n| (n, screw)));
    all
}

/// The two tables, as text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tables {
    sizes: String,
    stock: String,
}

/// The names the tables are kept under in the user's settings.
const KEPT_SIZES: &str = "mold_base_sizes";
const KEPT_STOCK: &str = "mold_base_stock";

impl Tables {
    /// The tables pasted into the fields.
    fn pasted(p: &Value) -> Tables {
        let text = |k: &str| p.get(k).and_then(Value::as_str).filter(|t| !t.trim().is_empty()).unwrap_or("").to_string();
        Tables { sizes: text("sizes_table"), stock: text("stock_table") }
    }

    /// These, and for one that is empty the one kept from an earlier run.
    fn or_kept(&self) -> Result<Tables, PluginError> {
        let kept = |text: &str, key: &str| -> Result<String, PluginError> {
            if !text.is_empty() {
                return Ok(text.to_string());
            }
            host::count_setting();
            let json = user_storage::get(key)?;
            Ok(json.and_then(|j| serde_json::from_str::<String>(&j).ok()).unwrap_or_default())
        };
        Ok(Tables { sizes: kept(&self.sizes, KEPT_SIZES)?, stock: kept(&self.stock, KEPT_STOCK)? })
    }

    /// Keeps the pasted tables for the next run, or forgets those kept.
    fn keep(&self, keep: bool) -> Result<(), PluginError> {
        for (key, text) in [(KEPT_SIZES, &self.sizes), (KEPT_STOCK, &self.stock)] {
            if keep && text.is_empty() {
                continue;
            }
            host::count_setting();
            if keep {
                user_storage::set(key, &json!(text).to_string())?;
            } else {
                user_storage::remove(key)?;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    /// The sizes in the fields.
    sizes: Sizes,
    kind: Kind,
    /// The name of the row to use, or nothing.
    size: String,
    /// What was picked from each list of [`STOCK`], or nothing.
    picks: [String; STOCK.len()],
    pasted: Tables,
    keep: bool,
}

/// A base ready to make.
#[derive(Clone, Debug)]
struct Base {
    kind: Kind,
    sizes: Sizes,
    /// The sizes that came from the row, and what it says that the base does not use.
    from_row: Vec<(&'static str, f64)>,
    unused: Vec<String>,
}

impl Options {
    pub fn read(p: &Value) -> Result<Self, PluginError> {
        let mut sizes = Sizes(SIZES.map(|s| s.1));
        for (name, ..) in SIZES {
            if let Some(x) = p.get(name).and_then(Value::as_f64) {
                sizes.set(name, x);
            }
        }
        let text = |k| p.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        let screws = match text("screws").as_str() {
            "" | "4" => Screws::Four,
            "6" => Screws::Six,
            "8" => Screws::Eight,
            other => return Err(invalid("screws", format!("there are bases with 4, 6 or 8 clamping screws, not `{other}`"))),
        };
        if screws == Screws::Six {
            // The second place is the middle.
            sizes.set("screw_x2", 0.0);
        }
        Ok(Options {
            sizes,
            kind: Kind { screws, stripper: flag(p, "stripper", false), support: flag(p, "support", false), x1: flag(p, "x1", false) },
            size: text("size"),
            picks: STOCK.map(|s| text(s.1)),
            pasted: Tables::pasted(p),
            keep: flag(p, "keep_tables", true),
        })
    }

    /// The base these options ask for, with the tables to look in.
    fn base(&self, tables: &Tables) -> Result<Base, (&'static str, String)> {
        let mut b = Base { kind: self.kind, sizes: self.sizes.clone(), from_row: Vec::new(), unused: Vec::new() };
        let table = match tables.sizes.as_str() {
            "" => None,
            // A kept table is only looked at when it is used.
            _ if self.pasted.sizes.is_empty() && self.size.is_empty() => None,
            text => Some(Table::read(text).map_err(|e| ("sizes_table", e))?),
        };
        match table {
            None if !self.size.is_empty() => return Err(("sizes_table", format!("paste your table of sizes: there is none to look up `{}` in", self.size))),
            None => {}
            Some(table) => {
                let names = table.sizes().map_err(|e| ("sizes_table", e))?;
                if self.size.is_empty() {
                    return Err(("size", format!("choose one of the table's sizes: {}{}", names[..names.len().min(12)].join(", "), if names.len() > 12 { ", ..." } else { "" })));
                }
                let row = table.size(&self.size).map_err(|e| ("size", e))?;
                if let Some(screws) = row.screws {
                    b.kind.screws = screws;
                }
                for (name, value) in row.sizes {
                    if b.kind.has(name) {
                        b.sizes.set(name, value);
                        b.from_row.push((name, value));
                    }
                }
                b.unused = row.unused;
            }
        }
        let stock = match tables.stock.as_str() {
            "" => None,
            _ if self.pasted.stock.is_empty() && self.picks.iter().all(String::is_empty) => None,
            text => Some(Table::read(text).and_then(|t| t.stock(&STOCK.map(|s| s.0)).map(|()| t)).map_err(|e| ("stock_table", e))?),
        };
        for ((column, field, size), pick) in STOCK.into_iter().zip(&self.picks) {
            if pick.is_empty() || !b.kind.has(size) {
                continue;
            }
            let value = pick.replace(',', ".").parse::<f64>().map_err(|_| (field, format!("`{pick}` is not a thickness in mm")))?;
            let list = stock.as_ref().map(|t| t.thicknesses(column)).transpose().map_err(|e| ("stock_table", e))?.unwrap_or_default();
            if !list.is_empty() && !list.contains(&value) {
                return Err((field, format!("{value} mm is not in the list under `{column}`: pick one of {}, or leave this empty and type the thickness", list.iter().map(f64::to_string).collect::<Vec<_>>().join(", "))));
            }
            b.sizes.set(size, value);
        }
        refuse(&b.kind, &b.sizes)?;
        Ok(b)
    }
}

/// The most choices SolidCraft takes for one list.
const MOST_CHOICES: usize = 256;
/// The most cells the dialog looks through: SolidCraft gives its hook 10 million fuel, whatever the
/// manifest asks for, and 120 rows of 28 columns fit in that. A bigger table still works, without
/// the lists: the run reads it.
const MOST_CELLS: usize = 3600;

/// What the dialog changes about its fields for these values: the lists filled from the tables, and
/// the fields that a row or a pick replaces hidden. Scripts go through this too, so a field with a
/// value that can't be used stays, and [`make`] says what is wrong with it.
pub fn update_fields(p: &Value, tables: &Tables) -> Value {
    let mut out = Map::new();
    let cells = |t: &str| t.bytes().filter(|b| b"\t;|,\n".contains(b)).count();
    if cells(&tables.sizes) + cells(&tables.stock) > MOST_CELLS {
        return Value::Object(out);
    }
    let text = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let hide = |out: &mut Map<String, Value>, field: &str| out.insert(field.to_string(), json!({"visible": false}));
    let hint = |what: String| json!({"hint": what.chars().filter(|c| !c.is_control()).take(300).collect::<String>()});
    let list = |first: &str, all: Vec<(String, String)>| -> Value {
        let first = [json!({"const": "", "title": first})];
        json!({"choices": first.into_iter().chain(all.into_iter().map(|(value, title)| json!({"const": value, "title": title}))).collect::<Vec<_>>()})
    };

    let size = text("size");
    if tables.sizes.is_empty() {
        if size.is_empty() {
            hide(&mut out, "size");
        }
    } else {
        let table = Table::read(&tables.sizes);
        match table.as_ref().map_err(String::clone).and_then(|t| Ok((t, t.sizes()?))) {
            Err(e) => {
                out.insert("sizes_table".into(), hint(e));
                if size.is_empty() {
                    hide(&mut out, "size");
                }
            }
            Ok((table, names)) => {
                let fits = names.len() < MOST_CHOICES && names.iter().all(|n| n.chars().count() <= 60 && !n.chars().any(char::is_control));
                let listed = size.is_empty() || names.contains(&size.as_str());
                // A name that is not in the table is refused by the run, which says what there is.
                let mut field = if fits && listed { list("None: the sizes below", names.iter().map(|n| (n.to_string(), n.to_string())).collect()) } else { json!({}) };
                if !size.is_empty() {
                    match table.row(&size, &names) {
                        Err(e) => field["hint"] = hint(e)["hint"].take(),
                        Ok(row) => {
                            let screws = row.screws.map(|s| format!(", {} clamping screws", s.count())).unwrap_or_default();
                            let of = |n: &str| row.sizes.iter().find(|s| s.0 == n).map(|s| s.1.to_string());
                            if let (Some(w), Some(l)) = (of("mold_width"), of("mold_length")) {
                                field["hint"] = json!(format!("{w} x {l} mm{screws}"));
                            }
                            for (name, _) in &row.sizes {
                                hide(&mut out, name);
                            }
                            if row.screws.is_some() {
                                for name in ["screws", "screw_x2", "screw_x3"] {
                                    hide(&mut out, name);
                                }
                            }
                        }
                    }
                }
                out.insert("size".into(), field);
            }
        }
    }

    let stock = Table::read(&tables.stock).and_then(|t| t.stock(&STOCK.map(|s| s.0)).map(|()| t));
    if let (Err(e), false) = (&stock, tables.stock.is_empty()) {
        out.insert("stock_table".into(), hint(e.clone()));
    }
    for (column, field, size) in STOCK {
        let pick = text(field);
        let thicknesses = stock.as_ref().ok().and_then(|t| t.thicknesses(column).ok()).unwrap_or_default();
        if !pick.is_empty() {
            hide(&mut out, size);
        }
        if thicknesses.is_empty() {
            if pick.is_empty() {
                hide(&mut out, field);
            }
        } else if thicknesses.len() < MOST_CHOICES && (pick.is_empty() || thicknesses.iter().any(|t| t.to_string() == pick)) {
            out.insert(field.to_string(), list("Type it", thicknesses.iter().map(|t| (t.to_string(), format!("{t} mm"))).collect()));
        }
    }
    Value::Object(out)
}

/// [`update_fields`] with the tables pasted, else those kept from an earlier run.
pub fn dialog(p: &Value) -> Result<Value, PluginError> {
    Ok(update_fields(p, &Tables::pasted(p).or_kept()?))
}

/// A sketch and an extrude that keep the expressions.
fn draw(s: &Step) -> Result<(), PluginError> {
    let sketch = format!("{} sketch", s.name);
    let mut plane = json!({"plane": "XY", "name": sketch});
    if !matches!(s.from, Mm(0.0)) {
        plane["offset"] = json!(s.from.text());
    }
    run("sketch.create", plane)?;
    let at = |p: &[E; 2]| [p[0].text(), p[1].text()];
    for shape in &s.shapes {
        match shape {
            Shape::Rect(a, b) => run("sketch.rectangle.two_point", json!({"p0": at(a), "p1": at(b)}))?,
            Shape::Circle(c, d) => run("sketch.circle.center", json!({"center": at(c), "diameter": d.text()}))?,
        };
    }
    run("sketch.finish", json!({}))?;
    let mut extrude = json!({"sketch": sketch, "distance": s.height.text(), "name": s.name});
    let (key, bodies, operation) = match &s.op {
        Op::New(bodies) => ("body_names", bodies, "new"),
        Op::Join(bodies) => ("targets", bodies, "join"),
        Op::Cut(bodies) => ("targets", bodies, "cut"),
    };
    extrude[key] = json!(bodies);
    extrude["operation"] = json!(operation);
    run("solid.extrude", extrude)?;
    Ok(())
}

const GROUP: &str = "Mold base";
const CHECK_GROUP: &str = "Mold base checks";

/// Refuses a design that already has something with one of the base's names: SolidCraft takes a
/// parameter, a group or a sketch only once, and the cuts find their plates by name.
fn refuse_taken_names(k: &Kind, s: &Sizes) -> Result<(), PluginError> {
    let taken = |what: &str, name: &str, or: &str| Err(PluginError::Unsupported(format!("the design already has a {what} `{name}`: {or}use a new design for this mold base")));
    let names = |list: &Value| -> Vec<String> { list.as_array().into_iter().flatten().filter_map(|x| x["name"].as_str().or(x.as_str()).map(str::to_string)).collect() };
    let design = run("document.inspect", json!({"bodies": "names", "timeline": "summary"}))?;
    let bodies = names(&design["bodies"]);
    if let Some((name, _)) = volumes(k, s).iter().find(|v| bodies.iter().any(|b| b == v.0)) {
        return taken("body", name, "");
    }
    let list = run("parameters.list", json!({"filter": "user", "include_user_groups": true}))?;
    let parameters = names(&list["parameters"]);
    if let Some((name, ..)) = k.sizes().find(|s| parameters.iter().any(|p| p == s.0)) {
        return taken("parameter", name, "change it in the parameter table, or ");
    }
    if let Some(c) = checks(k).iter().find(|c| parameters.iter().any(|p| p == c.parameter)) {
        return taken("parameter", c.parameter, "");
    }
    let groups = names(&list["user_groups"]);
    if let Some(name) = [GROUP, CHECK_GROUP].into_iter().find(|g| groups.iter().any(|x| x == g)) {
        return taken("parameter group", name, "delete it, or ");
    }
    let features = names(&design["timeline"]);
    let mine = steps(k).into_iter().flat_map(|s| [s.name.to_string(), format!("{} sketch", s.name)]).chain(checks(k).iter().map(|c| c.name.to_string())).collect::<Vec<_>>();
    if let Some(name) = mine.iter().find(|n| features.contains(n)) {
        return taken("step", name, "");
    }
    Ok(())
}

pub fn make(o: &Options) -> Result<Value, PluginError> {
    let base = o.base(&o.pasted.or_kept()?).map_err(|(field, why)| invalid(field, why))?;
    let (k, s) = (&base.kind, &base.sizes);
    step(0.0, "Looking at the design")?;
    refuse_taken_names(k, s)?;

    step(0.1, "Making the mold base")?;
    // `parameters.import` would add them all in one call, but it can also read a file, so it needs
    // the `file` permission, which every user of the plugin would have to approve.
    let group = run("parameters.group.create", json!({"name": GROUP}))?["group"]["id"].clone();
    for (name, _, note) in k.sizes() {
        run("parameters.add", json!({"name": name, "expression": format!("{} mm", s.get(name)), "comment": note}))?;
        run("parameters.group.assign", json!({"name": name, "group": group}))?;
    }
    for step in steps(k) {
        draw(&step)?;
    }
    step(0.8, "Adding the checks")?;
    let group = run("parameters.group.create", json!({"name": CHECK_GROUP}))?["group"]["id"].clone();
    for c in checks(k) {
        let room = format!("sqrt(({} - {ROOM} mm) / 1 mm)", c.room.text());
        let comment = format!("Do not change. An error here means that this no longer holds: {}", c.name.trim_start_matches("CHECK "));
        run("parameters.add", json!({"name": c.parameter, "expression": room, "unit": "", "comment": comment}))?;
        run("parameters.group.assign", json!({"name": c.parameter, "group": group}))?;
        run("sketch.create", json!({"plane": "XY", "name": c.name, "offset": format!("{} * 0 mm", c.parameter)}))?;
        run("sketch.finish", json!({}))?;
    }

    step(0.9, "Checking the volumes")?;
    let expected = volumes(k, s);
    let names: Vec<&str> = expected.iter().map(|v| v.0).collect();
    let measured = run("inspect.measure", json!({"bodies": names}))?;
    let mut bodies = Map::new();
    for (name, meant) in &expected {
        let body = measured["bodies"].as_array().into_iter().flatten().find(|b| b["name"] == *name);
        let made = body.and_then(|b| b["volume_mm3"].as_f64()).unwrap_or(0.0);
        if (made - meant).abs() > 1e-5 * meant {
            return Err(PluginError::Trap(format!("the mold base did not come out right: `{name}` is {made} mm³, not {meant}")));
        }
        bodies.insert(name.to_string(), json!(round(made)));
    }
    let steel: Vec<&str> = PINS.into_iter().chain(k.screw_names()).collect();
    run("appearance.assign", json!({"bodies": steel, "color": "#8e9faf"}))?;
    host::reveal(&names)?;
    o.pasted.keep(o.keep)?;
    step(1.0, "Done")?;

    let mut notes = vec![
        "change the sizes in the parameter table, group Mold base; this tool is not needed again".to_string(),
        "the guide pins and screws have their own places: they do not move when the plates get bigger".into(),
        "a size that can't work makes a sketch named CHECK fail in the timeline, and its name says what is wrong. Without that red mark SolidCraft may show a wrong body and say nothing, so look there after a change".into(),
        "not in the base yet: ejector plates, return pins, bushings, and the screws that hold the top clamp plate to the A plate".into(),
        "nothing is checked for strength or a press".into(),
    ];
    if base.from_row.is_empty() {
        notes.push("sizes that you did not type are made up, from no catalog".into());
    } else {
        notes.push(format!("from the table: {}", base.from_row.iter().map(|(n, x)| format!("{n} {x}")).collect::<Vec<_>>().join(", ")));
        notes.push("the other sizes come from the fields: compare them with your catalog".into());
    }
    if !base.unused.is_empty() {
        notes.push(format!("not used from the row: {}", base.unused.join("; ")));
    }
    if o.keep && o.pasted != Tables::default() {
        notes.push("your tables are kept in SolidCraft's settings on this computer: next time, only choose a size".into());
    }
    let of = if base.from_row.is_empty() { String::new() } else { format!(" {}", o.size) };
    Ok(json!({
        "summary": format!(
            "Made mold base{of}, {} x {} mm, {} mm high, {} clamping screws, with {} sizes to change in the parameter table.",
            round(s.get("mold_width")), round(s.get("mold_length")),
            round((k.stack(&TOP_OF_A) + P("clamp_top")).value(s)), k.screws.count(), k.sizes().count(),
        ),
        "screws": k.screws.count(),
        "sizes_mm": k.sizes().map(|x| (x.0.to_string(), json!(s.get(x.0)))).collect::<Map<_, _>>(),
        "volumes_mm3": bodies,
        "host_calls": host::spent(),
        "notes": notes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES_TABLE: &str = "Size,Width,Length,X GP,Y GP,Pin 25,UAS-X1,UAS-X2,UAS-X3,UAS-Y,Stripper Plate,End\n\
        Demo 4,210,250,103,83,17,63,,,87,21,1\nDemo 6,230,310,133,93,19,97,0,-97,97,,1\nDemo 8,250,370,163,103,21,127,43,-127,107,23,1";
    const STOCK_TABLE: &str = "A,X-1,B,Riser,End\n47,17,53,71,1\n39,23,41,83,1";

    fn kinds() -> Vec<Kind> {
        let on = [false, true];
        [Screws::Four, Screws::Six, Screws::Eight]
            .into_iter()
            .flat_map(|screws| on.into_iter().flat_map(move |stripper| on.into_iter().flat_map(move |support| on.map(|x1| Kind { screws, stripper, support, x1 }))))
            .collect()
    }

    fn sizes(k: &Kind, changes: &[(&str, f64)]) -> Sizes {
        let mut s = Options::read(&json!({"screws": k.screws.count().to_string()})).unwrap().sizes;
        for (name, x) in changes {
            s.set(name, *x);
        }
        s
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} is not {b}");
    }

    fn base(p: Value) -> Result<Base, (&'static str, String)> {
        let o = Options::read(&p).unwrap();
        o.base(&o.pasted)
    }

    #[test]
    fn the_volumes_are_those_worked_out_by_hand() {
        let all = Kind { screws: Screws::Eight, stripper: true, support: true, x1: true };
        let v: std::collections::HashMap<_, _> = volumes(&all, &sizes(&all, &[])).into_iter().collect();
        close(v["Top clamp plate"], 1_200_000.0);
        // 50 + 20 + 22 + 60 through the plates.
        close(v["Guide pin 1"], PI * 81.0 * 152.0);
        // Head 18 x 12, shank 12 from there to 24 mm into the B plate: 25 + 70 + 30 - 12 + 24.
        close(v["Clamping screw 8"], PI * 81.0 * 12.0 + PI * 36.0 * 137.0);
        close(v["B plate"], (48_000.0 - PI * 18.2 * 18.2) * 60.0 - 8.0 * PI * 36.0 * 24.0);
        close(v["Riser back"], (35.0 * 240.0 - 4.0 * PI * 6.1 * 6.1) * 70.0);
        let plain = Kind { screws: Screws::Four, stripper: false, support: false, x1: false };
        let v: std::collections::HashMap<_, _> = volumes(&plain, &sizes(&plain, &[])).into_iter().collect();
        assert_eq!(v.len(), 6 + 4 + 4);
        close(v["Guide pin 1"], PI * 81.0 * 110.0);
    }

    /// The steps, added up shape by shape, must give the volumes the run is checked against.
    #[test]
    fn the_steps_add_up_to_the_volumes() {
        for k in kinds() {
            for s in [sizes(&k, &[]), sizes(&k, &[("mold_width", 260.0), ("mold_length", 330.0), ("riser_width", 45.0), ("screw_y", 108.0), ("screw_x1", 71.0), ("guide_pin_x", 145.0)])] {
                refuse(&k, &s).unwrap();
                let total: f64 = steps(&k)
                    .iter()
                    .map(|step| {
                        let area: f64 = step
                            .shapes
                            .iter()
                            .map(|shape| match shape {
                                Shape::Rect(a, b) => (b[0].value(&s) - a[0].value(&s)) * (b[1].value(&s) - a[1].value(&s)),
                                Shape::Circle(_, d) => PI / 4.0 * d.value(&s).powi(2),
                            })
                            .sum();
                        area * step.height.value(&s) * if matches!(step.op, Op::Cut(_)) { -1.0 } else { 1.0 }
                    })
                    .sum();
                close(total, volumes(&k, &s).iter().map(|v| v.1).sum());
            }
        }
    }

    #[test]
    fn expressions_are_written_so_that_they_mean_what_they_are() {
        assert_eq!((P("a") - (P("b") - P("c"))).text(), "a - (b - c)");
        assert_eq!(neg(half(P("a") + Mm(2.0))).text(), "-(a + 2 mm)/2");
        assert_eq!(twice(neg(P("a"))).text(), "2*(-a)");
        assert_eq!(off(P("a") - P("b")).text(), "max(a - b, -(a - b))");
    }

    #[test]
    fn sizes_that_make_no_sense_are_refused_by_the_check_that_names_them() {
        for k in kinds() {
            refuse(&k, &sizes(&k, &[])).unwrap();
            let mut cases = vec![
                (vec![("plate_a", 0.0)], "every size is above 0"),
                (vec![("hole_clear", -0.1)], "every size is above 0"),
                (vec![("riser_width", 100.0)], "the risers leave room between them"),
                (vec![("guide_pin_x", 118.0)], "the guide pins stay inside the plates"),
                (vec![("screw_y", 40.0)], "the screws go through the risers"),
                (vec![("mold_width", 230.0)], "the screws go through the risers"),
                (vec![("screw_x1", 115.0)], "the screws go through the risers"),
                (vec![("screw_head_height", 25.0)], "the screw heads fit the bottom clamp plate"),
                (vec![("screw_head_dia", 12.0)], "the screw heads fit the bottom clamp plate"),
                (vec![("screw_x1", 5.0)], "the screws stay clear of each other"),
                (vec![("screw_x1", 95.0)], "the screws stay clear of the guide pins"),
                (vec![("screw_depth", 60.0)], "the screws end in the B plate"),
            ];
            match k.screws {
                Screws::Four => {}
                Screws::Six => cases.extend([
                    (vec![("screw_x3", 60.0)], "the screws stay clear of each other"),
                    (vec![("screw_x3", -119.0)], "the screws go through the risers"),
                    (vec![("screw_x3", -95.0)], "the screws stay clear of the guide pins"),
                    (vec![("screw_x2", 50.0)], "the screws stay clear of each other"),
                ]),
                Screws::Eight => cases.extend([
                    (vec![("screw_x2", 5.0)], "the screws stay clear of each other"),
                    (vec![("screw_x2", -60.0)], "the screws stay clear of each other"),
                    (vec![("screw_x2", 119.0)], "the screws go through the risers"),
                ]),
            }
            for (change, name) in cases {
                // Two may see the same mistake: the one named must be among those that do.
                let s = sizes(&k, &change);
                let failing: Vec<_> = checks(&k).into_iter().filter(|c| c.room.value(&s) <= ROOM).map(|c| c.name).collect();
                assert!(failing.iter().any(|n| n.contains(name)), "{k:?} {change:?}: {failing:?}");
                assert!(refuse(&k, &s).is_err());
            }
        }
    }

    #[test]
    fn a_row_gives_the_sizes_and_the_number_of_screws() {
        let b = base(json!({"sizes_table": SIZES_TABLE, "size": "Demo 6", "riser_width": 40, "screws": "8"})).unwrap();
        assert_eq!(b.kind.screws, Screws::Six);
        assert_eq!(["mold_width", "mold_length", "screw_x1", "screw_x2", "screw_x3", "plate_a"].map(|n| b.sizes.get(n)), [230.0, 310.0, 97.0, 0.0, -97.0, 50.0]);
        // The row's plate counts only with the switch on, and the row for Demo 6 has none.
        let plate = |size: &str, on: bool| base(json!({"sizes_table": SIZES_TABLE, "size": size, "riser_width": 40, "stripper": on, "stripper_plate": 31})).unwrap();
        assert_eq!(plate("Demo 4", true).sizes.get("stripper_plate"), 21.0);
        assert!(!plate("Demo 4", false).from_row.iter().any(|s| s.0 == "stripper_plate"));
        assert_eq!(plate("Demo 6", true).sizes.get("stripper_plate"), 31.0);
        assert_eq!(plate("Demo 8", true).kind.screws, Screws::Eight);
    }

    #[test]
    fn thicknesses_are_picked_from_the_list_or_typed() {
        let b = base(json!({"stock_table": STOCK_TABLE, "plate_a_pick": "39", "riser_pick": "83", "plate_b": 57, "plate_x1_pick": "17"})).unwrap();
        assert_eq!(["plate_a", "plate_b", "riser"].map(|n| b.sizes.get(n)), [39.0, 57.0, 83.0]);
        let (field, why) = base(json!({"stock_table": STOCK_TABLE, "plate_a_pick": "40"})).unwrap_err();
        assert!(field == "plate_a_pick" && why.contains("pick one of 39, 47"), "{why}");
        // Without a list a pick is a typed thickness.
        assert_eq!(base(json!({"plate_a_pick": "40"})).unwrap().sizes.get("plate_a"), 40.0);
    }

    #[test]
    fn a_table_that_is_not_used_right_is_refused() {
        assert_eq!(base(json!({"size": "Demo 4"})).unwrap_err().0, "sizes_table");
        assert!(base(json!({"sizes_table": SIZES_TABLE})).unwrap_err().1.contains("Demo 4, Demo 6, Demo 8"));
        assert_eq!(base(json!({"stock_table": "x,y\n1,2"})).unwrap_err().0, "stock_table");
        // A kept table is not in the way of typed sizes.
        let kept = Tables { sizes: SIZES_TABLE.into(), stock: STOCK_TABLE.into() };
        assert!(Options::read(&json!({})).unwrap().base(&kept).unwrap().from_row.is_empty());
        assert_eq!(Options::read(&json!({"size": "Demo 4", "riser_width": 40})).unwrap().base(&kept).unwrap().sizes.get("mold_width"), 210.0);
    }

    #[test]
    fn the_dialog_lists_what_the_tables_give() {
        let none = update_fields(&json!({}), &Tables::default());
        assert_eq!(none["size"], json!({"visible": false}));
        assert_eq!(none["plate_a_pick"], json!({"visible": false}));
        let kept = Tables { sizes: SIZES_TABLE.into(), stock: STOCK_TABLE.into() };
        let open = update_fields(&json!({}), &kept);
        assert_eq!(open["size"]["choices"].as_array().unwrap().len(), 4);
        assert_eq!(open["size"]["choices"][1], json!({"const": "Demo 4", "title": "Demo 4"}));
        assert_eq!(open["plate_a_pick"]["choices"][1], json!({"const": "39", "title": "39 mm"}));
        assert!(open.get("mold_width").is_none() && open.get("plate_a").is_none());
        let chosen = update_fields(&json!({"size": "Demo 6", "plate_a_pick": "47"}), &kept);
        assert_eq!(chosen["size"]["hint"], "230 x 310 mm, 6 clamping screws");
        for hidden in ["mold_width", "screw_x1", "screw_x3", "screws", "plate_a"] {
            assert_eq!(chosen[hidden], json!({"visible": false}), "{hidden}");
        }
        assert!(chosen.get("plate_b").is_none() && chosen.get("stripper_plate").is_none());
        // What can't be used stays in its field, for the run to refuse it.
        let wrong = update_fields(&json!({"size": "Demo 5", "plate_a_pick": "40"}), &kept);
        assert!(wrong["size"].get("choices").is_none() && wrong["size"]["hint"].as_str().unwrap().contains("no size `Demo 5`"));
        assert!(wrong.get("plate_a_pick").is_none());
        let bad = update_fields(&json!({}), &Tables { sizes: "a,b\n1,2".into(), stock: "C\n1\n2".into() });
        assert!(bad["sizes_table"]["hint"].is_string() && bad["stock_table"]["hint"].is_string());
        // Too big for the hook's fuel: no lists, and nothing hidden.
        let big = Tables { sizes: format!("{SIZES_TABLE}\n{}", "x,1\n".repeat(2000)), stock: String::new() };
        assert_eq!(update_fields(&json!({"size": "Demo 4"}), &big), json!({}));
    }

    /// Every field the dialog hook speaks about is one the entry has.
    #[test]
    fn the_dialog_names_only_its_own_fields() {
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let entry = manifest["runtime"]["entries"].as_array().unwrap().iter().find(|e| e["name"] == "mold-base").unwrap();
        let fields = entry["input_schema"]["properties"].as_object().unwrap();
        assert!(SIZES.iter().all(|s| fields.contains_key(s.0)) && STOCK.iter().all(|s| fields.contains_key(s.1)));
        for name in ["sizes_table", "size", "stock_table", "screws", "stripper", "support", "x1", "keep_tables"] {
            assert!(fields.contains_key(name), "{name}");
        }
    }

    /// The most a run can call the host, counted: SolidCraft allows 256.
    #[test]
    fn a_run_stays_under_the_host_call_limit() {
        let calls = |k: &Kind| {
            let drawn: usize = steps(k).iter().map(|s| s.shapes.len() + 3).sum();
            // For each size: add it and put it in the group. For each check: the same and its
            // sketch. Then the steps' messages (5), the kept tables (4), the names (2), the groups
            // (2), the volumes, the colour and the view (4).
            drawn + 2 * k.sizes().count() + 4 * checks(k).len() + 5 + 4 + 2 + 2 + 4
        };
        let most = kinds().iter().map(calls).max().unwrap();
        assert_eq!(most, 195);
    }
}
