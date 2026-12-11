//! Startup "Hello" greeting: the notch opens, the word is written on with a stroke reveal, then the
//! notch closes again. Ports `MainWindow.Greeting.cs`: the same timeline, easings and the handwriting
//! geometry of `MainWindow.xaml`, with the Vietnamese variant for the `vi` language.

#![allow(
    clippy::module_name_repetitions,
    reason = "the public names `Greeting` and `GreetingShape` are fixed by the port contract"
)]

use std::cell::OnceCell;

use vnotch_core::platform::greeting_uses_vietnamese;
#[cfg(not(windows))]
use crate::widgets::canvas::shim::D2D_RECT_F;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN,
};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_FLAT,
    D2D1_DASH_STYLE_CUSTOM, D2D1_LINE_JOIN_MITER, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, ID2D1Factory,
    ID2D1GeometrySink, ID2D1PathGeometry, ID2D1StrokeStyle,
};
#[cfg(windows)]
use windows::core::Result;
#[cfg(windows)]
use windows_numerics::{Matrix3x2, Vector2};

#[cfg(windows)]
use crate::draw::{Color, DrawCx};
use crate::pathdata;
#[cfg(windows)]
use crate::pathdata::Seg;

mod timeline;
mod trace;

use timeline::{Outline, Timeline};

/// Stroke width of the handwriting (`StrokeThickness="14.89"`), in canvas units.
const STROKE_WIDTH: f32 = 14.89;
/// Height of both handwriting canvases, in canvas units.
const CANVAS_HEIGHT: f32 = 200.0;
/// Side margin of the handwriting viewbox (`Margin="40,0,40,0"`), in DIPs.
const SIDE_MARGIN_DIP: f32 = 40.0;
/// Largest handwriting height (`MaxHeight="60"`), in DIPs.
const MAX_HEIGHT_DIP: f32 = 60.0;
/// Center and radius of the Vietnamese dot in canvas units (`ViDotI`: 16x16 at 162,68).
const DOT_CENTER: (f32, f32) = (170.0, 76.0);
const DOT_RADIUS: f32 = 8.0;
/// Flattening tolerance of the stroke length, the default of `GetFlattenedPathGeometry`.
const LENGTH_TOLERANCE: f32 = 0.25;

/// One handwriting stroke: a XAML path written on from its start.
struct StrokeSpec {
    /// Path data exactly as in `MainWindow.xaml`.
    data: &'static str,
    /// Delay after the strokes start, in ms.
    begin_ms: f64,
    /// Time to write the stroke, in ms.
    duration_ms: f64,
}

/// The handwriting shown: `Hello` for English, `Vietnamese` for `vi`.
#[derive(Debug, Clone, Copy)]
enum Script {
    Hello,
    Vietnamese,
}

impl Script {
    const fn strokes(self) -> &'static [StrokeSpec] {
        match self {
            Self::Hello => &HELLO_STROKES,
            Self::Vietnamese => &VIETNAMESE_STROKES,
        }
    }

    /// Canvas width in XAML units (`HelloPathContainer` 638, `XinChaoPathContainer` 1009).
    const fn canvas_width(self) -> f32 {
        match self {
            Self::Hello => 638.0,
            Self::Vietnamese => 1009.0,
        }
    }

    /// Time from the strokes' start to the end of the last stroke, in ms.
    fn last_stroke_end_ms(self) -> f64 {
        self.strokes()
            .iter()
            .map(|spec| spec.begin_ms + spec.duration_ms)
            .fold(0.0, f64::max)
    }
}

