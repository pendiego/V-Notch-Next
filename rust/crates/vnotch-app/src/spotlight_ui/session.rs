//! The command bar's window on Slint: created on first use, kept hidden between uses, and driven by the model. Everything
//! here runs on the `vnotch-slint` thread, which owns the window; the shortcut reaches it through `runtime::post`.

use std::cell::{Cell, RefCell};
#[cfg(windows)]
use std::ptr::null_mut;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
#[cfg(windows)]
use slint::{PhysicalPosition, WindowPosition};
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;

use super::actions::ActionItem;
use super::layout;
use super::model::{Key, Mods, Spotlight, Tone};
#[cfg(windows)]
use super::morph::{self, NotchBody};
#[cfg(windows)]
use super::place::{self, Target};
use super::rows::{Icon, Row, title_parts};
use crate::i18n::tr;
use crate::log;
use crate::settings_ui::live;
use crate::slint_ui::generated::{
    ActionRow, SpotlightBridge, SpotlightRow, SpotlightWindow, TitlePart,
};
#[cfg(windows)]
use crate::slint_ui::native;

const TAG: &str = "SPOTLIGHT";
/// How often the shown bar takes the engine's news and moves its animation.
const TICK: Duration = Duration::from_millis(16);

thread_local! {
    /// The bar, created on the first shortcut press and kept until shutdown.
    static BAR: RefCell<Option<Rc<Bar>>> = const { RefCell::new(None) };
}

/// The window, its model and what the window currently shows.
struct Bar {
    view: SpotlightWindow,
    model: RefCell<Spotlight>,
    rows: Rc<VecModel<SpotlightRow>>,
    /// `(rows revision, first row, end row)` the rows model was last filled for.
    shown: Cell<(u64, usize, usize)>,
    /// The quick actions' rows, changed in place: a model replaced under the pointer drops the press on an action.
    actions: Rc<VecModel<ActionRow>>,
    /// `(rows revision, selected slot)` the quick actions' target row was last set for; `None` while the panel is shut.
    actions_for: Cell<Option<(u64, Option<usize>)>>,
    /// `(width, height, top)` in device pixels of the window's clip: the window from `top` down.
    #[cfg(windows)]
    clip: Cell<(i32, i32, i32)>,
    #[cfg(windows)]
    hwnd: Cell<HWND>,
    /// Drives the shown bar. Held here: dropping it stops the timer.
    tick: Timer,
}

/// Opens the bar when it is hidden or fading out, and starts its close when it is shown: the Spotlight shortcut.
pub(super) fn toggle() {
    let Some(bar) = ensure() else {
        return;
    };
    let reopen = !bar.view.window().is_visible()
        || bar.model.try_borrow_mut().is_ok_and(|mut model| {
            model.closing() || {
                model.begin_close();
                false
            }
        });
    if reopen {
        show(&bar);
    }
}

/// Destroys the bar's window and stops its engine. Called as the Slint loop ends.
pub(crate) fn close_for_shutdown() {
    if let Some(bar) = BAR.with(|cell| cell.borrow_mut().take()) {
        bar.tick.stop();
        let _ = bar.view.hide();
    }
}

/// The bar, creating it on first use; `None` when it cannot be created.
fn ensure() -> Option<Rc<Bar>> {
    if let Some(bar) = BAR.with(|cell| cell.borrow().clone()) {
        return Some(bar);
    }
    match create() {
        Ok(bar) => {
            BAR.with(|cell| *cell.borrow_mut() = Some(Rc::clone(&bar)));
            Some(bar)
        }
        Err(e) => {
            log::error(TAG, &e);
            None
        }
    }
}

fn create() -> Result<Rc<Bar>, String> {
    let view = SpotlightWindow::new().map_err(|e| format!("window could not open: {e}"))?;
    crate::slint_ui::sync_theme(&view);
    let max_slots = usize::try_from(view.get_max_slots()).unwrap_or(1).max(1);
    let mut model = Spotlight::new(&live::current(), max_slots);
    model.attach()?;
    let rows = Rc::new(VecModel::default());
    view.set_rows(slint::ModelRc::from(Rc::clone(&rows)));
    let actions = Rc::new(VecModel::default());
    view.set_actions(ModelRc::from(Rc::clone(&actions)));
    let bar = Rc::new(Bar {
        view,
        model: RefCell::new(model),
        rows,
        shown: Cell::new((u64::MAX, 0, 0)),
        actions,
        actions_for: Cell::new(None),
        #[cfg(windows)]
        clip: Cell::new((0, 0, 0)),
        #[cfg(windows)]
        hwnd: Cell::new(null_mut()),
        tick: Timer::default(),
    });
    wire(&bar);
    Ok(bar)
}

