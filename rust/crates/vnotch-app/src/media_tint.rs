//! Colour, brightness and layout math of the media backdrop: the C# `MainWindow.MediaBackground.cs`
//! colour rules, `DynamicIslandColorExtractor`'s palette fallback, and the backdrop footprint of
//! `UpdateMediaBackgroundFootprint` with the XAML margins.
//!
//! Dependency-free on purpose: nothing here names another crate module, so the tests run natively with
//! `rustc --edition 2024 --test`.

#![allow(
    dead_code,
    reason = "Used by widgets::media_background, which the notch shell wires in during integration"
)]

/// A colour with alpha, as the C# `Color` struct holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    /// Red channel.
    pub red: u8,
    /// Green channel.
    pub green: u8,
    /// Blue channel.
    pub blue: u8,
    /// Alpha channel.
    pub alpha: u8,
}

/// An opaque colour as `[red, green, blue]`.
pub type Rgb = [u8; 3];

impl Rgba {
    /// A colour from its four channels.
    #[must_use]
    pub const fn new(red: u8, green: u8, blue: u8, alpha: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha,
        }
    }

    /// `rgb` at full opacity.
    #[must_use]
    pub const fn opaque(rgb: Rgb) -> Self {
        Self::new(rgb[0], rgb[1], rgb[2], 255)
    }

    /// The red, green and blue channels.
    #[must_use]
    pub const fn rgb(self) -> Rgb {
        [self.red, self.green, self.blue]
    }
}

/// `UiPalette.PrimaryColor`: opaque white.
pub const PRIMARY: Rgba = Rgba::new(255, 255, 255, 255);
/// `UiPalette.SecondaryColor`: white at `0xB3` alpha.
pub const SECONDARY: Rgba = Rgba::new(255, 255, 255, 0xB3);
/// Main colour of `DynamicIslandColorExtractor.DefaultPalette`, used when the art has no dominant hue.
pub const DEFAULT_MAIN: Rgb = [34, 34, 34];
/// Sub colour of `DynamicIslandColorExtractor.DefaultPalette`.
pub const DEFAULT_SUB: Rgb = [180, 180, 180];
/// Strength of the title tint: white pulled this far toward the accent (`AnimateTitleGradient`).
pub const TITLE_TINT_STRENGTH: f64 = 0.15;
/// Alpha of the artist and lyric lines: the title colour at `191` alpha.
pub const ARTIST_ALPHA: u8 = 191;
/// Share of each accent channel the darker progress and volume bar end keeps.
pub const PROGRESS_DARK_SHARE: f64 = 0.65;
/// Darkening of the blurred art (`FastBlurService.DarkenFactor`).
pub const BLUR_DARKEN: f64 = 0.96;
/// Width in DIPs of the expanded media page the backdrop is sized from (`MainWindow` `_expandedWidth`).
pub const MEDIA_PAGE_LENGTH: f64 = 480.0;
/// Left edge in DIPs of the right column (`MediaRightColumn`), from the clock centred at 412 DIPs
/// (`412 - 151.85 / 2`).
pub const RIGHT_COLUMN_LEFT: f64 = 336.075;
/// Width in DIPs of the right column (`MediaRightColumn` `Width`).
pub const RIGHT_COLUMN_WIDTH: f64 = 151.85;

/// The main and sub colours of the art (C# `DynamicIslandColorExtractor.Palette`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Dominant colour; its luminance decides how much the backdrop shows.
    pub main: Rgb,
    /// Accent colour the media page tints with, before [`lift_dark`].
    pub sub: Rgb,
}

/// The palette the extractor found a dominant hue for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawPalette {
    /// Primary colour.
    pub primary: Rgb,
    /// Accent colour, or the secondary colour when the extractor has no accent; `None` when it has neither.
    pub accent: Option<Rgb>,
}

/// `DynamicIslandColorExtractor.GetDynamicIslandPalette`: a monotone image (`raw` is `None`) falls back to
/// the default palette; otherwise the sub colour is the accent, or `contrast(main)` when there is none.
#[must_use]
pub fn resolve_palette(raw: Option<RawPalette>, contrast: impl FnOnce(Rgb) -> Rgb) -> Palette {
    match raw {
        None => Palette {
            main: DEFAULT_MAIN,
            sub: DEFAULT_SUB,
        },
        Some(raw) => Palette {
            main: raw.primary,
            sub: raw.accent.unwrap_or_else(|| contrast(raw.primary)),
        },
    }
}

