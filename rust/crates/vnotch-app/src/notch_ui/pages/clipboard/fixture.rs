//! Offscreen snapshot fixtures: `VNOTCH_CLIPBOARD_SNAPSHOT=<steps>` (comma separated) makes the page's first sync build
//! a state through the same actions the user's input would, so a snapshot shows the real page. Only the snapshot reads
//! the variable. Run with `LOCALAPPDATA` pointing at a scratch folder: the history lives in `%LOCALAPPDATA%\V-Notch`.
//!
//! Two shortcuts for the parity sheets: `VNOTCH_CLIPBOARD_SAMPLE=1` fills the tray with a card of every kind (the
//! `sample` step), and `VNOTCH_CLIPBOARD_OVERLAY=menu|selection-menu|lock|details|groups|reset|approval|delete|label|
//! toast:<tone>` shows that overlay over the sample (`toast` tones: `plain`, `waiting`, `progress`, `done`, `warn`,
//! `failed`).
//!
//! Steps: `files` (a PNG, a PDF and a folder as file drops), `mixed` (an image, a colour, code, a link and text),
//! `sensitive` (a copy from a password manager), `sample` (a card of every kind), `select` (the first two cards), `selectall` (the header's select-all button), `menu`
//! (the menu of the second card), `selmenu` (the menu of the first of two selected cards),
//! `details`, `qr`, `groups` (panels of the first card), `delete` (the confirmation for the first two), `empty` (Empty
//! tray), `label` (the label editor), `lock` (the Private lock), `reset` (Reset Private), `approval` (a large copy
//! waiting), `toast` (a status message), `search=<text>`, `chip=<category>`, `chipsw=<width>`, `wait` (let the page tick once), and the steps
//! of [`through_bridge`] that go through the bridge's callbacks. `1` is ignored.

use std::time::{Duration, Instant};

use vnotch_core::clipboard::model::{ClipboardCapture, UtcTicks};

use super::Shared;
use crate::slint_ui::generated::ClipboardBridge;
use crate::ticks::now_ticks;
use crate::widgets::clipboard_page::slint_api::{Button, Focus, Hit, MenuAction, PanelView};

/// Waits this long for the store and the replies of one step.
const STEP_TIMEOUT: Duration = Duration::from_secs(4);

/// The steps the environment asks for: `VNOTCH_CLIPBOARD_SNAPSHOT`, after the `sample` step and the overlay step the
/// two shortcut variables stand for.
pub(super) fn env_spec() -> Option<String> {
    // The variables can leak into the environment of a real launch (a shell that rendered snapshots); there the
    // fixture would import fake cards into the user's history and block the page for its step timeouts.
    if !crate::slint_ui::offscreen::active() {
        return None;
    }
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let (sample, overlay) = (
        var("VNOTCH_CLIPBOARD_SAMPLE"),
        var("VNOTCH_CLIPBOARD_OVERLAY"),
    );
    let mut steps = Vec::new();
    if sample.is_some() || overlay.is_some() {
        steps.push("sample".to_owned());
    }
    if let Some(overlay) = overlay {
        steps.push(match overlay.as_str() {
            "selection-menu" => "selmenu".to_owned(),
            other => other.replacen(':', "=", 1),
        });
    }
    steps.extend(var("VNOTCH_CLIPBOARD_SNAPSHOT"));
    (!steps.is_empty()).then(|| steps.join(","))
}

pub(super) fn run(s: &Shared, b: &ClipboardBridge<'_>, scale: f32, spec: &str) {
    s.show(true);
    s.page.prepare_snapshot();
    let steps: Vec<&str> = spec
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "1")
        .collect();
    for step in &steps {
        apply(s, b, step);
        settle(s, b, scale);
    }
    settle(s, b, scale);
    // The toast tones come from a send, which the page does not know yet: they are set on the bridge once the page
    // has settled, and nothing pushes over them (the page's own status stays empty).
    for tone in steps.iter().filter_map(|t| t.strip_prefix("toast=")) {
        toast_tone(b, tone);
    }
}

