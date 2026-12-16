//! The tray menu's window on Slint: created on first use, kept hidden between uses and driven by the entries of the
//! latest open. Everything here runs on the `vnotch-slint` thread; `show` reaches it through `runtime::post`.

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;
use std::rc::Rc;

use slint::{ComponentHandle, LogicalSize, ModelRc, PhysicalPosition, VecModel, WindowPosition};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_COMMAND};

use super::model::{self, Entry};
use super::row;
use crate::log;
use crate::slint_ui::generated::{TrayMenuBridge, TrayMenuRow, TrayMenuWindow};
use crate::slint_ui::native;
use crate::slint_ui::open_fade::OpenFade;
use crate::spotlight_ui::place::{self, Target};

const TAG: &str = "TRAY";
/// Key codes the window sends (`TrayMenuBridge.key`): Escape, Enter, Up, Down.
const KEY_ESCAPE: i32 = 1;
const KEY_ENTER: i32 = 2;
const KEY_UP: i32 = 3;
const KEY_DOWN: i32 = 4;
/// Duration of the menu's enter motion.
const OPEN_MS: f64 = 160.0;

thread_local! {
    /// The menu, created on the first right click and kept until the Slint loop ends.
    static MENU: RefCell<Option<Rc<Menu>>> = const { RefCell::new(None) };
}

struct Menu {
    view: TrayMenuWindow,
    rows: Rc<VecModel<TrayMenuRow>>,
    open: RefCell<Open>,
    /// `(width, height, diameter)` in device pixels of the window's clip.
    clip: Cell<(i32, i32, i32)>,
    hwnd: Cell<HWND>,
    fade: OpenFade,
}

/// The latest open: the window commands go to, its lines and the highlighted one.
struct Open {
    owner: HWND,
    entries: Vec<Entry>,
    selected: Option<usize>,
    /// Whether the window has had the focus since it opened. Losing focus before that is the window settling, not a
    /// dismissal.
    activated: bool,
}

/// Opens the menu at the pointer for `owner`, or closes it when it is already open.
pub(super) fn show(owner: HWND, entries: Vec<Entry>) {
    let Some(menu) = ensure() else {
        return;
    };
    if menu.view.window().is_visible() {
        hide(&menu);
        return;
    }
    open(&menu, owner, entries);
}

/// The menu, creating it on first use; `None` when it cannot be created.
fn ensure() -> Option<Rc<Menu>> {
    if let Some(menu) = MENU.with(|cell| cell.borrow().clone()) {
        return Some(menu);
    }
    match create() {
        Ok(menu) => {
            MENU.with(|cell| *cell.borrow_mut() = Some(Rc::clone(&menu)));
            Some(menu)
        }
        Err(e) => {
            log::error(TAG, &e);
            None
        }
    }
}

fn create() -> Result<Rc<Menu>, String> {
    let view = TrayMenuWindow::new().map_err(|e| format!("menu could not open: {e}"))?;
    crate::slint_ui::sync_theme(&view);
    let rows = Rc::new(VecModel::default());
    view.set_rows(ModelRc::from(Rc::clone(&rows)));
    let menu = Rc::new(Menu {
        view,
        rows,
        open: RefCell::new(Open {
            owner: null_mut(),
            entries: Vec::new(),
            selected: None,
            activated: false,
        }),
        clip: Cell::new((0, 0, 0)),
        hwnd: Cell::new(null_mut()),
        fade: OpenFade::default(),
    });
    wire(&menu);
    Ok(menu)
}

/// Connects the window's callbacks to the menu.
fn wire(menu: &Rc<Menu>) {
    let bridge = menu.view.global::<TrayMenuBridge<'_>>();
    let weak = Rc::downgrade(menu);
    bridge.on_press({
        let weak = weak.clone();
        move |slot| {
            if let (Some(menu), Ok(index)) = (weak.upgrade(), usize::try_from(slot)) {
                activate(&menu, index);
            }
        }
    });
    bridge.on_hover({
        let weak = weak.clone();
        move |slot| {
            if let (Some(menu), Ok(index)) = (weak.upgrade(), usize::try_from(slot)) {
                if is_item(&menu, index) {
                    select(&menu, Some(index));
                }
            }
        }
    });
    bridge.on_key(move |code| weak.upgrade().is_some_and(|menu| key(&menu, code)));
    let weak = Rc::downgrade(menu);
    bridge.on_focus_changed(move |focused| {
        if let Some(menu) = weak.upgrade() {
            focus(&menu, focused);
        }
    });
}

