//! The LocalSend page on Slint: the devices the hub heard and what can be sent to the selected one (the clipboard,
//! picked files, files dropped on the notch). The hub (`localsend::hub`) owns discovery and the single transfer; this
//! file turns its snapshot into the strings and rows `ui/notch/pages/localsend.slint` draws, and routes the buttons.
//!
//! For the offscreen snapshot tool, `VNOTCH_LOCALSEND_SAMPLE=off|searching|nonet|ready|many|transfer|drag|pairing` shows
//! a canned snapshot without touching the network (the app never sets it); `drag` is `ready` with a file drag over
//! it, `pairing` is `ready` with the pairing panel open.
//! `pin` and `pin-wrong` are `ready` with a send the device asked a PIN for; `incoming-asking`, `-asking-text`,
//! `-receiving`, `-done`, `-done-text`, `-failed` and `-cancelled` show the card of a receive.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use slint::winit_030::WinitWindowAccessor;
use vnotch_core::platform::shell_state::NotchView;

use super::localsend_incoming as incoming;
use super::{NotchPage, PageCx, set_rows};
use crate::localsend::hub::{Snapshot, Status, Transfer, TransferState, hub};
use crate::localsend::incoming::{Incoming, IncomingState, Offer, Saved};
use crate::localsend::{self, DeviceKind, Phone};
use crate::notch_ui::bridge::Wake;
use crate::slint_ui::generated::{LocalSendBridge, LsDevice, NotchBridge};
use crate::{clipboard_drop, i18n, icon_data};

/// Device tiles on one page.
const PER_PAGE: usize = 4;
/// How often the hub's generation and the dropped files are looked at while the page shows.
const POLL: Duration = Duration::from_millis(250);
/// Length of one pulse of the searching ring.
const PULSE: f32 = 1.6;
/// How long a refused send stays in the hint line.
const NOTICE_FOR: Duration = Duration::from_secs(5);
/// How long the Copy button of a received message says "Copied".
const COPIED_FOR: Duration = Duration::from_secs(2);
/// Longest file name shown in the send button before it is cut to keep the extension.
const NAME_CHARS: usize = 24;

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

/// What the send button would take from the clipboard, in the order `send_clipboard` picks it: files first, then
/// text.
#[derive(Clone, Debug, PartialEq)]
enum Clip {
    Nothing,
    Text,
    Files(Vec<PathBuf>),
}

/// What the callbacks need: the devices shown, the selection and the page.
#[derive(Default)]
struct Shared {
    phones: Vec<Phone>,
    /// Devices kept in their slot during a drag although the hub no longer lists them.
    gone: Vec<u64>,
    selected: Option<u64>,
    page: usize,
    /// The receive the card shows, by id: its buttons answer that one and no later offer.
    incoming: Option<u64>,
    /// What the receive that is done left, for the card's Open, Show in folder and Copy.
    done: Option<Saved>,
    pin_error: Option<String>,
    /// The devices listed when the pairing panel opened, while it is up.
    pairing: Option<Vec<u64>>,
}

impl Shared {
    /// The device a send goes to: the selected one, or the only one; never one that is gone.
    fn target(&self) -> Option<&Phone> {
        let live = |p: &&Phone| !self.gone.contains(&p.id);
        let picked = self
            .selected
            .and_then(|id| self.phones.iter().find(|p| p.id == id))
            .filter(live);
        picked.or_else(|| (self.phones.len() == 1).then(|| &self.phones[0]).filter(live))
    }

    /// Takes the hub's devices, keeping the tiles where they are: shown devices keep their slot with the new data, new
    /// ones are appended, and gone ones are dropped, or with `keep_gone` kept in their slot and listed in `gone`.
    fn merge_keeping_slots(&mut self, phones: &[Phone], keep_gone: bool) {
        self.gone.clear();
        if self.phones.is_empty() {
            self.phones.extend_from_slice(phones);
        } else {
            let gone = &mut self.gone;
            self.phones.retain_mut(|shown| {
                let Some(fresh) = phones.iter().find(|p| p.id == shown.id) else {
                    if keep_gone {
                        gone.push(shown.id);
                    }
                    return keep_gone;
                };
                shown.clone_from(fresh);
                true
            });
            let new: Vec<Phone> = phones
                .iter()
                .filter(|p| !self.phones.iter().any(|s| s.id == p.id))
                .cloned()
                .collect();
            self.phones.extend(new);
        }
        self.page = self.page.min(page_count(self.phones.len()) - 1);
    }

    /// The devices on the shown page, in tile order.
    fn shown(&self) -> impl Iterator<Item = &Phone> {
        self.phones.iter().skip(self.page * PER_PAGE).take(PER_PAGE)
    }