/// Connects the window's callbacks to the model.
fn wire(bar: &Rc<Bar>) {
    let bridge = bar.view.global::<SpotlightBridge<'_>>();
    let weak = Rc::downgrade(bar);
    bridge.on_edited({
        let weak = weak.clone();
        move |text| act(&weak, |m| m.edited(text.as_str()))
    });
    bridge.on_press({
        let weak = weak.clone();
        move |slot| act(&weak, |m| m.press(index(slot)))
    });
    bridge.on_context({
        let weak = weak.clone();
        move |slot| act(&weak, |m| m.context(index(slot)))
    });
    bridge.on_action_hover({
        let weak = weak.clone();
        move |i| act(&weak, |m| m.action_hover(index(i)))
    });
    bridge.on_action_press({
        let weak = weak.clone();
        move |i| act(&weak, |m| m.action_press(index(i)))
    });
    bridge.on_back({
        let weak = weak.clone();
        move || act(&weak, Spotlight::close_actions)
    });
    bridge.on_dismiss({
        let weak = weak.clone();
        move || act(&weak, Spotlight::dismiss)
    });
    bridge.on_wheel({
        let weak = weak.clone();
        move |lines| act(&weak, |m| m.wheel(lines))
    });
    bridge.on_focus_changed({
        let weak = weak.clone();
        move |focused| act(&weak, |m| m.focus(focused))
    });
    bridge.on_key(move |code, ctrl, shift| {
        let Some(bar) = weak.upgrade() else {
            return false;
        };
        let took = Key::from_code(code).is_some_and(|key| {
            bar.model
                .try_borrow_mut()
                .is_ok_and(|mut m| m.key(key, Mods { ctrl, shift }))
        });
        settle(&bar);
        took
    });
}

/// A slot number from Slint; a negative one matches no row.
fn index(slot: i32) -> usize {
    usize::try_from(slot).unwrap_or(usize::MAX)
}

/// Runs `change` on the model, then closes or redraws the bar.
fn act(weak: &std::rc::Weak<Bar>, change: impl FnOnce(&mut Spotlight)) {
    let Some(bar) = weak.upgrade() else {
        return;
    };
    if let Ok(mut model) = bar.model.try_borrow_mut() {
        change(&mut model);
    }
    settle(&bar);
}

/// Closes the bar when the model asked to, else shows its new state.
fn settle(bar: &Bar) {
    if !bar.view.window().is_visible() {
        return;
    }
    let closed = bar.model.try_borrow_mut().is_ok_and(|mut model| {
        if model.take_hide() {
            model.begin_close();
        }
        model.closed()
    });
    if closed {
        hide(bar);
    } else {
        refresh(bar);
    }
}

fn hide(bar: &Bar) {
    bar.tick.stop();
    if let Err(e) = bar.view.hide() {
        log::error(TAG, &format!("hide: {e}"));
    }
}

/// Starts a session: clears the bar, places it on the monitor under the pointer and gives it the foreground.
fn show(bar: &Rc<Bar>) {
    if let Ok(mut model) = bar.model.try_borrow_mut() {
        model.open(&live::current());
    }
    let view = &bar.view;
    crate::slint_ui::sync_theme(view);
    view.set_query(SharedString::new());
    set_texts(view);
    #[cfg(windows)]
    place_window(bar);
    refresh(bar);
    if let Err(e) = view.show() {
        log::error(TAG, &format!("show: {e}"));
        return;
    }
    #[cfg(windows)]
    let hwnd = native::native_handle(view.window());
    #[cfg(windows)]
    if hwnd.is_null() {
        native::when_native(view.as_weak(), TAG, |hwnd| {
            if let Some(bar) = BAR.with(|cell| cell.borrow().clone()) {
                front(&bar, hwnd);
            }
        });
    } else {
        front(bar, hwnd);
    }
    let weak = Rc::downgrade(bar);
    bar.tick.start(TimerMode::Repeated, TICK, move || {
        if let Some(bar) = weak.upgrade() {
            tick(&bar);
        }
    });
}

