//! Translation and model-download jobs: starting them, and applying the engine's events.

use std::time::{Duration, Instant};

use vnotch_core::translation::format_text;

use crate::i18n::tr;
use crate::log;

use crate::window_kit::popup::Host;

use super::bridge;
use super::math::percent_of;
use super::status::{Status, Tone, Transfer};
use super::wire::{Output, Wire, sync_error_key};
use super::{ResultFormat, Shown, TICK_MS, TICK_TIMER, Translation, set_download_active};

/// Events fetched from the engine per call.
const DRAIN_BATCH: usize = 64;
/// Download percentages at which progress is logged.
const MILESTONES: [u32; 4] = [25, 50, 75, 100];
/// Milliseconds of progress reports before a speed is shown.
const SPEED_WARMUP_MS: u128 = 500;

impl Translation {
    /// Translates the input into the target language. Empty input does nothing.
    pub(super) fn submit(&mut self, host: Host) {
        let text = self.input.text().to_owned();
        if text.trim().is_empty() {
            return;
        }
        self.refresh_model_status();
        if !self.model_installed {
            self.set_status(tr("translation.modelMissing"), Tone::Warning);
            return;
        }
        self.cancel_translation();
        self.clear_result();
        let request = bridge::translate_request(&text, &self.source, &self.target);
        match self.with_engine(|engine| engine.translate(&request)) {
            Ok(submitted) => match submitted.cached_json {
                Some(json) => {
                    log::info("TRANSLATION", "result served from cache");
                    self.apply_output(&json);
                }
                None => self.start_job(host, submitted.job_id, text.chars().count()),
            },
            Err(err) => self.fail_translation(sync_error_key(&err), &err.to_string()),
        }
    }

    fn start_job(&mut self, host: Host, job_id: u64, chars: usize) {
        self.active_job = Some(job_id);
        host.set_timer(TICK_TIMER, TICK_MS);
        self.status = Status::Working {
            since: Instant::now(),
        };
        log::info(
            "TRANSLATION",
            &format!(
                "translation {job_id} started: {chars} chars, {} -> {}",
                self.source, self.target
            ),
        );
    }

    /// Once a second while translating: refreshes the elapsed time and cancels a translation that
    /// ran past the timeout setting (the C# `CancelAfter(TranslationTimeoutSeconds)`).
    pub(super) fn on_tick(&mut self, host: Host) {
        let Status::Working { since } = self.status else {
            host.kill_timer(TICK_TIMER);
            return;
        };
        if self.active_job.is_none() {
            host.kill_timer(TICK_TIMER);
            return;
        }
        if since.elapsed() >= Duration::from_millis(u64::from(self.timeout_ms)) {
            host.kill_timer(TICK_TIMER);
            self.cancel_translation();
            self.preview = None;
            log::error("TRANSLATION", "translation timed out");
            self.set_status(tr("translation.timedOut"), Tone::Error);
        }
    }

    /// Starts the model download, or reports that the model is already there.
    pub(super) fn start_download(&mut self) {
        if self.download_job.is_some() {
            return;
        }
        self.refresh_model_status();
        if self.model_installed {
            self.set_status(tr("translation.modelReady"), Tone::Normal);
            return;
        }
        if !self.downloads_allowed {
            self.set_status(tr("translation.downloadBlocked"), Tone::Warning);
            return;
        }
        let store_id = self.model.store_id.clone();
        if !self.model.can_download() {
            log::error(
                "TRANSLATION",
                &format!("model {store_id} has no built-in download"),
            );
            self.set_status(tr("translation.downloadFailed"), Tone::Error);
            return;
        }
        match self.with_engine(|engine| engine.download_model(&store_id)) {
            Ok(job_id) => self.begin_download(&store_id, job_id),
            Err(err) => {
                log::error("TRANSLATION", &format!("download not started: {err}"));
                self.set_status(tr("translation.downloadFailed"), Tone::Error);
            }
        }
    }

    fn begin_download(&mut self, store_id: &str, job_id: u64) {
        self.download_job = Some(job_id);
        set_download_active(true);
        self.download_milestone = 0;
        self.transfer = Transfer::default();
        self.download_clock = None;
        log::info(
            "TRANSLATION",
            &format!("model {store_id} download {job_id} started"),
        );
    }

    /// Takes the engine's pending events and applies them, until none are left.
    pub(super) fn drain(&mut self, host: Host) {
        if self.active_job.is_none() {
            host.kill_timer(TICK_TIMER);
        }
        self.run_requests();
        self.take_imports();
        loop {
            let Some(batch) = self.drain_batch() else {
                return;
            };
            let count = batch.len();
            for event in batch {
                self.apply_event(event);
            }
            if count < DRAIN_BATCH {
                return;
            }
        }
    }

    fn drain_batch(&self) -> Option<Vec<Wire>> {
        let bytes = match self.engine.as_ref()?.drain_events_json(DRAIN_BATCH) {
            Ok(bytes) => bytes,
            Err(err) => {
                log::error("TRANSLATION", &format!("event drain failed: {err}"));
                return None;
            }
        };
        match serde_json::from_slice::<Vec<Wire>>(&bytes) {
            Ok(events) => Some(events),
            Err(err) => {
                log::error("TRANSLATION", &format!("undecodable engine event: {err}"));
                None
            }
        }
    }

