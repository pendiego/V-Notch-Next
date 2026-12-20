//! Notch look settings: roundness, text size, and card style ids and scales.

/// Notch corner roundness choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Roundness {
    /// Tight corners.
    Square,
    /// Default corners.
    Default,
    /// Soft corners.
    Round,
}

/// Stored roundness ids in [`Roundness`] order.
pub const ROUNDNESS_IDS: [&str; 3] = ["square", "default", "round"];

impl Roundness {
    /// Parses a stored roundness id; unknown text is `Default`.
    #[must_use]
    pub fn parse(s: &str) -> Self {
        let s = s.trim();
        if s.eq_ignore_ascii_case("square") {
            Self::Square
        } else if s.eq_ignore_ascii_case("round") {
            Self::Round
        } else {
            Self::Default
        }
    }

    /// Stored id of this roundness.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Square => ROUNDNESS_IDS[0],
            Self::Default => ROUNDNESS_IDS[1],
            Self::Round => ROUNDNESS_IDS[2],
        }
    }

    /// Multiplier applied to every radius token except pills.
    #[must_use]
    pub const fn scale(self) -> f32 {
        match self {
            Self::Square => 0.4,
            Self::Default => 1.0,
            Self::Round => 1.5,
        }
    }
}

/// Notch text size choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextSize {
    /// Smaller text.
    Small,
    /// Default text.
    Default,
    /// Larger text.
    Large,
}

/// Stored text size ids in [`TextSize`] order.
pub const TEXT_SIZE_IDS: [&str; 3] = ["small", "default", "large"];

impl TextSize {
    /// Parses a stored text size id; unknown text is `Default`.
    #[must_use]
    pub fn parse(s: &str) -> Self {
        let s = s.trim();
        if s.eq_ignore_ascii_case("small") {
            Self::Small
        } else if s.eq_ignore_ascii_case("large") {
            Self::Large
        } else {
            Self::Default
        }
    }

    /// Stored id of this text size.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Small => TEXT_SIZE_IDS[0],
            Self::Default => TEXT_SIZE_IDS[1],
            Self::Large => TEXT_SIZE_IDS[2],
        }
    }

    /// Multiplier applied to every type size token.
    #[must_use]
    pub const fn scale(self) -> f32 {
        match self {
            Self::Small => 0.92,
            Self::Default => 1.0,
            Self::Large => 1.12,
        }
    }
}

/// Notch card style choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardStyle {
    /// Filled card surface.
    Filled,
    /// Outlined card surface with transparent fill.
    Outlined,
}

/// Stored card style ids in [`CardStyle`] order.
pub const CARD_STYLE_IDS: [&str; 2] = ["filled", "outlined"];

impl CardStyle {
    /// Parses a stored card style id; unknown text is `Filled`.
    #[must_use]
    pub fn parse(s: &str) -> Self {
        if s.trim().eq_ignore_ascii_case("outlined") {
            Self::Outlined
        } else {
            Self::Filled
        }
    }

    /// Stored id of this card style.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Filled => CARD_STYLE_IDS[0],
            Self::Outlined => CARD_STYLE_IDS[1],
        }
    }

    /// Whether cards draw an outline instead of a fill.
    #[must_use]
    pub const fn outlined(self) -> bool {
        matches!(self, Self::Outlined)
    }
}

#[cfg(test)]
mod tests {
    use super::{CARD_STYLE_IDS, CardStyle, ROUNDNESS_IDS, Roundness, TEXT_SIZE_IDS, TextSize};
    use crate::settings::model::NotchSettings;

    #[test]
    fn parse_maps_known_ids_case_insensitively() {
        for (text, expected) in [
            ("square", Roundness::Square),
            ("SQUARE", Roundness::Square),
            (" Round ", Roundness::Round),
            ("default", Roundness::Default),
            ("DEFAULT", Roundness::Default),
        ] {
            assert_eq!(Roundness::parse(text), expected, "{text:?}");
        }
        for (text, expected) in [
            ("small", TextSize::Small),
            ("SMALL", TextSize::Small),
            (" Large ", TextSize::Large),
            ("default", TextSize::Default),
            ("Default", TextSize::Default),
        ] {
            assert_eq!(TextSize::parse(text), expected, "{text:?}");
        }
        for (text, expected) in [
            ("filled", CardStyle::Filled),
            ("FILLED", CardStyle::Filled),
            (" Outlined ", CardStyle::Outlined),
            ("outlined", CardStyle::Outlined),
        ] {
            assert_eq!(CardStyle::parse(text), expected, "{text:?}");
        }
    }

