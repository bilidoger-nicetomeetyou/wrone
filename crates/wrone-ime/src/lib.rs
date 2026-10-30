#![forbid(unsafe_code)]

//! IBus engine boundary.
//!
//! The engine is deliberately thin: it translates key events to daemon
//! commands, mirrors preedit text and commits final text. It never loads ASR,
//! LLM or TTS libraries and never blocks the D-Bus callback (F-04).

pub const ENGINE_NAME: &str = "wrone";
pub const ENGINE_LANGUAGE: &str = "zh";
pub const ENGINE_RANK: u32 = 50;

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
/// codes in W-004/W-005.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_identity_is_stable() {
        assert_eq!(ENGINE_NAME, "wrone");
        assert_eq!(ENGINE_LANGUAGE, "zh");
    }

    #[test]
    fn default_binding_is_toggle() {
        let binding = KeyBinding::default();
        assert_eq!(binding.action, ImeAction::ToggleDictation);
        assert!(binding.accelerator.contains("Space"));
    }
}
