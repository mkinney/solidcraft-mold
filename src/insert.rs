//! Insert molding (#24): plastic molded round a metal part laid in the mold by hand. Overmolding is
//! the same with a plastic part molded before (the first shot, the substrate) as the insert: a
//! second plastic molded onto it, a soft grip on a handle, say.
//!
//! The part and the insert are joined into one working body, and the mold is made round that, so
//! the parting, the undercuts and the side actions all see the insert. The mold then closes on the
//! insert's bare faces, and a hole through it (a nut's thread) is filled by the mold.
//!
//! No shrink allowance is applied: growing the cavity would grow the steel that fills the insert's
//! holes, and plastic molded onto metal cannot shrink freely there anyway (the reply says so).
//!
//! Checks, with their sources from the issue:
//! - an insert closed inside the plastic has nothing holding it, and can float in the mold and
//!   damage it (DuPont, General Design Principles, Module I, p. 17): refused;
//! - an insert that does not touch the part: refused;
//! - for a round insert only (no source gives limits for other shapes): a boss round it at least
//!   1.5 times its diameter, and plastic under it at least a sixth of its diameter (the same,
//!   p. 18).
//!
//! Overmolding keeps the geometry and the checks that hold for any insert (held by the mold, and
//! touching the part); the round insert's limits and the metal's notes are left out, and its notes
//! say what is the user's to settle: which plastics bond (no pairs are named, as with printing
//! materials, #43) and where the mold seals on the substrate.

use crate::casting::Prepared;
use crate::craft::plugin::types::PluginError;
use crate::host::{self, run};
use crate::invalid;
use crate::plan::{self, Bounds, Frame};
use crate::survey::Survey;
use serde_json::{Value, json};

/// The insert as the mold sees it, and what the reply says about it.
pub struct Insert {
    pub name: String,
    pub notes: Vec<String>,
    pub report: Value,
}

/// Host calls [`molded_with`] makes.
pub const CALLS: usize = 9;

/// A round insert's outline fills at least this share of its circle (a nut's hexagon fills 83 %)...
const ROUND: f64 = 0.86;
/// ...and at most this: a square as wide fills 127 % of it (#24), a circle drawn in facets about 100 %.
const ROUND_MOST: f64 = 1.06;

