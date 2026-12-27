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

struct Activity {
    now_ms: i64,
    /// Time since the last keyboard or mouse input.
    idle_ms: i64,
}

#[cfg(windows)]
fn activity() -> Option<Activity> {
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
            Activity {
                now_ms: GetTickCount64() as i64,
                idle_ms: i64::from(idle),
            }
        })
    }
}

#[cfg(not(windows))]
fn activity() -> Option<Activity> {
    None
}

pub(crate) fn tick(cfg: &NotchSettings) {
    let plan = plan(cfg);
    if plan.rest_min.is_none() && plan.water_min.is_none() {
        BREAKS.take();
        return;
    }
    if let Some(Activity { now_ms, idle_ms }) = activity() {
        BREAKS.with_borrow_mut(|breaks| breaks.tick(now_ms, idle_ms, plan));
    }
}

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
