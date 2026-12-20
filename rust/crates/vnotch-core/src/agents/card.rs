//! The ask card's logic: the buttons it shows for each step, how a press advances the answer, and where the buttons and
//! text lines sit. Geometry is in DIPs from the card's top-left corner.

use super::ask::{Answer, Decision};
use super::hook::Question;

/// Side margin of the card content, in DIPs.
pub const SIDE: f64 = 14.0;
/// Height of the header line.
pub const HEADER_HEIGHT: f64 = 16.0;
/// Gap between the header and the first body line.
pub const HEADER_GAP: f64 = 4.0;
/// Height of one body line.
pub const BODY_LINE: f64 = 16.0;
/// Gap between the body and the first button row.
pub const SECTION_GAP: f64 = 8.0;
/// Height of one button row.
pub const ROW_HEIGHT: f64 = 26.0;
/// Gap between two button rows.
pub const ROW_GAP: f64 = 5.0;
/// Gap between two buttons in one row.
pub const COLUMN_GAP: f64 = 6.0;
/// Space under the last row.
pub const BOTTOM: f64 = 12.0;
/// Body font size, in DIPs.
pub const BODY_FONT: f64 = 12.5;
/// Average glyph width in em, used to fit text into a width.
pub const CHAR_EM: f64 = 0.56;

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Grant the permission.
    Allow,
    /// Refuse the permission.
    Deny,
    /// Leave the request to the agent's terminal.
    Terminal,
    /// Choose option `index` of the current question.
    Pick(usize),
    /// Confirm the chosen options of a multi-select question.
    Submit,
}

/// How a button is coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The affirmative button.
    Accent,
    /// The refusing button.
    Danger,
    /// Any other button.
    Plain,
}

/// A button shown on the card at this step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    /// What pressing it does.
    pub action: Action,
    /// Its colour.
    pub tone: Tone,
    /// Whether it is chosen (multi-select options).
    pub selected: bool,
    /// The button row it sits in, from the top.
    pub row: usize,
}

/// Outcome of a press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The card stays; the next step is shown.
    Continue,
    /// The request is answered; send this decision.
    Send(Decision),
}

/// Rectangle in card coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub w: f64,
    /// Height.
    pub h: f64,
}

impl Rect {
    /// Whether `point` lies inside the rectangle (edges included at the top and left).
    #[must_use]
    pub fn contains(&self, point: (f64, f64)) -> bool {
        point.0 >= self.x
            && point.0 <= self.x + self.w
            && point.1 >= self.y
            && point.1 <= self.y + self.h
    }
}

/// Answering progress of one request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    questions: Vec<Question>,
    step: usize,
    picked: Vec<usize>,
    answers: Vec<Answer>,
}

impl Progress {
    /// Starts answering `questions`; none means a permission request.
    #[must_use]
    pub const fn new(questions: Vec<Question>) -> Self {
        Self {
            questions,
            step: 0,
            picked: Vec::new(),
            answers: Vec::new(),
        }
    }

    /// Whether the request is a permission (no questions).
    #[must_use]
    pub fn is_permission(&self) -> bool {
        self.questions.is_empty()
    }

    /// The question on screen, when the request asks questions and has not been answered yet.
    #[must_use]
    pub fn current(&self) -> Option<&Question> {
        self.questions.get(self.step)
    }

    /// Zero-based index of the question on screen.
    #[must_use]
    pub const fn step(&self) -> usize {
        self.step
    }

    /// Number of questions in the request.
    #[must_use]
    pub const fn total(&self) -> usize {
        self.questions.len()
    }

    /// The buttons to show at this step, grouped in rows from the top.
    #[must_use]
    pub fn controls(&self) -> Vec<Control> {
        if self.is_permission() {
            return vec![
                control(Action::Allow, Tone::Accent, false, 0),
                control(Action::Deny, Tone::Danger, false, 0),
                control(Action::Terminal, Tone::Plain, false, 1),
            ];
        }
        let Some(question) = self.current() else {
            return Vec::new();
        };
        let mut out: Vec<Control> = question
            .options
            .iter()
            .enumerate()
            .map(|(i, _)| {
                let selected = self.picked.contains(&i);
                control(Action::Pick(i), Tone::Plain, selected, i)
            })
            .collect();
        let mut row = out.len();
        if question.multi_select {
            out.push(control(Action::Submit, Tone::Accent, false, row));
            row += 1;
        }
        out.push(control(Action::Terminal, Tone::Plain, false, row));
        out
    }

    /// Applies a press. Returns whether the request is now answered, and with what.
    pub fn apply(&mut self, action: Action) -> Outcome {
        if self.is_permission() {
            return match action {
                Action::Allow => Outcome::Send(Decision::Allow),
                Action::Deny => Outcome::Send(Decision::Deny),
                Action::Terminal => Outcome::Send(Decision::Fallback),
                Action::Pick(_) | Action::Submit => Outcome::Continue,
            };
        }
        match action {
            Action::Terminal => Outcome::Send(Decision::Fallback),
            Action::Pick(index) => self.pick(index),
            Action::Submit => self.submit(),
            Action::Allow | Action::Deny => Outcome::Continue,
        }
    }