const HELLO_STROKES: [StrokeSpec; 2] = [
    StrokeSpec {
        data: "M8.69214 166.553C36.2393 151.239 61.3409 131.548 89.8191 98.0295C109.203 75.1488 119.625 49.0228 120.122 31.0026C120.37 17.6036 113.836 7.43883 101.759 7.43883C88.3598 7.43883 79.9231 17.6036 74.7122 40.9363C69.005 66.5793 64.7866 96.0036 54.1166 190.356",
        begin_ms: 0.0,
        duration_ms: 900.0,
    },
    StrokeSpec {
        data: "M55.1624 181.135C60.6251 133.114 81.4118 98.0479 107.963 98.0479C123.844 98.0479 133.937 110.703 131.071 128.817C129.457 139.487 127.587 150.405 125.408 163.06C122.869 178.941 130.128 191.348 152.122 191.348C184.197 191.348 219.189 173.523 237.097 145.915C243.198 136.509 245.68 128.073 245.928 119.884C246.176 104.996 237.739 93.8296 222.851 93.8296C203.992 93.8296 189.6 115.17 189.6 142.465C189.6 171.745 205.481 192.341 239.208 192.341C285.066 192.341 335.86 137.292 359.199 75.8585C365.788 58.513 368.26 42.4065 368.26 31.1512C368.26 17.8057 364.042 7.55823 352.131 7.55823C340.469 7.55823 332.777 16.6141 325.829 30.9129C317.688 47.4967 311.667 71.4162 309.203 98.4549C303 166.301 316.896 191.348 349.936 191.348C390 191.348 434.542 135.534 457.286 75.6686C463.803 58.513 466.275 42.4065 466.275 31.1512C466.275 17.8057 462.057 7.55823 450.146 7.55823C438.484 7.55823 430.792 16.6141 423.844 30.9129C415.703 47.4967 409.682 71.4162 407.218 98.4549C401.015 166.301 414.911 191.348 444.416 191.348C473.874 191.348 489.877 165.67 499.471 138.402C508.955 111.447 520.618 94.8221 544.935 94.8221C565.035 94.8221 580.916 109.71 580.916 137.75C580.916 168.768 560.792 192.093 535.362 192.341C512.984 192.589 498.285 174.475 499.774 147.179C501.511 116.907 519.873 94.8221 543.943 94.8221C557.839 94.8221 569.51 100.999 578.682 107.725C603.549 125.866 622.709 114.656 630.047 96.7186",
        begin_ms: 700.0,
        duration_ms: 3000.0,
    },
];

