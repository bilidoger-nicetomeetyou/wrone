//! TTS quality-tier policy (ADR-004).
//!
//! The wrapper itself is deliberately small: it decides which backend to
//! construct and records why a downgrade happened. It never silently switches
//! engines, so `high` stays a hard error when the HQ backend is unavailable
//! and `auto` always leaves a visible reason behind (F-02, F-13).

use tracing::warn;
use wrone_foundation::contracts::{AudioBuffer, TtsQuality, TtsRequest};
use wrone_foundation::{Result, WroneError};

use crate::TtsEngine;

/// Concrete backend selected by the policy layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TtsTier {
    /// Kokoro, lowest latency (same engine as balanced today).
    Fast,
    /// Kokoro, default lightweight tier.
    Balanced,
    /// Qwen3-TTS through `llama-tts`.
    High,
}

impl TtsTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::High => "high",
        }
    }

    /// Cache directories are per backend. Keeping Kokoro and Qwen3-TTS apart
    /// prevents a tier change from returning audio synthesized by the other
    /// engine under the same text.
    pub fn cache_namespace(self) -> &'static str {
        match self {
            Self::Fast | Self::Balanced => "kokoro",
            Self::High => "qwen3-tts",
        }
    }
}

/// One preflight probe with a human-readable result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightCheck {
    pub name: &'static str,
    pub passed: bool,
    pub detail: String,
}

impl PreflightCheck {
    pub fn pass(name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            name,
            passed: true,
            detail: detail.into(),
        }
    }

    pub fn fail(name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            name,
            passed: false,
            detail: detail.into(),
        }
    }
}

/// Result of probing the HQ backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HqPreflightReport {
    pub checks: Vec<PreflightCheck>,
    pub available_memory_mb: u64,
    pub required_memory_mb: u64,
}

impl HqPreflightReport {
    pub fn new(
        checks: Vec<PreflightCheck>,
        available_memory_mb: u64,
        required_memory_mb: u64,
    ) -> Self {
        Self {
            checks,
            available_memory_mb,
            required_memory_mb,
        }
    }

    /// An empty report is never ready: preflight must explicitly prove every
    /// prerequisite, not merely omit failures.
    pub fn is_ready(&self) -> bool {
        !self.checks.is_empty() && self.checks.iter().all(|check| check.passed)
    }

    /// Why the backend is unavailable, or `None` when it passed.
    pub fn failure_reason(&self) -> Option<String> {
        if self.checks.is_empty() {
            return Some("no preflight checks were run".to_string());
        }
        let failures: Vec<String> = self
            .checks
            .iter()
            .filter(|check| !check.passed)
            .map(|check| format!("{}: {}", check.name, check.detail))
            .collect();
        (!failures.is_empty()).then(|| failures.join("; "))
    }
}

/// The policy outcome, including an explicit downgrade reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualityDecision {
    pub requested: TtsQuality,
    pub tier: TtsTier,
    pub reason: Option<String>,
}

impl QualityDecision {
    pub fn is_downgraded(&self) -> bool {
        self.reason.is_some()
    }

    /// Message suitable for logs, the CLI and a tray notification.
    pub fn notice(&self) -> Option<String> {
        self.reason.as_ref().map(|reason| {
            format!(
                "tts quality {} downgraded to {}: {reason}",
                self.requested.as_str(),
                self.tier.as_str()
            )
        })
    }
}

/// Pure policy decision. `High` fails before any engine is constructed when
/// preflight does not pass; `Auto` falls back to balanced with the reason.
pub fn decide(quality: TtsQuality, report: &HqPreflightReport) -> Result<QualityDecision> {
    match quality {
        TtsQuality::Fast => Ok(QualityDecision {
            requested: quality,
            tier: TtsTier::Fast,
            reason: None,
        }),
        TtsQuality::Balanced => Ok(QualityDecision {
            requested: quality,
            tier: TtsTier::Balanced,
            reason: None,
        }),
        TtsQuality::High => {
            if report.is_ready() {
                Ok(QualityDecision {
                    requested: quality,
                    tier: TtsTier::High,
                    reason: None,
                })
            } else {
                let reason = report
                    .failure_reason()
                    .unwrap_or_else(|| "HQ preflight failed".to_string());
                Err(WroneError::Tts(format!(
                    "high-quality TTS is unavailable: {reason}"
                )))
            }
        }
        TtsQuality::Auto => {
            if report.is_ready() {
                Ok(QualityDecision {
                    requested: quality,
                    tier: TtsTier::High,
                    reason: None,
                })
            } else {
                Ok(QualityDecision {
                    requested: quality,
                    tier: TtsTier::Balanced,
                    reason: Some(
                        report
                            .failure_reason()
                            .unwrap_or_else(|| "HQ preflight failed".to_string()),
                    ),
                })
            }
        }
    }
}

