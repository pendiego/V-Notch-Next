//! The OBS page on Slint: recording and streaming cards, then the current scene grid (up to six per page, the wheel
//! turning the pages); disconnected, an `MEmpty` explains why and, when useful, offers the button that turns on OBS's
//! WebSocket server and opens OBS.
//!
//! For the offscreen snapshot tool, `VNOTCH_OBS_SAMPLE=idle|recording|paused|live|scenes|connecting|missing|closed|connect|failed|off|refused`
//! shows fixed data without starting the hub (the app never sets it).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::ComponentHandle;
use vnotch_core::pill_status::obs::{Command, Recording};
use vnotch_core::platform::shell_state::NotchView;

use super::svg::commands;
use super::{FitHeight, NotchPage, PageCx};
use crate::audio_common::format_elapsed;
use crate::controls::confirm::{Confirm, Press};
use crate::i18n;
use crate::icon_data;
use crate::notch_ui::bridge::Wake;
use crate::obs::{self as hub, Live, Phase};
use crate::slint_ui::generated::{ObsBridge, ObsScene};
use crate::widgets::battery_page::{PER_PAGE, page_count, wheel_page};
use crate::widgets::notch_chrome::EMPTY_PAGE;

/// Tick period while recording runs or a click is armed.
const TICK: Duration = Duration::from_millis(250);

/// One scene cell as the bridge shows it.
#[derive(Clone, PartialEq)]
struct SceneRow {
    name: String,
    current: bool,
}

/// Everything the bridge receives, compared to push only what changed.
#[derive(Clone, PartialEq)]
struct View {
    connected: bool,
    recording_title: String,
    recording_state: String,
    recording_active: bool,
    can_pause: bool,
    pause_icon: String,
    pause_label: String,
    streaming_title: String,
    streaming_state: String,
    streaming_on: bool,
    streaming_warn: bool,
    broadcast_icon: String,
    scenes: Vec<SceneRow>,
    mark: String,
    empty_title: String,
    empty_hint: String,
    empty_icon: String,
    empty_action: String,
    empty_height: f64,
}

pub(crate) struct ObsPage {
    sample: Option<Phase>,
    shown: Option<View>,
    fit: FitHeight,
    confirm: Rc<RefCell<Confirm<bool>>>,
    page: Rc<Cell<usize>>,
    total: Rc<Cell<usize>>,
    shown_names: Rc<RefCell<Vec<String>>>,
    shown_current: Rc<RefCell<String>>,
    start: Instant,
    jump_to_current: bool,
}

impl Default for ObsPage {
    fn default() -> Self {
        let first = crate::widgets::notch_chrome::page_size(NotchView::Obs, false).1;
        let sample = std::env::var("VNOTCH_OBS_SAMPLE")
            .ok()
            .and_then(|value| sample_phase(&value));
        Self {
            sample,
            shown: None,
            fit: FitHeight::new(first),
            confirm: Rc::new(RefCell::new(Confirm::default())),
            page: Rc::new(Cell::new(0)),
            total: Rc::new(Cell::new(0)),
            shown_names: Rc::new(RefCell::new(Vec::new())),
            shown_current: Rc::new(RefCell::new(String::new())),
            start: Instant::now(),
            jump_to_current: false,
        }
    }
}

fn sample_phase(value: &str) -> Option<Phase> {
    let now = Instant::now();
    let running = |base_secs| Recording::Running {
        base_secs,
        since: now,
    };
    match value {
        "idle" => Some(Phase::Connected(Live {
            recording: Recording::Off,
            streaming: false,
            scenes: Vec::new(),
            scene: String::new(),
        })),
        "recording" => Some(Phase::Connected(Live {
            recording: running(125),
            streaming: false,
            scenes: Vec::new(),
            scene: String::new(),
        })),
        "paused" => Some(Phase::Connected(Live {
            recording: Recording::Paused { secs: 125 },
            streaming: false,
            scenes: Vec::new(),
            scene: String::new(),
        })),
        "live" => Some(Phase::Connected(Live {
            recording: running(42),
            streaming: true,
            scenes: Vec::new(),
            scene: String::new(),
        })),
        "scenes" => Some(Phase::Connected(Live {
            recording: running(42),
            streaming: false,
            scenes: vec![
                "Main".to_owned(),
                "Chat".to_owned(),
                "A very long scene name that must elide cleanly".to_owned(),
                "Gameplay".to_owned(),
                "Intro".to_owned(),
                "BRB".to_owned(),
                "Ending".to_owned(),
                "Slides".to_owned(),
            ],
            scene: "Main".to_owned(),
        })),
        "connecting" => Some(Phase::Connecting),
        "missing" => Some(Phase::Missing),
        "closed" => Some(Phase::Closed {
            ready: true,
            failed: false,
        }),
        "connect" => Some(Phase::Closed {
            ready: false,
            failed: false,
        }),
        "failed" => Some(Phase::Closed {
            ready: true,
            failed: true,
        }),
        "off" => Some(Phase::ServerOff),
        "refused" => Some(Phase::Refused),
        _ => None,
    }
}

