//! The store worker: every read and write of the history the Clipboard page asks for runs here, off
//! the UI thread, and comes back as a [`Reply`] the page drains each frame.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender};

use vnotch_core::VnCoreError;
use vnotch_core::clipboard::model::{
    ClipboardCapture, ClipboardContent, ClipboardEntry, ClipboardKind, ClipboardLabel,
    ClipboardSearchPage, ClipboardUnlockResult, EntryId,
};
use vnotch_core::clipboard::classifier::{DropPayloadEvalInput, eval_drop_category_payload};
use vnotch_core::clipboard::sensitive::MASK;
use vnotch_core::clipboard::store::SearchPageRequest;
#[cfg(windows)]
use vnotch_rust::sys::m08::store_host::{
    AbiUpdateRequest, ClipboardStoreHost, ClipboardUpdateCommand, DropResolveInput,
};
#[cfg(not(windows))]
use super::store_stub::{
    AbiUpdateRequest, ClipboardStoreHost, ClipboardUpdateCommand, DropResolveInput,
};

use super::naming::{self, Assignment};
use super::{Shared, publish};
use crate::clipboard_bitmaps::{Bgra, fit_bgra, icon_bgra, thumbnail_bgra};
use crate::clipboard_drop::DropPayload;
use crate::clipboard_paste::plain_payload;
use crate::clipboard_win32::Payload;
use crate::log;
use crate::ticks::now_ticks;

/// Store operation that returns one entry.
const OP_GET_ENTRY: u32 = 8;
/// Store operation that returns `(labels, category order)`.
const OP_METADATA: u32 = 9;
/// Store operation that sets an entry's groups.
const OP_SET_GROUPS: u32 = 2;
/// Store operation that trims the preview caches.
const OP_TRIM_CACHES: u32 = 6;
/// Export operation that materializes an entry's files.
const EXPORT_MATERIALIZE: u8 = 0;
/// Export operation that releases materialized paths.
const EXPORT_RELEASE: u8 = 1;
/// Longest text shown in the details panel (`detailPreviewLimit`).
const DETAIL_TEXT_LIMIT: usize = 16_000;
/// Widest decoded image in the details panel (`DecodePixelWidth = 1200`).
const DETAIL_IMAGE_EDGE: u32 = 1200;

/// What a decoded bitmap shows; the page caches uploads by this key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ThumbKey {
    /// An image entry cover-fitted to `width` x `height` device pixels with rounded top corners.
    Image {
        /// The entry.
        id: EntryId,
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
        /// Corner radius in pixels.
        radius: u32,
    },
    /// The shell icon of a file extension (without the dot; empty for a generic file).
    Extension(String),
    /// The icon of the application that produced a copy.
    App(String),
}

/// Data prepared for the clipboard or for a drag out of the page.
#[derive(Debug, Clone)]
pub struct Prepared {
    /// The entries, in card order.
    pub ids: Vec<EntryId>,
    /// The formats to place.
    pub payload: Payload,
    /// Files materialized for this copy; released once the clipboard moves on.
    pub exports: Vec<String>,
    /// Whether a Private entry is included; the clipboard is cleared when Private locks.
    pub personal: bool,
    /// Whether Ctrl+V is sent to the previous window after the copy (plain-text paste).
    pub paste: bool,
}

