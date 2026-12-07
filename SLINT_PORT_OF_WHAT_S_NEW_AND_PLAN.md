# Port the What's New window and the setup wizard to Slint, then delete `top_window.rs`

## Context

The settings window already runs on Slint (branch `port-slint`: `settings_ui/slint/`, `ui/settings/*.slint`, thread `vnotch-slint`). Two more windows still draw by hand in Direct2D through the borderless frame `src/top_window.rs`: What's New (`src/changelog_window.rs` + `src/changelog_window/`) and the setup wizard (`src/setup_wizard.rs` + `src/setup_wizard/`).

This plan moves both to Slint with a direct cutover (no feature flag), shares one Slint runtime between all three windows, and deletes `top_window.rs` and the Direct2D painting code of both windows. The behaviour stays the same. One known gap is fixed on purpose: Esc and the window close button in the wizard now go through `Wizard::request_close`, so they cannot bypass the "install in progress" guard. Today they bypass it.

Ground rules (same as the first port):
- Repo root `E:/V-Notch-Next`; cargo runs in `E:/V-Notch-Next/rust`. All `src/` paths below are under `rust/crates/vnotch-app/src/`; `ui/` paths are under `rust/crates/vnotch-app/ui/`.
- Never `cargo fmt` a whole crate. Only `rustfmt --edition 2024 <file>` on files you touch.
- Lints are deny-level: clippy `all` + `pedantic`, `unwrap_used`, `expect_used`, `panic`, `undocumented_unsafe_blocks`, and `allow_attributes_without_reason`. Every `#[allow]` needs `reason = "..."`, every `unsafe` block needs `// SAFETY:`, and every new `pub` item needs a doc comment.
- Run `pkill -f vnotch.exe` before every `cargo build`, because the exe is locked while it runs (os error 5).
- Commit with the eval `commit` helper, one commit per step below, using Conventional Commits.

## Execution plan for multiple agents

The parent (integrator) owns the plan, the shared files, every build, every commit and the final verification. Subagents never commit, never run a full build or the whole test suite, and never touch a file outside their ownership list. A check scoped to a subagent's own files that finishes in seconds is fine (`rustfmt --edition 2024 <file>`, a unit test filter of its own module, a `.slint` compile through a scratch crate in `%TEMP%`). The target dir is shared, so concurrent `cargo build` calls block on its lock and `pkill -f vnotch.exe` from one agent kills another's run: only the integrator builds and runs `vnotch.exe`.

```mermaid
flowchart TD
  W1[Wave 1: Step 1, one agent] --> I1[Integrator: build, test, V1, commit 1]
  I1 --> P[Integrator: add app.slint exports and mod lines]
  P --> A[2A WhatsNew Rust]
  P --> B[2B whats_new.slint]
  P --> C[3A wizard logic and model]
  P --> D[3B setup.slint]
  P --> E[3C wizard session and run]
  A & B & C & D & E --> I2[Integrator: fix compile, snapshots V2 V3 V5, commits 2 and 3]
  I2 --> W4[Wave 4: Step 4 deletions, one agent]
  W4 --> I3[Integrator: clippy, tests, V4 V6 live, commit 4]
```

### Wave 1 — Step 1 (one agent, shared prerequisite)

Everything after it depends on `slint_ui`, so it is not split. Owner of: `src/slint_ui/*`, `src/settings_ui/slint/*`, `src/settings_ui/window.rs`, `src/settings_ui/mod.rs`, `ui/app.slint`, `build.rs`, and the `mod slint_ui;`, runtime start and `shutdown_services` lines of `src/main.rs`. The integrator then builds, runs `cargo test -p vnotch-app`, runs V1 and commits ("refactor(slint): share the Slint runtime between windows").

### Integrator prep between waves (before spawning wave 2)

Done by the parent, once, so no two agents touch these shared files:
- Append to `ui/app.slint` the lines `export { WhatsNewWindow, WhatsNewBridge } from "whats_new/whats_new.slint";` and `export { SetupWindow, SetupBridge, StepItem, LangItem, TermsBlock, FooterItem } from "setup/setup.slint";`.
- Add `mod session;` to `src/changelog_window.rs` and `src/setup_wizard.rs`, and `mod model;` to `src/setup_wizard.rs`. (`changelog_window/model.rs` already exists.)
- Change the `"changelog"` arm of `snapshot_window_main` in `src/main.rs` to pass `args.iter().any(|a| a == "--fixture")`.
- Add the `changelog_window::close_for_shutdown()` call to `slint_ui::runtime::stop()`.
- Create `ui/whats_new/whats_new.slint` and `ui/setup/setup.slint` as empty components (`export component WhatsNewWindow inherits Window {}` etc.) only if a slint agent has not landed its file yet; the slint agents overwrite them completely.

The tree does not compile between this prep and the end of wave 2. That is expected: the integrator builds only after all five agents report.

### Wave 2 — five parallel agents

| Agent | Owns (edits only these) | Plan items |
|---|---|---|
| 2A WhatsNewRust | `src/changelog_window.rs`, `src/changelog_window/{model,page,session}.rs` | Step 2 items 1, 2, 4, 5, 6 (Rust side), unit tests of item 1 |
| 2B WhatsNewSlint | `ui/whats_new/whats_new.slint` | Step 2 item 3 |
| 3A WizardLogic | `src/setup_wizard/{wizard,terms,location,install,chrome,model}.rs` | Step 3 items 1, 2, 3 (code part), 4, and its unit tests |
| 3B SetupSlint | `ui/setup/setup.slint` | Step 3 item 5 |
| 3C WizardSession | `src/setup_wizard/session.rs`, `src/setup_wizard.rs` | Step 3 items 6 and 7 |

