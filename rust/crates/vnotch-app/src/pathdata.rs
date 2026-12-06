//! Parser for XAML/SVG path-data strings (`M8 0L0 6V8H1Z`), independent of any graphics API.

/// One absolute path segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seg {
    /// Starts a new figure at `(x, y)`.
    Move(f32, f32),
    /// Straight line to `(x, y)`.
    Line(f32, f32),
    /// Cubic Bezier through two controls to `(x, y)`.
    Cubic([f32; 2], [f32; 2], [f32; 2]),
    /// Elliptical arc to `(x, y)`.
    Arc(Arc),
    /// Closes the current figure.
    Close,
}

/// Elliptical arc in endpoint form (SVG `A`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arc {
    /// X radius.
    pub rx: f32,
    /// Y radius.
    pub ry: f32,
    /// Rotation of the ellipse in degrees.
    pub rotation: f32,
    /// Use the larger of the two arcs.
    pub large: bool,
    /// Sweep clockwise (positive angle direction).
    pub sweep: bool,
    /// End point.
    pub to: [f32; 2],
}

/// Parsed path: segments plus the even-odd/non-zero fill rule.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    /// Absolute segments in drawing order.
    pub segs: Vec<Seg>,
    /// `true` for non-zero winding (`F1`), `false` for even-odd (`F0`, the default).
    pub non_zero: bool,
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn skip_separators(&mut self) {
        while self
            .bytes
            .get(self.pos)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b',')
        {
            self.pos += 1;
        }
    }

    fn peek_command(&mut self) -> Option<u8> {
        self.skip_separators();
        self.bytes
            .get(self.pos)
            .copied()
            .filter(u8::is_ascii_alphabetic)
    }

    fn at_number(&mut self) -> bool {
        self.skip_separators();
        self.bytes
            .get(self.pos)
            .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.'))
    }

    fn number(&mut self) -> Option<f32> {
        self.skip_separators();
        let start = self.pos;
        if matches!(self.bytes.get(self.pos), Some(b'-' | b'+')) {
            self.pos += 1;
        }
        let mut seen_dot = false;
        while let Some(&b) = self.bytes.get(self.pos) {
            match b {
                b'0'..=b'9' => self.pos += 1,
                b'.' if !seen_dot => {
                    seen_dot = true;
                    self.pos += 1;
                }
                _ => break,
            }
        }
        if matches!(self.bytes.get(self.pos), Some(b'e' | b'E'))
            && self
                .bytes
                .get(self.pos + 1)
                .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+'))
        {
            self.pos += 2;
            while self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                self.pos += 1;
            }
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()?
            .parse()
            .ok()
    }

    /// Arc flags are a single `0` or `1` and may be glued to the next number.
    fn flag(&mut self) -> Option<bool> {
        self.skip_separators();
        let b = *self.bytes.get(self.pos)?;
        self.pos += 1;
        match b {
            b'0' => Some(false),
            b'1' => Some(true),
            _ => None,
        }
    }

    fn numbers<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for slot in &mut out {
            *slot = self.number()?;
        }
        Some(out)
    }
}

struct Pen {
    cur: [f32; 2],
    start: [f32; 2],
    last_cubic_ctrl: Option<[f32; 2]>,
    last_quad_ctrl: Option<[f32; 2]>,
}

fn reflect(ctrl: Option<[f32; 2]>, cur: [f32; 2]) -> [f32; 2] {
    ctrl.map_or(cur, |c| [2.0 * cur[0] - c[0], 2.0 * cur[1] - c[1]])
}

fn quad_to_cubic(from: [f32; 2], c: [f32; 2], to: [f32; 2]) -> Seg {
    let third = |a: f32, b: f32| a + 2.0 / 3.0 * (b - a);
    Seg::Cubic(
        [third(from[0], c[0]), third(from[1], c[1])],
        [third(to[0], c[0]), third(to[1], c[1])],
        to,
    )
}

fn offset(relative: bool, base: [f32; 2], p: [f32; 2]) -> [f32; 2] {
    if relative {
        [base[0] + p[0], base[1] + p[1]]
    } else {
        p
    }
}

type Parsed = (Seg, Option<[f32; 2]>, Option<[f32; 2]>);

fn parse_straight(cmd: u8, reader: &mut Reader<'_>, pen: &mut Pen) -> Option<Parsed> {
    let rel = cmd.is_ascii_lowercase();
    let base = pen.cur;
    let seg = match cmd.to_ascii_uppercase() {
        b'M' => {
            let end = offset(rel, base, reader.numbers::<2>()?);
            pen.start = end;
            Seg::Move(end[0], end[1])
        }
        b'L' => {
            let end = offset(rel, base, reader.numbers::<2>()?);
            Seg::Line(end[0], end[1])
        }
        b'H' => {
            let value = reader.number()?;
            Seg::Line(if rel { base[0] + value } else { value }, base[1])
        }
        b'V' => {
            let value = reader.number()?;
            Seg::Line(base[0], if rel { base[1] + value } else { value })
        }
        _ => return None,
    };
    Some((seg, None, None))
}

fn parse_arc(reader: &mut Reader<'_>, rel: bool, base: [f32; 2]) -> Option<Arc> {
    let [rx, ry, rotation] = reader.numbers::<3>()?;
    let (large, sweep) = (reader.flag()?, reader.flag()?);
    let end = offset(rel, base, reader.numbers::<2>()?);
    Some(Arc {
        rx,
        ry,
        rotation,
        large,
        sweep,
        to: end,
    })
}