/// Which concrete backend was constructed.
enum Selected<B, H> {
    Balanced(B),
    High(H),
}

/// A [`TtsEngine`] that delegates to the backend chosen once at construction.
pub struct QualityTts<B: TtsEngine, H: TtsEngine> {
    engine: Selected<B, H>,
    decision: QualityDecision,
}

impl<B: TtsEngine, H: TtsEngine> QualityTts<B, H> {
    /// Construct only the selected backend.
    ///
    /// `balanced` builds the Kokoro engine, `high` builds the Qwen3-TTS
    /// backend. The unselected factory is never called: `quality = high` with a
    /// failed preflight must not load Kokoro as a hidden fallback.
    pub fn select<BF, HF>(
        quality: TtsQuality,
        report: &HqPreflightReport,
        balanced: BF,
        high: HF,
    ) -> Result<Self>
    where
        BF: FnOnce() -> Result<B>,
        HF: FnOnce() -> Result<H>,
    {
        let decision = decide(quality, report)?;
        if let Some(notice) = decision.notice() {
            warn!(%notice, "TTS quality downgraded");
        }
        let engine = match decision.tier {
            TtsTier::High => Selected::High(high()?),
            TtsTier::Fast | TtsTier::Balanced => Selected::Balanced(balanced()?),
        };
        Ok(Self { engine, decision })
    }

    pub fn decision(&self) -> &QualityDecision {
        &self.decision
    }

    pub fn tier(&self) -> TtsTier {
        self.decision.tier
    }

    pub fn as_balanced(&self) -> Option<&B> {
        match &self.engine {
            Selected::Balanced(engine) => Some(engine),
            Selected::High(_) => None,
        }
    }

    pub fn as_high(&self) -> Option<&H> {
        match &self.engine {
            Selected::High(engine) => Some(engine),
            Selected::Balanced(_) => None,
        }
    }
}

impl<B: TtsEngine, H: TtsEngine> TtsEngine for QualityTts<B, H> {
    fn name(&self) -> &str {
        match &self.engine {
            Selected::Balanced(engine) => engine.name(),
            Selected::High(engine) => engine.name(),
        }
    }

    fn sample_rate(&self) -> u32 {
        match &self.engine {
            Selected::Balanced(engine) => engine.sample_rate(),
            Selected::High(engine) => engine.sample_rate(),
        }
    }