/// Shows the status toast in one of its tones, with sample text.
fn toast_tone(b: &ClipboardBridge<'_>, tone: &str) {
    let (text, tone, progress) = match tone {
        "waiting" => ("Waiting for Pixel 8 to accept\u{2026}", 1, -1),
        "progress" => ("Sending to Pixel 8\u{2026} 62%", 2, 62),
        "done" => ("Sent to Pixel 8", 3, -1),
        "warn" => ("LocalSend needs a local network connection", 4, -1),
        "failed" => ("Pixel 8 declined", 5, -1),
        _ => ("Copied 3 items to the clipboard", 0, -1),
    };
    b.set_status_text(text.into());
    b.set_status_tone(tone);
    b.set_status_progress(progress);
}

fn capture(text: &str, app: &str) -> ClipboardCapture {
    ClipboardCapture {
        copied_utc: UtcTicks(now_ticks()),
        text: text.to_owned(),
        source_app: app.to_owned(),
        ..ClipboardCapture::default()
    }
}

fn png() -> Vec<u8> {
    let img = image::RgbaImage::from_fn(96, 64, |x, y| {
        image::Rgba([(x * 2) as u8, (y * 3) as u8, 190, 255])
    });
    let mut bytes = Vec::new();
    let _ = img.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    );
    bytes
}

fn import_mixed(s: &Shared) {
    let mut image = capture("", "Photos");
    image.image_png = Some(png());
    for item in [
        image,
        capture("#8EA2FF", "Figma"),
        capture("fn main() {\n    println!(\"hello\");\n}", "Code"),
        capture("https://github.com/pendiego/V-Notch-Next", "Edge"),
        capture(
            "Meeting notes: ship the clipboard tray on Friday",
            "Notepad",
        ),
    ] {
        s.page.slint_fixture_import(item);
    }
}

#[allow(clippy::too_many_lines, reason = "one arm per fixture step")]
fn apply(s: &Shared, b: &ClipboardBridge<'_>, step: &str) {
    let page = &s.page;
    let ids = page.slint_card_ids();
    let first = ids.first().copied();
    match step {
        "files" => page.import_sample_files(),
        "mixed" => import_mixed(s),
        "sample" => {
            import_mixed(s);
            page.import_sample_files();
            let mut item = capture("correct-horse-battery-staple-9!", "1Password");
            "1password.exe".clone_into(&mut item.source_executable);
            page.slint_fixture_import(item);
        }
        "sensitive" => {
            let mut item = capture("correct-horse-battery-staple-9!", "1Password");
            "1password.exe".clone_into(&mut item.source_executable);
            page.slint_fixture_import(item);
        }
        "select" => page.slint_select(&ids[..ids.len().min(2)]),
        "selectall" => page.slint_press(Hit::SelectAll),
        "menu" => {
            if let Some(id) = ids.get(1).copied().or(first) {
                page.slint_select(&[id]);
                s.more(b, id);
            }
        }
        "selmenu" => {
            page.slint_select(&ids[..ids.len().min(2)]);
            if let Some(id) = first {
                s.more(b, id);
            }
        }
        "details" => {
            if let Some(id) = first {
                page.slint_menu_action(MenuAction::Details, vec![id]);
            }
        }
        "qr" => {
            if let Some(id) = first {
                page.slint_menu_action(MenuAction::Qr, vec![id]);
            }
        }
        "groups" => {
            if let Some(id) = first {
                page.slint_menu_action(MenuAction::Groups, vec![id]);
            }
        }
        "delete" => {
            page.slint_select(&ids[..ids.len().min(2)]);
            page.slint_press(Hit::DeleteSelected);
        }
        "empty" => page.slint_press(Hit::EmptyTray),
        "label" => page.slint_press(Hit::AddLabel),
        "lock" => lock(s),
        "reset" => {
            lock(s);
            page.slint_press(Hit::Button(Button::ForgotPin));
        }
        "approval" => page.slint_fixture_approval(
            "C:\\Users\\Public\\Videos\\holiday-footage-4k.mov",
            412 * 1024 * 1024,
        ),
        "toast" => page.slint_fixture_status("Copied 3 items to the clipboard"),
        toast if toast.starts_with("toast=") => {}
        "wait" => {}
        "pinsecond" => {
            if let Some(id) = ids.get(1) {
                page.slint_press(Hit::Pin(*id));
            }
        }
        other => {
            if let Some(text) = other.strip_prefix("search=") {
                page.slint_set_field(Focus::Search, text);
            } else if let Some(key) = other.strip_prefix("chip=")
                && let Some(index) = page.slint_chip_index(key)
            {
                page.slint_press(Hit::Chip(index));
            } else if let Some(width) = other.strip_prefix("chipsw=") {
                // What the chip row's layout reports once Slint has drawn it.
                page.slint_chips_width(width.parse().unwrap_or(0.0));
            } else {
                through_bridge(b, other);
            }
        }
    }
}

