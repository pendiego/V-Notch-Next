//! The answer card: which request it shows, the answer progress of that request, and the banner content built from both.
//!
//! The model is the core's [`Progress`]; this module adds the labels (localised here) and the card's geometry in the
//! notch. The card keeps the progress of the request on screen, so each press advances the same answer.

use std::sync::{Mutex, MutexGuard, PoisonError};

use vnotch_core::agents::ask::{AskRequest, Decision};
use vnotch_core::agents::card::{self, Action, Control, Outcome, Progress, SIDE, chars_in};
use vnotch_core::agents::hook::Question;

use super::hub;
use crate::banner::{AgentButton, AgentCard, Geometry, Shape};
use crate::i18n;

/// Narrowest card, in DIPs (the same floor as the quota card).
const CARD_MIN_WIDTH: f64 = 380.0;
/// Corner radius of the card in Dynamic Island mode.
const ISLAND_RADIUS: f64 = 22.0;
/// Lines the body may take.
const BODY_MAX_LINES: usize = 2;

struct Shown {
    id: u64,
    progress: Progress,
}

static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

fn shown() -> MutexGuard<'static, Option<Shown>> {
    SHOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The card for the request at the front of the queue, or `None` when none waits. Starts a fresh answer progress when
/// the front request changed.
#[must_use]
pub fn front(geometry: &Geometry) -> Option<AgentCard> {
    let request = hub::front()?;
    let mut shown = shown();
    if shown.as_ref().is_none_or(|s| s.id != request.id) {
        *shown = Some(Shown {
            id: request.id,
            progress: Progress::new(request.questions.clone()),
        });
    }
    let progress = &shown.as_ref()?.progress;
    Some(build(&request, progress, geometry))
}

/// Applies a press to request `id`. Returns the decision to send once the request is answered.
#[must_use]
pub fn press(id: u64, action: Action) -> Option<Decision> {
    let mut shown = shown();
    let current = shown.as_mut().filter(|s| s.id == id)?;
    match current.progress.apply(action) {
        Outcome::Continue => None,
        Outcome::Send(decision) => Some(decision),
    }
}

fn build(request: &AskRequest, progress: &Progress, geometry: &Geometry) -> AgentCard {
    let width = CARD_MIN_WIDTH.max(geometry.collapsed_width);
    let content_top = if geometry.dynamic_island {
        8.0
    } else {
        (geometry.collapsed_height - 6.0).max(14.0)
    };
    let look = crate::theme::look();
    let text_scale = f64::from(look.text_scale);
    let body = body_lines(request, progress, width, text_scale);
    let controls = progress.controls();
    let rows = row_counts(&controls);
    let placed = card::place(width, content_top, body.len(), &rows, text_scale);
    let buttons = place_buttons(&controls, &placed, progress);
    let radius = if geometry.dynamic_island {
        ISLAND_RADIUS
    } else {
        geometry.radius_collapsed
    };
    AgentCard {
        ask_id: request.id,
        header: header(request),
        body,
        buttons,
        shape: Shape {
            width,
            height: placed.height,
            radius: (radius * f64::from(look.radius_scale)).min(placed.height / 2.0),
            content_top,
        },
    }
}

/// The buttons of the step, each with the rectangle of its slot in its row.
fn place_buttons(
    controls: &[Control],
    placed: &card::Placed,
    progress: &Progress,
) -> Vec<AgentButton> {
    let mut next_column = vec![0usize; placed.rows.len()];
    controls
        .iter()
        .filter_map(|control| {
            let column = next_column.get_mut(control.row)?;
            let rect = *placed.rows.get(control.row)?.get(*column)?;
            *column += 1;
            Some(button(control, progress, rect))
        })
        .collect()
}

fn header(request: &AskRequest) -> String {
    if request.project.is_empty() {
        request.agent.label().to_owned()
    } else {
        format!("{} \u{b7} {}", request.agent.label(), request.project)
    }
}

