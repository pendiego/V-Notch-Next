//! The wizard's view model: everything the setup window shows, derived from the wizard state.
//! The window sets its properties from a `Scene` and reports input back through the wizard.

use vnotch_core::branding::DISPLAY_NAME;

use crate::i18n::tr;

use super::chrome::step_state;
use super::markdown::Kind;
use super::wizard::{ABOUT, Action, INSTALL, LANGUAGE, LOCATION, STARTUP, TERMS, WELCOME, Wizard};

/// Everything the setup window shows, derived from the wizard state.
#[derive(Clone, Default, PartialEq, Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent window property"
)]
pub(super) struct Scene {
    /// Index of the page on screen.
    pub page: i32,
    /// Whether the cancel confirmation replaces the page.
    pub cancelling: bool,
    /// The notice shown under the install progress; empty when there is none.
    pub notice: String,
    /// The application name in the sidebar.
    pub brand: String,
    /// The tagline under the application name.
    pub tagline: String,
    /// The visible steps: label and state (0 done, 1 current, 2 later).
    pub steps: Vec<(String, i32)>,
    /// The page heading.
    pub heading: String,
    /// The text under the heading; empty when the page has none.
    pub body: String,
    /// The About eyebrow; empty on other pages.
    pub eyebrow: String,
    /// The About information cards: title and body.
    pub cards: Vec<(String, String)>,
    /// The cancel warning title; empty outside the cancel confirmation.
    pub warning_title: String,
    /// The cancel warning body; empty outside the cancel confirmation.
    pub warning_body: String,
    /// The languages: native name, English name (empty when unknown) and whether selected.
    pub languages: Vec<(String, String, bool)>,
    /// The terms document: kind (0 paragraph, 1-3 heading level 1-3, 4 bullet) and text.
    pub terms_blocks: Vec<(i32, String)>,
    /// The terms status line, already prefixed with its mark.
    pub terms_status: String,
    /// Whether the terms were read to the end.
    pub terms_read: bool,
    /// Whether the agreement is ticked.
    pub terms_agree: bool,
    /// The agreement checkbox label.
    pub terms_agree_label: String,
    /// The install path as typed.
    pub path: String,
    /// The install path validation message; empty when valid.
    pub path_error: String,
    /// The Browse button label.
    pub browse_label: String,
    /// Whether the start-with-Windows box is ticked.
    pub startup: bool,
    /// The start-with-Windows checkbox label.
    pub startup_label: String,
    /// The install status line.
    pub install_status: String,
    /// The progress bar: 0 indeterminate, 1 percent, 2 failed.
    pub bar_kind: i32,
    /// The progress percent when the bar is a percent bar.
    pub bar_percent: i32,
    /// Whether the app launches after finish.
    pub launch: bool,
    /// The launch checkbox label.
    pub launch_label: String,
    /// Whether the installation finished.
    pub succeeded: bool,
    /// The footer buttons: label, primary, enabled, and action (0 cancel, 1 back, 2 next).
    pub footer: Vec<(String, bool, bool, i32)>,
}

/// The view model of the wizard in its current state.
pub(super) fn scene(w: &Wizard) -> Scene {
    let page = w.current();
    let cancelling = w.cancelling.get();
    let mut scene = Scene {
        page: i32::try_from(page).unwrap_or(0),
        cancelling,
        notice: w.notice.borrow().clone().unwrap_or_default(),
        brand: DISPLAY_NAME.to_owned(),
        tagline: tr("setup.tagline"),
        steps: visible_steps(w, page),
        languages: languages(w),
        ..Scene::default()
    };
    fill_heading(&mut scene, page, cancelling);
    fill_terms(&mut scene, w);
    fill_location(&mut scene, w);
    fill_install(&mut scene, w);
    fill_finish(&mut scene, w);
    scene
}

/// Sets the heading, body, About content or cancel warning for the page on screen.
fn fill_heading(scene: &mut Scene, page: usize, cancelling: bool) {
    if cancelling {
        scene.heading = tr("setup.cancel.headline");
        scene.body = tr("setup.cancel.description");
        scene.warning_title = tr("setup.cancel.warningTitle");
        scene.warning_body = tr("setup.cancel.warningBody");
        return;
    }
    (scene.heading, scene.body) = page_heading(page);
    if page == ABOUT {
        scene.eyebrow = tr("setup.intro.eyebrow");
        scene.cards = vec![
            (
                tr("setup.intro.projectTitle"),
                tr("setup.intro.projectBody"),
            ),
            (tr("setup.intro.sourceTitle"), tr("setup.intro.sourceBody")),
        ];
    }
}

/// Sets the terms document, its status and the agreement checkbox.
fn fill_terms(scene: &mut Scene, w: &Wizard) {
    let read = w.terms.read();
    scene.terms_blocks = w
        .terms
        .blocks()
        .iter()
        .map(|block| (block_kind(block.kind), block.text.clone()))
        .collect();
    scene.terms_status = if read {
        format!("\u{2713} {}", tr("setup.terms.scrollCompleted"))
    } else {
        format!("\u{2193} {}", tr("setup.terms.scrollHint"))
    };
    scene.terms_read = read;
    scene.terms_agree = w.terms.agreed();
    scene.terms_agree_label = tr("setup.terms.checkbox");
}