/// Relative luminance of `rgb` in `[0, 1]` with the weights the C# code uses (`dominantLuminance`).
#[must_use]
pub fn luminance(rgb: Rgb) -> f64 {
    (0.2126 * f64::from(rgb[0]) + 0.7152 * f64::from(rgb[1]) + 0.0722 * f64::from(rgb[2])) / 255.0
}

/// `MediaBackground.LiftDarkColor`: a colour whose brightest channel is under half brightness is scaled up
/// until that channel reaches `0.55`; brighter colours come back unchanged.
#[must_use]
pub fn lift_dark(rgb: Rgb) -> Rgb {
    let brightest = f64::from(rgb[0].max(rgb[1]).max(rgb[2])) / 255.0;
    if brightest >= 0.50 {
        return rgb;
    }
    let scale = 0.55 / brightest.max(0.01);
    rgb.map(|channel| truncate_byte(f64::from(channel) * scale))
}

/// The darker progress-bar and volume-bar end (`ProgressBarGradientEnd`): each channel times
/// [`PROGRESS_DARK_SHARE`].
#[must_use]
pub fn progress_dark(accent: Rgb) -> Rgb {
    accent.map(|channel| truncate_byte(f64::from(channel) * PROGRESS_DARK_SHARE))
}

/// The title colour: white pulled [`TITLE_TINT_STRENGTH`] of the way toward `accent` (`AnimateTitleGradient`).
#[must_use]
pub fn title_tint(accent: Rgb) -> Rgb {
    accent.map(|channel| truncate_byte(255.0 - (255.0 - f64::from(channel)) * TITLE_TINT_STRENGTH))
}

/// The artist and lyric colour: the title colour at [`ARTIST_ALPHA`].
#[must_use]
pub fn artist_tint(title: Rgb) -> Rgba {
    Rgba::new(title[0], title[1], title[2], ARTIST_ALPHA)
}

/// The backdrop opacity for a dark cover: below luminance `0.25` a positive target grows by
/// `1 + (0.25 - luminance) * 1.4` and is capped at `0.95`.
#[must_use]
pub fn darkness_boost(target: f64, luminance: f64) -> f64 {
    if target > 0.0 && luminance < 0.25 {
        (target * (1.0 + (0.25 - luminance) * 1.4)).min(0.95)
    } else {
        target
    }
}

/// The colour channel of a C# `(byte)` cast: clamped to `0..=255`, truncated toward zero.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The value is clamped to 0..=255 before the cast"
)]
fn truncate_byte(value: f64) -> u8 {
    value.clamp(0.0, 255.0) as u8
}

/// Box-filters premultiplied BGRA pixels (`width` by `height`, `width * 4` bytes per row) to
/// `out_width` by `out_height`, and returns straight-alpha BGRA, the layout of WPF's `Bgra32` samples.
#[must_use]
pub fn resample_bgra(
    src: &[u8],
    (width, height): (usize, usize),
    (out_width, out_height): (usize, usize),
) -> Vec<u8> {
    let mut out = vec![0_u8; out_width * out_height * 4];
    if width == 0
        || height == 0
        || out_width == 0
        || out_height == 0
        || src.len() < width * height * 4
    {
        return out;
    }
    for oy in 0..out_height {
        let rows = span(oy, out_height, height);
        for ox in 0..out_width {
            let columns = span(ox, out_width, width);
            let sums = box_sums(src, width, columns, rows);
            let at = (oy * out_width + ox) * 4;
            out[at..at + 4].copy_from_slice(&straight(sums));
        }
    }
    out
}

/// The source pixels `index` of `out_len` output pixels covers along an axis of `in_len`: at least one.
fn span(index: usize, out_len: usize, in_len: usize) -> (usize, usize) {
    let start = index * in_len / out_len;
    let end = ((index + 1) * in_len / out_len).max(start + 1);
    (start, end)
}

/// Sums of the premultiplied BGRA channels and the pixel count over a source box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct BoxSums {
    channels: [u64; 4],
    count: u64,
}

