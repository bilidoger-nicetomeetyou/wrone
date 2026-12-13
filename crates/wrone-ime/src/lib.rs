#![forbid(unsafe_code)]

//! IBus engine boundary.
//!
//! The engine is deliberately thin: it translates key events to daemon
//! commands, mirrors preedit text and commits final text. It never loads ASR,
//! LLM or TTS libraries and never blocks the D-Bus callback (F-04).

pub mod bus;
pub mod ipc;
pub mod service;

use std::collections::HashMap;

use wrone_foundation::contracts::PipelineState;
pub use wrone_foundation::ipc::FOCUS_NO_SPEECH_TIMEOUT_MS;
use wrone_foundation::ipc::{DictationMode, Event, Request, SpeakSource};

pub const ENGINE_NAME: &str = "wrone";
pub const ENGINE_LANGUAGE: &str = "zh";
pub const ENGINE_RANK: u32 = 50;

/// Grace period after a focus event while IBus may still deliver the matching
/// write-only `ContentType` property (ADR-013).
pub const FOCUS_CONTENT_TYPE_GRACE_MS: u64 = 50;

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
pub const KEYVAL_SPACE: u32 = 0x0020;
pub const KEYVAL_ESCAPE: u32 = 0xff1b;
pub const KEYVAL_R_LOWER: u32 = 0x0072;
pub const KEYVAL_R_UPPER: u32 = 0x0052;
pub const KEYVAL_S_LOWER: u32 = 0x0073;
pub const KEYVAL_S_UPPER: u32 = 0x0053;

/// IBus modifier bits (`IBusModifierType`).
pub const IBUS_SHIFT_MASK: u32 = 1 << 0;
pub const IBUS_CONTROL_MASK: u32 = 1 << 2;
pub const IBUS_MOD1_MASK: u32 = 1 << 3;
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
    ToggleDictation,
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

/// Engine-local bindings. ADR-013 removes every chord except `Escape`, so the
/// application keeps all other key combinations.
pub fn default_bindings() -> [KeyBinding; 1] {
    [KeyBinding {
        action: ImeAction::Cancel,
        accelerator: "Escape".to_string(),
    }]
}

/// Map an IBus key event to an engine action.
///
/// Returns `None` for key releases and unbound keys so the application keeps
/// receiving them. The caller decides whether `Escape` should be consumed
/// (only while a dictation or preedit is active).
pub fn map_key(keyval: u32, state: u32) -> Option<ImeAction> {
    if state & IBUS_RELEASE_MASK != 0 {
        return None;
    }
    if keyval == KEYVAL_ESCAPE {
        Some(ImeAction::Cancel)
    } else {
        None
    }
}

/// IME behaviour configured per user.
///
/// Continuous dictation is the v1.0.1 default: one utterance per focus was
/// the v1.0.0 behaviour and forced users to refocus after every sentence.
/// Terminal fields stay excluded unless the user opts in explicitly, because
/// committing speech into a shell can feed `sudo` prompts or destructive
/// commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImePolicy {
    /// Re-arm dictation after a non-empty commit while the same input context
    /// keeps focus.
    pub continuous_dictation: bool,
    /// Allow `IBUS_INPUT_PURPOSE_TERMINAL` fields. Password/PIN and
    /// PRIVATE/HIDDEN_TEXT fields remain excluded.
    pub allow_terminal: bool,
}

impl Default for ImePolicy {
    fn default() -> Self {
        Self {
            continuous_dictation: true,
            allow_terminal: false,
        }
    }
}

impl ImePolicy {
    /// True when the reported input purpose/hints allow focus-triggered
    /// dictation under this policy.
    pub fn content_type_allowed(self, purpose: u32, hints: u32) -> bool {
        if hints & (IBUS_INPUT_HINT_PRIVATE | IBUS_INPUT_HINT_HIDDEN_TEXT) != 0 {
            return false;
        }
        match purpose {
            IBUS_INPUT_PURPOSE_PASSWORD | IBUS_INPUT_PURPOSE_PIN => false,
            IBUS_INPUT_PURPOSE_TERMINAL => self.allow_terminal,
            _ => true,
        }
    }
}

/// True when the reported input purpose/hints allow focus-triggered dictation
/// under the default (conservative) policy.
pub fn content_type_allowed(purpose: u32, hints: u32) -> bool {
    ImePolicy::default().content_type_allowed(purpose, hints)
}

/// Side effects the D-Bus layer must perform, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    UpdatePreedit { text: String, cursor: u32 },
    HidePreedit,
    CommitText(String),
    Notify(String),
}

/// A visible effect is only valid for the engine object and focus epoch that
/// produced it. `target == None` marks a process-wide notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineEffect {
    pub target: Option<String>,
    pub epoch: u64,
    pub effect: Effect,
}

impl EngineEffect {
    fn targeted(target: Option<String>, epoch: u64, effect: Effect) -> Self {
        Self {
            target,
            epoch,
            effect,
        }
    }

    pub fn notification(message: impl Into<String>) -> Self {
        Self {
            target: None,
            epoch: 0,
            effect: Effect::Notify(message.into()),
        }
    }
}

/// Result of one engine state-machine step.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EngineOutcome {
    pub effects: Vec<EngineEffect>,
    pub request: Option<Request>,
    /// When set, the caller must call [`EngineCore::resolve_focus_start`] with
    /// this token after [`FOCUS_CONTENT_TYPE_GRACE_MS`] if no fresh
    /// `ContentType` arrives earlier.
    pub resolve_after: Option<u64>,
}

impl EngineOutcome {
    fn request(request: Request) -> Self {
        Self {
            request: Some(request),
            ..Self::default()
        }
    }

