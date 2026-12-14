#![forbid(unsafe_code)]

//! IBus engine boundary.
//!
//! The engine is deliberately thin: it translates key events to daemon
//! commands, mirrors preedit text and commits final text. It never loads ASR,
//! LLM or TTS libraries and never blocks the D-Bus callback (F-04).

pub mod atspi;
pub mod bus;
pub mod ipc;
pub mod service;

use std::collections::HashMap;

use wrone_foundation::contracts::PipelineState;
use wrone_foundation::ipc::{DictationMode, Event, Request, SpeakSource};

pub const ENGINE_NAME: &str = "wrone";
pub const ENGINE_LANGUAGE: &str = "zh";
pub const ENGINE_RANK: u32 = 50;

/// Upper bound for distinct input-context caches. Reaching it fails closed:
/// a context without a cached `ContentType` may not start dictation.
pub const MAX_CONTEXTS: usize = 256;

/// Upper bound for engine objects created through `Factory.CreateEngine`.
/// All objects share one core; the bound also caps the per-engine
/// `ContentType` fallback table.
pub const MAX_ENGINE_OBJECTS: u64 = 256;

/// `IBusInputPurpose` values that must never start dictation.
pub const IBUS_INPUT_PURPOSE_PASSWORD: u32 = 8;
pub const IBUS_INPUT_PURPOSE_PIN: u32 = 9;
pub const IBUS_INPUT_PURPOSE_TERMINAL: u32 = 10;

/// `IBusInputHints` bits that must never start dictation.
pub const IBUS_INPUT_HINT_PRIVATE: u32 = 1 << 11;
pub const IBUS_INPUT_HINT_HIDDEN_TEXT: u32 = 1 << 12;

/// X11 keysyms used by the default engine bindings.
pub const KEYVAL_ESCAPE: u32 = 0xff1b;

/// IBus modifier bits (`IBusModifierType`, IBus 1.5.34).
pub const IBUS_SHIFT_MASK: u32 = 1 << 0;
pub const IBUS_CONTROL_MASK: u32 = 1 << 2;
pub const IBUS_MOD1_MASK: u32 = 1 << 3;
/// Keyboard modifiers that make a candidate click a modified click. The
/// floating bar only accepts a plain primary-button click.
pub const IBUS_KEYBOARD_MODIFIER_MASK: u32 =
    IBUS_SHIFT_MASK | IBUS_CONTROL_MASK | IBUS_MOD1_MASK | (1 << 6) | (1 << 26);
pub const IBUS_RELEASE_MASK: u32 = 1 << 30;

const SYNTHETIC_CONTEXT_PREFIX: &str = "@engine:";

/// Match a stored focus target against a `FocusOut*` signal. A synthetic
/// context has no path yet, so any `FocusOut` for the same engine object must
/// close it fail-closed.
fn signal_matches_context(stored: Option<&str>, synthetic: bool, context: Option<&str>) -> bool {
    context.is_none_or(|context| synthetic || stored == Some(context))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImeAction {
    Cancel,
    SpeakSelection,
    StopSpeaking,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImeEvent {
    SetPreedit(String),
    ClearPreedit,
    CommitText(String),
    Notify(String),
}

/// Minimal key binding description; the zbus engine maps these to IBus key
/// codes in W-005.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyBinding {
    pub action: ImeAction,
    pub accelerator: String,
}

impl Default for KeyBinding {
    fn default() -> Self {
        Self {
            action: ImeAction::Cancel,
            accelerator: "Escape".to_string(),
        }
    }
}

/// Engine-local bindings. `Escape` cancels; the floating bar is the only
/// product entry point for starting dictation.
pub fn default_bindings() -> [KeyBinding; 1] {
    [KeyBinding {
        action: ImeAction::Cancel,
        accelerator: "Escape".to_string(),
    }]
}

/// Map an IBus key event to an engine action.
///
/// Returns `None` for key releases and unbound keys so the application keeps
/// receiving them. There is no global or engine-local dictation shortcut.
pub fn map_key(keyval: u32, state: u32) -> Option<ImeAction> {
    if state & IBUS_RELEASE_MASK != 0 {
        return None;
    }
    (keyval == KEYVAL_ESCAPE).then_some(ImeAction::Cancel)
}

/// IME behaviour configured per user.
///
/// Continuous dictation is explicit: the user checks the floating bar's
/// `连续` box and clicks start while a whitelisted application holds focus.
/// Focus alone never opens the microphone, and terminals are permanently
/// excluded from continuous mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImePolicy {
    /// Applications allowed to start continuous dictation. Empty denies all.
    pub continuous_apps: Vec<String>,
}

impl Default for ImePolicy {
    fn default() -> Self {
        Self {
            continuous_apps: wrone_foundation::apps::default_continuous_apps(),
        }
    }
}

impl ImePolicy {
    pub fn from_config(config: &wrone_foundation::config::WroneConfig) -> Self {
        Self {
            continuous_apps: config.ime.continuous_apps.clone(),
        }
    }
}

/// True when the reported input purpose/hints may receive dictation.
///
/// Terminals, password/PIN fields, PRIVATE and HIDDEN_TEXT are permanently
/// excluded; there is no configuration switch that re-enables them.
pub fn content_type_allowed(purpose: u32, hints: u32) -> bool {
    !content_type_requires_raw(purpose, hints) && purpose != IBUS_INPUT_PURPOSE_TERMINAL
}

/// True when the current field must use raw single-shot dictation: never show
/// a partial preedit, never call the LLM, never retain history. Terminals are
/// intentionally not raw; they still use the normal single-shot path.
pub fn content_type_requires_raw(purpose: u32, hints: u32) -> bool {
    if hints & (IBUS_INPUT_HINT_PRIVATE | IBUS_INPUT_HINT_HIDDEN_TEXT) != 0 {
        return true;
    }
    matches!(
        purpose,
        IBUS_INPUT_PURPOSE_PASSWORD | IBUS_INPUT_PURPOSE_PIN
    )
}

/// One row of the IBus lookup-table floating bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupRow {
    /// Small index label; row 0 uses a zero-width space, row 1 uses a
    /// checkbox glyph.
    pub label: String,
    /// Candidate text.
    pub text: String,
}

/// Pure representation of the native IBus lookup table. The D-Bus layer
/// serializes this into an `IBusLookupTable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupTable {
    pub rows: Vec<LookupRow>,
    pub cursor_pos: u32,
    pub cursor_visible: bool,
}

/// Side effects the D-Bus layer must perform, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    UpdatePreedit { text: String, cursor: u32 },
    HidePreedit,
    CommitText(String),
    UpdateLookupTable(LookupTable),
    HideLookupTable,
    UpdateAuxiliaryText(String),
    HideAuxiliaryText,
    Notify(String),
}

/// A visible effect is only valid for the engine object and focus epoch that
/// produced it. `target == None` marks a process-wide notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineEffect {
    pub target: Option<String>,
    pub epoch: u64,
    /// Ordering token for lookup-table and auxiliary-text effects. A hide is
    /// only valid for the generation it was created from; a newer render on
    /// the same engine object must win even if the hide was enqueued first.
    #[doc(hidden)]
    pub ui_generation: u64,
    pub effect: Effect,
}

impl EngineEffect {
    /// Build a plain effect for an engine object at a focus epoch. Tests use
    /// this to inject late commits; UI effects use the generation-aware
    /// constructor below.
    #[doc(hidden)]
    pub fn targeted(target: Option<String>, epoch: u64, effect: Effect) -> Self {
        Self {
            target,
            epoch,
            ui_generation: 0,
            effect,
        }
    }

    fn ui(target: String, epoch: u64, ui_generation: u64, effect: Effect) -> Self {
        Self {
            target: Some(target),
            epoch,
            ui_generation,
            effect,
        }
    }

    pub fn notification(message: impl Into<String>) -> Self {
        Self {
            target: None,
            epoch: 0,
            ui_generation: 0,
            effect: Effect::Notify(message.into()),
        }
    }
}

/// Result of one engine state-machine step.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EngineOutcome {
    pub effects: Vec<EngineEffect>,
    pub request: Option<Request>,
}

impl EngineOutcome {
    fn request(request: Request) -> Self {
        Self {
            request: Some(request),
            ..Self::default()
        }
    }
}

/// Outcome of a key action: optional IPC request plus immediate preedit
/// effects. Requests are sent from the IPC thread, never on the D-Bus callback.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionOutcome {
    pub effects: Vec<EngineEffect>,
    pub request: Option<Request>,
    /// Whether the key event is consumed by the engine.
    pub handled: bool,
}

impl ActionOutcome {
    fn ignored() -> Self {
        Self {
            effects: Vec::new(),
            request: None,
            handled: false,
        }
    }