/// Places the window on the monitor under the pointer and plans the morph from the notch: the window reaches up to the
/// notch so the panel can start inside it.
#[cfg(windows)]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "screen pixels and DIP offsets are far inside f32 and i32 range"
)]
fn place_window(bar: &Bar) {
    let view = &bar.view;
    let margin = (view.get_win_width() - view.get_panel_width()) / 2.0;
    let target = Target::under_pointer();
    let (x, y) = target.corner(view.get_win_width(), margin);
    let scale = target.scale;
    let rest = ((x as f32 / scale) + margin, (y as f32 / scale) + margin);
    let monitor = (target.monitor.left, target.monitor.top, target.monitor.right, target.monitor.bottom);
    let notch = crate::notch_ui::screen_rect::current()
        .filter(|n| morph::on_monitor((n.left + n.width / 2, n.top + n.height / 2), monitor))
        .map(|n| NotchBody {
            left: n.left as f32 / scale,
            top: n.top as f32 / scale,
            width: n.width as f32 / scale,
            height: n.height as f32 / scale,
            bottom_radius: n.bottom_radius,
        });
    let plan = morph::plan(notch, rest, view.get_panel_width(), layout::SEARCH_H, margin);
    if let Ok(mut model) = bar.model.try_borrow_mut() {
        model.set_morph(plan);
    }
    view.set_top_extra(plan.extra_top);
    let y = y - (plan.extra_top * scale).round() as i32;
    view.window()
        .set_position(WindowPosition::Physical(PhysicalPosition::new(x, y)));
}

/// Dresses the native window, clips it to the panel and its shadow margin, takes the foreground and focuses the query.
#[cfg(windows)]
fn front(bar: &Bar, hwnd: HWND) {
    bar.hwnd.set(hwnd);
    place::apply_styles(hwnd);
    bar.clip.set((0, 0, 0));
    clip(bar);
    place::bring_to_front(hwnd);
    bar.view.invoke_focus_query();
}

fn tick(bar: &Bar) {
    if !bar.view.window().is_visible() {
        bar.tick.stop();
        return;
    }
    if let Ok(mut model) = bar.model.try_borrow_mut() {
        model.tick();
    }
    settle(bar);
}

/// Pushes the model's state to the window.
fn refresh(bar: &Bar) {
    let Ok(model) = bar.model.try_borrow() else {
        return;
    };
    let view = &bar.view;
    view.set_list_height(model.list_height());
    let (range, rows) = model.visible();
    let shown = (model.rows_rev(), range.start, range.end);
    if bar.shown.get() != shown {
        bar.shown.set(shown);
        fill_rows(&bar.rows, rows, range.start, model.published_query(), |icon| {
            model.icon_image(icon)
        });
    }
    view.set_selected_slot(
        model
            .selected_slot()
            .and_then(|slot| i32::try_from(slot).ok())
            .unwrap_or(-1),
    );
    view.set_chip(model.chip().unwrap_or_default().into());
    let (strip, danger) = model
        .strip()
        .map_or(("", false), |(text, tone)| (text, tone == Tone::Danger));
    view.set_strip_text(strip.into());
    view.set_strip_danger(danger);
    view.set_empty_message(model.empty_message().unwrap_or_default().into());
    view.set_empty_hint(model.empty_hint().unwrap_or_default().into());
    view.set_searching(model.searching());
    view.set_open_progress(model.open_progress());
    view.set_ghost(model.completion().unwrap_or_default().into());
    view.set_shake_x(model.shake_x());
    let plan = model.morph();
    view.set_morph_notch(plan.from_notch);
    view.set_morph_w(plan.width);
    view.set_morph_h(plan.height);
    view.set_morph_r(plan.radius);
    view.set_morph_dx(plan.dx);
    view.set_morph_dy(plan.dy);
    match model.actions() {
        Some((items, selected)) => {
            view.set_actions_open(true);
            view.set_action_selected(i32::try_from(selected).unwrap_or(0));
            fill_actions(&bar.actions, items);
            let target = (model.rows_rev(), model.selected_slot());
            if bar.actions_for.get() != Some(target) {
                bar.actions_for.set(Some(target));
                if let Some(row) = model.target_row() {
                    view.set_actions_target(row_data(row, model.icon_image(&row.icon), usize::MAX, ""));
                }
            }
        }
        None => {
            bar.actions_for.set(None);
            view.set_actions_open(false);
        }
    }
    drop(model);
    #[cfg(windows)]
    clip(bar);
}

