//! `vnotch.exe --snapshot-window settings [--page <id>] [--search <text>] [--scroll <dip>] [--scale <n>] [--confirm] [--section <row>] <png>`:
//! renders one page offscreen with Slint's software renderer, to a PNG. The window is never shown.
//! `--confirm` opens the page's first button confirmation over it. `--section <row>` clicks the
//! sidebar link of that section heading (unfolds it, scrolls it to the top).

use std::path::PathBuf;
use std::process::ExitCode;
use std::ptr::null_mut;

use slint::platform::software_renderer::MinimalSoftwareWindow;

use super::super::live;
use super::super::pages::PAGES;
use super::super::schema::{Button, Control};
use super::super::search::Entry;
use super::super::textbuf::TextBuf;
use super::super::ui::{Pending, Target, Then, Ui};
use super::session::{Mirror, WINDOW_SIZE, logo, request_scroll, sync};
use crate::i18n;
use crate::slint_ui::generated::SettingsWindow;
use crate::slint_ui::offscreen;

const DEFAULT_PAGE: &str = "appearance";
const DEFAULT_SCALE: f32 = 2.0;

/// The parsed `--snapshot-window settings` arguments.
struct Args {
    page: String,
    search: Option<String>,
    scroll: f32,
    scale: f32,
    confirm: bool,
    section: Option<usize>,
    path: PathBuf,
}

/// Parses the arguments after `settings`; `None` when one is malformed or the output path is missing.
fn parse(args: &[String]) -> Option<Args> {
    let mut out = Args {
        page: DEFAULT_PAGE.to_owned(),
        search: None,
        scroll: 0.0,
        scale: DEFAULT_SCALE,
        confirm: false,
        section: None,
        path: PathBuf::new(),
    };
    let mut path = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "settings" => {}
            "--page" => out.page.clone_from(it.next()?),
            "--search" => out.search = Some(it.next()?.clone()),
            "--confirm" => out.confirm = true,
            "--section" => out.section = Some(it.next()?.parse::<usize>().ok()?),
            "--scroll" => {
                out.scroll = it.next()?.parse::<f32>().ok().filter(|s| *s >= 0.0)?;
            }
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
    if opts.confirm {
        let Some(pending) = first_confirm(page) else {
            return ExitCode::from(2);
        };
        ui.confirm = Some(pending);
    }
    if let Some(row) = opts.section {
        ui.activate(Target::Section(row));
    }
    match render(&window, &mut ui, &opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = std::fs::write(opts.path.with_extension("err"), e);
            ExitCode::from(1)
        }
    }
}

/// The confirmation of the page's first button that asks one, as if it were pressed.
fn first_confirm(page: usize) -> Option<Pending> {
    PAGES[page]
        .rows
        .iter()
        .enumerate()
        .find_map(|(row, r)| match r.control {
            Control::Button(Button {
                confirm: Some(confirm),
                ..
            }) => Some(Pending {
                confirm,
                then: Then::Button(Entry { page, row }),
            }),
            _ => None,
        })
}

/// Lays out the window at `scale`, then renders it to `path`.
fn render(window: &MinimalSoftwareWindow, ui: &mut Ui, opts: &Args) -> Result<(), String> {
    let view = SettingsWindow::new().map_err(|e| format!("window: {e}"))?;
    crate::slint_ui::sync_accent(&view);
    view.set_logo(logo());
    let mut mirror = Mirror::new(&view);
    let scroll = sync(ui, &view, &mut mirror);
    view.set_initial_scroll(opts.scroll);
    offscreen::render_png_with(window, &view, WINDOW_SIZE, opts.scale, &opts.path, || {
        // No event loop runs here: let the change handlers see the laid-out window, then ask.
        slint::platform::update_timers_and_animations();
        if let Some(ordinal) = scroll {
            request_scroll(&view, ordinal);
            slint::platform::update_timers_and_animations();
        }
    })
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
    fn parses_scroll_offset() {
        let args: Vec<String> = ["settings", "--scroll", "120", "out.png"]
            .map(str::to_owned)
            .to_vec();
        assert!((parse(&args).expect("valid").scroll - 120.0).abs() < f32::EPSILON);
        let bad: Vec<String> = ["settings", "--scroll", "-3", "out.png"]
            .map(str::to_owned)
            .to_vec();
        assert!(parse(&bad).is_none());
    }

    #[test]
    fn parses_section_row() {
        let args: Vec<String> = ["settings", "--section", "12", "out.png"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(parse(&args).expect("valid").section, Some(12));
        let bad: Vec<String> = ["settings", "--section", "x", "out.png"]
            .map(str::to_owned)
            .to_vec();
        assert!(parse(&bad).is_none());
    }

    #[test]
    fn rejects_missing_output_path() {
        let args: Vec<String> = ["settings", "--page", "about"].map(str::to_owned).to_vec();
        assert!(parse(&args).is_none());
    }
}
