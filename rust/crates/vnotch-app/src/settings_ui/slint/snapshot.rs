//! `vnotch.exe --snapshot-window settings [--page <id>] [--search <text>] [--scale <n>] <png>`:
//! renders one page offscreen with Slint's software renderer, to a PNG. The window is never shown.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::ptr::null_mut;

use slint::platform::software_renderer::MinimalSoftwareWindow;

use super::super::live;
use super::super::pages::PAGES;
use super::super::textbuf::TextBuf;
use super::super::ui::Ui;
use super::session::{Mirror, WINDOW_SIZE, logo, sync};
use crate::i18n;
use crate::slint_ui::generated::SettingsWindow;
use crate::slint_ui::offscreen;

const DEFAULT_PAGE: &str = "appearance";
const DEFAULT_SCALE: f32 = 2.0;

/// The parsed `--snapshot-window settings` arguments.
struct Args {
    page: String,
    search: Option<String>,
    scale: f32,
    path: PathBuf,
}

/// Parses the arguments after `settings`; `None` when one is malformed or the output path is missing.
fn parse(args: &[String]) -> Option<Args> {
    let mut out = Args {
        page: DEFAULT_PAGE.to_owned(),
        search: None,
        scale: DEFAULT_SCALE,
        path: PathBuf::new(),
    };
    let mut path = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "settings" => {}
            "--page" => out.page.clone_from(it.next()?),
            "--search" => out.search = Some(it.next()?.clone()),
            "--scale" => {
                out.scale = it
                    .next()?
                    .parse::<f32>()
                    .ok()
                    .filter(|s| (0.5..=4.0).contains(s))?;
            }
            other => path = Some(PathBuf::from(other)),
        }
    }
    out.path = path?;
    Some(out)
}

/// Runs the snapshot for the arguments after `--snapshot-window`. Call after [`live::init`].
pub fn run(args: &[String]) -> ExitCode {
    let Some(opts) = parse(args) else {
        return ExitCode::from(2);
    };
    let Some(page) = PAGES
        .iter()
        .position(|p| p.id.eq_ignore_ascii_case(&opts.page))
    else {
        return ExitCode::from(2);
    };
    let Ok(window) = offscreen::install() else {
        return ExitCode::from(2);
    };
    let settings = (*live::current()).clone();
    i18n::init(&settings.language);
    let mut ui = Ui::new(page, settings, null_mut());
    if let Some(query) = &opts.search {
        ui.query = TextBuf::new(query);
        ui.research();
    }
    match render(&window, &mut ui, opts.scale, &opts.path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = std::fs::write(opts.path.with_extension("err"), e);
            ExitCode::from(1)
        }
    }
}

/// Lays out the window at `scale`, then renders it to `path`.
fn render(
    window: &MinimalSoftwareWindow,
    ui: &mut Ui,
    scale: f32,
    path: &Path,
) -> Result<(), String> {
    let view = SettingsWindow::new().map_err(|e| format!("window: {e}"))?;
    crate::slint_ui::sync_accent(&view);
    view.set_logo(logo());
    let mut mirror = Mirror::new(&view);
    sync(ui, &view, &mut mirror);
    offscreen::render_png(window, &view, WINDOW_SIZE, scale, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_page_scale_and_output() {
        let args: Vec<String> = ["settings", "--page", "privacy", "--scale", "1.5", "out.png"]
            .map(str::to_owned)
            .to_vec();
        let parsed = parse(&args).expect("valid arguments");
        assert_eq!(parsed.page, "privacy");
        assert!((parsed.scale - 1.5).abs() < f32::EPSILON);
        assert_eq!(parsed.path, PathBuf::from("out.png"));
    }

    #[test]
    fn rejects_missing_output_path() {
        let args: Vec<String> = ["settings", "--page", "about"].map(str::to_owned).to_vec();
        assert!(parse(&args).is_none());
    }
}