/// Clips the window to the panel and its shadow margin when its size changed: the transparent rest of the window
/// neither draws nor takes clicks.
#[cfg(windows)]
fn clip(bar: &Bar) {
    let hwnd = bar.hwnd.get();
    if hwnd.is_null() {
        return;
    }
    let view = &bar.view;
    let scale = view.window().scale_factor();
    let px = |dip: f32| (dip * scale).round() as i32;
    // While the panel morphs the window's whole height is live; once it rests, the room above it passes clicks through.
    let settled = bar.model.try_borrow().is_ok_and(|model| model.settled());
    let top = if settled { px(view.get_top_extra()) } else { 0 };
    let key = (px(view.get_win_width()), px(view.get_win_height()), top);
    if bar.clip.get() != key {
        bar.clip.set(key);
        place::clip_rect(hwnd, (key.0, key.1), key.2);
    }
}

/// Sets the window's translated placeholder.
pub(super) fn set_texts(view: &SpotlightWindow) {
    view.set_placeholder(tr("spotlight.placeholder").into());
}

/// Makes `model` show `items`, touching only the rows that differ so the repeater keeps its row instances.
fn fill_actions(model: &VecModel<ActionRow>, items: &[ActionItem]) {
    let want = |item: &ActionItem| ActionRow {
        label: item.label.as_str().into(),
        glyph: item.glyph.to_string().into(),
    };
    while model.row_count() > items.len() {
        model.remove(model.row_count() - 1);
    }
    for (i, item) in items.iter().enumerate() {
        let row = want(item);
        if i >= model.row_count() {
            model.push(row);
        } else if model.row_data(i).as_ref() != Some(&row) {
            model.set_row_data(i, row);
        }
    }
}

/// Makes `model` show `rows`, the first of which is row `first` of the list, changing the rows in place so a row under
/// the pointer keeps its hover state.
pub(super) fn fill_rows(
    model: &VecModel<SpotlightRow>,
    rows: &[Row],
    first: usize,
    query: &str,
    icon_image: impl Fn(&Icon) -> Option<Image>,
) {
    for (i, row) in rows.iter().enumerate() {
        let data = row_data(row, icon_image(&row.icon), first + i, query);
        if i < model.row_count() {
            model.set_row_data(i, data);
        } else {
            model.push(data);
        }
    }
    while model.row_count() > rows.len() {
        model.remove(model.row_count() - 1);
    }
}

/// The window's data for the `index`th row of the list, with its title cut at the matches of `query`, its shell icon
/// when it has loaded and its Ctrl+digit badge when one of the first nine.
fn row_data(row: &Row, image: Option<Image>, index: usize, query: &str) -> SpotlightRow {
    let glyph = match &row.icon {
        Icon::Glyph(glyph)
        | Icon::Shell {
            fallback: glyph, ..
        } => *glyph,
    };
    let parts: Vec<TitlePart> = title_parts(&row.title, query)
        .into_iter()
        .map(|part| TitlePart {
            text: part.text.into(),
            hit: part.hit,
        })
        .collect();
    SpotlightRow {
        title: row.title.as_str().into(),
        parts: ModelRc::new(VecModel::from(parts)),
        source: row.source.as_str().into(),
        glyph: glyph.to_string().into(),
        has_icon: image.is_some(),
        icon: image.unwrap_or_default(),
        pinned: row.pinned,
        hotkey: if index < 9 {
            format!("Ctrl+{}", index + 1).into()
        } else {
            SharedString::new()
        },
    }
}