/// Work for the store worker.
#[derive(Debug)]
pub enum Job {
    /// Loads one page of cards.
    Search {
        /// Echoed in the reply so stale pages are ignored.
        ticket: u64,
        /// The query.
        request: SearchPageRequest,
    },
    /// Decodes a bitmap.
    Thumb(ThumbKey),
    /// Prepares entries for the clipboard (`CopyAsync` / `CopyManyAsync`).
    Copy(Vec<EntryId>),
    /// Prepares the plain text of entries to paste into the previous window (`PasteAsPlainText`).
    CopyPlain(Vec<EntryId>),
    /// Prepares entries for a drag to another app (`DragManyAsync`).
    Drag(Vec<EntryId>),
    /// Materializes entries as files (or text) for a LocalSend send.
    PrepareSend(Vec<EntryId>),
    /// Loads the details panel of an entry.
    Details {
        /// Echoed in the reply.
        ticket: u64,
        /// The entry.
        id: EntryId,
        /// Show the real text of a sensitive entry.
        revealed: bool,
    },
    /// Loads the real text of a sensitive entry for its card (`RevealAsync`).
    Reveal(EntryId),
    /// Pins or unpins entries.
    Pin(Vec<EntryId>, bool),
    /// Archives or restores entries.
    Archive(Vec<EntryId>, bool),
    /// Replaces the groups of an entry.
    Groups(EntryId, Vec<String>),
    /// Moves an entry into or out of Private.
    MovePersonal(EntryId, bool),
    /// Deletes entries.
    Delete(Vec<EntryId>),
    /// Collects what Empty tray deletes: unpinned, public, unarchived entries.
    EmptyTrayIds,
    /// Creates a custom label.
    CreateLabel(String),
    /// Saves the chip order.
    SetCategoryOrder(Vec<String>),
    /// Unlocks Private, creating the PIN when `create` is set. The digits are wiped after use.
    Unlock(Vec<u8>, bool),
    /// Locks Private; `true` also deletes it and its PIN.
    Lock(bool),
    /// Stores a capture, `approved` past the size prompt.
    Import(Box<ClipboardCapture>, bool),
    /// Stores dropped content in `category` (`None` for All).
    ImportDrop {
        /// What was dropped.
        payload: Box<DropPayload>,
        /// The category it goes to.
        category: Option<String>,
    },
    /// Releases materialized export paths.
    Release(Vec<String>),
    /// Frees the store's preview caches while the page is hidden.
    TrimCaches,
    /// Ends the worker.
    Stop,
}

/// Why a label could not be created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelFailure {
    /// The name is empty, too long or taken (`clipboard.invalidLabel`).
    Invalid,
    /// The store refused it (`clipboard.error`).
    Failed,
}

/// Results the page drains each frame.
#[derive(Debug)]
pub enum Reply {
    /// One page of cards with the labels and chip order.
    Page {
        /// The ticket of the search.
        ticket: u64,
        /// The cards.
        page: ClipboardSearchPage,
        /// Custom labels.
        labels: Vec<ClipboardLabel>,
        /// Chip order.
        order: Vec<String>,
    },
    /// A decoded bitmap, `None` when there is nothing to show.
    Thumb(ThumbKey, Option<Bgra>),
    /// Data ready for the clipboard.
    Copy(Prepared),
    /// Data ready for a drag.
    Drag(Prepared),
    /// Data ready for a LocalSend send; `None` when the store failed.
    PrepareSend(Option<Prepared>),
    /// The clipboard now holds these entries.
    Copied(Vec<EntryId>),
    /// The details panel content.
    Details {
        /// The ticket of the request.
        ticket: u64,
        /// The text shown.
        text: String,
        /// The image shown instead of text.
        image: Option<Bgra>,
    },
    /// The real text of a sensitive card.
    Revealed(EntryId, String),
    /// Entries Empty tray would delete.
    EmptyTray(Vec<EntryId>),
    /// A created label, or why not.
    Label(Result<ClipboardLabel, LabelFailure>),
    /// A chip order write finished, saved or not.
    OrderSaved,
    /// The outcome of an unlock attempt; `None` when the store failed.
    Unlock(Option<ClipboardUnlockResult>),
    /// A capture over the size threshold waits for approval.
    Approval(Box<ClipboardCapture>, i64),
    /// A drop into Private while it is locked; it is imported after unlocking.
    PendingPersonalDrop(Box<DropPayload>),
    /// A message for the status toast, as an `i18n` key.
    Status(&'static str),
    /// An import finished with `{0}` of `{1}` saved and `{2}` unavailable (`clipboard.partialImport`).
    Partial(i32, i32, i32),
    /// A drop was stored: the page confirms it with a check mark (`DropImported`).
    DropImported(Option<String>),
}

/// What the worker handlers need.
pub(super) struct Ctx<'a> {
    pub host: &'a ClipboardStoreHost,
    pub shared: &'a Shared,
    pub replies: &'a Sender<Reply>,
}