Nobody in wave 2 deletes `view.rs`, `text.rs`, `geom.rs`, `paint.rs`, `input.rs` or `pages.rs`: 2B and 3B need them as the reference for every coordinate and colour until the integrator confirms the snapshots. 3A also may not delete `pages.rs` yet; it copies `english_name` and the page strings into `model.rs`, and the file goes away in wave 4. 3A keeps the old draw code compiling-irrelevant: because the tree is expected not to compile, it removes the `Widget`/`Page` impls and `ctl` parameters as the plan says.

#### Contract between the Slint files and Rust

Rust sets a property `foo-bar` with `set_foo_bar`, and a callback `foo-bar` is wired with `on_foo_bar`. Colours cross as `slint::Color::from_argb_u8(a, r, g, b)` from the `(r,g,b,a)` tuples. 2A/3C and 2B/3B code to exactly these names; a missing or extra one is a bug in the side that deviates from this list.

**`WhatsNewWindow`** (`in` properties): the built-in `title` of `Window` is the OS caption only and is never redeclared; the content heading is `heading`. Declared: `heading`, `subtitle`, `update-label`, `status`, `message`, `version`, `date`, `notes`, `counter`: `string`; `update-visible`, `update-enabled`, `prerelease`, `has-list`, `newer-enabled`, `older-enabled`: `bool`; `badges: [string]`. Rust sets the caption with `set_title(..)`. The window declares `callback close-requested();` (Esc), which Rust wires with `view.on_close_requested(..)` next to `view.window().on_close_requested(..)` (the title-bar X). `WhatsNewBridge` has `update()`, `newer()`, `older()`.

**`SetupWindow`**:
- Structs, all exported: `StepItem { label: string, color: color }`, `LangItem { native: string, english: string, selected: bool }`, `TermsBlock { kind: int, text: string }` (kind 0 paragraph, 1-3 heading level, 4 bullet), `FooterItem { label: string, primary: bool, enabled: bool, action: int }` (action 0 Cancel, 1 Back, 2 Next).
- `in` properties:
  - `brand`, `tagline`, `notice`, `heading`, `body`, `terms-status`, `terms-agree-label`, `path`, `path-error`, `browse-label`, `startup-label`, `install-status`, `launch-label`: `string` (the OS caption is the built-in `title`, set from Rust with `set_title(..)` and never redeclared);
  - `page: int`, `bar-kind: int`, `bar-percent: int`;
  - `cancelling`, `terms-read`, `terms-agree`, `startup`, `launch`, `succeeded`: `bool`;
  - `steps: [StepItem]`, `languages: [LangItem]`, `terms-blocks: [TermsBlock]`, `footer: [FooterItem]`.
- Window callback: `close-requested()`.
- `SetupBridge` callbacks: `footer(int)`, `choose-language(int)`, `language-key(int)`, `space()`, `enter()`, `escape()`, `toggle-agree()`, `terms-read()`, `path-edited(string)`, `browse()`, `toggle-startup()`, `toggle-launch()`.