    fn pick(&mut self, index: usize) -> Outcome {
        let Some(question) = self.current().cloned() else {
            return Outcome::Continue;
        };
        let Some(option) = question.options.get(index) else {
            return Outcome::Continue;
        };
        if question.multi_select {
            if let Some(at) = self.picked.iter().position(|&i| i == index) {
                self.picked.remove(at);
            } else {
                self.picked.push(index);
            }
            return Outcome::Continue;
        }
        self.answers.push(Answer {
            question: question.question,
            labels: vec![option.label.clone()],
        });
        self.advance()
    }

    fn submit(&mut self) -> Outcome {
        let Some(question) = self.current().cloned() else {
            return Outcome::Continue;
        };
        if !question.multi_select || self.picked.is_empty() {
            return Outcome::Continue;
        }
        let mut indices = std::mem::take(&mut self.picked);
        indices.sort_unstable();
        let labels = indices
            .iter()
            .filter_map(|&i| question.options.get(i).map(|o| o.label.clone()))
            .collect();
        self.answers.push(Answer {
            question: question.question,
            labels,
        });
        self.advance()
    }

    fn advance(&mut self) -> Outcome {
        self.step += 1;
        if self.step < self.questions.len() {
            return Outcome::Continue;
        }
        Outcome::Send(Decision::Answers {
            answers: std::mem::take(&mut self.answers),
        })
    }
}

const fn control(action: Action, tone: Tone, selected: bool, row: usize) -> Control {
    Control {
        action,
        tone,
        selected,
        row,
    }
}

/// Where the card's button rows sit: one rectangle per button, row by row, and the card height.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// Rectangles per row, in row order.
    pub rows: Vec<Vec<Rect>>,
    /// Height of the whole card.
    pub height: f64,
}

/// Places `rows` (button counts per row) under `body_lines` text lines, starting at `top`, in a card `width` wide,
/// with its text rows scaled by `text_scale`.
#[must_use]
pub fn place(
    width: f64,
    top: f64,
    body_lines: usize,
    rows: &[usize],
    text_scale: f64,
) -> Placed {
    let inner = width - 2.0 * SIDE;
    let header = HEADER_HEIGHT * text_scale;
    let body_line = BODY_LINE * text_scale;
    let row_height = ROW_HEIGHT * text_scale;
    let mut y = top + header + HEADER_GAP + count(body_lines) * body_line + SECTION_GAP;
    let mut placed = Vec::with_capacity(rows.len());
    for &buttons in rows {
        let n = count(buttons).max(1.0);
        let w = (inner - COLUMN_GAP * (n - 1.0)) / n;
        let row = (0..buttons)
            .map(|i| Rect {
                x: SIDE + count(i) * (w + COLUMN_GAP),
                y,
                w,
                h: row_height,
            })
            .collect();
        placed.push(row);
        y += row_height + ROW_GAP;
    }
    let content_bottom = if rows.is_empty() { y } else { y - ROW_GAP };
    Placed {
        rows: placed,
        height: content_bottom + BOTTOM,
    }
}

/// Number of characters that fit in `width` DIPs at the body font size scaled by `text_scale`.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a text width over a glyph width is a small positive count"
)]
pub fn chars_in(width: f64, text_scale: f64) -> usize {
    let per_char = BODY_FONT * text_scale * CHAR_EM;
    (width / per_char).floor().max(1.0) as usize
}

/// Cuts `text` into at most `max_lines` lines of `max_chars` characters, breaking at spaces where it can. The last
/// line ends with an ellipsis when the text does not fit.
#[must_use]
pub fn wrap(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let chars: Vec<char> = super::hook::collapse_whitespace(text).chars().collect();
    let max_chars = max_chars.max(1);
    let mut lines = Vec::new();
    let mut rest: &[char] = &chars;
    while !rest.is_empty() && lines.len() < max_lines {
        if rest.len() <= max_chars {
            lines.push(rest.iter().collect());
            break;
        }
        if lines.len() + 1 == max_lines {
            let kept: String = rest.iter().take(max_chars.saturating_sub(1)).collect();
            lines.push(format!("{kept}\u{2026}"));
            break;
        }
        let cut = rest[..=max_chars]
            .iter()
            .rposition(|c| *c == ' ')
            .filter(|&i| i > 0)
            .unwrap_or(max_chars);
        lines.push(rest[..cut].iter().collect::<String>().trim_end().to_owned());
        rest = &rest[cut..];
        while rest.first() == Some(&' ') {
            rest = &rest[1..];
        }
    }
    lines
}

