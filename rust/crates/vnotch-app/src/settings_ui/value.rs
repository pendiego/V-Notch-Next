//! Pure value math for the settings controls: slider mapping, number text, CSV tokens and search.

/// Fraction `0..=1` of `value` within `min..=max`, clamped.
#[must_use]
pub fn fraction(value: f64, min: f64, max: f64) -> f64 {
    if max <= min {
        return 0.0;
    }
    ((value - min) / (max - min)).clamp(0.0, 1.0)
}

/// Value at fraction `t` of `min..=max`, snapped to multiples of `step` from `min` and clamped.
#[must_use]
pub fn snapped(t: f64, min: f64, max: f64, step: f64) -> f64 {
    let raw = min + t.clamp(0.0, 1.0) * (max - min);
    if step <= 0.0 {
        return raw.clamp(min, max);
    }
    ((raw - min) / step)
        .round()
        .mul_add(step, min)
        .clamp(min, max)
}

/// Number text for a slider value: whole numbers for steps of `1` or more, else one or two decimals.
#[must_use]
pub fn number_text(value: f64, step: f64) -> String {
    if step >= 1.0 {
        format!("{value:.0}")
    } else if step >= 0.1 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    }
}

/// Returns `csv` with `token` present (`on`) or absent (`!on`), keeping the order of the others.
///
/// Tokens are matched case-insensitively and compared after trimming.
#[must_use]
pub fn csv_with_token(csv: &str, token: &str, on: bool) -> String {
    let mut tokens: Vec<&str> = csv
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .collect();
    tokens.retain(|t| !t.eq_ignore_ascii_case(token));
    if on {
        tokens.push(token.trim());
    }
    tokens.join(",")
}

/// Whether `csv` lists `token` (case-insensitive, trimmed).
#[must_use]
pub fn csv_has_token(csv: &str, token: &str) -> bool {
    csv.split(',')
        .any(|t| t.trim().eq_ignore_ascii_case(token.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_rounds_to_step_and_clamps() {
        assert!((snapped(0.5, 0.0, 10.0, 1.0) - 5.0).abs() < 1e-9);
        assert!((snapped(0.26, 0.0, 1.0, 0.25) - 0.25).abs() < 1e-9);
        assert!((snapped(2.0, 0.0, 10.0, 1.0) - 10.0).abs() < 1e-9);
        assert!((snapped(-1.0, 1.0, 9.0, 2.0) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn fraction_inverts_snapping() {
        assert!((fraction(7.5, 5.0, 10.0) - 0.5).abs() < 1e-9);
        assert!(fraction(3.0, 5.0, 5.0).abs() < 1e-9);
    }

    #[test]
    fn number_text_follows_step_precision() {
        assert_eq!(number_text(120.4, 1.0), "120");
        assert_eq!(number_text(1.25, 0.1), "1.2");
        assert_eq!(number_text(0.05, 0.01), "0.05");
    }

    #[test]
    fn csv_toggle_keeps_order_and_is_case_insensitive() {
        let csv = "Media,Secondary,Timer";
        assert_eq!(csv_with_token(csv, "timer", false), "Media,Secondary");
        assert_eq!(
            csv_with_token(csv, "AudioMixer", true),
            "Media,Secondary,Timer,AudioMixer"
        );
        assert_eq!(csv_with_token(csv, "Media", true), "Secondary,Timer,Media");
        assert!(csv_has_token(csv, " secondary "));
        assert!(!csv_has_token(csv, "LocalSend"));
    }
}
