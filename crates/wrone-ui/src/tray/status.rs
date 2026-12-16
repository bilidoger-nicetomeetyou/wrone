//! Status mapping for the tray indicator (W-017).
//!
//! The daemon has seven pipeline states; the tray maps each one to a stable
//! icon, label and StatusNotifierItem status. Keeping this pure makes the
//! mapping testable without a session bus or a running daemon.

use wrone_foundation::contracts::PipelineState;
use wrone_foundation::i18n::{gettext, gettext_args};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayStatus {
    Idle,
    Listening,
    Finalizing,
    Rewriting,
    Committing,
    Speaking,
    Error,
}

impl TrayStatus {
    pub const ALL: [Self; 7] = [
        Self::Idle,
        Self::Listening,
        Self::Finalizing,
        Self::Rewriting,
        Self::Committing,
        Self::Speaking,
        Self::Error,
    ];

    pub fn from_pipeline(state: PipelineState) -> Self {
        match state {
            PipelineState::Idle => Self::Idle,
            PipelineState::Listening => Self::Listening,
            PipelineState::Finalizing => Self::Finalizing,
            PipelineState::Rewriting => Self::Rewriting,
            PipelineState::Committing => Self::Committing,
            PipelineState::Speaking => Self::Speaking,
            PipelineState::Error => Self::Error,
        }
    }

    /// Stable English label for structured logs. Visible labels use
    /// [`Self::localized_label`].
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Listening => "Listening",
            Self::Finalizing => "Finalizing",
            Self::Rewriting => "Rewriting",
            Self::Committing => "Committing",
            Self::Speaking => "Speaking",
            Self::Error => "Error",
        }
    }

    pub fn localized_label(self) -> String {
        match self {
            Self::Idle => gettext("Idle"),
            Self::Listening => gettext("Listening"),
            Self::Finalizing => gettext("Finalizing"),
            Self::Rewriting => gettext("Rewriting"),
            Self::Committing => gettext("Committing"),
            Self::Speaking => gettext("Speaking"),
            Self::Error => gettext("Error"),
        }
    }

    /// A themed icon that exists in the Yaru/Adwaita icon sets shipped by
    /// Ubuntu, so the indicator remains visible without custom assets.
    pub fn icon_name(self) -> &'static str {
        match self {
            Self::Idle => "audio-input-microphone-symbolic",
            Self::Listening => "media-record-symbolic",
            Self::Finalizing => "content-loading-symbolic",
            Self::Rewriting => "view-refresh-symbolic",
            Self::Committing => "document-send-symbolic",
            Self::Speaking => "audio-volume-high-symbolic",
            Self::Error => "dialog-error-symbolic",
        }
    }

    /// StatusNotifierItem only defines Passive, Active and NeedsAttention.
    pub fn sni_status(self) -> &'static str {
        match self {
            Self::Error => "NeedsAttention",
            _ => "Active",
        }
    }

    pub fn tooltip(self) -> String {
        let status = self.localized_label();
        gettext_args("Wrone — {status}", &[("status", &status)])
    }

    pub fn is_busy(self) -> bool {
        !matches!(self, Self::Idle | Self::Error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pipeline_state_has_a_distinct_visual_status() {
        let states = [
            PipelineState::Idle,
            PipelineState::Listening,
            PipelineState::Finalizing,
            PipelineState::Rewriting,
            PipelineState::Committing,
            PipelineState::Speaking,
            PipelineState::Error,
        ];
        let mapped: Vec<TrayStatus> = states.into_iter().map(TrayStatus::from_pipeline).collect();
        assert_eq!(mapped, TrayStatus::ALL);

        let icons: std::collections::HashSet<&str> =
            mapped.iter().map(|status| status.icon_name()).collect();
        assert_eq!(icons.len(), TrayStatus::ALL.len());

        let labels: std::collections::HashSet<&str> =
            mapped.iter().map(|status| status.label()).collect();
        assert_eq!(labels.len(), TrayStatus::ALL.len());
    }

    #[test]
    fn only_error_needs_attention() {
        for status in TrayStatus::ALL {
            assert_eq!(
                status.sni_status() == "NeedsAttention",
                status == TrayStatus::Error,
                "{status:?}"
            );
        }
    }

    #[test]
    fn busy_states_exclude_idle_and_error() {
        for status in TrayStatus::ALL {
            assert_eq!(
                status.is_busy(),
                !matches!(status, TrayStatus::Idle | TrayStatus::Error),
                "{status:?}"
            );
        }
    }
}