    fn merge(&mut self, other: Self) {
        self.effects.extend(other.effects);
        if other.request.is_some() {
            self.request = other.request;
        }
        if other.resolve_after.is_some() {
            self.resolve_after = other.resolve_after;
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
}

#[derive(Debug, Clone)]
struct PendingStart {
    engine: String,
    context: String,
    token: u64,
    /// `Some(true/false)` once a fresh `ContentType` arrived or grace expired.
    resolved: Option<bool>,
    grace_elapsed: bool,
}

/// Pure engine state machine. All methods are cheap: the D-Bus layer holds a
/// short-lived `std::sync::Mutex` and never performs I/O here.
#[derive(Debug)]
pub struct EngineCore {
    state: PipelineState,
    preedit: String,
    /// Opt-in IME behaviour loaded once by the engine process.
    policy: ImePolicy,
    /// A successful, non-empty commit should start a new dictation for the
    /// same focus once the daemon reports `Idle`.
    rearm_after_idle: bool,
    /// A dictation was started by this engine and has not been committed or
    /// cancelled yet. Final text is only committed while this is true.
    dictation_active: bool,
    /// Mode of the active session. Continuous re-arm is limited to
    /// focus-triggered sessions.
    active_mode: Option<DictationMode>,
    /// A `StartDictation` request was sent but the daemon has not confirmed it
    /// with `StateChanged(Listening)` yet. A terminal state arriving in this
    /// window was queued before the request and must not disarm the session.
    awaiting_start: bool,
    enabled_for: Option<String>,
    focused: Option<FocusTarget>,
    contexts: HashMap<String, ContextState>,
    /// Last `ContentType` received on each engine object. IBus caches the
    /// property on the engine proxy and skips `Properties.Set` when the next
    /// context has the same value, so a context that never reported a value
    /// must inherit this one instead of defaulting to `FREE_FORM`.
    engine_content_types: HashMap<String, (u32, u32)>,
    engine_content_type_capacity_exceeded: bool,
    focus_epoch: u64,
    start_token: u64,
    pending: Option<PendingStart>,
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
            rearm_after_idle: false,
            dictation_active: false,
            active_mode: None,
            awaiting_start: false,
            enabled_for: None,
            focused: None,
            contexts: HashMap::new(),
            engine_content_types: HashMap::new(),
            engine_content_type_capacity_exceeded: false,
            focus_epoch: 0,
            start_token: 0,
            pending: None,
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

    pub fn policy(&self) -> ImePolicy {
        self.policy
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

    /// Clear preedit without committing (focus loss, reset, disable).
    pub fn reset_preedit(&mut self) -> Vec<Effect> {
        if self.preedit.is_empty() {
            return Vec::new();
        }
        self.preedit.clear();
        vec![Effect::HidePreedit]
    }

    /// Start a new focus flow for an id-less `FocusIn`. The synthetic context
    /// is upgraded in place if the daemon later confirms `FocusId`.
    pub fn focus_in(&mut self, engine: &str) -> EngineOutcome {
        let context = format!("{SYNTHETIC_CONTEXT_PREFIX}{engine}");
        self.begin_focus(engine, context, true)
    }

    /// Start or upgrade a focus flow for a `FocusInId` context.
    pub fn focus_in_id(&mut self, engine: &str, context: &str) -> EngineOutcome {
        if let Some(focused) = self.focused.as_ref()
            && focused.engine == engine
        {
            if focused.synthetic && !context.starts_with(SYNTHETIC_CONTEXT_PREFIX) {
                return self.upgrade_focus(engine, context);
            }
            if !focused.synthetic && focused.context == context {
                // Duplicate FocusInId for the same input context.
                return EngineOutcome::default();
            }
        }
        // A different context is a new focus even when the global engine
        // object is shared. Treating it as a duplicate would attribute the
        // next `ContentType` to the previous (possibly password) context.
        self.begin_focus(engine, context.to_string(), false)
    }

    fn begin_focus(&mut self, engine: &str, context: String, synthetic: bool) -> EngineOutcome {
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
        // number, never field content. W-038 evidence counts these lines to
        // prove that a continuous re-arm needed no new focus.
        tracing::info!(
            context_chars = context.chars().count(),
            synthetic,
            "ime focus in"
        );
        let cancelled_target = self
            .dictation_active
            .then(|| self.active_engine.clone())
            .flatten();
        let had_preedit = !self.preedit.is_empty();
        if self.dictation_active {
            outcome.request = Some(Request::Cancel);
            self.dictation_active = false;
            self.active_mode = None;
            self.preedit.clear();
            self.active_engine = None;
            self.active_context = None;
        }
        self.pending = None;
        self.rearm_after_idle = false;
        self.focus_epoch = self.focus_epoch.wrapping_add(1);
        self.start_token = self.start_token.wrapping_add(1);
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
        });
        let _ = self.context_mut(&context);
        self.pending = Some(PendingStart {
            engine: engine.to_string(),
            context,
            token: self.start_token,
            resolved: None,
            grace_elapsed: false,
        });
        outcome.resolve_after = Some(self.start_token);
        outcome
    }

    fn upgrade_focus(&mut self, engine: &str, context: &str) -> EngineOutcome {
        let Some(focused) = self.focused.as_mut() else {
            return EngineOutcome::default();
        };
        if focused.engine != engine || !focused.synthetic {
            return EngineOutcome::default();
        }
        let old_context = std::mem::replace(&mut focused.context, context.to_string());
        focused.synthetic = false;

        if let Some(old) = self.contexts.remove(&old_context) {
            if old.seen {
                self.contexts.insert(context.to_string(), old);
            } else {
                let _ = self.context_mut(context);
            }
        } else {
            let _ = self.context_mut(context);
        }

        if let Some(pending) = self.pending.as_mut()
            && pending.engine == engine
            && pending.context == old_context
        {
            pending.context = context.to_string();
        }
        if self.active_engine.as_deref() == Some(engine)
            && self.active_context.as_deref() == Some(old_context.as_str())
        {
            self.active_context = Some(context.to_string());
        }
        EngineOutcome::default()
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

    pub fn reset(&mut self, engine: &str) -> EngineOutcome {
        self.invalidate_focus(Some(engine), None)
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
        let pending_matches = self.pending.as_ref().is_some_and(|pending| {
            engine.is_none_or(|engine| pending.engine == engine)
                && signal_matches_context(
                    Some(&pending.context),
                    pending.context.starts_with(SYNTHETIC_CONTEXT_PREFIX),
                    context,
                )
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
        if !(focus_matches || pending_matches || active_matches) {
            return EngineOutcome::default();
        }

        let target = if active_matches {
            self.active_engine.clone()
        } else {
            None
        };
        let had_preedit = !self.preedit.is_empty();
        self.focus_epoch = self.focus_epoch.wrapping_add(1);
        self.start_token = self.start_token.wrapping_add(1);
        if focus_matches {
            self.focused = None;
        }
        if focus_matches || pending_matches {
            self.pending = None;
        }

        let mut outcome = EngineOutcome::default();
        if active_matches {
            self.dictation_active = false;
            self.active_mode = None;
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
        self.rearm_after_idle = false;
        outcome
    }

    pub fn enable(&mut self, engine: &str) -> EngineOutcome {
        self.enabled_for = Some(engine.to_string());
        self.maybe_start(engine)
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
        let allowed = self.policy.content_type_allowed(purpose, hints);

        let pending_matches = self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.engine == engine && pending.context == context);
        if pending_matches {
            if allowed {
                if let Some(pending) = self.pending.as_mut() {
                    pending.resolved = Some(true);
                }
                return self.maybe_start(engine);
            }
            // IBus replays the engine proxy's cached ContentType while the
            // focus moves off a password field, so a disallowed value can
            // belong to the previous context. Keep the pending start for the
            // grace timer, which re-reads the cache and fails closed unless a
            // fresh allowed value arrives. A field that was already allowed
            // and then turns excluded must still revoke the start.
            let was_allowed = self
                .pending
                .as_ref()
                .is_some_and(|pending| pending.resolved == Some(true));
            if was_allowed {
                self.pending = None;
            }
            return EngineOutcome::default();
        }

        if !allowed && self.dictation_active {
            let active_matches = self.active_engine.as_deref() == Some(engine)
                && self.active_context.as_deref() == Some(context.as_str());
            if active_matches {
                let target = self.active_engine.clone();
                let had_preedit = !self.preedit.is_empty();
                self.dictation_active = false;
                self.active_mode = None;
                self.preedit.clear();
                self.active_engine = None;
                self.active_context = None;
                self.awaiting_start = false;
                self.rearm_after_idle = false;
                self.focus_epoch = self.focus_epoch.wrapping_add(1);
                self.start_token = self.start_token.wrapping_add(1);
                self.pending = None;
                let mut outcome = EngineOutcome::request(Request::Cancel);
                if had_preedit {
                    outcome.effects.push(EngineEffect::targeted(
                        target,
                        self.focus_epoch,
                        Effect::HidePreedit,
                    ));
                }
                return outcome;
            }
        }
        EngineOutcome::default()
    }

    /// Called after the `ContentType` grace period. A stale token (focus moved
    /// or cancelled) is ignored.
    pub fn resolve_focus_start(&mut self, engine: &str, token: u64) -> EngineOutcome {
        let Some(pending) = self.pending.as_ref() else {
            return EngineOutcome::default();
        };
        if pending.engine != engine || pending.token != token {
            return EngineOutcome::default();
        }
        let context = pending.context.clone();
        let allowed = pending
            .resolved
            .unwrap_or_else(|| self.context_allowed(engine, &context));
        let Some(pending) = self.pending.as_mut() else {
            return EngineOutcome::default();
        };
        if pending.engine != engine || pending.token != token {
            return EngineOutcome::default();
        }
        pending.grace_elapsed = true;
        pending.resolved = Some(allowed);
        self.maybe_start(engine)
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
            Some((purpose, hints)) => self.policy.content_type_allowed(purpose, hints),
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

    fn maybe_start(&mut self, engine: &str) -> EngineOutcome {
        let Some(pending) = self.pending.as_ref() else {
            return EngineOutcome::default();
        };
        if pending.engine != engine {
            return EngineOutcome::default();
        }
        let focus_matches = self.focused.as_ref().is_some_and(|focused| {
            focused.engine == pending.engine && focused.context == pending.context
        });
        if !focus_matches {
            self.pending = None;
            return EngineOutcome::default();
        }
        if self.enabled_for.as_deref() != Some(engine) {
            return EngineOutcome::default();
        }
        if pending.resolved.is_none() && !pending.grace_elapsed {
            return EngineOutcome::default();
        }
        let allowed = match pending.resolved {
            Some(allowed) => allowed,
            None => {
                let context = pending.context.clone();
                self.context_allowed(engine, &context)
            }
        };
        if !allowed {
            self.pending = None;
            return EngineOutcome::default();
        }
        if self.dictation_active
            || matches!(
                self.state,
                PipelineState::Listening
                    | PipelineState::Finalizing
                    | PipelineState::Rewriting
                    | PipelineState::Committing
            )
        {
            return EngineOutcome::default();
        }

        let pending = self.pending.take().expect("pending was checked above");
        self.dictation_active = true;
        self.active_mode = Some(DictationMode::Focus);
        self.awaiting_start = true;
        self.preedit.clear();
        self.active_engine = Some(pending.engine);
        self.active_context = Some(pending.context);
        self.active_epoch = self.focus_epoch;
        EngineOutcome::request(Request::StartDictation {
            mode: DictationMode::Focus,
        })
    }

    /// Schedule a fresh start for the focused context after a committed
    /// utterance. The caller invokes this when the daemon reports `Idle`.
    fn rearm_current_focus(&mut self) -> EngineOutcome {
        let Some(focused) = self.focused.clone() else {
            return EngineOutcome::default();
        };
        if self.enabled_for.as_deref() != Some(focused.engine.as_str()) {
            return EngineOutcome::default();
        }
        if !self.context_allowed(&focused.engine, &focused.context) {
            return EngineOutcome::default();
        }
        self.start_token = self.start_token.wrapping_add(1);
        self.pending = Some(PendingStart {
            engine: focused.engine.clone(),
            context: focused.context,
            token: self.start_token,
            resolved: Some(true),
            grace_elapsed: true,
        });
        let outcome = self.maybe_start(&focused.engine);
        if outcome.request.is_some() {
            tracing::info!("ime continuous rearm");
        }
        outcome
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
                if *state == PipelineState::Idle && self.rearm_after_idle {
                    self.rearm_after_idle = false;
                    if self.policy.continuous_dictation {
                        outcome.merge(self.rearm_current_focus());
                    }
                }
                if let Some(engine) = self.focused.as_ref().map(|focused| focused.engine.clone()) {
                    outcome.merge(self.maybe_start(&engine));
                }
            }
            Event::PartialText { text } => {
                // Ignore late partials after cancel/commit/focus loss. A
                // fresh dictation authorizes preedit before the daemon answers.
                if !self.dictation_active || !self.active_matches() {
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
                if can_commit
                    && !text.is_empty()
                    && self.policy.continuous_dictation
                    && self.active_mode == Some(DictationMode::Focus)
                {
                    self.rearm_after_idle = true;
                }
                let target = self.active_engine.clone();
                let epoch = self.active_epoch;
                self.preedit.clear();
                self.dictation_active = false;
                self.active_mode = None;
                self.awaiting_start = false;
                self.active_engine = None;
                self.active_context = None;
                if can_commit && let Some(target) = target {
                    if !text.is_empty() {
                        outcome.effects.push(EngineEffect::targeted(
                            Some(target.clone()),
                            epoch,
                            Effect::CommitText(text.clone()),
                        ));
                    }
                    outcome.effects.push(EngineEffect::targeted(
                        Some(target),
                        epoch,
                        Effect::HidePreedit,
                    ));
                }
            }
            Event::Error { message } => {
                let target = self.active_engine.clone();
                let epoch = self.active_epoch;
                let had_preedit = !self.preedit.is_empty();
                self.preedit.clear();
                self.rearm_after_idle = false;
                self.dictation_active = false;
                self.active_mode = None;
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
            }
            Event::PlaybackStateChanged { .. } | Event::ModelProgress { .. } => {}
        }
        outcome
    }

    pub fn effect_is_current(&self, target: Option<&str>, epoch: u64, effect: &Effect) -> bool {
        let Some(target) = target else {
            return true;
        };
        // Hiding a preedit is safe even after the focus is gone or a new
        // focus advanced the epoch: the client would otherwise keep the old
        // preedit frozen. The one unsafe case is a hide addressed to the
        // engine object that owns the newer preedit; only then must the
        // signal wait until that preedit is empty. Hides for another engine
        // object never touch the active preedit. Text effects still never
        // outlive their focus.
        if matches!(effect, Effect::HidePreedit) {
            let targets_active_engine = self.active_engine.as_deref() == Some(target);
            return !targets_active_engine || self.preedit.is_empty();
        }
        if self.focus_epoch != epoch {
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
        let had_preedit = !self.preedit.is_empty();
        self.preedit.clear();
        self.dictation_active = false;
        self.awaiting_start = false;
        self.rearm_after_idle = false;
        self.active_engine = None;
        self.active_context = None;
        let mut effects = Vec::new();
        if had_preedit {
            effects.push(EngineEffect::targeted(target, epoch, Effect::HidePreedit));
        }
        effects.push(EngineEffect::notification(message));
        effects
    }

    /// Translate a key action into an IPC request plus preedit effects.
    pub fn apply_action(&mut self, action: ImeAction) -> ActionOutcome {
        match action {
            ImeAction::ToggleDictation => match self.state {
                PipelineState::Idle | PipelineState::Error | PipelineState::Speaking => {
                    let Some(focused) = self.focused.clone() else {
                        return ActionOutcome::ignored();
                    };
                    self.dictation_active = true;
                    self.active_mode = Some(DictationMode::Toggle);
                    self.awaiting_start = true;
                    self.preedit.clear();
                    self.active_engine = Some(focused.engine);
                    self.active_context = Some(focused.context);
                    self.active_epoch = self.focus_epoch;
                    ActionOutcome {
                        effects: Vec::new(),
                        request: Some(Request::StartDictation {
                            mode: DictationMode::Toggle,
                        }),
                        handled: true,
                    }
                }
                PipelineState::Listening => ActionOutcome {
                    effects: Vec::new(),
                    request: Some(Request::StopDictation),
                    handled: true,
                },
                // A second toggle while the transcript is being finalized is
                // ignored: cancelling here would drop an almost-ready result.
                PipelineState::Finalizing
                | PipelineState::Rewriting
                | PipelineState::Committing => ActionOutcome::consumed(),
            },
            ImeAction::Cancel => {
                if !self.is_active() {
                    return ActionOutcome::ignored();
                }
                let target = self.active_engine.clone();
                let epoch = self.active_epoch;
                self.dictation_active = false;
                self.active_mode = None;
                self.awaiting_start = false;
                self.rearm_after_idle = false;
                self.preedit.clear();
                self.active_engine = None;
                self.active_context = None;
                let effects = target
                    .map(|target| {
                        vec![EngineEffect::targeted(
                            Some(target),
                            epoch,
                            Effect::HidePreedit,
                        )]
                    })
                    .unwrap_or_default();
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
    const CONTEXT_C: &str = "/org/freedesktop/IBus/InputContext_3";

    fn focused_core(engine: &str, context: &str) -> EngineCore {
        let mut core = EngineCore::new();
        core.enable(engine);
        core.focus_in_id(engine, context);
        core
    }

    fn started_core() -> EngineCore {
        started_core_with_policy(ImePolicy::default())
    }

    fn started_core_with_policy(policy: ImePolicy) -> EngineCore {
        let mut core = EngineCore::with_policy(policy);
        core.enable(ENGINE);
        core.focus_in_id(ENGINE, CONTEXT_A);
        let outcome = core.set_content_type(ENGINE, None, 0, 0);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
        core.set_state(PipelineState::Listening);
        core
    }

    fn token(outcome: &EngineOutcome) -> u64 {
        outcome
            .resolve_after
            .expect("focus event must schedule a grace resolution")
    }

    #[test]
    fn engine_identity_is_stable() {
        assert_eq!(ENGINE_NAME, "wrone");
        assert_eq!(ENGINE_LANGUAGE, "zh");
        assert_eq!(ENGINE_RANK, 50);
    }

    #[test]
    fn default_bindings_keep_only_escape() {
        let binding = KeyBinding::default();
        assert_eq!(binding.action, ImeAction::Cancel);
        assert_eq!(binding.accelerator, "Escape");
        let bindings = default_bindings();
        assert_eq!(bindings.len(), 1);
        assert_eq!(bindings[0].action, ImeAction::Cancel);
        assert_eq!(bindings[0].accelerator, "Escape");
    }

    #[test]
    fn maps_only_escape_and_ignores_releases() {
        let ctrl_alt = IBUS_CONTROL_MASK | IBUS_MOD1_MASK;
        assert_eq!(map_key(KEYVAL_ESCAPE, 0), Some(ImeAction::Cancel));
        // ADR-013 removes every dictation chord from the engine.
        assert_eq!(map_key(KEYVAL_SPACE, ctrl_alt), None);
        assert_eq!(map_key(KEYVAL_R_LOWER, ctrl_alt), None);
        assert_eq!(map_key(KEYVAL_R_UPPER, ctrl_alt), None);
        assert_eq!(map_key(KEYVAL_S_LOWER, ctrl_alt), None);
        assert_eq!(map_key(KEYVAL_S_UPPER, ctrl_alt), None);
        assert_eq!(map_key(KEYVAL_ESCAPE, IBUS_RELEASE_MASK), None);
        assert_eq!(map_key(KEYVAL_SPACE, 0), None);
        assert_eq!(map_key(0x0061, ctrl_alt), None);
    }

    #[test]
    fn content_type_filter_matches_adr_013() {
        assert!(content_type_allowed(0, 0));
        assert!(!content_type_allowed(IBUS_INPUT_PURPOSE_PASSWORD, 0));
        assert!(!content_type_allowed(IBUS_INPUT_PURPOSE_PIN, 0));
        assert!(!content_type_allowed(IBUS_INPUT_PURPOSE_TERMINAL, 0));
        assert!(!content_type_allowed(0, IBUS_INPUT_HINT_PRIVATE));
        assert!(!content_type_allowed(0, IBUS_INPUT_HINT_HIDDEN_TEXT));
        assert!(content_type_allowed(0, 1 << 0));
    }

    #[test]
    fn allowed_content_type_starts_focus_dictation() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        let outcome = core.focus_in_id(ENGINE, CONTEXT_A);
        assert!(outcome.request.is_none());
        assert!(outcome.effects.is_empty());
        assert!(!core.is_active());
        let outcome = core.set_content_type(ENGINE, None, 0, 0);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
        assert!(core.is_active());
    }

    #[test]
    fn stale_excluded_content_type_burst_does_not_block_allowed_focus() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        core.focus_in_id(ENGINE, CONTEXT_A);

        // IBus replays the engine proxy's cached ContentType while switching
        // away from a password field: PASSWORD|PRIVATE|HIDDEN_TEXT, then PIN,
        // and only then the fresh FREE_FORM value of the new context.
        let first = core.set_content_type(
            ENGINE,
            None,
            IBUS_INPUT_PURPOSE_PASSWORD,
            IBUS_INPUT_HINT_PRIVATE | IBUS_INPUT_HINT_HIDDEN_TEXT,
        );
        assert!(first.request.is_none());
        let second = core.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PIN, 0);
        assert!(second.request.is_none());

        let outcome = core.set_content_type(ENGINE, None, 0, 0);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            }),
            "a fresh FREE_FORM value must start after a stale excluded burst"
        );
        assert!(core.is_active());
    }

    #[test]
    fn excluded_value_after_an_allow_revokes_the_pending_start() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        // A previous session is still finalizing, so the allow cannot start
        // immediately and the pending entry survives the burst.
        core.set_state(PipelineState::Listening);
        let focus = core.focus_in_id(ENGINE, CONTEXT_A);
        assert!(core.set_content_type(ENGINE, None, 0, 0).request.is_none());
        assert!(
            core.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0)
                .request
                .is_none()
        );
        core.set_state(PipelineState::Idle);
        let resolved = core.resolve_focus_start(ENGINE, token(&focus));
        assert!(
            resolved.request.is_none(),
            "an excluded value seen after an allow must revoke the pending start"
        );
    }

