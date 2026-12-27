//! The Silicone Mold dialog's choices.

use serde_json::Value;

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
    pub(super) fn pitch(self) -> f64 {
        match self {
            PegDensity::Sparse => 4.5,
            PegDensity::Standard => 3.0,
            PegDensity::Dense => 2.5,
        }
    }

    /// The most pegs on one insert.
    pub(super) fn most(self) -> usize {
        match self {
            PegDensity::Sparse => 6,
            PegDensity::Standard => 12,
            PegDensity::Dense => 24,
        }
    }

    pub(super) fn label(self) -> &'static str {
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
pub(super) const SLABS: usize = 20;
