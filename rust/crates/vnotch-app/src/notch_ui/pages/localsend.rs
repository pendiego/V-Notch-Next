//! The LocalSend page on Slint: the devices the hub heard and what can be sent to the selected one (the clipboard,
//! picked files, files dropped on the notch). The hub (`localsend::hub`) owns discovery and the single transfer; this
//! file turns its snapshot into the strings and rows `ui/notch/pages/localsend.slint` draws, and routes the buttons.
//!
//! For the offscreen snapshot tool, `VNOTCH_LOCALSEND_SAMPLE=off|searching|nonet|ready|many|transfer` shows a canned
//! snapshot without touching the network (the app never sets it).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use vnotch_core::platform::shell_state::NotchView;

use super::{NotchPage, PageCx, set_rows};
use crate::localsend::hub::{Snapshot, Status, Transfer, TransferState, hub};
use crate::localsend::{self, DeviceKind, Phone};
use crate::notch_ui::bridge::Wake;
use crate::slint_ui::generated::{LocalSendBridge, LsDevice};
use crate::{clipboard_drop, i18n, icon_data};

/// Device tiles on one page.
const PER_PAGE: usize = 4;
/// How often the hub's generation and the dropped files are looked at while the page shows.
const POLL: Duration = Duration::from_millis(250);
/// Length of one pulse of the searching ring.
const PULSE: f32 = 1.6;
/// How long a refused send stays in the hint line.
const NOTICE_FOR: Duration = Duration::from_secs(5);

/// A refused send's text and when it was shown; set from the file dialog's thread too.
static NOTICE: Mutex<Option<(String, Instant)>> = Mutex::new(None);

fn set_notice(text: String) {
    *NOTICE.lock().unwrap_or_else(PoisonError::into_inner) = Some((text, Instant::now()));
}

fn notice() -> Option<String> {
    let mut slot = NOTICE.lock().unwrap_or_else(PoisonError::into_inner);
    if slot
        .as_ref()
        .is_some_and(|(_, at)| at.elapsed() > NOTICE_FOR)
    {
        *slot = None;
    }
    slot.as_ref().map(|(text, _)| text.clone())
}

/// What the callbacks need: the devices shown, the selection and the page.
#[derive(Default)]
struct Shared {
    phones: Vec<Phone>,
    selected: Option<u64>,
    page: usize,
}

impl Shared {
    /// The device a send goes to: the selected one, or the only one.
    fn target(&self) -> Option<&Phone> {
        let picked = self
            .selected
            .and_then(|id| self.phones.iter().find(|p| p.id == id));
        picked.or_else(|| (self.phones.len() == 1).then(|| &self.phones[0]))
    }
}

/// The page's model: the shared selection, what was last pushed and the searching ring's clock.
pub(crate) struct LocalSend {
    shared: Rc<RefCell<Shared>>,
    dirty: Rc<Cell<bool>>,
    devices: Rc<VecModel<LsDevice>>,
    generation: Option<u64>,
    searching: bool,
    started: Instant,
    saver: bool,
    sample: Option<Snapshot>,
}

impl Default for LocalSend {
    fn default() -> Self {
        Self {
            shared: Rc::default(),
            dirty: Rc::new(Cell::new(true)),
            devices: Rc::new(VecModel::default()),
            generation: None,
            searching: false,
            started: Instant::now(),
            saver: false,
            sample: std::env::var("VNOTCH_LOCALSEND_SAMPLE")
                .ok()
                .and_then(|s| sample(&s)),
        }
    }
}

fn phone(id: u64, alias: &str, model: Option<&str>, kind: DeviceKind) -> Phone {
    Phone {
        id,
        alias: alias.to_owned(),
        ip: std::net::Ipv4Addr::new(192, 168, 0, 10 + u8::try_from(id).unwrap_or(0)),
        port: localsend::PORT,
        https: true,
        kind,
        model: model.map(str::to_owned),
    }
}

