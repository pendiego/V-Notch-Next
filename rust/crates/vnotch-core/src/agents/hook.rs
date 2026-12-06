//! Hook payloads from the coding agents, reduced to the fields the notch uses, and the compact envelope the hook
//! helper forwards to the running app.
//!
//! Field names follow the public hook references: Claude Code (`PreToolUse`, `PermissionRequest`, `Stop`,
//! `SessionEnd`, `UserPromptSubmit`) and Codex (`PermissionRequest`, `Stop`, `SessionEnd`, `UserPromptSubmit`). Unknown
//! fields are ignored.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Tool name Claude Code uses for its multiple-choice question tool.
pub const ASK_TOOL: &str = "AskUserQuestion";
/// Most questions one `AskUserQuestion` call may carry; more are not answered in the notch.
pub const MAX_QUESTIONS: usize = 4;
/// Longest detail text the notch keeps from a tool call, in characters.
pub const DETAIL_CHARS: usize = 300;

/// Coding agent that sent a hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    /// Claude Code.
    Claude,
    /// Codex CLI.
    Codex,
}

impl Agent {
    /// Parses the agent name given on the hook command line.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "claude" => Some(Self::Claude),
            "codex" => Some(Self::Codex),
            _ => None,
        }
    }

    /// The name used on the command line and in the wire format.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    /// The product name shown in the notch.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }
}

/// Hook events the notch listens to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    /// A prompt was submitted: the agent starts working.
    UserPromptSubmit,
    /// Before a tool call; registered for `AskUserQuestion` only.
    PreToolUse,
    /// The agent is about to ask for permission to run a tool.
    PermissionRequest,
    /// The agent finished its turn.
    Stop,
    /// The session ended.
    SessionEnd,
}

impl Event {
    /// Parses the event name given on the hook command line.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "UserPromptSubmit" => Some(Self::UserPromptSubmit),
            "PreToolUse" => Some(Self::PreToolUse),
            "PermissionRequest" => Some(Self::PermissionRequest),
            "Stop" => Some(Self::Stop),
            "SessionEnd" => Some(Self::SessionEnd),
            _ => None,
        }
    }
}

/// One option of a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOption {
    /// The text the answer carries.
    pub label: String,
    /// Optional explanation.
    #[serde(default)]
    pub description: String,
}

/// One multiple-choice question of `AskUserQuestion`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// The full question text; it is the key of the answer.
    pub question: String,
    /// Short label of the question.
    #[serde(default)]
    pub header: String,
    /// The options to choose from.
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    /// Whether several options may be chosen.
    #[serde(default, rename = "multiSelect")]
    pub multi_select: bool,
}

/// The compact message the hook helper sends to the running app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    /// The agent.
    pub agent: Agent,
    /// The event.
    pub event: Event,
    /// The agent's session id; empty when the payload has none.
    #[serde(default)]
    pub session_id: String,
    /// Working directory of the session.
    #[serde(default)]
    pub cwd: String,
    /// Tool name; empty for events without a tool.
    #[serde(default)]
    pub tool: String,
    /// Short, single-line description of the tool call.
    #[serde(default)]
    pub detail: String,
    /// Questions of an `AskUserQuestion` call; empty for permissions.
    #[serde(default)]
    pub questions: Vec<Question>,
}

/// A parsed hook call, kept by the helper to build the decision output.
#[derive(Clone, Debug, PartialEq)]
pub struct HookCall {
    /// The agent.
    pub agent: Agent,
    /// The event.
    pub event: Event,
    /// The agent's session id; empty when the payload has none.
    pub session_id: String,
    /// Working directory of the session.
    pub cwd: String,
    /// Tool name; empty for events without a tool.
    pub tool_name: String,
    /// The tool input as the agent sent it; echoed back when answering questions.
    pub tool_input: Value,
    /// Questions of an `AskUserQuestion` call.
    pub questions: Vec<Question>,
}

impl HookCall {
    /// Parses the hook payload read from stdin.
    ///
    /// # Errors
    /// Returns the JSON error when `raw` is not valid JSON.
    pub fn parse(agent: Agent, event: Event, raw: &str) -> Result<Self, String> {
        let root: Value =
            serde_json::from_str(raw).map_err(|e| format!("hook payload is not JSON: {e}"))?;
        let text = |key: &str| {
            root.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let tool_name = text("tool_name");
        let tool_input = root.get("tool_input").cloned().unwrap_or(Value::Null);
        let questions = if tool_name == ASK_TOOL {
            parse_questions(&tool_input)
        } else {
            Vec::new()
        };
        Ok(Self {
            agent,
            event,
            session_id: text("session_id"),
            cwd: text("cwd"),
            tool_name,
            tool_input,
            questions,
        })
    }

    /// Whether this call waits for a decision in the notch: a permission request, or a question the notch can answer.
    #[must_use]
    pub fn wants_decision(&self) -> bool {
        match self.event {
            Event::PermissionRequest => true,
            Event::PreToolUse => !self.questions.is_empty(),
            Event::UserPromptSubmit | Event::Stop | Event::SessionEnd => false,
        }
    }

    /// The envelope the helper sends to the app.
    #[must_use]
    pub fn envelope(&self) -> Envelope {
        Envelope {
            agent: self.agent,
            event: self.event,
            session_id: self.session_id.clone(),
            cwd: self.cwd.clone(),
            tool: self.tool_name.clone(),
            detail: summarize(&self.tool_input),
            questions: self.questions.clone(),
        }
    }
}

fn parse_questions(input: &Value) -> Vec<Question> {
    let parsed = input
        .get("questions")
        .cloned()
        .and_then(|v| serde_json::from_value::<Vec<Question>>(v).ok())
        .unwrap_or_default();
    if parsed.is_empty() || parsed.len() > MAX_QUESTIONS {
        Vec::new()
    } else {
        parsed
    }
}

/// The text the notch shows for a tool call: its command, file or URL, else its description, else its JSON.
#[must_use]
pub fn summarize(input: &Value) -> String {
    let field = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
    };
    let raw = field("command")
        .or_else(|| field("file_path"))
        .or_else(|| field("url"))
        .or_else(|| field("description"))
        .map_or_else(
            || serde_json::to_string(input).unwrap_or_default(),
            str::to_owned,
        );
    clip(&collapse_whitespace(&raw), DETAIL_CHARS)
}