/// Fills the menu with `entries`, places it at the pointer and gives it the foreground.
fn open(menu: &Rc<Menu>, owner: HWND, entries: Vec<Entry>) {
    crate::slint_ui::sync_theme(&menu.view);
    let rows: Vec<TrayMenuRow> = entries.iter().map(row).collect();
    let height = model::panel_height(&entries);
    let target = Target::under_pointer();
    let px = |dip: f32| (dip * target.scale).round() as i32;
    let (x, y) = model::anchor(
        (
            target.work.left,
            target.work.top,
            target.work.right,
            target.work.bottom,
        ),
        (target.cursor.x, target.cursor.y),
        (px(model::WIDTH), px(height)),
    );
    menu.rows.set_vec(rows);
    *menu.open.borrow_mut() = Open {
        owner,
        entries,
        selected: None,
        activated: false,
    };
    menu.clip.set((0, 0, 0));
    let view = &menu.view;
    view.set_selected_slot(-1);
    view.window()
        .set_size(LogicalSize::new(model::WIDTH, height));
    view.window()
        .set_position(WindowPosition::Physical(PhysicalPosition::new(x, y)));
    let weak = view.as_weak();
    menu.fade.play(OPEN_MS, move |p| {
        if let Some(view) = weak.upgrade() {
            view.set_open_progress(p);
        }
    });
    if let Err(e) = view.show() {
        log::error(TAG, &format!("show: {e}"));
        return;
    }
    let hwnd = native::native_handle(view.window());
    if hwnd.is_null() {
        native::when_native(view.as_weak(), TAG, |hwnd| {
            if let Some(menu) = MENU.with(|cell| cell.borrow().clone()) {
                front(&menu, hwnd);
            }
        });
    } else {
        front(menu, hwnd);
    }
}

/// Dresses the native window, clips it to the panel's rounded shape, takes the foreground and focuses the menu.
fn front(menu: &Menu, hwnd: HWND) {
    menu.hwnd.set(hwnd);
    place::apply_styles(hwnd);
    clip(menu);
    place::bring_to_front(hwnd);
    menu.view.invoke_focus_menu();
}

/// Clips the window to the panel's rounded shape when its size changed.
fn clip(menu: &Menu) {
    let hwnd = menu.hwnd.get();
    if hwnd.is_null() {
        return;
    }
    let scale = menu.view.window().scale_factor();
    let px = |dip: f32| (dip * scale).round() as i32;
    let key = (
        px(model::WIDTH),
        px(model::panel_height(&menu.open.borrow().entries)),
        px(menu.view.get_corner() * 2.0),
    );
    if menu.clip.get() != key {
        menu.clip.set(key);
        place::clip_rounded(hwnd, (key.0, key.1), key.2);
    }
}

fn hide(menu: &Menu) {
    if let Err(e) = menu.view.hide() {
        log::error(TAG, &format!("hide: {e}"));
    }
}

/// Runs the chosen item: closes the menu and posts its command id to the owner, as the native menu did.
fn activate(menu: &Menu, index: usize) {
    let (owner, id) = {
        let open = menu.open.borrow();
        match open.entries.get(index) {
            Some(Entry::Item { id, .. }) => (open.owner, *id),
            _ => return,
        }
    };
    hide(menu);
    // SAFETY: `owner` is the window that opened the menu on this thread's behalf; a stale handle makes the post fail.
    unsafe { PostMessageW(owner, WM_COMMAND, id, 0) };
}

fn is_item(menu: &Menu, index: usize) -> bool {
    matches!(
        menu.open.borrow().entries.get(index),
        Some(Entry::Item { .. })
    )
}

fn select(menu: &Menu, index: Option<usize>) {
    menu.open.borrow_mut().selected = index;
    let slot = index.map_or(-1, |i| i32::try_from(i).unwrap_or(-1));
    menu.view.set_selected_slot(slot);
}

/// Handles a key the text-free menu owns: Escape closes, Enter runs the highlighted item, Up and Down step.
fn key(menu: &Menu, code: i32) -> bool {
    let selected = menu.open.borrow().selected;
    match code {
        KEY_ESCAPE => hide(menu),
        KEY_ENTER => {
            if let Some(index) = selected {
                activate(menu, index);
            }
        }
        KEY_UP | KEY_DOWN => {
            let next = model::step(&menu.open.borrow().entries, selected, code == KEY_DOWN);
            select(menu, next);
        }
        _ => return false,
    }
    true
}

/// Closes the menu when it loses the focus after gaining it: a click outside, or another window taking the keyboard.
fn focus(menu: &Menu, focused: bool) {
    if focused {
        menu.open.borrow_mut().activated = true;
    } else if menu.open.borrow().activated && menu.view.window().is_visible() {
        hide(menu);
    }
}