/// Sets the install path, its message and the start-with-Windows checkbox.
fn fill_location(scene: &mut Scene, w: &Wizard) {
    let location = w.location.borrow();
    scene.path.clone_from(&location.path);
    scene.path_error = location.error.clone().unwrap_or_default();
    scene.browse_label = tr("setup.directory.browse");
    scene.startup = w.startup.get();
    scene.startup_label = tr("setup.startup.checkbox");
}

/// Sets the install status and progress bar.
fn fill_install(scene: &mut Scene, w: &Wizard) {
    let (progress, bar_kind, bar_percent) = w.install.borrow().progress_view();
    scene.install_status = progress;
    scene.bar_kind = bar_kind;
    scene.bar_percent = i32::from(bar_percent);
}

/// Sets the launch checkbox, the success flag and the footer buttons.
fn fill_finish(scene: &mut Scene, w: &Wizard) {
    scene.launch = w.launch.get();
    scene.launch_label = tr("setup.finish.launch");
    scene.succeeded = w.succeeded();
    scene.footer = w
        .footer_buttons()
        .into_iter()
        .map(|button| {
            let action = match button.action {
                Action::Cancel => 0,
                Action::Back => 1,
                Action::Next => 2,
            };
            (button.label, button.primary, button.enabled, action)
        })
        .collect();
}

/// The heading and body keys of a page, translated.
fn page_heading(page: usize) -> (String, String) {
    let (heading, body) = match page {
        LANGUAGE => ("setup.language.headline", "setup.language.description"),
        WELCOME => ("setup.welcome.headline", "setup.welcome.body"),
        ABOUT => ("setup.intro.headline", "setup.intro.lead"),
        TERMS => ("setup.terms.headline", "setup.terms.description"),
        LOCATION => ("setup.directory.headline", "setup.directory.description"),
        STARTUP => ("setup.startup.headline", "setup.startup.description"),
        INSTALL => ("setup.install.headline", ""),
        _ => ("setup.finish.headline", "setup.finish.description"),
    };
    let body = if body.is_empty() {
        String::new()
    } else {
        tr(body)
    };
    // The headline already greets, so the welcome body starts at its second paragraph.
    let body = match (page, body.split_once("\n\n")) {
        (WELCOME, Some((_, rest))) => rest.to_owned(),
        _ => body,
    };
    (tr(heading), body)
}

/// The visible steps as the sidebar lists them, with their state.
fn visible_steps(w: &Wizard, current: usize) -> Vec<(String, i32)> {
    w.model
        .steps
        .iter()
        .filter(|step| step.visible)
        .map(|step| {
            let label = w.step_label(step.key, step.visible_ordinal);
            (label, step_state(usize::from(step.index), current))
        })
        .collect()
}

/// The languages of the language page, with their English names.
fn languages(w: &Wizard) -> Vec<(String, String, bool)> {
    let selected = w.language.borrow().clone();
    w.languages
        .iter()
        .map(|entry| {
            (
                entry.name.clone(),
                english_name(&entry.code).unwrap_or_default().to_owned(),
                entry.code == selected,
            )
        })
        .collect()
}

/// The terms block kind as the window draws it: 0 paragraph, 1-3 heading level, 4 bullet.
fn block_kind(kind: Kind) -> i32 {
    match kind {
        Kind::Paragraph => 0,
        Kind::Heading(1) => 1,
        Kind::Heading(2) => 2,
        Kind::Heading(_) => 3,
        Kind::Bullet => 4,
    }
}

/// English name of a language code, shown under the native name.
fn english_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "en" => "English",
        "vi" => "Vietnamese",
        "zh" => "Chinese",
        "pt" => "Portuguese",
        "ru" => "Russian",
        "ar" => "Arabic",
        "ko" => "Korean",
        "es" => "Spanish",
        "fr" => "French",
        "de" => "German",
        "ja" => "Japanese",
        "hi" => "Hindi",
        "it" => "Italian",
        "tr" => "Turkish",
        "pl" => "Polish",
        "nl" => "Dutch",
        "id" => "Indonesian",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use vnotch_core::setup::uninstall::SetupWizardMode;

    use super::super::wizard::{Plan, TERMS};
    use super::*;

    /// The footer action codes of a scene, with their enabled flag.
    fn buttons(scene: &Scene) -> Vec<(i32, bool)> {
        scene.footer.iter().map(|b| (b.3, b.2)).collect()
    }

    fn fresh(page: usize) -> Wizard {
        let plan = Plan {
            install_dir: String::new(),
            mode: SetupWizardMode::Fresh,
        };
        let wizard = Wizard::new(plan, PathBuf::new(), "en".to_owned());
        wizard.current.set(page);
        wizard
    }

    #[test]
    fn terms_next_waits_for_reading_and_agreement() {
        let wizard = fresh(TERMS);
        assert!(buttons(&scene(&wizard)).contains(&(2, false)));
        wizard.terms_read();
        assert!(buttons(&scene(&wizard)).contains(&(2, true)));
    }

    #[test]
    fn cancel_confirmation_offers_keep_and_cancel() {
        let wizard = fresh(TERMS);
        wizard.cancelling.set(true);
        let scene = scene(&wizard);
        assert!(scene.cancelling);
        assert_eq!(buttons(&scene), vec![(1, true), (2, true)]);
    }
}
