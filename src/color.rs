//! How much colorant a casting takes: arithmetic only, no host calls. No entry uses it yet (the
//! job sheet's color choice comes later), so it is built and tested ahead of it.
//! `docs/color-and-release.md` gives the sources.

/// The volumes of mixed resin, cm³, that 1 g of mica colors "up to": 6 to 10 fl oz of epoxy,
/// rounded to 180 to 300 mL (TotalBoat, Mica Powder technical data sheet, p. 1).
pub const MICA_CM3_PER_G: (f64, f64) = (180.0, 300.0);

/// Grams of mica to start with for `volume` cm³ of mixed resin, as (least, most). Add what stays
/// in the cup to the volume first.
pub fn mica_grams(volume: f64) -> Result<(f64, f64), String> {
    let v = above_zero(volume, "the volume", "give the casting's volume in cm³")?;
    Ok((v / MICA_CM3_PER_G.1, v / MICA_CM3_PER_G.0))
}

/// A metal powder mix, by weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MetalMix {
    pub resin_g: f64,
    pub metal_g: f64,
}

/// What fills `volume` cm³ with `ratio` parts of metal powder to 1 of resin by weight, from the
/// two densities in g/cm³ (the metal's own, not the loose powder's). The powder takes up room, so
/// there is less resin than the volume alone would hold. Thickener and trapped air are left out.
pub fn metal_mix(volume: f64, ratio: f64, resin_density: f64, metal_density: f64) -> Result<MetalMix, String> {
    let v = above_zero(volume, "the volume", "give the casting's volume in cm³")?;
    let ratio = above_zero(ratio, "the metal to resin ratio", "give the parts of metal to 1 of resin by weight")?;
    let resin = above_zero(resin_density, "the resin's density", "take it from the resin's data sheet, in g/cm³")?;
    let metal = above_zero(metal_density, "the metal's density", "take it from the powder's data sheet, in g/cm³")?;
    // 1 g of resin and `ratio` g of metal take up this much.
    let resin_g = v / (1.0 / resin + ratio / metal);
    Ok(MetalMix { resin_g, metal_g: ratio * resin_g })
}

fn above_zero(x: f64, what: &str, fix: &str) -> Result<f64, String> {
    if x.is_finite() && x > 0.0 { Ok(x) } else { Err(format!("{what} must be more than 0: {fix}")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.001
    }

    #[test]
    fn a_gram_of_mica_colors_180_to_300_cm3() {
        assert_eq!(mica_grams(900.0).unwrap(), (3.0, 5.0));
        // Twelve checkers pieces, 56.4 cm³.
        let (least, most) = mica_grams(56.4).unwrap();
        assert!(near(least, 0.188) && near(most, 0.3133), "{least} {most}");
    }

    #[test]
    fn the_metal_powder_takes_the_place_of_some_resin() {
        // Round numbers: 10 g of resin take 10 cm³ and 20 g of metal take 2.5 cm³.
        let m = metal_mix(12.5, 2.0, 1.0, 8.0).unwrap();
        assert!(near(m.resin_g, 10.0) && near(m.metal_g, 20.0), "{m:?}");
        // Brass, 2 to 1: 4.7 / (1 / 1.1 + 2 / 8.5) = 4.7 / 1.14439 = 4.107.
        let m = metal_mix(4.7, 2.0, 1.1, 8.5).unwrap();
        assert!(near(m.resin_g, 4.107) && near(m.metal_g, 8.214), "{m:?}");
    }

    const HELP: &str = include_str!("../docs/color-and-release.md");

    /// The maker's UV resin chart does not recommend an acrylic sealer with Ease Release 200 for
    /// every silicone, so the help page offers only the sealer that is good for all it lists.
    #[test]
    fn the_uv_print_steps_name_no_sealer_with_exceptions() {
        assert!(!HELP.contains("Krylon"));
        assert!(HELP.contains("4. Seal it with XTC-3D. "));
    }

    /// Not every Body Double needs a cream (SILK releases itself), so the page makes no blanket
    /// claim.
    #[test]
    fn no_blanket_cream_release_advice() {
        assert!(!HELP.contains("cream"));
    }

    /// Curing resin makes heat, so the page never says to mix a whole set in one batch.
    #[test]
    fn batches_are_limited_for_heat() {
        assert!(!HELP.contains("whole set at once"));
        assert!(HELP.contains("Mix no more at once than the resin's maker allows"));
    }

    /// The maker's UV resin tips rule out opaque resin and want the sealer and the release dry.
    #[test]
    fn the_uv_print_steps_keep_the_makers_precautions() {
        assert!(HELP.contains("Do not use an opaque resin"));
        assert!(HELP.contains("Let the sealer dry fully"));
        assert!(HELP.contains("Let the release dry fully"));
    }

    #[test]
    fn what_cannot_work_is_refused_with_the_fix() {
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(mica_grams(bad).is_err());
            assert!(metal_mix(bad, 2.0, 1.1, 8.5).is_err());
            assert!(metal_mix(5.0, bad, 1.1, 8.5).is_err());
            assert!(metal_mix(5.0, 2.0, bad, 8.5).is_err());
            assert!(metal_mix(5.0, 2.0, 1.1, bad).is_err());
        }
        let why = metal_mix(5.0, 2.0, 1.1, 0.0).unwrap_err();
        assert!(why.contains("metal's density") && why.contains("data sheet"), "{why}");
    }
}