fn empty_view(phase: &Phase) -> (String, String, String) {
    match phase {
        Phase::Connected(_) => (String::new(), String::new(), String::new()),
        Phase::Connecting => (i18n::tr("obs.connecting"), String::new(), String::new()),
        Phase::Missing => (
            i18n::tr("obs.missing"),
            i18n::tr("obs.missingHint"),
            String::new(),
        ),
        Phase::Closed { ready, failed } => {
            if *failed {
                let action = if *ready {
                    i18n::tr("obs.open")
                } else {
                    i18n::tr("obs.connect")
                };
                (
                    i18n::tr("obs.openFailedTitle"),
                    i18n::tr("obs.openFailed"),
                    action,
                )
            } else if *ready {
                (
                    i18n::tr("obs.closed"),
                    i18n::tr("obs.closedHint"),
                    i18n::tr("obs.open"),
                )
            } else {
                (
                    i18n::tr("obs.connectTitle"),
                    i18n::tr("obs.connectHint"),
                    i18n::tr("obs.connect"),
                )
            }
        }
        Phase::ServerOff => (
            i18n::tr("obs.serverOffTitle"),
            i18n::tr("obs.serverOff"),
            String::new(),
        ),
        Phase::Refused => (
            i18n::tr("obs.refusedTitle"),
            i18n::tr("obs.refused"),
            String::new(),
        ),
    }
}

fn ms_since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn empty_parts(phase: &Phase) -> (String, String, String, String, f64) {
    let (title, hint, action) = empty_view(phase);
    (
        title,
        hint,
        commands(icon_data::NAV_OBS).to_owned(),
        action,
        EMPTY_PAGE,
    )
}

impl ObsPage {
    fn build_view(&mut self, phase: &Phase, now: Instant, now_ms: f64) -> View {
        let recording_title = i18n::tr("obs.recording");
        let streaming_title = i18n::tr("obs.streaming");
        let broadcast_icon = commands(icon_data::BROADCAST).to_owned();
        let armed = self.confirm.borrow().pending(now_ms).is_some();
        if let Phase::Connected(live) = phase {
            if self.jump_to_current {
                if let Some(index) = live.scenes.iter().position(|name| name == &live.scene) {
                    self.page.set(index / PER_PAGE);
                }
                self.jump_to_current = false;
            }
            let recording = live.recording;
            let (rec_title, recording_state, recording_active, can_pause, pause_icon, pause_label) =
                match recording {
                    Recording::Off => (
                        recording_title.clone(),
                        i18n::tr("obs.off"),
                        false,
                        false,
                        String::new(),
                        String::new(),
                    ),
                    Recording::Running { .. } => {
                        let secs = recording.elapsed_secs(now).unwrap_or(0);
                        (
                            recording_title.clone(),
                            format_elapsed(Duration::from_secs(secs)),
                            true,
                            true,
                            commands(icon_data::PAUSE).to_owned(),
                            i18n::tr("media.pause"),
                        )
                    }
                    Recording::Paused { .. } => {
                        let secs = recording.elapsed_secs(now).unwrap_or(0);
                        (
                            i18n::tr("obs.pausedLabel"),
                            format_elapsed(Duration::from_secs(secs)),
                            true,
                            true,
                            commands(icon_data::PLAY).to_owned(),
                            i18n::tr("obs.resume"),
                        )
                    }
                };
            let (streaming_state, streaming_warn) = if armed {
                (
                    if live.streaming {
                        i18n::tr("obs.confirmStop")
                    } else {
                        i18n::tr("obs.confirmStart")
                    },
                    true,
                )
            } else if live.streaming {
                (i18n::tr("obs.onAir"), false)
            } else {
                (i18n::tr("obs.off"), false)
            };
            let total = live.scenes.len();
            let pages = page_count(total);
            let page = self.page.get().min(pages.saturating_sub(1));
            self.page.set(page);
            self.total.set(total);
            let start = page * PER_PAGE;
            let end = (start + PER_PAGE).min(total);
            let visible: Vec<SceneRow> = live
                .scenes
                .get(start..end)
                .unwrap_or(&[])
                .iter()
                .map(|name| SceneRow {
                    name: name.clone(),
                    current: name == &live.scene,
                })
                .collect();
            let mark = if pages > 1 {
                format!("{}/{}", page + 1, pages)
            } else {
                String::new()
            };
            *self.shown_names.borrow_mut() = visible.iter().map(|row| row.name.clone()).collect();
            *self.shown_current.borrow_mut() = live.scene.clone();
            return View {
                connected: true,
                recording_title: rec_title,
                recording_state,
                recording_active,
                can_pause,
                pause_icon,
                pause_label,
                streaming_title,
                streaming_state,
                streaming_on: live.streaming,
                streaming_warn,
                broadcast_icon,
                scenes: visible,
                mark,
                empty_title: String::new(),
                empty_hint: String::new(),
                empty_icon: String::new(),
                empty_action: String::new(),
                empty_height: 0.0,
            };
        }
        let (empty_title, empty_hint, empty_icon, empty_action, empty_height) = empty_parts(phase);
        self.page.set(0);
        self.total.set(0);
        self.shown_names.borrow_mut().clear();
        self.shown_current.borrow_mut().clear();
        View {
            connected: false,
            recording_title,
            recording_state: String::new(),
            recording_active: false,
            can_pause: false,
            pause_icon: String::new(),
            pause_label: String::new(),
            streaming_title,
            streaming_state: String::new(),
            streaming_on: false,
            streaming_warn: false,
            broadcast_icon,
            scenes: Vec::new(),
            mark: String::new(),
            empty_title,
            empty_hint,
            empty_icon,
            empty_action,
            empty_height,
        }
    }
}

