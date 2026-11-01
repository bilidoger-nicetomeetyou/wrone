#![forbid(unsafe_code)]

//! IBus engine boundary.
//!
//! The engine is deliberately thin: it translates key events to daemon
//! commands, mirrors preedit text and commits final text. It never loads ASR,
//! LLM or TTS libraries and never blocks the D-Bus callback (F-04).

use wrone_foundation::contracts::PipelineState;
use wrone_foundation::ipc::{DictationMode, Event, Request, SpeakSource};

pub const ENGINE_NAME: &str = "wrone";
pub const ENGINE_LANGUAGE: &str = "zh";
pub const ENGINE_RANK: u32 = 50;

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
            action: ImeAction::ToggleDictation,
            accelerator: "Ctrl+Alt+Space".to_string(),
        }
    }
}

/// Default engine-local bindings. The portal registers the same accelerators
/// globally (W-003); the engine copy keeps dictation usable when the portal is
/// unavailable and the engine has focus.
pub fn default_bindings() -> [KeyBinding; 4] {
    [
        KeyBinding {
            action: ImeAction::ToggleDictation,
            accelerator: "Ctrl+Alt+Space".to_string(),
        },
        KeyBinding {
            action: ImeAction::Cancel,
            accelerator: "Escape".to_string(),
        },
        KeyBinding {
            action: ImeAction::SpeakSelection,
            accelerator: "Ctrl+Alt+R".to_string(),
        },
        KeyBinding {
            action: ImeAction::StopSpeaking,
            accelerator: "Ctrl+Alt+S".to_string(),
        },
    ]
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

    let ctrl = state & IBUS_CONTROL_MASK != 0;
    let alt = state & IBUS_MOD1_MASK != 0;
    let chord = ctrl && alt;

    match keyval {
        KEYVAL_SPACE if chord => Some(ImeAction::ToggleDictation),
        KEYVAL_R_LOWER | KEYVAL_R_UPPER if chord => Some(ImeAction::SpeakSelection),
        KEYVAL_S_LOWER | KEYVAL_S_UPPER if chord => Some(ImeAction::StopSpeaking),
        KEYVAL_ESCAPE => Some(ImeAction::Cancel),
        _ => None,
    }
}

/// Side effects the D-Bus layer must perform, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    UpdatePreedit { text: String, cursor: u32 },
    HidePreedit,
    CommitText(String),
    Notify(String),
}

/// Outcome of a key action: optional IPC request plus immediate preedit
/// effects. Requests are sent from the IPC thread, never on the D-Bus callback.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionOutcome {
    pub effects: Vec<Effect>,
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

/// Pure engine state machine. All methods are cheap: the D-Bus layer holds a
/// short-lived `std::sync::Mutex` and never performs I/O here.
#[derive(Debug)]
pub struct EngineCore {
    state: PipelineState,
    preedit: String,
    /// A dictation was started and has not been committed/cancelled yet.
    /// Final text is only committed while this is true.
    dictation_active: bool,
    surrounding_text: String,
    cursor: u32,
    anchor: u32,
}

impl Default for EngineCore {
    fn default() -> Self {
        Self::new()
    }
}

impl EngineCore {
    pub fn new() -> Self {
        Self {
            state: PipelineState::Idle,
            preedit: String::new(),
            dictation_active: false,
            surrounding_text: String::new(),
            cursor: 0,
            anchor: 0,
        }
    }

    pub fn state(&self) -> PipelineState {
        self.state
    }