const VIETNAMESE_STROKES: [StrokeSpec; 10] = [
    StrokeSpec {
        data: "M102.233 96.2277C75.6823 127.245 45.1612 158.759 11.4143 190.521",
        begin_ms: 0.0,
        duration_ms: 110.0,
    },
    StrokeSpec {
        data: "M7.69214 116.575C9.67725 105.16 16.8733 95.7311 28.5358 95.7311C40.4465 95.7311 46.8981 105.408 53.3497 124.019C56.7409 133.283 60.1322 142.547 63.5234 151.81C73.689 179.58 81.1988 191.513 100.855 191.513C128.722 191.513 154.043 159.148 161.595 118.502C162.929 111.321 164.774 103.736 166.043 96.2273",
        begin_ms: 130.0,
        duration_ms: 230.0,
    },
    StrokeSpec {
        data: "M166.043 96.2273C163.191 113.101 160.565 126.997 158.92 139.404C157.989 147.592 157.544 154.54 157.596 161.488C157.729 179.354 164.764 191.513 182.695 191.513C209.39 191.513 236.181 159.123 243.73 118.5C245.064 111.321 247.012 103.759 248.139 96.2273",
        begin_ms: 340.0,
        duration_ms: 210.0,
    },
    StrokeSpec {
        data: "M248.139 96.2278C243.424 127.741 239.454 158.759 234.491 190.272",
        begin_ms: 520.0,
        duration_ms: 150.0,
    },
    StrokeSpec {
        data: "M237.873 167.951C244.704 121.32 265.508 94.2422 290.322 94.2422C307.692 94.2422 316.625 106.153 315.136 123.026C313.896 135.681 309.677 150.322 308.685 162.729C307.444 179.85 316.499 191.513 330.769 191.513C348.722 191.513 359.309 179.314 364.143 165.965",
        begin_ms: 640.0,
        duration_ms: 400.0,
    },
    StrokeSpec {
        data: "M535.91 109.876C531.265 100.446 520.943 93.4984 505.459 93.4984C476.516 93.4984 462.044 117.816 462.044 143.374C462.044 171.503 482.265 192.506 511.307 192.506C559.762 192.506 592.902 136.708 621.581 97.8807C640.764 71.9101 649.874 49.2359 650.372 31.1674C650.62 17.7684 644.168 7.60362 632.01 7.60362C618.61 7.60362 610.173 17.7684 604.963 41.1011C599.255 66.7441 595.037 96.1684 584.367 190.521",
        begin_ms: 1010.0,
        duration_ms: 520.0,
    },
    StrokeSpec {
        data: "M585.413 181.299C590.677 135.025 611.663 98.2125 638.213 98.2125C654.094 98.2125 664.187 110.868 661.321 128.982C659.708 139.652 656.794 152.059 655.128 164.217C653.102 179.602 658.89 191.513 676.813 191.513C702.178 191.513 717.375 164.077 725.613 135.196",
        begin_ms: 1490.0,
        duration_ms: 500.0,
    },
    StrokeSpec {
        data: "M803.871 112.995C799.007 101.8 788.666 94.2423 772.207 94.2423C744.912 94.2423 724.398 121.538 723.052 150.818C721.878 177.617 734.244 192.681 751.857 192.505C776.858 192.255 795.234 167.699 803.437 115.742C804.449 109.332 805.498 102.638 806.51 96.2274",
        begin_ms: 1950.0,
        duration_ms: 560.0,
    },
    StrokeSpec {
        data: "M806.51 96.2274C805.486 102.73 804.461 109.232 803.436 115.735C798.955 144.175 796.887 155.395 797.109 162.729C797.628 179.85 803.785 191.513 820.064 191.513C842.563 191.513 860.966 164.721 870.266 138.289C879.653 111.612 891.315 94.9867 915.633 94.9867C935.732 94.9867 951.613 109.875 951.613 137.915C951.613 168.932 931.489 192.257 906.059 192.505C883.681 192.753 868.983 174.639 870.471 147.344C872.208 117.071 890.571 94.9867 914.64 94.9867C928.536 94.9867 940.207 101.164 949.38 107.89C974.247 126.031 993.407 114.82 1000.74 96.8832",
        begin_ms: 2460.0,
        duration_ms: 900.0,
    },
    StrokeSpec {
        data: "M763.027 19.3039C768.734 34.6886 780.397 48.3362 792.059 55.5322",
        begin_ms: 3420.0,
        duration_ms: 480.0,
    },
];

/// Notch outline in DIPs, collapsed or expanded.
#[derive(Debug, Clone, Copy)]
#[allow(clippy::struct_field_names, reason = "DIP units are the field suffix")]
pub struct NotchSize {
    /// Width in DIPs.
    pub width_dip: f64,
    /// Height in DIPs.
    pub height_dip: f64,
    /// Bottom corner radius in DIPs.
    pub radius_dip: f64,
}

/// Notch outline and handwriting opacity for one greeting frame.
#[derive(Debug, Clone, Copy)]
pub struct GreetingShape {
    /// Width in DIPs.
    pub width_dip: f64,
    /// Height in DIPs.
    pub height_dip: f64,
    /// Bottom corner radius in DIPs.
    pub radius_dip: f64,
    /// Opacity of the handwriting overlay, `0..=1`.
    pub content_alpha: f32,
    /// Opacity of the whole notch body while it appears, `0..=1`.
    pub notch_alpha: f32,
}

/// The handwriting of one frame in DIPs: polylines per stroke, the stroke width and the Vietnamese dot.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    /// Per stroke, the written figures as points.
    pub strokes: Vec<Vec<Vec<(f32, f32)>>>,
    /// Stroke width in DIPs.
    pub stroke_width: f32,
    /// The dot's centre, radius and opacity, while it shows.
    pub dot: Option<((f32, f32), f32, f32)>,
}

