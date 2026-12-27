//! DEBUG SAMPLES, FOR THE OFFSCREEN SNAPSHOT TOOL ONLY.
//!
//! `vnotch --snapshot-window notch` (with `--pill <kind>`) and the offscreen overlay fixtures draw these fixed values so
//! a card, a quota row or a folded-pill content kind can be checked without live data. Nothing in this module is used when the app runs.

use vnotch_core::ai_usage::{
    AiAccountUsage, AiQuotaAlert, AiQuotaWindow, AiUsageState, ClaudeBridgeSetupStatus,
};
use vnotch_core::settings::model::NotchSettings;

use crate::ai_feed::{AiAppearance, AiModel};
use crate::banner::{AppNotice, Card, Geometry, quota_card};
use crate::banner_layout::Measure;
use crate::local_time::now_unix_sec;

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

/// An AI page model: Codex, Claude, Antigravity and OpenCode Go accounts, each with a five-hour and a seven-day
/// window.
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
        opencode_go: account("OpenCode Go", None, [8.0, 21.0], [4 * 3600, 4 * 86_400]),
        copilot: account(
            "GitHub Copilot",
            None,
            [26.0, 42.0],
            [12 * 86_400, 28 * 86_400],
        ),
        claude_setup: ClaudeBridgeSetupStatus::default(),
        appearance: AiAppearance::from_settings(&NotchSettings::default()),
    }
}

pub(crate) fn notification(spec: &str) -> AppNotice {
    let (app_name, title, body, logo) = match spec {
        "app:reminder" => return crate::reminders::notice("Enviar a apresentação".to_owned()),
        "app:long" => (
            "Mensagens da equipe de produto e comunicação",
            "Ana Souza no canal de planejamento da equipe",
            "A reunião mudou para quinta, às 14h.\nVocê consegue revisar os últimos slides antes de apresentarmos o projeto?",
            None,
        ),
        "app:logo" => (
            vnotch_core::branding::DISPLAY_NAME,
            "Captura de tela salva",
            "",
            std::env::current_exe()
                .ok()
                .and_then(|path| crate::app_icon::extract(path.to_str()?))
                .map(std::sync::Arc::new),
        ),
        _ => (
            "Messages",
            "Ana Souza",
            "Are we still on for lunch tomorrow? I booked the table at noon.",
            None,
        ),
    };
    AppNotice {
        app_id: "com.example.chat".to_owned(),
        app_name: app_name.to_owned(),
        title: title.to_owned(),
        body: body.to_owned(),
        logo,
        action: None,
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

/// Forces `content` on the folded pill for the snapshot tool: the pill then shows that kind with fixed sample data.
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

/// The folded music pill's forced extra state for a snapshot: `hover` or `peek`; `None` in the running app.
#[must_use]
pub fn pill_fx() -> Option<&'static str> {
    pill_sample()?;
    match std::env::var("VNOTCH_PILL_FX").as_deref() {
        Ok("hover") => Some("hover"),
        Ok("peek") => Some("peek"),
        _ => None,
    }
}

/// Whether the forced pill sample carries the microphone and camera dots.
#[must_use]
pub fn pill_sample_carries_privacy_dots() -> bool {
    use crate::widgets::pill_width::PillContent;
    matches!(
        pill_sample(),
        Some(PillContent::Privacy | PillContent::Sensors | PillContent::Meeting)
    )
}

#[must_use]
pub fn pill_forecast() -> vnotch_core::power::weather::WeatherForecast {
    vnotch_core::power::weather::WeatherForecast {
        city: "Sample".to_owned(),
        temperature: 18,
        high: 21,
        low: 14,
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

/// The event the event sample announces: a meeting with a link, five minutes away.
#[must_use]
pub fn pill_event() -> crate::calendar_feed::Upcoming {
    crate::calendar_feed::Upcoming {
        uid: "sample".to_owned(),
        title: "Reunião de equipe".to_owned(),
        starts: now_unix_sec() + 300,
        join_url: Some("https://meet.google.com/abc-defg-hij".to_owned()),
    }
}

/// The keyboard notice the key sample shows.
#[must_use]
pub(crate) fn pill_key() -> crate::key_notice::Notice {
    crate::key_notice::Notice::Caps(true)
}

/// The lyric the music sample sings, with `VNOTCH_PILL_LYRICS=1`.
#[must_use]
pub(crate) fn pill_lyric() -> Option<crate::widgets::media_page::LyricNow> {
    let wanted = pill_sample() == Some(crate::widgets::pill_width::PillContent::Music)
        && std::env::var("VNOTCH_PILL_LYRICS").as_deref() == Ok("1");
    wanted.then(|| crate::widgets::media_page::LyricNow {
        line: Some("All the sudden, I'm hypnotized".to_owned()),
        next_in: std::time::Duration::from_secs(1),
    })
}

/// The download the download sample shows: an Ubuntu image 30% in, at 14 MB/s, as on the reference sheet.
/// `VNOTCH_PILL_DOWNLOAD=steam|hydra` swaps it for a Steam or Hydra game download.
#[must_use]
pub fn pill_transfer() -> vnotch_core::pill_status::Transfer {
    use vnotch_core::pill_status::{Transfer, TransferSource};
    let (name, source) = match std::env::var("VNOTCH_PILL_DOWNLOAD").as_deref() {
        Ok("steam") => ("Counter-Strike 2", TransferSource::Steam),
        Ok("hydra") => ("Cyberpunk 2077", TransferSource::Hydra),
        _ => ("ubuntu-24.04-desktop-amd64.iso", TransferSource::Browser),
    };
    Transfer {
        name: name.to_owned(),
        source,
        done_bytes: 2_400_000_000,
        total_bytes: Some(8_000_000_000),
        bytes_per_sec: Some(14_000_000),
    }
}

/// The send the send sample shows: 62% of the way to a phone, as on the board's `Pill/send-progress`.
/// `VNOTCH_PILL_SEND=asking|waiting|progress|done|failed` picks another state and `VNOTCH_PILL_DIRECTION=receive`
/// has the phone send to this PC instead.
#[must_use]
pub fn pill_send() -> crate::localsend::SendPill {
    use crate::localsend::{Direction, SendState};
    let state = match std::env::var("VNOTCH_PILL_SEND").as_deref() {
        Ok("asking") => SendState::Asking,
        Ok("waiting") => SendState::Waiting,
        Ok("done") => SendState::Done,
        Ok("failed") => SendState::Failed,
        _ => SendState::Progress(62),
    };
    let direction = match std::env::var("VNOTCH_PILL_DIRECTION").as_deref() {
        Ok("receive") => Direction::Receive,
        _ => Direction::Send,
    };
    crate::localsend::SendPill {
        direction,
        alias: "Pixel 8".to_owned(),
        state,
    }
}
