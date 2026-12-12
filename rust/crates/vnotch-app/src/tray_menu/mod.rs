//! The notification-area icon's context menu, drawn in Slint in place of the native popup menu. [`model`] holds the items,
//! keys and placement (pure, unit-tested); [`session`] is the window on the `vnotch-slint` thread, laid out in
//! `ui/tray/tray_menu.slint`. A chosen item posts its command id to the owner window, as the native menu did.

mod model;
#[cfg(windows)]
mod session;

use std::path::Path;
use std::rc::Rc;

use slint::{ModelRc, SharedString, VecModel};

pub use model::{Entry, entries};

use crate::i18n;
use crate::settings_ui::live;
use crate::slint_ui::generated::{TrayMenuRow, TrayMenuWindow};
use crate::slint_ui::offscreen;
use crate::tray::MenuState;

/// Opens the menu for `owner`, the window the chosen command is posted to, at the pointer. Runs on the Slint thread.
#[cfg(windows)]
pub(crate) fn show(owner: windows_sys::Win32::Foundation::HWND, entries: Vec<Entry>) {
    session::show(owner, entries);
}

/// Renders the menu for `state` offscreen to a PNG at `scale`, for `--snapshot-window tray`; the first item is
/// highlighted as the keyboard would leave it.
///
/// # Errors
/// Returns a message when the window cannot be created, drawn or saved.
pub fn write_snapshot(path: &Path, scale: f32, state: MenuState) -> Result<(), String> {
    i18n::init(&live::current().language);
    let window = offscreen::install()?;
    let view = TrayMenuWindow::new().map_err(|e| format!("window: {e}"))?;
    crate::slint_ui::sync_accent(&view);
    let menu = entries(state, i18n::tr);
    view.set_rows(ModelRc::from(Rc::new(VecModel::from(
        menu.iter().map(row).collect::<Vec<_>>(),
    ))));
    view.set_selected_slot(0);
    view.set_backdrop(slint::Color::from_rgb_u8(0x55, 0x55, 0x60));
    let size = (model::WIDTH, model::panel_height(&menu));
    offscreen::render_png(&window, &view, size, scale, path)
}

/// The window row for `entry`: a command's label and tick, or a separator.
fn row(entry: &Entry) -> TrayMenuRow {
    match entry {
        Entry::Item { label, checked, .. } => TrayMenuRow {
            label: label.as_str().into(),
            separator: false,
            checked: *checked,
        },
        Entry::Separator => TrayMenuRow {
            label: SharedString::new(),
            separator: true,
            checked: false,
        },
    }
}