impl NotchPage for ObsPage {
    fn id(&self) -> &'static str {
        "obs"
    }

    fn view(&self) -> NotchView {
        NotchView::Obs
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        if self.sample.is_some() {
            return;
        }
        let bridge = cx.ui.global::<ObsBridge<'_>>();

        let frames = cx.frames.clone();
        bridge.on_record_clicked(move || {
            if let Phase::Connected(live) = hub::phase() {
                match live.recording {
                    Recording::Off => hub::send(Command::StartRecord),
                    Recording::Running { .. } | Recording::Paused { .. } => {
                        hub::send(Command::StopRecord);
                    }
                }
            }
            frames.request();
        });

        let frames = cx.frames.clone();
        bridge.on_pause_clicked(move || {
            if let Phase::Connected(live) = hub::phase() {
                match live.recording {
                    Recording::Running { .. } => hub::send(Command::PauseRecord),
                    Recording::Paused { .. } => hub::send(Command::ResumeRecord),
                    Recording::Off => {}
                }
            }
            frames.request();
        });

        let frames = cx.frames.clone();
        let confirm = Rc::clone(&self.confirm);
        let start = self.start;
        bridge.on_stream_clicked(move || {
            if let Phase::Connected(live) = hub::phase() {
                let pressed = confirm
                    .borrow_mut()
                    .press(live.streaming, ms_since(start));
                if pressed == Press::Confirmed {
                    hub::send(if live.streaming {
                        Command::StopStream
                    } else {
                        Command::StartStream
                    });
                }
            }
            frames.request();
        });

        let frames = cx.frames.clone();
        let shown_names = Rc::clone(&self.shown_names);
        let shown_current = Rc::clone(&self.shown_current);
        bridge.on_scene_clicked(move |index| {
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            let name = shown_names.borrow().get(index).cloned();
            let current = shown_current.borrow().clone();
            if let Some(name) = name
                && name != current
            {
                hub::send(Command::SetScene(name));
            }
            frames.request();
        });

        let frames = cx.frames.clone();
        bridge.on_open_clicked(move || {
            hub::open();
            frames.request();
        });

        let frames = cx.frames.clone();
        let page = Rc::clone(&self.page);
        let total = Rc::clone(&self.total);
        bridge.on_wheel(move |delta| {
            let next = wheel_page(page.get(), total.get(), delta);
            if next != page.get() {
                page.set(next);
                frames.request();
            }
        });
    }

    fn size(&self, island: bool) -> (f64, f64) {
        let (width, _) = crate::widgets::notch_chrome::page_size(NotchView::Obs, island);
        (width, self.fit.get())
    }

    fn shown(&mut self, _cx: &PageCx<'_>, shown: bool) {
        if self.sample.is_none() {
            hub::watch(shown);
        }
        self.fit.release();
        self.confirm.borrow_mut().disarm();
        if shown {
            self.jump_to_current = true;
        }
    }

    fn sync(&mut self, cx: &PageCx<'_>, now: Instant) -> Wake {
        let now_ms = ms_since(self.start);
        let phase = self.sample.clone().unwrap_or_else(hub::phase);
        {
            let mut confirm = self.confirm.borrow_mut();
            confirm.expire(now_ms);
            if let Some(armed) = confirm.pending(now_ms) {
                let still = matches!(&phase, Phase::Connected(live) if live.streaming == armed);
                if !still {
                    confirm.disarm();
                }
            }
        }
        let armed = self.confirm.borrow().pending(now_ms).is_some();
        let running = matches!(
            &phase,
            Phase::Connected(Live {
                recording: Recording::Running { .. },
                ..
            })
        );
        let view = self.build_view(&phase, now, now_ms);

        let bridge = cx.ui.global::<ObsBridge<'_>>();
        if self.shown.as_ref() != Some(&view) {
            let old = self.shown.take();
            let old = old.as_ref();
            let changed = |pick: fn(&View) -> bool| old.is_none_or(|o| pick(o) != pick(&view));
            if changed(|v| v.connected) {
                bridge.set_connected(view.connected);
            }
            if old.is_none_or(|o| o.recording_title != view.recording_title) {
                bridge.set_recording_title(view.recording_title.clone().into());
            }
            if old.is_none_or(|o| o.recording_state != view.recording_state) {
                bridge.set_recording_state(view.recording_state.clone().into());
            }
            if changed(|v| v.recording_active) {
                bridge.set_recording_active(view.recording_active);
            }
            if changed(|v| v.can_pause) {
                bridge.set_can_pause(view.can_pause);
            }
            if old.is_none_or(|o| o.pause_icon != view.pause_icon) {
                bridge.set_pause_icon(view.pause_icon.clone().into());
            }
            if old.is_none_or(|o| o.pause_label != view.pause_label) {
                bridge.set_pause_label(view.pause_label.clone().into());
            }
            if old.is_none_or(|o| o.streaming_title != view.streaming_title) {
                bridge.set_streaming_title(view.streaming_title.clone().into());
            }
            if old.is_none_or(|o| o.streaming_state != view.streaming_state) {
                bridge.set_streaming_state(view.streaming_state.clone().into());
            }
            if changed(|v| v.streaming_on) {
                bridge.set_streaming_on(view.streaming_on);
            }
            if changed(|v| v.streaming_warn) {
                bridge.set_streaming_warn(view.streaming_warn);
            }
            if old.is_none_or(|o| o.broadcast_icon != view.broadcast_icon) {
                bridge.set_broadcast_icon(view.broadcast_icon.clone().into());
            }
            if old.is_none_or(|o| o.scenes != view.scenes) {
                let rows: Vec<ObsScene> = view
                    .scenes
                    .iter()
                    .map(|row| ObsScene {
                        name: row.name.as_str().into(),
                        current: row.current,
                    })
                    .collect();
                if let Some(model) = super::put_rows(&bridge.get_scenes(), rows) {
                    bridge.set_scenes(model);
                }
            }
            if old.is_none_or(|o| o.mark != view.mark) {
                bridge.set_mark(view.mark.clone().into());
            }
            if old.is_none_or(|o| o.empty_title != view.empty_title) {
                bridge.set_empty_title(view.empty_title.clone().into());
            }
            if old.is_none_or(|o| o.empty_hint != view.empty_hint) {
                bridge.set_empty_hint(view.empty_hint.clone().into());
            }
            if old.is_none_or(|o| o.empty_icon != view.empty_icon) {
                bridge.set_empty_icon(view.empty_icon.clone().into());
            }
            if old.is_none_or(|o| o.empty_action != view.empty_action) {
                bridge.set_empty_action(view.empty_action.clone().into());
            }
            if old.is_none_or(|o| (o.empty_height - view.empty_height).abs() > f64::EPSILON) {
                bridge.set_empty_height(view.empty_height as f32);
            }
            self.shown = Some(view);
        }
        self.fit.want(f64::from(bridge.get_page_height()));
        if running || armed {
            Wake::After(TICK)
        } else {
            Wake::Idle
        }
    }
}
