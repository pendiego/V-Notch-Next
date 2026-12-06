//! `vnotch.exe --snapshot-window settings [--page <id>] [--search <text>] [--scale <n>] <png>`:
//! renders one settings page offscreen to a PNG, to check the window without showing it.

use std::path::PathBuf;
use std::process::ExitCode;

use super::live;
use super::pages::PAGES;
use super::paint::{self, WINDOW_SIZE};
use super::textbuf::TextBuf;
use super::ui::Ui;
use crate::{i18n, snapshot};

const DEFAULT_PAGE: &str = "appearance";
const DEFAULT_SCALE: f32 = 2.0;

struct Args {
    page: String,
    search: Option<String>,
    scale: f32,
    path: PathBuf,
}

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
    let settings = (*live::current()).clone();
    i18n::init(&settings.language);
    let mut ui = Ui::new(page, settings, std::ptr::null_mut());
    if let Some(query) = &opts.search {
        ui.query = TextBuf::new(query);
        ui.research();
    }
    let size = (
        (WINDOW_SIZE.0 * opts.scale).ceil() as u32,
        (WINDOW_SIZE.1 * opts.scale).ceil() as u32,
    );
    let scale = opts.scale;
    let rendered = snapshot::write_png_with(size, &opts.path, |painter| {
        paint::paint(painter, &mut ui, scale)
    });
    match rendered {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = std::fs::write(opts.path.with_extension("err"), e);
            ExitCode::from(1)
        }
    }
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