    #[test]
    fn content_type_before_enable_waits_for_enable() {
        let mut core = EngineCore::new();
        core.focus_in_id(ENGINE, CONTEXT_A);
        let outcome = core.set_content_type(ENGINE, None, 0, 0);
        assert!(outcome.request.is_none());
        assert!(!core.is_active());
        let outcome = core.enable(ENGINE);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
    }

    #[test]
    fn enable_alone_never_starts_dictation() {
        let mut core = EngineCore::new();
        let outcome = core.enable(ENGINE);
        assert!(outcome.request.is_none());
        assert!(!core.is_active());
    }

    #[test]
    fn password_pin_terminal_and_private_contexts_never_start() {
        for (purpose, hints) in [
            (IBUS_INPUT_PURPOSE_PASSWORD, 0),
            (IBUS_INPUT_PURPOSE_PIN, 0),
            (IBUS_INPUT_PURPOSE_TERMINAL, 0),
            (0, IBUS_INPUT_HINT_PRIVATE),
            (0, IBUS_INPUT_HINT_HIDDEN_TEXT),
        ] {
            let mut core = EngineCore::new();
            core.enable(ENGINE);
            let focus = core.focus_in_id(ENGINE, CONTEXT_A);
            let outcome = core.set_content_type(ENGINE, None, purpose, hints);
            assert!(outcome.request.is_none(), "purpose={purpose} hints={hints}");
            let resolved = core.resolve_focus_start(ENGINE, token(&focus));
            assert!(
                resolved.request.is_none(),
                "purpose={purpose} hints={hints} started after grace"
            );
            assert!(!core.is_active());
        }
    }

