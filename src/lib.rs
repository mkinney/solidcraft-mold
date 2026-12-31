//! MoldCraft: makes molds around a part in the open design.
//!
//! A command plugin with nine entries: a two-part casting mold ([`casting::make`]), an
//! injection mold's core and cavity inserts ([`injection::make`]), a silicone pour box
//! ([`silicone::make`]), a mold box planned from a reusable snap-together kit
//! ([`modular::make`]), a rigid mother mold with a tight silicone layer
//! ([`silicone_mold::make`]), a stand-alone pour-hole and vent cutter
//! ([`ports::make_manual`]), the wooden frames for sand casting ([`flask::make`]), a sand core
//! with its core box ([`sandcore::make`]) and a rotocasting shell ([`shell::make`]). A button and the
//! main tools ask the Moldability plugin about the part first ([`check`]). Everything is
//! built with SolidCraft's own commands (box, combine, split, loft, cylinder, ...), so the mold is
//! ordinary bodies in the design, and one run is one undo step. The casting mold's steps:
//!
//! 1. copy the part (grown by the shrink allowance) as the cavity;
//! 2. find the parting plane by sampling the part's cross-section along the pull direction;
//! 3. box the cavity in with the wall all round;
//! 4. cut the pour spout (with a funnel) and air vents up from the part's high points, and the
//!    clamp bolt holes at the corners, then cut the cavity out;
//! 5. split the block on the parting plane into a top and a bottom half;
//! 6. add the registration keys: bumps on the bottom half, matching sockets in the top.
//!
//! The injection mold adds a parting surface that follows the part's outline, several cavities,
//! side actions, lifters, feed, ejectors, cooling and a mold base; each run ends by selecting
//! what it made and framing it ([`host::reveal`]).
//!
//! The layout (where things go) is worked out from numbers alone, in [`plan`] and the modules
//! under it, and unit tested natively.

wit_bindgen::generate!({ path: "wit", world: "command-dialog-plugin" });

mod base;
mod binder;
mod blow;
mod bolts_base;
mod casting;
mod check;
mod color;
mod conformal;
mod core_block;
mod features;
mod gates;
mod flask;
mod host;
mod holder;
mod injection;
mod insert;
mod keepout;
mod layout;
mod look;
mod mesh;
mod mesh_part;
mod modular;
mod mold_base;
mod mold_table;
mod offset_guard;
mod outline;
mod parting;
mod plan;
mod ports;
mod pourbox;
mod pouring;
mod press;
mod printbed;
mod ring;
mod round_mold;
mod sandcore;
mod sandpattern;
mod shell;
mod shell_charge;
mod silicone;
mod silicone_mold;
mod slides;
mod slots;
mod support_shell;
mod survey;
mod threads;
mod two_blocks;
mod vacuum;

use craft::plugin::types::{FieldFailure, PluginError};
use exports::craft::plugin::entry::Guest;
use serde_json::Value;

struct Plugin;

impl Guest for Plugin {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        host::start_run();
        check::start_run();
        mesh_part::start_run();
        let params: Value = serde_json::from_str(&params).map_err(|e| invalid("params", e))?;
        let reply = make(&entry, &params).map_err(mesh_part::with_doubt)?;
        check::after()?;
        Ok(reply.to_string())
    }
}

fn make(entry: &str, params: &Value) -> Result<Value, PluginError> {
    match entry {
        "check-part" => check::make(&check::Options::read(params)?),
        "casting-mold" => casting::make(&casting::Options::read(params)?),
        "injection-mold" => injection::make(&injection::Options::read(params)?),
        "silicone-box" => silicone::make(&silicone::Options::read(params)?),
        "modular-box" => modular::make(&modular::Options::read(params)?),
        "silicone-mold" => silicone_mold::make(&silicone_mold::Options::read(params)?),
        "mold-ports" => ports::make_manual(&ports::ManualOptions::read(params)?),
        "support-shell" => support_shell::make(&support_shell::Options::read(params)?),
        "blow-mold" => blow::make(&blow::Options::read(params)?),
        "vacuum-form" => vacuum::make(&vacuum::Options::read(params)?),
        "sand-frames" => flask::make(&flask::Options::read(params)?),
        "sand-core" => sandcore::make(&sandcore::Options::read(params)?),
        "sand-pattern" => sandpattern::make(&sandpattern::Options::read(params)?),
        "shell-mold" => shell::make(&shell::Options::read(params)?),
        "color-amounts" => color::make(&color::Options::read(params)?),
        "mold-base" => mold_base::make(&mold_base::Options::read(params)?),
        "round-mold" => round_mold::make(&round_mold::Options::read(params)?),
        "bolts-base" => bolts_base::make(&bolts_base::Options::read(params)?),
        _ => Err(invalid("entry", format!("no entry `{entry}`"))),
    }
}