    pub fn preedit(&self) -> &str {
        &self.preedit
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
        self.dictation_active = matches!(
            state,
            PipelineState::Listening
                | PipelineState::Finalizing
                | PipelineState::Rewriting
                | PipelineState::Committing
        );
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

    /// Apply a daemon event. Returns the signals that must be emitted.
    pub fn apply_event(&mut self, event: &Event) -> Vec<Effect> {
        match event {
            Event::StateChanged { state } => {
                self.set_state(*state);
                Vec::new()
            }
            Event::PartialText { text } => {
                // Ignore late partials after cancel/commit. A fresh dictation
                // sets `dictation_active` before the daemon answers.
                if !self.dictation_active {
                    return Vec::new();
                }
                self.preedit = text.clone();
                vec![Effect::UpdatePreedit {
                    text: text.clone(),
                    cursor: text.chars().count() as u32,
                }]
            }
            Event::FinalText { text, .. } => {
                let should_commit = self.dictation_active || !self.preedit.is_empty();
                self.preedit.clear();
                self.dictation_active = false;
                if should_commit && !text.is_empty() {
                    vec![Effect::CommitText(text.clone()), Effect::HidePreedit]
                } else {
                    vec![Effect::HidePreedit]
                }
            }
            Event::Error { message } => {
                self.preedit.clear();
                self.dictation_active = false;
                vec![Effect::HidePreedit, Effect::Notify(message.clone())]
            }
            Event::PlaybackStateChanged { .. } | Event::ModelProgress { .. } => Vec::new(),
        }
    }

    /// Report an IPC failure (daemon down, rejected request). This never
    /// fakes a state transition; the next `StateChanged` event remains the
    /// single source of truth.
    pub fn daemon_error(&mut self, message: impl Into<String>) -> Vec<Effect> {
        self.preedit.clear();
        self.dictation_active = false;
        vec![Effect::HidePreedit, Effect::Notify(message.into())]
    }

    /// Translate a key action into an IPC request plus preedit effects.
    pub fn apply_action(&mut self, action: ImeAction) -> ActionOutcome {
        match action {
            ImeAction::ToggleDictation => match self.state {
                PipelineState::Idle | PipelineState::Error | PipelineState::Speaking => {
                    self.dictation_active = true;
                    self.preedit.clear();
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
                self.dictation_active = false;
                self.preedit.clear();
                ActionOutcome {
                    effects: vec![Effect::HidePreedit],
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

    fn core_listening() -> EngineCore {
        let mut core = EngineCore::new();
        core.apply_action(ImeAction::ToggleDictation);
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
    fn default_binding_is_toggle() {
        let binding = KeyBinding::default();
        assert_eq!(binding.action, ImeAction::ToggleDictation);
        assert!(binding.accelerator.contains("Space"));
        let actions: Vec<_> = default_bindings().iter().map(|b| b.action).collect();
        assert_eq!(
            actions,
            vec![
                ImeAction::ToggleDictation,
                ImeAction::Cancel,
                ImeAction::SpeakSelection,
                ImeAction::StopSpeaking,
            ]
        );
    }

    #[test]
    fn maps_default_chords_and_ignores_releases() {
        let ctrl_alt = IBUS_CONTROL_MASK | IBUS_MOD1_MASK;
        assert_eq!(
            map_key(KEYVAL_SPACE, ctrl_alt),
            Some(ImeAction::ToggleDictation)
        );
        assert_eq!(
            map_key(KEYVAL_R_LOWER, ctrl_alt),
            Some(ImeAction::SpeakSelection)
        );
        assert_eq!(
            map_key(KEYVAL_R_UPPER, ctrl_alt),
            Some(ImeAction::SpeakSelection)
        );
        assert_eq!(
            map_key(KEYVAL_S_LOWER, ctrl_alt),
            Some(ImeAction::StopSpeaking)
        );
        assert_eq!(map_key(KEYVAL_ESCAPE, 0), Some(ImeAction::Cancel));

        // Releases must reach the application.
        assert_eq!(map_key(KEYVAL_SPACE, ctrl_alt | IBUS_RELEASE_MASK), None);
        // Plain keys are not ours.
        assert_eq!(map_key(KEYVAL_SPACE, 0), None);
        assert_eq!(map_key(KEYVAL_R_LOWER, IBUS_CONTROL_MASK), None);
        assert_eq!(map_key(0x0061, ctrl_alt), None);
    }

    #[test]
    fn partial_text_updates_preedit_with_char_cursor() {
        let mut core = core_listening();
        let effects = core.apply_event(&Event::PartialText {
            text: "你好世界".into(),
        });
        assert_eq!(core.preedit(), "你好世界");
        assert_eq!(
            effects,
            vec![Effect::UpdatePreedit {
                text: "你好世界".into(),
                cursor: 4,
            }]
        );
    }

    #[test]
    fn final_text_commits_then_clears_preedit() {
        let mut core = core_listening();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        let effects = core.apply_event(&Event::FinalText {
            text: "你好，世界。".into(),
            used_llm: true,
        });
        assert_eq!(core.preedit(), "");
        assert!(!core.is_active());
        assert_eq!(
            effects,
            vec![
                Effect::CommitText("你好，世界。".into()),
                Effect::HidePreedit,
            ]
        );
    }

    #[test]
    fn final_text_after_cancel_is_not_committed() {
        let mut core = core_listening();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        let outcome = core.apply_action(ImeAction::Cancel);
        assert!(outcome.handled);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert_eq!(outcome.effects, vec![Effect::HidePreedit]);

        let effects = core.apply_event(&Event::FinalText {
            text: "迟到结果".into(),
            used_llm: false,
        });
        assert_eq!(effects, vec![Effect::HidePreedit]);
    }

    #[test]
    fn partial_after_cancel_is_ignored() {
        let mut core = core_listening();
        core.apply_action(ImeAction::Cancel);
        assert!(
            core.apply_event(&Event::PartialText {
                text: "迟到".into()
            })
            .is_empty()
        );
        assert_eq!(core.preedit(), "");
    }

    #[test]
    fn escape_is_only_consumed_while_active() {
        let mut core = EngineCore::new();
        assert!(!core.apply_action(ImeAction::Cancel).handled);

        let mut core = core_listening();
        let outcome = core.apply_action(ImeAction::Cancel);
        assert!(outcome.handled);
        assert_eq!(outcome.request, Some(Request::Cancel));
        assert!(core.apply_action(ImeAction::Cancel).request.is_none());
    }

    #[test]
    fn toggle_starts_and_stops_dictation() {
        let mut core = EngineCore::new();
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
        let mut core = core_listening();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        let effects = core.apply_event(&Event::Error {
            message: "daemon unavailable".into(),
        });
        assert_eq!(
            effects,
            vec![
                Effect::HidePreedit,
                Effect::Notify("daemon unavailable".into())
            ]
        );
        assert_eq!(core.preedit(), "");
        assert!(!core.is_active());
    }

    #[test]
    fn reset_clears_preedit_without_commit() {
        let mut core = core_listening();
        core.apply_event(&Event::PartialText {
            text: "你好".into(),
        });
        assert_eq!(core.reset_preedit(), vec![Effect::HidePreedit]);
        assert_eq!(core.preedit(), "");
        assert_eq!(core.reset_preedit(), Vec::<Effect>::new());
    }
}
