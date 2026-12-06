//! Requests that wait for a decision in the notch, the decisions the user gives, and the hook output each agent reads.
//!
//! Output shapes:
//! - Claude Code `PermissionRequest`: `hookSpecificOutput.decision.behavior` = `allow` | `deny` (with `message`).
//! - Claude Code `PreToolUse` on `AskUserQuestion`: `permissionDecision` = `allow` with `updatedInput` holding the
//!   original `questions` plus an `answers` object that maps each question text to its chosen label(s).
//! - Codex `PermissionRequest`: `hookSpecificOutput.decision.behavior` = `allow` | `deny` (with `message`).
//!
//! A `Fallback` decision prints nothing, so the agent asks in its own terminal.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::hook::{Agent, Envelope, Event, HookCall, Question, project_name};

/// Refusal text Codex and Claude Code show the agent for a denied permission.
pub const DENY_MESSAGE: &str = "Denied from the notch.";

/// The labels chosen for one question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// The question text.
    pub question: String,
    /// The chosen option labels: one for single select, one or more for multi select.
    pub labels: Vec<String>,
}

/// What the user decided in the notch. Travels from the app to the hook helper as JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Decision {
    /// Grant the permission.
    Allow,
    /// Refuse the permission.
    Deny,
    /// Answer every question of an `AskUserQuestion` call.
    Answers {
        /// One answer per question, in order.
        answers: Vec<Answer>,
    },
    /// No decision: the agent asks in its own terminal.
    Fallback,
}

/// An open request that waits for a decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskRequest {
    /// Unique id of this request within the app run.
    pub id: u64,
    /// The agent asking.
    pub agent: Agent,
    /// The agent's session id.
    pub session_id: String,
    /// Project name, from the working directory.
    pub project: String,
    /// Tool name; empty for a question.
    pub tool: String,
    /// Short description of the tool call.
    pub detail: String,
    /// The questions; empty for a permission request.
    pub questions: Vec<Question>,
}

impl AskRequest {
    /// Builds the request from the envelope the helper sent.
    #[must_use]
    pub fn from_envelope(id: u64, env: Envelope) -> Self {
        Self {
            id,
            agent: env.agent,
            project: project_name(&env.cwd),
            session_id: env.session_id,
            tool: env.tool,
            detail: env.detail,
            questions: env.questions,
        }
    }

    /// Whether the request asks questions rather than a permission.
    #[must_use]
    pub fn is_question(&self) -> bool {
        !self.questions.is_empty()
    }
}

/// The hook output the agent reads for `decision`, as compact JSON. `None` prints nothing (no decision).
#[must_use]
pub fn hook_output(call: &HookCall, decision: &Decision) -> Option<String> {
    let value = match (call.event, decision) {
        (Event::PermissionRequest, Decision::Allow) => permission(&json!({ "behavior": "allow" })),
        (Event::PermissionRequest, Decision::Deny) => {
            permission(&json!({ "behavior": "deny", "message": DENY_MESSAGE }))
        }
        (Event::PreToolUse, Decision::Answers { answers }) => ask_answers(call, answers)?,
        _ => return None,
    };
    serde_json::to_string(&value).ok()
}

fn permission(decision: &Value) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PermissionRequest",
            "decision": decision,
        }
    })
}

/// The `AskUserQuestion` answer: the original input echoed back with `answers` added, allowed without a prompt.
fn ask_answers(call: &HookCall, answers: &[Answer]) -> Option<Value> {
    if !answers_match(&call.questions, answers) {
        return None;
    }
    let map: Map<String, Value> = answers
        .iter()
        .map(|a| (a.question.clone(), Value::String(a.labels.join(", "))))
        .collect();
    let mut input = call.tool_input.as_object()?.clone();
    input.insert("answers".to_owned(), Value::Object(map));
    Some(json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "allow",
            "updatedInput": Value::Object(input),
        }
    }))
}

