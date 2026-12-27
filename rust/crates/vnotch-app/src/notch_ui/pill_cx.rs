//! The Slint notch's drawing surface for the folded pill and the status row: a [`Canvas`] that records primitives
//! instead of drawing them. The painters of `widgets/` run unchanged against it; [`PillCx::rows`] turns the recording
//! into `PillItem` rows that `ui/notch/pill.slint` draws. Everything is in DIPs (`scale` 1).

#[cfg(windows)]
use std::cell::OnceCell;
#[cfg(windows)]
use std::collections::HashMap;
use std::cell::RefCell;

use crate::widgets::canvas::shim::{Matrix3x2, RectF, Result};
use slint::{Color as SlintColor, SharedString};
#[cfg(windows)]
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_HEAVY, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE,
    DWriteCreateFactory, IDWriteFactory,
};
#[cfg(windows)]
use windows::core::w;

use crate::draw::{Anchor, Color, FitText, Stroke, TextOptions, Weight};
#[cfg(windows)]
use crate::fonts::Fonts;
use crate::icons::PathPaint;
use crate::pathdata::{self, Arc, Seg};
use crate::slint_ui::generated::PillItem;
use crate::widgets::canvas::{Canvas, Glow};

/// Row kinds of `PillItem.kind` in `ui/notch/pill.slint`.
const RECT: i32 = 0;
const TEXT: i32 = 1;
const PATH: i32 = 2;
const GRADIENT: i32 = 3;

/// One recorded primitive; positions are DIPs, colours `[r, g, b, a]`.
#[derive(Debug, Clone, PartialEq)]
enum Prim {
    Rect {
        rect: (f32, f32, f32, f32),
        radius: f32,
        color: [u8; 4],
    },
    Text {
        /// Box `(x, y, width, height)`; the text is aligned inside it by `align` (0 left, 1 centre, 2 right).
        rect: (f32, f32, f32, f32),
        text: String,
        size: f32,
        weight: i32,
        pill_font: bool,
        color: [u8; 4],
        align: i32,
        elide: bool,
    },
    Path {
        data: String,
        fill: Option<[u8; 4]>,
        stroke: Option<(f32, [u8; 4], bool, bool)>,
        even_odd: bool,
    },
    Gradient {
        rect: (f32, f32, f32, f32),
        data: String,
        stops: ([f32; 4], [f32; 4]),
        alpha: f32,
    },
    Glow {
        center: (f32, f32),
        radius: f32,
        rgb: [u8; 3],
        alpha: f32,
    },
}

/// A primitive and the clip it was drawn under.
#[derive(Debug, Clone, PartialEq)]
struct Item {
    prim: Prim,
    clip: Option<(f32, f32, f32, f32)>,
}

/// Records what a painter draws.
pub(crate) struct PillCx {
    items: RefCell<Vec<Item>>,
    clip: RefCell<Option<(f32, f32, f32, f32)>>,
    /// Pixels per DIP: painters draw in pixels as they did on native; the rows hold DIPs.
    scale: f32,
}

impl PillCx {
    /// A fresh recording for a surface of `scale` pixels per DIP.
    pub(crate) fn new(scale: f32) -> Self {
        Self {
            items: RefCell::default(),
            clip: RefCell::default(),
            scale,
        }
    }

    /// Pixels to DIPs.
    fn dip(&self, v: f32) -> f32 {
        v / self.scale
    }

