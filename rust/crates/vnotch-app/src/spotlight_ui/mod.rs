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
mod place;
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

/// Renders the bar offscreen with sample results to a PNG at `scale`, for `--snapshot-window spotlight`.
///
/// # Errors
/// Returns a message when the window cannot be created, drawn or saved.
pub fn write_snapshot(path: &Path, scale: f32) -> Result<(), String> {
    i18n::init(&live::current().language);
    let window = offscreen::install()?;
    let view = SpotlightWindow::new().map_err(|e| format!("window: {e}"))?;
    crate::slint_ui::sync_accent(&view);
    let samples = sample_rows();
    let rows = std::rc::Rc::new(VecModel::default());
    session::fill_rows(&rows, &samples, |icon| sample_icon(icon, &samples));
    view.set_slots(i32::try_from(samples.len()).unwrap_or(1));
    view.set_rows(ModelRc::from(std::rc::Rc::clone(&rows)));
    view.set_selected_slot(1);
    view.set_query("co".into());
    view.set_placeholder(tr("spotlight.placeholder").into());
    view.set_chip("Alt+Space".into());
    view.set_wave_commands(layout::wave_path(view.get_wave_w(), view.get_wave_h()).into());
    view.set_backdrop(slint::Color::from_rgb_u8(0x55, 0x55, 0x60));
    let size = (view.get_panel_width(), view.get_panel_height());
    debug_assert_eq!(rows.row_count(), samples.len());
    offscreen::render_png(&window, &view, size, scale, path)
}

/// Rows of every kind for the snapshot: an app with a loaded icon, a folder, a calculation, a system action and the
/// browser entry.
fn sample_rows() -> Vec<Row> {
    let item = |kind, title: &str, subtitle: &str, target: &str| {
        Row::from_item(
            SpotlightSearchItem::new(target, kind, title, target).with_subtitle(subtitle),
            tr,
        )
    };
    vec![
        item(
            SpotlightResultKind::Application,
            "Visual Studio Code",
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
        Row::web("co", "https://www.google.com/search?q=%s", tr),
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