impl Ctx<'_> {
    fn reply(&self, reply: Reply) {
        let _ = self.replies.send(reply);
    }

    fn changed(&self) {
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
    }

    fn fail(&self, what: &str, e: &VnCoreError) {
        log::error("CLIPBOARD", &format!("{what} failed: {e}"));
        self.reply(Reply::Status("clipboard.error"));
    }
}

/// Runs jobs until [`Job::Stop`] or the page drops its sender.
pub(super) fn run(ctx: &Ctx<'_>, jobs: &Receiver<Job>) {
    while let Ok(first) = jobs.recv() {
        let mut batch = vec![first];
        batch.extend(jobs.try_iter());
        let last_search = batch.iter().rposition(|j| matches!(j, Job::Search { .. }));
        for (index, job) in batch.into_iter().enumerate() {
            match job {
                Job::Stop => return,
                Job::Search { .. } if Some(index) != last_search => {}
                job => handle(ctx, job),
            }
        }
    }
}

fn handle(ctx: &Ctx<'_>, job: Job) {
    match job {
        Job::Search { ticket, request } => search(ctx, ticket, &request),
        Job::Thumb(key) => {
            let image = decode(ctx.host, &key);
            ctx.reply(Reply::Thumb(key, image));
        }
        Job::Copy(ids) => match prepare(ctx.host, &ids, false) {
            Ok(prepared) => ctx.reply(Reply::Copy(prepared)),
            Err(e) => ctx.fail("copy", &e),
        },
        Job::CopyPlain(ids) => copy_plain(ctx, &ids),
        Job::Drag(ids) => match prepare(ctx.host, &ids, true) {
            Ok(prepared) => ctx.reply(Reply::Drag(prepared)),
            Err(e) => ctx.fail("drag", &e),
        },
        Job::PrepareSend(ids) => prepare_send(ctx, &ids),
        Job::Details {
            ticket,
            id,
            revealed,
        } => details(ctx, ticket, id, revealed),
        Job::Reveal(id) => {
            if let Some(content) = content(ctx.host, id) {
                ctx.reply(Reply::Revealed(id, revealed_text(&content)));
            }
        }
        job => handle_write(ctx, job),
    }
}

fn handle_write(ctx: &Ctx<'_>, job: Job) {
    match job {
        Job::Pin(ids, on) => update_each(ctx, &ids, if on { "pin" } else { "unpin" }),
        Job::Archive(ids, on) => update_each(ctx, &ids, if on { "archive" } else { "unarchive" }),
        Job::Groups(id, groups) => set_groups(ctx, id, &groups),
        Job::MovePersonal(id, on) => {
            update_each(ctx, &[id], if on { "movePersonal" } else { "movePublic" });
        }
        Job::Delete(ids) => delete(ctx, &ids),
        Job::EmptyTrayIds => ctx.reply(Reply::EmptyTray(empty_tray_ids(ctx.host))),
        Job::CreateLabel(name) => create_label(ctx, &name),
        Job::SetCategoryOrder(order) => set_category_order(ctx, order),
        Job::Unlock(pin, create) => unlock(ctx, pin, create),
        Job::Lock(reset) => match ctx.host.lock(reset) {
            Ok(()) => ctx.changed(),
            Err(e) => ctx.fail("lock", &e),
        },
        Job::Import(capture, approved) => {
            let mode = if approved {
                ImportMode::Approved
            } else {
                ImportMode::Clipboard
            };
            import(ctx, *capture, mode);
        }
        Job::ImportDrop { payload, category } => import_drop(ctx, *payload, category),
        Job::Release(paths) => {
            let _ = ctx.host.export_batch(EXPORT_RELEASE, &[], &paths);
        }
        Job::TrimCaches => {
            let _ = ctx.host.update_abi(abi(OP_TRIM_CACHES, EntryId::default()));
        }
        _ => {}
    }
}

fn abi(op: u32, id: EntryId) -> AbiUpdateRequest {
    AbiUpdateRequest {
        op,
        id,
        flag: false,
        payload: Vec::new(),
    }
}

fn command(op: &str, id: Option<EntryId>, name: Option<String>) -> ClipboardUpdateCommand {
    ClipboardUpdateCommand {
        op: op.to_owned(),
        entry_id: id.map(|id| id.to_n_string()),
        label_id: None,
        name,
        category_order: None,
    }
}