    fn dip4(&self, (a, b, c, d): (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
        (self.dip(a), self.dip(b), self.dip(c), self.dip(d))
    }

    /// `transform` followed by pixels to DIPs.
    fn to_dip(&self, m: &Matrix3x2) -> Matrix3x2 {
        let k = 1.0 / self.scale;
        Matrix3x2 {
            M11: m.M11 * k,
            M12: m.M12 * k,
            M21: m.M21 * k,
            M22: m.M22 * k,
            M31: m.M31 * k,
            M32: m.M32 * k,
        }
    }

    fn push(&self, prim: Prim) {
        let clip = *self.clip.borrow();
        self.items.borrow_mut().push(Item { prim, clip });
    }

    /// The recording as rows for Slint.
    pub(crate) fn rows(&self) -> Vec<PillItem> {
        self.items
            .borrow()
            .iter()
            .flat_map(|item| match &item.prim {
                Prim::Glow {
                    center,
                    radius,
                    rgb,
                    alpha,
                } => glow_rows(*center, *radius, *rgb, *alpha),
                _ => vec![row(item)],
            })
            .collect()
    }
}

const fn ink(c: Color) -> [u8; 4] {
    [c.0, c.1, c.2, c.3]
}

fn px(v: f32) -> f32 {
    v
}

fn blank() -> PillItem {
    PillItem {
        kind: RECT,
        x: 0.0,
        y: 0.0,
        w: 0.0,
        h: 0.0,
        radius: 0.0,
        color: SlintColor::from_argb_u8(0, 0, 0, 0),
        color2: SlintColor::from_argb_u8(0, 0, 0, 0),
        has_fill: false,
        has_stroke: false,
        stroke_width: 0.0,
        round_join: false,
        round_cap: false,
        even_odd: true,
        alpha: 1.0,
        text: SharedString::new(),
        size: 0.0,
        weight: 400,
        pill_font: false,
        align: 0,
        elide: false,
        commands: SharedString::new(),
        clip: false,
        clip_x: 0.0,
        clip_y: 0.0,
        clip_w: 0.0,
        clip_h: 0.0,
    }
}

fn color_of([r, g, b, a]: [u8; 4]) -> SlintColor {
    SlintColor::from_argb_u8(a, r, g, b)
}

/// A soft halo as concentric discs: `rgb` at `alpha` in the middle, 70% of it at 40% of `radius`, clear at `radius`
/// (the former notch's radial gradient). Each disc's alpha is chosen so the stack composes to that profile.
fn glow_rows(center: (f32, f32), radius: f32, rgb: [u8; 3], alpha: f32) -> Vec<PillItem> {
    const DISCS: u8 = 6;
    let profile = |t: f32| {
        if t <= 0.4 {
            alpha * (1.0 - 0.3 * t / 0.4)
        } else {
            alpha * 0.7 * (1.0 - (t - 0.4) / 0.6)
        }
    };
    let n = f32::from(DISCS);
    let mut rows = Vec::with_capacity(usize::from(DISCS));
    let mut outer = 0.0_f32;
    for j in (1..=DISCS).rev() {
        let t = f32::from(j) / n;
        let target = profile(t - 0.5 / n).clamp(0.0, 0.999);
        let a = (1.0 - (1.0 - target) / (1.0 - outer)).clamp(0.0, 1.0);
        outer = target;
        let r = radius * t;
        let mut row = blank();
        row.kind = RECT;
        (row.x, row.y, row.w, row.h) = (center.0 - r, center.1 - r, r * 2.0, r * 2.0);
        row.radius = r;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "the alpha is clamped to 0..=1 before the cast"
        )]
        let byte = (a * 255.0).round() as u8;
        row.color = color_of([rgb[0], rgb[1], rgb[2], byte]);
        rows.push(row);
    }
    rows
}

#[allow(
    clippy::too_many_lines,
    reason = "one arm per primitive kind, each filling its fields"
)]
fn row(item: &Item) -> PillItem {
    let mut r = blank();
    if let Some((x, y, w, h)) = item.clip {
        r.clip = true;
        (r.clip_x, r.clip_y, r.clip_w, r.clip_h) = (px(x), px(y), px(w), px(h));
    }
    match &item.prim {
        Prim::Rect {
            rect,
            radius,
            color,
        } => {
            r.kind = RECT;
            (r.x, r.y, r.w, r.h) = *rect;
            r.radius = *radius;
            r.color = color_of(*color);
        }
        Prim::Text {
            rect,
            text,
            size,
            weight,
            pill_font,
            color,
            align,
            elide,
        } => {
            r.kind = TEXT;
            (r.x, r.y, r.w, r.h) = *rect;
            r.text = text.as_str().into();
            r.size = *size;
            r.weight = *weight;
            r.pill_font = *pill_font;
            r.color = color_of(*color);
            r.align = *align;
            r.elide = *elide;
        }
        Prim::Path {
            data,
            fill,
            stroke,
            even_odd,
        } => {
            r.kind = PATH;
            r.commands = data.as_str().into();
            r.even_odd = *even_odd;
            // The element spans the path's bounds (plus half the stroke and a DIP of antialiasing), so a moving
            // path repaints only where it is; zero size falls back to the pill box with its margin.
            let pad = stroke.map_or(0.0, |s| s.0 / 2.0) + 1.0;
            if let Some((_, _, (l, t, rr, b))) = map_path(data, &Matrix3x2::identity()) {
                (r.x, r.y, r.w, r.h) = (l - pad, t - pad, rr - l + 2.0 * pad, b - t + 2.0 * pad);
            }
            if let Some(f) = fill {
                r.has_fill = true;
                r.color = color_of(*f);
            }
            if let Some((width, c, round_join, round_cap)) = stroke {
                r.has_stroke = true;
                r.stroke_width = *width;
                r.color2 = color_of(*c);
                r.round_join = *round_join;
                r.round_cap = *round_cap;
            }
        }
        Prim::Gradient {
            rect,
            data,
            stops,
            alpha,
        } => {
            r.kind = GRADIENT;
            (r.x, r.y, r.w, r.h) = *rect;
            r.commands = data.as_str().into();
            let c = |s: [f32; 4]| SlintColor::from_argb_f32(s[3], s[0], s[1], s[2]);
            r.color = c(stops.0);
            r.color2 = c(stops.1);
            r.alpha = *alpha;
        }
        // A glow is several rows; see `glow_rows`.
        Prim::Glow { .. } => {}
    }
    r
}

