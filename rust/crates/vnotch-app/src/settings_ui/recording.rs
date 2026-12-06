//! Choices of the screen-recording rows on the Behavior page.

use vnotch_core::settings::model::NotchSettings;

use super::schema::Choice;
use crate::i18n::tr;
use crate::recorder;

/// The displays the Recording setting offers: the primary display (empty value) first, then each attached display
/// by its device name, labelled with its size.
pub fn monitor_choices(_settings: &NotchSettings) -> Vec<Choice> {
    let mut out = vec![Choice::new("", tr("settings.recording.monitor.primary"))];
    out.extend(
        recorder::monitor_choices()
            .into_iter()
            .map(|(device, size)| {
                let name = device.trim_start_matches(r"\\.\");
                Choice::new(device.clone(), format!("{name} · {size}"))
            }),
    );
    out
}
