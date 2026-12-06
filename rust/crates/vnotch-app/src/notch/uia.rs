//! UI Automation provider of the notch window (C# `MainWindow.Accessibility.cs`, `Controls/ActionBorder.cs`).
//!
//! The window is the fragment root, named `V-Notch`. While the notch is open, its children are the navigation tabs,
//! the Media page's previous, play/pause and next buttons, the update icon while an update is offered, and the
//! settings gear. Each child is a button with the Invoke pattern, as C# `ActionBorderPeer` reports it.
//!
//! UI Automation calls providers on threads of its own, so each call is sent to the window's thread and answered
//! there from the shell's state. Nothing runs and nothing is kept between calls while no client asks.

#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    reason = "the #[implement] macro generates COM vtable glue with these shapes"
)]

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use windows::Win32::Foundation as wf;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4, VariantInit};
use windows::Win32::UI::Accessibility::{
    IInvokeProvider, IInvokeProvider_Impl, IRawElementProviderFragment,
    IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple,
    IRawElementProviderSimple_Impl, NavigateDirection, NavigateDirection_FirstChild,
    NavigateDirection_LastChild, NavigateDirection_NextSibling, NavigateDirection_Parent,
    NavigateDirection_PreviousSibling, ProviderOptions, ProviderOptions_ServerSideProvider,
    UIA_ButtonControlTypeId, UIA_CONTROLTYPE_ID, UIA_ControlTypePropertyId,
    UIA_E_ELEMENTNOTAVAILABLE, UIA_HasKeyboardFocusPropertyId, UIA_InvokePatternId,
    UIA_IsEnabledPropertyId, UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId, UIA_NamePropertyId,
    UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_WindowControlTypeId, UiaAppendRuntimeId,
    UiaHostProviderFromHwnd, UiaRect, UiaReturnRawElementProvider, UiaRootObjectId,
};
use windows::core::{Error, HRESULT, IUnknown, Interface, Result, implement};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, SendMessageW, WM_APP, WM_GETOBJECT,
};

use super::{State, on_click, request_frame, set_keyboard, state_ref};
use crate::widgets::Shell;
use crate::{i18n, nav};

/// Message that carries a provider's call to the window's thread; `lParam` is the address of a [`Call`].
pub const WM_UIA_CALL: u32 = WM_APP + 0x40;
/// Transport buttons on the Media page: previous, play or pause, next.
const TRANSPORT: usize = 3;

/// An element of the window, in navigation order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Element {
    /// The window itself: the fragment root.
    Root,
    /// Navigation tab in slot `index`.
    Tab(usize),
    /// Media transport button: 0 previous, 1 play or pause, 2 next.
    Transport(usize),
    /// The update icon.
    Update,
    /// The settings gear.
    Gear,
}

impl Element {
    /// Buttons take the Invoke pattern; the window does not.
    const fn is_button(self) -> bool {
        !matches!(self, Self::Root)
    }

    /// Distinct per element, for the runtime id.
    fn code(self) -> i32 {
        match self {
            Self::Root => 0,
            Self::Tab(index) => 0x100 + i32::try_from(index).unwrap_or(0),
            Self::Transport(index) => 0x200 + i32::try_from(index).unwrap_or(0),
            Self::Update => 0x300,
            Self::Gear => 0x301,
        }
    }
}

/// A question or an action for the window's thread.
#[derive(Clone, Copy)]
enum Op {
    /// What an element is and where it is.
    Facts(Element),
    /// Moves the keyboard focus to an element.
    Focus(Element),
    /// Presses an element as a click at its centre does.
    Invoke(Element),
    /// The element under a screen point, in physical pixels.
    Hit(f64, f64),
}

/// What the window's thread reports about an element.
#[derive(Default)]
struct Facts {
    /// Whether the element is on screen now.
    exists: bool,
    name: String,
    focusable: bool,
    focused: bool,
    /// The element's box in screen pixels.
    bounds: UiaRect,
    /// The window's children in navigation order; only the fragment root has them.
    children: Vec<Element>,
    /// The focused element; only the fragment root reports it.
    focus: Option<Element>,
}

