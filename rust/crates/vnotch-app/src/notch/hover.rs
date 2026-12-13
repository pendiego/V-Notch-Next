//! Hover expansion and collapse of the notch. The pointer edges come from the shared hover state; the
//! delays come from the settings. C# `QueueHoverExpand` expands after `HoverExpandDelay`, and
//! `NotchWrapper_MouseLeave` collapses after `HoverCollapseDelay`, unless `DisableMouseLeaveAutoClose`
//! is on, the notch is busy, or the Clipboard page is open.

use vnotch_core::settings::model::NotchSettings;

/// Whether the hover timer is needed: hover expansion, or collapse when the pointer leaves.
#[must_use]
pub fn wanted(cfg: &NotchSettings) -> bool {
    cfg.enable_hover_expand || !cfg.disable_mouse_leave_auto_close
}
