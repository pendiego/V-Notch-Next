//! The Spotlight command bar: a borderless popup on the notch thread that searches apps, files, calculations and system
//! actions through the core engine and runs the chosen result. The Spotlight shortcut opens and closes it.
//!
//! [`model`] holds the query, the rows and the events; [`engine`] runs searches on its own thread; [`paint`] draws the
//! bar. [`layout`], [`list`], [`rows`], [`command`] and the helpers in [`engine`] are pure and unit-tested.

mod command;
mod engine;
mod icons;
mod layout;
mod list;
mod model;
mod paint;
mod rows;

use std::cell::RefCell;
use std::rc::Rc;

use vnotch_core::settings::model::NotchSettings;

use crate::log;
use crate::settings_ui::live;
use crate::window_kit::popup::{Handler, Placement, Popup, Spec};

use model::Spotlight;

/// The window: as wide as the panel and as tall as the largest list, placed about 28 % down the monitor.
pub const SPEC: Spec = Spec {
    size: (layout::WIDTH, layout::max_height()),
    corner_radius: layout::CORNER,
    placement: Placement {
        min_top: 96.0,
        top_fraction: 0.28,
    },
};

/// The bar's model and its window, created on first use and kept until shutdown.
struct Slot {
    model: Rc<RefCell<Spotlight>>,
    popup: Rc<Popup>,
}

thread_local! {
    static SLOT: RefCell<Option<Slot>> = const { RefCell::new(None) };
}

/// The shortcut the bar answers to: the setting's text, or empty when the bar is off.
#[must_use]
pub fn hotkey_gesture(settings: &NotchSettings) -> String {
    if settings.spotlight_enabled {
        settings.spotlight_hotkey.clone()
    } else {
        String::new()
    }
}

/// Opens the bar when it is hidden and hides it when it is shown: the Spotlight shortcut.
pub fn toggle() {
    if let Err(e) = try_toggle() {
        log::error("SPOTLIGHT", &e);
    }
}

/// Destroys the bar's window. Called once the message loop has ended.
pub fn shutdown() {
    SLOT.with(|slot| drop(slot.borrow_mut().take()));
}

fn try_toggle() -> Result<(), String> {
    let (model, popup) = ensure()?;
    if popup.is_visible() {
        popup.hide();
        return Ok(());
    }
    model.borrow_mut().open(&live::current(), popup.host());
    popup.show();
    Ok(())
}

/// The bar's model and window, creating them on first use.
fn ensure() -> Result<(Rc<RefCell<Spotlight>>, Rc<Popup>), String> {
    SLOT.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(create()?);
        }
        let current = slot
            .as_ref()
            .ok_or_else(|| "spotlight window missing".to_owned())?;
        Ok((Rc::clone(&current.model), Rc::clone(&current.popup)))
    })
}

fn create() -> Result<Slot, String> {
    let model = Rc::new(RefCell::new(Spotlight::new(&live::current())));
    let popup = Popup::create(SPEC, &model)?;
    model.borrow_mut().attach(popup.hwnd())?;
    Ok(Slot {
        model,
        popup: Rc::new(popup),
    })
}