/// The window's answer to a [`Call`].
#[derive(Default)]
enum Out {
    /// No answer: the window is gone.
    #[default]
    Unanswered,
    Facts(Facts),
    Hit(Option<Element>),
    /// Whether the action ran; `false` when the element is not on screen.
    Done(bool),
}

/// A call in flight, filled in by the window's thread while its sender waits.
struct Call {
    op: Op,
    out: Out,
}

/// The window's own element. UI Automation reaches it through `UiaReturnRawElementProvider`.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragmentRoot,
    IRawElementProviderFragment
)]
struct RootProvider {
    hwnd: isize,
}

/// A child of the window: a button, reached through its fragment root.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider
)]
struct ElementProvider {
    hwnd: isize,
    element: Element,
}

/// Answers `WM_GETOBJECT` for UI Automation's root object with the window's fragment root. Other objects go to
/// the default procedure.
///
/// # Safety
/// Called by Windows on the window's thread, with the message's own parameters.
pub unsafe fn on_get_object(hwnd: HWND, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if (lp as i32) != UiaRootObjectId {
        // SAFETY: the default procedure accepts any window and message it is given.
        return unsafe { DefWindowProcW(hwnd, WM_GETOBJECT, wp, lp) };
    }
    let root: IRawElementProviderSimple = RootProvider {
        hwnd: hwnd as isize,
    }
    .into();
    // SAFETY: `root` outlives the call, and UI Automation takes its own reference to it.
    let result = unsafe {
        UiaReturnRawElementProvider(wf::HWND(hwnd.cast()), wf::WPARAM(wp), wf::LPARAM(lp), &root)
    };
    result.0
}

/// Calls waiting for the window's thread, by id. The message carries only the id, so a message sent by another
/// process can at worst name a call that does not exist (answered with 0) and never becomes a Rust reference.
static CALLS: Mutex<Vec<(usize, Call)>> = Mutex::new(Vec::new());
static NEXT_CALL: AtomicUsize = AtomicUsize::new(1);

fn calls() -> MutexGuard<'static, Vec<(usize, Call)>> {
    CALLS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Answers the call whose id is `id`, on the window's thread.
///
/// # Safety
/// `hwnd` must be the live notch window whose thread this runs on.
pub unsafe fn serve(hwnd: HWND, id: WPARAM) -> LRESULT {
    let Some(op) = calls()
        .iter()
        .find(|(key, _)| *key == id)
        .map(|(_, call)| call.op)
    else {
        return 0;
    };
    // SAFETY: `hwnd` is the live window, and this runs on its thread, where its state is attached.
    let Some(st) = (unsafe { state_ref(hwnd) }) else {
        return 0;
    };
    let out = answer(st, hwnd, op);
    if let Some((_, call)) = calls().iter_mut().find(|(key, _)| *key == id) {
        call.out = out;
    }
    1
}

/// Sends `op` to the window's thread and returns its answer; `Unanswered` when the window is gone.
fn ask(hwnd: isize, op: Op) -> Out {
    let id = NEXT_CALL.fetch_add(1, Ordering::Relaxed);
    calls().push((
        id,
        Call {
            op,
            out: Out::Unanswered,
        },
    ));
    // SAFETY: a plain synchronous message carrying only the id; a dead window makes the send fail.
    unsafe {
        SendMessageW(hwnd as HWND, WM_UIA_CALL, id, 0);
    }
    let mut pending = calls();
    let at = pending.iter().position(|(key, _)| *key == id);
    at.map_or(Out::Unanswered, |at| pending.swap_remove(at).1.out)
}

/// Runs `op` on the window's thread.
fn answer(st: &State, hwnd: HWND, op: Op) -> Out {
    match op {
        Op::Facts(element) => Out::Facts(facts(st, element)),
        Op::Focus(element) => Out::Done(focus(st, hwnd, element)),
        Op::Invoke(element) => Out::Done(invoke(st, hwnd, element)),
        Op::Hit(x, y) => Out::Hit(hit(st, x, y)),
    }
}

