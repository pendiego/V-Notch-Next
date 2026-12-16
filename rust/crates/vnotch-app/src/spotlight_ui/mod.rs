//! The Spotlight command bar: a borderless Slint window that searches apps, files, calculations and system actions
//! through the core engine and runs the chosen result. The Spotlight shortcut opens and closes it.
//!
//! [`model`] holds the query, the rows and the keys; [`engine`] runs searches on its own thread; [`session`] is the
//! window on the shared Slint thread, laid out in `ui/spotlight/spotlight.slint`. [`layout`], [`list`], [`rows`],
//! [`command`] and the helpers in [`engine`] are pure and unit-tested.

mod command;
mod engine;
mod icons;
mod layout;
mod list;
mod model;
#[cfg(windows)]
pub(crate) mod place;
mod rows;
mod session;

use std::path::Path;

use slint::{Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};
use vnotch_core::settings::model::NotchSettings;
use vnotch_core::spotlight::{SpotlightResultKind, SpotlightSearchItem};

use crate::i18n::{self, tr};
use crate::settings_ui::live;
use crate::slint_ui::generated::SpotlightWindow;
use crate::slint_ui::{offscreen, runtime};

use rows::Row;

pub(crate) use session::close_for_shutdown;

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
    runtime::post(session::toggle);
}

/// Renders the bar offscreen to a PNG at `scale`, for `--snapshot-window spotlight`: sample results for `query`
/// (`co` when none is given), or the empty bar for an empty query.
///
/// # Errors
/// Returns a message when the window cannot be created, drawn or saved.
pub fn write_snapshot(path: &Path, scale: f32, query: Option<&str>) -> Result<(), String> {
    i18n::init(&live::current().language);
    let window = offscreen::install()?;
    let view = SpotlightWindow::new().map_err(|e| format!("window: {e}"))?;
    crate::slint_ui::sync_theme(&view);
    let query = query.unwrap_or("co");
    let samples = if query.is_empty() {
        Vec::new()
    } else {
        sample_rows(query)
    };
    let shown = std::rc::Rc::new(VecModel::default());
    session::fill_rows(&shown, &samples, 0, query, |icon| sample_icon(icon, &samples));
    view.set_animated(false);
    view.set_list_height(layout::list_height(samples.len(), false));
    view.set_rows(ModelRc::from(std::rc::Rc::clone(&shown)));
    view.set_selected_slot(if samples.is_empty() { -1 } else { 0 });
    view.set_query(query.into());
    if let Some(title) = samples.first().map(|row| row.title.as_str()) {
        if let Some(tail) = rows::completion(query, title) {
            view.set_ghost(tail.into());
            view.set_completion(title.into());
        }
    }
    session::set_texts(&view);
    view.set_chip("Alt+Space".into());
    view.set_backdrop(slint::Color::from_rgb_u8(0x55, 0x55, 0x60));
    let size = (view.get_win_width(), view.get_win_height());
    debug_assert_eq!(shown.row_count(), samples.len());
    offscreen::render_png(&window, &view, size, scale, path)
}

/// Rows of every kind for the snapshot: an app with a loaded icon, a folder, a calculation, a system action and the
/// browser entry.
fn sample_rows(query: &str) -> Vec<Row> {
    let item = |kind, title: &str, subtitle: &str, target: &str| {
        Row::from_item(
            SpotlightSearchItem::new(target, kind, title, target).with_subtitle(subtitle),
            tr,
        )
    };
    vec![
        item(
            SpotlightResultKind::Application,
            "Code Editor",
            "",
            "C:\\Apps\\Code.exe",
        ),
        item(
            SpotlightResultKind::Folder,
            "Code projects with a deliberately very long folder name that must be trimmed",
            "",
            "C:\\Users\\me\\Projects\\code",
        ),
        item(SpotlightResultKind::Calculation, "2 + 2 = 4", "", "4"),
        item(
            SpotlightResultKind::SystemAction,
            "Lock",
            "",
            "vnotch-action:lock",
        ),
        Row::web(query, "https://www.google.com/search?q=%s", tr),
    ]
}

/// A flat blue square for the first sample row, standing in for a loaded shell icon.
fn sample_icon(icon: &rows::Icon, samples: &[Row]) -> Option<Image> {
    if samples.first().is_none_or(|first| &first.icon != icon) {
        return None;
    }
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(48, 48);
    for px in buffer.make_mut_slice() {
        *px = Rgba8Pixel::new(0x1f, 0x6f, 0xeb, 0xff);
    }
    Some(Image::from_rgba8_premultiplied(buffer))
}