fn box_sums(src: &[u8], width: usize, columns: (usize, usize), rows: (usize, usize)) -> BoxSums {
    let mut sums = BoxSums::default();
    for y in rows.0..rows.1 {
        for x in columns.0..columns.1 {
            let at = (y * width + x) * 4;
            for (sum, channel) in sums.channels.iter_mut().zip(&src[at..at + 4]) {
                *sum += u64::from(*channel);
            }
            sums.count += 1;
        }
    }
    sums
}

/// Straight-alpha BGRA of a box: colour is the premultiplied sum over the alpha sum; alpha is the average.
fn straight(sums: BoxSums) -> [u8; 4] {
    let alpha_sum = sums.channels[3];
    if alpha_sum == 0 {
        return [0, 0, 0, 0];
    }
    let colour = |premultiplied: u64| {
        let value = (premultiplied * 255 + alpha_sum / 2) / alpha_sum;
        u8::try_from(value.min(255)).unwrap_or(u8::MAX)
    };
    let alpha = (alpha_sum + sums.count / 2) / sums.count;
    [
        colour(sums.channels[0]),
        colour(sums.channels[1]),
        colour(sums.channels[2]),
        u8::try_from(alpha.min(255)).unwrap_or(u8::MAX),
    ]
}

/// An axis-aligned rectangle in notch DIPs, origin at the notch's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

/// WPF `Stretch.Uniform`: the largest rectangle with the image's aspect ratio that fits `bounds`, centred.
#[must_use]
pub fn uniform_fit(bounds: Rect, image_width: f64, image_height: f64) -> Rect {
    if image_width <= 0.0 || image_height <= 0.0 {
        return bounds;
    }
    let scale = (bounds.width / image_width).min(bounds.height / image_height);
    let (width, height) = (image_width * scale, image_height * scale);
    Rect {
        x: bounds.x + (bounds.width - width) / 2.0,
        y: bounds.y + (bounds.height - height) / 2.0,
        width,
        height,
    }
}

/// The backdrop rectangles of one notch: `MediaBackground`, `MediaBackground2` and `LyricsBlurBackground`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Footprint {
    /// `MediaBackground`: two thirds of the notch length, `primary_breadth` tall, at margins `-40, -26`.
    pub primary: Rect,
    /// `MediaBackground2`: 84 % of the primary length and 82 % of its breadth, at margins `-16, -14`.
    pub secondary: Rect,
    /// `LyricsBlurBackground`: the right column with margins `-30, -20, -20, -30`.
    pub lyrics: Rect,
}

/// Places the backdrops of a notch `notch_length` by `notch_breadth` DIPs as `UpdateMediaBackgroundFootprint`
/// and the XAML margins do. The notch is at least [`MEDIA_PAGE_LENGTH`] long for sizing.
#[must_use]
pub fn footprint(notch_length: f64, notch_breadth: f64) -> Footprint {
    let length = notch_length.max(MEDIA_PAGE_LENGTH) * 2.0 / 3.0;
    let breadth = (notch_breadth * 1.24).clamp(140.0, 220.0);
    let primary = Rect {
        x: -40.0,
        y: -26.0,
        width: length,
        height: breadth,
    };
    let secondary = Rect {
        x: -16.0,
        y: -14.0,
        width: length * 0.84,
        height: breadth * 0.82,
    };
    // The grid cell of the right column: 2 DIPs below the notch top (the expanded content's top margin),
    // ending 8 DIPs above the notch bottom (its bottom margin).
    let cell = Rect {
        x: RIGHT_COLUMN_LEFT,
        y: 2.0,
        width: RIGHT_COLUMN_WIDTH,
        height: notch_breadth - 10.0,
    };
    let lyrics = Rect {
        x: cell.x - 30.0,
        y: cell.y - 20.0,
        width: cell.width + 50.0,
        height: cell.height + 50.0,
    };
    Footprint {
        primary,
        secondary,
        lyrics,
    }
}

/// A WPF `RadialGradientBrush` used as an `OpacityMask`: centre and radii are fractions of the element's
/// bounds, and the stops set the alpha of the element at each radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadialMask {
    /// Gradient centre as fractions of the bounds width and height (`Center`; `GradientOrigin` is the same).
    pub center: (f64, f64),
    /// Radii as fractions of the bounds width and height.
    pub radius: (f64, f64),
    /// Stops as `(offset, alpha)`: the offset is a fraction of the radius, the alpha a byte.
    pub stops: [(f64, u8); 4],
}