/// Custom labels and the saved chip order.
fn metadata(host: &ClipboardStoreHost) -> (Vec<ClipboardLabel>, Vec<String>) {
    host.update_abi(abi(OP_METADATA, EntryId::default()))
        .ok()
        .and_then(|bytes| postcard::from_bytes(&bytes).ok())
        .unwrap_or_default()
}

fn search(ctx: &Ctx<'_>, ticket: u64, request: &SearchPageRequest) {
    match ctx.host.search(request) {
        Ok((_, page)) => {
            let (labels, saved) = metadata(ctx.host);
            let ids: Vec<String> = labels.iter().map(|l| l.id.clone()).collect();
            let order = naming::category_order(&saved, &ids);
            ctx.reply(Reply::Page {
                ticket,
                page,
                labels,
                order,
            });
        }
        Err(VnCoreError::Cancelled) => {}
        Err(e) => ctx.fail("search", &e),
    }
}

fn entry(host: &ClipboardStoreHost, id: EntryId) -> Option<ClipboardEntry> {
    let bytes = host.update_abi(abi(OP_GET_ENTRY, id)).ok()?;
    postcard::from_bytes::<Option<ClipboardEntry>>(&bytes).ok()?
}

fn content(host: &ClipboardStoreHost, id: EntryId) -> Option<ClipboardContent> {
    let bytes = host.read_content_abi(id, 0, (0, 0)).ok()?;
    postcard::from_bytes(&bytes).ok()
}

/// Prepares `ids` for a LocalSend send: files and images as exported files, a single entry's text as text.
fn prepare_send(ctx: &Ctx<'_>, ids: &[EntryId]) {
    match prepare(ctx.host, ids, true) {
        Ok(prepared) => ctx.reply(Reply::PrepareSend(Some(prepared))),
        Err(e) => {
            log::error("CLIPBOARD", &format!("send failed: {e}"));
            ctx.reply(Reply::PrepareSend(None));
        }
    }
}

/// Prepares the plain text of `ids` to paste into the previous window (`PasteAsPlainText`).
fn copy_plain(ctx: &Ctx<'_>, ids: &[EntryId]) {
    match prepare(ctx.host, ids, false) {
        Ok(mut prepared) => {
            if let Some(payload) = plain_payload(&prepared.payload) {
                prepared.payload = payload;
                prepared.paste = true;
                ctx.reply(Reply::Copy(prepared));
            } else {
                release(ctx.host, &prepared.exports);
                ctx.reply(Reply::Status("clipboard.noText"));
            }
        }
        Err(e) => ctx.fail("copy", &e),
    }
}

fn decode(host: &ClipboardStoreHost, key: &ThumbKey) -> Option<Bgra> {
    match key {
        ThumbKey::Image {
            id,
            width,
            height,
            radius,
        } => {
            let png = host.read_content_abi(*id, 2, (0, 0)).ok()?;
            thumbnail_bgra(&png, *width, *height, *radius as f32)
        }
        ThumbKey::Extension(ext) => icon_bgra(&format!("file.{ext}"), true),
        ThumbKey::App(exe) => icon_bgra(exe, false),
    }
}

/// The clipboard or drag data of `ids` (`CopyAsync`, `CreateSelectionDataAsync`). A single entry
/// copies with its own formats; several entries (and every drag) export files and images as files
/// and join the texts.
fn prepare(
    host: &ClipboardStoreHost,
    ids: &[EntryId],
    as_files: bool,
) -> Result<Prepared, VnCoreError> {
    let mut prepared = Prepared {
        ids: ids.to_vec(),
        payload: Payload::default(),
        exports: Vec::new(),
        personal: false,
        paste: false,
    };
    let single = ids.len() == 1;
    let mut texts = Vec::new();
    for &id in ids {
        let content = content(host, id).ok_or(VnCoreError::InvalidArg("entry unavailable"))?;
        let entry = &content.entry;
        prepared.personal |= entry.is_personal;
        prepared.payload.private |= entry.is_personal || entry.is_sensitive;
        let files_kind = matches!(entry.kind, ClipboardKind::File | ClipboardKind::Image);
        if single && !as_files && entry.kind == ClipboardKind::Image && content.files.is_empty() {
            prepared.payload.png = Some(host.read_content_abi(id, 2, (0, 0))?);
        } else if files_kind || (single && !content.files.is_empty()) {
            if let Err(e) = export(host, id, &mut prepared) {
                release(host, &prepared.exports);
                return Err(e);
            }
        } else if single {
            set_text_formats(&mut prepared.payload, &content);
        } else {
            texts.push(content.text.clone());
        }
    }
    if !texts.is_empty() {
        prepared.payload.text = Some(naming::join_texts(&texts));
    }
    prepared.payload.files.clone_from(&prepared.exports);
    Ok(prepared)
}