fn parse_curve(cmd: u8, reader: &mut Reader<'_>, pen: &Pen) -> Option<Parsed> {
    let rel = cmd.is_ascii_lowercase();
    let base = pen.cur;
    let point = |reader: &mut Reader<'_>| reader.numbers::<2>().map(|p| offset(rel, base, p));
    Some(match cmd.to_ascii_uppercase() {
        b'C' => {
            let (ctrl1, ctrl2, end) = (point(reader)?, point(reader)?, point(reader)?);
            (Seg::Cubic(ctrl1, ctrl2, end), Some(ctrl2), None)
        }
        b'S' => {
            let ctrl1 = reflect(pen.last_cubic_ctrl, base);
            let (ctrl2, end) = (point(reader)?, point(reader)?);
            (Seg::Cubic(ctrl1, ctrl2, end), Some(ctrl2), None)
        }
        b'Q' => {
            let (ctrl, end) = (point(reader)?, point(reader)?);
            (quad_to_cubic(base, ctrl, end), None, Some(ctrl))
        }
        b'T' => {
            let ctrl = reflect(pen.last_quad_ctrl, base);
            let end = point(reader)?;
            (quad_to_cubic(base, ctrl, end), None, Some(ctrl))
        }
        b'A' => (Seg::Arc(parse_arc(reader, rel, base)?), None, None),
        _ => return None,
    })
}

fn parse_args(cmd: u8, reader: &mut Reader<'_>, pen: &mut Pen) -> Option<Seg> {
    let (seg, cubic, quad) = match cmd.to_ascii_uppercase() {
        b'M' | b'L' | b'H' | b'V' => parse_straight(cmd, reader, pen)?,
        _ => parse_curve(cmd, reader, pen)?,
    };
    pen.last_cubic_ctrl = cubic;
    pen.last_quad_ctrl = quad;
    Some(seg)
}

fn end_point(seg: Seg, fallback: [f32; 2]) -> [f32; 2] {
    match seg {
        Seg::Move(x, y) | Seg::Line(x, y) => [x, y],
        Seg::Cubic(_, _, p) => p,
        Seg::Arc(a) => a.to,
        Seg::Close => fallback,
    }
}

/// Reads every command until the input ends; an implicit repeat after a move becomes lines.
fn parse_commands(reader: &mut Reader<'_>) -> Option<Vec<Seg>> {
    let mut pen = Pen {
        cur: [0.0; 2],
        start: [0.0; 2],
        last_cubic_ctrl: None,
        last_quad_ctrl: None,
    };
    let mut segs = Vec::new();
    while let Some(cmd) = reader.peek_command() {
        reader.pos += 1;
        if matches!(cmd, b'Z' | b'z') {
            segs.push(Seg::Close);
            pen.cur = pen.start;
            pen.last_cubic_ctrl = None;
            pen.last_quad_ctrl = None;
            continue;
        }
        let mut current = cmd;
        loop {
            let seg = parse_args(current, reader, &mut pen)?;
            pen.cur = end_point(seg, pen.cur);
            segs.push(seg);
            if !reader.at_number() {
                break;
            }
            current = match current {
                b'M' => b'L',
                b'm' => b'l',
                other => other,
            };
        }
    }
    Some(segs)
}

/// Parses `data`; returns `None` for malformed input.
#[must_use]
pub fn parse(data: &str) -> Option<Path> {
    let mut reader = Reader {
        bytes: data.as_bytes(),
        pos: 0,
    };
    let mut non_zero = false;
    reader.skip_separators();
    if reader
        .bytes
        .get(reader.pos)
        .is_some_and(|b| matches!(b, b'F' | b'f'))
    {
        non_zero = reader.bytes.get(reader.pos + 1) == Some(&b'1');
        reader.pos += 2;
    }
    Some(Path {
        segs: parse_commands(&mut reader)?,
        non_zero,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_icon_with_hole_parses_two_figures() {
        let p = parse("M8 0L0 6V8H1V15H4V10H7V15H15V8H16V6L14 4.5V1H11V2.25L8 0ZM9 10H12V13H9V10Z")
            .unwrap();
        assert_eq!(
            p.segs.iter().filter(|s| matches!(s, Seg::Move(..))).count(),
            2
        );
        assert_eq!(p.segs.iter().filter(|s| matches!(s, Seg::Close)).count(), 2);
        assert!(!p.non_zero);
    }

    #[test]
    fn relative_commands_and_implicit_repeats() {
        let p = parse("m1 1 2 0 0 2z").unwrap();
        assert_eq!(
            p.segs,
            vec![
                Seg::Move(1.0, 1.0),
                Seg::Line(3.0, 1.0),
                Seg::Line(3.0, 3.0),
                Seg::Close
            ]
        );
    }

    #[test]
    fn arc_flags_may_be_glued_to_numbers() {
        let p = parse("M0 0a2 2 0 011 1").unwrap();
        let Seg::Arc(a) = p.segs[1] else {
            panic!("expected arc")
        };
        assert!(!a.large && a.sweep);
        assert_eq!(a.to, [1.0, 1.0]);
    }

    #[test]
    fn fill_rule_prefix_and_numbers_without_separators() {
        let p = parse("F1M1-2.5.5-1L-1,0").unwrap();
        assert!(p.non_zero);
        assert_eq!(p.segs[0], Seg::Move(1.0, -2.5));
        assert_eq!(p.segs[1], Seg::Line(0.5, -1.0));
        assert_eq!(p.segs[2], Seg::Line(-1.0, 0.0));
    }

    #[test]
    fn smooth_curve_reflects_previous_control() {
        let p = parse("M0 0C1 0 2 1 2 2S3 4 4 4").unwrap();
        assert_eq!(p.segs[2], Seg::Cubic([2.0, 3.0], [3.0, 4.0], [4.0, 4.0]));
    }

    #[test]
    fn malformed_input_is_rejected() {
        assert!(parse("M1").is_none());
        assert!(parse("X1 2").is_none());
    }
}