/// Steps that go through the bridge's callbacks, as Slint's input would: `type=<text>`, `more=<card>`, `pin=<card>`,
/// `pick=<menu row>`, `wheel=<detents>`, `chipdrag=<dx>`, `chipgrab=<chip>:<x>`, `chip=#<index>`, `key=<code>`, `button=<code>`.
fn through_bridge(b: &ClipboardBridge<'_>, step: &str) {
    let Some((name, value)) = step.split_once('=') else {
        return;
    };
    let number: i32 = value.trim_start_matches('#').parse().unwrap_or(0);
    match name {
        "type" => {
            b.set_search(value.into());
            b.set_search_caret(i32::try_from(value.len()).unwrap_or(0));
            b.invoke_search_edited();
        }
        "more" => b.invoke_card_more(number),
        "pin" => b.invoke_card_pin(number),
        "pick" => b.invoke_menu_pick(number),
        "wheel" => b.invoke_wheel(1, number as f32),
        "chipdrag" => {
            b.invoke_chip_press(400.0, 400.0, -1);
            b.invoke_chip_move(400.0 - number as f32, 400.0 - number as f32, 12.0);
            b.invoke_chip_release(-1);
        }
        // `chipgrab=<chip>:<x>`: lifts a chip and holds it at row x, as a drag in progress (the chip is pressed near the
        // start of an 80 DIP slot, which is only roughly where it sits).
        "chipgrab" => {
            if let Some((chip, x)) = value.split_once(':') {
                let chip: i32 = chip.parse().unwrap_or(0);
                let x: f32 = x.parse().unwrap_or(0.0);
                // Offscreen frames report no chip widths; stand in estimates from the label length.
                let chips = b.get_chips();
                for k in 0..slint::Model::row_count(&chips) {
                    if let Some(c) = slint::Model::row_data(&chips, k) {
                        let chars = c.label.chars().count() + 1 + c.count.chars().count();
                        b.invoke_chip_width(k as i32, chars as f32 * 7.0 + 22.0);
                    }
                }
                let from = 32.0 + 80.0 * chip as f32;
                b.invoke_chip_press(from, from, chip);
                b.invoke_chip_move(from + 8.0, from + 8.0, 12.0);
                b.invoke_chip_move(x, x, 12.0);
            }
        }
        "chipclick" => {
            b.invoke_chip_press(100.0, 100.0, number);
            b.invoke_chip_release(number);
        }
        "key" => b.invoke_card_key(number),
        "button" => b.invoke_button(number),
        _ => {}
    }
}

fn lock(s: &Shared) {
    if let Some(index) = s.page.slint_chip_index("Personal") {
        s.page.slint_press(Hit::Chip(index));
    }
}

/// Ticks the page until the store, the thumbnails and the details have all answered.
fn settle(s: &Shared, b: &ClipboardBridge<'_>, scale: f32) {
    std::thread::sleep(Duration::from_millis(200));
    let end = Instant::now() + STEP_TIMEOUT;
    let mut quiet = 0;
    while Instant::now() < end {
        let _ = s.tick(b, scale, Instant::now());
        let images_waiting = !s.local.borrow().requested.is_empty();
        let details_waiting = s.local.borrow().last.as_ref().is_some_and(|v| {
            matches!(
                &v.panel,
                PanelView::Details { text, has_image, .. } if text.is_empty() && !has_image
            )
        });
        if s.page.slint_settled() && !images_waiting && !details_waiting {
            quiet += 1;
            if quiet >= 3 {
                return;
            }
        } else {
            quiet = 0;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}
