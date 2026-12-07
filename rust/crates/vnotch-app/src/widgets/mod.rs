//! Notch widgets drawn with the Direct2D helpers in [`crate::draw`].

mod agent_card;
mod agents_glance;
mod ai_page;
mod ai_stat_widget;
mod analog_clock;
mod art;
mod audio_layout;
mod audio_page;
mod audio_paint;
mod banner_card;
mod battery_page;
mod battery_status;
mod bluetooth_pill;
mod calendar_strip;
mod camera_motion;
mod camera_page;
mod charging_glance;
mod clipboard_page;
mod completion_motion;
mod controls_glyphs;
mod controls_page;
mod digital_clock;
mod dot_motion;
pub(crate) mod effects;
mod idle_pill;
pub mod input;
mod media_background;
mod media_page;
mod media_progress;
mod media_transport;
mod media_volume;
mod music_pill;
pub mod pill_garland;
pub mod pill_layout;
pub mod pill_look;
mod pill_pet;
mod pill_readout;
pub mod pill_width;
mod privacy_dot;
mod recording_glance;
mod sensors;
pub(crate) mod shell;
mod system_monitor_widget;
mod text_entry;
mod timer_motion;
pub(crate) mod timer_page;
pub(crate) mod timer_paint;
mod tooltip;
mod volume_hud;
mod weather_glance;
mod weather_widget;
mod word_clock;

pub use analog_clock::AnalogClock;
pub use digital_clock::DigitalClock;
pub use shell::{MAX_PAGE_SIZE, Shell, animation_rate, page_size, view_for_key};
pub use word_clock::WordClock;

use crate::draw::Widget;

/// Clock face chosen by the `ClockPageStyle` setting (`analog`, `digital`, `wordclock`);
/// `show_date` puts the day of the month on the analog face.
#[must_use]
pub fn clock_for_style(style: &str, show_date: bool) -> Box<dyn Widget> {
    match style.to_ascii_lowercase().as_str() {
        "digital" => Box::new(DigitalClock::default()),
        "wordclock" => Box::new(WordClock),
        _ => Box::new(AnalogClock { show_date }),
    }
}