/// The canned snapshot of `VNOTCH_LOCALSEND_SAMPLE`.
fn sample(name: &str) -> Option<Snapshot> {
    let phones = vec![
        phone(1, "Pixel 8 Pro", Some("Google"), DeviceKind::Mobile),
        phone(2, "Diego's iPhone", Some("Apple"), DeviceKind::Mobile),
        phone(3, "Office laptop", Some("Windows"), DeviceKind::Desktop),
        phone(4, "Browser tab", None, DeviceKind::Web),
        phone(5, "Galaxy Tab", Some("Samsung"), DeviceKind::Mobile),
    ];
    let me = "Brave Walrus".to_owned();
    let snap = |status, phones, transfer| Snapshot {
        status,
        me: me.clone(),
        phones,
        transfer,
    };
    Some(match name {
        "off" => snap(Status::Off, Vec::new(), None),
        "searching" => snap(Status::Searching, Vec::new(), None),
        "nonet" => snap(Status::NoNetwork, Vec::new(), None),
        "ready" => snap(Status::Ready, phones[..3].to_vec(), None),
        "many" => snap(Status::Ready, phones, None),
        "transfer" => {
            let transfer = Transfer {
                phone_id: 1,
                alias: "Pixel 8 Pro".to_owned(),
                label: "3 files".to_owned(),
                state: TransferState::Progress(42),
                started: Instant::now(),
            };
            snap(Status::Ready, phones[..3].to_vec(), Some(transfer))
        }
        _ => return None,
    })
}

fn icon_of(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Desktop | DeviceKind::Headless | DeviceKind::Server => icon_data::DEV_LAPTOP,
        DeviceKind::Web => icon_data::DEV_WEB,
        DeviceKind::Mobile | DeviceKind::Unknown => icon_data::DEV_PHONE,
    }
}

fn with_alias(key: &str, alias: &str) -> String {
    i18n::tr(key).replace("{0}", alias)
}

/// The transfer card's text, progress (below 0 without one), tone and whether it can be cancelled.
fn transfer_view(t: &Transfer) -> (String, f32, i32, bool) {
    match t.state {
        TransferState::Waiting => (with_alias("clipboard.sendWaiting", &t.alias), -1.0, 0, true),
        TransferState::Progress(p) => (
            with_alias("clipboard.sendProgress", &t.alias).replace("{1}", &p.to_string()),
            f32::from(p) / 100.0,
            0,
            true,
        ),
        TransferState::Done => (with_alias("clipboard.sendDone", &t.alias), -1.0, 1, false),
        TransferState::Failed(key) => (with_alias(key, &t.alias), -1.0, 2, false),
        TransferState::Cancelled => (with_alias("localsend.cancelled", &t.alias), -1.0, 2, false),
    }
}

fn page_count(devices: usize) -> usize {
    devices.div_ceil(PER_PAGE).max(1)
}

/// The label of a send of `paths`: the file's name, or the count.
fn files_label(paths: &[PathBuf]) -> String {
    match paths {
        [one] => one
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        _ => i18n::tr("localsend.labelFiles").replace("{0}", &paths.len().to_string()),
    }
}

/// Starts a send to `phone` and reports a refusal in the hint line.
fn start_send(phone: &Phone, items: Vec<localsend::Item>, label: String) {
    if items.is_empty() {
        set_notice(i18n::tr("localsend.emptyClipboard"));
        return;
    }
    if let Err(key) = hub().send(phone.id, items, label, None) {
        set_notice(with_alias(key, &phone.alias));
    }
}

/// Sends the clipboard's files, or else its text.
fn send_clipboard(phone: &Phone) {
    if let Some(files) = crate::clipboard_win32::current_files().filter(|f| !f.is_empty()) {
        let paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        start_send(phone, localsend::items(&files, None), files_label(&paths));
    } else if let Some(text) = crate::clipboard_win32::plain_text().filter(|t| !t.is_empty()) {
        start_send(
            phone,
            localsend::items(&[], Some(&text)),
            i18n::tr("localsend.labelText"),
        );
    } else {
        set_notice(i18n::tr("localsend.emptyClipboard"));
    }
}

