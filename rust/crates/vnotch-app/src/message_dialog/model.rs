//! The message box's buttons, answers and keys, and where it opens. Plain values, so the tests run without a window.

/// Width of the message box in DIPs; `MessageDialogWindow.preferred-width` in `ui/dialog/message_dialog.slint`.
pub const WIDTH: f32 = 380.0;

/// Which buttons the box shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buttons {
    Ok,
    YesNo,
}

/// What the user chose. `Dismissed` is Escape, or a box replaced before it was answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Ok,
    Yes,
    No,
    Dismissed,
    /// The box could not be shown; nobody answered.
    Failed,
}

impl Answer {
    /// The answer for closing the window (Alt+F4, taskbar): the same as Escape.
    #[must_use]
    pub const fn from_close() -> Self {
        Self::Dismissed
    }

    /// The answer for a button code the window sends: 1 OK, 2 Yes, 3 No; anything else is a dismissal.
    #[must_use]
    pub const fn from_button(code: i32) -> Self {
        match code {
            1 => Self::Ok,
            2 => Self::Yes,
            3 => Self::No,
            _ => Self::Dismissed,
        }
    }
}

/// The answer a key gives: Escape dismisses, Enter presses the default button (Yes, or OK). `None` for any other code;
/// codes are those of `MessageDialogBridge.key`.
#[must_use]
pub const fn key_answer(buttons: Buttons, code: i32) -> Option<Answer> {
    match code {
        1 => Some(Answer::Dismissed),
        2 => Some(match buttons {
            Buttons::Ok => Answer::Ok,
            Buttons::YesNo => Answer::Yes,
        }),
        _ => None,
    }
}

/// Top-left corner of a `size` window centred in `work` (left, top, right, bottom), in device pixels.
#[must_use]
pub fn centre(work: (i32, i32, i32, i32), (width, height): (i32, i32)) -> (i32, i32) {
    let (left, top, right, bottom) = work;
    (
        left + (right - left - width) / 2,
        top + (bottom - top - height) / 2,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_codes_map_to_answers_and_unknown_codes_dismiss() {
        assert_eq!(Answer::from_button(1), Answer::Ok);
        assert_eq!(Answer::from_button(2), Answer::Yes);
        assert_eq!(Answer::from_button(3), Answer::No);
        assert_eq!(Answer::from_button(0), Answer::Dismissed);
    }

    #[test]
    fn closing_the_window_dismisses_and_is_not_a_failure() {
        assert_eq!(Answer::from_close(), Answer::Dismissed);
        assert_ne!(Answer::from_close(), Answer::Failed);
        assert_eq!(Answer::from_button(99), Answer::Dismissed);
    }

    #[test]
    fn enter_presses_the_default_button_and_escape_dismisses() {
        assert_eq!(key_answer(Buttons::Ok, 2), Some(Answer::Ok));
        assert_eq!(key_answer(Buttons::YesNo, 2), Some(Answer::Yes));
        assert_eq!(key_answer(Buttons::YesNo, 1), Some(Answer::Dismissed));
        assert_eq!(key_answer(Buttons::Ok, 3), None);
    }

    #[test]
    fn centre_places_the_box_in_the_middle_of_the_work_area() {
        assert_eq!(centre((0, 0, 1920, 1040), (380, 200)), (770, 420));
        assert_eq!(centre((100, 50, 300, 250), (100, 100)), (150, 100));
    }
}