    /// Closes the pairing panel once a device that was not listed when it opened shows up, and picks it: the phone
    /// that just scanned the code is the one the user wants to send to.
    fn end_pairing_on_new_device(&mut self) {
        let Some(known) = &self.pairing else {
            return;
        };
        let Some(index) = self
            .phones
            .iter()
            .position(|p| !known.contains(&p.id))
        else {
            return;
        };
        self.selected = Some(self.phones[index].id);
        self.page = index / PER_PAGE;
        self.pairing = None;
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
    sample_drag: bool,
    dragging: bool,
    drag_pushed: bool,
    busy: Cell<bool>,
    /// The pairing URL last drawn and its QR, so it is encoded once per URL.
    qr: RefCell<(String, Option<Image>)>,
    height: Cell<Option<f64>>,
    /// The files listed on the card of an offer.
    names: Rc<VecModel<SharedString>>,
    copied_at: Rc<Cell<Option<Instant>>>,
    visible: Cell<bool>,
    /// A PIN field is up.
    pin_keys: Cell<bool>,
    /// The user clicked into the PIN field: only then does it take the keyboard, never by just appearing.
    pin_armed: Rc<Cell<bool>>,
    /// Whether the PIN card was up at the last push and how many tries it had refused, to empty the field when a
    /// new try is asked for.
    pin_seen: Cell<Option<bool>>,
    /// The card changes by the clock (the time left, the "Copied" label), so it is pushed again at every poll.
    ticking: Cell<bool>,
    /// The clipboard sequence it was last read at and what it held, for the send button's label.
    clip: RefCell<(Option<u32>, Clip)>,
}

impl Default for LocalSend {
    fn default() -> Self {
        let sample_name = std::env::var("VNOTCH_LOCALSEND_SAMPLE").ok();
        Self {
            shared: Rc::new(RefCell::new(Shared {
                selected: (sample_name.as_deref() == Some("drag")).then_some(2),
                pairing: (sample_name.as_deref() == Some("pairing")).then(|| vec![1, 2, 3]),
                ..Shared::default()
            })),
            dirty: Rc::new(Cell::new(true)),
            devices: Rc::new(VecModel::default()),
            generation: None,
            searching: false,
            started: Instant::now(),
            saver: false,
            sample: sample_name.as_deref().and_then(sample),
            sample_drag: sample_name.as_deref() == Some("drag"),
            dragging: false,
            drag_pushed: false,
            busy: Cell::new(false),
            qr: RefCell::new((String::new(), None)),
            height: Cell::new(None),
            names: Rc::new(VecModel::default()),
            copied_at: Rc::new(Cell::new(None)),
            visible: Cell::new(false),
            pin_keys: Cell::new(false),
            pin_armed: Rc::new(Cell::new(false)),
            pin_seen: Cell::new(None),
            ticking: Cell::new(false),
            clip: RefCell::new((
                None,
                if sample_name.is_some() {
                    Clip::Text
                } else {
                    Clip::Nothing
                },
            )),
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
        address: "172.16.192.175".to_owned(),
        pair_url: "http://172.16.192.175:53317/".to_owned(),
        phones,
        transfer,
        incoming: None,
    };
    let pin = |wrong| Transfer {
        phone_id: 1,
        alias: "Pixel 8 Pro".to_owned(),
        label: "3 files".to_owned(),
        state: TransferState::PinNeeded { wrong },
        started: Instant::now(),
    };
    Some(match name {
        "off" => snap(Status::Off, Vec::new(), None),
        "searching" => snap(Status::Searching, Vec::new(), None),
        "nonet" => snap(Status::NoNetwork, Vec::new(), None),
        "ready" | "drag" | "pairing" => snap(Status::Ready, phones[..3].to_vec(), None),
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
        "pin" | "pin-wrong" => snap(
            Status::Ready,
            phones[..3].to_vec(),
            Some(pin(name == "pin-wrong")),
        ),
        _ => Snapshot {
            incoming: Some(sample_incoming(name)?),
            ..snap(Status::Ready, phones[..3].to_vec(), None)
        },
    })
}

#[allow(clippy::too_many_lines, reason = "one arm per canned receive state")]
fn sample_incoming(name: &str) -> Option<Incoming> {
    const MESSAGE: &str = "Hi! Here is the address of the event and the booking code you asked for yesterday: \
        BOOK-48213-XK. Please arrive 15 minutes early, the queue is slow and they do not let anyone in after it \
        starts. Tell me if anything changes.";
    let started = Instant::now()
        .checked_sub(Duration::from_secs(36))
        .unwrap_or_else(Instant::now);
    let files = |files: usize, bytes: u64, names: &[&str]| Offer {
        files,
        bytes,
        names: names.iter().map(|n| (*n).to_owned()).collect(),
        text: None,
    };
    let album = || {
        files(
            5,
            50_540_000,
            &["holiday/IMG_20241221_101500.jpg", "holiday/IMG_2.jpg", "notes.txt"],
        )
    };
    let message = || Offer {
        files: 0,
        bytes: 0,
        names: Vec::new(),
        text: Some(MESSAGE.to_owned()),
    };
    let downloads = PathBuf::from(r"C:\Users\Diego\Downloads");
    let asking = IncomingState::Asking {
        until: started + Duration::from_secs(120),
    };
    let (offer, state) = match name {
        "incoming-asking" => (album(), asking),
        "incoming-asking-text" => (message(), asking),
        "incoming-receiving" => (album(), IncomingState::Receiving { percent: 42, done: 2 }),
        "incoming-done" => (
            files(1, 2_516_582, &["photo.png"]),
            IncomingState::Done(Saved {
                files: vec![downloads.join("photo.png")],
                dir: downloads,
                failed: 0,
                text: None,
            }),
        ),
        "incoming-done-text" => (
            message(),
            IncomingState::Done(Saved {
                dir: downloads,
                files: Vec::new(),
                failed: 0,
                text: Some(MESSAGE.to_owned()),
            }),
        ),
        "incoming-failed" => (album(), IncomingState::Failed("clipboard.sendGone")),
        "incoming-cancelled" => (album(), IncomingState::Cancelled),
        _ => return None,
    };
    Some(Incoming {
        id: 1,
        alias: "Pixel 8 Pro".to_owned(),
        kind: DeviceKind::Mobile,
        offer,
        state,
        started,
    })
}

fn icon_of(kind: DeviceKind) -> &'static str {
    let icon = match kind {
        DeviceKind::Desktop | DeviceKind::Headless | DeviceKind::Server => icon_data::DEV_LAPTOP,
        DeviceKind::Web => icon_data::DEV_WEB,
        DeviceKind::Mobile | DeviceKind::Unknown => icon_data::DEV_PHONE,
    };
    super::svg::commands(icon)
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
        TransferState::PinNeeded { .. } => {
            (with_alias("localsend.pinTitle", &t.alias), -1.0, 0, false)
        }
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

/// The clipboard's sendable content now; `None` when the clipboard is held by another process, to retry later.
fn read_clip() -> Option<Clip> {
    let files = crate::clipboard_win32::current_files()?;
    if !files.is_empty() {
        return Some(Clip::Files(files.into_iter().map(PathBuf::from).collect()));
    }
    Some(if crate::clipboard_win32::has_text() {
        Clip::Text
    } else {
        Clip::Nothing
    })
}

/// `name` cut to fit the send button, keeping a short extension: a long name keeps its start and its `.ext`.
fn short_name(name: &str) -> String {
    if name.chars().count() <= NAME_CHARS {
        return name.to_owned();
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| e.chars().count() <= 5);
    match ext {
        Some(ext) => {
            let tail = format!("….{ext}");
            let head: String = name.chars().take(NAME_CHARS - tail.chars().count()).collect();
            format!("{head}{tail}")
        }
        None => {
            let head: String = name.chars().take(NAME_CHARS - 1).collect();
            format!("{head}…")
        }
    }
}

/// The send button's label and whether it can send what the clipboard holds.
fn clip_label(clip: &Clip) -> (String, bool) {
    match clip {
        Clip::Nothing => (i18n::tr("localsend.nothingCopied"), false),
        Clip::Text => (i18n::tr("localsend.sendText"), true),
        Clip::Files(paths) if paths.len() == 1 => (
            i18n::tr("localsend.sendFile").replace("{0}", &short_name(&files_label(paths))),
            true,
        ),
        Clip::Files(paths) => (
            i18n::tr("localsend.sendFiles").replace("{0}", &paths.len().to_string()),
            true,
        ),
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

fn send_clipboard(phone: &Phone) {
    if let Some(files) = crate::clipboard_win32::current_files().filter(|f| !f.is_empty()) {
        let paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        send_paths_off_thread(phone.clone(), paths);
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
    let exports: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    start_send(phone, localsend::items(&exports, None), files_label(paths));
}

fn send_paths_off_thread(phone: Phone, paths: Vec<PathBuf>) {
    let spawned = std::thread::Builder::new()
        .name("localsend-send".to_owned())
        .spawn(move || send_paths(&phone, &paths));
    if let Err(e) = spawned {
        crate::log::error("LOCALSEND", &e.to_string());
    }
}

/// Asks for files on a thread of its own, so the notch keeps ticking, and sends them to `phone`.
fn choose_files(phone: Phone) {
    let spawned = std::thread::Builder::new()
        .name("localsend-pick".to_owned())
        .spawn(move || {
            let paths = pick_files(&i18n::tr("localsend.chooseTitle"));
            if !paths.is_empty() {
                start_send(
                    &phone,
                    localsend::items_from_paths(&paths),
                    files_label(&paths),
                );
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
    /// The shown device tiles in screen pixels with their device, the map a drop is resolved against.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "a handful of tiles on a screen fit f32 and i32"
    )]
    fn tile_rects(&self, cx: &PageCx<'_>) -> Vec<([i32; 4], clipboard_drop::Slot)> {
        let window = cx.ui.window();
        // The client area's origin: tile offsets are client-relative, so a native frame must not shift them.
        let Some(pos) = window.with_winit_window(|w| w.inner_position().ok()).flatten() else {
            return Vec::new();
        };
        let scale = window.scale_factor();
        let notch = cx.ui.global::<NotchBridge<'_>>();
        let tiles = cx.ui.global::<LocalSendBridge<'_>>();
        let (row_top, height, gap) = (tiles.get_tile_top(), tiles.get_tile_height(), tiles.get_tile_gap());
        let tile_x = tiles.get_tile_x();
        let slot = tiles.invoke_tile_slot(notch.get_page_w());
        let px = |dip: f32, origin: i32| origin + (dip * scale).round() as i32;
        let sh = self.shared.borrow();
        sh.shown()
            .enumerate()
            .map(|(i, p)| {
                let left = notch.get_notch_x() + tile_x + i as f32 * slot;
                let top = notch.get_notch_y() + row_top;
                let rect = [
                    px(left, pos.x),
                    px(top, pos.y),
                    px(left + slot - gap, pos.x),
                    px(top + height, pos.y),
                ];
                (rect, if sh.gone.contains(&p.id) { clipboard_drop::Slot::Gone } else { clipboard_drop::Slot::Live(p.id) })
            })
            .collect()
    }

    /// Hands the drop target the selection and the rows as pushed; none while a send runs, which refuses the drag.
    fn publish_recipients(&self, cx: &PageCx<'_>) {
        if self.busy.get() {
            clipboard_drop::set_localsend_recipients(None, Vec::new());
            return;
        }
        let target = self.shared.borrow().target().map(|p| p.id);
        clipboard_drop::set_localsend_recipients(target, self.tile_rects(cx));
    }

    /// The QR of `url`, encoded again only when the URL changed; `None` for an empty or oversized URL.
    fn qr_image(&self, url: &str) -> Option<Image> {
        let mut cache = self.qr.borrow_mut();
        if cache.0 != url {
            let bgra = crate::qr_encode::encode(url).map(|m| crate::qr_encode::to_bgra(&m));
            cache.1 = bgra.map(|b| {
                // Black on white only, so the BGRA bytes are the RGBA bytes.
                let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(b.width.max(1), b.height.max(1));
                let out = buf.make_mut_bytes();
                let n = out.len().min(b.pixels.len());
                out[..n].copy_from_slice(&b.pixels[..n]);
                Image::from_rgba8(buf)
            });
            cache.0 = url.to_owned();
        }
        cache.1.clone()
    }

    fn snapshot(&self) -> Snapshot {
        self.sample.clone().unwrap_or_else(|| hub().snapshot())
    }

    /// Pushes everything the snapshot and the local state decide.
    fn push(&self, cx: &PageCx<'_>, snap: &Snapshot) {
        let bridge = cx.ui.global::<LocalSendBridge<'_>>();
        let mut sh = self.shared.borrow_mut();
        sh.merge_keeping_slots(&snap.phones, self.dragging);
        sh.end_pairing_on_new_device();
        let pages = page_count(sh.phones.len());
        let target = sh.target().map(|p| p.id);
        let alias = sh.target().map(|p| p.alias.clone());
        let rows = sh
            .shown()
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
        bridge.set_page_back(sh.page > 0);
        bridge.set_page_forward(sh.page + 1 < pages);

        let qr = if matches!(snap.status, Status::Searching | Status::Ready) {
            self.qr_image(&snap.pair_url)
        } else {
            None
        };
        let pairing = sh.pairing.is_some()
            && snap.status == Status::Ready
            && qr.is_some()
            && snap.transfer.is_none()
            && snap.incoming.is_none()
            && !self.dragging;
        let (state, message, hint, button) = match snap.status {
            Status::Off => (0, "localsend.offMessage", "", "localsend.turnOn"),
            Status::Searching => (1, "localsend.searching", "localsend.searchHint", ""),
            Status::NoNetwork => (2, "clipboard.sendNoNetwork", "", "localsend.tryAgain"),
            Status::PortBusy => (2, "clipboard.sendPortBusy", "", "localsend.tryAgain"),
            Status::Ready => (3, if pairing { "localsend.pairPhone" } else { "" }, "", ""),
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
        bridge.set_address_hint(if matches!(snap.status, Status::Searching | Status::Ready) && !snap.address.is_empty() {
            i18n::tr("localsend.addressHint")
                .replace("{0}", &snap.address)
                .into()
        } else {
            SharedString::new()
        });
        bridge.set_qr_on(qr.is_some());
        bridge.set_qr_open(pairing);
        bridge.set_pair_label(text("localsend.pairPhone"));
        bridge.set_pair_done_label(text("localsend.pairDone"));
        if let Some(img) = qr {
            bridge.set_qr(img);
        }
        bridge.set_button_label(text(button));
        bridge.set_me_text(
            i18n::tr("localsend.visibleAs")
                .replace("{0}", &snap.me)
                .into(),
        );

        let has_transfer = snap.transfer.is_some();
        // As the hub decides: only an offer that waits or is being saved holds the slot, not an ended card.
        let receiving = snap.incoming.as_ref().is_some_and(|x| !x.state.ended());
        self.busy.set(
            receiving
                || snap.transfer.as_ref().is_some_and(|t| {
                    !t.state.ended() || matches!(t.state, TransferState::PinNeeded { .. })
                }),
        );
        bridge.set_can_send(target.is_some() && !has_transfer && !receiving);
        let fallback = if target.is_some() {
            "localsend.dropHint"
        } else {
            "localsend.pickDevice"
        };
        bridge.set_action_hint(notice().unwrap_or_else(|| i18n::tr(fallback)).into());
        let (send_label, clip_ready) = clip_label(&self.clip.borrow().1);
        bridge.set_send_label(send_label.into());
        bridge.set_clip_ready(clip_ready);
        bridge.set_drop_label(
            match &alias {
                Some(alias) => with_alias("localsend.dropTo", alias),
                None => i18n::tr("localsend.dropOnDevice"),
            }
            .into(),
        );
        bridge.set_files_label(text("localsend.chooseFiles"));
        bridge.set_cancel_label(text("localsend.cancel"));

        bridge.set_has_transfer(has_transfer);
        if let Some(t) = &snap.transfer {
            let (line, progress, tone, cancelable) = transfer_view(t);
            bridge.set_transfer_text(line.into());
            bridge.set_transfer_label(t.label.as_str().into());
            bridge.set_transfer_progress(progress);
            bridge.set_transfer_tone(tone);
            bridge.set_transfer_cancelable(cancelable);
        }

        let card = incoming::view(snap.incoming.as_ref(), Instant::now());
        let copied = self.copied_at.get().is_some_and(|at| at.elapsed() < COPIED_FOR);
        self.ticking.set(card.kind == incoming::ASKING || copied);
        sh.incoming = snap.incoming.as_ref().map(|i| i.id);
        sh.done = match snap.incoming.as_ref().map(|i| &i.state) {
            Some(IncomingState::Done(saved)) => Some(saved.clone()),
            _ => None,
        };
        bridge.set_in_kind(card.kind);
        bridge.set_in_title(card.title.into());
        bridge.set_in_summary(card.summary.into());
        bridge.set_in_size(card.size.into());
        set_rows(&self.names, card.names.into_iter().map(SharedString::from).collect());
        bridge.set_in_text(card.text.into());
        bridge.set_in_location(card.location.into());
        bridge.set_in_progress(card.progress);
        bridge.set_in_percent(card.percent.into());
        bridge.set_in_expires(card.expires.into());
        bridge.set_in_expiring(card.expiring);
        bridge.set_in_can_open(card.can_open);
        bridge.set_in_can_show(card.can_show);
        bridge.set_in_can_copy(card.can_copy);
        bridge.set_accept_label(text("localsend.accept"));
        bridge.set_decline_label(text("localsend.decline"));
        bridge.set_open_label(text("localsend.open"));
        bridge.set_show_label(text("localsend.showInFolder"));
        bridge.set_copy_label(text(if copied { "localsend.copied" } else { "localsend.copyText" }));

        let pin = snap
            .transfer
            .as_ref()
            .filter(|_| snap.incoming.is_none() && snap.status == Status::Ready)
            .and_then(|t| match t.state {
                TransferState::PinNeeded { wrong } => Some((t, wrong)),
                _ => None,
            });
        let tries = pin.map(|(_, wrong)| wrong);
        if self.pin_seen.replace(tries) != tries && tries.is_some() {
            bridge.set_pin_text(SharedString::new());
            sh.pin_error = None;
        }
        self.pin_keys.set(pin.is_some() && self.sample.is_none());
        if pin.is_none() {
            self.pin_armed.set(false);
        }
        bridge.set_pin_on(pin.is_some());
        bridge.set_pin_hint(text("localsend.pinHint"));
        bridge.set_pin_send_label(text("localsend.pinSend"));
        if let Some((t, wrong)) = pin {
            bridge.set_pin_title(with_alias("localsend.pinTitle", &t.alias).into());
            bridge.set_pin_error(if wrong {
                text("localsend.pinWrong")
            } else {
                sh.pin_error.clone().unwrap_or_default().into()
            });
        }
        self.height.set(Some(f64::from(bridge.get_page_height())));
    }
}

impl NotchPage for LocalSend {
    fn id(&self) -> &'static str {
        "localsend"
    }

    fn view(&self) -> NotchView {
        NotchView::LocalSend
    }

    fn size(&self, island: bool) -> (f64, f64) {
        let (width, tier) = crate::widgets::notch_chrome::page_size(NotchView::LocalSend, island);
        (width, self.height.get().unwrap_or(tier))
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        let bridge = cx.ui.global::<LocalSendBridge<'_>>();
        bridge.set_logo(icon_data::NAV_LOCALSEND.into());
        bridge.set_refresh_icon(super::svg::commands(icon_data::NAV_REFRESH).into());
        bridge.set_devices(ModelRc::from(Rc::clone(&self.devices)));
        bridge.set_in_names(ModelRc::from(Rc::clone(&self.names)));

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
        bridge.on_open_settings(|| {
            crate::app_settings::open_settings(crate::app_settings::SECTION_FILE_TRAY);
        });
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
        let (shared, dirty, frames) = (
            Rc::clone(&self.shared),
            Rc::clone(&self.dirty),
            cx.frames.clone(),
        );
        bridge.on_set_pairing(move |open| {
            let mut sh = shared.borrow_mut();
            sh.pairing = open.then(|| sh.phones.iter().map(|p| p.id).collect());
            dirty.set(true);
            frames.request();
        });
        let shared = Rc::clone(&self.shared);
        bridge.on_incoming_accept(move || {
            if let Some(id) = shared.borrow().incoming {
                hub().accept_incoming(id);
            }
        });
        let shared = Rc::clone(&self.shared);
        bridge.on_incoming_decline(move || {
            if let Some(id) = shared.borrow().incoming {
                hub().decline_incoming(id);
            }
        });
        let shared = Rc::clone(&self.shared);
        bridge.on_incoming_cancel(move || {
            if let Some(id) = shared.borrow().incoming {
                hub().cancel_incoming(id);
            }
        });
        bridge.on_incoming_dismiss(|| hub().dismiss_incoming());
        let shared = Rc::clone(&self.shared);
        bridge.on_incoming_open(move || {
            let sh = shared.borrow();
            let file = sh.done.as_ref().and_then(|saved| saved.files.first());
            if let Some(path) = file.filter(|p| incoming::openable(p)) {
                incoming::open_file(path);
            }
        });
        let shared = Rc::clone(&self.shared);
        bridge.on_incoming_show(move || {
            let sh = shared.borrow();
            if let Some(saved) = &sh.done {
                incoming::show_in_folder(saved.files.first().unwrap_or(&saved.dir));
            }
        });
        let (shared, copied_at, dirty, frames) = (
            Rc::clone(&self.shared),
            Rc::clone(&self.copied_at),
            Rc::clone(&self.dirty),
            cx.frames.clone(),
        );
        bridge.on_incoming_copy(move || {
            let text = shared.borrow().done.as_ref().and_then(|saved| saved.text.clone());
            if text.is_some_and(|t| incoming::copy_text(&t)) {
                copied_at.set(Some(Instant::now()));
                dirty.set(true);
                frames.request();
            }
        });
        let (ui, shared, dirty, frames) = (
            cx.ui.as_weak(),
            Rc::clone(&self.shared),
            Rc::clone(&self.dirty),
            cx.frames.clone(),
        );
        bridge.on_pin_submit(move || {
            let Some(ui) = ui.upgrade() else {
                return;
            };
            let bridge = ui.global::<LocalSendBridge<'_>>();
            let pin = bridge.get_pin_text().to_string();
            if pin.is_empty() {
                return;
            }
            bridge.set_pin_text(SharedString::new());
            shared.borrow_mut().pin_error = hub().send_pin(&pin).err().map(i18n::tr);
            dirty.set(true);
            frames.request();
        });
        let (armed, frames) = (Rc::clone(&self.pin_armed), cx.frames.clone());
        bridge.on_pin_armed(move || {
            armed.set(true);
            frames.request();
        });
        let ui = cx.ui.as_weak();
        bridge.on_pin_cancel(move || {
            if let Some(ui) = ui.upgrade() {
                ui.global::<LocalSendBridge<'_>>().set_pin_text(SharedString::new());
            }
            hub().dismiss();
        });
    }

    fn wants_keys(&self) -> bool {
        self.visible.get() && self.pin_keys.get() && self.pin_armed.get()
    }

    fn shown(&mut self, cx: &PageCx<'_>, shown: bool) {
        self.visible.set(shown);
        if !shown {
            // A hover-open later must not take the keyboard: the field waits for a click again.
            self.pin_armed.set(false);
            // A later visit starts on the devices, not on the pairing panel.
            self.shared.borrow_mut().pairing = None;
        }
        let target = self.shared.borrow().target().map(|p| p.id);
        clipboard_drop::set_localsend_accepting(shown && self.sample.is_none(), target);
        let live = shown && self.sample.is_none();
        let frames = cx.frames.clone();
        clipboard_drop::set_localsend_wake(live.then(|| Box::new(move || frames.request()) as Box<dyn Fn()>));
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
        let dragging = if self.sample.is_some() {
            self.sample_drag
        } else {
            let drag = clipboard_drop::localsend_drag();
            if let Some(id) = drag.and_then(clipboard_drop::localsend_tile_at) {
                let mut sh = self.shared.borrow_mut();
                if sh.selected != Some(id) {
                    sh.selected = Some(id);
                    self.dirty.set(true);
                }
            }
            drag.is_some()
        };
        let dragged = std::mem::replace(&mut self.dragging, dragging);
        if dragged && !dragging {
            self.dirty.set(true);
        }
        if !dragged && dragging && self.sample.is_none() {
            // A drag is a new send, which an ended receive does not block: its card gives the tiles back.
            hub().dismiss_incoming();
            // A drag needs the tiles: the pairing panel steps aside.
            self.shared.borrow_mut().pairing = None;
        }
        if let Some((id, files)) = clipboard_drop::take_localsend_drops() {
            let drops: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
            let phone = self.shared.borrow().phones.iter().find(|p| p.id == id).cloned();
            match phone {
                Some(phone) => send_paths_off_thread(phone, drops),
                None => set_notice(i18n::tr("localsend.pickDevice")),
            }
            self.dirty.set(true);
        }
        if self.sample.is_none() && self.visible.get() {
            let seq = crate::clipboard_win32::sequence();
            let changed = self.clip.borrow().0 != Some(seq);
            if changed && let Some(clip) = read_clip() {
                *self.clip.borrow_mut() = (Some(seq), clip);
                self.dirty.set(true);
            }
        }
        let generation = if self.sample.is_none() {
            0
        } else {
            hub().generation()
        };
        if self.dirty.replace(false)
            || self.generation != Some(generation)
            || notice().is_some()
            || self.ticking.get()
        {
            self.generation = Some(generation);
            let snap = self.snapshot();
            self.searching = snap.status == Status::Searching;
            self.push(cx, &snap);
        }
        let active = self.dragging && !self.busy.get();
        if active != self.drag_pushed {
            self.drag_pushed = active;
            cx.ui.global::<LocalSendBridge<'_>>().set_drag_active(active);
        }
        if self.sample.is_none() {
            self.publish_recipients(cx);
        }
        let mut wake = Wake::After(POLL);
        if self.searching {
            let t = now.duration_since(self.started).as_secs_f32();
            let phase = if self.saver { 0.4 } else { (t % PULSE) / PULSE };
            cx.ui.global::<LocalSendBridge<'_>>().set_phase(phase);
            if !self.saver {
                wake = Wake::Frame;
            }
        }
        if self.dragging {
            wake = Wake::Frame;
        }
        wake
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Clip, PER_PAGE, Shared, clip_label, files_label, page_count, phone, sample, short_name,
        transfer_view,
    };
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
    fn the_page_shrinks_back_when_the_last_device_leaves() {
        use super::super::{NotchPage, PageCx};
        use super::LocalSend;
        use crate::notch_ui::bridge::FrameRequest;
        use crate::slint_ui::generated::NotchWindow;

        let ui = NotchWindow::new().expect("notch window");
        let frames = FrameRequest::new(|| {});
        let cx = PageCx { ui: &ui, frames: &frames };
        let page = LocalSend::default();
        let height = |name| {
            page.push(&cx, &sample(name).expect("sample"));
            page.size(false).1
        };
        let searching = height("searching");
        let ready = height("ready");
        assert!(ready > searching, "ready {ready} searching {searching}");
        assert_eq!(height("searching"), searching);
        assert!(height("nonet") < searching);
        assert_eq!(height("transfer"), ready);
    }

    #[test]
    fn the_card_of_a_receive_sizes_the_page_to_what_it_lists() {
        use super::super::{NotchPage, PageCx};
        use super::LocalSend;
        use crate::notch_ui::bridge::FrameRequest;
        use crate::slint_ui::generated::NotchWindow;

        let ui = NotchWindow::new().expect("notch window");
        let frames = FrameRequest::new(|| {});
        let cx = PageCx { ui: &ui, frames: &frames };
        let page = LocalSend::default();
        let height = |name| {
            page.push(&cx, &sample(name).expect("sample"));
            page.size(false).1
        };
        let ready = height("ready");
        let asking = height("incoming-asking");
        let receiving = height("incoming-receiving");
        let failed = height("incoming-failed");
        assert!(asking > receiving && receiving > failed, "{asking} {receiving} {failed}");
        assert!(height("incoming-asking-text") > receiving);
        assert!(height("incoming-done") < asking);
        assert!(height("pin") > ready);
        assert_eq!(height("pin-wrong"), height("pin"));
        assert_eq!(height("ready"), ready);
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

    #[test]
    fn the_pairing_panel_closes_and_picks_the_phone_that_just_appeared() {
        let (a, b, c) = (
            phone(1, "A", None, DeviceKind::Mobile),
            phone(2, "B", None, DeviceKind::Mobile),
            phone(3, "C", None, DeviceKind::Mobile),
        );
        let mut sh = Shared {
            pairing: Some(vec![1, 2]),
            ..Shared::default()
        };
        sh.merge_keeping_slots(&[a.clone(), b.clone(), c], false);
        assert!(sh.pairing.is_some());
        sh.end_pairing_on_new_device();
        assert_eq!(sh.selected, Some(3));
        assert!(sh.pairing.is_none());
        let mut sh = Shared {
            pairing: Some(vec![1, 2]),
            ..Shared::default()
        };
        sh.merge_keeping_slots(&[a, b], false);
        sh.end_pairing_on_new_device();
        assert!(sh.pairing.is_some());
        assert_eq!(sh.selected, None);
    }

    #[test]
    fn the_send_button_can_send_only_what_was_copied() {
        assert!(!clip_label(&Clip::Nothing).1);
        assert!(clip_label(&Clip::Text).1);
        assert!(clip_label(&Clip::Files(vec![PathBuf::from("C:/a.png")])).1);
    }

    #[test]
    fn a_long_file_name_is_cut_to_fit_the_button_and_keeps_its_extension() {
        assert_eq!(short_name("photo.png"), "photo.png");
        let cut = short_name("quarterly-financial-report-final-v2.pdf");
        assert_eq!(cut.chars().count(), 24);
        assert!(cut.ends_with("….pdf"), "{cut}");
        let bare = short_name(&"a".repeat(30));
        assert_eq!(bare.chars().count(), 24);
        assert!(bare.ends_with('…'), "{bare}");
    }

    fn ids(sh: &Shared) -> Vec<u64> {
        sh.shown().map(|p| p.id).collect()
    }

    #[test]
    fn a_discovery_reorder_keeps_the_tiles_where_they_are() {
        let (a, b) = (phone(1, "A", None, DeviceKind::Mobile), phone(2, "B", None, DeviceKind::Mobile));
        let mut sh = Shared::default();
        sh.merge_keeping_slots(&[a.clone(), b.clone()], false);
        assert_eq!(ids(&sh), [1, 2]);
        let renamed = phone(2, "B2", None, DeviceKind::Mobile);
        sh.merge_keeping_slots(&[renamed, a], false);
        assert_eq!(ids(&sh), [1, 2]);
        assert_eq!(sh.phones[1].alias, "B2");
    }

    #[test]
    fn a_new_device_is_appended_and_a_gone_one_stays_only_while_dragging() {
        let (a, b, c) = (
            phone(1, "A", None, DeviceKind::Mobile),
            phone(2, "B", None, DeviceKind::Mobile),
            phone(3, "C", None, DeviceKind::Mobile),
        );
        let mut sh = Shared::default();
        sh.merge_keeping_slots(&[a.clone(), b.clone()], false);
        sh.merge_keeping_slots(&[c.clone(), b.clone(), a.clone()], false);
        assert_eq!(ids(&sh), [1, 2, 3]);
        sh.selected = Some(2);
        sh.merge_keeping_slots(&[c.clone(), a.clone()], true);
        assert_eq!(ids(&sh), [1, 2, 3]);
        assert_eq!(sh.gone, [2]);
        assert!(sh.target().is_none());
        sh.merge_keeping_slots(&[c, a], false);
        assert_eq!(ids(&sh), [1, 3]);
        assert!(sh.gone.is_empty());
    }
}