fn send_paths(phone: &Phone, paths: &[PathBuf]) {
    start_send(
        phone,
        localsend::items_from_paths(paths),
        files_label(paths),
    );
}

/// Asks for files on a thread of its own, so the notch keeps ticking, and sends them to `phone`.
fn choose_files(phone: Phone) {
    let spawned = std::thread::Builder::new()
        .name("localsend-pick".to_owned())
        .spawn(move || {
            let paths = pick_files(&i18n::tr("localsend.chooseTitle"));
            if !paths.is_empty() {
                send_paths(&phone, &paths);
            }
        });
    if let Err(e) = spawned {
        crate::log::error("LOCALSEND", &e.to_string());
    }
}

/// The multi-select open dialog; nothing when cancelled or when it cannot open.
#[cfg(windows)]
fn pick_files(title: &str) -> Vec<PathBuf> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FILEOPENDIALOGOPTIONS, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
        FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    use windows::core::PCWSTR;

    // SAFETY: no pointer argument; a changed-mode failure leaves COM usable and needs no balancing call.
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let picked = (|| -> windows::core::Result<Vec<PathBuf>> {
        // SAFETY: `FileOpenDialog` is a registered class id; the interface is released by its wrapper.
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }?;
        let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        // SAFETY: `title` is NUL-terminated and outlives the call; the dialog copies it.
        unsafe {
            dialog.SetTitle(PCWSTR(title.as_ptr()))?;
            dialog.SetOptions(FILEOPENDIALOGOPTIONS(
                FOS_ALLOWMULTISELECT.0 | FOS_FILEMUSTEXIST.0 | FOS_FORCEFILESYSTEM.0,
            ))?;
            // A cancelled dialog returns an error: no files.
            dialog.Show(None)?;
            let items = dialog.GetResults()?;
            let mut out = Vec::new();
            for i in 0..items.GetCount()? {
                let name = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = name.to_string();
                CoTaskMemFree(Some(name.0.cast_const().cast()));
                out.extend(path.ok().map(PathBuf::from));
            }
            Ok(out)
        }
    })();
    if init {
        // SAFETY: balances the successful `CoInitializeEx` on this thread.
        unsafe { CoUninitialize() };
    }
    picked.unwrap_or_default()
}

#[cfg(not(windows))]
fn pick_files(_title: &str) -> Vec<PathBuf> {
    Vec::new()
}

/// Turns LocalSend on for good (applied and saved, like the tab order) and starts looking for devices.
fn turn_on() {
    if let Err(e) = crate::settings_ui::live::apply_change(|s| s.clipboard_localsend = true) {
        crate::log::error("LOCALSEND", &e);
    }
    hub().wake(true);
}

impl LocalSend {
    fn snapshot(&self) -> Snapshot {
        self.sample.clone().unwrap_or_else(|| hub().snapshot())
    }