/// A greeting in progress; all times are monotonic milliseconds.
pub struct Greeting {
    start_ms: f64,
    script: Script,
    timeline: Timeline,
    #[cfg(windows)]
    /// Stroke geometry, built on the first draw; `None` for a path that failed to parse.
    glyphs: OnceCell<Vec<Option<Glyph>>>,
    /// The strokes flattened for the Slint notch, built on the first [`Greeting::trace`].
    figures: OnceCell<Vec<Vec<trace::Polyline>>>,
}

#[cfg(windows)]
/// A stroke's path geometry and its length in canvas units.
struct Glyph {
    geometry: ID2D1PathGeometry,
    length: f32,
}

impl Greeting {
    /// Starts the greeting at `now_ms` for a notch that opens from `collapsed` to `expanded`.
    /// Only the `vi` language selects the Vietnamese handwriting.
    #[must_use]
    pub fn start(now_ms: f64, language: &str, collapsed: NotchSize, expanded: NotchSize) -> Self {
        let script = if greeting_uses_vietnamese(language) {
            Script::Vietnamese
        } else {
            Script::Hello
        };
        crate::log::info("GREETING", &format!("start script={script:?}"));
        Self {
            start_ms: now_ms,
            script,
            timeline: Timeline::new(
                outline(collapsed),
                outline(expanded),
                script.last_stroke_end_ms(),
            ),
            #[cfg(windows)]
            glyphs: OnceCell::new(),
            figures: OnceCell::new(),
        }
    }

    /// Whether the greeting still plays at `now_ms`; banners and pointer input are held meanwhile.
    #[must_use]
    pub fn is_active(&self, now_ms: f64) -> bool {
        self.timeline.is_active(now_ms - self.start_ms)
    }

    /// Milliseconds until the greeting's hold ends at `now_ms`, while nothing on screen changes; `None` otherwise.
    #[must_use]
    pub fn hold_for(&self, now_ms: f64) -> Option<f64> {
        self.timeline.hold_for(now_ms - self.start_ms)
    }

    /// Whether the privacy dot is still fading back in after the greeting at `now_ms`.
    #[must_use]
    pub fn is_restoring(&self, now_ms: f64) -> bool {
        self.timeline.privacy_restoring(now_ms - self.start_ms)
    }

    /// Opacity of the privacy dot at `now_ms`: hidden while the greeting plays, then fading in.
    #[must_use]
    pub fn privacy_alpha(&self, now_ms: f64) -> f32 {
        self.timeline.privacy_alpha(now_ms - self.start_ms)
    }

    /// Notch outline and handwriting opacity at `now_ms`; `None` once the greeting has finished.
    #[must_use]
    pub fn shape(&self, now_ms: f64) -> Option<GreetingShape> {
        let elapsed = now_ms - self.start_ms;
        let outline = self.timeline.outline(elapsed)?;
        Some(GreetingShape {
            width_dip: outline.width,
            height_dip: outline.height,
            radius_dip: outline.radius,
            content_alpha: self.timeline.content_alpha(elapsed),
            notch_alpha: self.timeline.notch_alpha(elapsed),
        })
    }