/// The last component of a working directory, for either path separator; empty when there is none.
#[must_use]
pub fn project_name(cwd: &str) -> String {
    cwd.trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Joins runs of whitespace (newlines included) into single spaces.
#[must_use]
pub fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Cuts `text` to at most `max_chars` characters, ending with an ellipsis when it was cut.
#[must_use]
pub fn clip(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{kept}\u{2026}")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ASK: &str = r#"{"session_id":"s1","cwd":"C:\\work\\demo","tool_name":"AskUserQuestion",
        "tool_input":{"questions":[{"question":"Which framework?","header":"Framework",
        "options":[{"label":"React","description":"Components"},{"label":"Vue"}],"multiSelect":false}]}}"#;

    #[test]
    fn ask_question_is_parsed_and_decides() {
        let call = HookCall::parse(Agent::Claude, Event::PreToolUse, ASK).expect("valid payload");
        assert!(call.wants_decision());
        assert_eq!(call.questions.len(), 1);
        assert_eq!(call.questions[0].options[1].label, "Vue");
        assert_eq!(call.session_id, "s1");
    }

    #[test]
    fn other_pre_tool_use_is_not_a_decision() {
        let raw = r#"{"session_id":"s1","tool_name":"Bash","tool_input":{"command":"ls"}}"#;
        let call = HookCall::parse(Agent::Claude, Event::PreToolUse, raw).expect("valid payload");
        assert!(!call.wants_decision());
    }

    #[test]
    fn permission_request_always_decides() {
        let raw = r#"{"session_id":"x","cwd":"/src/app","tool_name":"Bash",
            "tool_input":{"command":"rm  -rf\n build","description":"Clean"}}"#;
        let call =
            HookCall::parse(Agent::Codex, Event::PermissionRequest, raw).expect("valid payload");
        assert!(call.wants_decision());
        let env = call.envelope();
        assert_eq!(env.detail, "rm -rf build");
        assert_eq!(env.tool, "Bash");
        assert_eq!(env.questions, Vec::new());
    }

    #[test]
    fn malformed_payload_is_rejected() {
        assert!(HookCall::parse(Agent::Claude, Event::Stop, "{not json").is_err());
    }

    #[test]
    fn oversized_question_list_is_not_answered() {
        let one = json!({"question": "q", "options": [{"label": "a"}]});
        let questions = vec![one; MAX_QUESTIONS + 1];
        let raw =
            json!({"tool_name": ASK_TOOL, "tool_input": {"questions": questions}}).to_string();
        let call = HookCall::parse(Agent::Claude, Event::PreToolUse, &raw).expect("valid JSON");
        assert!(!call.wants_decision());
    }

    #[test]
    fn project_name_takes_last_component() {
        assert_eq!(project_name(r"C:\work\demo\"), "demo");
        assert_eq!(project_name("/home/me/repo"), "repo");
        assert_eq!(project_name(""), "");
    }

    #[test]
    fn clip_keeps_length_and_adds_ellipsis() {
        assert_eq!(clip("abcdef", 6), "abcdef");
        assert_eq!(clip("abcdef", 4), "abc\u{2026}");
        assert_eq!(clip("äöü", 2), "ä\u{2026}");
    }

    #[test]
    fn summarize_prefers_command_then_path_then_json() {
        assert_eq!(summarize(&json!({"file_path": "a.rs"})), "a.rs");
        assert_eq!(summarize(&json!({"x": 1})), r#"{"x":1}"#);
    }

    #[test]
    fn envelope_round_trips_through_json() {
        let call = HookCall::parse(Agent::Claude, Event::PreToolUse, ASK).expect("valid payload");
        let env = call.envelope();
        let wire = serde_json::to_string(&env).expect("serialize");
        let back: Envelope = serde_json::from_str(&wire).expect("deserialize");
        assert_eq!(back, env);
        assert!(wire.contains("\"event\":\"PreToolUse\""));
    }
}