/// The fields of a dialog that depend on what is in other fields, for the entries with a
/// `dialog_hook` in the manifest. SolidCraft calls it as the dialog changes, and once before a
/// script's run. It can't change the design or the settings.
impl exports::craft::plugin::dialog_provider::Guest for Plugin {
    fn update_fields(entry: String, values: String) -> Result<String, PluginError> {
        host::start_run();
        let values: Value = serde_json::from_str(&values).map_err(|e| invalid("values", e))?;
        match entry.as_str() {
            "mold-base" => Ok(mold_base::dialog(&values)?.to_string()),
            _ => Ok("{}".into()),
        }
    }
}

pub(crate) fn invalid(field: &str, reason: impl ToString) -> PluginError {
    PluginError::InvalidInput(FieldFailure { field: field.into(), reason: reason.to_string() })
}

export!(Plugin);

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// An entry read from no fields must come out the same as one read from the defaults its own
    /// schema (plugin.json) declares, or a caller that leaves a field out gets something else than
    /// the dialog shows.
    #[test]
    fn the_defaults_in_the_code_are_the_ones_in_the_schema() {
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let entries = manifest["runtime"]["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 18);
        for entry in entries {
            let name = entry["name"].as_str().unwrap();
            let defaults: serde_json::Map<String, Value> = entry["input_schema"]["properties"]
                .as_object()
                .unwrap()
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), v.get("default")?.clone())))
                .collect();
            let (bare, full) = (json!({}), Value::Object(defaults));
            let read = |p: &Value| match name {
                "check-part" => format!("{:?}", check::Options::read(p)),
                "casting-mold" => format!("{:?}", casting::Options::read(p)),
                "injection-mold" => format!("{:?}", injection::Options::read(p)),
                "silicone-box" => format!("{:?}", silicone::Options::read(p)),
                "modular-box" => format!("{:?}", modular::Options::read(p)),
                "silicone-mold" => format!("{:?}", silicone_mold::Options::read(p)),
                "mold-ports" => format!("{:?}", ports::ManualOptions::read(p)),
                "support-shell" => format!("{:?}", support_shell::Options::read(p)),
                "blow-mold" => format!("{:?}", blow::Options::read(p)),
                "vacuum-form" => format!("{:?}", vacuum::Options::read(p)),
                "sand-frames" => format!("{:?}", flask::Options::read(p)),
                "sand-core" => format!("{:?}", sandcore::Options::read(p)),
                "sand-pattern" => format!("{:?}", sandpattern::Options::read(p)),
                "shell-mold" => format!("{:?}", shell::Options::read(p)),
                "color-amounts" => format!("{:?}", color::Options::read(p)),
                "mold-base" => format!("{:?}", mold_base::Options::read(p)),
                "bolts-base" => format!("{:?}", bolts_base::Options::read(p)),
                "round-mold" => format!("{:?}", round_mold::Options::read(p)),
                other => panic!("no entry `{other}` in the test"),
            };
            assert_eq!(read(&bare), read(&full), "`{name}` reads different defaults than its schema declares");
        }
    }

    /// The Model tab's two buttons (`ribbon_groups`) hold every tool once, but for the check, which has
    /// its own button because it is for both. The sand tools stand in the order they are used in.
    #[test]
    fn every_tool_is_in_one_ribbon_group() {
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let runtime = &manifest["runtime"];
        let names = |list: &Value| -> Vec<String> { list.as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect() };
        let groups = runtime["ribbon_groups"].as_array().unwrap();
        let mut grouped: Vec<String> = groups.iter().flat_map(|g| names(&g["entries"])).filter(|n| n != "-").collect();
        let entries = runtime["entries"].as_array().unwrap();
        let mut tools: Vec<String> = entries.iter().map(|e| e["name"].as_str().unwrap().to_string()).filter(|n| n != "check-part").collect();
        grouped.sort();
        tools.sort();
        assert_eq!(grouped, tools);
        let metal = groups.iter().find(|g| g["label"] == "Metal casting").unwrap();
        assert_eq!(names(&metal["entries"]), ["sand-pattern", "sand-core", "sand-frames"]);
    }

    #[test]
    fn the_manifest_summary_and_entry_help_stay_in_their_places() {
        let manifest: Value = serde_json::from_str(include_str!("../plugin.json")).unwrap();
        let summary = manifest["description"].as_str().unwrap();
        assert!(summary.contains("support shell"), "the top-level description must mention the support shell: {summary}");
        assert!(summary.chars().count() <= 240, "the top-level description must stay within 240 characters");
        let casting = manifest["runtime"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "casting-mold")
            .unwrap();
        let body = casting["input_schema"]["properties"]["body"]["description"].as_str().unwrap();
        assert!(body.starts_with("The parts to cast"), "casting-mold's body help must not be replaced by the plugin summary: {body}");
    }
}