    /// Pushes everything the snapshot and the local state decide.
    fn push(&self, cx: &PageCx<'_>, snap: &Snapshot) {
        let bridge = cx.ui.global::<LocalSendBridge<'_>>();
        let mut sh = self.shared.borrow_mut();
        sh.phones.clone_from(&snap.phones);
        let pages = page_count(sh.phones.len());
        sh.page = sh.page.min(pages - 1);
        let target = sh.target().map(|p| p.id);
        let rows = sh
            .phones
            .iter()
            .skip(sh.page * PER_PAGE)
            .take(PER_PAGE)
            .map(|p| LsDevice {
                alias: p.alias.as_str().into(),
                model: p.model.as_deref().unwrap_or_default().into(),
                icon: icon_of(p.kind).into(),
                selected: Some(p.id) == target,
            })
            .collect();
        set_rows(&self.devices, rows);
        bridge.set_mark(if pages < 2 {
            SharedString::new()
        } else {
            format!("{}/{pages}", sh.page + 1).into()
        });

        let (state, message, hint, button) = match snap.status {
            Status::Off => (0, "localsend.offMessage", "", "localsend.turnOn"),
            Status::Searching => (1, "localsend.searching", "localsend.searchHint", ""),
            Status::NoNetwork => (2, "clipboard.sendNoNetwork", "", "localsend.tryAgain"),
            Status::PortBusy => (2, "clipboard.sendPortBusy", "", "localsend.tryAgain"),
            Status::Ready => (3, "", "", ""),
        };
        let text = |key: &str| -> SharedString {
            if key.is_empty() {
                SharedString::new()
            } else {
                i18n::tr(key).into()
            }
        };
        bridge.set_state(state);
        bridge.set_message(text(message));
        bridge.set_hint(text(hint));
        bridge.set_button_label(text(button));
        bridge.set_me_text(
            i18n::tr("localsend.visibleAs")
                .replace("{0}", &snap.me)
                .into(),
        );

        let busy = snap.transfer.is_some();
        bridge.set_can_send(target.is_some() && !busy);
        let fallback = if target.is_some() {
            "localsend.dropHint"
        } else {
            "localsend.pickDevice"
        };
        bridge.set_action_hint(notice().unwrap_or_else(|| i18n::tr(fallback)).into());
        bridge.set_send_label(text("localsend.sendClipboard"));
        bridge.set_files_label(text("localsend.chooseFiles"));
        bridge.set_cancel_label(text("localsend.cancel"));

        bridge.set_has_transfer(busy);
        if let Some(t) = &snap.transfer {
            let (line, progress, tone, cancelable) = transfer_view(t);
            bridge.set_transfer_text(line.into());
            bridge.set_transfer_label(t.label.as_str().into());
            bridge.set_transfer_progress(progress);
            bridge.set_transfer_tone(tone);
            bridge.set_transfer_cancelable(cancelable);
        }
    }
}