    /// The handwriting at `now_ms` as polylines in DIPs inside an `area` (width, height) DIPs, for the Slint notch:
    /// every stroke cut to the part written so far, the stroke width, and the Vietnamese dot. `None` outside the
    /// time the strokes show.
    #[must_use]
    pub fn trace(&self, now_ms: f64, area: (f32, f32)) -> Option<Trace> {
        let since = self.timeline.strokes_since(now_ms - self.start_ms)?;
        let canvas = Canvas::fit(
            1.0,
            D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: area.0,
                bottom: area.1,
            },
            self.script.canvas_width(),
        )?;
        let figures = self.flattened();
        let strokes = self
            .script
            .strokes()
            .iter()
            .zip(figures)
            .map(|(spec, figs)| {
                let written = timeline::stroke_reveal(spec.begin_ms, spec.duration_ms, since);
                trace::trim(figs, written)
                    .into_iter()
                    .map(|fig| fig.into_iter().map(|p| canvas.point(p)).collect())
                    .collect()
            })
            .collect();
        let dot = matches!(self.script, Script::Vietnamese)
            .then(|| (canvas.point(DOT_CENTER), DOT_RADIUS * canvas.scale, timeline::dot_alpha(since)))
            .filter(|(_, _, alpha)| *alpha > 0.0);
        Some(Trace {
            strokes,
            stroke_width: STROKE_WIDTH * canvas.scale,
            dot,
        })
    }

    /// The strokes flattened to polylines in canvas units, built once.
    fn flattened(&self) -> &[Vec<trace::Polyline>] {
        self.figures.get_or_init(|| {
            self.script
                .strokes()
                .iter()
                .map(|spec| {
                    pathdata::parse(spec.data).map_or_else(Vec::new, |path| trace::flatten(&path))
                })
                .collect()
        })
    }

    #[cfg(windows)]
    /// Draws the handwriting at `now_ms` into `area` (window pixels). The overlay opacity is
    /// `DrawCx::alpha`, which the caller takes from [`GreetingShape::content_alpha`].
    ///
    /// # Errors
    /// Returns the failing Direct2D call.
    pub fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, now_ms: f64) -> Result<()> {
        let elapsed = now_ms - self.start_ms;
        let Some(since) = self.timeline.strokes_since(elapsed) else {
            return Ok(());
        };
        let Some(canvas) = Canvas::fit(cx.scale, area, self.script.canvas_width()) else {
            return Ok(());
        };
        self.draw_strokes(cx, &canvas, since)?;
        if matches!(self.script, Script::Vietnamese) {
            draw_dot(cx, &canvas, since)?;
        }
        Ok(())
    }

    #[cfg(windows)]
    fn draw_strokes(&self, cx: &DrawCx<'_>, canvas: &Canvas, since: f64) -> Result<()> {
        let glyphs = self.glyphs(cx)?;
        let factory = d2d_factory(cx)?;
        let matrix = canvas.matrix();
        let identity = Matrix3x2::identity();
        // SAFETY: the context is live between BeginDraw/EndDraw; the transform is restored below.
        unsafe { cx.dc.SetTransform(&raw const matrix) };
        let drawn = self
            .script
            .strokes()
            .iter()
            .zip(glyphs)
            .try_for_each(|(spec, glyph)| match glyph {
                Some(glyph) => draw_stroke(
                    cx,
                    &factory,
                    glyph,
                    timeline::stroke_reveal(spec.begin_ms, spec.duration_ms, since),
                ),
                None => Ok(()),
            });
        // SAFETY: the context is live between BeginDraw/EndDraw; the matrix outlives the call.
        unsafe { cx.dc.SetTransform(&raw const identity) };
        drawn
    }

    #[cfg(windows)]
    fn glyphs(&self, cx: &DrawCx<'_>) -> Result<&[Option<Glyph>]> {
        if let Some(glyphs) = self.glyphs.get() {
            return Ok(glyphs.as_slice());
        }
        let factory = d2d_factory(cx)?;
        let built = self
            .script
            .strokes()
            .iter()
            .map(|spec| build_glyph(&factory, spec.data))
            .collect::<Result<Vec<_>>>()?;
        Ok(self.glyphs.get_or_init(|| built).as_slice())
    }
}

/// The timeline's outline for a notch size.
fn outline(size: NotchSize) -> Outline {
    Outline {
        width: size.width_dip,
        height: size.height_dip,
        radius: size.radius_dip,
    }
}

#[cfg(windows)]
/// The Direct2D factory behind the context; only adds a reference.
fn d2d_factory(cx: &DrawCx<'_>) -> Result<ID2D1Factory> {
    // SAFETY: the context is live between BeginDraw/EndDraw; the call only adds a reference.
    unsafe { cx.dc.GetFactory() }
}

