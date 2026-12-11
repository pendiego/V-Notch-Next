//! Notch widgets drawn with the Direct2D helpers in [`crate::draw`].

mod agent_card;
pub(crate) mod agents_glance;
pub(crate) mod ai_page;
pub(crate) mod ai_stat_widget;
mod analog_clock;
mod art;
pub(crate) mod audio_layout;
mod audio_page;
mod audio_paint;
pub(crate) mod banner_card;
pub(crate) mod battery_page;
pub(crate) mod battery_status;
pub(crate) mod bluetooth_pill;
pub(crate) mod calendar_strip;
pub(crate) mod camera_motion;
mod camera_page;
pub(crate) mod canvas;
pub(crate) mod charging_glance;
pub(crate) mod clipboard_page;
mod completion_motion;
pub(crate) mod controls_glyphs;
pub(crate) mod controls_page;
pub(crate) mod digital_clock;
mod dot_motion;
pub(crate) mod effects;
pub(crate) mod idle_pill;
pub mod input;
pub(crate) mod media_background;
pub(crate) mod media_page;
pub(crate) mod media_progress;
pub(crate) mod media_transport;
pub(crate) mod media_volume;
pub(crate) mod music_pill;
pub mod pill_garland;
pub mod pill_layout;
pub mod pill_look;
pub(crate) mod pill_pet;
pub(crate) mod pill_readout;
pub mod pill_width;
pub(crate) mod privacy_dot;
pub(crate) mod recording_glance;
pub(crate) mod send_glance;
pub(crate) mod sensors;
pub(crate) mod shell;
pub(crate) mod system_monitor_widget;
mod text_entry;
mod timer_motion;
pub(crate) mod timer_page;
pub(crate) mod timer_paint;
mod tooltip;
pub(crate) mod volume_hud;
pub(crate) mod weather_glance;
mod weather_widget;
pub(crate) mod word_clock;

#[cfg(windows)]
pub use analog_clock::AnalogClock;
#[cfg(windows)]
pub use digital_clock::DigitalClock;
pub use shell::{MAX_PAGE_SIZE, animation_rate, page_size};
#[cfg(windows)]
pub use shell::Shell;
#[cfg(windows)]
pub use shell::view_for_key;
#[cfg(windows)]
pub use word_clock::WordClock;

#[cfg(windows)]
use crate::draw::Widget;

/// Clock face chosen by the `ClockPageStyle` setting (`analog`, `digital`, `wordclock`);
/// `show_date` puts the day of the month on the analog face.
#[cfg(windows)]
#[must_use]
pub fn clock_for_style(style: &str, show_date: bool) -> Box<dyn Widget> {
    match style.to_ascii_lowercase().as_str() {
        "digital" => Box::new(DigitalClock::default()),
        "wordclock" => Box::new(WordClock),
        _ => Box::new(AnalogClock { show_date }),
    }
}