/// The text under the header: the question with its place among the questions, or the tool and its detail.
fn body_lines(
    request: &AskRequest,
    progress: &Progress,
    width: f64,
    text_scale: f64,
) -> Vec<String> {
    let text = if request.is_question() {
        let Some(question) = progress.current() else {
            return Vec::new();
        };
        question_text(question, progress, request.questions.len())
    } else if request.tool.is_empty() {
        request.detail.clone()
    } else {
        format!("{}: {}", request.tool, request.detail)
    };
    let inner = width - 2.0 * SIDE;
    card::wrap(&text, chars_in(inner, text_scale), BODY_MAX_LINES)
}

fn question_text(question: &Question, progress: &Progress, total: usize) -> String {
    if total > 1 {
        format!("{}/{}  {}", progress.step() + 1, total, question.question)
    } else {
        question.question.clone()
    }
}

fn row_counts(controls: &[Control]) -> Vec<usize> {
    let mut rows: Vec<usize> = Vec::new();
    for control in controls {
        if control.row >= rows.len() {
            rows.resize(control.row + 1, 0);
        }
        if let Some(count) = rows.get_mut(control.row) {
            *count += 1;
        }
    }
    rows
}

fn button(control: &Control, progress: &Progress, rect: card::Rect) -> AgentButton {
    AgentButton {
        action: control.action,
        label: label(control.action, progress),
        rect,
        tone: control.tone,
        selected: control.selected,
    }
}

fn label(action: Action, progress: &Progress) -> String {
    match action {
        Action::Allow => i18n::tr("agents.allow"),
        Action::Deny => i18n::tr("agents.deny"),
        Action::Terminal => i18n::tr("agents.terminal"),
        Action::Submit => i18n::tr("agents.submit"),
        Action::Pick(index) => {
            let option = progress
                .current()
                .and_then(|q| q.options.get(index))
                .map_or_else(String::new, |o| o.label.clone());
            format!("{}  {option}", index + 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use vnotch_core::agents::hook::{Agent, QuestionOption};

    use super::*;

    fn permission_request(id: u64) -> AskRequest {
        AskRequest {
            id,
            agent: Agent::Claude,
            session_id: "card-test".to_owned(),
            project: "demo".to_owned(),
            tool: "Bash".to_owned(),
            detail: "git status".to_owned(),
            questions: Vec::new(),
        }
    }

    fn geometry() -> Geometry {
        Geometry {
            collapsed_width: 200.0,
            collapsed_height: 32.0,
            radius_collapsed: 16.0,
            expanded_radius: 34.0,
            dynamic_island: false,
        }
    }

    #[test]
    fn permission_card_has_allow_deny_and_terminal() {
        let request = permission_request(1);
        let progress = Progress::new(Vec::new());
        let card = build(&request, &progress, &geometry());
        let labels: Vec<&str> = card.buttons.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(labels.len(), 3);
        assert_eq!(card.buttons[0].action, Action::Allow);
        assert_eq!(card.buttons[1].action, Action::Deny);
        assert!(card.body[0].starts_with("Bash: git status"));
        assert!(card.shape.height > 0.0);
        assert!(card.buttons[0].rect.x < card.buttons[1].rect.x);
    }

    #[test]
    fn question_card_numbers_options_and_shows_step() {
        let question = Question {
            question: "Pick one".to_owned(),
            header: String::new(),
            options: ["a", "b"]
                .iter()
                .map(|l| QuestionOption {
                    label: (*l).to_owned(),
                    description: String::new(),
                })
                .collect(),
            multi_select: false,
        };
        let request = AskRequest {
            id: 2,
            agent: Agent::Claude,
            session_id: "card-q".to_owned(),
            project: String::new(),
            tool: String::new(),
            detail: String::new(),
            questions: vec![question.clone(), question],
        };
        let progress = Progress::new(request.questions.clone());
        let card = build(&request, &progress, &geometry());
        assert_eq!(card.header, "Claude Code");
        assert!(card.body[0].starts_with("1/2"));
        assert_eq!(card.buttons[0].label, "1  a");
        assert_eq!(card.buttons[1].label, "2  b");
        assert!(card.buttons.iter().all(|b| b.action != Action::Allow));
    }
}