/// `usize` to `f64` for layout arithmetic; counts here are far below the exact-integer range.
fn count(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::super::hook::QuestionOption;
    use super::*;

    fn question(text: &str, labels: &[&str], multi: bool) -> Question {
        Question {
            question: text.to_owned(),
            header: String::new(),
            options: labels
                .iter()
                .map(|l| QuestionOption {
                    label: (*l).to_owned(),
                    description: String::new(),
                })
                .collect(),
            multi_select: multi,
        }
    }

    #[test]
    fn permission_allow_deny_and_terminal() {
        let mut p = Progress::new(Vec::new());
        assert_eq!(p.controls().len(), 3);
        assert_eq!(p.apply(Action::Deny), Outcome::Send(Decision::Deny));
        let mut p = Progress::new(Vec::new());
        assert_eq!(p.apply(Action::Terminal), Outcome::Send(Decision::Fallback));
        let mut p = Progress::new(Vec::new());
        assert_eq!(p.apply(Action::Pick(0)), Outcome::Continue);
    }

    #[test]
    fn single_select_answers_each_question_in_turn() {
        let mut p = Progress::new(vec![
            question("A?", &["x", "y"], false),
            question("B?", &["z"], false),
        ]);
        assert_eq!(p.apply(Action::Pick(1)), Outcome::Continue);
        assert_eq!(p.step(), 1);
        assert_eq!(
            p.apply(Action::Pick(0)),
            Outcome::Send(Decision::Answers {
                answers: vec![
                    Answer {
                        question: "A?".to_owned(),
                        labels: vec!["y".to_owned()]
                    },
                    Answer {
                        question: "B?".to_owned(),
                        labels: vec!["z".to_owned()]
                    },
                ],
            })
        );
    }

    #[test]
    fn multi_select_toggles_then_submits_sorted() {
        let mut p = Progress::new(vec![question("M?", &["a", "b", "c"], true)]);
        assert_eq!(p.apply(Action::Submit), Outcome::Continue);
        p.apply(Action::Pick(2));
        p.apply(Action::Pick(0));
        p.apply(Action::Pick(2));
        p.apply(Action::Pick(1));
        let submitted = p.apply(Action::Submit);
        assert_eq!(
            submitted,
            Outcome::Send(Decision::Answers {
                answers: vec![Answer {
                    question: "M?".to_owned(),
                    labels: vec!["a".to_owned(), "b".to_owned()],
                }],
            })
        );
    }

    #[test]
    fn multi_select_controls_mark_selection_and_submit_row() {
        let mut p = Progress::new(vec![question("M?", &["a", "b"], true)]);
        p.apply(Action::Pick(1));
        let controls = p.controls();
        assert!(
            controls
                .iter()
                .any(|c| c.action == Action::Pick(1) && c.selected)
        );
        assert!(
            controls
                .iter()
                .any(|c| c.action == Action::Submit && c.row == 2)
        );
        assert_eq!(controls.last().map(|c| c.action), Some(Action::Terminal));
    }

    #[test]
    fn place_stacks_rows_under_body() {
        let placed = place(380.0, 10.0, 2, &[2, 1], 1.0);
        let first = placed.rows[0][0];
        assert!((first.x - SIDE).abs() < 1e-9);
        assert!((first.y - (10.0 + 16.0 + 4.0 + 32.0 + 8.0)).abs() < 1e-9);
        let second_row_y = placed.rows[1][0].y;
        assert!((second_row_y - (first.y + ROW_HEIGHT + ROW_GAP)).abs() < 1e-9);
        let expected_height = second_row_y + ROW_HEIGHT + BOTTOM;
        assert!((placed.height - expected_height).abs() < 1e-9);
        let right_edge = placed.rows[0][1].x + placed.rows[0][1].w;
        assert!((right_edge - (380.0 - SIDE)).abs() < 1e-9);
    }

    #[test]
    fn wrap_breaks_at_spaces_and_ellipsizes_last_line() {
        let lines = wrap("one two three four five six", 9, 2);
        assert_eq!(
            lines,
            vec!["one two".to_owned(), "three fo\u{2026}".to_owned()]
        );
        assert_eq!(wrap("short", 20, 2), vec!["short".to_owned()]);
        assert_eq!(wrap("   ", 10, 2), Vec::<String>::new());
    }

    #[test]
    fn wrap_hard_cuts_a_long_word() {
        let lines = wrap("abcdefghijkl", 5, 2);
        assert_eq!(lines, vec!["abcde".to_owned(), "fghi\u{2026}".to_owned()]);
    }

    #[test]
    fn rect_contains_is_inclusive() {
        let r = Rect {
            x: 1.0,
            y: 2.0,
            w: 3.0,
            h: 4.0,
        };
        assert!(r.contains((1.0, 2.0)));
        assert!(r.contains((4.0, 6.0)));
        assert!(!r.contains((4.5, 3.0)));
    }
}