    fn synthesize(&self, request: &TtsRequest) -> Result<AudioBuffer> {
        match &self.engine {
            Selected::Balanced(engine) => engine.synthesize(request),
            Selected::High(engine) => engine.synthesize(request),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn passed() -> HqPreflightReport {
        HqPreflightReport::new(vec![PreflightCheck::pass("probe", "ok")], 8_192, 6_800)
    }

    fn failed() -> HqPreflightReport {
        HqPreflightReport::new(
            vec![
                PreflightCheck::pass("binary", "ok"),
                PreflightCheck::fail("model", "missing /models/qwen3.gguf"),
                PreflightCheck::fail("memory", "available 512 MiB < 6800 MiB"),
            ],
            512,
            6_800,
        )
    }

    struct Counting(Arc<AtomicUsize>);

    impl TtsEngine for Counting {
        fn name(&self) -> &str {
            "counting"
        }
        fn sample_rate(&self) -> u32 {
            24_000
        }
        fn synthesize(&self, _request: &TtsRequest) -> Result<AudioBuffer> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(AudioBuffer {
                sample_rate: 24_000,
                samples: vec![0.0; 240],
            })
        }
    }

    fn factory(calls: Arc<AtomicUsize>) -> impl FnOnce() -> Result<Counting> {
        move || {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(Counting(calls))
        }
    }

    #[test]
    fn quality_matrix_matches_adr_004() {
        // fast/balanced ignore HQ preflight entirely
        assert_eq!(
            decide(TtsQuality::Fast, &failed()).unwrap().tier,
            TtsTier::Fast
        );
        assert_eq!(
            decide(TtsQuality::Balanced, &failed()).unwrap().tier,
            TtsTier::Balanced
        );
        // high is a hard error when preflight fails
        let error = decide(TtsQuality::High, &failed()).unwrap_err();
        assert!(matches!(error, WroneError::Tts(_)));
        assert!(error.to_string().contains("model: missing"));
        // high passes only when preflight passes
        assert_eq!(
            decide(TtsQuality::High, &passed()).unwrap().tier,
            TtsTier::High
        );
        // auto selects high when ready, balanced with a reason otherwise
        assert_eq!(
            decide(TtsQuality::Auto, &passed()).unwrap().tier,
            TtsTier::High
        );
        let downgrade = decide(TtsQuality::Auto, &failed()).unwrap();
        assert_eq!(downgrade.tier, TtsTier::Balanced);
        assert!(downgrade.is_downgraded());
        assert!(
            downgrade
                .notice()
                .unwrap()
                .contains("memory: available 512 MiB")
        );
    }

    #[test]
    fn high_failure_never_constructs_kokoro() {
        let balanced_calls = Arc::new(AtomicUsize::new(0));
        let high_calls = Arc::new(AtomicUsize::new(0));
        let error = QualityTts::select(
            TtsQuality::High,
            &failed(),
            factory(Arc::clone(&balanced_calls)),
            factory(Arc::clone(&high_calls)),
        )
        .err()
        .expect("high must fail");
        assert!(
            error
                .to_string()
                .contains("high-quality TTS is unavailable")
        );
        assert_eq!(balanced_calls.load(Ordering::SeqCst), 0);
        assert_eq!(high_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn high_success_constructs_only_the_hq_backend() {
        let balanced_calls = Arc::new(AtomicUsize::new(0));
        let high_calls = Arc::new(AtomicUsize::new(0));
        let tts = QualityTts::select(
            TtsQuality::High,
            &passed(),
            factory(Arc::clone(&balanced_calls)),
            factory(Arc::clone(&high_calls)),
        )
        .unwrap();
        assert_eq!(tts.tier(), TtsTier::High);
        assert!(tts.as_high().is_some());
        assert_eq!(balanced_calls.load(Ordering::SeqCst), 0);
        assert_eq!(high_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn auto_fallback_constructs_only_kokoro_and_keeps_the_reason() {
        let balanced_calls = Arc::new(AtomicUsize::new(0));
        let high_calls = Arc::new(AtomicUsize::new(0));
        let tts = QualityTts::select(
            TtsQuality::Auto,
            &failed(),
            factory(Arc::clone(&balanced_calls)),
            factory(Arc::clone(&high_calls)),
        )
        .unwrap();
        assert_eq!(tts.tier(), TtsTier::Balanced);
        assert!(tts.decision().notice().unwrap().contains("model: missing"));
        assert_eq!(balanced_calls.load(Ordering::SeqCst), 1);
        assert_eq!(high_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn auto_ready_constructs_only_the_hq_backend() {
        let balanced_calls = Arc::new(AtomicUsize::new(0));
        let high_calls = Arc::new(AtomicUsize::new(0));
        let tts = QualityTts::select(
            TtsQuality::Auto,
            &passed(),
            factory(Arc::clone(&balanced_calls)),
            factory(Arc::clone(&high_calls)),
        )
        .unwrap();
        assert_eq!(tts.tier(), TtsTier::High);
        assert!(!tts.decision().is_downgraded());
        assert_eq!(balanced_calls.load(Ordering::SeqCst), 0);
        assert_eq!(high_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn fast_ignores_a_failed_hq_report() {
        let calls = Arc::new(AtomicUsize::new(0));
        let tts = QualityTts::select(
            TtsQuality::Fast,
            &failed(),
            factory(Arc::clone(&calls)),
            factory(Arc::clone(&calls)),
        )
        .unwrap();
        assert_eq!(tts.tier(), TtsTier::Fast);
        assert_eq!(tts.decision().reason, None);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn empty_report_is_not_ready() {
        let report = HqPreflightReport::new(Vec::new(), 8_192, 6_800);
        assert!(!report.is_ready());
        assert_eq!(
            report.failure_reason().unwrap(),
            "no preflight checks were run"
        );
    }

    #[test]
    fn cache_namespaces_separate_the_backends() {
        assert_eq!(TtsTier::Fast.cache_namespace(), "kokoro");
        assert_eq!(TtsTier::Balanced.cache_namespace(), "kokoro");
        assert_eq!(TtsTier::High.cache_namespace(), "qwen3-tts");
    }
}
