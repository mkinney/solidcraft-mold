//! MoldCraft: makes molds around a part in the open design.
//!
//! A command plugin with six entries: a two-part casting mold ([`casting::make`]), an
//! injection mold's core and cavity inserts ([`injection::make`]), a silicone pour box
//! ([`silicone::make`]), a rigid mother mold with a tight silicone layer
//! ([`silicone_mold::make`]), a stand-alone pour-hole and vent cutter
//! ([`ports::make_manual`]) and two plain blocks for a small press
//! ([`small_press::make`]). Everything is built with SolidCraft's own commands (box, combine,
//! split, loft, cylinder, ...), so the mold is ordinary bodies in the design, and one run is one
//! undo step. The casting mold's steps:
//!
//! 1. copy the part (grown by the shrink allowance) as the cavity;
//! 2. find the parting plane by sampling the part's cross-section along the pull direction;
//! 3. box the cavity in with the wall all round and cut the cavity out;
//! 4. cut the pour spout (with a funnel) and air vents up from the part's high points, and the
//!    clamp bolt holes at the corners;
//! 5. split the block on the parting plane into a top and a bottom half;
//! 6. add the registration keys: bumps on the bottom half, matching sockets in the top.
//!
//! The injection mold adds a parting surface that follows the part's outline, several cavities,
//! side actions, lifters, feed, ejectors, cooling and a mold base; each run ends by selecting
//! what it made and framing it ([`host::reveal`]).
//!
//! The layout (where things go) is worked out from numbers alone, in [`plan`] and the modules
//! under it, and unit tested natively.

wit_bindgen::generate!({ path: "wit", world: "command-plugin" });

mod base;
mod casting;
mod features;
mod host;
mod injection;
mod layout;
mod mesh;
mod outline;
mod parting;
mod plan;
mod ports;
mod silicone;
mod silicone_mold;
mod slots;
mod small_press;
mod survey;

use craft::plugin::types::{FieldFailure, PluginError};
use exports::craft::plugin::entry::Guest;
use serde_json::Value;

struct Plugin;

impl Guest for Plugin {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        host::start_run();
        let params: Value = serde_json::from_str(&params).map_err(|e| invalid("params", e))?;
        match entry.as_str() {
            "casting-mold" => Ok(casting::make(&casting::Options::read(&params)?)?.to_string()),
            "injection-mold" => Ok(injection::make(&injection::Options::read(&params)?)?.to_string()),
            "silicone-box" => Ok(silicone::make(&silicone::Options::read(&params)?)?.to_string()),
            "silicone-mold" => Ok(silicone_mold::make(&silicone_mold::Options::read(&params)?)?.to_string()),
            "mold-ports" => Ok(ports::make_manual(&ports::ManualOptions::read(&params)?)?.to_string()),
            "small-press-mold" => Ok(small_press::make(&small_press::Options::read(&params)?)?.to_string()),
            _ => Err(invalid("entry", format!("no entry `{entry}`"))),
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
        assert_eq!(entries.len(), 6);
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
                "casting-mold" => format!("{:?}", casting::Options::read(p)),
                "injection-mold" => format!("{:?}", injection::Options::read(p)),
                "silicone-box" => format!("{:?}", silicone::Options::read(p)),
                "silicone-mold" => format!("{:?}", silicone_mold::Options::read(p)),
                "mold-ports" => format!("{:?}", ports::ManualOptions::read(p)),
                "small-press-mold" => format!("{:?}", small_press::Options::read(p)),
                other => panic!("no entry `{other}` in the test"),
            };
            assert_eq!(read(&bare), read(&full), "`{name}` reads different defaults than its schema declares");
        }
    }
}