impl NotchPage for LocalSend {
    fn id(&self) -> &'static str {
        "localsend"
    }

    fn view(&self) -> NotchView {
        NotchView::LocalSend
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        let bridge = cx.ui.global::<LocalSendBridge<'_>>();
        bridge.set_logo(icon_data::NAV_LOCALSEND.into());
        bridge.set_refresh_icon(icon_data::NAV_REFRESH.into());
        bridge.set_devices(ModelRc::from(Rc::clone(&self.devices)));

        let (shared, dirty, frames) = (
            Rc::clone(&self.shared),
            Rc::clone(&self.dirty),
            cx.frames.clone(),
        );
        bridge.on_wheel(move |delta| {
            let mut sh = shared.borrow_mut();
            let pages = page_count(sh.phones.len());
            let next = if delta > 0.0 {
                sh.page.saturating_sub(1)
            } else {
                (sh.page + 1).min(pages - 1)
            };
            if next != sh.page {
                sh.page = next;
                dirty.set(true);
                frames.request();
            }
        });
        let (shared, dirty, frames) = (
            Rc::clone(&self.shared),
            Rc::clone(&self.dirty),
            cx.frames.clone(),
        );
        bridge.on_device_clicked(move |i| {
            let mut sh = shared.borrow_mut();
            let index = sh.page * PER_PAGE + usize::try_from(i).unwrap_or(0);
            sh.selected = sh.phones.get(index).map(|p| p.id);
            dirty.set(true);
            frames.request();
        });
        let shared = Rc::clone(&self.shared);
        bridge.on_send_clipboard(move || {
            if let Some(phone) = shared.borrow().target() {
                send_clipboard(phone);
            }
        });
        let shared = Rc::clone(&self.shared);
        bridge.on_choose_files(move || {
            let phone = shared.borrow().target().cloned();
            if let Some(phone) = phone {
                choose_files(phone);
            }
        });
        bridge.on_refresh(|| hub().wake(true));
        bridge.on_primary(|| {
            // The button is "Turn on" while the setting is off, "Try again" otherwise.
            if hub().snapshot().status == Status::Off {
                turn_on();
            } else {
                hub().wake(true);
            }
        });
        bridge.on_cancel(|| hub().cancel());
        bridge.on_dismiss(|| hub().dismiss());
    }

    fn shown(&mut self, _cx: &PageCx<'_>, shown: bool) {
        let target = self.shared.borrow().target().map(|p| p.id);
        clipboard_drop::set_localsend_accepting(shown && self.sample.is_none(), target);
        if shown {
            self.generation = None;
            self.started = Instant::now();
            self.saver = crate::power::battery_now().is_battery_saver;
            if self.sample.is_none() {
                hub().wake(false);
            }
        }
    }

    fn sync(&mut self, cx: &PageCx<'_>, now: Instant) -> Wake {
        if self.sample.is_none() {
            // Only the active page ticks: keep the drop recipient in step with the selection shown.
            let target = self.shared.borrow().target().map(|p| p.id);
            clipboard_drop::set_localsend_accepting(true, target);
        }
        if let Some((id, files)) = clipboard_drop::take_localsend_drops() {
            let drops: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
            let phone = self.shared.borrow().phones.iter().find(|p| p.id == id).cloned();
            match phone {
                Some(phone) => send_paths(&phone, &drops),
                None => set_notice(i18n::tr("localsend.pickDevice")),
            }
            self.dirty.set(true);
        }
        let generation = if self.sample.is_some() {
            0
        } else {
            hub().generation()
        };
        if self.dirty.replace(false) || self.generation != Some(generation) || notice().is_some() {
            self.generation = Some(generation);
            let snap = self.snapshot();
            self.searching = snap.status == Status::Searching;
            self.push(cx, &snap);
        }
        if self.searching {
            let t = now.duration_since(self.started).as_secs_f32();
            let phase = if self.saver { 0.4 } else { (t % PULSE) / PULSE };
            cx.ui.global::<LocalSendBridge<'_>>().set_phase(phase);
            if !self.saver {
                return Wake::Frame;
            }
        }
        Wake::After(POLL)
    }
}

#[cfg(test)]
mod tests {
    use super::{PER_PAGE, Shared, files_label, page_count, phone, sample, transfer_view};
    use crate::localsend::DeviceKind;
    use crate::localsend::hub::TransferState;
    use std::path::PathBuf;

    #[test]
    fn five_devices_take_two_pages_and_none_still_one() {
        assert_eq!(page_count(0), 1);
        assert_eq!(page_count(PER_PAGE), 1);
        assert_eq!(page_count(PER_PAGE + 1), 2);
    }

    #[test]
    fn the_only_device_is_the_target_but_several_need_a_pick() {
        let a = phone(1, "A", None, DeviceKind::Mobile);
        let b = phone(2, "B", None, DeviceKind::Mobile);
        let mut sh = Shared {
            phones: vec![a.clone()],
            ..Shared::default()
        };
        assert_eq!(sh.target().map(|p| p.id), Some(1));
        sh.phones.push(b);
        assert!(sh.target().is_none());
        sh.selected = Some(2);
        assert_eq!(sh.target().map(|p| p.id), Some(2));
        sh.selected = Some(9);
        assert!(sh.target().is_none());
    }

    #[test]
    fn a_transfer_can_be_cancelled_only_while_it_runs() {
        let transfer = sample("transfer").and_then(|s| s.transfer);
        assert!(transfer.is_some());
        if let Some(mut t) = transfer {
            assert!(transfer_view(&t).3);
            assert!((transfer_view(&t).1 - 0.42).abs() < 1e-6);
            t.state = TransferState::Done;
            assert!(!transfer_view(&t).3);
        }
    }

    #[test]
    fn one_file_is_labelled_by_name() {
        assert_eq!(files_label(&[PathBuf::from("C:/x/photo.png")]), "photo.png");
    }
}