    #[test]
    fn parse_unknown_ids_fall_back_to_defaults() {
        for text in ["", "sharp", "bogus"] {
            assert_eq!(Roundness::parse(text), Roundness::Default, "{text:?}");
            assert_eq!(TextSize::parse(text), TextSize::Default, "{text:?}");
        }
        for text in ["", "glass", "bogus"] {
            assert_eq!(CardStyle::parse(text), CardStyle::Filled, "{text:?}");
        }
    }

    #[test]
    fn ids_and_scales_match_contract() {
        assert_eq!(ROUNDNESS_IDS, ["square", "default", "round"]);
        assert_eq!(TEXT_SIZE_IDS, ["small", "default", "large"]);
        assert_eq!(CARD_STYLE_IDS, ["filled", "outlined"]);
        for (value, id, scale) in [
            (Roundness::Square, "square", 0.4_f32),
            (Roundness::Default, "default", 1.0_f32),
            (Roundness::Round, "round", 1.5_f32),
        ] {
            assert_eq!(value.id(), id);
            assert!((value.scale() - scale).abs() < f32::EPSILON);
        }
        for (value, id, scale) in [
            (TextSize::Small, "small", 0.92_f32),
            (TextSize::Default, "default", 1.0_f32),
            (TextSize::Large, "large", 1.12_f32),
        ] {
            assert_eq!(value.id(), id);
            assert!((value.scale() - scale).abs() < f32::EPSILON);
        }
        assert_eq!(CardStyle::Filled.id(), "filled");
        assert_eq!(CardStyle::Outlined.id(), "outlined");
        assert!(!CardStyle::Filled.outlined());
        assert!(CardStyle::Outlined.outlined());
    }

    #[test]
    fn settings_without_look_fields_default_and_round_trip() {
        let parsed = NotchSettings::from_plain_json_str(r#"{"SettingsVersion":16}"#)
            .expect("parse settings");
        assert_eq!(parsed.notch_roundness, "default");
        assert_eq!(parsed.notch_text_size, "default");
        assert_eq!(parsed.notch_card_style, "filled");

        let saved = serde_json::to_string(&parsed).expect("serialize settings");
        for key in [
            "\"NotchRoundness\":\"default\"",
            "\"NotchTextSize\":\"default\"",
            "\"NotchCardStyle\":\"filled\"",
        ] {
            assert!(saved.contains(key), "saved JSON missing {key}: {saved}");
        }
        let reloaded: NotchSettings = serde_json::from_str(&saved).expect("reload settings");
        assert_eq!(reloaded.notch_roundness, "default");
        assert_eq!(reloaded.notch_text_size, "default");
        assert_eq!(reloaded.notch_card_style, "filled");
        assert!(parsed.value_equals(&reloaded));
    }

    #[test]
    fn explicit_null_look_fields_use_defaults() {
        let parsed = NotchSettings::from_plain_json_str(
            r#"{"NotchRoundness":null,"NotchTextSize":null,"NotchCardStyle":null}"#,
        )
        .expect("parse settings");
        assert_eq!(parsed.notch_roundness, "default");
        assert_eq!(parsed.notch_text_size, "default");
        assert_eq!(parsed.notch_card_style, "filled");
    }

    #[test]
    fn normalization_canonicalizes_look_ids() {
        let mut s = NotchSettings {
            notch_roundness: " ROUND ".to_owned(),
            notch_text_size: "bogus".to_owned(),
            notch_card_style: "OUTLINED".to_owned(),
            ..NotchSettings::default()
        };
        assert!(crate::settings::normalize::normalize_settings(&mut s));
        assert_eq!(s.notch_roundness, "round");
        assert_eq!(s.notch_text_size, "default");
        assert_eq!(s.notch_card_style, "outlined");
        assert!(!crate::settings::normalize::normalize_settings(&mut s));
    }
}
