//! The dictation strip of the expanded notch: what the running voice typing looks like in `NotchBridge`'s
//! `dictation-*` properties, which `ui/notch/shell.slint` draws in place of the navigation row. The folded pill shows
//! the same state through `widgets/recording_glance.rs`.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use crate::speech::{self, Live, LivePhase};
use crate::{audio_common, i18n};

/// Seconds the bars take to pulse once while the final transcription runs.
const PULSE_SECS: f32 = 1.2;
/// The most characters of a live transcript pushed to the strip: only its tail can fit.
const TAIL_CHARS: usize = 80;

/// The snapshot fixture: `0` none, else the variant's code (see [`set_fixture`]).
static FIXTURE: AtomicU8 = AtomicU8::new(0);

/// Forces a fake dictation for the offscreen snapshot (`VNOTCH_DICTATION`): `time` (listening, no partial),
/// `transcribing`, `done` (finished transcript with its Copy button), or anything else non-empty for listening
/// with a partial. `None` or empty leaves the real state.
pub(crate) fn set_fixture(variant: Option<&str>) {
    let value = match variant {
        None | Some("") => 0,
        Some("time") => 2,
        Some("transcribing") => 3,
        Some("done") => 4,
        Some(_) => 1,
    };
    FIXTURE.store(value, Ordering::Relaxed);
}

/// The dictation to show: the fixture, else the running one.
pub(crate) fn current() -> Option<Live> {
    let variant = FIXTURE.load(Ordering::Relaxed);
    if variant == 0 {
        return speech::live();
    }
    Some(Live {
        phase: match variant {
            3 => LivePhase::Transcribing,
            4 => LivePhase::Done,
            _ => LivePhase::Listening,
        },
        elapsed: Duration::from_secs(7),
        levels: [0.85, 0.55, 0.3],
        partial: if variant == 2 {
            String::new()
        } else {
            "ask not what your country can do for you".to_owned()
        },
        copied: false,
    })
}

/// What the strip shows for one dictation.
pub(crate) struct Strip {
    /// The final transcription runs: the buttons go, the bars pulse.
    pub busy: bool,
    /// The bars' levels, newest first, 0 to 1.
    pub levels: [f32; 3],
    pub opacity: f32,
    /// The transcript's tail, or the state, or the elapsed time.
    pub text: String,
    /// The finished transcript shows with its Copy button.
    pub done: bool,
    /// The finished transcript is already on the clipboard: show the check.
    pub copied: bool,
}

/// The strip for `live`. `still` keeps the bars at rest (reduced motion, battery saver).
pub(crate) fn strip(live: &Live, still: bool) -> Strip {
    let busy = live.phase == LivePhase::Transcribing;
    let done = live.phase == LivePhase::Done;
    let resting = still || busy || done;
    let opacity = if busy && !still {
        let phase = live.elapsed.as_secs_f32() / PULSE_SECS * std::f32::consts::TAU;
        phase.sin().mul_add(0.5, 0.5).mul_add(0.45, 0.35)
    } else {
        1.0
    };
    let text = if done {
        tail(&live.partial)
    } else if live.partial.is_empty() {
        if busy {
            i18n::tr("speech.transcribing")
        } else {
            audio_common::format_elapsed(live.elapsed)
        }
    } else {
        tail(&live.partial)
    };
    Strip {
        busy,
        levels: if resting { [1.0; 3] } else { live.levels },
        opacity,
        text,
        done,
        copied: live.copied,
    }
}

/// The last [`TAIL_CHARS`] characters of `full`, with a leading ellipsis when it was cut.
fn tail(full: &str) -> String {
    let skip = full.chars().count().saturating_sub(TAIL_CHARS);
    if skip == 0 {
        return full.to_owned();
    }
    let start = full.char_indices().nth(skip).map_or(0, |(i, _)| i);
    format!("…{}", full[start..].trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_transcript_keeps_its_newest_words() {
        let long = "word ".repeat(40);
        let cut = tail(&format!("{long}last words"));
        assert!(cut.starts_with('…') && cut.ends_with("last words"));
        assert!(cut.chars().count() <= TAIL_CHARS + 1);
        assert_eq!(tail("short"), "short");
    }
}