/// The ellipse a [`RadialMask`] covers, in the same units as the bounds it was resolved against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ellipse {
    /// Centre.
    pub center: (f64, f64),
    /// Radii along x and y.
    pub radius: (f64, f64),
}

impl RadialMask {
    /// The gradient ellipse of this mask over `bounds`.
    #[must_use]
    pub fn over(self, bounds: Rect) -> Ellipse {
        Ellipse {
            center: (
                bounds.x + self.center.0 * bounds.width,
                bounds.y + self.center.1 * bounds.height,
            ),
            radius: (self.radius.0 * bounds.width, self.radius.1 * bounds.height),
        }
    }
}

/// `MediaBackground.OpacityMask`: origin `0.30, 0.56`, radius `0.52`.
pub const PRIMARY_MASK: RadialMask = RadialMask {
    center: (0.30, 0.56),
    radius: (0.52, 0.52),
    stops: [(0.0, 0xFF), (0.35, 0x99), (0.65, 0x44), (0.95, 0x00)],
};

/// `MediaBackground2.OpacityMask`: origin `0.22, 0.36`, radius `0.46`.
pub const SECONDARY_MASK: RadialMask = RadialMask {
    center: (0.22, 0.36),
    radius: (0.46, 0.46),
    stops: [(0.0, 0xDD), (0.35, 0x77), (0.65, 0x33), (0.95, 0x00)],
};

/// `LyricsBlurBackground.OpacityMask`: origin `0.75, 0.6`, radii `0.55` and `0.6`.
pub const LYRICS_MASK: RadialMask = RadialMask {
    center: (0.75, 0.6),
    radius: (0.55, 0.6),
    stops: [(0.0, 0xBB), (0.35, 0x66), (0.65, 0x22), (0.95, 0x00)],
};

