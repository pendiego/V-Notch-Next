//! Feeds the break and water reminders (`vnotch_core::breaks`) with the time since the last input, and builds their
//! cards.

use std::cell::RefCell;

use vnotch_core::breaks::{Breaks, Due, Plan};
use vnotch_core::settings::model::NotchSettings;

use crate::banner::AppNotice;
use crate::i18n::tr;

thread_local! {
    static BREAKS: RefCell<Breaks> = RefCell::default();
}

fn plan(cfg: &NotchSettings) -> Plan {
    Plan {
        rest_min: cfg.break_reminder.then_some(cfg.break_minutes),
        water_min: cfg.water_reminder.then_some(cfg.water_minutes),
    }
}

/// The clock and the time since the last keyboard or mouse input, in milliseconds.
#[cfg(windows)]
fn clock_and_idle() -> Option<(i64, i64)> {
    use windows_sys::Win32::System::SystemInformation::{GetTickCount, GetTickCount64};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut last = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `last` is a valid, sized `LASTINPUTINFO`; the tick counts have no preconditions.
    unsafe {
        (GetLastInputInfo(&raw mut last) != 0).then(|| {
            // Both are 32-bit tick counts, which wrap.
            let idle = GetTickCount().wrapping_sub(last.dwTime);
            (GetTickCount64() as i64, i64::from(idle))
        })
    }
}

#[cfg(not(windows))]
fn clock_and_idle() -> Option<(i64, i64)> {
    None
}

/// Counts the time of use; call on every notch tick.
pub(crate) fn tick(cfg: &NotchSettings) {
    let plan = plan(cfg);
    if plan.rest_min.is_none() && plan.water_min.is_none() {
        BREAKS.take();
        return;
    }
    if let Some((now, idle)) = clock_and_idle() {
        BREAKS.with_borrow_mut(|breaks| breaks.tick(now, idle, plan));
    }
}

/// The card of the reminder that is due, if any.
pub(crate) fn take(cfg: &NotchSettings) -> Option<AppNotice> {
    let due = BREAKS.with_borrow_mut(|breaks| breaks.take(plan(cfg)))?;
    let (title, body) = match due {
        Due::Rest => (tr("breaks.restTitle"), tr("breaks.restBody")),
        Due::Water => (tr("breaks.waterTitle"), String::new()),
    };
    Some(AppNotice {
        app_id: String::new(),
        app_name: vnotch_core::branding::DISPLAY_NAME.to_owned(),
        title,
        body,
        logo: None,
        action: None,
    })
}