**Rust-side contracts between 3A and 3C.** 3A exports exactly these from `setup_wizard` (as `pub(super)`): `wizard::{Wizard, Plan, Action, Flow}`, `model::{Scene, scene}`, with the `Scene` fields named in Step 3 item 4 (3A's field names for those lists are `steps: Vec<(String, (u8,u8,u8,u8))>`, `languages: Vec<(String, String, bool)>`, `terms_blocks: Vec<(i32, String)>`, `footer: Vec<(String, bool, bool, i32)>`) and the `Wizard` methods of Step 3 item 1 with the signatures written there (`act(&self, Action) -> Flow`, `request_close(&self) -> Flow`, `enter(&self) -> Flow`, `shutdown(&self)`, `start_unattended(&self)`, `succeeded(&self) -> bool`, `tick(&self)`). 3C may rely on that list and nothing else. 2A exports from `changelog_window` the same way: `model::Scene` and `scene`, `page::WhatsNew::{new, with_state, scene, newer, older, tick, install}`, with the signatures of Step 2 item 2.

Every agent's final report must list: files changed, any contract deviation (name, why), and what it could not check. An agent that needs a change outside its ownership list messages the integrator through its final report and does not make the edit.

### Wave 3 — integrator

The parent runs `pkill -f vnotch.exe`, then `cargo build -p vnotch-app`, and fixes mismatches between the five outputs: contract deviations first, then API drift. Fix small type or name drift directly; send anything larger back to the owning agent by `write agent://<name>` (the idle agents are revived with the exact compiler error). Then: `cargo clippy -p vnotch-app --all-targets`, `cargo test -p vnotch-app`, the V2 and V5 snapshots (read every PNG), and V3. If a snapshot shows a layout defect, the fix goes to the owner of that `.slint` file (2B or 3B) with the PNG path and the symptom, not to a new agent. Commit with the `commit` helper as two commits: "feat(whats-new): render the What's New window with Slint" and "feat(setup): render the setup wizard with Slint". When one `.slint` or Rust file serves both commits (`ui/app.slint`, `main.rs`), the parent splits by hunk with `d.show()` / `d.take(path, units)`.

### Wave 4 — Step 4 (one agent, then integrator)

One agent owns every deletion in Step 4 plus `src/main.rs` `mod top_window;`, `src/snapshot.rs` and whatever clippy then reports dead. It runs only `grep`s and `rustfmt`; the integrator builds, runs clippy and tests, then does V4 and V6 live (a single GUI at a time, so these are never delegated in parallel), and commits "refactor: delete the Direct2D top-level window frame".

### What is not parallel, and why

- Step 1 before everything: every later file imports `slint_ui`.
- Builds, snapshots and live runs: one cargo target dir, one exe lock, one screen and keyboard.
- `ui/app.slint`, `build.rs`, `main.rs`, `runtime.rs`: edited only by the integrator or the Wave 1 agent.

## Approach

### Step 1 — One shared Slint layer (no behaviour change)

1. **Create `src/slint_ui/mod.rs`**, with `mod slint_ui;` in `src/main.rs` next to the other `mod` lines.
   - Move the `mod generated { #![allow(...)] slint::include_modules!(); }` block from `src/settings_ui/slint/mod.rs` into `slint_ui/mod.rs`, unchanged, as `pub(crate) mod generated`.
   - `settings_ui/slint/*.rs` then import `crate::slint_ui::generated::{...}` instead of `super::generated`.
2. **Move `src/settings_ui/slint/runtime.rs` to `src/slint_ui/runtime.rs`.** Keep `start()` and `post()`, and make them `pub(crate)`. Change the log tag from `"SETTINGS"` to `"SLINT"`.
   - `with_msg_hook` now calls `crate::settings_ui::msg_hook(msg.cast())`. Re-export `slint::session::msg_hook` as `pub(crate)` from `settings_ui/mod.rs`, which means changing `msg_hook` in `session.rs` from `pub(super)` to `pub(crate)`.
   - `stop()` posts a closure that calls, in order, `crate::settings_ui::close_slint_for_shutdown()` (re-export of `session::close_for_shutdown`), then `slint::quit_event_loop()`. Step 2 adds the `changelog_window::close_for_shutdown()` call between them, so Step 1 builds without any Step 2 symbol.
   - Delete `settings_ui/slint/runtime.rs` and `pub use slint::{start as start_slint, stop as stop_slint}` from `settings_ui/mod.rs`.
3. **Create `src/slint_ui/native.rs`**, holding the native window dressing that the settings session does today.
   - Move `native_handle`, `set_icons` and `centre` out of `settings_ui/slint/session.rs`.
   - Move `apply_dark_caption`, `centered_on_primary` and `app_icon` out of `settings_ui/window.rs`. Keep their bodies and make all of them `pub(crate)`.
   - Add these two functions:
     - `pub(crate) fn dress(hwnd: HWND)`: calls `apply_dark_caption(hwnd)`, `crate::app_window::track(hwnd)`, `set_icons(hwnd)`, `centre(hwnd)`, and `SetForegroundWindow(hwnd)`.
     - `pub(crate) fn when_native(window: slint::Weak<impl ComponentHandle + 'static>, tag: &'static str, ready: impl FnOnce(HWND) + 'static)`: every 20 ms, up to 50 tries, it upgrades the weak handle and reads `native_handle(&c.window())`. On the first non-null handle it calls `ready(hwnd)` once. When the handle is dropped (window closed), it stops silently. After the 50th try it logs `log::error(tag, "no native handle: caption, icon and centring skipped")`. This is the polling loop `decorate_when_ready` in `session.rs` runs today: keep `ready` in a `Box` that re-arms until it is used.
   - The settings session's `decorate_when_ready` becomes `native::when_native(view.as_weak(), "SETTINGS", |hwnd| { with_session(|s| { s.hwnd = hwnd; s.ui.hwnd = hwnd; }); native::dress(hwnd); })`. `reopen()` keeps its own `ShowWindow(SW_RESTORE)` + `SetForegroundWindow`.
4. **Create `src/slint_ui/offscreen.rs`** from the generic part of `settings_ui/slint/snapshot.rs`.
   - Move `struct Offscreen` and its `Platform` impl, plus `device_px`.
   - Add `pub(crate) fn install() -> Result<Rc<MinimalSoftwareWindow>, String>`. It creates `MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer)` and calls `set_platform`. On error it returns `"slint platform already set"`.
   - Add `pub(crate) fn render_png(window: &MinimalSoftwareWindow, view: &impl ComponentHandle, size_dip: (f32, f32), scale: f32, path: &Path) -> Result<(), String>`. Its body is the current `render()` from the `dispatch_event(ScaleFactorChanged…)` line to the PNG save; the error text becomes `"the window was not drawn"`.
   - `settings_ui/slint/snapshot.rs::run` calls `offscreen::install()` (exit 2 on `Err`) and `offscreen::render_png(&window, &view, WINDOW_SIZE, scale, path)` after its own `sync`.
5. **One root `.slint` file.** `slint::include_modules!()` includes only one compiled root, so create `ui/app.slint` containing exactly:
   ```slint
   export { SettingsWindow, Theme, SettingsBridge, RowData, BlockData, NavData, Tgt, RowKind, ToneKind, TargetKind, PartKind, Line, ListItem } from "settings/settings.slint";
   ```
   In `build.rs`, change `"ui/settings/settings.slint"` to `"ui/app.slint"`. Steps 2 and 3 append their `export { … } from …` lines to this file.
6. **Start the runtime earlier in `main.rs` `run_shell`.** Call `slint_ui::runtime::start()` before `start_updates(&cfg, options.whats_new)` (it is after it today), so `--whats-new` can open What's New.
   - Failure log: `log::error("SLINT", &format!("slint runtime unavailable: settings and What's New windows disabled: {e}"))`.
   - `shutdown_services` calls `slint_ui::runtime::stop()`.

Done when: `cargo build -p vnotch-app` succeeds, `cargo test -p vnotch-app` passes, and the settings window behaves as before (Verification V1).

### Step 2 — What's New on Slint

1. **View model**: add to `src/changelog_window/model.rs` a `#[derive(Clone, PartialEq, Debug)] pub(super) struct Scene` and `pub(super) fn scene(state: &UpdateState, selected: usize, notes: &str, action_error: Option<&str>, local_only: bool) -> Scene`. It reuses `update_button`, `status_message`, `body_message`, `badges` and `short_date` from the same file. Fields:
   - `heading = tr("changelog.title")`, `subtitle = tr("changelog.subtitle")`. The `Scene` field is `heading`, matching the Slint property.
   - `update_visible`, `update_label`, `update_enabled` from `update_button(state)`.
   - `status` = `status_message(state, action_error)` or empty.
   - `message` = `body_message(state, selected, local_only)` or empty. The notes are shown only when `message` is empty.
   - From the selected entry, when `state.changelog` has one: `version = entry.label`, `prerelease = entry.prerelease`, `badges: Vec<String>` (the `tr` of each `badges(entry)` key), `date = short_date(..)` or empty.
   - `notes` = the `notes` argument.
   - `has_list` = the changelog has at least one entry. When it is false, the release header and footer are hidden.
   - `counter = format!("{}/{len}{}", selected + 1, if next_page != 0 { "+" } else { "" })`.
   - `newer_enabled = selected > 0`, `older_enabled = selected + 1 < len || next_page != 0`. These are the rules of `view.rs::draw_footer`.

   Add unit tests in `model.rs`: one for counter and arrow state (3 entries, `next_page` 0 and 2), one for empty `message` when an entry is selected, and one for non-empty `message` when `local_only`.
2. **`changelog_window/page.rs`**:
   - Remove the `Widget` and `Page` impls, the `scroll` and `max_scroll` fields, `scroll_by`, and the `VK_*`/`SCROLL_STEP` constants. Scrolling moves to Slint.
   - Add `pub(super) fn newer(&self)` and `pub(super) fn older(&self)` (wrapping `navigate(false/true)`) and `pub(super) fn tick(&self)` (`service.pump(); sync()`).
   - Add `pub(super) fn scene(&self) -> model::Scene` built from the stored state.
   - `install(&self)` replaces `install(&self, ctl)` and returns `bool`, true when the installer launched. `launch` returns `bool` and no longer takes `Ctl`; it still calls `notch::request_quit()`.
   - `WhatsNew::new` keeps `service: &'static UpdateService`. Add `pub(super) fn with_state(state: UpdateState, local_only: bool) -> Self` for the snapshot fixture. To support it, change `service` to `Option<&'static UpdateService>`. With `None`, `tick`, `navigate`'s page request and `install` are no-ops, and `sync` keeps the stored state.
3. **UI file `ui/whats_new/whats_new.slint`**: `export component WhatsNewWindow inherits Window`.
   - Window: client 520 × 400 px (min = max for both dimensions). It gets a native title bar: the 40-DIP custom bar of `top_window.rs` is not rebuilt. Do not declare a `title` property (it is `Window`'s own, the OS caption, set from Rust). `background: #101012` (the old `PANEL`), `default-font-family: "Segoe UI Variable Display"`.
   - Element positions and colours: copy them from `changelog_window/view.rs` before deleting it. Its coordinates were already relative to the content area, so they apply unchanged:
     - heading (`heading` property) at (24,28), 20 px; subtitle at (24,50), 12 px, `#ffffff99`.
     - update pill (24,66,472,34), radius 17, `#30d158` (alpha `0x55` when disabled), label `#103d25` 13 px.
     - status at (24,113), 11 px, `#ff8a80`.
     - version at (24,136), 20 px, `#80e6a5` or `#ffd464` when prerelease. Badges follow it 10 px later: 16 px pills, radius 8, the ink at alpha `0x33`, text 10 px, 6 px padding, 6 px gap.
     - date at (24,158), 11 px, `#ffffff99`.
     - divider (24,172,472,1), `#ffffff0f`.
     - body: a std `ScrollView` at (24,184,472,172) holding a wrapped `Text` with the notes, 13 px, line height 20 px, `#cccccc`. When `message` is non-empty, show it centred in the same box in `#ffffff99`.
     - footer: `‹` at x=38 and `›` at x=482, centred at y=378, 18 px. Their alpha is `0xE6` when enabled and `0x40` when disabled. The counter is centred at x=260, 11 px. The click zones are (16,360,110,36) and (394,360,110,36).
     - Weights match the old `Face` constants (`view.rs` `label()` forces Bold on all text; keep Bold).
   - `export global WhatsNewBridge { callback update(); callback newer(); callback older(); }`.
   - A root `FocusScope` that wraps all content (Slint delivers keys only to the focused item and its ancestors) maps keys as follows:
     - Left → `newer()`, Right → `older()`.
     - Up/Down move the ScrollView `viewport-y` by ±24 px, clamped to `[min(0, visible-height - viewport-height), 0]`.
     - Esc → `close-requested()`, a callback on the window that Rust handles as the close button does.
   - The window resets `viewport-y` to 0 whenever the `version` property changes.
   - Append `export { WhatsNewWindow, WhatsNewBridge } from "whats_new/whats_new.slint";` to `ui/app.slint`.
4. **New file `src/changelog_window/session.rs`**, which runs on the Slint thread:
   - `thread_local! { static OPEN: RefCell<Option<Open>> }`, with `struct Open { page: WhatsNew, view: WhatsNewWindow, shown: model::Scene, _tick: Timer, closed: bool }`.
   - `pub(super) fn show(service: &'static UpdateService, local_only: bool)`:
     - If a window is open and not `closed`, run `view.show()` + `native::when_native(.., "WHATSNEW", |hwnd| { ShowWindow(hwnd, SW_RESTORE); SetForegroundWindow(hwnd); })`, then log `"window already open; brought to front"`.
     - Otherwise, create the view. On `Err`, log under `"WHATSNEW"` and return. Then `view.set_title(tr("changelog.windowTitle").into())` and wire the callbacks:
       - `update` runs `page.install()`. When it returns true, close the window.
       - `newer` and `older` run `page.newer()` / `page.older()`, then `push`.
       - `close-requested` and `window().on_close_requested` close the window and return `KeepWindowShown`.
     - Start a repeated 100 ms `Timer` that runs `page.tick()` then `push`.
     - Call `push`, then `view.show()`, then `native::when_native(view.as_weak(), "WHATSNEW", native::dress)`, then log `"window opened"`.
   - `fn push(o: &mut Open)` sets every property from `o.page.scene()`, but only when the scene differs from `o.shown`. That way an idle tick does not re-set the notes text and cannot reset the scroll.
   - Close: `view.hide()`, set `closed`, and drop `OPEN` on the next turn with `Timer::single_shot(Duration::ZERO, …)`, as `settings_ui/slint/session.rs::finish`/`drop_closed` do. Log `"window closed"`.
   - `pub(crate) fn close_for_shutdown()` closes the window if one is open. Re-export it from `changelog_window.rs`.
5. **`src/changelog_window.rs`**:
   - `open()` keeps `let service = updates::init()?;`, `live::current()` and `start_fetches(service, &cfg)`, then calls `crate::slint_ui::runtime::post(move || session::show(service, local_only))` and returns `Ok(())`.
   - Delete `OPEN_WINDOW`, `CLASS`, `CLASS_BUFFER`, `SIZE_DIP`, `spec()`, `open_window`, `is_whats_new`, `bring_to_front`, and the imports they use.
   - Callers stay unchanged: `main.rs::start_updates`, `cli.rs::handle_forwarded`, `notch.rs::on_command` `CMD_WHATS_NEW`.
6. **Snapshot**: `write_snapshot(path: &Path, scale: f32, fixture: bool) -> Result<(), String>`.
   - With `fixture`, it builds the state with a new `fn fixture_state() -> UpdateState`:
     - `check: CheckState::Available(ReleaseInfo { version: "0.2.0", release_tag: "v0.2.0", published_at: "2026-12-01T00:00:00Z", is_newer_version: true, is_prerelease: false, other String fields empty })`.
     - `download: DownloadState::Idle`.
     - `changelog: Some(ChangelogSnapshot { next_page: 2, select_published_current: false, entries: [v0.2.0 with is_latest=true, date "2026-12-01T00:00:00Z", content "## Highlights\n- Settings window drawn with Slint\n- Faster startup"; v0.1.0 with is_current=true, date "2026-11-01T00:00:00Z", content "- First Rust release"] })`.
     - Both entries have `numbered: true` and every other bool false.
     - It does not call `updates::init`.
   - Without `fixture`, it keeps the current `updates::init()?` + `start_fetches` + `wait_for_changelog` path.
   - Both paths call `offscreen::install()`, create `WhatsNewWindow`, fill it like `push` does, and call `offscreen::render_png(.., (520.0, 400.0), scale, path)`.
   - `main.rs` `snapshot_window_main` passes `args.iter().any(|a| a == "--fixture")` in the `"changelog"` arm.
7. **Delete** `src/changelog_window/view.rs` and `src/changelog_window/text.rs`, plus their `mod` lines.

### Step 3 — Setup wizard on Slint

The wizard is its own process mode: `main.rs` dispatches `Launch::Setup` to `setup_wizard::run` before any notch exists. It keeps running on a `vnotch-slint` thread started by `slint_ui::runtime::start()`. The main thread blocks on a channel until the wizard reports its result. Do not run Slint on the main thread: one runtime code path serves every window.

1. **Wizard logic without `Ctl` (`setup_wizard/wizard.rs`)**:
   - Add `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub(super) enum Flow { Stay, Close }`.
   - `go_next`, `finish`, `request_close` and `act` drop their `ctl: Ctl` parameter and return `Flow`: `Flow::Close` wherever they call `ctl.close()` today, `Flow::Stay` otherwise.
   - Delete the `Widget` and `Page` impls, `draw_page`, `page_click`, `page_key`, and the `draw` / `windows::core::Result` / `D2D_RECT_F` / `top_window` imports.
   - Add these `pub(super)` methods:
     - `tick(&self)`: `poll_browse(); poll_install();`.
     - `choose_language(&self, index: usize)`: when `languages.get(index)` exists, call `select_language(&entry.code)`.
     - `language_key(&self, vk: u32)`: the body of `pages::language_key` moves here, with 4 columns.
     - `space(&self)`: from `page_key`. On TERMS it calls `terms.toggle_agree()`, on STARTUP it flips `startup`, on FINISH it flips `launch`, and it does nothing while `cancelling`.
     - `enter(&self) -> Flow`: `go_next()`.
     - `set_path(&self, text: &str)`: sets `location.path = text.to_owned()` and `location.error = None`.
     - `browse(&self)`: calls `location.borrow_mut().start_browse()`; make `start_browse` `pub(super)`.
     - `toggle_startup(&self)`, `toggle_launch(&self)`, `toggle_agree(&self)` (delegates to `terms`), and `terms_read(&self)` (delegates to `terms.mark_read()`).
2. **`setup_wizard/terms.rs`**:
   - Keep `TERMS_EN`/`TERMS_VI`, `loaded`, `blocks`, `read`, `agree`, `new`, `sync` (minus the `measured`/`scroll` resets), `can_continue` and `toggle_agree`.
   - Add `pub fn mark_read(&self)`: when not `read`, set `read = true` and `agree = true`. This keeps the old auto-check at the end of the scroll.
   - Add `pub fn blocks(&self) -> Vec<Block>` (clone), `pub fn read(&self) -> bool` and `pub fn agreed(&self) -> bool`.
   - Delete `spans`, `total`, `measured`, `scroll`, `scroll_by`, `key`, `click_box`, `max_scroll`, `settle`, `measure`, every `draw*`, `agreement_hit`, `box_hit`, `block_style`, `indent_of` and the layout constants.
3. **Other wizard files**:
   - `location.rs` keeps `Location`, `new`, `start_browse` and `poll_browse`, and deletes `FIELD`/`BROWSE`/`ERROR_Y`/`CARET_W`/`UNWRAPPED`/`ON_ACCENT`, `draw`, `draw_field`, `draw_browse`, `click` and `key`.
   - `install.rs` deletes `draw`, `STATUS_Y` and `BAR_PERIOD_MS`. It adds `pub(super) fn progress_view(&self) -> (String, i32, u16)`, returning (status text, bar kind 0 = indeterminate / 1 = percent / 2 = failed, percent).
   - `chrome.rs` keeps `FooterButton`, `step_label` and `step_color`; return `step_color` as an `(u8,u8,u8,u8)` tuple. It deletes `SIDEBAR*`, `STEPS_Y`, `STEP_STEP`, `draw_sidebar`, `draw_footer`, `footer_at` and `footer_layout`.
   - Delete `geom.rs`, `paint.rs`, `text.rs` and `input.rs`.
   - Delete `pages.rs`, after moving `english_name` into the new `setup_wizard/model.rs` and noting the header translation keys each page draws (they go into the scene below).
4. **View model `setup_wizard/model.rs`**: `#[derive(Clone, PartialEq, Debug)] pub(super) struct Scene` and `pub(super) fn scene(w: &Wizard) -> Scene`. Fields:
   - `page: i32` (`w.current()`), `cancelling: bool`, `notice: String`.
   - `brand = DISPLAY_NAME`, `tagline = tr("setup.tagline")`.
   - `steps: Vec<(String, (u8,u8,u8,u8))>`, one per visible `w.model.steps` entry, from `step_label` + `step_color`.
   - `heading`, `body`: the header keys the deleted `pages.rs` drew for the current page (the Slint properties are `heading` and `body`; `title` is never used for content). The cancel page uses the strings of `pages::cancel`.
   - `languages: Vec<(String /*native*/, String /*english or empty*/, bool /*selected*/)>`.
   - `terms_blocks: Vec<(i32 /*0 para,1-3 heading,4 bullet*/, String)>`, `terms_status`, `terms_read`, `terms_agree`, `terms_agree_label`.
   - `path`, `path_error`, `browse_label`, `startup`, `startup_label`.
   - `install_status`, `bar_kind`, `bar_percent`.
   - `launch`, `launch_label`, `succeeded`.
   - `footer: Vec<(String, bool /*primary*/, bool /*enabled*/, i32 /*0 Cancel 1 Back 2 Next*/)>`.
   - Take every string key verbatim from the deleted drawing functions. Do not invent new keys.

   Add unit tests: footer on TERMS before reading has Next disabled; after `terms_read()` it is enabled; while `cancelling` the footer has the two `keepSetup`/`cancelSetup` buttons.
5. **UI file `ui/setup/setup.slint`**: `export component SetupWindow inherits Window`.
   - Window: client 560 × 400 (min = max), native title bar (no `title` property declared: it is `Window`'s own caption), `background: #0d0d0f`, `default-font-family: "Segoe UI Variable Display"`.
   - Positions, sizes, colours and font sizes: copy from the deleted `chrome.rs`, `pages.rs`, `terms.rs`, `location.rs`, `install.rs`, `paint.rs` and `geom.rs`, element for element. Those coordinates are already relative to the content area under the old 40-DIP bar, so they apply unchanged.
     - Sidebar panel (12,12,142,312), radius 14; brand at (30,30), 16 px Bold; tagline at (30,54); steps from y=100 every 22 px, 11.5 px Bold, each in its own colour.
     - Page column x=170, y=24, w=378.
     - Footer hairline at y=336, `#ffffff24`. Buttons are 34 px tall with an 8 px gap, right-aligned like `geom::footer_slots`; primary is 132 wide (white fill, ink `#101012`), secondary 116 (`#26262a`, ink `#c8c8c8`), and disabled ones are faded.
     - Language chips: 4 columns, 36 px tall every 42 px from y=96.
     - Terms box (170,98,378,170), fill `#080808`, std `ScrollView` inside (184,110,342,146); status at y=276; agreement row at y=296.
     - Path field: std `LineEdit` at (170,104,378,40); Browse (436,152,112,30); error at y=192 in `#ff453a`.
     - Startup row at y=124 and launch row at y=260.
     - Progress track 8 px tall. Indeterminate is a 30 %-wide segment sliding over 1200 ms, driven by `animation-tick()`.
     - Checkboxes use the `check` path from `ui/settings/icons.slint` (import `Icon, Icons`).
     - The success badge is circles, as in `paint.rs`.
   - `export global SetupBridge` with these callbacks: `footer(int)`, `choose-language(int)`, `language-key(int)`, `space()`, `enter()`, `escape()`, `toggle-agree()`, `terms-read()`, `path-edited(string)`, `browse()`, `toggle-startup()`, `toggle-launch()`.
   - The terms `ScrollView` calls `terms-read()` when `-viewport-y >= viewport-height - visible-height - 1px`. Check that condition in a `changed viewport-y` handler, a `changed viewport-height` handler, and `init` (content that fits counts as read). Its own `FocusScope` maps Up/Down ±24 px, PageUp/PageDown ±0.8 × `visible-height`, and Home/End, all clamped. A click on the box focuses it.
   - The `LineEdit` keeps its text in sync with `changed path => { if !self.has-focus { self.text = path; } }`. Its `edited(t)` calls `path-edited(t)` and `accepted` calls `enter()`.
   - A root `FocusScope` wraps all content and maps: Return → `enter()`, Space → `space()`, Esc → `escape()`, and arrow keys on the language page → `language-key(vk)` (0x25..0x28).
   - Append `export { SetupWindow, SetupBridge } from "setup/setup.slint";` to `ui/app.slint`.
6. **New file `setup_wizard/session.rs`** (Slint thread):
   - `thread_local! { static OPEN: RefCell<Option<Open>> }`, with `struct Open { wizard: Rc<Wizard>, view: SetupWindow, shown: model::Scene, _tick: Timer, done: Option<mpsc::Sender<bool>> }`.
   - `pub(super) fn open(plan: Plan, source: PathBuf, language: String, done: mpsc::Sender<bool>)`:
     - Build the `Wizard` and `SetupWindow`. On `Err`, log `"window could not open: {e}"`, send `false` and return.
     - `view.set_title(tr("setup.assistant").into())` and wire every `SetupBridge` callback to the matching `Wizard` method from item 1. `footer(i)` maps `0/1/2` to `Action::Cancel/Back/Next` and calls `act`. `escape` and `window().on_close_requested` both call `request_close()` and return `KeepWindowShown`.
     - Every callback ends with `apply(flow)`: `Flow::Close` → `finish`, otherwise → `push`.
     - Start a repeated 100 ms `Timer` (`wizard.tick()` then `push`), then `push`, then `view.show()`, then `native::when_native(view.as_weak(), "SETUP", native::dress)`, then `wizard.start_unattended()`.
   - `push` sets the properties only when the scene differs from `shown`. Replace the `[...]` models with fresh `VecModel`s only when that list changed, so the `LineEdit` and the `ScrollView` keep their state.
   - `finish`: run once (guard on `done.take()`). It hides the view, calls `wizard.shutdown()` (it may block up to 120 s while an install cancels; the window is already hidden), sends `wizard.succeeded()` through `done`, and calls `slint::quit_event_loop()`.
7. **`setup_wizard.rs` `run()`**:
   - Unchanged up to `plan`.
   - Then: `if let Err(e) = crate::slint_ui::runtime::start() { log::error("SETUP", &format!("window could not open: {e}")); return ExitCode::FAILURE; }`.
   - Create `let (tx, rx) = std::sync::mpsc::channel::<bool>();`, call `runtime::post(move || session::open(plan, source, language, tx))`, and `let succeeded = rx.recv().unwrap_or(false);`.
   - Keep the existing `"closed: succeeded=…"` log and exit code. Remove `Host`, `spec()`, `WINDOW_CLASS` and the `crate::notch::run_message_loop()` call.
   - `write_snapshot` keeps its signature. It builds the wizard as today, sets `current`, then `offscreen::install()`, creates `SetupWindow`, fills it from `model::scene` and calls `offscreen::render_png(.., (560.0, 400.0), scale, path)`.

### Step 4 — Delete the frame

- Delete `src/top_window.rs` and `mod top_window;` in `main.rs`.
- `grep -rn "top_window" rust/crates/vnotch-app/src` must return nothing.
- Delete `snapshot::write_surface_png` when `grep -rn "write_surface_png" rust/crates/vnotch-app/src` returns only its definition; delete its now-unused helpers when clippy flags them as dead.
- Delete anything else clippy reports dead that belonged only to these two windows (e.g. `draw::LocalTime` users, `gfx::render_full`). Keep items used by the notch, hub or popups.

## Critical files & anchors

- `src/settings_ui/slint/session.rs`: `decorate_when_ready`, `finish`/`drop_closed`, `with_session`. These are the pattern both new sessions copy, and Step 1 lifts the native parts out of here.
- `src/setup_wizard/wizard.rs`: `go_next`/`finish`/`request_close`/`act` (`Ctl` → `Flow`), `footer_buttons`/`step_footer` (the footer rules the scene exposes), `page_key` (the source of `space`/`language_key`).
- `src/changelog_window/view.rs`: every coordinate and colour of What's New. Read it before deleting.
- `src/main.rs`: `run_shell` (runtime start before `start_updates`), `shutdown_services`, `snapshot_window_main` (`--fixture`).
- `build.rs` + `ui/app.slint`: the single compiled root.

## Verification

Working directory `E:/V-Notch-Next/rust`. The live-drive recipe (isolated `LOCALAPPDATA`/`APPDATA`, open via the `VNotchSettingsHost` message, topmost + Alt focus trick, `ImageGrab` with `all_screens=True`, client scale = width/880) is in the managed skill `vnotch-next-slint-settings-live-drive`; read it first. Delete PNGs and temp dirs afterwards.

- **Every step:** `cargo build -p vnotch-app`, `cargo clippy -p vnotch-app --all-targets` (must print no issues) and `cargo test -p vnotch-app` (all pass).
- **V1, after Step 1:** run `./target/debug/vnotch.exe --snapshot-window settings --page appearance --scale 1 ../s1.png` and check it matches the pre-change look (sidebar, two-column pairs, footer). Live: open settings via the host message; the window is focused and dark-captioned, the log has `window opened (slint)`, and the Quit row exits the process with code 0.
- **V2, What's New snapshot:** `./target/debug/vnotch.exe --snapshot-window changelog --fixture --scale 1.25 ../wn.png`. Expected:
  - title "What's New" (`changelog.title`) and subtitle;
  - a green update pill with the `update.clickToInstall` text;
  - `v0.2.0` in green with a "Latest" badge and the date `2026-12-01`;
  - the divider;
  - the wrapped notes "Highlights / Settings window drawn with Slint / Faster startup";
  - footer `‹ 1/2+ ›`, with `‹` faded.
- **V3, What's New unit tests:** the three `changelog_window::model` tests pass.
- **V4, What's New live:** `updates::ENABLED` is `false`, so `open()` returns `Err` and the window cannot open in the app. Check that the tray "What's New" item logs `TRAY` `updates are disabled…` and that nothing crashes. Do not flip `ENABLED`.
- **V5, wizard snapshots:** `./target/debug/vnotch.exe --snapshot-window setup --page <p> --scale 1.25 ../setup_<p>.png` for `language`, `welcome`, `terms`, `about`, `directory`, `startup`, `install` and `finish`. Each shows the sidebar with the current step brightest, the page content, and the right-aligned footer. The terms page has Continue disabled; the language page has the active language chip outlined.
- **V6, wizard live**: launch `./target/debug/vnotch.exe --setup --setup-source <temp dir>` with isolated `LOCALAPPDATA`/`APPDATA`, then drive the window:
  1. Arrow keys move the language chip, and the texts change language.
  2. Continue reaches Terms. Scrolling the box to the end (wheel or End key) ticks the agreement and enables Continue; Space unticks it.
  3. Typing in the path field edits it.
  4. Esc on any page before install shows the cancel confirmation; "Keep setup" returns to the page.
  5. The window X with the confirmation open and Cancel setup closes the window, and the process exits with code 1 (`succeeded=false` in the log).

  Do not run a real install to completion: the install step writes HKCU Run and uninstall entries.

## Assumptions & contingencies

- **Native title bar replaces the custom 40-DIP bar** on both windows. The OS caption is dark (`apply_dark_caption`), and the client sizes become 520×400 and 560×400. If the user wants the borderless look back, set `no-frame: true` and add a 40 px title row with a `TouchArea` that starts a native move through `SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, 0)` after `ReleaseCapture()`. That is a later change.
- **Fonts stay "Segoe UI Variable Display"** (a Windows 11 system font) with the old weights (What's New body stays Bold), matching today's windows. If a snapshot shows a fallback font, switch both windows to the bundled `Theme.ui-font` ("SF Pro Display", already imported by `settings.slint`; import `Theme` from `../settings/theme.slint`) and say so in the commit body.
- **`ui/app.slint` re-exports.** If Slint 1.19 rejects `export { … } from "…";` for a component, write `import { X } from "…"; export { X }` instead. If two files export the same global name, rename the new one (`WhatsNewBridge`/`SetupBridge` are already unique).
- **`ReleaseInfo` fields.** If `ReleaseInfo` has fields beyond those read in `vnotch-core/src/updater/feed.rs:50–71`, fill the extra `String`s with empty strings and the extra `bool`s with `false` in `fixture_state`.
- **The terms read gate.** If the `ScrollView` viewport properties do not report the end reliably (the gate never opens in V6.2), call `terms-read()` from the End key handler and from a `changed viewport-y` handler with a 2 px tolerance instead of 1 px.
