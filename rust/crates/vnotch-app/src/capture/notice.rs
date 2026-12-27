//! The banner cards that capture results queue for the notch: worker threads post them, the notch takes them on
//! its next banner tick, and each one shows through the same banner as system notifications.

use std::sync::{Mutex, PoisonError};

use crate::banner::{AppNotice, CardAction};

/// Name the cards carry as their sending app; the banner draws its initials as the avatar.
const APP_NAME: &str = vnotch_core::branding::DISPLAY_NAME;

/// Notices posted and not yet shown, oldest first.
static QUEUE: Mutex<Vec<AppNotice>> = Mutex::new(Vec::new());

/// One result to show: a title, a body line and the action a click performs.
pub struct Toast {
    /// Title line.
    pub title: String,
    /// Body line; empty for none.
    pub body: String,
    /// What a click does besides dismissing the card.
    pub action: Option<CardAction>,
}

impl Toast {
    /// A card without a click action.
    #[must_use]
    pub const fn new(title: String, body: String) -> Self {
        Self {
            title,
            body,
            action: None,
        }
    }

    /// The same card, with `action` on click.
    #[must_use]
    pub fn with_action(self, action: CardAction) -> Self {
        Self {
            action: Some(action),
            ..self
        }
    }
}

/// Queues `toast` for the notch to show.
pub fn post(toast: Toast) {
    QUEUE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(AppNotice {
            app_id: String::new(),
            app_name: APP_NAME.to_owned(),
            title: toast.title,
            body: toast.body,
            logo: None,
            action: toast.action,
        });
    crate::notch::wake();
}

/// The queued cards, oldest first; they are removed from the queue.
#[must_use]
pub fn take() -> Vec<AppNotice> {
    std::mem::take(&mut *QUEUE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// `text` cut to at most `max` characters of its first line, with an ellipsis when it was cut.
#[must_use]
pub fn preview(text: &str, max: usize) -> String {
    let first = text.trim().lines().next().unwrap_or("");
    if first.chars().count() <= max {
        return first.to_owned();
    }
    let kept: String = first.chars().take(max).collect();
    format!("{}…", kept.trim_end())
}

#[cfg(test)]
mod tests {
    use super::preview;

    #[test]
    fn preview_keeps_the_first_line_only() {
        assert_eq!(preview("  one\ntwo ", 80), "one");
        assert_eq!(preview("", 80), "");
    }

    #[test]
    fn preview_cuts_on_characters_not_bytes() {
        assert_eq!(preview("ação longa", 5), "ação…");
        assert_eq!(preview("abcdef", 6), "abcdef");
    }
}