    fn apply_event(&mut self, event: Wire) {
        match event {
            Wire::Started { job_id } => {
                log::info("TRANSLATION", &format!("engine job {job_id} running"));
            }
            Wire::Preview { job_id, text } => {
                if self.is_translation(job_id) {
                    self.preview = Some(text);
                }
            }
            Wire::Completed {
                job_id,
                output_json,
            } => self.on_completed(job_id, &output_json),
            Wire::Failed {
                job_id,
                code,
                detail,
            } => self.on_failed(job_id, &code, &detail),
            Wire::Cancelled { job_id } => self.on_cancelled(job_id),
            Wire::Progress {
                job_id,
                downloaded_bytes,
                total_bytes,
            } => self.on_progress(job_id, downloaded_bytes, total_bytes),
            Wire::StateChanged { status } => {
                log::info("TRANSLATION", &format!("engine state: {status}"));
            }
        }
    }

    fn on_completed(&mut self, job_id: u64, output_json: &str) {
        if self.is_download(job_id) {
            self.finish_download();
        } else if self.is_translation(job_id) {
            let elapsed = self.working_elapsed().unwrap_or_default();
            self.active_job = None;
            self.apply_output(output_json);
            log::info(
                "TRANSLATION",
                &format!(
                    "translation {job_id} finished in {} ms",
                    elapsed.as_millis()
                ),
            );
        }
    }

    fn on_failed(&mut self, job_id: u64, code: &str, detail: &str) {
        if self.is_download(job_id) {
            self.fail_download(code, detail);
        } else if self.is_translation(job_id) {
            self.fail_translation(code, detail);
        }
    }

    fn on_cancelled(&mut self, job_id: u64) {
        if self.is_download(job_id) {
            self.download_job = None;
            set_download_active(false);
            log::info("TRANSLATION", "model download cancelled");
            self.set_status(tr("translation.downloadCancelled"), Tone::Normal);
        } else if self.is_translation(job_id) {
            self.active_job = None;
            log::info("TRANSLATION", "translation cancelled");
            self.set_status(tr("translation.cancelled"), Tone::Normal);
        }
    }

    fn on_progress(&mut self, job_id: u64, downloaded: u64, total: u64) {
        if !self.is_download(job_id) {
            return;
        }
        let percent = percent_of(downloaded, total);
        let (started, base) = *self
            .download_clock
            .get_or_insert((Instant::now(), downloaded));
        let millis = started.elapsed().as_millis();
        let bytes_per_second = if millis >= SPEED_WARMUP_MS {
            u64::try_from(u128::from(downloaded.saturating_sub(base)) * 1000 / millis).unwrap_or(0)
        } else {
            0
        };
        self.transfer = Transfer {
            percent,
            downloaded,
            total,
            bytes_per_second,
        };
        while let Some(&mark) = MILESTONES.get(self.download_milestone) {
            if percent < mark {
                break;
            }
            log::info("TRANSLATION", &format!("model download reached {mark}%"));
            self.download_milestone += 1;
        }
    }

    fn finish_download(&mut self) {
        self.download_job = None;
        set_download_active(false);
        self.refresh_model_status();
        if self.model_installed {
            log::info("TRANSLATION", "model download finished");
            self.set_status(tr("translation.modelReady"), Tone::Normal);
        } else {
            log::error("TRANSLATION", "model files missing after download");
            self.set_status(tr("translation.modelInvalid"), Tone::Error);
        }
    }

    fn fail_download(&mut self, code: &str, detail: &str) {
        self.download_job = None;
        set_download_active(false);
        log::error(
            "TRANSLATION",
            &format!("model download failed ({code}): {detail}"),
        );
        let key = if code == "translation.failed" {
            "translation.downloadFailed"
        } else {
            code
        };
        self.set_status(tr(key), Tone::Error);
    }

    fn fail_translation(&mut self, key: &str, detail: &str) {
        self.active_job = None;
        self.preview = None;
        log::error(
            "TRANSLATION",
            &format!("translation failed ({key}): {detail}"),
        );
        self.set_status(tr(key), Tone::Error);
    }

    /// Shows a translation payload as the result, with a note for anything the model may have changed.
    fn apply_output(&mut self, json: &str) {
        let output = match serde_json::from_str::<Output>(json) {
            Ok(output) => output,
            Err(err) => {
                self.fail_translation("translation.failed", &format!("unreadable output: {err}"));
                return;
            }
        };
        let display = match self.format {
            ResultFormat::Formatted => format_text(&output.translated_text),
            ResultFormat::Verbatim => output.translated_text.clone(),
        };
        let (note, tone) = notes_for(&output);
        self.result = Some(Shown {
            raw: output.translated_text,
            display,
        });
        self.preview = None;
        self.result_scroll = 0.0;
        self.status = Status::Text { text: note, tone };
    }

    fn working_elapsed(&self) -> Option<Duration> {
        match self.status {
            Status::Working { since } => Some(since.elapsed()),
            _ => None,
        }
    }

    fn is_translation(&self, job_id: u64) -> bool {
        self.active_job == Some(job_id)
    }

    fn is_download(&self, job_id: u64) -> bool {
        self.download_job == Some(job_id)
    }
}

/// The note under a finished result and its colour. Warnings name facts or dates the model may have changed.
fn notes_for(output: &Output) -> (String, Tone) {
    let mut notes = Vec::new();
    let mut tone = Tone::Normal;
    if !output.weekdays_preserved {
        notes.push(tr("translation.checkDates"));
        tone = Tone::Warning;
    }
    if !output.literals_preserved {
        notes.push(tr("translation.checkFacts"));
        tone = Tone::Warning;
    }
    if output.used_cpu_fallback {
        notes.push(tr("translation.cpuFallback"));
    }
    (notes.join(" · "), tone)
}
