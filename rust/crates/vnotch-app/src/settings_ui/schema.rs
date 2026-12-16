//! Declarative settings rows. Each row names a `NotchSettings` field (or a view-level action), how it
//! is edited, when it is enabled or shown, and the i18n keys of its texts. Pages are `&'static [Row]`.

use vnotch_core::settings::model::NotchSettings;
use super::HWND;

/// Predicate over the edited settings (enablement and visibility rules).
pub type Pred = fn(&NotchSettings) -> bool;
/// Accessor for a boolean field of the settings.
pub type BoolField = fn(&mut NotchSettings) -> &mut bool;
/// Accessor for an integer field of the settings.
pub type I32Field = fn(&mut NotchSettings) -> &mut i32;
/// Accessor for a floating-point field of the settings (including Liquid Glass parameters).
pub type F64Field = fn(&mut NotchSettings) -> &mut f64;
/// Accessor for a text field of the settings.
pub type StrField = fn(&mut NotchSettings) -> &mut String;
/// Accessor for an optional text field (the API keys, stored DPAPI-sealed by the core store).
pub type SecretField = fn(&mut NotchSettings) -> &mut Option<String>;
/// Text computed from the edited settings (dynamic hints, status lines, button captions).
pub type TextFn = fn(&NotchSettings) -> String;
/// Options computed from the edited settings and the machine (devices, models, currencies).
pub type ChoicesFn = fn(&NotchSettings) -> Vec<Choice>;
/// Custom write of a toggle, for switches whose effect spans several fields (consents, presets).
pub type ToggleSet = fn(&mut NotchSettings, bool);
/// Custom write of a choice, for selections that decode into several fields (monitor index and id).
pub type ChoiceSet = fn(&mut NotchSettings, &str);
/// Reads the stored value of a custom choice.
pub type ChoiceGet = fn(&NotchSettings) -> String;
/// Runs a button: edits `cx.draft` (previewed live afterwards) and/or performs a side effect.
pub type ActionFn = fn(&mut ActionCx<'_>) -> Option<Notice>;
/// Status line of a status row, or `None` to show nothing.
pub type StatusFn = fn(&NotchSettings) -> Option<Notice>;

/// One option of a dropdown: the stored value and the text shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// Value written to the settings.
    pub value: String,
    /// Localized label.
    pub label: String,
}

impl Choice {
    /// An option storing `value` and showing `label`.
    #[must_use]
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

/// Colour family of a status text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Secondary text.
    Muted,
    /// Confirmation green (`#50C878` / `#4ADE80` in C#).
    Success,
    /// Amber (`#EAB308`).
    Warning,
    /// Red (`#EF4444`).
    Error,
}

/// A transient or computed message shown under a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Localized text.
    pub text: String,
    /// Colour family.
    pub tone: Tone,
    /// Whole percent of a progress bar drawn under the text, when set.
    pub progress: Option<u8>,
}

impl Notice {
    /// A notice with `text` in `tone`.
    #[must_use]
    pub fn new(text: impl Into<String>, tone: Tone) -> Self {
        Self {
            text: text.into(),
            tone,
            progress: None,
        }
    }

    /// The same notice with a progress bar at `percent` (capped at 100).
    #[must_use]
    pub fn progress(mut self, percent: u64) -> Self {
        self.progress = Some(percent.min(100) as u8);
        self
    }
}

/// What a button's action sees: the owning window (for dialogs) and the edited settings.
pub struct ActionCx<'a> {
    /// The settings window, owner of any dialog the action opens.
    pub hwnd: HWND,
    /// The edited settings; changes are previewed on the running notch after the action returns.
    pub draft: &'a mut NotchSettings,
}

/// A confirmation asked before a destructive or consent-bearing change; texts are i18n keys.
#[derive(Clone, Copy, Debug)]
pub struct Confirm {
    /// Dialog title.
    pub title: &'static str,
    /// Main message.
    pub message: &'static str,
    /// Secondary line (key, or a literal when it starts with `https://`).
    pub detail: Option<&'static str>,
    /// Red confirm button.
    pub danger: bool,
}

/// Slider bounds as displayed, the step, the unit and the stored-to-displayed factor.
#[derive(Clone, Copy, Debug)]
pub struct Range {
    /// Smallest displayed value.
    pub min: f64,
    /// Largest displayed value.
    pub max: f64,
    /// Snapping step of the displayed value; `0` for continuous.
    pub step: f64,
    /// Unit suffix (literal), empty for none.
    pub unit: &'static str,
    /// Displayed value = stored value × factor (opacity `0..1` shown as `50..100` uses `100`).
    pub factor: f64,
}

