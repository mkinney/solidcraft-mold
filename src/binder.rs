//! Amounts to weigh for a sodium silicate sand core: see `docs/sand-core-binder.md`, which gives
//! the sources and the safety lines. No host calls and no entry yet: it is here for the sand core
//! tool to use.
#![cfg_attr(not(test), allow(dead_code))]

/// Sand weighed beyond what fills the core box, for what stays in the mixing tub and is struck
/// off the box (our choice).
const SPARE_PERCENT: f64 = 10.0;

/// How far above a step an amount may be, in grams, and still not be rounded up to the next one:
/// takes up floating-point error.
const ROUND_TOL_G: f64 = 1e-6;

/// What is poured against the core: it sets the parts of silicate per 100 of sand.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Metal {
    Aluminum,
    BrassOrBronze,
}

impl Metal {
    /// Parts of sodium silicate to 100 parts of sand, by weight (US Navy Molder 3 & 2, as quoted
    /// in issue #10).
    fn silicate_per_100_sand(self) -> f64 {
        match self {
            Metal::Aluminum => 3.0,
            Metal::BrassOrBronze => 4.5,
        }
    }
}

/// What to put on the scale, the spare included.
#[derive(Debug, PartialEq)]
pub(crate) struct Amounts {
    /// Dry sand, in whole grams.
    pub sand_g: f64,
    /// Sodium silicate for that sand, in tenths of a gram.
    pub silicate_g: f64,
}

/// `value` rounded up to a whole number of `1 / per_gram` grams.
fn round_up(value: f64, per_gram: f64) -> f64 {
    ((value - ROUND_TOL_G) * per_gram).ceil() / per_gram
}

/// The sand and silicate for a core of `core_cm3`, with sand that weighs `sand_g_per_cm3` when
/// packed. Both amounts are rounded up, the silicate from the rounded sand.
pub(crate) fn amounts(core_cm3: f64, sand_g_per_cm3: f64, metal: Metal) -> Result<Amounts, String> {
    let positive = |v: f64| v.is_finite() && v > 0.0;
    if !positive(core_cm3) {
        return Err("The core's volume must be more than 0 cm³: check that the core is a solid body.".into());
    }
    if !positive(sand_g_per_cm3) {
        return Err("The sand's density must be more than 0 g/cm³: weigh a measured volume of your packed sand.".into());
    }
    let sand_g = round_up(core_cm3 * sand_g_per_cm3 * (100.0 + SPARE_PERCENT) / 100.0, 1.0);
    if !positive(sand_g) {
        return Err("The core is too small or too large to work out amounts for: check its volume and the sand's density.".into());
    }
    let silicate_g = round_up(sand_g * metal.silicate_per_100_sand() / 100.0, 10.0);
    Ok(Amounts { sand_g, silicate_g })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example on the docs page: a core 25 mm across and 100 mm long is pi x 1.25² x 10 =
    /// 49.09 cm³; x 1.6 g/cm³ = 78.54 g; with 10% spare 86.39 g, so 87 g of sand.
    #[test]
    fn a_round_core_by_hand() {
        let core_cm3 = std::f64::consts::PI * 1.25 * 1.25 * 10.0;
        // 87 x 3 / 100 = 2.61 g, up to 2.7.
        assert_eq!(amounts(core_cm3, 1.6, Metal::Aluminum), Ok(Amounts { sand_g: 87.0, silicate_g: 2.7 }));
        // 87 x 4.5 / 100 = 3.915 g, up to 4.0.
        assert_eq!(amounts(core_cm3, 1.6, Metal::BrassOrBronze), Ok(Amounts { sand_g: 87.0, silicate_g: 4.0 }));
    }

    #[test]
    fn an_exact_amount_is_not_rounded_up_by_float_error() {
        // 625 x 1.6 x 1.1 = 1100 g; 3 parts of it is 33 g, 4.5 parts 49.5 g.
        assert_eq!(amounts(625.0, 1.6, Metal::Aluminum), Ok(Amounts { sand_g: 1100.0, silicate_g: 33.0 }));
        assert_eq!(amounts(625.0, 1.6, Metal::BrassOrBronze), Ok(Amounts { sand_g: 1100.0, silicate_g: 49.5 }));
        // 100 x 1.6 x 1.1 comes out a hair above 176 in floating point.
        assert_eq!(amounts(100.0, 1.6, Metal::Aluminum).unwrap().sand_g, 176.0);
    }

    #[test]
    fn a_sand_density_of_your_own_changes_the_amounts() {
        // 200 x 1.5 x 1.1 = 330 g; 330 x 3 / 100 = 9.9 g.
        assert_eq!(amounts(200.0, 1.5, Metal::Aluminum), Ok(Amounts { sand_g: 330.0, silicate_g: 9.9 }));
    }

    #[test]
    fn nonsense_is_refused_with_the_fix() {
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(amounts(bad, 1.6, Metal::Aluminum).unwrap_err().contains("solid body"));
            assert!(amounts(50.0, bad, Metal::Aluminum).unwrap_err().contains("weigh"));
        }
        assert!(amounts(f64::MAX, f64::MAX, Metal::Aluminum).is_err());
        assert!(amounts(1e-9, 1e-9, Metal::Aluminum).is_err());
    }
}