    #[test]
    fn per_context_content_type_cache_is_isolated() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);

        core.focus_in_id(ENGINE, CONTEXT_A);
        assert_eq!(
            core.set_content_type(ENGINE, None, 0, 0).request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
        core.focus_out_id(ENGINE, CONTEXT_A);

        let password_focus = core.focus_in_id(ENGINE, CONTEXT_B);
        core.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0);
        assert!(!core.is_active());
        assert!(
            core.resolve_focus_start(ENGINE, token(&password_focus))
                .request
                .is_none()
        );
        core.focus_out_id(ENGINE, CONTEXT_B);

        // Context A refocuses without a repeated ContentType (client cache).
        let allowed_focus = core.focus_in_id(ENGINE, CONTEXT_A);
        let outcome = core.resolve_focus_start(ENGINE, token(&allowed_focus));
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            }),
            "allowed context must reuse its own cache"
        );

        core.focus_out_id(ENGINE, CONTEXT_A);
        // Context B refocuses without a repeated ContentType.
        let password_focus = core.focus_in_id(ENGINE, CONTEXT_B);
        let outcome = core.resolve_focus_start(ENGINE, token(&password_focus));
        assert!(
            outcome.request.is_none(),
            "password context must not inherit context A's allow decision"
        );
    }

    #[test]
    fn grace_timeout_uses_cached_value_or_free_form() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);

        // Never-seen context: FREE_FORM after grace.
        let focus = core.focus_in_id(ENGINE, CONTEXT_A);
        let outcome = core.resolve_focus_start(ENGINE, token(&focus));
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
        core.focus_out_id(ENGINE, CONTEXT_A);

        // Cached password context: excluded after grace.
        core.focus_in_id(ENGINE, CONTEXT_B);
        core.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0);
        core.focus_out_id(ENGINE, CONTEXT_B);
        let focus = core.focus_in_id(ENGINE, CONTEXT_B);
        let outcome = core.resolve_focus_start(ENGINE, token(&focus));
        assert!(outcome.request.is_none());
    }

    #[test]
    fn unseen_context_inherits_the_engine_last_content_type() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);

        // Context A reports PASSWORD. The daemon caches (8, 0) on the engine
        // proxy and will not send it again for context B when B has the same
        // value.
        core.focus_in_id(ENGINE, CONTEXT_A);
        core.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0);
        core.focus_out_id(ENGINE, CONTEXT_A);

        let password_focus = core.focus_in_id(ENGINE, CONTEXT_B);
        let outcome = core.resolve_focus_start(ENGINE, token(&password_focus));
        assert!(
            outcome.request.is_none(),
            "an unseen context must inherit the engine's last excluded ContentType"
        );
        assert!(!core.is_active());

        // A normal context after a password context starts once the daemon
        // sends its fresh FREE_FORM value.
        core.focus_out_id(ENGINE, CONTEXT_B);
        core.focus_in_id(ENGINE, CONTEXT_C);
        assert_eq!(
            core.set_content_type(ENGINE, None, 0, 0).request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
    }

    #[test]
    fn unseen_context_inherits_an_allowed_engine_content_type() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);

        core.focus_in_id(ENGINE, CONTEXT_A);
        core.set_content_type(ENGINE, None, 0, 0);
        core.focus_out_id(ENGINE, CONTEXT_A);

        let focus = core.focus_in_id(ENGINE, CONTEXT_B);
        assert_eq!(
            core.resolve_focus_start(ENGINE, token(&focus)).request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            }),
            "an unseen context may reuse an allowed engine fallback"
        );
    }

    #[test]
    fn late_exclusion_cancels_the_active_session() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "秘密".into(),
        });
        let outcome = core.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert_eq!(core.preedit(), "");
        assert!(!core.is_active());
        assert_eq!(
            outcome.effects,
            vec![EngineEffect::targeted(
                Some(ENGINE.to_string()),
                core.focus_epoch(),
                Effect::HidePreedit,
            )]
        );

        let late = core.apply_event(&Event::FinalText {
            text: "迟到结果".into(),
            used_llm: false,
        });
        assert!(late.effects.is_empty());
        assert!(late.request.is_none());
    }

    #[test]
    fn stale_grace_token_is_ignored() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        let first = core.focus_in_id(ENGINE, CONTEXT_A);
        let old = token(&first);
        core.focus_out_id(ENGINE, CONTEXT_A);
        core.focus_in_id(ENGINE, CONTEXT_A);
        let outcome = core.resolve_focus_start(ENGINE, old);
        assert!(outcome.request.is_none());
        assert!(!core.is_active());
    }

    #[test]
    fn focus_out_drops_late_final_text_and_rejects_late_listening() {
        let mut core = started_core();
        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(outcome.effects.is_empty());

        let rearm = core.apply_event(&Event::StateChanged {
            state: PipelineState::Listening,
        });
        assert!(rearm.request.is_none());
        assert!(rearm.effects.is_empty());
        assert!(!core.is_active());

        let late = core.apply_event(&Event::FinalText {
            text: "不该提交".into(),
            used_llm: false,
        });
        assert!(late.effects.is_empty(), "late final must not commit");
        assert!(
            !core
                .apply_event(&Event::PartialText {
                    text: "迟到".into()
                })
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::UpdatePreedit { .. }))
        );
    }

    #[test]
    fn disable_and_reset_cancel_and_clear_focus() {
        for close in [
            EngineCore::disable as fn(&mut EngineCore, &str) -> EngineOutcome,
            EngineCore::reset,
        ] {
            let mut core = started_core();
            let outcome = close(&mut core, ENGINE);
            assert_eq!(outcome.request, Some(Request::Cancel));
            assert!(!core.is_active());
            let outcome = core.apply_event(&Event::FinalText {
                text: "迟到".into(),
                used_llm: false,
            });
            assert!(outcome.effects.is_empty());
        }
    }

    #[test]
    fn id_less_focus_in_is_upgraded_in_place() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        let fallback = core.focus_in(ENGINE);
        let outcome = core.set_content_type(ENGINE, None, 0, 0);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
        assert!(core.is_active());
        let epoch = core.focus_epoch();

        let upgrade = core.focus_in_id(ENGINE, CONTEXT_A);
        assert!(upgrade.request.is_none(), "upgrade must not cancel");
        assert!(upgrade.effects.is_empty());
        assert!(core.is_active());
        assert_eq!(core.focus_epoch(), epoch);

        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(!core.is_active());
        // The old fallback token must not restart anything.
        assert!(
            core.resolve_focus_start(ENGINE, token(&fallback))
                .request
                .is_none()
        );
    }

    #[test]
    fn duplicate_focus_events_are_deduplicated() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        let first = core.focus_in_id(ENGINE, CONTEXT_A);
        let epoch = core.focus_epoch();
        let duplicate = core.focus_in_id(ENGINE, CONTEXT_A);
        assert!(duplicate.request.is_none());
        assert!(duplicate.resolve_after.is_none());
        assert_eq!(core.focus_epoch(), epoch);
        assert!(core.set_content_type(ENGINE, None, 0, 0).request.is_some());
        assert_eq!(token(&first), core.focus_epoch().max(1));
    }

    #[test]
    fn focus_in_id_for_a_new_context_is_not_deduped_against_a_password_field() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);

        // B is a password field.
        core.focus_in_id(ENGINE, CONTEXT_B);
        core.set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_PASSWORD, 0);
        assert!(!core.is_active());
        let epoch_b = core.focus_epoch();

        // C gains focus before B's FocusOut arrives. A different context is a
        // new focus, even though both contexts share the global engine object.
        core.focus_in_id(ENGINE, CONTEXT_C);
        assert_ne!(core.focus_epoch(), epoch_b);
        assert!(!core.is_active());
        assert_eq!(
            core.set_content_type(ENGINE, None, 0, 0).request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            }),
            "C's FREE_FORM ContentType must be cached on C, not on B"
        );

        // B's late FocusOut must not cancel C.
        let late = core.focus_out_id(ENGINE, CONTEXT_B);
        assert!(late.request.is_none());
        assert!(late.effects.is_empty());
        assert!(core.is_active());

        // B kept its password decision; C's FREE_FORM did not overwrite it.
        core.focus_out_id(ENGINE, CONTEXT_C);
        core.set_state(PipelineState::Idle);
        let focus_b = core.focus_in_id(ENGINE, CONTEXT_B);
        assert!(
            core.resolve_focus_start(ENGINE, token(&focus_b))
                .request
                .is_none(),
            "password context B must stay excluded"
        );
    }

    #[test]
    fn late_focus_out_for_another_context_keeps_a_pending_start() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        core.focus_in_id(ENGINE, CONTEXT_A);
        core.set_content_type(ENGINE, None, 0, 0);
        core.set_state(PipelineState::Listening);
        core.focus_out_id(ENGINE, CONTEXT_A);
        core.set_state(PipelineState::Idle);

        let focus_b = core.focus_in_id(ENGINE, CONTEXT_B);
        let token_b = token(&focus_b);
        let epoch_b = core.focus_epoch();

        let late = core.focus_out_id(ENGINE, CONTEXT_A);
        assert!(
            late.request.is_none(),
            "a late FocusOut for A must not cancel B"
        );
        assert!(late.effects.is_empty());
        assert_eq!(core.focus_epoch(), epoch_b);

        // B may have sent a duplicate FocusInId while A's FocusOut raced it.
        // That duplicate is still deduped and must not consume B's pending
        // start.
        assert!(core.focus_in_id(ENGINE, CONTEXT_B).resolve_after.is_none());
        assert_eq!(
            core.resolve_focus_start(ENGINE, token_b).request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
    }

    #[test]
    fn late_focus_out_for_another_context_keeps_an_active_session() {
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
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert_eq!(core.preedit(), "");
        let hide = outcome
            .effects
            .iter()
            .find(|effect| matches!(effect.effect, Effect::HidePreedit))
            .expect("focus loss must hide the client-visible preedit");
        assert_eq!(hide.target.as_deref(), Some(ENGINE));
        assert_eq!(hide.epoch, core.focus_epoch());
    }

    #[test]
    fn focus_out_id_closes_an_unupgraded_synthetic_focus() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        core.focus_in(ENGINE);
        assert_eq!(
            core.set_content_type(ENGINE, None, 0, 0).request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });

        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(!core.is_active());
        assert_eq!(core.preedit(), "");
        assert!(
            outcome
                .effects
                .iter()
                .any(|effect| matches!(effect.effect, Effect::HidePreedit))
        );
    }

    #[test]
    fn cross_context_focus_hides_the_old_preedit() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "旧上下文".into(),
        });

        let outcome = core.focus_in_id(ENGINE, CONTEXT_C);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert_eq!(core.preedit(), "");
        let hide = outcome
            .effects
            .iter()
            .find(|effect| matches!(effect.effect, Effect::HidePreedit))
            .expect("moving to another context must hide the old preedit");
        assert_eq!(hide.target.as_deref(), Some(ENGINE));
        assert_eq!(hide.epoch, core.focus_epoch());
    }

    #[test]
    fn focus_during_finalization_waits_for_idle() {
        let mut core = started_core();
        core.focus_out_id(ENGINE, CONTEXT_A);
        let focus = core.focus_in_id(ENGINE, CONTEXT_B);
        core.set_content_type(ENGINE, None, 0, 0);
        core.set_state(PipelineState::Finalizing);
        let outcome = core.resolve_focus_start(ENGINE, token(&focus));
        assert!(outcome.request.is_none(), "must not race finalization");

        let outcome = core.apply_event(&Event::StateChanged {
            state: PipelineState::Idle,
        });
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            }),
            "still-focused pending dictation must start after Idle"
        );
    }

    #[test]
    fn stale_effects_are_not_current() {
        let core = started_core();
        let epoch = core.focus_epoch();
        let text = Effect::CommitText("你好".into());
        assert!(core.effect_is_current(Some(ENGINE), epoch, &text));
        assert!(!core.effect_is_current(Some(ENGINE_B), epoch, &text));

        let mut core = core;
        core.focus_out_id(ENGINE, CONTEXT_A);
        assert!(!core.effect_is_current(Some(ENGINE), epoch, &text));
        assert!(core.effect_is_current(None, 0, &text));
    }

    #[test]
    fn hide_preedit_survives_focus_loss_but_text_effects_do_not() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        let hide = outcome
            .effects
            .iter()
            .find(|effect| matches!(effect.effect, Effect::HidePreedit))
            .expect("focus loss must hide preedit");
        assert!(
            core.effect_is_current(hide.target.as_deref(), hide.epoch, &hide.effect),
            "the hide generated by focus loss must be emitted"
        );
        assert!(
            !core.effect_is_current(Some(ENGINE), hide.epoch, &Effect::CommitText("迟到".into())),
            "commit text may never outlive its focus"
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

        // A focus in another context advances the epoch before the service
        // task drains the queued hide. The old client must still be cleared.
        core.set_state(PipelineState::Idle);
        core.focus_in_id(ENGINE, CONTEXT_B);
        assert!(
            core.effect_is_current(hide.target.as_deref(), hide.epoch, &hide.effect),
            "a focus-loss hide may outlive the epoch that generated it"
        );
    }

    #[test]
    fn focus_loss_hide_for_another_engine_survives_new_preedit() {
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
        core.focus_in_id(ENGINE_B, CONTEXT_B);
        core.set_content_type(ENGINE_B, None, 0, 0);
        let start = core.enable(ENGINE_B);
        assert!(start.request.is_some());
        core.set_state(PipelineState::Listening);
        core.apply_event(&Event::PartialText {
            text: "新引擎".into(),
        });

        assert!(
            core.effect_is_current(hide.target.as_deref(), hide.epoch, &hide.effect),
            "a hide for the old engine object cannot clear the new engine's preedit"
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
        core.focus_in_id(ENGINE, CONTEXT_B);
        let start = core.set_content_type(ENGINE, None, 0, 0);
        assert!(start.request.is_some());
        core.set_state(PipelineState::Listening);
        core.apply_event(&Event::PartialText {
            text: "新上下文".into(),
        });

        assert!(
            !core.effect_is_current(hide.target.as_deref(), hide.epoch, &hide.effect),
            "a stale hide must never clear the new context's preedit"
        );
    }

    #[test]
    fn stale_effect_is_dropped_when_the_same_engine_refocuses() {
        let mut core = started_core();
        let old_epoch = core.focus_epoch();

        assert_eq!(
            core.focus_out_id(ENGINE, CONTEXT_A).request,
            Some(Request::Cancel)
        );
        core.set_state(PipelineState::Idle);
        let outcome = core.focus_in_id(ENGINE, CONTEXT_B);
        assert_eq!(outcome.request, None);
        let outcome = core.set_content_type(ENGINE, None, 0, 0);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );

        assert_ne!(core.focus_epoch(), old_epoch);
        assert!(
            !core.effect_is_current(
                Some(ENGINE),
                old_epoch,
                &Effect::CommitText("旧上下文".into())
            ),
            "an effect from the previous context must not pass on the same engine"
        );
        assert!(core.effect_is_current(
            Some(ENGINE),
            core.focus_epoch(),
            &Effect::CommitText("新上下文".into())
        ));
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
    fn final_text_commits_then_clears_preedit() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        let outcome = core.apply_event(&Event::FinalText {
            text: "你好，世界。".into(),
            used_llm: true,
        });
        assert_eq!(core.preedit(), "");
        assert!(!core.is_active());
        assert_eq!(
            outcome.effects,
            vec![
                EngineEffect::targeted(
                    Some(ENGINE.to_string()),
                    core.focus_epoch(),
                    Effect::CommitText("你好，世界。".into()),
                ),
                EngineEffect::targeted(
                    Some(ENGINE.to_string()),
                    core.focus_epoch(),
                    Effect::HidePreedit,
                ),
            ]
        );
    }

    #[test]
    fn committed_sentence_rearms_dictation_in_the_same_focus() {
        let mut core = started_core();
        let outcome = core.apply_event(&Event::FinalText {
            text: "第一句。".into(),
            used_llm: false,
        });
        assert!(matches!(
            outcome.effects.first(),
            Some(EngineEffect {
                effect: Effect::CommitText(_),
                ..
            })
        ));
        assert!(!core.is_active());

        let outcome = core.apply_event(&Event::StateChanged {
            state: PipelineState::Idle,
        });
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
        assert!(core.is_active());
        assert!(core.policy().continuous_dictation);

        // The re-armed session commits a second sentence as well.
        core.set_state(PipelineState::Listening);
        let outcome = core.apply_event(&Event::FinalText {
            text: "第二句。".into(),
            used_llm: false,
        });
        assert!(outcome.effects.iter().any(|effect| matches!(
            &effect.effect,
            Effect::CommitText(text) if text == "第二句。"
        )));
    }

    #[test]
    fn continuous_dictation_can_be_disabled() {
        let mut core = started_core_with_policy(ImePolicy {
            continuous_dictation: false,
            allow_terminal: false,
        });
        core.apply_event(&Event::FinalText {
            text: "只此一句。".into(),
            used_llm: false,
        });
        let outcome = core.apply_event(&Event::StateChanged {
            state: PipelineState::Idle,
        });
        assert_eq!(outcome.request, None);
        assert!(!core.is_active());
    }

    #[test]
    fn empty_final_text_does_not_rearm() {
        let mut core = started_core();
        core.apply_event(&Event::FinalText {
            text: String::new(),
            used_llm: false,
        });
        let outcome = core.apply_event(&Event::StateChanged {
            state: PipelineState::Idle,
        });
        assert_eq!(outcome.request, None);
        assert!(!core.is_active());
    }

    #[test]
    fn focus_loss_cancels_a_pending_rearm() {
        let mut core = started_core();
        core.apply_event(&Event::FinalText {
            text: "你好。".into(),
            used_llm: false,
        });
        let outcome = core.focus_out_id(ENGINE, CONTEXT_A);
        assert_eq!(outcome.request, None);
        let outcome = core.apply_event(&Event::StateChanged {
            state: PipelineState::Idle,
        });
        assert_eq!(outcome.request, None);
        assert!(!core.is_active());
    }

    #[test]
    fn manual_toggle_does_not_rearm_after_commit() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        core.focus_in_id(ENGINE, CONTEXT_A);
        let started = core.apply_action(ImeAction::ToggleDictation);
        assert_eq!(
            started.request,
            Some(Request::StartDictation {
                mode: DictationMode::Toggle
            })
        );
        core.set_state(PipelineState::Listening);
        core.apply_event(&Event::FinalText {
            text: "手动。".into(),
            used_llm: false,
        });
        let outcome = core.apply_event(&Event::StateChanged {
            state: PipelineState::Idle,
        });
        assert_eq!(outcome.request, None);
        assert!(!core.is_active());
    }

    #[test]
    fn terminal_dictation_requires_the_explicit_policy() {
        let mut denied = EngineCore::new();
        denied.enable(ENGINE);
        denied.focus_in_id(ENGINE, CONTEXT_A);
        assert!(
            denied
                .set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_TERMINAL, 0)
                .request
                .is_none()
        );

        let mut allowed = EngineCore::with_policy(ImePolicy {
            continuous_dictation: true,
            allow_terminal: true,
        });
        allowed.enable(ENGINE);
        allowed.focus_in_id(ENGINE, CONTEXT_A);
        assert_eq!(
            allowed
                .set_content_type(ENGINE, None, IBUS_INPUT_PURPOSE_TERMINAL, 0)
                .request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
    }

    #[test]
    fn terminal_policy_still_excludes_password_and_hidden_fields() {
        let mut core = EngineCore::with_policy(ImePolicy {
            continuous_dictation: true,
            allow_terminal: true,
        });
        for (purpose, hints) in [
            (IBUS_INPUT_PURPOSE_PASSWORD, 0),
            (IBUS_INPUT_PURPOSE_PIN, 0),
            (IBUS_INPUT_PURPOSE_TERMINAL, IBUS_INPUT_HINT_PRIVATE),
            (IBUS_INPUT_PURPOSE_TERMINAL, IBUS_INPUT_HINT_HIDDEN_TEXT),
        ] {
            core.enable(ENGINE);
            core.focus_in_id(ENGINE, CONTEXT_A);
            let outcome = core.set_content_type(ENGINE, None, purpose, hints);
            assert!(outcome.request.is_none(), "purpose={purpose} hints={hints}");
            core.focus_out_id(ENGINE, CONTEXT_A);
        }
    }

    #[test]
    fn rearm_is_not_started_while_the_daemon_is_not_idle() {
        let mut core = started_core();
        core.apply_event(&Event::FinalText {
            text: "你好。".into(),
            used_llm: false,
        });
        // A stale `Committing` broadcast after FinalText must not open the mic;
        // only `Idle` re-arms.
        let outcome = core.apply_event(&Event::StateChanged {
            state: PipelineState::Committing,
        });
        assert_eq!(outcome.request, None);
        assert!(!core.is_active());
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
        assert_eq!(
            outcome.effects,
            vec![EngineEffect::targeted(
                Some(ENGINE.to_string()),
                core.focus_epoch(),
                Effect::HidePreedit,
            )]
        );

        let late = core.apply_event(&Event::FinalText {
            text: "迟到结果".into(),
            used_llm: false,
        });
        assert!(late.effects.is_empty());
    }

    #[test]
    fn partial_after_cancel_is_ignored() {
        let mut core = started_core();
        core.apply_action(ImeAction::Cancel);
        let outcome = core.apply_event(&Event::PartialText {
            text: "迟到".into(),
        });
        assert!(outcome.effects.is_empty());
        assert_eq!(core.preedit(), "");
    }

    #[test]
    fn escape_is_only_consumed_while_active() {
        let mut core = EngineCore::new();
        assert!(!core.apply_action(ImeAction::Cancel).handled);

        let mut core = started_core();
        let outcome = core.apply_action(ImeAction::Cancel);
        assert!(outcome.handled);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(core.apply_action(ImeAction::Cancel).request.is_none());
    }

    #[test]
    fn toggle_starts_and_stops_dictation() {
        let mut core = focused_core(ENGINE, CONTEXT_A);
        let outcome = core.apply_action(ImeAction::ToggleDictation);
        assert_eq!(
            outcome.request,
            Some(Request::StartDictation {
                mode: DictationMode::Toggle
            })
        );
        assert!(core.is_active());

        core.set_state(PipelineState::Listening);
        let outcome = core.apply_action(ImeAction::ToggleDictation);
        assert_eq!(outcome.request, Some(Request::StopDictation));
    }

    #[test]
    fn toggle_without_focus_is_ignored() {
        let mut core = EngineCore::new();
        let outcome = core.apply_action(ImeAction::ToggleDictation);
        assert!(!outcome.handled);
        assert!(outcome.request.is_none());
    }

    #[test]
    fn toggle_is_ignored_while_finalizing() {
        let mut core = EngineCore::new();
        core.set_state(PipelineState::Finalizing);
        let outcome = core.apply_action(ImeAction::ToggleDictation);
        assert!(outcome.handled);
        assert!(outcome.request.is_none());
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
    fn error_notifies_and_clears_preedit() {
        let mut core = started_core();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        let outcome = core.apply_event(&Event::Error {
            message: "daemon unavailable".into(),
        });
        assert_eq!(
            outcome.effects,
            vec![
                EngineEffect::targeted(
                    Some(ENGINE.to_string()),
                    core.focus_epoch(),
                    Effect::HidePreedit,
                ),
                EngineEffect::notification("daemon unavailable"),
            ]
        );
        assert_eq!(core.preedit(), "");
        assert!(!core.is_active());
    }

    #[test]
    fn focus_in_then_daemon_error_recovers_for_the_next_focus() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        core.focus_in_id(ENGINE, CONTEXT_A);
        let start = core.set_content_type(ENGINE, None, 0, 0);
        assert_eq!(
            start.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
        core.set_state(PipelineState::Listening);

        let effects = core.daemon_error("daemon unavailable");
        assert!(matches!(
            effects.last().map(|effect| &effect.effect),
            Some(Effect::Notify(message)) if message == "daemon unavailable"
        ));
        assert!(!core.is_active());
        assert_eq!(core.state(), PipelineState::Listening);
        assert_eq!(core.preedit(), "");

        // The failed focus must not wedge the engine: once the recovered
        // daemon reports Idle, a new focus context starts dictation again.
        core.set_state(PipelineState::Idle);
        core.focus_in_id(ENGINE, CONTEXT_B);
        let retry = core.set_content_type(ENGINE, None, 0, 0);
        assert_eq!(
            retry.request,
            Some(Request::StartDictation {
                mode: DictationMode::Focus
            })
        );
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
    fn context_capacity_fails_closed() {
        let mut core = EngineCore::new();
        core.enable(ENGINE);
        for index in 0..=MAX_CONTEXTS {
            let context = format!("/org/freedesktop/IBus/InputContext_cap_{index}");
            let focus = core.focus_in_id(ENGINE, &context);
            let started = core.set_content_type(ENGINE, None, 0, 0);
            let resolved = core.resolve_focus_start(ENGINE, token(&focus));
            if index < MAX_CONTEXTS {
                assert_eq!(
                    started.request,
                    Some(Request::StartDictation {
                        mode: DictationMode::Focus
                    }),
                    "context {index} should start"
                );
                assert!(resolved.request.is_none());
                core.focus_out_id(ENGINE, &context);
            } else {
                assert!(
                    started.request.is_none() && resolved.request.is_none(),
                    "overflow context must fail closed"
                );
            }
        }
        assert!(core.context_capacity_exceeded());
    }
}