impl Range {
    /// Displayed bounds `min..=max` snapping to `step`, stored unscaled.
    #[must_use]
    pub const fn new(min: f64, max: f64, step: f64, unit: &'static str) -> Self {
        Self {
            min,
            max,
            step,
            unit,
            factor: 1.0,
        }
    }

    /// The same range, with the stored value multiplied by `factor` for display.
    #[must_use]
    pub const fn scaled(self, factor: f64) -> Self {
        Self { factor, ..self }
    }
}

/// A numeric field, whichever representation the settings use.
#[derive(Clone, Copy)]
pub enum Num {
    /// Integer-valued setting.
    Int(I32Field),
    /// Real-valued setting.
    Float(F64Field),
}

/// Where a dropdown's value is stored.
#[derive(Clone, Copy)]
pub enum Store {
    /// A text field holding the option value.
    Str(StrField),
    /// An integer field holding the option value.
    Int(I32Field),
    /// Custom read and write.
    Custom(ChoiceGet, ChoiceSet),
}

/// Where a dropdown's options come from.
#[derive(Clone, Copy)]
pub enum Options {
    /// Fixed options: `(stored value, label key)`.
    Fixed(&'static [(&'static str, &'static str)]),
    /// Every language the localization service has, labelled by its own name.
    Languages,
    /// Options computed at paint time.
    Dynamic(ChoicesFn),
}

/// What a text box holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKind {
    /// Free text, trimmed when committed.
    Plain,
    /// A keyboard shortcut captured from key presses (`Ctrl+Shift+V`).
    Hotkey,
    /// A `#RRGGBB` colour; invalid input keeps the previous value.
    Color,
}

/// A reorderable list stored as comma-separated tokens.
#[derive(Clone, Copy)]
pub struct OrderList {
    /// Normalized tokens of the current order.
    pub items: fn(&NotchSettings) -> Vec<String>,
    /// Writes a new order.
    pub store: fn(&mut NotchSettings, &[String]),
    /// Label of one token.
    pub label: fn(&str) -> String,
    /// Secondary line of one token, empty for none.
    pub detail: fn(&str) -> String,
}

/// A clickable button on a row.
#[derive(Clone, Copy)]
pub struct Button {
    /// i18n key of the caption.
    pub caption: &'static str,
    /// Dynamic caption overriding `caption`.
    pub caption_fn: Option<TextFn>,
    /// What clicking does.
    pub run: ActionFn,
    /// Asked first, when set.
    pub confirm: Option<Confirm>,
    /// Accent-filled primary style.
    pub primary: bool,
    /// Status line (optionally with a progress bar) shown under the label, in the button's own card.
    pub status: Option<StatusFn>,
}

/// The editor on the right of (or under) a row.
#[derive(Clone, Copy)]
pub enum Control {
    /// Section heading; the label is the heading.
    Section,
    /// Paragraph; the label is the text.
    Note,
    /// Warning paragraph in amber.
    Warning,
    /// Switch. `set` replaces the plain write; `confirm` is asked before switching on.
    Toggle {
        /// Stored flag.
        field: BoolField,
        /// Custom write.
        set: Option<ToggleSet>,
        /// Confirmation before switching on.
        confirm: Option<Confirm>,
    },
    /// Slider with its value.
    Slider(Num, Range),
    /// Dropdown.
    Choice(Store, Options),
    /// Two-option segmented choice over a boolean: `(label when false, label when true)` keys.
    Radio(BoolField, &'static str, &'static str),
    /// Single-line text box.
    Text(StrField, TextKind),
    /// Masked text box for an API key with a show/hide button.
    Secret(SecretField),
    /// Accent swatches bound to `AccentColor`.
    Accent,
    /// Navigation tab visibility and order (`NavTabOrder`, `VisibleNavTabs`).
    NavTabs,
    /// Reorderable token list.
    Order(OrderList),
    /// Performance preset list with user backup and rollback.
    Presets,
    /// One button.
    Button(Button),
    /// Status text computed from the settings; empty rows are hidden.
    Status(StatusFn),
}