fn export(
    host: &ClipboardStoreHost,
    id: EntryId,
    prepared: &mut Prepared,
) -> Result<(), VnCoreError> {
    let paths = host.export_batch(EXPORT_MATERIALIZE, &[id], &[])?;
    prepared.exports.extend(paths);
    Ok(())
}

fn release(host: &ClipboardStoreHost, paths: &[String]) {
    if !paths.is_empty() {
        let _ = host.export_batch(EXPORT_RELEASE, &[], paths);
    }
}

/// Text, HTML and RTF of one entry; the text is placed even when empty (`SetTextFormats`).
fn set_text_formats(payload: &mut Payload, content: &ClipboardContent) {
    payload.text = Some(content.text.clone());
    payload.html = (!content.html.is_empty()).then(|| content.html.clone());
    payload.rtf = (!content.rtf.is_empty()).then(|| content.rtf.clone().into_bytes());
}

/// The text of an entry, or its file names one per line.
fn revealed_text(content: &ClipboardContent) -> String {
    if content.entry.kind == ClipboardKind::File || content.text.is_empty() {
        content
            .files
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>()
            .join("\r\n")
    } else {
        content.text.clone()
    }
}

fn details(ctx: &Ctx<'_>, ticket: u64, id: EntryId, revealed: bool) {
    let Some(entry) = entry(ctx.host, id) else {
        return;
    };
    if entry.kind == ClipboardKind::Image {
        let image = ctx
            .host
            .read_content_abi(id, 2, (0, 0))
            .ok()
            .and_then(|png| fit_bgra(&png, DETAIL_IMAGE_EDGE));
        let text = if image.is_some() {
            String::new()
        } else {
            crate::i18n::tr("clipboard.readError")
        };
        ctx.reply(Reply::Details {
            ticket,
            text,
            image,
        });
        return;
    }
    let text = if entry.is_sensitive && !revealed {
        MASK.to_owned()
    } else {
        content(ctx.host, id).map_or_else(String::new, |c| detail_text(&c))
    };
    ctx.reply(Reply::Details {
        ticket,
        text,
        image: None,
    });
}

/// The text of the details panel, cut at the C# preview limit.
fn detail_text(content: &ClipboardContent) -> String {
    let text = if content.text.is_empty() {
        revealed_text(content)
    } else {
        content.text.clone()
    };
    if text.chars().count() > DETAIL_TEXT_LIMIT {
        let cut: String = text.chars().take(DETAIL_TEXT_LIMIT).collect();
        format!("{cut}\n\u{2026}")
    } else {
        text
    }
}

fn update_each(ctx: &Ctx<'_>, ids: &[EntryId], op: &str) {
    for &id in ids {
        if let Err(e) = ctx.host.update(command(op, Some(id), None)) {
            ctx.fail(op, &e);
            break;
        }
    }
    ctx.changed();
}

fn set_groups(ctx: &Ctx<'_>, id: EntryId, groups: &[String]) {
    let payload = match postcard::to_allocvec(groups) {
        Ok(payload) => payload,
        Err(e) => return ctx.fail("groups", &VnCoreError::Failure(e.to_string())),
    };
    let request = AbiUpdateRequest {
        op: OP_SET_GROUPS,
        id,
        flag: false,
        payload,
    };
    match ctx.host.update_abi(request) {
        Ok(_) => ctx.changed(),
        Err(e) => ctx.fail("groups", &e),
    }
}