/// Every question has exactly one answer, and each chosen label is one of its options (several only when multi
/// select allows it).
fn answers_match(questions: &[Question], answers: &[Answer]) -> bool {
    questions.len() == answers.len()
        && questions.iter().all(|q| {
            answers
                .iter()
                .find(|a| a.question == q.question)
                .is_some_and(|a| {
                    !a.labels.is_empty()
                        && (q.multi_select || a.labels.len() == 1)
                        && a.labels
                            .iter()
                            .all(|l| q.options.iter().any(|o| &o.label == l))
                })
        })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn ask_call(multi: bool) -> HookCall {
        let raw = json!({
            "session_id": "s",
            "tool_name": "AskUserQuestion",
            "tool_input": {"questions": [{
                "question": "Which framework?",
                "header": "Framework",
                "options": [{"label": "React"}, {"label": "Vue"}],
                "multiSelect": multi
            }]}
        })
        .to_string();
        HookCall::parse(Agent::Claude, Event::PreToolUse, &raw).expect("valid payload")
    }

    fn answer(labels: &[&str]) -> Decision {
        Decision::Answers {
            answers: vec![Answer {
                question: "Which framework?".to_owned(),
                labels: labels.iter().map(|s| (*s).to_owned()).collect(),
            }],
        }
    }

    #[test]
    fn claude_permission_allow_and_deny_shapes() {
        let raw = json!({"tool_name": "Bash", "tool_input": {"command": "ls"}}).to_string();
        let call = HookCall::parse(Agent::Claude, Event::PermissionRequest, &raw).expect("ok");
        let allow: Value =
            serde_json::from_str(&hook_output(&call, &Decision::Allow).expect("output"))
                .expect("json");
        assert_eq!(
            allow,
            json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest",
                "decision": {"behavior": "allow"}}})
        );
        let deny: Value =
            serde_json::from_str(&hook_output(&call, &Decision::Deny).expect("output"))
                .expect("json");
        assert_eq!(deny["hookSpecificOutput"]["decision"]["behavior"], "deny");
        assert_eq!(
            deny["hookSpecificOutput"]["decision"]["message"],
            DENY_MESSAGE
        );
    }

    #[test]
    fn question_answer_echoes_questions_and_adds_answers() {
        let call = ask_call(false);
        let out: Value =
            serde_json::from_str(&hook_output(&call, &answer(&["Vue"])).expect("output"))
                .expect("json");
        let hso = &out["hookSpecificOutput"];
        assert_eq!(hso["hookEventName"], "PreToolUse");
        assert_eq!(hso["permissionDecision"], "allow");
        assert_eq!(hso["updatedInput"]["answers"]["Which framework?"], "Vue");
        assert_eq!(
            hso["updatedInput"]["questions"][0]["question"],
            "Which framework?"
        );
    }

    #[test]
    fn multi_select_joins_labels_with_commas() {
        let call = ask_call(true);
        let out: Value =
            serde_json::from_str(&hook_output(&call, &answer(&["React", "Vue"])).expect("output"))
                .expect("json");
        assert_eq!(
            out["hookSpecificOutput"]["updatedInput"]["answers"]["Which framework?"],
            "React, Vue"
        );
    }

    #[test]
    fn invalid_answers_print_nothing() {
        let single = ask_call(false);
        assert!(hook_output(&single, &answer(&["Svelte"])).is_none());
        assert!(hook_output(&single, &answer(&["React", "Vue"])).is_none());
        assert!(hook_output(&single, &Decision::Allow).is_none());
        assert!(hook_output(&single, &Decision::Fallback).is_none());
        assert!(hook_output(&single, &Decision::Answers { answers: vec![] }).is_none());
    }

    #[test]
    fn decision_wire_format_round_trips() {
        let wire = serde_json::to_string(&answer(&["React"])).expect("ser");
        assert_eq!(
            wire,
            r#"{"kind":"answers","answers":[{"question":"Which framework?","labels":["React"]}]}"#
        );
        let back: Decision = serde_json::from_str(r#"{"kind":"fallback"}"#).expect("de");
        assert_eq!(back, Decision::Fallback);
        let allow: Decision = serde_json::from_str(r#"{"kind":"allow"}"#).expect("de");
        assert_eq!(allow, Decision::Allow);
    }
}