#[cfg(windows)]
/// Text measurement with the notch's DirectWrite faces, so rows lay out as the former notch's did.
struct Meter {
    factory: IDWriteFactory,
    fonts: Fonts,
    /// Widths already measured, by (size bits, weight) and text: a frame asks for the same strings again.
    widths: RefCell<HashMap<(u32, u8), HashMap<String, f32>>>,
}

/// Texts [`Meter::widths`] holds before it starts over.
#[cfg(windows)]
const WIDTHS_CAP: usize = 512;

#[cfg(windows)]
thread_local! {
    static METER: OnceCell<Option<Meter>> = const { OnceCell::new() };
}

#[cfg(windows)]
#[allow(
    clippy::too_many_lines,
    reason = "the DirectWrite format, layout and metrics calls read best in one sequence"
)]
fn meter_width(block: &FitText<'_>) -> Result<f32> {
    METER.with(|cell| {
        let meter = cell.get_or_init(|| {
            // SAFETY: plain COM factory creation.
            let factory: IDWriteFactory =
                unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()?;
            let fonts = Fonts::load(&factory);
            Some(Meter {
                factory,
                fonts,
                widths: RefCell::default(),
            })
        });
        let Some(m) = meter else {
            return Ok(block.text.chars().count() as f32 * block.size * 0.55);
        };
        let key = (block.size.to_bits(), block.weight as u8);
        if let Some(&width) = m
            .widths
            .borrow()
            .get(&key)
            .and_then(|texts| texts.get(block.text))
        {
            return Ok(width);
        }
        let units: Vec<u16> = block.text.encode_utf16().collect();
        let weight = match block.weight {
            Weight::Heavy => DWRITE_FONT_WEIGHT_HEAVY,
            Weight::Regular => DWRITE_FONT_WEIGHT_NORMAL,
            Weight::Bold | Weight::PillText => DWRITE_FONT_WEIGHT_BOLD,
        };
        // SAFETY: plain COM calls on live objects with static, NUL-terminated font names.
        let width = unsafe {
            let (family, collection) = if matches!(block.weight, Weight::PillText) {
                (w!("Segoe UI"), None)
            } else {
                (m.fonts.family(), m.fonts.collection())
            };
            let format = m.factory.CreateTextFormat(
                family,
                collection,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                block.size,
                w!("en-us"),
            )?;
            let layout = m
                .factory
                .CreateTextLayout(&units, &format, 4096.0, 4096.0)?;
            if matches!(block.weight, Weight::PillText) {
                let typography = m.factory.CreateTypography()?;
                typography.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                })?;
                layout.SetTypography(
                    Some(&typography),
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: u32::try_from(units.len()).unwrap_or(u32::MAX),
                    },
                )?;
            }
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&raw mut metrics)?;
            metrics.widthIncludingTrailingWhitespace
        };
        let mut widths = m.widths.borrow_mut();
        if widths.values().map(HashMap::len).sum::<usize>() >= WIDTHS_CAP {
            widths.clear();
        }
        widths
            .entry(key)
            .or_default()
            .insert(block.text.to_owned(), width);
        Ok(width)
    })
}

