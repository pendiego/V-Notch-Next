//! Coding-agent integration: hook payloads from Claude Code and Codex, the request and decision protocol, the
//! answer card's logic, the board of sessions, the discovery file, the loopback HTTP subset, and the hook installer.
//! Pure logic only; the app owns the socket, the window and the UI.

pub mod ask;
pub mod board;
pub mod card;
pub mod endpoint;
pub mod hook;
pub mod http;
pub mod install;
pub mod presence;
