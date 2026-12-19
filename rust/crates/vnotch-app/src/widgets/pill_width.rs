//! What the folded pill is showing and how wide it is for it. Island's pill is not a fixed width: it grows and
//! shrinks with its content, so each kind of content has its own resting width (measured from Island's pill at 175%
//! scale: body width without the flares, in DIPs).

/// The kinds of content the folded pill can hold, in the order of the reference sheet (`ref/live-pills.png`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillContent {
    /// Weather glyph, the clock and the temperature.
    Idle,
    /// The clock with the battery level beside it.
    Charging,
    /// Artwork, the clock with the weather, and the music bars.
    Music,
    /// Clock with the computer load readout and the headphones' charge.
    Sensors,
    /// A running timer with its label next to the clock.
    Timer,
    /// Idle content with the microphone and camera dots.
    Privacy,
    /// Voice to text recording.
    Voice,
    /// A download with its progress.
    Download,
    /// The count of files on the shelf, next to the clock.
    Shelf,
    /// A character living in the pill.
    Pet,
    /// Seasonal snow and the garland of lights.
    Garland,
    /// Clock with one usage ring per AI provider.
    Ai,
    /// A tray item going to a phone over LocalSend.
    Send,
    /// A call: elapsed time and a microphone mute button.
    Meeting,
}

impl PillContent {
    /// Every kind, in sheet order.
    pub const ALL: [Self; 14] = [
        Self::Idle,
        Self::Charging,
        Self::Music,
        Self::Sensors,
        Self::Timer,
        Self::Privacy,
        Self::Voice,
        Self::Download,
        Self::Shelf,
        Self::Pet,
        Self::Garland,
        Self::Ai,
        Self::Send,
        Self::Meeting,
    ];

    /// The key of the snapshot tool's `--pill` flag.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Charging => "charging",
            Self::Music => "music",
            Self::Sensors => "sensors",
            Self::Timer => "timer",
            Self::Privacy => "privacy",
            Self::Voice => "voice",
            Self::Download => "download",
            Self::Shelf => "shelf",
            Self::Pet => "pet",
            Self::Garland => "garland",
            Self::Ai => "ai",
            Self::Send => "send",
            Self::Meeting => "meeting",
        }
    }

    /// The kind named by a `--pill` flag.
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|c| c.key().eq_ignore_ascii_case(key))
    }

    /// The smallest fraction of [`Self::width_dip`] the Width setting may shrink this content to. The sensors row
    /// drops readouts to fit; every other layout places its parts at fixed offsets from the pill's ends and centre,
    /// so it only gives up the slack around them (the pet's temperature, for one, is clipped below ~90%).
    #[must_use]
    pub const fn shrink_floor(self) -> f64 {
        match self {
            Self::Sensors => 0.7,
            _ => 0.9,
        }
    }

    /// Width of the pill body for this content, in DIPs.
    #[must_use]
    pub const fn width_dip(self) -> f64 {
        match self {
            Self::Idle => 171.5,
            Self::Charging => 231.0,
            Self::Shelf => 230.0,
            Self::Music => 230.0,
            Self::Sensors => 413.0,
            Self::Timer => 282.0,
            Self::Privacy => 223.0,
            Self::Voice => 269.0,
            Self::Download | Self::Send => 364.0,
            Self::Pet => 217.0,
            Self::Garland => 171.4,
            Self::Ai => 340.0,
            Self::Meeting => 200.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_parses_from_its_own_key() {
        for c in PillContent::ALL {
            assert_eq!(PillContent::parse(c.key()), Some(c));
        }
    }
}