fn delete(ctx: &Ctx<'_>, ids: &[EntryId]) {
    let mut removed = 0usize;
    for &id in ids {
        match ctx.host.delete_entry(id) {
            Ok(true) => removed += 1,
            Ok(false) => {}
            Err(e) => ctx.fail("delete", &e),
        }
    }
    ctx.changed();
    log::info("CLIPBOARD", &format!("deleted {removed} entries"));
}

/// Unpinned, public, unarchived entries (`ConfirmEmptyTrayAsync`).
fn empty_tray_ids(host: &ClipboardStoreHost) -> Vec<EntryId> {
    let mut ids = Vec::new();
    let mut offset = 0;
    loop {
        let request = SearchPageRequest {
            category: "All".to_owned(),
            offset,
            limit: 500,
            now_ticks: now_ticks(),
            ..SearchPageRequest::default()
        };
        let Ok((_, page)) = host.search(&request) else {
            break;
        };
        ids.extend(
            page.cards
                .iter()
                .map(|c| &c.entry)
                .filter(|e| !e.is_pinned && !e.is_personal && !e.is_archived)
                .map(|e| e.id),
        );
        if !page.has_more {
            break;
        }
        offset = page.next_offset;
    }
    ids
}

fn set_category_order(ctx: &Ctx<'_>, order: Vec<String>) {
    let mut cmd = command("setCategoryOrder", None, None);
    cmd.category_order = Some(order);
    match ctx.host.update(cmd) {
        Ok(_) => ctx.changed(),
        Err(e) => ctx.fail("category order", &e),
    }
    ctx.reply(Reply::OrderSaved);
}

fn create_label(ctx: &Ctx<'_>, name: &str) {
    let (labels, _) = metadata(ctx.host);
    let taken = labels
        .iter()
        .map(|l| l.name.as_str())
        .chain(naming::DEFAULT_GROUPS);
    let Ok(name) = naming::validate_label_name(name, taken) else {
        return ctx.reply(Reply::Label(Err(LabelFailure::Invalid)));
    };
    let created = ctx
        .host
        .update(command("createLabel", None, Some(name)))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<ClipboardLabel>(&bytes).ok());
    if created.is_some() {
        ctx.changed();
    }
    ctx.reply(Reply::Label(created.ok_or(LabelFailure::Failed)));
}

fn unlock(ctx: &Ctx<'_>, mut pin: Vec<u8>, create: bool) {
    let result = std::str::from_utf8(&pin)
        .ok()
        .and_then(|digits| ctx.host.unlock(digits, create).ok());
    pin.fill(0);
    if result.is_some_and(|r| r.succeeded()) {
        ctx.shared.unlocked.store(true, Ordering::Release);
        ctx.changed();
    }
    ctx.reply(Reply::Unlock(result));
}

/// Where a capture to store came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ImportMode {
    /// A copy followed from the clipboard.
    Clipboard,
    /// A copy the user approved after the size prompt.
    Approved,
    /// Items dropped on the page.
    Drop,
}

/// Stores `capture`; a capture over the threshold goes back to the page for approval
/// (`ClipboardHistoryController.ImportAsync`).
#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
pub(super) fn import(ctx: &Ctx<'_>, mut capture: ClipboardCapture, mode: ImportMode) {
    let (approved, drop) = (mode == ImportMode::Approved, mode == ImportMode::Drop);
    if drop && capture.file_paths.len() > 1 {
        capture.separate_files = true;
    }
    let category = capture.target_category.clone();
    let kept = (!approved && may_need_approval(&capture)).then(|| capture.clone());
    match ctx.host.capture(capture, approved) {
        Ok(result) if result.needs_approval => match kept {
            Some(capture) => ctx.reply(Reply::Approval(Box::new(capture), result.byte_size)),
            None => ctx.reply(Reply::Status("clipboard.saveError")),
        },
        Ok(result) => {
            let entries: Vec<ClipboardEntry> = if result.entries.is_empty() {
                result.entry.into_iter().collect()
            } else {
                result.entries
            };
            if let Some(category) = category
                .as_ref()
                .filter(|c| !c.eq_ignore_ascii_case("Personal"))
            {
                assign(ctx, &entries, category);
            }
            if result.failed_count > 0 {
                let total = result.imported_count + result.failed_count;
                ctx.reply(Reply::Partial(
                    result.imported_count,
                    total,
                    result.failed_count,
                ));
            }
            ctx.changed();
            if let Some(first) = entries.first() {
                publish(super::FeedEvent::Captured(first.kind));
            }
            if drop && !entries.is_empty() {
                ctx.reply(Reply::DropImported(category));
            }
        }
        Err(VnCoreError::LimitExceeded(_)) => ctx.reply(Reply::Status("clipboard.tooManyFiles")),
        Err(e) => {
            log::error("CLIPBOARD", &format!("import failed: {e}"));
            ctx.reply(Reply::Status("clipboard.saveError"));
        }
    }
}