#[cfg(not(windows))]
fn meter_width(block: &FitText<'_>) -> Result<f32> {
    Ok(block.text.chars().count() as f32 * block.size * 0.55)
}

/// The bounds `(min_x, min_y, max_x, max_y)` of a path.
type Rect = (f32, f32, f32, f32);

/// A point.
type Pt = (f32, f32);

/// A mapped path: its SVG commands, whether it fills non-zero, and its bounds.
type Mapped = (String, bool, Rect);

/// `data` with every point mapped by `m` as absolute SVG commands, and the bounds of the result.
#[allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    reason = "a segment-by-segment transform with the usual point and matrix names"
)]
fn map_path(data: &str, m: &Matrix3x2) -> Option<Mapped> {
    use std::fmt::Write as _;
    let path = pathdata::parse(data)?;
    let at = |x: f32, y: f32| (x * m.M11 + y * m.M21 + m.M31, x * m.M12 + y * m.M22 + m.M32);
    let mut out = String::with_capacity(data.len() * 2);
    let mut b = Bounds::default();
    let mut cur = (0.0_f32, 0.0_f32);
    for seg in &path.segs {
        match *seg {
            Seg::Move(x, y) => {
                let p = at(x, y);
                let _ = write!(out, "M{:.3},{:.3} ", p.0, p.1);
                b.add(p);
                cur = p;
            }
            Seg::Line(x, y) => {
                let p = at(x, y);
                let _ = write!(out, "L{:.3},{:.3} ", p.0, p.1);
                b.add(p);
                cur = p;
            }
            Seg::Cubic(c1, c2, e) => {
                let (p1, p2, p3) = (at(c1[0], c1[1]), at(c2[0], c2[1]), at(e[0], e[1]));
                let _ = write!(
                    out,
                    "C{:.3},{:.3} {:.3},{:.3} {:.3},{:.3} ",
                    p1.0, p1.1, p2.0, p2.1, p3.0, p3.1
                );
                for i in 1..=16_u8 {
                    let t = f32::from(i) / 16.0;
                    let u = 1.0 - t;
                    let f = |a: f32, b1: f32, c: f32, d: f32| {
                        u * u * u * a + 3.0 * u * u * t * b1 + 3.0 * u * t * t * c + t * t * t * d
                    };
                    b.add((f(cur.0, p1.0, p2.0, p3.0), f(cur.1, p1.1, p2.1, p3.1)));
                }
                cur = p3;
            }
            Seg::Arc(a) => {
                let to = at(a.to[0], a.to[1]);
                let (sx, sy) = (m.M11.abs(), m.M22.abs());
                let sweep = a.sweep ^ (m.M11 * m.M22 < 0.0);
                let _ = write!(
                    out,
                    "A{:.3},{:.3} {:.3} {} {} {:.3},{:.3} ",
                    a.rx * sx,
                    a.ry * sy,
                    a.rotation,
                    u8::from(a.large),
                    u8::from(sweep),
                    to.0,
                    to.1
                );
                // Bounds from the arc's samples, mapped; rotation of the ellipse is kept in the unmapped frame.
                arc_samples((cur, to), (Arc { sweep, ..a }, (sx, sy)), &mut b);
                cur = to;
            }
            Seg::Close => out.push_str("Z "),
        }
    }
    let rect = b.rect()?;
    Some((out, path.non_zero, rect))
}

#[derive(Default)]
struct Bounds(Option<(f32, f32, f32, f32)>);

impl Bounds {
    #[allow(
        clippy::many_single_char_names,
        reason = "the four sides of a rectangle"
    )]
    fn add(&mut self, (x, y): (f32, f32)) {
        self.0 = Some(match self.0 {
            None => (x, y, x, y),
            Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x), d.max(y)),
        });
    }

    fn rect(&self) -> Option<(f32, f32, f32, f32)> {
        self.0
    }
}