    fn consumed() -> Self {
        Self {
            effects: Vec::new(),
            request: None,
            handled: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct ContextState {
    purpose: u32,
    hints: u32,
    seen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FocusTarget {
    engine: String,
    context: String,
    /// True while only an id-less `FocusIn` has been seen. A later
    /// `FocusInId` upgrades this in place.
    synthetic: bool,
    /// Raw `FocusInId` client description (`gtk4-im:firefox`, `gnome-shell`).
    client: Option<String>,
}

/// Pure engine state machine. All methods are cheap: the D-Bus layer holds a
/// short-lived `std::sync::Mutex` and never performs I/O here.
#[derive(Debug)]
pub struct EngineCore {
    state: PipelineState,
    preedit: String,
    /// Opt-in IME behaviour loaded once by the engine process.
    policy: ImePolicy,
    /// A dictation was started by this engine and has not been committed or
    /// cancelled yet. Final text is only committed while this is true.
    dictation_active: bool,
    /// Mode of the active session.
    active_mode: Option<DictationMode>,
    /// Sensitive-field single-shot session: no partial preedit is shown.
    active_raw: bool,
    /// Floating-bar checkbox. Reset to false on every focus/session change.
    continuous_checked: bool,
    /// The lookup table is currently on screen for this focus epoch.
    lookup_visible: bool,
    /// The auxiliary status line is currently on screen.
    auxiliary_visible: bool,
    /// Monotonic token bumped for every rendered bar/status generation.
    ui_generation: u64,
    /// Generation of the lookup table currently on screen.
    lookup_generation: u64,
    /// Generation of the auxiliary status line currently on screen.
    auxiliary_generation: u64,
    /// A `StartDictation` request was sent but the daemon has not confirmed it
    /// with `StateChanged(Listening)` yet. A terminal state arriving in this
    /// window was queued before the request and must not disarm the session.
    awaiting_start: bool,
    /// The user clicked stop (or cleared the checkbox). The engine keeps the
    /// session armed for the daemon's final sentence and final `Idle`.
    stop_requested: bool,
    enabled_for: Option<String>,
    focused: Option<FocusTarget>,
    /// Identities of the foreground application as reported by AT-SPI.
    ///
    /// GNOME Wayland reports `gnome-shell` as the IBus client for every text
    /// input, so the engine cannot name the app from `FocusInId` alone. An
    /// empty list means the source is unavailable or no window is active and
    /// fails closed.
    environment_apps: Vec<String>,
    /// Environment identities captured when the continuous session started.
    /// Any later change is a foreground app switch and cancels the session so
    /// audio can never cross into another application.
    session_apps: Option<Vec<String>>,
    contexts: HashMap<String, ContextState>,
    /// Last `ContentType` received on each engine object. IBus caches the
    /// property on the engine proxy and skips `Properties.Set` when the next
    /// context has the same value, so a context that never reported a value
    /// must inherit this one instead of defaulting to `FREE_FORM`.
    engine_content_types: HashMap<String, (u32, u32)>,
    engine_content_type_capacity_exceeded: bool,
    focus_epoch: u64,
    active_engine: Option<String>,
    active_context: Option<String>,
    active_epoch: u64,
    surrounding_text: String,
    cursor: u32,
    anchor: u32,
    context_capacity_exceeded: bool,
}

impl Default for EngineCore {
    fn default() -> Self {
        Self::new()
    }
}

impl EngineCore {
    pub fn new() -> Self {
        Self::with_policy(ImePolicy::default())
    }

    pub fn with_policy(policy: ImePolicy) -> Self {
        Self {
            state: PipelineState::Idle,
            preedit: String::new(),
            policy,
            dictation_active: false,
            active_mode: None,
            active_raw: false,
            continuous_checked: false,
            lookup_visible: false,
            auxiliary_visible: false,
            ui_generation: 0,
            lookup_generation: 0,
            auxiliary_generation: 0,
            awaiting_start: false,
            stop_requested: false,
            enabled_for: None,
            focused: None,
            environment_apps: Vec::new(),
            session_apps: None,
            contexts: HashMap::new(),
            engine_content_types: HashMap::new(),
            engine_content_type_capacity_exceeded: false,
            focus_epoch: 0,
            active_engine: None,
            active_context: None,
            active_epoch: 0,
            surrounding_text: String::new(),
            cursor: 0,
            anchor: 0,
            context_capacity_exceeded: false,
        }
    }

    pub fn state(&self) -> PipelineState {
        self.state
    }

    pub fn policy(&self) -> &ImePolicy {
        &self.policy
    }

    /// Apply a policy read from the configuration file. Existing sessions are
    /// not retroactively re-scoped: a pending or active context was already
    /// checked against the policy in force when it started.
    pub fn set_policy(&mut self, policy: ImePolicy) {
        self.policy = policy;
    }

    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    pub fn focus_epoch(&self) -> u64 {
        self.focus_epoch
    }

    /// Input context that currently owns focus, if any. Used to confirm the
    /// daemon's `CurrentInputContext` before committing text.
    pub fn focused_context(&self) -> Option<&str> {
        self.focused
            .as_ref()
            .map(|focused| focused.context.as_str())
    }

    pub fn context_capacity_exceeded(&self) -> bool {
        self.context_capacity_exceeded
    }

    /// True when the engine should consume `Escape`: a dictation is running or
    /// a preedit is visible. The pipeline state alone is not enough because a
    /// cancelled dictation may still be reported as `Listening` until the
    /// daemon broadcasts `Idle`.
    pub fn is_active(&self) -> bool {
        self.dictation_active || !self.preedit.is_empty()
    }

    pub fn set_state(&mut self, state: PipelineState) {
        self.state = state;
        // `StateChanged(Listening)` must never re-arm commit authorization: a
        // late broadcast after FocusOut must not revive a cancelled session.
        match state {
            PipelineState::Listening
            | PipelineState::Finalizing
            | PipelineState::Rewriting
            | PipelineState::Committing => {
                self.awaiting_start = false;
            }
            PipelineState::Idle | PipelineState::Error | PipelineState::Speaking => {
                // A terminal state that arrives while our start request is
                // still in flight predates that request. Keep the session
                // armed; the daemon will send Listening when it processes the
                // request, or an Error response will disarm it.
                if !self.awaiting_start {
                    self.dictation_active = false;
                    self.active_mode = None;
                    self.active_raw = false;
                    self.continuous_checked = false;
                    self.session_apps = None;
                    self.stop_requested = false;
                    self.active_engine = None;
                    self.active_context = None;
                }
            }
        }
    }

    pub fn set_surrounding_text(&mut self, text: String, cursor: u32, anchor: u32) {
        self.surrounding_text = text;
        self.cursor = cursor;
        self.anchor = anchor;
    }

    /// Selected text reported by the application through `SetSurroundingText`.
    /// Returns `None` when the selection is empty or out of range.
    pub fn selected_text(&self) -> Option<String> {
        if self.cursor == self.anchor {
            return None;
        }
        let chars: Vec<char> = self.surrounding_text.chars().collect();
        let start = self.cursor.min(self.anchor) as usize;
        let end = self.cursor.max(self.anchor) as usize;
        if start >= end || start >= chars.len() {
            return None;
        }
        let end = end.min(chars.len());
        Some(chars[start..end].iter().collect())
    }

    pub fn lookup_visible(&self) -> bool {
        self.lookup_visible
    }

    pub fn continuous_checked(&self) -> bool {
        self.continuous_checked
    }

    /// True when the continuous checkbox row is part of the current bar.
    pub fn continuous_row_visible(&self) -> bool {
        (!self.dictation_active && self.continuous_available())
            || self.active_mode == Some(DictationMode::Continuous)
    }

    pub fn active_raw(&self) -> bool {
        self.active_raw
    }

    /// True between a Start request and the daemon's Listening state.
    pub fn awaiting_start(&self) -> bool {
        self.awaiting_start
    }

    fn idle_pipeline(&self) -> bool {
        matches!(
            self.state,
            PipelineState::Idle | PipelineState::Error | PipelineState::Speaking
        )
    }

    fn continuous_available(&self) -> bool {
        let Some(focused) = self.focused.as_ref() else {
            return false;
        };
        if self.enabled_for.as_deref() != Some(focused.engine.as_str()) {
            return false;
        }
        self.continuous_target_allowed(focused)
    }

    fn raw_required(&self) -> bool {
        let Some(focused) = self.focused.as_ref() else {
            return false;
        };
        match self.effective_content_type(&focused.engine, &focused.context) {
            Some((purpose, hints)) => content_type_requires_raw(purpose, hints),
            None => false,
        }
    }

    /// Build the floating-bar effects for the current focus and session.
    ///
    /// The first row is always present. The second row is only present when
    /// continuous dictation is allowed for this exact field; otherwise the
    /// checkbox is not rendered at all rather than shown disabled.
    fn render_ui(&mut self) -> Vec<EngineEffect> {
        let target = self.focused_ui_target();
        let Some(focused) = self.focused.clone() else {
            return self.hide_ui_for(target, self.focus_epoch);
        };
        if self.enabled_for.as_deref() != Some(focused.engine.as_str()) {
            return self.hide_ui_for(target, self.focus_epoch);
        }
        let target = focused.engine.clone();
        let epoch = self.focus_epoch;
        let table = LookupTable {
            rows: self.lookup_rows(),
            cursor_pos: 0,
            cursor_visible: true,
        };
        self.ui_generation = self.ui_generation.wrapping_add(1);
        let generation = self.ui_generation;
        self.lookup_visible = true;
        self.lookup_generation = generation;

        let mut effects = vec![EngineEffect::ui(
            target.clone(),
            epoch,
            generation,
            Effect::UpdateLookupTable(table),
        )];
        match self.auxiliary_text() {
            Some(text) => {
                self.auxiliary_visible = true;
                self.auxiliary_generation = generation;
                effects.push(EngineEffect::ui(
                    target,
                    epoch,
                    generation,
                    Effect::UpdateAuxiliaryText(text),
                ));
            }
            None => {
                if self.auxiliary_visible {
                    let generation = self.auxiliary_generation;
                    self.auxiliary_visible = false;
                    effects.push(EngineEffect::ui(
                        target,
                        epoch,
                        generation,
                        Effect::HideAuxiliaryText,
                    ));
                }
            }
        }
        effects
    }

    fn lookup_rows(&self) -> Vec<LookupRow> {
        let start_text = if self.dictation_active {
            if self.awaiting_start {
                "… 正在启动"
            } else if self.stop_requested {
                "… 正在收尾"
            } else {
                "■ 停止听写"
            }
        } else {
            "▶ 开始听写"
        };
        let mut rows = vec![LookupRow {
            // GNOME Shell falls back to 1/2/... for an empty label; a
            // zero-width space hides the index without triggering that
            // fallback.
            label: "\u{200b}".to_string(),
            text: start_text.to_string(),
        }];
        if self.continuous_row_visible() {
            rows.push(LookupRow {
                label: if self.continuous_checked {
                    "☑"
                } else {
                    "☐"
                }
                .to_string(),
                text: "连续".to_string(),
            });
        }
        rows
    }

    fn auxiliary_text(&self) -> Option<String> {
        if !self.dictation_active {
            return None;
        }
        if self.awaiting_start {
            Some("正在启动麦克风…".to_string())
        } else if self.stop_requested {
            Some("正在收尾…".to_string())
        } else if self.active_mode == Some(DictationMode::Continuous) {
            Some("连续听写中… 点停止或取消勾选结束".to_string())
        } else {
            Some("听写中… 说完自动提交".to_string())
        }
    }

    fn hide_ui_for(&mut self, target: Option<String>, epoch: u64) -> Vec<EngineEffect> {
        let Some(target) = target else {
            self.lookup_visible = false;
            self.auxiliary_visible = false;
            return Vec::new();
        };
        let mut effects = Vec::new();
        if self.lookup_visible {
            effects.push(EngineEffect::ui(
                target.clone(),
                epoch,
                self.lookup_generation,
                Effect::HideLookupTable,
            ));
        }
        if self.auxiliary_visible {
            effects.push(EngineEffect::ui(
                target,
                epoch,
                self.auxiliary_generation,
                Effect::HideAuxiliaryText,
            ));
        }
        self.lookup_visible = false;
        self.auxiliary_visible = false;
        effects
    }

    fn focused_ui_target(&self) -> Option<String> {
        self.focused
            .as_ref()
            .map(|focused| focused.engine.clone())
            .or_else(|| self.active_engine.clone())
    }

    /// Clear preedit without committing (focus loss, reset, disable).
    pub fn reset_preedit(&mut self) -> Vec<Effect> {
        if self.preedit.is_empty() {
            return Vec::new();
        }
        self.preedit.clear();
        vec![Effect::HidePreedit]
    }

    /// Record an id-less `FocusIn`. No dictation starts here; the context is
    /// upgraded in place if IBus later confirms `FocusId`.
    pub fn focus_in(&mut self, engine: &str) -> EngineOutcome {
        let context = format!("{SYNTHETIC_CONTEXT_PREFIX}{engine}");
        self.begin_focus(engine, context, true, None)
    }

    /// Record or upgrade a focus flow for a `FocusInId` context.
    ///
    /// Starting dictation is exclusively a click on the floating bar's Start
    /// row. Focus only arms the app identity and cancels any session that
    /// belonged to the previous field.
    pub fn focus_in_id(&mut self, engine: &str, context: &str, client: &str) -> EngineOutcome {
        if let Some(focused) = self.focused.as_ref()
            && focused.engine == engine
        {
            if focused.synthetic && !context.starts_with(SYNTHETIC_CONTEXT_PREFIX) {
                return self.upgrade_focus(engine, context, client);
            }
            if !focused.synthetic && focused.context == context {
                // Duplicate FocusInId for the same input context. Refresh the
                // client description without restarting the focus.
                if let Some(focused) = self.focused.as_mut() {
                    focused.client = Some(client.to_string());
                }
                return EngineOutcome::default();
            }
        }
        // A different context is a new focus even when the global engine
        // object is shared. Treating it as a duplicate would attribute the
        // next `ContentType` to the previous (possibly password) context.
        self.begin_focus(engine, context.to_string(), false, Some(client))
    }

    /// Publish the foreground application identities resolved over AT-SPI.
    ///
    /// The watcher polls independently of IBus focus, so an app switch while a
    /// continuous session is recording cancels it immediately instead of
    /// waiting for the next `FocusInId`. Failures and stale results are safe:
    /// the value is only consulted together with the allowlist, and an empty
    /// list denies every app.
    pub fn set_environment_apps(&mut self, apps: Vec<String>) -> EngineOutcome {
        let mut apps: Vec<String> = apps
            .into_iter()
            .map(|app| app.trim().to_string())
            .filter(|app| !app.is_empty())
            .collect();
        apps.sort_by_key(|app| app.to_ascii_lowercase());
        apps.dedup_by(|left, right| left.eq_ignore_ascii_case(right));
        if self.environment_apps == apps {
            return EngineOutcome::default();
        }
        self.environment_apps = apps;
        if self.dictation_active
            && self.active_mode == Some(DictationMode::Continuous)
            && let Some(started) = &self.session_apps
            && (started != &self.environment_apps || self.environment_apps.len() != 1)
        {
            return self
                .cancel_continuous("foreground app changed, became ambiguous, or became unknown");
        }
        // The watcher polls every 250 ms, so the first bar for a focus usually
        // renders before the foreground identity is known. Without a refresh
        // the continuous row would stay hidden until the next focus change.
        if self.lookup_visible {
            return EngineOutcome {
                effects: self.render_ui(),
                request: None,
            };
        }
        EngineOutcome::default()
    }

    /// Re-emit the current bar after a click may have dismissed GNOME Shell's
    /// candidate popup. No-op when the bar is already hidden.
    pub fn refresh_ui(&mut self) -> EngineOutcome {
        if !self.lookup_visible {
            return EngineOutcome::default();
        }
        EngineOutcome {
            effects: self.render_ui(),
            request: None,
        }
    }

    fn begin_focus(
        &mut self,
        engine: &str,
        context: String,
        synthetic: bool,
        client: Option<&str>,
    ) -> EngineOutcome {
        if self
            .focused
            .as_ref()
            .is_some_and(|focused| focused.engine == engine && focused.context == context)
        {
            return EngineOutcome::default();
        }
        // A synthetic FocusIn after a confirmed FocusInId belongs to the same
        // focus and must not restart it.
        if synthetic
            && self
                .focused
                .as_ref()
                .is_some_and(|focused| focused.engine == engine && !focused.synthetic)
        {
            return EngineOutcome::default();
        }

        let mut outcome = EngineOutcome::default();
        // Privacy-safe focus trace: context identity is an IBus-assigned
        // number, never field content. `client_known` distinguishes named GTK
        // clients from the GNOME Wayland `gnome-shell` fallback.
        tracing::info!(
            context_chars = context.chars().count(),
            synthetic,
            client_known = client.is_some(),
            "ime focus in"
        );
        let cancelled_target = self
            .dictation_active
            .then(|| self.active_engine.clone())
            .flatten();
        let ui_target = self.focused_ui_target();
        let had_preedit = !self.preedit.is_empty();
        if self.dictation_active {
            outcome.request = Some(Request::Cancel);
            self.dictation_active = false;
            self.active_mode = None;
            self.active_raw = false;
            self.awaiting_start = false;
            self.stop_requested = false;
            self.session_apps = None;
            self.preedit.clear();
            self.active_engine = None;
            self.active_context = None;
        }
        self.continuous_checked = false;
        self.focus_epoch = self.focus_epoch.wrapping_add(1);
        outcome
            .effects
            .extend(self.hide_ui_for(ui_target, self.focus_epoch));
        if had_preedit && let Some(target) = cancelled_target {
            outcome.effects.push(EngineEffect::targeted(
                Some(target),
                self.focus_epoch,
                Effect::HidePreedit,
            ));
        }
        self.focused = Some(FocusTarget {
            engine: engine.to_string(),
            context: context.clone(),
            synthetic,
            client: client.map(str::to_string),
        });
        let _ = self.context_mut(&context);
        outcome.effects.extend(self.render_ui());
        outcome
    }

    fn upgrade_focus(&mut self, engine: &str, context: &str, client: &str) -> EngineOutcome {
        let Some(focused) = self.focused.as_mut() else {
            return EngineOutcome::default();
        };
        if focused.engine != engine || !focused.synthetic {
            return EngineOutcome::default();
        }
        let old_context = std::mem::replace(&mut focused.context, context.to_string());
        focused.synthetic = false;
        focused.client = Some(client.to_string());

        if let Some(old) = self.contexts.remove(&old_context) {
            if old.seen {
                self.contexts.insert(context.to_string(), old);
            } else {
                let _ = self.context_mut(context);
            }
        } else {
            let _ = self.context_mut(context);
        }

        if self.active_engine.as_deref() == Some(engine)
            && self.active_context.as_deref() == Some(old_context.as_str())
        {
            self.active_context = Some(context.to_string());
        }
        let mut outcome = EngineOutcome::default();
        outcome.effects.extend(self.render_ui());
        outcome
    }

    /// Handle an id-less `FocusOut`. Any focus loss is fail-closed: it cancels
    /// the active session even when the signal belongs to another context.
    pub fn focus_out(&mut self, engine: &str) -> EngineOutcome {
        self.invalidate_focus(Some(engine), None)
    }

    pub fn focus_out_id(&mut self, engine: &str, context: &str) -> EngineOutcome {
        self.invalidate_focus(Some(engine), Some(context))
    }

    pub fn disable(&mut self, engine: &str) -> EngineOutcome {
        if self.enabled_for.as_deref() == Some(engine) {
            self.enabled_for = None;
        }
        self.invalidate_focus(Some(engine), None)
    }

    /// Handle IBus `Reset`.
    ///
    /// Applications send `Reset` when the input context is flushed — for
    /// example on a click inside the same text field. It is not a focus
    /// change: no `FocusIn` follows, so clearing the focus here would hide the
    /// bar until the user switches fields. Keep the focus, cancel any active
    /// session fail-closed (the caret may have moved), clear the preedit, and
    /// re-render the bar so it reappears after the click.
    pub fn reset(&mut self, engine: &str) -> EngineOutcome {
        let focus_matches = self
            .focused
            .as_ref()
            .is_some_and(|focused| focused.engine == engine);
        tracing::info!(
            engine,
            focus_matches,
            active = self.dictation_active,
            awaiting_start = self.awaiting_start,
            stop_requested = self.stop_requested,
            checked = self.continuous_checked,
            "ime reset"
        );
        if !focus_matches {
            return EngineOutcome::default();
        }
        // Clicking the Start row closes GNOME Shell's candidate popup, and
        // Shell flushes the focused context with `Reset` while the start
        // request is still in flight. Cancelling here would leave the daemon
        // recording with no engine-side session (late results dropped) and
        // would clear the checkbox under a running continuous session. The
        // request cannot be reliably withdrawn at this point; keep it armed
        // and re-render the bar instead.
        if self.awaiting_start {
            tracing::info!("ime reset ignored: start request is in flight");
            return EngineOutcome {
                effects: self.render_ui(),
                request: None,
            };
        }
        let mut outcome = EngineOutcome::default();
        // A reset invalidates the armed continuous choice even though the
        // focus survives (task card assertion 6).
        self.continuous_checked = false;
        let active_matches = self.dictation_active && self.active_engine.as_deref() == Some(engine);
        let had_preedit = !self.preedit.is_empty();
        if active_matches {
            self.dictation_active = false;
            self.active_mode = None;
            self.active_raw = false;
            self.awaiting_start = false;
            self.stop_requested = false;
            self.session_apps = None;
            self.active_engine = None;
            self.active_context = None;
            self.focus_epoch = self.focus_epoch.wrapping_add(1);
            outcome.request = Some(Request::Cancel);
            if had_preedit {
                outcome.effects.push(EngineEffect::targeted(
                    Some(engine.to_string()),
                    self.focus_epoch,
                    Effect::HidePreedit,
                ));
            }
        } else if had_preedit {
            outcome.effects.push(EngineEffect::targeted(
                Some(engine.to_string()),
                self.focus_epoch,
                Effect::HidePreedit,
            ));
        }
        self.preedit.clear();
        outcome.effects.extend(self.render_ui());
        outcome
    }

    fn invalidate_focus(&mut self, engine: Option<&str>, context: Option<&str>) -> EngineOutcome {
        // Scope the invalidation to the focus/session it names. A late
        // `FocusOutId(A)` must not kill a newer focus or session in B, and a
        // repeated `FocusInId(B)` is deduped, so clearing B here would leave
        // B permanently unable to start.
        let focus_matches = self.focused.as_ref().is_some_and(|focused| {
            engine.is_none_or(|engine| focused.engine == engine)
                && signal_matches_context(Some(&focused.context), focused.synthetic, context)
        });
        let active_matches = self.active_engine.as_deref().is_some_and(|active_engine| {
            engine.is_none_or(|engine| active_engine == engine)
                && signal_matches_context(
                    self.active_context.as_deref(),
                    self.active_context
                        .as_deref()
                        .is_some_and(|active| active.starts_with(SYNTHETIC_CONTEXT_PREFIX)),
                    context,
                )
        });
        if !(focus_matches || active_matches) {
            return EngineOutcome::default();
        }

        let target = if active_matches {
            self.active_engine.clone()
        } else {
            None
        };
        let ui_target = self.focused_ui_target();
        let had_preedit = !self.preedit.is_empty();
        self.focus_epoch = self.focus_epoch.wrapping_add(1);
        if focus_matches {
            self.focused = None;
        }

        let mut outcome = EngineOutcome::default();
        outcome
            .effects
            .extend(self.hide_ui_for(ui_target, self.focus_epoch));
        if active_matches {
            self.dictation_active = false;
            self.active_mode = None;
            self.active_raw = false;
            self.continuous_checked = false;
            self.stop_requested = false;
            self.session_apps = None;
            self.preedit.clear();
            self.active_engine = None;
            self.active_context = None;
            outcome.request = Some(Request::Cancel);
            if had_preedit {
                // The daemon still needs a `HidePreeditText` even though the
                // focus is gone; otherwise the client keeps the last preedit
                // frozen on screen.
                outcome.effects.push(EngineEffect::targeted(
                    target,
                    self.focus_epoch,
                    Effect::HidePreedit,
                ));
            }
        }
        self.awaiting_start = false;
        outcome
    }

    pub fn enable(&mut self, engine: &str) -> EngineOutcome {
        self.enabled_for = Some(engine.to_string());
        let mut outcome = EngineOutcome::default();
        if self
            .focused
            .as_ref()
            .is_some_and(|focused| focused.engine == engine)
        {
            outcome.effects.extend(self.render_ui());
        }
        outcome
    }

    /// Apply the write-only `ContentType` property. `context == None` means
    /// "the context currently focused on this engine object".
    pub fn set_content_type(
        &mut self,
        engine: &str,
        context: Option<&str>,
        purpose: u32,
        hints: u32,
    ) -> EngineOutcome {
        let context = match context {
            Some(context) => context.to_string(),
            None => match self
                .focused
                .as_ref()
                .filter(|focused| focused.engine == engine)
            {
                Some(focused) => focused.context.clone(),
                None => return EngineOutcome::default(),
            },
        };

        {
            let Some(state) = self.context_mut(&context) else {
                return EngineOutcome::default();
            };
            state.purpose = purpose;
            state.hints = hints;
            state.seen = true;
        }
        self.remember_engine_content_type(engine, purpose, hints);
        let continuous_allowed = content_type_allowed(purpose, hints);
        let raw_now = content_type_requires_raw(purpose, hints);
        if !continuous_allowed {
            self.continuous_checked = false;
        }

        let active_matches = self.dictation_active
            && self.active_engine.as_deref() == Some(engine)
            && self.active_context.as_deref() == Some(context.as_str());
        let must_cancel = if active_matches {
            match self.active_mode {
                // Continuous and terminal/private/password fields never mix.
                Some(DictationMode::Continuous) => !continuous_allowed,
                // A normal single-shot session must not continue into a
                // password/PIN/private field. A raw session is already safe;
                // moving to a terminal or normal field does not weaken it.
                Some(DictationMode::Single) => !self.active_raw && raw_now,
                _ => false,
            }
        } else {
            false
        };
        if must_cancel {
            let target = self.active_engine.clone();
            let had_preedit = !self.preedit.is_empty();
            self.dictation_active = false;
            self.active_mode = None;
            self.active_raw = false;
            self.stop_requested = false;
            self.session_apps = None;
            self.preedit.clear();
            self.active_engine = None;
            self.active_context = None;
            self.awaiting_start = false;
            self.focus_epoch = self.focus_epoch.wrapping_add(1);
            let mut outcome = EngineOutcome::request(Request::Cancel);
            if had_preedit {
                outcome.effects.push(EngineEffect::targeted(
                    target,
                    self.focus_epoch,
                    Effect::HidePreedit,
                ));
            }
            outcome.effects.extend(self.render_ui());
            return outcome;
        }

        let mut outcome = EngineOutcome::default();
        if self
            .focused
            .as_ref()
            .is_some_and(|focused| focused.engine == engine && focused.context == context)
        {
            outcome.effects.extend(self.render_ui());
        }
        outcome
    }

    fn context_mut(&mut self, context: &str) -> Option<&mut ContextState> {
        if !self.contexts.contains_key(context) {
            if self.contexts.len() >= MAX_CONTEXTS {
                self.context_capacity_exceeded = true;
                tracing::warn!(
                    limit = MAX_CONTEXTS,
                    "wrone: input-context cache limit reached; failing closed"
                );
                return None;
            }
            self.contexts
                .insert(context.to_string(), ContextState::default());
        }
        self.contexts.get_mut(context)
    }

    fn context_allowed(&self, engine: &str, context: &str) -> bool {
        if self.context_capacity_exceeded
            && !self.contexts.get(context).is_some_and(|state| state.seen)
        {
            // A new context could not be recorded, so the engine fallback may
            // belong to a different field. Never let overflow skip exclusion.
            return false;
        }
        match self.effective_content_type(engine, context) {
            Some((purpose, hints)) => content_type_allowed(purpose, hints),
            // No value was ever seen for this context or engine object. Treat
            // it as a normal text field, but only while both caches have room;
            // once a cap is hit we can no longer prove exclusion.
            None => !self.context_capacity_exceeded && !self.engine_content_type_capacity_exceeded,
        }
    }

    /// Resolve the ContentType used by the grace fallback.
    ///
    /// A context that reported a value keeps its own cache: different contexts
    /// never share an explicit value. IBus keeps the next `ContentType` cache
    /// on the engine proxy and skips `Properties.Set` when the value is
    /// unchanged, so a context that never reported a value inherits the last
    /// value received on this engine object instead of defaulting to
    /// `FREE_FORM`. That prevents a password context from being treated as a
    /// normal field merely because it followed another password context with
    /// the same value.
    fn effective_content_type(&self, engine: &str, context: &str) -> Option<(u32, u32)> {
        if let Some(state) = self.contexts.get(context).filter(|state| state.seen) {
            return Some((state.purpose, state.hints));
        }
        self.engine_content_types.get(engine).copied()
    }

    fn remember_engine_content_type(&mut self, engine: &str, purpose: u32, hints: u32) {
        if !self.engine_content_types.contains_key(engine)
            && self.engine_content_types.len() >= MAX_ENGINE_OBJECTS as usize
        {
            self.engine_content_type_capacity_exceeded = true;
            tracing::warn!(
                limit = MAX_ENGINE_OBJECTS,
                "wrone: engine ContentType fallback limit reached; failing closed"
            );
            return;
        }
        self.engine_content_types
            .insert(engine.to_string(), (purpose, hints));
    }

    fn continuous_target_allowed(&self, focused: &FocusTarget) -> bool {
        if self.enabled_for.as_deref() != Some(focused.engine.as_str()) {
            return false;
        }
        if !self.context_allowed(&focused.engine, &focused.context) {
            return false;
        }
        // A named terminal client is permanently excluded even when an
        // AT-SPI race names another, allowlisted application. On GNOME
        // Wayland the client is `gnome-shell`, so this is an extra guard for
        // X11 and named-GTK sessions rather than a replacement for AT-SPI.
        if let Some(client) = focused.client.as_deref()
            && wrone_foundation::apps::is_terminal_identity(client)
        {
            return false;
        }
        if !self.environment_apps.is_empty() {
            // AT-SPI names the real foreground app on GNOME Wayland; prefer it
            // over the ambiguous `gnome-shell` client string. More than one
            // active app is ambiguous during an application switch, so fail
            // closed instead of allowing any one allowlisted entry.
            if self.environment_apps.len() != 1 {
                return false;
            }
            return wrone_foundation::apps::app_allowed(
                None,
                &self.environment_apps,
                &self.policy.continuous_apps,
            );
        }
        wrone_foundation::apps::app_allowed(
            focused.client.as_deref(),
            &[],
            &self.policy.continuous_apps,
        )
    }

    /// Cancel the active continuous session because its application context
    /// changed. Mirrors the focus/cancel paths: the daemon is told to stop and
    /// any client-visible preedit is hidden for the current epoch.
    fn cancel_continuous(&mut self, reason: &str) -> EngineOutcome {
        let target = self.active_engine.clone();
        let had_preedit = !self.preedit.is_empty();
        self.dictation_active = false;
        self.active_mode = None;
        self.active_raw = false;
        self.continuous_checked = false;
        self.awaiting_start = false;
        self.stop_requested = false;
        self.preedit.clear();
        self.active_engine = None;
        self.active_context = None;
        self.session_apps = None;
        self.focus_epoch = self.focus_epoch.wrapping_add(1);
        tracing::info!(reason, "continuous dictation cancelled");
        let mut outcome = EngineOutcome::request(Request::Cancel);
        if had_preedit {
            outcome.effects.push(EngineEffect::targeted(
                target,
                self.focus_epoch,
                Effect::HidePreedit,
            ));
        }
        outcome.effects.extend(self.render_ui());
        outcome
    }

    fn start_single(&mut self) -> ActionOutcome {
        if !self.idle_pipeline() {
            return ActionOutcome::ignored();
        }
        let Some(focused) = self.focused.clone() else {
            return ActionOutcome::ignored();
        };
        if self.enabled_for.as_deref() != Some(focused.engine.as_str()) {
            return ActionOutcome::ignored();
        }
        // Single-shot works in every field, but an overflowed content-type
        // cache can no longer prove that this is not a password field. Fail
        // closed instead of starting a normal session with preedit/history.
        if self.context_capacity_exceeded
            && !self
                .contexts
                .get(&focused.context)
                .is_some_and(|state| state.seen)
        {
            tracing::warn!("single dictation denied: context cache overflowed");
            return ActionOutcome::ignored();
        }
        if self.engine_content_type_capacity_exceeded
            && self
                .effective_content_type(&focused.engine, &focused.context)
                .is_none()
        {
            tracing::warn!("single dictation denied: engine content-type cache overflowed");
            return ActionOutcome::ignored();
        }
        let raw = self.raw_required();
        tracing::info!(raw, "single dictation start requested");
        self.dictation_active = true;
        self.active_mode = Some(DictationMode::Single);
        self.active_raw = raw;
        self.awaiting_start = true;
        self.stop_requested = false;
        self.session_apps = None;
        self.preedit.clear();
        self.active_engine = Some(focused.engine);
        self.active_context = Some(focused.context);
        self.active_epoch = self.focus_epoch;
        let effects = self.render_ui();
        ActionOutcome {
            effects,
            request: Some(Request::StartDictation {
                mode: DictationMode::Single,
                raw,
            }),
            handled: true,
        }
    }

    fn start_continuous(&mut self) -> ActionOutcome {
        if !self.idle_pipeline() {
            return ActionOutcome::ignored();
        }
        if !self.continuous_checked {
            return ActionOutcome::ignored();
        }
        let Some(focused) = self.focused.clone() else {
            return ActionOutcome::ignored();
        };
        if !self.continuous_target_allowed(&focused) {
            tracing::info!(
                client_known = focused.client.is_some(),
                atspi_apps = self.environment_apps.len(),
                "continuous dictation denied: app is not whitelisted or field is excluded"
            );
            return ActionOutcome::ignored();
        }
        self.dictation_active = true;
        self.active_mode = Some(DictationMode::Continuous);
        self.active_raw = false;
        self.awaiting_start = true;
        self.stop_requested = false;
        tracing::info!(
            atspi_apps = self.environment_apps.len(),
            "continuous dictation start requested"
        );
        self.session_apps =
            (!self.environment_apps.is_empty()).then(|| self.environment_apps.clone());
        self.preedit.clear();
        self.active_engine = Some(focused.engine);
        self.active_context = Some(focused.context);
        self.active_epoch = self.focus_epoch;
        let effects = self.render_ui();
        ActionOutcome {
            effects,
            request: Some(Request::StartDictation {
                mode: DictationMode::Continuous,
                raw: false,
            }),
            handled: true,
        }
    }

    /// Toggle the continuous checkbox. Only the native lookup-table row 1
    /// calls this; a checked box alone never opens the microphone.
    fn toggle_continuous_checked(&mut self) -> ActionOutcome {
        if !self.idle_pipeline() || !self.continuous_available() {
            return ActionOutcome::consumed();
        }
        self.continuous_checked = !self.continuous_checked;
        ActionOutcome {
            effects: self.render_ui(),
            request: None,
            handled: true,
        }
    }

    /// Stop the active session from the start/stop row or by clearing the
    /// checkbox. Repeated clicks while the daemon drains are swallowed.
    fn request_stop(&mut self) -> ActionOutcome {
        // Ignore a second click while the start request is still in flight,
        // and while a previous Stop is draining. Otherwise a double-click
        // would send Start followed by Stop before Listening ever arrives.
        if !self.dictation_active || self.awaiting_start || self.stop_requested {
            return ActionOutcome::consumed();
        }
        self.stop_requested = true;
        // Stopping a continuous session always turns the checkbox off, even
        // when the user used the Stop row rather than unchecking it.
        if self.active_mode == Some(DictationMode::Continuous) {
            self.continuous_checked = false;
        }
        ActionOutcome {
            effects: self.render_ui(),
            request: Some(Request::StopDictation),
            handled: true,
        }
    }

    /// Handle `org.freedesktop.IBus.Engine.CandidateClicked`.
    ///
    /// Only a plain primary-button click on a currently visible row is
    /// accepted. The D-Bus layer additionally verifies that the caller owns
    /// `org.freedesktop.IBus.Panel` and that the focus epoch still matches.
    pub fn candidate_clicked(&mut self, index: u32, button: u32, state: u32) -> ActionOutcome {
        tracing::info!(
            index,
            button,
            state,
            visible = self.lookup_visible,
            active = self.dictation_active,
            awaiting_start = self.awaiting_start,
            stop_requested = self.stop_requested,
            checked = self.continuous_checked,
            "candidate clicked"
        );
        if !self.lookup_visible {
            return ActionOutcome::consumed();
        }
        if button != 1 || state & IBUS_KEYBOARD_MODIFIER_MASK != 0 {
            return ActionOutcome::consumed();
        }
        match index {
            0 => {
                if self.dictation_active {
                    self.request_stop()
                } else if self.continuous_checked {
                    self.start_continuous()
                } else {
                    self.start_single()
                }
            }
            1 => {
                if self.dictation_active {
                    if self.active_mode == Some(DictationMode::Continuous) {
                        self.request_stop()
                    } else {
                        ActionOutcome::consumed()
                    }
                } else {
                    self.toggle_continuous_checked()
                }
            }
            _ => ActionOutcome::consumed(),
        }
    }

    /// Apply a daemon event. Returns the signals that must be emitted.
    pub fn apply_event(&mut self, event: &Event) -> EngineOutcome {
        let mut outcome = EngineOutcome::default();
        match event {
            Event::StateChanged { state } => {
                let was_active = self.dictation_active;
                let target = self.active_engine.clone();
                let epoch = self.active_epoch;
                let had_preedit = !self.preedit.is_empty();
                self.set_state(*state);
                if was_active && !self.dictation_active && had_preedit {
                    self.preedit.clear();
                    outcome.effects.push(EngineEffect::targeted(
                        target,
                        epoch,
                        Effect::HidePreedit,
                    ));
                }
                outcome.effects.extend(self.render_ui());
            }
            Event::PartialText { text } => {
                // Ignore late partials after cancel/commit/focus loss. A
                // fresh dictation authorizes preedit before the daemon answers.
                if !self.dictation_active || !self.active_matches() {
                    return outcome;
                }
                // Raw single-shot sessions never show password/PIN text in a
                // preedit. The final commit still lands through IBus.
                if self.active_raw {
                    return outcome;
                }
                self.preedit = text.clone();
                outcome.effects.push(EngineEffect::targeted(
                    self.active_engine.clone(),
                    self.active_epoch,
                    Effect::UpdatePreedit {
                        text: text.clone(),
                        cursor: text.chars().count() as u32,
                    },
                ));
            }
            Event::FinalText { text, .. } => {
                let can_commit = self.dictation_active && self.active_matches();
                let continuous = self.active_mode == Some(DictationMode::Continuous);
                let target = self.active_engine.clone();
                let epoch = self.active_epoch;
                let had_preedit = !self.preedit.is_empty();
                let raw = self.active_raw;
                self.preedit.clear();
                self.awaiting_start = false;
                tracing::info!(
                    can_commit,
                    continuous,
                    active = self.dictation_active,
                    target_known = target.is_some(),
                    raw,
                    "ime final text event"
                );
                // A continuous session stays armed across every sentence. The
                // daemon returns to `Listening` after each commit and only
                // sends `Idle` when the user stopped (or the session failed).
                if !continuous {
                    self.dictation_active = false;
                    self.active_mode = None;
                    self.active_raw = false;
                    self.continuous_checked = false;
                    self.session_apps = None;
                    self.active_engine = None;
                    self.active_context = None;
                }
                if can_commit && let Some(target) = target {
                    if !text.is_empty() {
                        outcome.effects.push(EngineEffect::targeted(
                            Some(target.clone()),
                            epoch,
                            Effect::CommitText(text.clone()),
                        ));
                    }
                    if had_preedit || !text.is_empty() || raw {
                        outcome.effects.push(EngineEffect::targeted(
                            Some(target),
                            epoch,
                            Effect::HidePreedit,
                        ));
                    }
                }
                outcome.effects.extend(self.render_ui());
            }
            Event::Error { message } => {
                let target = self.active_engine.clone();
                let epoch = self.active_epoch;
                let had_preedit = !self.preedit.is_empty();
                self.preedit.clear();
                self.dictation_active = false;
                self.active_mode = None;
                self.active_raw = false;
                self.continuous_checked = false;
                self.session_apps = None;
                self.stop_requested = false;
                self.awaiting_start = false;
                self.active_engine = None;
                self.active_context = None;
                if had_preedit {
                    outcome.effects.push(EngineEffect::targeted(
                        target,
                        epoch,
                        Effect::HidePreedit,
                    ));
                }
                outcome
                    .effects
                    .push(EngineEffect::notification(message.clone()));
                outcome.effects.extend(self.render_ui());
            }
            Event::PlaybackStateChanged { .. } | Event::ModelProgress { .. } => {}
        }
        outcome
    }

    pub fn effect_is_current(&self, effect: &EngineEffect) -> bool {
        let Some(target) = effect.target.as_deref() else {
            return true;
        };
        // Hiding a preedit is safe even after the focus is gone or a new
        // focus advanced the epoch: the client would otherwise keep the old
        // preedit frozen. The one unsafe case is a hide addressed to the
        // engine object that owns the newer preedit; only then must the
        // signal wait until that preedit is empty. Hides for another engine
        // object never touch the active preedit. Text effects still never
        // outlive their focus.
        match effect.effect {
            Effect::HidePreedit => {
                let targets_active_engine = self.active_engine.as_deref() == Some(target);
                return !targets_active_engine || self.preedit.is_empty();
            }
            Effect::HideLookupTable => {
                let still_focused = self
                    .focused
                    .as_ref()
                    .is_some_and(|focused| focused.engine == target);
                // A newer render bumps the generation and must survive even
                // when `ibus-daemon`/the panel already replaced the old bar.
                return !still_focused
                    || !self.lookup_visible
                    || effect.ui_generation == self.lookup_generation;
            }
            Effect::HideAuxiliaryText => {
                let still_focused = self
                    .focused
                    .as_ref()
                    .is_some_and(|focused| focused.engine == target);
                return !still_focused
                    || !self.auxiliary_visible
                    || effect.ui_generation == self.auxiliary_generation;
            }
            _ => {}
        }
        if self.focus_epoch != effect.epoch {
            return false;
        }
        self.focused
            .as_ref()
            .is_some_and(|focused| focused.engine == target)
    }

    fn active_matches(&self) -> bool {
        self.active_epoch == self.focus_epoch
            && self.focused.as_ref().is_some_and(|focused| {
                Some(&focused.engine) == self.active_engine.as_ref()
                    && Some(&focused.context) == self.active_context.as_ref()
            })
    }

    /// Report an IPC failure (daemon down, rejected request). This never
    /// fakes a state transition; the next `StateChanged` event remains the
    /// single source of truth.
    pub fn daemon_error(&mut self, message: impl Into<String>) -> Vec<EngineEffect> {
        let target = self.active_engine.clone();
        let epoch = self.active_epoch;
        let ui_target = self.focused_ui_target();
        let had_preedit = !self.preedit.is_empty();
        self.preedit.clear();
        self.dictation_active = false;
        self.active_mode = None;
        self.active_raw = false;
        self.continuous_checked = false;
        self.session_apps = None;
        self.awaiting_start = false;
        self.stop_requested = false;
        self.active_engine = None;
        self.active_context = None;
        let mut effects = Vec::new();
        if had_preedit {
            effects.push(EngineEffect::targeted(target, epoch, Effect::HidePreedit));
        }
        effects.push(EngineEffect::notification(message));
        effects.extend(self.hide_ui_for(ui_target, self.focus_epoch));
        effects.extend(self.render_ui());
        effects
    }

    /// Process one IBus key event. `Escape` cancels an active dictation;
    /// every other key stays with the application. The floating bar is the
    /// only dictation entry point.
    ///
    /// Returns `None` when the key is not ours so the application keeps it.
    pub fn key_event(&mut self, keyval: u32, state: u32) -> Option<ActionOutcome> {
        if state & IBUS_RELEASE_MASK != 0 {
            return None;
        }
        if keyval == KEYVAL_ESCAPE {
            return Some(self.apply_action(ImeAction::Cancel));
        }
        None
    }

    /// Translate a key action into an IPC request plus preedit effects.
    pub fn apply_action(&mut self, action: ImeAction) -> ActionOutcome {
        match action {
            ImeAction::Cancel => {
                if !self.is_active() {
                    return ActionOutcome::ignored();
                }
                let target = self.active_engine.clone();
                let epoch = self.active_epoch;
                let ui_target = self.focused_ui_target();
                self.dictation_active = false;
                self.active_mode = None;
                self.active_raw = false;
                self.continuous_checked = false;
                self.awaiting_start = false;
                self.stop_requested = false;
                self.session_apps = None;
                self.preedit.clear();
                self.active_engine = None;
                self.active_context = None;
                let mut effects = target
                    .map(|target| {
                        vec![EngineEffect::targeted(
                            Some(target),
                            epoch,
                            Effect::HidePreedit,
                        )]
                    })
                    .unwrap_or_default();
                effects.extend(self.hide_ui_for(ui_target, self.focus_epoch));
                effects.extend(self.render_ui());
                ActionOutcome {
                    effects,
                    request: Some(Request::Cancel),
                    handled: true,
                }
            }
            ImeAction::SpeakSelection => {
                let (text, source) = match self.selected_text() {
                    Some(selection) => (Some(selection), SpeakSource::Selection),
                    None => (None, SpeakSource::LastTranscript),
                };
                ActionOutcome {
                    effects: Vec::new(),
                    request: Some(Request::Speak { text, source }),
                    handled: true,
                }
            }
            ImeAction::StopSpeaking => ActionOutcome {
                effects: Vec::new(),
                request: Some(Request::StopSpeaking),
                handled: true,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGINE: &str = "/org/freedesktop/IBus/Engine/wrone/1";
    const ENGINE_B: &str = "/org/freedesktop/IBus/Engine/wrone/2";
    const CONTEXT_A: &str = "/org/freedesktop/IBus/InputContext_1";
    const CONTEXT_B: &str = "/org/freedesktop/IBus/InputContext_2";
    fn policy(apps: &[&str]) -> ImePolicy {
        ImePolicy {
            continuous_apps: apps.iter().map(|app| (*app).to_string()).collect(),
        }
    }

    fn focused_core(client: &str) -> EngineCore {
        focused_core_with_policy(client, policy(&["gnome-text-editor", "soffice"]))
    }

    fn focused_core_with_policy(client: &str, policy: ImePolicy) -> EngineCore {
        let mut core = EngineCore::with_policy(policy);
        core.enable(ENGINE);
        assert!(
            core.focus_in_id(ENGINE, CONTEXT_A, client)
                .request
                .is_none()
        );
        assert!(core.set_content_type(ENGINE, None, 0, 0).request.is_none());
        core
    }

    fn click(core: &mut EngineCore, index: u32) -> ActionOutcome {
        assert!(core.lookup_visible(), "the floating bar must be visible");
        core.candidate_clicked(index, 1, 0)
    }

    fn check_continuous(core: &mut EngineCore) {
        let outcome = click(core, 1);
        assert!(outcome.request.is_none());
        assert!(outcome.handled);
        assert!(core.continuous_checked());
    }

    fn start_continuous(core: &mut EngineCore) -> ActionOutcome {
        if !core.continuous_checked() {
            check_continuous(core);
        }
        click(core, 0)
    }

    fn started_core() -> EngineCore {
        started_core_with_policy("gtk4-im:gnome-text-editor", policy(&["gnome-text-editor"]))
    }

    fn started_core_with_policy(client: &str, policy: ImePolicy) -> EngineCore {
        let mut core = focused_core_with_policy(client, policy);
        let outcome = start_continuous(&mut core);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Continuous,
                raw: false,
            })
        );
        assert!(outcome.handled);
        core.set_state(PipelineState::Listening);
        core
    }

    fn started_single_core() -> EngineCore {
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        let outcome = click(&mut core, 0);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Single,
                raw: false,
            })
        );
        core.set_state(PipelineState::Listening);
        core
    }

    #[test]
    fn engine_identity_is_stable() {
        assert_eq!(ENGINE_NAME, "wrone");
        assert_eq!(ENGINE_LANGUAGE, "zh");
        assert_eq!(ENGINE_RANK, 50);
    }

    #[test]
    fn content_type_filter_excludes_sensitive_fields_permanently() {
        assert!(content_type_allowed(0, 0));
        assert!(!content_type_allowed(IBUS_INPUT_PURPOSE_PASSWORD, 0));
        assert!(!content_type_allowed(IBUS_INPUT_PURPOSE_PIN, 0));
        assert!(!content_type_allowed(IBUS_INPUT_PURPOSE_TERMINAL, 0));
        assert!(!content_type_allowed(0, IBUS_INPUT_HINT_PRIVATE));
        assert!(!content_type_allowed(0, IBUS_INPUT_HINT_HIDDEN_TEXT));
        assert!(content_type_allowed(0, 1 << 0));
    }

    #[test]
    fn focus_and_content_type_never_start_dictation() {
        let mut core = EngineCore::new();
        assert!(core.enable(ENGINE).request.is_none());
        assert!(core.focus_in(ENGINE).request.is_none());
        assert!(core.set_content_type(ENGINE, None, 0, 0).request.is_none());
        assert!(!core.is_active());
        assert!(
            core.focus_in_id(ENGINE, CONTEXT_A, "gtk4-im:gnome-text-editor")
                .request
                .is_none()
        );
        assert!(core.set_content_type(ENGINE, None, 0, 0).request.is_none());
        assert!(!core.is_active());
        assert!(
            core.apply_event(&Event::StateChanged {
                state: PipelineState::Listening
            })
            .request
            .is_none()
        );
        assert!(!core.is_active(), "focus must never open the microphone");
    }

    #[test]
    fn enable_alone_never_starts_dictation() {
        let mut core = EngineCore::new();
        assert!(core.enable(ENGINE).request.is_none());
        assert!(!core.is_active());
    }

    #[test]
    fn continuous_session_stays_armed_across_sentences() {
        let mut core = started_core();
        for (index, sentence) in ["第一句。", "第二句。", "第三句。"].iter().enumerate()
        {
            let outcome = core.apply_event(&Event::FinalText {
                text: (*sentence).into(),
                used_llm: false,
            });
            assert!(
                outcome.request.is_none(),
                "sentence {index} must not restart dictation"
            );
            assert!(outcome.effects.iter().any(|effect| matches!(
                &effect.effect,
                Effect::CommitText(text) if text == sentence
            )));
            assert!(core.is_active(), "sentence {index} must keep the mic open");
            let state = core.apply_event(&Event::StateChanged {
                state: PipelineState::Listening,
            });
            assert!(state.request.is_none());
            assert!(core.is_active());
        }
    }

    #[test]
    fn final_idle_ends_the_session_without_a_late_commit() {
        let mut core = started_core();
        assert_eq!(
            start_continuous(&mut core).request,
            Some(Request::StopDictation)
        );
        core.apply_event(&Event::StateChanged {
            state: PipelineState::Idle,
        });
        assert!(!core.is_active());
        let late = core.apply_event(&Event::FinalText {
            text: "迟到结果".into(),
            used_llm: false,
        });
        assert!(
            !late
                .effects
                .iter()
                .any(|effect| matches!(&effect.effect, Effect::CommitText(_))),
            "late final must not commit"
        );
        assert!(late.request.is_none());
    }

    #[test]
    fn atspi_app_rescues_an_unnamed_gnome_shell_client() {
        let mut core = focused_core_with_policy("gnome-shell", policy(&["org.gnome.TextEditor"]));
        core.set_environment_apps(vec!["org.gnome.TextEditor".into()]);
        assert_eq!(
            start_continuous(&mut core).request,
            Some(Request::StartDictation {
                mode: DictationMode::Continuous,
                raw: false,
            })
        );
    }

    #[test]
    fn atspi_identity_change_rerenders_the_visible_bar() {
        // The AT-SPI poll can land after FocusIn. The bar must grow the
        // continuous row without waiting for another focus change.
        let mut core = focused_core_with_policy("gnome-shell", policy(&["gnome-text-editor"]));
        assert!(core.lookup_visible());
        assert!(!core.continuous_row_visible());
        let outcome = core.set_environment_apps(vec!["gnome-text-editor".into()]);
        assert!(outcome.request.is_none());
        assert!(outcome.effects.iter().any(|effect| matches!(
            &effect.effect,
            Effect::UpdateLookupTable(table)
                if table.rows.len() == 2 && table.rows[1].text == "连续"
        )));
        assert!(core.continuous_row_visible());
    }

    #[test]
    fn refresh_ui_reemits_only_a_visible_bar() {
        let mut core = focused_core_with_policy("gnome-shell", policy(&["gnome-text-editor"]));
        let outcome = core.refresh_ui();
        assert!(
            outcome
                .effects
                .iter()
                .any(|effect| matches!(&effect.effect, Effect::UpdateLookupTable(_)))
        );

        core.focus_out(ENGINE);
        let hidden = core.refresh_ui();
        assert!(hidden.effects.is_empty());
    }

    #[test]
    fn unnamed_client_without_resolved_identity_fails_closed() {
        let mut core = focused_core_with_policy(
            "gnome-shell",
            policy(&["gnome-shell", "org.gnome.TextEditor"]),
        );
        let toggle = click(&mut core, 1);
        assert!(toggle.handled);
        assert!(
            !core.continuous_checked(),
            "continuous must stay unavailable"
        );
        let outcome = click(&mut core, 0);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Single,
                raw: false,
            }),
            "single-shot works even when the app is not allowlisted"
        );
        assert!(core.is_active());
    }

    #[test]
    fn ambiguous_foreground_apps_fail_closed() {
        let mut core = focused_core_with_policy("gnome-shell", policy(&["org.gnome.TextEditor"]));
        core.set_environment_apps(vec![
            "org.gnome.TextEditor".into(),
            "org.gnome.Ptyxis".into(),
        ]);
        let toggle = click(&mut core, 1);
        assert!(toggle.handled);
        assert!(
            !core.continuous_checked(),
            "continuous must stay unavailable"
        );
        let outcome = click(&mut core, 0);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Single,
                raw: false,
            })
        );
        assert!(core.is_active());
    }

    #[test]
    fn app_switch_cancels_a_continuous_session() {
        let mut core = focused_core_with_policy("gnome-shell", policy(&["org.gnome.TextEditor"]));
        core.set_environment_apps(vec!["org.gnome.TextEditor".into()]);
        assert!(start_continuous(&mut core).request.is_some());
        core.apply_event(&Event::StateChanged {
            state: PipelineState::Listening,
        });

        let outcome = core.set_environment_apps(vec!["firefox".into()]);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(!core.is_active());
    }

    #[test]
    fn terminal_becoming_active_cancels_a_continuous_session() {
        let mut core = focused_core_with_policy("gnome-shell", policy(&["org.gnome.TextEditor"]));
        core.set_environment_apps(vec!["org.gnome.TextEditor".into()]);
        assert!(start_continuous(&mut core).request.is_some());
        core.apply_event(&Event::StateChanged {
            state: PipelineState::Listening,
        });

        let outcome = core.set_environment_apps(vec!["ptyxis".into()]);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(!core.is_active());
    }

    #[test]
    fn app_list_becoming_ambiguous_cancels_a_continuous_session() {
        let mut core = focused_core_with_policy("gnome-shell", policy(&["org.gnome.TextEditor"]));
        core.set_environment_apps(vec!["org.gnome.TextEditor".into()]);
        assert!(start_continuous(&mut core).request.is_some());
        core.apply_event(&Event::StateChanged {
            state: PipelineState::Listening,
        });

        let outcome = core.set_environment_apps(vec![
            "org.gnome.TextEditor".into(),
            "org.gnome.Ptyxis".into(),
        ]);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(!core.is_active());
    }

    #[test]
    fn atspi_identities_take_precedence_over_the_client_string() {
        // The client says Firefox, but the foreground app is the allowlisted
        // editor. AT-SPI wins so a stale `FocusInId` cannot block the user.
        let mut core =
            focused_core_with_policy("gtk4-im:firefox", policy(&["org.gnome.TextEditor"]));
        core.set_environment_apps(vec!["org.gnome.TextEditor".into()]);
        assert!(start_continuous(&mut core).request.is_some());

        // The opposite direction must deny: the client is allowlisted but the
        // real foreground app is not.
        let mut core = focused_core_with_policy(
            "gtk4-im:org.gnome.TextEditor",
            policy(&["org.gnome.TextEditor"]),
        );
        core.set_environment_apps(vec!["firefox".into()]);
        let toggle = click(&mut core, 1);
        assert!(toggle.handled);
        assert!(
            !core.continuous_checked(),
            "continuous must stay unavailable"
        );
        let outcome = click(&mut core, 0);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Single,
                raw: false,
            }),
            "the same field still allows single-shot dictation"
        );
        assert!(core.is_active());
    }

    #[test]
    fn focus_out_cancels_the_session_and_drops_late_final_text() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "秘密".into(),
        });
        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(!core.is_active());
        assert_eq!(core.preedit(), "");

        let late = core.apply_event(&Event::FinalText {
            text: "不该提交".into(),
            used_llm: false,
        });
        assert!(late.effects.is_empty(), "late final must not commit");
        assert!(late.request.is_none());
    }

    #[test]
    fn moving_focus_to_another_context_cancels_the_session() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "旧上下文".into(),
        });
        let outcome = core.focus_in_id(ENGINE, CONTEXT_B, "gtk4-im:gnome-text-editor");
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(!core.is_active());
        assert!(
            outcome
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::HidePreedit))
        );
    }

    #[test]
    fn late_focus_out_for_another_context_keeps_the_session() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        let epoch = core.focus_epoch();
        let outcome = core.focus_out_id(ENGINE, CONTEXT_B);
        assert!(outcome.request.is_none());
        assert!(outcome.effects.is_empty());
        assert_eq!(core.focus_epoch(), epoch);
        assert!(core.is_active());
        assert_eq!(core.preedit(), "你好");
    }

    #[test]
    fn focus_out_hides_the_client_preedit() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        let hide = outcome
            .effects
            .iter()
            .find(|effect| matches!(effect.effect, Effect::HidePreedit))
            .expect("focus loss must hide the client-visible preedit");
        assert_eq!(hide.target.as_deref(), Some(ENGINE));
        assert_eq!(hide.epoch, core.focus_epoch());
    }

    #[test]
    fn duplicate_focus_events_do_not_cancel_the_session() {
        let mut core = started_core();
        let epoch = core.focus_epoch();
        let duplicate = core.focus_in_id(ENGINE, CONTEXT_A, "gtk4-im:gnome-text-editor");
        assert!(duplicate.request.is_none());
        assert_eq!(core.focus_epoch(), epoch);
        assert!(core.is_active());
        let synthetic = core.focus_in(ENGINE);
        assert!(synthetic.request.is_none());
        assert!(core.is_active());
    }

    #[test]
    fn disable_cancels_and_clears_focus() {
        let mut core = started_core();
        let outcome = core.disable(ENGINE);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(!core.is_active());
        assert!(core.focused.is_none());
        let outcome = core.apply_event(&Event::FinalText {
            text: "迟到".into(),
            used_llm: false,
        });
        assert!(outcome.effects.is_empty());
    }

    #[test]
    fn reset_without_a_session_keeps_focus_and_restores_the_bar() {
        // A click inside the same field makes the app send `Reset` without a
        // following `FocusIn`; the bar must survive it.
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        let epoch = core.focus_epoch();
        let outcome = core.reset(ENGINE);
        assert!(outcome.request.is_none());
        assert_eq!(core.focus_epoch(), epoch);
        assert!(
            core.focused.is_some(),
            "reset is a context flush, not a focus loss"
        );
        assert!(core.lookup_visible(), "the bar must be re-rendered");
        assert!(
            outcome
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::UpdateLookupTable(_)))
        );
        // The continuous checkbox is reset by `Reset` even though the focus
        // survives, so a stale armed checkbox never outlives a context flush.
        check_continuous(&mut core);
        core.reset(ENGINE);
        assert!(!core.continuous_checked());
        assert!(core.lookup_visible());
    }

    #[test]
    fn reset_during_a_session_cancels_but_keeps_focus_and_rearms_the_bar() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "秘密".into(),
        });
        let outcome = core.reset(ENGINE);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(!core.is_active());
        assert!(core.focused.is_some());
        assert_eq!(core.preedit(), "");
        assert!(
            outcome
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::HidePreedit))
        );
        assert!(core.lookup_visible(), "the bar must return to Start");
        let late = core.apply_event(&Event::FinalText {
            text: "迟到".into(),
            used_llm: false,
        });
        assert!(
            !late
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::CommitText(_))),
            "late final must not commit"
        );
    }

    #[test]
    fn reset_while_starting_keeps_the_session_armed() {
        // GNOME Shell closes the candidate popup on the Start click and then
        // flushes the context with `Reset`. The start request is already in
        // flight, so cancelling here would desynchronize engine and daemon.
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        check_continuous(&mut core);
        let start = click(&mut core, 0);
        assert!(matches!(
            start.request,
            Some(Request::StartDictation {
                mode: DictationMode::Continuous,
                ..
            })
        ));
        let outcome = core.reset(ENGINE);
        assert!(
            outcome.request.is_none(),
            "in-flight start must survive reset"
        );
        assert!(core.is_active());
        assert!(core.continuous_checked());
        assert!(core.lookup_visible());
        core.apply_event(&Event::StateChanged {
            state: PipelineState::Listening,
        });
        let final_text = core.apply_event(&Event::FinalText {
            text: "第一句".into(),
            used_llm: false,
        });
        assert!(
            final_text
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::CommitText(_))),
            "the session must stay authorized after the popup-close reset"
        );
    }

    #[test]
    fn reset_from_another_engine_does_not_touch_the_focus() {
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        let epoch = core.focus_epoch();
        let outcome = core.reset(ENGINE_B);
        assert!(outcome.effects.is_empty());
        assert!(outcome.request.is_none());
        assert_eq!(core.focus_epoch(), epoch);
        assert!(core.focused.is_some());
    }

    #[test]
    fn stale_effects_are_not_current() {
        let core = started_core();
        let epoch = core.focus_epoch();
        let text = EngineEffect::targeted(
            Some(ENGINE.to_string()),
            epoch,
            Effect::CommitText("你好".into()),
        );
        assert!(core.effect_is_current(&text));
        let other = EngineEffect::targeted(
            Some(ENGINE_B.to_string()),
            epoch,
            Effect::CommitText("你好".into()),
        );
        assert!(!core.effect_is_current(&other));

        let mut core = core;
        core.focus_out_id(ENGINE, CONTEXT_A);
        assert!(!core.effect_is_current(&text));
        assert!(core.effect_is_current(&EngineEffect::notification("stale")));
    }

    #[test]
    fn stale_bar_hide_is_dropped_after_a_newer_render_on_the_same_engine() {
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        let hide = outcome
            .effects
            .iter()
            .find(|effect| matches!(effect.effect, Effect::HideLookupTable))
            .expect("focus loss must hide the old bar");
        assert!(
            core.effect_is_current(hide),
            "a hide must still reach the engine object that lost focus"
        );

        core.set_state(PipelineState::Idle);
        core.focus_in_id(ENGINE, CONTEXT_B, "gtk4-im:gnome-text-editor");
        core.set_content_type(ENGINE, None, 0, 0);
        assert!(core.lookup_visible());
        assert!(
            !core.effect_is_current(hide),
            "a hide queued for the old context must not clear the new bar"
        );
    }

    #[test]
    fn stale_auxiliary_hide_is_dropped_after_a_newer_session_render() {
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        assert!(click(&mut core, 0).request.is_some());
        core.set_state(PipelineState::Listening);
        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        let hide = outcome
            .effects
            .iter()
            .find(|effect| matches!(effect.effect, Effect::HideAuxiliaryText))
            .expect("focus loss must hide the old status line");

        core.set_state(PipelineState::Idle);
        core.focus_in_id(ENGINE, CONTEXT_B, "gtk4-im:gnome-text-editor");
        core.set_content_type(ENGINE, None, 0, 0);
        assert!(click(&mut core, 0).request.is_some());
        assert!(
            !core.effect_is_current(hide),
            "an old status hide must not clear the new session's status"
        );
    }

    #[test]
    fn focus_loss_hide_survives_a_refocus_before_the_effect_is_emitted() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "旧上下文".into(),
        });
        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        let hide = outcome
            .effects
            .iter()
            .find(|effect| matches!(effect.effect, Effect::HidePreedit))
            .expect("focus loss must hide preedit");

        core.set_state(PipelineState::Idle);
        core.focus_in_id(ENGINE, CONTEXT_B, "gtk4-im:gnome-text-editor");
        assert!(
            core.effect_is_current(hide),
            "a focus-loss hide may outlive the epoch that generated it"
        );
    }

    #[test]
    fn stale_focus_loss_hide_is_dropped_after_new_preedit() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "旧上下文".into(),
        });
        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        let hide = outcome
            .effects
            .iter()
            .find(|effect| matches!(effect.effect, Effect::HidePreedit))
            .expect("focus loss must hide preedit");

        core.set_state(PipelineState::Idle);
        core.focus_in_id(ENGINE, CONTEXT_B, "gtk4-im:gnome-text-editor");
        core.set_content_type(ENGINE, None, 0, 0);
        assert!(start_continuous(&mut core).request.is_some());
        core.set_state(PipelineState::Listening);
        core.apply_event(&Event::PartialText {
            text: "新上下文".into(),
        });

        assert!(
            !core.effect_is_current(hide),
            "a stale hide must never clear the new context's preedit"
        );
    }

    #[test]
    fn partial_text_updates_preedit_with_char_cursor() {
        let mut core = started_core();
        let outcome = core.apply_event(&Event::PartialText {
            text: "你好世界".into(),
        });
        assert_eq!(core.preedit(), "你好世界");
        assert_eq!(
            outcome.effects,
            vec![EngineEffect::targeted(
                Some(ENGINE.to_string()),
                core.focus_epoch(),
                Effect::UpdatePreedit {
                    text: "你好世界".into(),
                    cursor: 4,
                },
            )]
        );
    }

    #[test]
    fn final_text_commits_in_a_continuous_session() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        let outcome = core.apply_event(&Event::FinalText {
            text: "你好，世界。".into(),
            used_llm: true,
        });
        assert_eq!(core.preedit(), "");
        assert!(core.is_active());
        assert!(outcome.effects.iter().any(
            |effect| matches!(&effect.effect, Effect::CommitText(text) if text == "你好，世界。")
        ));
        assert!(
            outcome
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::HidePreedit))
        );
        assert!(
            outcome
                .effects
                .iter()
                .any(|effect| matches!(&effect.effect, Effect::UpdateLookupTable(_))),
            "the stop row must stay on screen while continuous dictation is active"
        );
    }

    #[test]
    fn empty_final_text_does_not_commit_but_clears_preedit_and_keeps_the_session() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "stale partial".into(),
        });
        let outcome = core.apply_event(&Event::FinalText {
            text: String::new(),
            used_llm: false,
        });
        assert!(
            outcome
                .effects
                .iter()
                .any(|effect| matches!(&effect.effect, Effect::HidePreedit))
        );
        assert!(
            !outcome
                .effects
                .iter()
                .any(|effect| matches!(&effect.effect, Effect::CommitText(_)))
        );
        assert!(outcome.request.is_none());
        assert!(core.is_active());
    }

    #[test]
    fn idle_before_start_confirmation_does_not_disarm_the_pending_session() {
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        assert!(start_continuous(&mut core).request.is_some());

        core.apply_event(&Event::StateChanged {
            state: PipelineState::Idle,
        });
        assert!(
            core.is_active(),
            "an Idle queued before Start must not disarm"
        );
        core.apply_event(&Event::StateChanged {
            state: PipelineState::Listening,
        });
        assert!(core.is_active());
        let outcome = core.apply_event(&Event::FinalText {
            text: "第一句。".into(),
            used_llm: false,
        });
        assert!(outcome.effects.iter().any(|effect| matches!(
            &effect.effect,
            Effect::CommitText(text) if text == "第一句。"
        )));
    }

    #[test]
    fn final_text_after_cancel_is_not_committed() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        let outcome = core.apply_action(ImeAction::Cancel);
        assert!(outcome.handled);
        assert_eq!(outcome.request, Some(Request::Cancel));
        let late = core.apply_event(&Event::FinalText {
            text: "迟到结果".into(),
            used_llm: false,
        });
        assert!(
            !late
                .effects
                .iter()
                .any(|effect| matches!(&effect.effect, Effect::CommitText(_)))
        );
    }

    #[test]
    fn escape_is_only_consumed_while_active() {
        let mut core = EngineCore::new();
        assert!(
            !core
                .key_event(KEYVAL_ESCAPE, 0)
                .expect("Escape is bound")
                .handled
        );

        let mut core = started_core();
        let outcome = core.key_event(KEYVAL_ESCAPE, 0).expect("Escape is bound");
        assert!(outcome.handled);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(
            !core
                .key_event(KEYVAL_ESCAPE, 0)
                .expect("Escape is bound")
                .handled
        );
    }

    #[test]
    fn sensitive_content_type_seen_after_start_cancels_the_session() {
        let mut core = started_core();
        let outcome = core.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(!core.is_active());
    }

    #[test]
    fn daemon_error_clears_and_recovers_for_the_next_attempt() {
        let mut core = started_core();
        let effects = core.daemon_error("daemon unavailable");
        assert!(effects.iter().any(
            |effect| matches!(&effect.effect, Effect::Notify(message) if message == "daemon unavailable")
        ));
        assert!(!core.is_active());
        assert_eq!(core.state(), PipelineState::Listening);
        assert_eq!(core.preedit(), "");

        core.set_state(PipelineState::Idle);
        core.focus_in_id(ENGINE, CONTEXT_B, "gtk4-im:gnome-text-editor");
        core.set_content_type(ENGINE, None, 0, 0);
        assert_eq!(
            start_continuous(&mut core).request,
            Some(Request::StartDictation {
                mode: DictationMode::Continuous,
                raw: false,
            })
        );
    }

    #[test]
    fn error_notifies_and_clears_preedit() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        let outcome = core.apply_event(&Event::Error {
            message: "daemon unavailable".into(),
        });
        assert!(outcome.effects.iter().any(|effect| matches!(
            &effect.effect,
            Effect::Notify(message) if message == "daemon unavailable"
        )));
        assert!(
            outcome
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::HidePreedit))
        );
        assert!(
            !outcome
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::UpdatePreedit { .. }))
        );
        assert_eq!(core.preedit(), "");
        assert!(!core.is_active());
    }

    #[test]
    fn speak_uses_selection_when_available() {
        let mut core = EngineCore::new();
        core.set_surrounding_text("朗读这一段话".into(), 2, 5);
        assert_eq!(core.selected_text().as_deref(), Some("这一段"));
        let outcome = core.apply_action(ImeAction::SpeakSelection);
        assert_eq!(
            outcome.request,
            Some(Request::Speak {
                text: Some("这一段".into()),
                source: SpeakSource::Selection,
            })
        );
    }

    #[test]
    fn speak_falls_back_to_last_transcript_without_selection() {
        let mut core = EngineCore::new();
        core.set_surrounding_text("没有选区".into(), 3, 3);
        assert_eq!(core.selected_text(), None);
        let outcome = core.apply_action(ImeAction::SpeakSelection);
        assert_eq!(
            outcome.request,
            Some(Request::Speak {
                text: None,
                source: SpeakSource::LastTranscript,
            })
        );
    }

    #[test]
    fn selection_is_clamped_to_text_length() {
        let mut core = EngineCore::new();
        core.set_surrounding_text("ab".into(), 1, 99);
        assert_eq!(core.selected_text().as_deref(), Some("b"));
        core.set_surrounding_text(String::new(), 5, 9);
        assert_eq!(core.selected_text(), None);
    }

    #[test]
    fn reset_clears_preedit_without_commit() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        assert_eq!(core.reset_preedit(), vec![Effect::HidePreedit]);
        assert_eq!(core.preedit(), "");
        assert_eq!(core.reset_preedit(), Vec::<Effect>::new());
    }

    #[test]
    fn floating_bar_is_visible_on_focus_and_hidden_on_focus_loss() {
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        assert!(core.lookup_visible());
        let rows = core.lookup_rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].text, "▶ 开始听写");
        assert_eq!(rows[0].label, "\u{200b}");
        assert_eq!(rows[1].label, "☐");
        assert_eq!(rows[1].text, "连续");

        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        assert!(!core.lookup_visible());
        assert!(
            outcome
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::HideLookupTable))
        );
        assert!(
            !outcome
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::UpdateLookupTable(_))),
            "focus loss must not render a new bar"
        );
    }

    #[test]
    fn start_button_is_the_highlighted_first_row_in_every_field() {
        for (purpose, hints) in [
            (0, 0),
            (IBUS_INPUT_PURPOSE_TERMINAL, 0),
            (IBUS_INPUT_PURPOSE_PASSWORD, 0),
            (IBUS_INPUT_PURPOSE_PIN, 0),
            (0, IBUS_INPUT_HINT_PRIVATE),
            (0, IBUS_INPUT_HINT_HIDDEN_TEXT),
        ] {
            let mut core = focused_core("gtk4-im:gnome-text-editor");
            core.set_content_type(ENGINE, None, purpose, hints);
            let rows = core.lookup_rows();
            assert_eq!(rows[0].text, "▶ 开始听写", "purpose={purpose}");
            assert_eq!(rows[0].label, "\u{200b}", "purpose={purpose}");
            assert!(
                core.lookup_visible(),
                "the bar must exist in every focused text field"
            );
        }
    }

    #[test]
    fn continuous_checkbox_is_hidden_outside_allowlisted_apps() {
        let mut core = focused_core_with_policy("gtk4-im:firefox", policy(&["gnome-text-editor"]));
        let rows = core.lookup_rows();
        assert_eq!(rows.len(), 1, "the checkbox must not render at all");

        let toggle = click(&mut core, 1);
        assert!(toggle.handled);
        assert!(toggle.request.is_none());
        assert!(!core.continuous_checked());
    }

    #[test]
    fn continuous_checkbox_toggles_and_resets_on_focus_change() {
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        check_continuous(&mut core);
        assert_eq!(core.lookup_rows()[1].label, "☑");

        let duplicate = core.focus_in_id(ENGINE, CONTEXT_A, "gtk4-im:gnome-text-editor");
        assert!(duplicate.request.is_none());
        assert!(core.continuous_checked());

        core.focus_in_id(ENGINE, CONTEXT_B, "gtk4-im:gnome-text-editor");
        assert!(
            !core.continuous_checked(),
            "checkbox resets on focus change"
        );
        assert_eq!(core.lookup_rows()[1].label, "☐");
    }

    #[test]
    fn single_shot_starts_unchecked_and_ends_after_one_sentence() {
        let mut core = started_single_core();
        assert!(!core.continuous_checked());
        assert_eq!(core.lookup_rows()[0].text, "■ 停止听写");
        assert_eq!(
            core.auxiliary_text().as_deref(),
            Some("听写中… 说完自动提交")
        );

        let partial = core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        assert!(
            partial
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::UpdatePreedit { .. }))
        );

        let final_text = core.apply_event(&Event::FinalText {
            text: "你好，世界。".into(),
            used_llm: false,
        });
        assert!(final_text.effects.iter().any(
            |effect| matches!(&effect.effect, Effect::CommitText(text) if text == "你好，世界。")
        ));
        assert!(
            !core.is_active(),
            "one sentence ends the single-shot session"
        );
        assert_eq!(core.lookup_rows()[0].text, "▶ 开始听写");
        assert!(core.auxiliary_text().is_none());
    }

    #[test]
    fn checked_continuous_starts_continuous_and_clears_after_final_idle() {
        let mut core = started_core();
        assert!(core.continuous_checked());
        assert_eq!(core.lookup_rows()[0].text, "■ 停止听写");
        assert_eq!(core.lookup_rows()[1].label, "☑");
        assert_eq!(
            core.auxiliary_text().as_deref(),
            Some("连续听写中… 点停止或取消勾选结束")
        );

        let stop = click(&mut core, 0);
        assert_eq!(stop.request, Some(Request::StopDictation));
        assert!(core.is_active(), "the last sentence still needs a commit");

        let final_text = core.apply_event(&Event::FinalText {
            text: "最后一句。".into(),
            used_llm: false,
        });
        assert!(final_text.effects.iter().any(
            |effect| matches!(&effect.effect, Effect::CommitText(text) if text == "最后一句。")
        ));
        assert!(core.is_active());

        core.apply_event(&Event::StateChanged {
            state: PipelineState::Idle,
        });
        assert!(!core.is_active());
        assert!(!core.continuous_checked(), "checkbox resets to off");
        assert_eq!(core.lookup_rows()[0].text, "▶ 开始听写");
    }

    #[test]
    fn clearing_the_checkbox_stops_continuous_and_keeps_the_last_sentence() {
        let mut core = started_core();
        let stop = click(&mut core, 1);
        assert_eq!(stop.request, Some(Request::StopDictation));
        assert!(!core.continuous_checked());
        assert!(core.is_active());

        let repeated = click(&mut core, 1);
        assert!(repeated.handled);
        assert!(repeated.request.is_none());

        let final_text = core.apply_event(&Event::FinalText {
            text: "收尾句。".into(),
            used_llm: false,
        });
        assert!(final_text.effects.iter().any(
            |effect| matches!(&effect.effect, Effect::CommitText(text) if text == "收尾句。")
        ));
    }

    #[test]
    fn repeated_start_click_while_starting_does_not_send_stop() {
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        let start = click(&mut core, 0);
        assert_eq!(
            start.request,
            Some(Request::StartDictation {
                mode: DictationMode::Single,
                raw: false,
            })
        );
        assert!(core.awaiting_start());
        let repeated = click(&mut core, 0);
        assert!(repeated.handled);
        assert!(
            repeated.request.is_none(),
            "a double-click must not send Stop before Listening"
        );
        assert!(core.is_active());
    }

    #[test]
    fn primary_button_only_and_visible_bar_only() {
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        for (button, state) in [
            (2, 0),
            (3, 0),
            (1, IBUS_CONTROL_MASK),
            (1, IBUS_SHIFT_MASK),
            (1, IBUS_MOD1_MASK),
        ] {
            let outcome = core.candidate_clicked(0, button, state);
            assert!(outcome.handled);
            assert!(
                outcome.request.is_none(),
                "button={button} state={state:#x}"
            );
        }
        assert!(!core.is_active());

        core.focus_out_id(ENGINE, CONTEXT_A);
        let hidden = core.candidate_clicked(0, 1, 0);
        assert!(hidden.handled);
        assert!(hidden.request.is_none());
    }

    #[test]
    fn raw_single_never_shows_partial_preedit_but_commits_the_final_text() {
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        core.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0);
        assert_eq!(core.lookup_rows().len(), 1, "continuous is unavailable");

        let start = click(&mut core, 0);
        assert_eq!(
            start.request,
            Some(Request::StartDictation {
                mode: DictationMode::Single,
                raw: true,
            })
        );
        assert!(core.active_raw());
        core.set_state(PipelineState::Listening);

        let partial = core.apply_event(&Event::PartialText {
            text: "秘密".into(),
        });
        assert!(
            !partial
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::UpdatePreedit { .. })),
            "raw mode must not expose password text in a preedit"
        );
        assert_eq!(core.preedit(), "");

        let final_text = core.apply_event(&Event::FinalText {
            text: "秘密原文".into(),
            used_llm: false,
        });
        assert!(final_text.effects.iter().any(
            |effect| matches!(&effect.effect, Effect::CommitText(text) if text == "秘密原文")
        ));
        assert!(
            final_text
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::HidePreedit))
        );
        assert!(!core.is_active());
    }

    #[test]
    fn single_shot_is_normal_in_a_terminal_and_raw_in_other_sensitive_fields() {
        let mut terminal = focused_core("gtk4-im:ptyxis");
        terminal.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_TERMINAL, 0);
        assert_eq!(terminal.lookup_rows().len(), 1);
        let start = click(&mut terminal, 0);
        assert_eq!(
            start.request,
            Some(Request::StartDictation {
                mode: DictationMode::Single,
                raw: false,
            })
        );

        for (purpose, hints) in [
            (IBUS_INPUT_PURPOSE_PIN, 0),
            (0, IBUS_INPUT_HINT_PRIVATE),
            (0, IBUS_INPUT_HINT_HIDDEN_TEXT),
        ] {
            let mut core = focused_core("gtk4-im:gnome-text-editor");
            core.set_content_type(ENGINE, None, purpose, hints);
            let start = click(&mut core, 0);
            assert_eq!(
                start.request,
                Some(Request::StartDictation {
                    mode: DictationMode::Single,
                    raw: true,
                }),
                "purpose={purpose} hints={hints}"
            );
        }
    }

    #[test]
    fn password_arriving_mid_session_cancels_normal_single_but_not_raw_single() {
        let mut normal = started_single_core();
        let outcome = normal.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(!normal.is_active());

        let mut raw = focused_core("gtk4-im:gnome-text-editor");
        raw.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0);
        assert_eq!(
            click(&mut raw, 0).request,
            Some(Request::StartDictation {
                mode: DictationMode::Single,
                raw: true,
            })
        );
        raw.set_state(PipelineState::Listening);
        let same = raw.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0);
        assert!(
            same.request.is_none(),
            "a raw session already satisfies this field"
        );
        assert!(raw.is_active());
    }

    #[test]
    fn continuous_stays_unavailable_in_sensitive_fields_and_terminals() {
        for (purpose, hints) in [
            (IBUS_INPUT_PURPOSE_TERMINAL, 0),
            (IBUS_INPUT_PURPOSE_PASSWORD, 0),
            (IBUS_INPUT_PURPOSE_PIN, 0),
            (0, IBUS_INPUT_HINT_PRIVATE),
            (0, IBUS_INPUT_HINT_HIDDEN_TEXT),
        ] {
            let mut core = focused_core("gtk4-im:gnome-text-editor");
            core.set_content_type(ENGINE, None, purpose, hints);
            assert_eq!(core.lookup_rows().len(), 1, "purpose={purpose}");
            let toggle = click(&mut core, 1);
            assert!(toggle.request.is_none());
            assert!(!core.continuous_checked());
        }
    }

    #[test]
    fn daemon_error_restores_the_start_row_and_clears_raw_mode() {
        let mut core = focused_core("gtk4-im:gnome-text-editor");
        core.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0);
        assert!(click(&mut core, 0).request.is_some());
        assert!(core.active_raw());
        core.daemon_error("daemon unavailable");
        assert!(!core.active_raw());
        assert!(!core.is_active());
        assert_eq!(core.lookup_rows()[0].text, "▶ 开始听写");
        assert_eq!(core.lookup_rows().len(), 1);
    }

    #[test]
    fn context_capacity_fails_closed_for_the_floating_bar() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        for index in 0..MAX_CONTEXTS {
            let context = format!("/org/freedesktop/IBus/InputContext_cap_{index}");
            core.focus_in_id(ENGINE, &context, "gtk4-im:gnome-text-editor");
            core.set_content_type(ENGINE, None, 0, 0);
        }
        core.focus_in_id(
            ENGINE,
            "/org/freedesktop/IBus/InputContext_overflow",
            "gtk4-im:gnome-text-editor",
        );
        assert!(core.context_capacity_exceeded());
        let toggle = click(&mut core, 1);
        assert!(toggle.handled);
        assert!(!core.continuous_checked(), "overflow must fail closed");
        let outcome = click(&mut core, 0);
        assert!(!outcome.handled, "overflow must fail closed");
        assert!(outcome.request.is_none());
        assert!(!core.is_active());
    }
}