/// Whether the store could ask for approval: file copies are sized on disk, other payloads only
/// near the threshold. Small payloads are not cloned.
fn may_need_approval(capture: &ClipboardCapture) -> bool {
    let bytes = capture.image_png.as_ref().map_or(0, Vec::len)
        + 2 * (capture.text.len() + capture.html.len() + capture.rtf.len());
    !capture.file_paths.is_empty()
        || bytes as i64 * 2 > vnotch_core::clipboard::model::DEFAULT_APPROVAL_THRESHOLD_BYTES
}

/// Assigns imported entries to `category` (`AssignCategoryManyAsync`).
fn assign(ctx: &Ctx<'_>, entries: &[ClipboardEntry], category: &str) {
    let (labels, _) = metadata(ctx.host);
    let label_ids: Vec<String> = labels.into_iter().map(|l| l.id).collect();
    let ids: Vec<EntryId> = entries.iter().map(|e| e.id).collect();
    match naming::assignment(category, &label_ids) {
        Assignment::Pin => update_each(ctx, &ids, "pin"),
        Assignment::Archive => update_each(ctx, &ids, "archive"),
        Assignment::Unarchive => update_each(ctx, &ids, "unarchive"),
        Assignment::Group(group) => {
            update_each(ctx, &ids, "unarchive");
            for entry in entries {
                set_groups(ctx, entry.id, &naming::with_group(&entry.groups, &group));
            }
        }
        Assignment::Personal | Assignment::None => {}
    }
}

/// Resolves and stores a drop (`ImportDropPayloadAsync`); a drop into locked Private waits.
fn import_drop(ctx: &Ctx<'_>, payload: DropPayload, category: Option<String>) {
    let personal = category
        .as_deref()
        .is_some_and(|c| c.eq_ignore_ascii_case("Personal"));
    let name = category.as_deref().unwrap_or("All");
    let accepted = eval_drop_category_payload(
        name,
        &DropPayloadEvalInput {
            text: payload.text.as_deref(),
            html: payload.html.as_deref(),
            uri_list: payload.uri_list.as_deref(),
            image_url: None,
            download_url: payload.download_url.as_deref(),
            file_paths: &payload.files,
            has_raw_image: !payload.png.is_empty(),
        },
    );
    if !accepted {
        // `GetCategoryRejectReason`
        ctx.reply(Reply::Status(match name {
            "Images" => "clipboard.categoryOnlyImages",
            "Links" => "clipboard.categoryOnlyLinks",
            "Files" => "clipboard.categoryOnlyFiles",
            _ => "clipboard.categoryMismatch",
        }));
        return;
    }
    if personal && !ctx.shared.unlocked.load(Ordering::Acquire) {
        ctx.reply(Reply::PendingPersonalDrop(Box::new(payload)));
        return;
    }
    let input = DropResolveInput {
        text: payload.text.as_deref(),
        html: payload.html.as_deref(),
        download_url: payload.download_url.as_deref(),
        uri_list: payload.uri_list.as_deref(),
        image_url: None,
        raw_image_bytes: &payload.png,
        raw_width: 0,
        raw_height: 0,
        raw_stride: 0,
        file_paths: payload.files.clone(),
        allow_network: false,
    };
    match ctx.host.drop_resolve_capture(&input) {
        Ok(mut capture) => {
            capture.target_category = if personal {
                Some("Personal".to_owned())
            } else {
                category
            };
            import(ctx, capture, ImportMode::Drop);
        }
        Err(e) => {
            log::error("CLIPBOARD", &format!("drop failed: {e}"));
            ctx.reply(Reply::Status("clipboard.readError"));
        }
    }
}