/// The window's children while the notch is open, in navigation order: the tabs, the Media transport buttons
/// while the Media page shows, the update icon when offered, then the gear.
fn children(st: &State) -> Vec<Element> {
    if !st.rt.borrow().is_expanded() {
        return Vec::new();
    }
    let mut out: Vec<Element> = (0..st.shell.tab_views().len()).map(Element::Tab).collect();
    if st.shell.transport_rects().is_some() {
        out.extend((0..TRANSPORT).map(Element::Transport));
    }
    if st.shell.update_shown() {
        out.push(Element::Update);
    }
    out.push(Element::Gear);
    out
}

/// What `element` reports now; `exists` is false when it is not on screen.
fn facts(st: &State, element: Element) -> Facts {
    let kids = children(st);
    if element != Element::Root && !kids.contains(&element) {
        return Facts::default();
    }
    Facts {
        exists: true,
        name: name(st, element),
        focusable: matches!(element, Element::Tab(_) | Element::Gear),
        focused: focused_element(st) == Some(element),
        bounds: bounds(st, element).unwrap_or_default(),
        children: if element == Element::Root {
            kids
        } else {
            Vec::new()
        },
        focus: if element == Element::Root {
            focused_element(st)
        } else {
            None
        },
    }
}

/// The localized name of `element`, under the keys C# sets with `AutomationProperties.SetName`.
fn name(st: &State, element: Element) -> String {
    match element {
        Element::Root => vnotch_core::branding::DISPLAY_NAME.to_owned(),
        Element::Tab(index) => st
            .shell
            .tab_views()
            .get(index)
            .map_or_else(String::new, |view| i18n::tr(nav::tab_key(*view))),
        Element::Transport(0) => i18n::tr("media.previous"),
        Element::Transport(1) => i18n::tr(if st.shell.media_playing() {
            "media.pause"
        } else {
            "media.play"
        }),
        Element::Transport(_) => i18n::tr("media.next"),
        Element::Update => i18n::tr("tooltip.downloadUpdate"),
        Element::Gear => i18n::tr("tooltip.settings"),
    }
}

/// The keyboard focus stop as an element: a tab, or the gear past the last tab.
fn focused_element(st: &State) -> Option<Element> {
    let stop = st.shell.focus_stop()?;
    let tabs = st.shell.tab_views().len();
    match stop.cmp(&tabs) {
        std::cmp::Ordering::Less => Some(Element::Tab(stop)),
        std::cmp::Ordering::Equal => Some(Element::Gear),
        std::cmp::Ordering::Greater => None,
    }
}

/// The keyboard focus stop of a focusable element.
fn stop_of(st: &State, element: Element) -> Option<usize> {
    match element {
        Element::Tab(index) => Some(index),
        Element::Gear => Some(st.shell.tab_views().len()),
        _ => None,
    }
}

/// The element's box in screen pixels; `None` when it is not on screen.
fn bounds(st: &State, element: Element) -> Option<UiaRect> {
    if element == Element::Root {
        Some(shape_rect(st))
    } else {
        dip_rect(st, element).map(|rect| to_screen(st, rect))
    }
}

/// The element's box in DIPs from the page's top-left corner, as the hit test lays it out.
fn dip_rect(st: &State, element: Element) -> Option<(f32, f32, f32, f32)> {
    match element {
        Element::Root => None,
        Element::Tab(index) => st.shell.tab_rect(index),
        Element::Transport(index) => st
            .shell
            .transport_rects()
            .and_then(|rects| rects.get(index).copied()),
        Element::Update => st
            .shell
            .update_shown()
            .then(|| Shell::update_rect(page_width(st))),
        Element::Gear => Some(Shell::gear_rect(page_width(st))),
    }
}