/// The part and the insert joined, ready to mold like a part: its cavity and mesh, with the
/// volume of the plastic alone.
pub fn molded_with(part: &str, insert: &str, f: Frame, shrink: f64, overmold: bool) -> Result<(Prepared, Insert), PluginError> {
    if part == insert {
        return Err(invalid(
            "insert",
            if overmold { "pick the first shot (the substrate) here, and the plastic molded over it as the part" } else { "pick the metal insert here, and the plastic part as the part" },
        ));
    }
    let mi = host::measured(insert).map_err(|_| invalid("insert", format!("there is no body `{insert}`")))?;
    host::refuse_mesh(insert, &mi)?;
    let (imin, imax, ivol) = host::solid_box_of(insert, &mi).map_err(|_| invalid("insert", format!("`{insert}` is not a closed solid: the insert must be one")))?;
    let mp = host::measured(part)?;
    host::refuse_mesh(part, &mp)?;
    host::solid_box_of(part, &mp)?;

    // The working body: the part and a copy of the insert, joined. It becomes the cavity.
    let joined = host::copy(part, "Mold cavity")?;
    let copy = host::copy(insert, "Insert copy")?;
    run("solid.combine", json!({"target": joined, "tools": [copy], "operation": "join"}))?;
    let mu = host::measured(&joined)?;
    let shells = mu["kernel"]["shells"].as_u64().unwrap_or(1);
    let area = |m: &Value| m["area_mm2"].as_f64().unwrap_or(0.0);
    if shells > 1 {
        // Apart, the two keep all their faces; touching, the faces they share are gone, and the
        // second shell is a space the two close in between them (#80).
        if area(&mu) < (area(&mp) + area(&mi)) * (1.0 - 1e-6) - 0.01 {
            return Err(invalid(
                "insert",
                format!(
                    "`{part}` and `{insert}` close in an empty space between them (a hole in one that the other covers, drawn empty), which the mold cannot reach to fill or hold: fill that hole in the drawing, or leave it open to the outside"
                ),
            ));
        }
        return Err(invalid("insert", format!("`{insert}` does not touch `{part}`: place the insert where the plastic goes round it")));
    }
    // Shared faces count in neither body's outside: what is left of the insert's own area there
    // is its bare metal, where the mold closes on it.
    let bare = ((area(&mu) - area(&mp) + area(&mi)) / 2.0).max(0.0);
    if bare < 0.01 * area(&mi) {
        return Err(invalid(
            "insert",
            format!("`{insert}` is closed inside the plastic, so nothing holds it in the mold, and it can float and damage it (DuPont, General Design Principles, p. 17): leave some of it bare where the mold can close on it"),
        ));
    }
    let (min, max, uvol) = host::solid_box_of(&joined, &mu)?;
    // The insert in the part's solid plastic, with no pocket drawn for it: the joined body is
    // smaller than the two apart. Drawn so, the plastic would have to be where the metal is (#24).
    let pvol = mp["volume_mm3"].as_f64().unwrap_or(0.0);
    let overlap = pvol + ivol - uvol;
    if overlap > 1e-3 * ivol + 0.01 {
        return Err(invalid(
            "insert",
            format!(
                "`{insert}` lies inside `{part}`'s solid plastic ({} mm³ of it): draw the part with a pocket where the insert goes, so the plastic stops at its faces",
                plan::round(overlap)
            ),
        ));
    }
    let mesh = host::part_mesh(&joined, min, max)?;

    // Round: an outline across the opening that fills its circle, as wide one way as the other.
    let li = [f.local(imin), f.local(imax)];
    let (du, dv) = (li[1][0] - li[0][0], li[1][1] - li[0][1]);
    let d = du.max(dv);
    let imesh = host::part_mesh(insert, imin, imax)?;
    let ib = Bounds { min: li[0], max: li[1] };
    let fine = 48;
    let isurvey = Survey::new(&imesh.local(f), ib, fine);
    // Each row of cells from its first to its last with metal: holes inside (a hex for a bit) are
    // part of the outline, notches round the edge are not.
    let cells: usize = (0..fine)
        .filter_map(|i| {
            let row: Vec<usize> = (0..fine).filter(|&j| !isurvey.runs[i * fine + j].is_empty()).collect();
            Some(row.last()? - row.first()? + 1)
        })
        .sum();
    let cells = cells as f64;
    let fill = cells * (du / fine as f64) * (dv / fine as f64) / (std::f64::consts::PI * d * d / 4.0);
    let round = !overmold && (du - dv).abs() <= 0.02 * d && (ROUND..=ROUND_MOST).contains(&fill);

    // The insert's middle, and the part beyond its two ends there: plastic under it, or bare.
    let mid = [0, 1, 2].map(|i| (imin[i] + imax[i]) / 2.0);
    let lm = f.local(mid);
    let lu = [f.local(min), f.local(max)];
    let ends = [li[0][2] - 0.05, li[1][2] + 0.05].map(|w| f.world(lm[0], lm[1], w));
    let r = run("inspect.classify_points", json!({"body": joined, "points": ends}))?;
    let covered: Vec<bool> = (0..2).map(|k| r["results"][k]["class"] == "inside").collect();

    let mut notes = Vec::new();
    let round_checks = if round {
        // The boss: the plastic's reach round the insert's middle, the narrowest way across.
        let boss = 2.0 * [lm[0] - lu[0][0], lu[1][0] - lm[0], lm[1] - lu[0][1], lu[1][1] - lm[1]].into_iter().fold(f64::INFINITY, f64::min);
        if boss < 1.5 * d * 0.99 {
            notes.push(format!(
                "the plastic round the round insert is {} mm across, less than 1.5 times its {} mm diameter ({} mm), so it may crack round it: make the boss bigger (DuPont, General Design Principles, p. 18)",
                plan::round(boss),
                plan::round(d),
                plan::round(1.5 * d)
            ));
        }
        let under: Vec<f64> = (0..2)
            .filter(|&k| covered[k])
            .map(|k| if k == 0 { li[0][2] - lu[0][2] } else { lu[1][2] - li[1][2] })
            .collect();
        for t in &under {
            if *t < d / 6.0 * 0.99 {
                notes.push(format!(
                    "the plastic under the round insert is {} mm thick, less than a sixth of its {} mm diameter ({} mm) (DuPont, General Design Principles, p. 18)",
                    plan::round(*t),
                    plan::round(d),
                    plan::round(d / 6.0)
                ));
            }
        }
        json!({"boss_mm": plan::round(boss), "boss_least_mm": plan::round(1.5 * d), "under_mm": under.iter().map(|t| plan::round(*t)).collect::<Vec<_>>(), "under_least_mm": plan::round(d / 6.0)})
    } else {
        Value::Null
    };

    // No shrink allowance with an insert: growing the cavity would grow the steel that fills the
    // insert's holes too, so the insert would no longer go on it, and the plastic cannot shrink
    // freely where it is molded onto the metal anyway. A substrate has shrunk already, as molded.
    let plastic = uvol - ivol;
    let free = (lu[1][0] - lu[0][0]).max(lu[1][1] - lu[0][1]);
    if overmold {
        if shrink > 0.0 {
            notes.push(format!(
                "overmolding: the {shrink}% shrink allowance is not applied, so the mold closes on `{insert}` as drawn; draw it to its size as molded, and where the second plastic is free to shrink, the part comes out up to {} mm smaller across",
                plan::round(free * shrink / 100.0)
            ));
        }
        notes.push(format!(
            "overmolding parts flat (at the widest section unless another flat parting is chosen); `{insert}` is the first shot, molded before: make its own mold with Injection Mold on it alone"
        ));
        notes.push(format!(
            "the mold seals on `{insert}`'s bare faces round the second plastic's edge: where that plastic must stop, give the substrate a clear edge to close on (a step or a groove), so it does not run on over a flat face"
        ));
        notes.push(
            "the two plastics must bond to each other, or the second must lock on through holes or round edges of the first: which plastics bond, and how hot the first may get, is for their makers' data sheets to say; lay the first shot in clean and dry, with the press open and its guard's rules followed".into(),
        );
    } else {
        if shrink > 0.0 {
            notes.push(format!(
                "insert molding: the {shrink}% shrink allowance is not applied, so the mold closes on `{insert}` and fills its holes exactly as drawn; where the plastic is free to shrink, the part comes out up to {} mm smaller across",
                plan::round(free * shrink / 100.0)
            ));
        }
        notes.push(format!(
            "insert molding parts flat (at the widest section unless another flat parting is chosen); draw `{insert}` to its measured size, and machine the pins that fill its holes to a sliding fit"
        ));
        notes.push(format!(
            "lay `{insert}` in only with the press open and its guard's rules followed; it must be clean and free of oil, of brass, stainless or plated steel (raw steel can rust) (DSM, Designing for Performance and Value, p. 25); the plastic shrinks round it and stays under stress, which can crack it later, acetal more than nylon (DuPont, p. 17)"
        ));
    }
    let report = json!({
        "body": insert,
        "material": if overmold { "plastic" } else { "metal" },
        "volume_cm3": plan::round(ivol / 1000.0),
        "bare_area_mm2": plan::round(bare),
        "round": round,
        "diameter_mm": if round { json!(plan::round(d)) } else { Value::Null },
        "round_checks": round_checks,
        "ends_bare": covered.iter().map(|c| !c).collect::<Vec<_>>(),
    });
    let prepared = Prepared { part: part.to_string(), cavity: joined, mesh, min, max, volume: plastic };
    Ok((prepared, Insert { name: insert.to_string(), notes, report }))
}