/// Where a row's secondary text comes from.
#[derive(Clone, Copy)]
pub enum Hint {
    /// No secondary text.
    None,
    /// `label + ".hint"` when that key is translated.
    Auto,
    /// This i18n key.
    Key(&'static str),
    /// Computed text.
    Dynamic(TextFn),
}

/// One row of a settings page.
#[derive(Clone, Copy)]
pub struct Row {
    /// i18n key of the label (heading for sections, text for notes).
    pub label: &'static str,
    /// Secondary text.
    pub hint: Hint,
    /// Editor.
    pub control: Control,
    /// Enabled only while this holds (dimmed and inert otherwise).
    pub enabled: Option<Pred>,
    /// Shown only while this holds.
    pub visible: Option<Pred>,
    /// i18n key of a badge after the label (`settings.badge.experimental`).
    pub badge: Option<&'static str>,
    /// The badge shows only while this holds.
    pub badge_when: Option<Pred>,
    /// Indented under the previous row (C# `SettingsTreePanel` children).
    pub child: bool,
    /// Extra search words (i18n key whose text is matched but not shown).
    pub keywords: Option<&'static str>,
    /// Runs after any edit made through this row (C# per-control `_Changed` side effects).
    pub after: Option<fn(&mut NotchSettings)>,
    /// i18n key of the text an empty, unfocused text box shows (`Control::Text` rows only).
    pub placeholder: Option<&'static str>,
    /// i18n key of the reason shown under the row while its enablement rule fails.
    pub off_hint: Option<&'static str>,
    /// Section heading that starts unfolded (a page's first section always is).
    pub open: bool,
    /// Section heading that starts unfolded while this holds.
    pub open_if: Option<Pred>,
}

impl Row {
    const fn of(label: &'static str, control: Control) -> Self {
        Self {
            label,
            hint: Hint::Auto,
            control,
            enabled: None,
            visible: None,
            badge: None,
            badge_when: None,
            child: false,
            keywords: None,
            after: None,
            placeholder: None,
            off_hint: None,
            open: false,
            open_if: None,
        }
    }

    /// Whether this row can share a line with a neighbour: a plain toggle or slider.
    #[must_use]
    pub const fn pairable(&self) -> bool {
        !self.child && matches!(self.control, Control::Toggle { .. } | Control::Slider(..))
    }

    /// Section heading.
    #[must_use]
    pub const fn section(label: &'static str) -> Self {
        Self {
            hint: Hint::None,
            ..Self::of(label, Control::Section)
        }
    }

    /// Paragraph.
    #[must_use]
    pub const fn note(label: &'static str) -> Self {
        Self {
            hint: Hint::None,
            ..Self::of(label, Control::Note)
        }
    }

    /// Amber warning paragraph.
    #[must_use]
    pub const fn warning(label: &'static str) -> Self {
        Self {
            hint: Hint::None,
            ..Self::of(label, Control::Warning)
        }
    }

    /// Switch bound to `field`.
    #[must_use]
    pub const fn toggle(label: &'static str, field: BoolField) -> Self {
        Self::of(
            label,
            Control::Toggle {
                field,
                set: None,
                confirm: None,
            },
        )
    }

    /// Switch bound to `field` whose write is `set`, asking `confirm` before switching on.
    #[must_use]
    pub const fn toggle_with(
        label: &'static str,
        field: BoolField,
        set: Option<ToggleSet>,
        confirm: Option<Confirm>,
    ) -> Self {
        Self::of(
            label,
            Control::Toggle {
                field,
                set,
                confirm,
            },
        )
    }

    /// Slider over `num` within `range`.
    #[must_use]
    pub const fn slider(label: &'static str, num: Num, range: Range) -> Self {
        Self::of(label, Control::Slider(num, range))
    }

    /// Dropdown storing into `store` with `options`.
    #[must_use]
    pub const fn choice(label: &'static str, store: Store, options: Options) -> Self {
        Self::of(label, Control::Choice(store, options))
    }

    /// Segmented two-way choice over `field`.
    #[must_use]
    pub const fn radio(
        label: &'static str,
        field: BoolField,
        off: &'static str,
        on: &'static str,
    ) -> Self {
        Self::of(label, Control::Radio(field, off, on))
    }

    /// Text box over `field`.
    #[must_use]
    pub const fn text(label: &'static str, field: StrField, kind: TextKind) -> Self {
        Self::of(label, Control::Text(field, kind))
    }