/// Gaussian standard deviation for blurring art `width` pixels wide.
///
/// The C# blur downscales to 128 pixels and runs two passes of a horizontal and a vertical box filter of radius
/// 8. Each box has variance `((2 * 8 + 1)^2 - 1) / 12 = 24`, and four of them add to `96`, so the blur is
/// `sqrt(96) / 128` of the width.
#[must_use]
pub fn blur_sigma(width: f64) -> f64 {
    width * 96.0_f64.sqrt() / 128.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn lift_dark_leaves_bright_colours_and_scales_dark_ones_to_half_value() {
        assert_eq!(lift_dark([200, 40, 10]), [200, 40, 10]);
        // brightest channel 40/255 is lifted by 0.55 / (40/255) = 3.50625
        assert_eq!(lift_dark([40, 20, 10]), [140, 70, 35]);
        // black stays black: the floor of 0.01 on the brightest channel keeps the scale finite
        assert_eq!(lift_dark([0, 0, 0]), [0, 0, 0]);
    }

    #[test]
    fn lift_dark_reaches_the_target_on_the_brightest_channel() {
        let lifted = lift_dark([90, 30, 60]);
        let brightest = f64::from(lifted.iter().copied().max().unwrap_or(0)) / 255.0;
        assert!((brightest - 0.55).abs() < 0.01);
    }

    #[test]
    fn lift_dark_threshold_is_half_brightness() {
        // 127 / 255 < 0.5 is lifted; 128 / 255 >= 0.5 is returned unchanged
        assert_ne!(lift_dark([127, 0, 0]), [127, 0, 0]);
        assert_eq!(lift_dark([128, 0, 0]), [128, 0, 0]);
    }

    #[test]
    fn luminance_weights_sum_to_one_for_white_and_zero_for_black() {
        assert!(close(luminance([255, 255, 255]), 1.0));
        assert!(close(luminance([0, 0, 0]), 0.0));
        // pure green carries most of the luminance
        assert!(close(luminance([0, 255, 0]), 0.7152));
    }

    #[test]
    fn progress_dark_truncates_each_channel_to_65_percent() {
        assert_eq!(progress_dark([255, 255, 255]), [165, 165, 165]);
        assert_eq!(progress_dark([100, 0, 200]), [65, 0, 130]);
        assert_eq!(progress_dark([0, 0, 0]), [0, 0, 0]);
    }

    #[test]
    fn title_tint_pulls_white_fifteen_percent_toward_the_accent() {
        assert_eq!(title_tint([255, 255, 255]), [255, 255, 255]);
        // 255 - 255 * 0.15 = 216.25, truncated
        assert_eq!(title_tint([0, 0, 0]), [216, 216, 216]);
        // 255 - (255 - 51) * 0.15 = 224.4 and 255 - (255 - 153) * 0.15 = 239.7
        assert_eq!(title_tint([51, 255, 153]), [224, 255, 239]);
    }

    #[test]
    fn artist_tint_uses_the_title_colour_at_191_alpha() {
        let artist = artist_tint([10, 20, 30]);
        assert_eq!(artist, Rgba::new(10, 20, 30, 191));
    }

    #[test]
    fn darkness_boost_only_applies_to_a_positive_target_on_a_dark_cover() {
        assert!(close(darkness_boost(0.0, 0.0), 0.0));
        assert!(close(darkness_boost(0.5, 0.25), 0.5));
        assert!(close(darkness_boost(0.5, 0.9), 0.5));
        // 0.5 * (1 + 0.25 * 1.4) = 0.675
        assert!(close(darkness_boost(0.5, 0.0), 0.675));
        // capped at 0.95
        assert!(close(darkness_boost(0.9, 0.0), 0.95));
    }

    #[test]
    fn resolve_palette_uses_the_accent_or_the_contrast_fallback() {
        let with_accent = RawPalette {
            primary: [30, 60, 90],
            accent: Some([200, 100, 50]),
        };
        let palette = resolve_palette(Some(with_accent), |_| [1, 2, 3]);
        assert_eq!(palette.main, [30, 60, 90]);
        assert_eq!(palette.sub, [200, 100, 50]);

        let without_accent = RawPalette {
            primary: [30, 60, 90],
            accent: None,
        };
        let palette = resolve_palette(Some(without_accent), |main| [main[0] + 1, main[1], main[2]]);
        assert_eq!(palette.sub, [31, 60, 90]);
    }

    #[test]
    fn resolve_palette_falls_back_to_the_defaults_for_a_monotone_image() {
        let palette = resolve_palette(None, |_| [9, 9, 9]);
        assert_eq!(palette.main, DEFAULT_MAIN);
        assert_eq!(palette.sub, DEFAULT_SUB);
    }

    #[test]
    fn resample_keeps_a_uniform_opaque_image_and_averages_a_two_by_two_box() {
        let uniform: Vec<u8> = [10, 20, 30, 255].repeat(4);
        assert_eq!(
            resample_bgra(&uniform, (2, 2), (1, 1)),
            vec![10, 20, 30, 255]
        );

        // four pixels, premultiplied: blue 0, 100, 200, 0 with alpha 255, 255, 255, 255
        let mut mixed = Vec::new();
        for blue in [0_u8, 100, 200, 60] {
            mixed.extend_from_slice(&[blue, 0, 0, 255]);
        }
        let averaged = resample_bgra(&mixed, (2, 2), (1, 1));
        assert_eq!(averaged[0], 90);
        assert_eq!(averaged[3], 255);
    }

    #[test]
    fn resample_un_premultiplies_and_leaves_fully_transparent_boxes_black() {
        // one half-transparent pixel: premultiplied red 64 at alpha 128 is straight red 128
        let half = [0_u8, 0, 64, 128];
        assert_eq!(resample_bgra(&half, (1, 1), (1, 1)), vec![0, 0, 128, 128]);

        let clear = [0_u8; 8];
        assert_eq!(resample_bgra(&clear, (2, 1), (1, 1)), vec![0, 0, 0, 0]);
    }

    #[test]
    fn resample_upscales_by_repeating_source_pixels() {
        let row = [1_u8, 2, 3, 255, 4, 5, 6, 255];
        let wide = resample_bgra(&row, (2, 1), (4, 1));
        assert_eq!(&wide[0..4], &[1, 2, 3, 255]);
        assert_eq!(&wide[4..8], &[1, 2, 3, 255]);
        assert_eq!(&wide[8..12], &[4, 5, 6, 255]);
        assert_eq!(&wide[12..16], &[4, 5, 6, 255]);
    }

    #[test]
    fn resample_rejects_short_buffers_with_a_zero_image() {
        assert_eq!(resample_bgra(&[1, 2, 3], (1, 1), (1, 1)), vec![0, 0, 0, 0]);
    }

    #[test]
    fn uniform_fit_centres_the_image_at_its_aspect_ratio() {
        let bounds = Rect {
            x: 10.0,
            y: 20.0,
            width: 200.0,
            height: 100.0,
        };
        let fitted = uniform_fit(bounds, 100.0, 100.0);
        assert!(close(fitted.width, 100.0) && close(fitted.height, 100.0));
        assert!(close(fitted.x, 60.0) && close(fitted.y, 20.0));

        let tall = uniform_fit(bounds, 50.0, 100.0);
        assert!(close(tall.height, 100.0) && close(tall.width, 50.0));
        assert!(close(tall.x, 85.0));
    }

    #[test]
    fn footprint_sizes_the_backdrops_from_the_media_page() {
        let fp = footprint(480.0, 147.0);
        assert!(close(fp.primary.x, -40.0) && close(fp.primary.y, -26.0));
        assert!(close(fp.primary.width, 320.0));
        assert!(close(fp.primary.height, 147.0 * 1.24));
        assert!(close(fp.secondary.width, 320.0 * 0.84));
        assert!(close(fp.secondary.height, 147.0 * 1.24 * 0.82));
        assert!(close(fp.secondary.x, -16.0) && close(fp.secondary.y, -14.0));
    }

    #[test]
    fn footprint_clamps_the_breadth_and_widens_only_from_the_minimum_length() {
        assert!(close(footprint(480.0, 100.0).primary.height, 140.0));
        assert!(close(footprint(480.0, 300.0).primary.height, 220.0));
        // a notch narrower than the media page still sizes from 480 DIPs
        assert!(close(footprint(300.0, 147.0).primary.width, 320.0));
        assert!(close(footprint(600.0, 147.0).primary.width, 400.0));
    }

    #[test]
    fn footprint_places_the_lyrics_backdrop_on_the_right_column_with_its_margins() {
        let fp = footprint(480.0, 147.0);
        assert!(close(fp.lyrics.x, RIGHT_COLUMN_LEFT - 30.0));
        assert!(close(fp.lyrics.width, RIGHT_COLUMN_WIDTH + 50.0));
        assert!(close(fp.lyrics.y, -18.0));
        assert!(close(fp.lyrics.height, 137.0 + 50.0));
        // the clock centre of the page (412) is the middle of the right column
        assert!(close(RIGHT_COLUMN_LEFT + RIGHT_COLUMN_WIDTH / 2.0, 412.0));
    }

    #[test]
    fn masks_carry_the_xaml_stop_alphas_and_origins() {
        assert_eq!(
            PRIMARY_MASK.stops.map(|stop| stop.1),
            [0xFF, 0x99, 0x44, 0x00]
        );
        assert_eq!(
            SECONDARY_MASK.stops.map(|stop| stop.1),
            [0xDD, 0x77, 0x33, 0x00]
        );
        assert_eq!(
            LYRICS_MASK.stops.map(|stop| stop.1),
            [0xBB, 0x66, 0x22, 0x00]
        );
        assert!(close(PRIMARY_MASK.center.0, 0.30) && close(PRIMARY_MASK.center.1, 0.56));
        assert!(close(LYRICS_MASK.radius.1, 0.6));
    }

    #[test]
    fn mask_ellipse_scales_with_the_bounds() {
        let bounds = Rect {
            x: -40.0,
            y: -26.0,
            width: 320.0,
            height: 200.0,
        };
        let ellipse = PRIMARY_MASK.over(bounds);
        assert!(close(ellipse.center.0, -40.0 + 0.30 * 320.0));
        assert!(close(ellipse.center.1, -26.0 + 0.56 * 200.0));
        assert!(close(ellipse.radius.0, 0.52 * 320.0));
        assert!(close(ellipse.radius.1, 0.52 * 200.0));
    }

    #[test]
    fn blur_sigma_is_the_fraction_the_box_filters_add_up_to() {
        // 96 = four boxes of variance 24; sqrt(96) / 128 of the width
        assert!(close(blur_sigma(128.0), 96.0_f64.sqrt()));
        assert!(close(blur_sigma(256.0), 2.0 * 96.0_f64.sqrt()));
        const { assert!(BLUR_DARKEN > 0.95 && BLUR_DARKEN < 0.97) };
    }

    #[test]
    fn shared_colours_match_the_ui_palette() {
        assert_eq!(PRIMARY, Rgba::opaque([255, 255, 255]));
        assert_eq!(SECONDARY.alpha, 0xB3);
        assert_eq!(SECONDARY.rgb(), [255, 255, 255]);
    }
}