/// Adds points along the endpoint-form arc from `from` to `to` (already mapped) to `b`. `a.rx`/`a.ry` are the
/// unmapped radii, scaled by `scale`.
#[allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    reason = "the SVG arc's endpoint-to-centre conversion keeps the specification's names"
)]
fn arc_samples(ends: (Pt, Pt), arc: (Arc, Pt), b: &mut Bounds) {
    let ((from, to), (a, scale)) = (ends, arc);
    let (mut rx, mut ry) = ((a.rx * scale.0).abs(), (a.ry * scale.1).abs());
    if rx <= 0.0 || ry <= 0.0 {
        b.add(to);
        return;
    }
    let phi = a.rotation.to_radians();
    let (sin, cos) = phi.sin_cos();
    let dx = (from.0 - to.0) / 2.0;
    let dy = (from.1 - to.1) / 2.0;
    let x1 = cos * dx + sin * dy;
    let y1 = -sin * dx + cos * dy;
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        let k = lambda.sqrt();
        rx *= k;
        ry *= k;
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut coef = if den == 0.0 {
        0.0
    } else {
        (num / den).max(0.0).sqrt()
    };
    if a.large == a.sweep {
        coef = -coef;
    }
    let cx1 = coef * rx * y1 / ry;
    let cy1 = -coef * ry * x1 / rx;
    let cx = cos * cx1 - sin * cy1 + f32::midpoint(from.0, to.0);
    let cy = sin * cx1 + cos * cy1 + f32::midpoint(from.1, to.1);
    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| {
        let dot = ux * vx + uy * vy;
        let len = (ux.hypot(uy) * vx.hypot(vy)).max(f32::MIN_POSITIVE);
        let mut t = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 {
            t = -t;
        }
        t
    };
    let theta = angle(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut delta = angle(
        (x1 - cx1) / rx,
        (y1 - cy1) / ry,
        (-x1 - cx1) / rx,
        (-y1 - cy1) / ry,
    );
    if !a.sweep && delta > 0.0 {
        delta -= std::f32::consts::TAU;
    } else if a.sweep && delta < 0.0 {
        delta += std::f32::consts::TAU;
    }
    for i in 0..=32_u8 {
        let t = theta + delta * f32::from(i) / 32.0;
        let (st, ct) = t.sin_cos();
        b.add((
            cos * rx * ct - sin * ry * st + cx,
            sin * rx * ct + cos * ry * st + cy,
        ));
    }
}

impl Canvas for PillCx {
    fn scale(&self) -> f32 {
        self.scale
    }

    fn line(&self, from: (f32, f32), to: (f32, f32), stroke: Stroke) -> Result<()> {
        self.push(Prim::Path {
            data: format!(
                "M{:.3},{:.3} L{:.3},{:.3}",
                self.dip(from.0),
                self.dip(from.1),
                self.dip(to.0),
                self.dip(to.1)
            ),
            fill: None,
            stroke: Some((self.dip(stroke.width), ink(stroke.color), true, true)),
            even_odd: true,
        });
        Ok(())
    }

    fn rounded_rect(&self, rect: (f32, f32, f32, f32), radius: f32, color: Color) -> Result<()> {
        self.push(Prim::Rect {
            rect: self.dip4(rect),
            radius: self.dip(radius),
            color: ink(color),
        });
        Ok(())
    }

    fn circle(&self, center: (f32, f32), radius: f32, color: Color) -> Result<()> {
        self.rounded_rect(
            (
                center.0 - radius,
                center.1 - radius,
                radius * 2.0,
                radius * 2.0,
            ),
            radius,
            color,
        )
    }

    fn ellipse(&self, center: (f32, f32), radii: (f32, f32), color: Color) -> Result<()> {
        let (cx, cy) = (self.dip(center.0), self.dip(center.1));
        let (rx, ry) = (self.dip(radii.0), self.dip(radii.1));
        self.push(Prim::Path {
            data: format!(
                "M{:.3},{cy:.3} A{rx:.3},{ry:.3} 0 1 0 {:.3},{cy:.3} A{rx:.3},{ry:.3} 0 1 0 {:.3},{cy:.3} Z",
                cx - rx,
                cx + rx,
                cx - rx
            ),
            fill: Some(ink(color)),
            stroke: None,
            even_odd: false,
        });
        Ok(())
    }

    fn text_anchored(&self, block: &FitText<'_>, at: (f32, f32), anchor: Anchor) -> Result<()> {
        let options = TextOptions {
            anchor,
            italic: false,
            max_width: None,
        };
        self.text_with(block, at, options).map(|_| ())
    }

    fn text_with(&self, block: &FitText<'_>, at: (f32, f32), options: TextOptions) -> Result<f32> {
        let measured = meter_width(block)?;
        let width = options.max_width.map_or(measured, |m| measured.min(m));
        let elide = options.max_width.is_some_and(|m| measured > m);
        // A roomy box: Slint's face may run a little wider than DirectWrite's, and a clipped glyph is worse than slack.
        let box_w = if elide { width } else { measured * 1.3 + 24.0 };
        let (left, align) = match options.anchor {
            Anchor::Left => (at.0, 0),
            Anchor::Center => (at.0 - box_w / 2.0, 1),
            Anchor::Right => (at.0 - box_w, 2),
        };
        self.push(Prim::Text {
            rect: self.dip4((
                left,
                at.1 - block.line_height / 2.0,
                box_w,
                block.line_height,
            )),
            text: block.text.to_owned(),
            size: self.dip(block.size),
            weight: match block.weight {
                Weight::Regular => 400,
                Weight::Heavy => 800,
                Weight::Bold | Weight::PillText => 700,
            },
            pill_font: matches!(block.weight, Weight::PillText),
            color: ink(block.color),
            align,
            elide,
        });
        Ok(width)
    }

    fn text_width(&self, block: &FitText<'_>) -> Result<f32> {
        meter_width(block)
    }

    fn clipped(&self, rect: RectF, f: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        let previous = self.clip.replace(Some(self.dip4((
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        ))));
        let result = f();
        *self.clip.borrow_mut() = previous;
        result
    }

    fn path(&self, data: &str, transform: Matrix3x2, paint: &PathPaint) -> Result<()> {
        // Stroke widths are in path units and scale with the transform, as in native.
        let Some((commands, non_zero, _)) = map_path(data, &self.to_dip(&transform)) else {
            return Ok(());
        };
        self.push(Prim::Path {
            data: commands,
            fill: paint.fill.map(ink),
            stroke: paint.stroke.map(|s| {
                (
                    self.dip(s.width * transform.M11.abs()),
                    ink(s.color),
                    s.round_join,
                    false,
                )
            }),
            even_odd: !non_zero,
        });
        Ok(())
    }

    fn path_bounds(&self, data: &str) -> Option<(f32, f32, f32, f32)> {
        map_path(data, &Matrix3x2::identity()).map(|(_, _, r)| r)
    }

    #[allow(
        clippy::many_single_char_names,
        reason = "a rectangle's left, top, width, height and radius"
    )]
    fn stroke_rounded_rect(
        &self,
        rect: (f32, f32, f32, f32),
        radius: f32,
        (width, color): (f32, Color),
    ) -> Result<()> {
        let (x, y, w, h) = self.dip4(rect);
        let r = self.dip(radius).min(w / 2.0).min(h / 2.0).max(0.0);
        self.push(Prim::Path {
            data: format!(
                "M{:.3},{y:.3} H{:.3} A{r:.3},{r:.3} 0 0 1 {:.3},{:.3} V{:.3} A{r:.3},{r:.3} 0 0 1 {:.3},{:.3} H{:.3} A{r:.3},{r:.3} 0 0 1 {x:.3},{:.3} V{:.3} A{r:.3},{r:.3} 0 0 1 {:.3},{y:.3} Z",
                x + r,
                x + w - r,
                x + w,
                y + r,
                y + h - r,
                x + w - r,
                y + h,
                x + r,
                y + h - r,
                y + r,
                x + r
            ),
            fill: None,
            stroke: Some((self.dip(width), ink(color), true, false)),
            even_odd: true,
        });
        Ok(())
    }

    fn gradient_path(&self, data: &str, stops: ([f32; 4], [f32; 4]), alpha: f32) -> Result<()> {
        let dip = self.to_dip(&Matrix3x2::identity());
        let Some((_, _, (l, t, r, b))) = map_path(data, &dip) else {
            return Ok(());
        };
        let shift = Matrix3x2 {
            M31: -l,
            M32: -t,
            ..dip
        };
        let Some((commands, _, _)) = map_path(data, &shift) else {
            return Ok(());
        };
        self.push(Prim::Gradient {
            rect: (l, t, (r - l).max(0.01), (b - t).max(0.01)),
            data: commands,
            stops,
            alpha,
        });
        Ok(())
    }

    fn glow(&self, glow: Glow) -> Result<()> {
        self.push(Prim::Glow {
            center: (self.dip(glow.center.0), self.dip(glow.center.1)),
            radius: self.dip(glow.radius),
            rgb: glow.rgb,
            alpha: glow.alpha,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rounded_rect_is_one_row_with_its_radius() {
        let cx = PillCx::new(1.0);
        cx.circle((10.0, 5.0), 2.0, Color(1, 2, 3, 4)).ok();
        let rows = cx.rows();
        assert_eq!(rows.len(), 1);
        assert!((rows[0].x - 8.0).abs() < 1e-6 && (rows[0].w - 4.0).abs() < 1e-6);
        assert!((rows[0].radius - 2.0).abs() < 1e-6);
    }

    #[test]
    fn path_bounds_cover_lines_and_arcs() {
        let cx = PillCx::new(1.0);
        let (l, t, r, b) = cx
            .path_bounds("M0,12 A12,12 0 1 0 24,12 A12,12 0 1 0 0,12 Z")
            .unwrap_or_default();
        assert!(
            l.abs() < 0.05 && t.abs() < 0.05 && (r - 24.0).abs() < 0.05 && (b - 24.0).abs() < 0.05
        );
    }

    #[test]
    fn a_transform_moves_and_scales_the_path() {
        let cx = PillCx::new(1.0);
        let m = Matrix3x2 {
            M11: 2.0,
            M22: 2.0,
            M31: 10.0,
            M32: 20.0,
            ..Matrix3x2::identity()
        };
        let paint = PathPaint {
            fill: Some(Color::WHITE),
            stroke: None,
        };
        cx.path("M0,0 L5,0 L5,5 Z", m, &paint).ok();
        assert_eq!(
            cx.rows()[0].commands.as_str(),
            "M10.000,20.000 L20.000,20.000 L20.000,30.000 Z "
        );
    }

    #[test]
    fn a_scaled_label_measures_wider() {
        use crate::widgets::canvas::text;
        use crate::widgets::pill_layout::{SECONDARY_DIP, scale_dip};
        let cx = PillCx::new(1.0);
        let base = text("Recording", SECONDARY_DIP, crate::theme::ink(), &cx);
        let scaled = text(
            "Recording",
            scale_dip(SECONDARY_DIP, 1.12),
            crate::theme::ink(),
            &cx,
        );
        assert!(
            cx.text_width(&scaled).unwrap_or_default() > cx.text_width(&base).unwrap_or_default()
        );
    }

    #[test]
    fn clipped_text_carries_its_clip() {
        let cx = PillCx::new(1.0);
        let clip = RectF {
            left: 1.0,
            top: 2.0,
            right: 11.0,
            bottom: 12.0,
        };
        cx.clipped(clip, &mut || cx.circle((5.0, 5.0), 1.0, Color::WHITE))
            .ok();
        let rows = cx.rows();
        assert!(rows[0].clip && (rows[0].clip_w - 10.0).abs() < 1e-6);
    }

    #[test]
    fn a_glow_is_densest_in_the_middle_and_stays_inside_its_radius() {
        let rows = glow_rows((10.0, 10.0), 8.0, [255, 0, 0], 1.0);
        assert_eq!(rows.len(), 6);
        assert!((rows[0].w - 16.0).abs() < 1e-4);
        assert!(rows.windows(2).all(|w| w[1].w < w[0].w));
        assert!(rows.last().is_some_and(|r| r.color.alpha() > 0));
    }

    #[test]
    fn the_status_battery_draws_its_percentage_at_the_dpi_scale() {
        use crate::widgets::battery_status::BatteryIndicator;
        use crate::widgets::notch_chrome::NotchSpace;
        use vnotch_core::power::battery::BatterySnapshot;
        let battery = BatterySnapshot {
            has_battery: true,
            percentage: 82,
            ..BatterySnapshot::default()
        };
        let indicator = BatteryIndicator::default();
        indicator.update(&battery);
        let cx = PillCx::new(2.0);
        let space = NotchSpace::for_popup(2.0, 480.0, 147.0);
        indicator.draw(&cx, &space, &battery).ok();
        let rows = cx.rows();
        assert!(rows.iter().any(|r| r.text.as_str() == "82%"));
        // Rows are DIPs: the percentage's right edge sits 106 DIPs from the notch's right edge.
        let label = rows.iter().find(|r| r.text.as_str() == "82%");
        assert!(label.is_some_and(|r| (r.x + r.w - (480.0 - 106.0)).abs() < 1e-3));
    }
}
