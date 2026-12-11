//! DEBUG SAMPLES, FOR THE OFFSCREEN SNAPSHOT TOOL ONLY.
//!
//! `vnotch --snapshot <png> --sample <ai|toast|quota>` draws these fixed values so a card or a quota row can be
//! checked without a live notification or a live quota. Nothing in this module is used when the app runs.

use vnotch_core::ai_usage::{
    AiAccountUsage, AiQuotaAlert, AiQuotaWindow, AiUsageState, ClaudeBridgeSetupStatus,
};
use vnotch_core::settings::model::NotchSettings;

use crate::ai_feed::{AiAppearance, AiModel};
use crate::banner::{Card, Geometry, quota_card};
use crate::banner_layout::Measure;
use crate::local_time::now_unix_sec;

/// The sample the snapshot tool can draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sample {
    /// Two quota windows on the AI page.
    Ai,
    /// An AI quota alert banner.
    Quota,
    /// The Battery page with more rows than fit one page, first page.
    Battery,
    /// The same rows after one wheel notch down: the last page.
    BatteryLast,
    /// The Battery page with two devices, as a typical desk: one wide column.
    BatteryFew,
    /// The Clipboard tray with a PNG, a PDF and a folder imported through the real store.
    Pocket,
}

impl Sample {
    /// The sample named by the `--sample` flag.
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        match key.to_ascii_lowercase().as_str() {
            "ai" => Some(Self::Ai),
            "quota" => Some(Self::Quota),
            "battery" => Some(Self::Battery),
            "batterylast" => Some(Self::BatteryLast),
            "batteryfew" => Some(Self::BatteryFew),
            "pocket" => Some(Self::Pocket),
            _ => None,
        }
    }
}

/// A Ready account with `windows`, last updated 40 s before `now`, for the AI page sample.
fn ready_usage(provider: &str, now: i64, windows: Vec<AiQuotaWindow>) -> AiAccountUsage {
    AiAccountUsage {
        provider: provider.to_owned(),
        state: AiUsageState::Ready,
        updated_at_unix_sec: Some(now - 40),
        windows,
        plan: None,
        account_label: None,
    }
}

/// An AI page model: Codex, Claude and Antigravity accounts, each with a five-hour and a seven-day window.
#[must_use]
pub fn ai_model() -> AiModel {
    let now = now_unix_sec();
    let account = |provider: &str, plan: Option<&str>, used: [f64; 2], resets: [i64; 2]| {
        let window = |label: &str, used: f64, minutes: i32, resets_in: i64| AiQuotaWindow {
            label_key: label.to_owned(),
            used_percent: used,
            duration_minutes: Some(minutes),
            resets_at_unix_sec: Some(now + resets_in),
            bucket: None,
        };
        AiAccountUsage {
            plan: plan.map(str::to_owned),
            ..ready_usage(
                provider,
                now,
                vec![
                    window("aiUsage.fiveHour", used[0], 300, resets[0]),
                    window("aiUsage.sevenDay", used[1], 10_080, resets[1]),
                ],
            )
        }
    };
    AiModel {
        codex: account("Codex", Some("plus"), [42.0, 13.0], [8_040, 3 * 86_400]),
        claude: account("Claude", Some("team 5x"), [2.0, 33.0], [14_880, 2 * 86_400]),
        antigravity: account("Antigravity", None, [0.0, 12.0], [3 * 3600, 5 * 86_400]),
        claude_setup: ClaudeBridgeSetupStatus::default(),
        appearance: AiAppearance::from_settings(&NotchSettings::default()),
    }
}

/// A quota alert card for a Codex five-hour window below its threshold.
#[must_use]
pub fn quota_sample_card(geometry: Geometry, measure: &dyn Measure) -> Card {
    let alert = AiQuotaAlert {
        provider: "Codex".to_owned(),
        window: AiQuotaWindow {
            label_key: "aiUsage.primary".to_owned(),
            used_percent: 88.0,
            duration_minutes: Some(300),
            resets_at_unix_sec: Some(now_unix_sec() + 3600),
            bucket: None,
        },
        threshold_percent: 20,
    };
    quota_card(&[alert], geometry, measure)
}

/// The folded-pill sample the snapshot tool forces (`--pill <key>`): `0` when none, else the kind's index + 1.
static PILL_SAMPLE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Forces `content` on the folded pill for the snapshot tool: the pill then shows that kind with fixed sample data
/// (clock 15:48, `0°` with rain) so it can be compared with `ref/live-pills.png`.
pub fn set_pill_sample(content: crate::widgets::pill_width::PillContent) {
    use crate::widgets::pill_width::PillContent;
    let index = PillContent::ALL
        .iter()
        .position(|c| *c == content)
        .unwrap_or(0);
    PILL_SAMPLE.store(index as u8 + 1, std::sync::atomic::Ordering::Relaxed);
}

/// The forced folded-pill kind; `None` in the running app.
#[must_use]
pub fn pill_sample() -> Option<crate::widgets::pill_width::PillContent> {
    let value = PILL_SAMPLE.load(std::sync::atomic::Ordering::Relaxed);
    usize::from(value)
        .checked_sub(1)
        .and_then(|i| crate::widgets::pill_width::PillContent::ALL.get(i).copied())
}

/// The weather the pill samples show: `0°` with rain, as in the reference sheet.
#[must_use]
pub fn pill_forecast() -> vnotch_core::power::weather::WeatherForecast {
    vnotch_core::power::weather::WeatherForecast {
        city: "Sample".to_owned(),
        temperature: 0,
        high: 3,
        low: -2,
        weather_code: 61,
        condition: "Rain".to_owned(),
        localization_key: "weather.rain".to_owned(),
        is_day: true,
    }
}

/// The clock the pill samples show: 15:48.
#[must_use]
pub fn pill_time(now: crate::draw::LocalTime) -> crate::draw::LocalTime {
    crate::draw::LocalTime {
        hour: 15,
        minute: 48,
        second: 0,
        millisecond: 0,
        ..now
    }
}

/// The files the shelf sample counts, as the reference sheet shows.
pub const PILL_SHELF_COUNT: usize = 3;

/// The download the download sample shows: an Ubuntu image 30% in, at 14 MB/s, as on the reference sheet.
#[must_use]
pub fn pill_transfer() -> vnotch_core::pill_status::Transfer {
    vnotch_core::pill_status::Transfer {
        name: "ubuntu-24.04-desktop-amd64.iso".to_owned(),
        done_bytes: 2_400_000_000,
        total_bytes: Some(8_000_000_000),
        bytes_per_sec: Some(14_000_000),
    }
}

/// The send the send sample shows: 62% of the way to a phone, as on the board's `Pill/send-progress`.
#[must_use]
pub fn pill_send() -> crate::localsend::SendPill {
    crate::localsend::SendPill {
        alias: "Pixel 8".to_owned(),
        state: crate::localsend::SendState::Progress(62),
    }
}