    /// Masked API-key box over `field`.
    #[must_use]
    pub const fn secret(label: &'static str, field: SecretField) -> Self {
        Self::of(label, Control::Secret(field))
    }

    /// Row with any control.
    #[must_use]
    pub const fn custom(label: &'static str, control: Control) -> Self {
        Self::of(label, control)
    }

    /// Button row.
    #[must_use]
    pub const fn button(label: &'static str, button: Button) -> Self {
        Self::of(label, Control::Button(button))
    }

    /// Status row.
    #[must_use]
    pub const fn status(label: &'static str, status: StatusFn) -> Self {
        Self {
            hint: Hint::None,
            ..Self::of(label, Control::Status(status))
        }
    }

    /// The same row with hint `hint`.
    #[must_use]
    pub const fn hint(self, hint: Hint) -> Self {
        Self { hint, ..self }
    }

    /// The same row, enabled only while `pred` holds.
    #[must_use]
    pub const fn when(self, pred: Pred) -> Self {
        Self {
            enabled: Some(pred),
            ..self
        }
    }

    /// The same row, shown only while `pred` holds.
    #[must_use]
    pub const fn shown(self, pred: Pred) -> Self {
        Self {
            visible: Some(pred),
            ..self
        }
    }

    /// The same row with a badge.
    #[must_use]
    pub const fn badge(self, key: &'static str) -> Self {
        Self {
            badge: Some(key),
            ..self
        }
    }

    /// The same row with a badge shown only while `pred` holds.
    #[must_use]
    pub const fn badge_if(self, key: &'static str, pred: Pred) -> Self {
        Self {
            badge: Some(key),
            badge_when: Some(pred),
            ..self
        }
    }

    /// The same row, explaining under it (i18n `key`) why it is inert while its enablement rule fails.
    #[must_use]
    pub const fn why_off(self, key: &'static str) -> Self {
        Self {
            off_hint: Some(key),
            ..self
        }
    }

    /// A section heading that starts unfolded.
    #[must_use]
    pub const fn open(self) -> Self {
        Self { open: true, ..self }
    }

    /// A section heading that starts unfolded only while `pred` holds.
    #[must_use]
    pub const fn open_if(self, pred: Pred) -> Self {
        Self {
            open_if: Some(pred),
            ..self
        }
    }

    /// The same row, indented under the previous one.
    #[must_use]
    pub const fn child(self) -> Self {
        Self {
            child: true,
            ..self
        }
    }

    /// The same row, also found by the words of i18n key `key`.
    #[must_use]
    pub const fn keywords(self, key: &'static str) -> Self {
        Self {
            keywords: Some(key),
            ..self
        }
    }

    /// The same row, running `f` after every edit made through it.
    #[must_use]
    pub const fn then(self, f: fn(&mut NotchSettings)) -> Self {
        Self {
            after: Some(f),
            ..self
        }
    }

    /// The same text row, showing i18n key `key` while its box is empty and unfocused.
    #[must_use]
    pub const fn placeholder(self, key: &'static str) -> Self {
        Self {
            placeholder: Some(key),
            ..self
        }
    }
}

impl Button {
    /// A secondary button captioned by i18n key `caption` running `run`.
    #[must_use]
    pub const fn new(caption: &'static str, run: ActionFn) -> Self {
        Self {
            caption,
            caption_fn: None,
            run,
            confirm: None,
            primary: false,
            status: None,
        }
    }

    /// The same button with a status line under its row's label.
    #[must_use]
    pub const fn status(self, f: StatusFn) -> Self {
        Self {
            status: Some(f),
            ..self
        }
    }

    /// The same button, asking `confirm` first.
    #[must_use]
    pub const fn confirm(self, confirm: Confirm) -> Self {
        Self {
            confirm: Some(confirm),
            ..self
        }
    }

    /// The same button with a computed caption.
    #[must_use]
    pub const fn caption_fn(self, f: TextFn) -> Self {
        Self {
            caption_fn: Some(f),
            ..self
        }
    }
}

/// A top-level page in the sidebar.
#[derive(Clone, Copy)]
pub struct Page {
    /// Stable identifier (the C# nav tag in lower case), also used by `--page` in snapshots.
    pub id: &'static str,
    /// i18n key of the sidebar label.
    pub label: &'static str,
    /// i18n key of the sidebar tooltip.
    pub tooltip: &'static str,
    /// Rows in order.
    pub rows: &'static [Row],
}
