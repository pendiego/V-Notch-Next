//! What the Slint Notes page keeps from the notes feature: the text buffer, the notes file and the reminder error
//! messages.

pub(crate) mod buffer;
pub(crate) mod store;

use vnotch_core::reminders::grammar::ParseError;

use crate::i18n;

/// The message for a phrase that did not make a reminder.
#[must_use]
pub fn reminder_error(error: ParseError) -> String {
    let key = match error {
        ParseError::NoTime => "notes.reminderNoTime",
        ParseError::NoText => "notes.reminderNoText",
        ParseError::Past => "notes.reminderPast",
    };
    i18n::tr(key)
}
