//! How the folded pill is drawn for its content: the notch's own outline, the pet's taller body, or the garland's
//! detached capsule. A look reshapes the window's scene, and the window region follows the scene.

use crate::gfx::Scene;

/// The folded pill's outline for its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillLook {
    /// The notch as usual: flares, flush with the screen edge.
    Notch,
    /// The pet's body: taller and rounder than the notch, with its flares.
    Pet,
    /// The garland's capsule: hung below the screen edge, with no flares.
    Garland,
}

impl PillLook {
    /// Reshapes the folded pill's `scene` to this look.
    pub fn apply(self, scene: &mut Scene) {
        match self {
            Self::Notch => {}
            Self::Pet => super::pill_pet::shape(scene),
            Self::Garland => super::pill_garland::shape(scene),
        }
    }
}