/// Maps canvas units to window pixels: the handwriting centered in the area, scaled to fit the
/// viewbox (`Stretch="Uniform"`, `MaxHeight="60"`, `Margin="40,0,40,0"`).
struct Canvas {
    scale: f32,
    left: f32,
    top: f32,
}

impl Canvas {
    fn fit(dip_scale: f32, area: D2D_RECT_F, canvas_width: f32) -> Option<Self> {
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let box_width = width - 2.0 * SIDE_MARGIN_DIP * dip_scale;
        let box_height = (MAX_HEIGHT_DIP * dip_scale).min(height);
        let scale = (box_width / canvas_width).min(box_height / CANVAS_HEIGHT);
        if scale <= 0.0 {
            return None;
        }
        Some(Self {
            scale,
            left: area.left + (width - canvas_width * scale) / 2.0,
            top: area.top + (height - CANVAS_HEIGHT * scale) / 2.0,
        })
    }

    fn point(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.left + x * self.scale, self.top + y * self.scale)
    }

    #[cfg(windows)]
    fn matrix(&self) -> Matrix3x2 {
        Matrix3x2 {
            M11: self.scale,
            M12: 0.0,
            M21: 0.0,
            M22: self.scale,
            M31: self.left,
            M32: self.top,
        }
    }
}

#[cfg(windows)]
/// Draws the part of a stroke written so far. The stroke is a dash of its full length followed by a
/// gap three times that, so moving the dash offset from the full length to zero writes it on from
/// its start (`StrokeDashOffset` from the length to 0 in `PreparePath`).
fn draw_stroke(
    cx: &DrawCx<'_>,
    factory: &ID2D1Factory,
    glyph: &Glyph,
    fraction: f64,
) -> Result<()> {
    let length = glyph.length / STROKE_WIDTH;
    let written = length * fraction as f32;
    if written <= 0.0 {
        return Ok(());
    }
    let style = stroke_style(factory, length, length - written)?;
    let brush = cx.brush(Color::WHITE)?;
    // SAFETY: drawing between BeginDraw/EndDraw; the geometry, brush and style outlive the call.
    unsafe {
        cx.dc
            .DrawGeometry(&glyph.geometry, &brush, STROKE_WIDTH, &style);
    }
    Ok(())
}

#[cfg(windows)]
fn draw_dot(cx: &DrawCx<'_>, canvas: &Canvas, since: f64) -> Result<()> {
    let alpha = timeline::dot_alpha(since);
    if alpha <= 0.0 {
        return Ok(());
    }
    let center = canvas.point(DOT_CENTER);
    let color = Color(255, 255, 255, (alpha * 255.0).round() as u8);
    cx.circle(center, DOT_RADIUS * canvas.scale, color)
}

#[cfg(windows)]
/// Flat-capped stroke whose dash is `length` on and `3 * length` off, in stroke widths.
fn stroke_style(factory: &ID2D1Factory, length: f32, offset: f32) -> Result<ID2D1StrokeStyle> {
    let props = D2D1_STROKE_STYLE_PROPERTIES {
        startCap: D2D1_CAP_STYLE_FLAT,
        endCap: D2D1_CAP_STYLE_FLAT,
        dashCap: D2D1_CAP_STYLE_FLAT,
        lineJoin: D2D1_LINE_JOIN_MITER,
        miterLimit: 10.0,
        dashStyle: D2D1_DASH_STYLE_CUSTOM,
        dashOffset: offset,
    };
    let dashes = [length, 3.0 * length];
    // SAFETY: `props` and `dashes` outlive the call; the factory is live.
    unsafe { factory.CreateStrokeStyle(&raw const props, Some(&dashes[..])) }
}

