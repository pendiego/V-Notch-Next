//! `vnotch.exe --snapshot-window settings [--page <id>] [--search <text>] [--scale <n>] <png>`:
//! renders one page offscreen with Slint's software renderer, to a PNG. The window is never shown.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::ptr::null_mut;
use std::rc::Rc;

use slint::platform::WindowEvent;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PlatformError, WindowAdapter};
use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};

use super::super::live;
use super::super::pages::PAGES;
use super::super::textbuf::TextBuf;
use super::super::ui::Ui;
use super::generated::SettingsWindow;
use super::session::{Mirror, WINDOW_SIZE, logo, sync};
use crate::i18n;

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

/// Hands Slint a window that renders into memory instead of a screen.
struct Offscreen(Rc<MinimalSoftwareWindow>);

impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let adapter: Rc<dyn WindowAdapter> = self.0.clone();
        Ok(adapter)
    }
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
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    if slint::platform::set_platform(Box::new(Offscreen(window.clone()))).is_err() {
        return ExitCode::from(2);
    }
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

/// Lays out and draws the window at `scale`, then writes the pixels to `path`.
fn render(
    window: &MinimalSoftwareWindow,
    ui: &mut Ui,
    scale: f32,
    path: &Path,
) -> Result<(), String> {
    let view = SettingsWindow::new().map_err(|e| format!("window: {e}"))?;
    view.set_logo(logo());
    let mut mirror = Mirror::new(&view);
    sync(ui, &view, &mut mirror);
    let (width, height) = (
        device_px(WINDOW_SIZE.0, scale),
        device_px(WINDOW_SIZE.1, scale),
    );
    window.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: scale,
    });
    window.set_size(PhysicalSize::new(width, height));
    view.show().map_err(|e| format!("show: {e}"))?;
    window.request_redraw();
    let mut pixels = vec![Rgb8Pixel::default(); width as usize * height as usize];
    let drawn = window.draw_if_needed(|renderer| {
        let _ = renderer.render(&mut pixels, width as usize);
    });
    if !drawn {
        return Err("the settings window was not drawn".to_owned());
    }
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
    image::RgbImage::from_raw(width, height, bytes)
        .ok_or_else(|| "pixel buffer size mismatch".to_owned())?
        .save(path)
        .map_err(|e| format!("png write failed: {e}"))
}

/// A size in DIPs as whole device pixels at `scale`, rounded up.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a positive window size in pixels fits in u32"
)]
fn device_px(dip: f32, scale: f32) -> u32 {
    (dip * scale).ceil() as u32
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