/// Width of the open page in DIPs.
fn page_width(st: &State) -> f32 {
    st.shell.page_size_now(st.metrics.get().island).0 as f32
}

/// The page's top-left corner in screen pixels and the DIP scale: the origin the hit test measures from.
fn page_origin(st: &State) -> (f64, f64, f64) {
    let rt = st.rt.borrow();
    let metrics = st.metrics.get();
    let (shape_width, _) = rt.shape_px(&metrics);
    let left = f64::from(rt.window_left) + (f64::from(rt.window_width) - shape_width) / 2.0;
    let top = f64::from(rt.window_top) + metrics.top_offset_dip() * rt.scale;
    (left, top, rt.scale)
}

/// The notch's outline in screen pixels: the area the hit test clips the window to.
fn shape_rect(st: &State) -> UiaRect {
    let (left, top, _) = page_origin(st);
    let (width, height) = st.rt.borrow().shape_px(&st.metrics.get());
    UiaRect {
        left,
        top,
        width,
        height,
    }
}

/// Maps a page-space DIP rectangle `(left, top, width, height)` to screen pixels.
fn to_screen(
    st: &State,
    (dip_left, dip_top, dip_width, dip_height): (f32, f32, f32, f32),
) -> UiaRect {
    let (left, top, scale) = page_origin(st);
    UiaRect {
        left: left + f64::from(dip_left) * scale,
        top: top + f64::from(dip_top) * scale,
        width: f64::from(dip_width) * scale,
        height: f64::from(dip_height) * scale,
    }
}

/// Whether the screen point `(x, y)` lies within `rect`.
fn contains(rect: UiaRect, x: f64, y: f64) -> bool {
    (rect.left..=rect.left + rect.width).contains(&x)
        && (rect.top..=rect.top + rect.height).contains(&y)
}

/// The child under the screen point `(x, y)`, or the window itself inside the notch's outline.
fn hit(st: &State, x: f64, y: f64) -> Option<Element> {
    children(st)
        .into_iter()
        .find(|element| bounds(st, *element).is_some_and(|rect| contains(rect, x, y)))
        .or_else(|| contains(shape_rect(st), x, y).then_some(Element::Root))
}

/// Moves the keyboard focus to `element`, as the tray's Expand does; returns whether the element is on screen.
fn focus(st: &State, hwnd: HWND, element: Element) -> bool {
    if !children(st).contains(&element) {
        return false;
    }
    if let Some(stop) = stop_of(st, element) {
        st.shell.set_focus_stop(stop);
        // SAFETY: runs on the window's own thread, which owns `hwnd`.
        unsafe {
            set_keyboard(hwnd, true);
            request_frame(hwnd);
        }
    }
    true
}

/// Presses `element` as a click at its centre does, through the same path; returns whether it is on screen.
fn invoke(st: &State, hwnd: HWND, element: Element) -> bool {
    if !children(st).contains(&element) {
        return false;
    }
    let Some(rect) = bounds(st, element) else {
        return false;
    };
    let (window_left, window_top) = {
        let rt = st.rt.borrow();
        (rt.window_left, rt.window_top)
    };
    let centre_x = rect.left + rect.width / 2.0 - f64::from(window_left);
    let centre_y = rect.top + rect.height / 2.0 - f64::from(window_top);
    // SAFETY: runs on the window's own thread, which owns `hwnd`; the point is the element's centre in client pixels.
    unsafe { on_click(hwnd, client_lparam(centre_x, centre_y)) };
    true
}

/// Packs a client point into an `lParam` the way the window's mouse messages carry it: signed 16-bit halves.
fn client_lparam(x: f64, y: f64) -> LPARAM {
    let (x, y) = (x.round() as i16, y.round() as i16);
    (isize::from(y) << 16) | (isize::from(x) & 0xffff)
}