#[cfg(windows)]
/// Builds the stroke geometry of `data` and measures it; `None` for malformed path data.
fn build_glyph(factory: &ID2D1Factory, data: &str) -> Result<Option<Glyph>> {
    let Some(path) = pathdata::parse(data) else {
        return Ok(None);
    };
    // SAFETY: plain COM calls on a live factory; the sink is closed before the geometry is measured.
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        let mut open = false;
        for seg in &path.segs {
            open = add_segment(&sink, *seg, open);
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        let length = geometry.ComputeLength(None, LENGTH_TOLERANCE)?;
        Ok(Some(Glyph { geometry, length }))
    }
}

#[cfg(windows)]
/// Feeds `seg` to `sink` and reports whether a figure is open afterwards.
///
/// # Safety
/// `sink` must be a live geometry sink between `Open` and `Close`.
unsafe fn add_segment(sink: &ID2D1GeometrySink, seg: Seg, open: bool) -> bool {
    // SAFETY: forwarded caller contract; every struct passed by pointer outlives its call.
    unsafe {
        match seg {
            Seg::Move(x, y) => {
                if open {
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                }
                sink.BeginFigure(point([x, y]), D2D1_FIGURE_BEGIN_HOLLOW);
                true
            }
            Seg::Line(x, y) if open => {
                sink.AddLine(point([x, y]));
                true
            }
            Seg::Cubic(ctrl1, ctrl2, end) if open => {
                let bezier = D2D1_BEZIER_SEGMENT {
                    point1: point(ctrl1),
                    point2: point(ctrl2),
                    point3: point(end),
                };
                sink.AddBezier(&raw const bezier);
                true
            }
            Seg::Arc(arc) if open => {
                let segment = arc_segment(arc);
                sink.AddArc(&raw const segment);
                true
            }
            Seg::Close if open => {
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                false
            }
            _ => open,
        }
    }
}

#[cfg(windows)]
fn point(p: [f32; 2]) -> Vector2 {
    Vector2 { X: p[0], Y: p[1] }
}

#[cfg(windows)]
fn arc_segment(arc: pathdata::Arc) -> D2D1_ARC_SEGMENT {
    D2D1_ARC_SEGMENT {
        point: point(arc.to),
        size: D2D_SIZE_F {
            width: arc.rx,
            height: arc.ry,
        },
        rotationAngle: arc.rotation,
        sweepDirection: if arc.sweep {
            D2D1_SWEEP_DIRECTION_CLOCKWISE
        } else {
            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
        },
        arcSize: if arc.large {
            D2D1_ARC_SIZE_LARGE
        } else {
            D2D1_ARC_SIZE_SMALL
        },
    }
}

#[cfg(test)]
mod trace_tests {
    use super::*;

    fn greeting() -> Greeting {
        let size = NotchSize {
            width_dip: 200.0,
            height_dip: 32.0,
            radius_dip: 10.0,
        };
        let open = NotchSize {
            width_dip: 480.0,
            height_dip: 147.0,
            radius_dip: 40.0,
        };
        Greeting::start(0.0, "en", size, open)
    }

    fn points(trace: &Trace) -> usize {
        trace.strokes.iter().flatten().map(Vec::len).sum()
    }

    #[test]
    fn the_handwriting_is_written_on_over_time_and_fits_the_area() {
        let g = greeting();
        let (early, late) = (g.trace(1200.0, (480.0, 147.0)), g.trace(3300.0, (480.0, 147.0)));
        let (early, late) = (early.expect("strokes show at 1.2 s"), late.expect("strokes show at 3.3 s"));
        assert!(points(&late) > points(&early));
        assert!(late.dot.is_none(), "the dot belongs to the Vietnamese script");
        let (w, h) = (480.0, 147.0);
        assert!(late
            .strokes
            .iter()
            .flatten()
            .flatten()
            .all(|&(x, y)| (0.0..=w).contains(&x) && (0.0..=h).contains(&y)));
    }

    #[test]
    fn nothing_is_written_before_the_notch_has_appeared() {
        assert!(greeting().trace(0.0, (480.0, 147.0)).is_none());
    }
}