/// The runtime id of `element`: UI Automation's id for the window, then the element's code. The fragment root has
/// none (null), and UI Automation supplies the window's own.
fn runtime_id(element: Element) -> *mut SAFEARRAY {
    if element == Element::Root {
        return null_mut();
    }
    let (head, code) = (UiaAppendRuntimeId as i32, element.code());
    // SAFETY: creates a new two-element I4 vector; on success its ownership passes to UI Automation, which destroys it.
    let array = unsafe { SafeArrayCreateVector(VT_I4, 0, 2) };
    if array.is_null() {
        return null_mut();
    }
    if put_i4(array, 0, head) && put_i4(array, 1, code) {
        return array;
    }
    // SAFETY: `array` was created above and nothing else holds it.
    let _ = unsafe { SafeArrayDestroy(array) };
    null_mut()
}

/// Stores `value` at `index` of the two-element I4 vector `array`.
fn put_i4(array: *mut SAFEARRAY, index: i32, value: i32) -> bool {
    // SAFETY: `array` is a live I4 vector of two elements, and `index` is in range.
    unsafe { SafeArrayPutElement(array, &raw const index, (&raw const value).cast()).is_ok() }
}

/// An empty `VARIANT`, which UI Automation reads as "no value".
fn empty_variant() -> VARIANT {
    // SAFETY: `VariantInit` only sets the variant to `VT_EMPTY`, which owns no resources.
    unsafe { VariantInit() }
}

/// The property `id` of `element`; empty for a property the element does not have.
fn property(hwnd: isize, element: Element, id: UIA_PROPERTY_ID) -> VARIANT {
    let Out::Facts(facts) = ask(hwnd, Op::Facts(element)) else {
        return empty_variant();
    };
    if !facts.exists {
        return empty_variant();
    }
    if id == UIA_NamePropertyId {
        VARIANT::from(facts.name.as_str())
    } else if id == UIA_ControlTypePropertyId {
        VARIANT::from(control_type(element).0)
    } else if id == UIA_IsKeyboardFocusablePropertyId {
        VARIANT::from(facts.focusable)
    } else if id == UIA_HasKeyboardFocusPropertyId {
        VARIANT::from(facts.focused)
    } else if id == UIA_IsEnabledPropertyId {
        VARIANT::from(true)
    } else if id == UIA_IsOffscreenPropertyId {
        VARIANT::from(false)
    } else if id == UIA_IsInvokePatternAvailablePropertyId {
        VARIANT::from(element.is_button())
    } else {
        empty_variant()
    }
}

/// The UI Automation control type: the window is a Window, its children are Buttons (C# `ActionBorderPeer`).
fn control_type(element: Element) -> UIA_CONTROLTYPE_ID {
    if element == Element::Root {
        UIA_WindowControlTypeId
    } else {
        UIA_ButtonControlTypeId
    }
}

/// The Invoke pattern of a button; no pattern for anything else.
fn pattern(hwnd: isize, element: Element, id: UIA_PATTERN_ID) -> Result<IUnknown> {
    if !element.is_button() || id != UIA_InvokePatternId {
        return Err(Error::empty());
    }
    let invoke: IInvokeProvider = ElementProvider { hwnd, element }.into();
    invoke.cast()
}

/// The window's fragment root, as a fragment.
fn root_fragment(hwnd: isize) -> IRawElementProviderFragment {
    RootProvider { hwnd }.into()
}

/// The fragment for `element`: the root for the window itself, a child provider otherwise.
fn fragment_of(hwnd: isize, element: Element) -> IRawElementProviderFragment {
    if element == Element::Root {
        root_fragment(hwnd)
    } else {
        ElementProvider { hwnd, element }.into()
    }
}

/// The fragment next to `element` in `direction`: the first or last child of the root, the parent of a child, or
/// a sibling of a child.
fn navigate(
    hwnd: isize,
    element: Element,
    direction: NavigateDirection,
) -> Result<IRawElementProviderFragment> {
    if element != Element::Root && direction == NavigateDirection_Parent {
        return Ok(root_fragment(hwnd));
    }
    let kids = if let Out::Facts(facts) = ask(hwnd, Op::Facts(Element::Root)) {
        facts.children
    } else {
        Vec::new()
    };
    let next = if element == Element::Root {
        root_child(&kids, direction)
    } else {
        sibling(&kids, element, direction)
    };
    next.map(|next| fragment_of(hwnd, next))
        .ok_or_else(Error::empty)
}

/// The first or last child of the window, for the matching direction.
fn root_child(kids: &[Element], direction: NavigateDirection) -> Option<Element> {
    if direction == NavigateDirection_FirstChild {
        kids.first().copied()
    } else if direction == NavigateDirection_LastChild {
        kids.last().copied()
    } else {
        None
    }
}

/// The sibling of `element` in `direction`, among the window's children.
fn sibling(kids: &[Element], element: Element, direction: NavigateDirection) -> Option<Element> {
    let at = kids.iter().position(|kid| *kid == element)?;
    if direction == NavigateDirection_NextSibling {
        kids.get(at + 1).copied()
    } else if direction == NavigateDirection_PreviousSibling {
        at.checked_sub(1).and_then(|prev| kids.get(prev).copied())
    } else {
        None
    }
}

/// The box of `element` in screen pixels; an empty box when it is not on screen.
fn bounding(hwnd: isize, element: Element) -> UiaRect {
    if let Out::Facts(facts) = ask(hwnd, Op::Facts(element))
        && facts.exists
    {
        facts.bounds
    } else {
        UiaRect::default()
    }
}

/// The outcome of a focus or invoke call: success, or the element being gone.
fn acted(out: &Out) -> Result<()> {
    match out {
        Out::Done(true) => Ok(()),
        Out::Done(false) => Err(Error::from(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))),
        _ => Err(Error::from(wf::E_FAIL)),
    }
}

impl IRawElementProviderSimple_Impl for RootProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, patternid: UIA_PATTERN_ID) -> Result<IUnknown> {
        pattern(self.hwnd, Element::Root, patternid)
    }

    fn GetPropertyValue(&self, propertyid: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(property(self.hwnd, Element::Root, propertyid))
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: the window is live while UI Automation asks; its host provider is the window's own.
        unsafe { UiaHostProviderFromHwnd(wf::HWND(self.hwnd as *mut c_void)) }
    }
}

impl IRawElementProviderFragment_Impl for RootProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        navigate(self.hwnd, Element::Root, direction)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(runtime_id(Element::Root))
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(bounding(self.hwnd, Element::Root))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        // The window is not focusable itself: its children take the focus.
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(RootProvider { hwnd: self.hwnd }.into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for RootProvider_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        if let Out::Hit(Some(element)) = ask(self.hwnd, Op::Hit(x, y)) {
            Ok(fragment_of(self.hwnd, element))
        } else {
            Err(Error::empty())
        }
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        if let Out::Facts(Facts {
            focus: Some(element),
            ..
        }) = ask(self.hwnd, Op::Facts(Element::Root))
        {
            Ok(fragment_of(self.hwnd, element))
        } else {
            Err(Error::empty())
        }
    }
}

impl IRawElementProviderSimple_Impl for ElementProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, patternid: UIA_PATTERN_ID) -> Result<IUnknown> {
        pattern(self.hwnd, self.element, patternid)
    }

    fn GetPropertyValue(&self, propertyid: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(property(self.hwnd, self.element, propertyid))
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // The child's host is its fragment root, not a separate provider.
        Err(Error::empty())
    }
}

impl IRawElementProviderFragment_Impl for ElementProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        navigate(self.hwnd, self.element, direction)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(runtime_id(self.element))
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(bounding(self.hwnd, self.element))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        acted(&ask(self.hwnd, Op::Focus(self.element)))
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(RootProvider { hwnd: self.hwnd }.into())
    }
}

impl IInvokeProvider_Impl for ElementProvider_Impl {
    fn Invoke(&self) -> Result<()> {
        acted(&ask(self.hwnd, Op::Invoke(self.element)))
    }
}
