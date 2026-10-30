use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::sync::broadcast;
use wrone_asr::{AsrEngine, AsrSession};
use wrone_foundation::config::WroneConfig;
use wrone_foundation::contracts::{
    AudioSink, AudioSource, CoreEvent, Language, PipelineState, PlaybackHandle, PlaybackState,
    RewriteRequest, RewriteResult, Transcript, TtsRequest,
};
use wrone_foundation::{Result, WroneError};
use wrone_llm::TextRewriter;
use wrone_llm::validate::sanitize_output;
use wrone_tts::TtsEngine;

use crate::state::StateMachine;

/// Explicit dependency bundle. Keeping this as a struct makes the pipeline
/// testable with mocks and prevents hidden construction inside the core.
pub struct PipelineDeps {
    pub asr: Arc<dyn AsrEngine>,
    pub rewriter: Arc<dyn TextRewriter>,
    pub tts: Arc<dyn TtsEngine>,
    pub sink: Arc<dyn AudioSink>,
}

pub struct Pipeline {
    config: WroneConfig,
    deps: PipelineDeps,
    state: StateMachine,
    playback: Arc<Mutex<Option<Box<dyn PlaybackHandle>>>>,
}

impl Pipeline {
    pub fn new(config: WroneConfig, deps: PipelineDeps) -> Self {
        Self {
            config,
            deps,
            state: StateMachine::new(),
            playback: Arc::new(Mutex::new(None)),
        }
    }

    pub fn config(&self) -> &WroneConfig {
        &self.config
    }

    pub fn state(&self) -> PipelineState {
        self.state.current()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.state.subscribe()
    }

    pub fn begin_dictation(&self) -> Result<()> {
        self.state.transition(PipelineState::Listening)
    }

    pub fn finish_listening(&self) -> Result<()> {
        self.state.transition(PipelineState::Finalizing)
    }

    pub fn cancel(&self) -> Result<()> {
        self.stop_speaking()?;
        if self.state.current().is_busy() {
            self.state.transition(PipelineState::Idle)?;
        }
        Ok(())
    }

    /// Read a complete source, feed it to ASR and return the final hypothesis.
    pub fn transcribe_source(&self, source: &mut dyn AudioSource) -> Result<Transcript> {
        let mut session = self.deps.asr.create_session()?;
        self.begin_dictation()?;
        let result = self.feed_source(&mut *session, source);
        match result {
            Ok(transcript) => {
                self.finish_listening()?;
                Ok(transcript)
            }
            Err(err) => {
                let _ = self.state.transition(PipelineState::Idle);
                Err(err)
            }
        }
    }

    fn feed_source(
        &self,
        session: &mut dyn AsrSession,
        source: &mut dyn AudioSource,
    ) -> Result<Transcript> {
        loop {
            let chunk = source.read_chunk()?;
            if chunk.is_empty() {
                break;
            }
            if let Some(partial) = session.accept(&chunk)?
                && !partial.is_final
            {
                self.state.emit(CoreEvent::PartialText {
                    text: partial.text.clone(),
                });
            }
        }
        session.finish()
    }

    /// Run the final transcript through the LLM with a hard timeout and a
    /// validated passthrough fallback. This method owns the
    /// Finalizing→Rewriting→Committing→Idle transitions.
    pub async fn process_transcript(&self, transcript: Transcript) -> Result<RewriteResult> {
        if self.state.current() == PipelineState::Idle {
            self.state.transition(PipelineState::Listening)?;
            self.state.transition(PipelineState::Finalizing)?;
        } else if self.state.current() == PipelineState::Listening {
            self.state.transition(PipelineState::Finalizing)?;
        }
        if self.state.current() != PipelineState::Finalizing {
            return Err(WroneError::Other(format!(
                "process_transcript requires Finalizing, got {:?}",
                self.state.current()
            )));
        }

        let text = transcript.text.trim().to_string();
        if text.is_empty() {
            self.state.transition(PipelineState::Idle)?;
            return Ok(RewriteResult::passthrough("", "empty transcript"));
        }

        self.state.transition(PipelineState::Rewriting)?;
        let result = self
            .rewrite_or_passthrough(&text, transcript.language)
            .await;
        self.state.transition(PipelineState::Committing)?;

        match result {
            Ok(result) => {
                self.state.emit(CoreEvent::FinalText {
                    text: result.text.clone(),
                    used_llm: result.used_llm,
                });
                self.state.transition(PipelineState::Idle)?;
                Ok(result)
            }
            Err(err) => {
                let _ = self.state.transition(PipelineState::Error);
                Err(err)
            }
        }
    }

    pub async fn rewrite_or_passthrough(
        &self,
        text: &str,
        language: Language,
    ) -> Result<RewriteResult> {
        if !self.config.llm.enabled {
            return Ok(RewriteResult::passthrough(text, "llm disabled"));
        }

        let request = RewriteRequest {
            text: text.to_string(),
            language,
        };
        let timeout = Duration::from_millis(self.config.llm.timeout_ms);
        match tokio::time::timeout(timeout, self.deps.rewriter.rewrite(request)).await {
            Ok(Ok(result)) => match sanitize_output(text, &result.text, language) {
                Some(cleaned) => Ok(RewriteResult {
                    text: cleaned,
                    used_llm: true,
                    reason: None,
                }),
                None => Ok(RewriteResult::passthrough(
                    text,
                    "llm output rejected by validator",
                )),
            },
            Ok(Err(err)) => {
                tracing::warn!(error = %err, "LLM rewrite failed; using raw transcript");
                Ok(RewriteResult::passthrough(text, "llm error"))
            }
            Err(_) => {
                tracing::warn!("LLM rewrite timed out; using raw transcript");
                Ok(RewriteResult::passthrough(text, "llm timeout"))
            }
        }
    }

    pub fn speak_text(&self, text: &str) -> Result<()> {
        let text = text.trim();
        if text.is_empty() {
            return Err(WroneError::Tts("cannot speak empty text".into()));
        }
        if self.state.current() == PipelineState::Listening {
            self.stop_speaking()?;
        }
        if self.state.current() == PipelineState::Idle {
            self.state.transition(PipelineState::Speaking)?;
        }
        self.state.emit(CoreEvent::PlaybackStateChanged {
            state: PlaybackState::Synthesizing,
        });

        let request = TtsRequest {
            text: text.to_string(),
            voice: self.config.tts.voice.clone(),
            speed: self.config.tts.speed,
        };
        let audio = match self.deps.tts.synthesize(&request) {
            Ok(audio) => audio,
            Err(err) => {
                let _ = self.state.transition(PipelineState::Idle);
                return Err(err);
            }
        };
        let handle = match self.deps.sink.play(&audio) {
            Ok(handle) => handle,
            Err(err) => {
                let _ = self.state.transition(PipelineState::Idle);
                return Err(err);
            }
        };
        *self.playback.lock() = Some(handle);
        self.state.emit(CoreEvent::PlaybackStateChanged {
            state: PlaybackState::Playing,
        });
        Ok(())
    }

    pub fn stop_speaking(&self) -> Result<()> {
        if let Some(mut handle) = self.playback.lock().take() {
            handle.stop()?;
        }
        self.deps.sink.stop()?;
        if self.state.current() == PipelineState::Speaking {
            self.state.transition(PipelineState::Idle)?;
        }
        self.state.emit(CoreEvent::PlaybackStateChanged {
            state: PlaybackState::Idle,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wrone_asr::mock::MockAsr;
    use wrone_audio::NullSink;
    use wrone_llm::mock::MockRewriter;
    use wrone_tts::mock::MockTts;

    fn pipeline(rewriter: MockRewriter) -> Pipeline {
        Pipeline::new(
            WroneConfig::default(),
            PipelineDeps {
                asr: Arc::new(MockAsr::new("你好世界", "你好")),
                rewriter: Arc::new(rewriter),
                tts: Arc::new(MockTts::new()),
                sink: Arc::new(NullSink),
            },
        )
    }

    #[tokio::test]
    async fn uses_valid_llm_output() {
        let pipeline = pipeline(MockRewriter::success("你好，世界。"));
        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        let result = pipeline
            .process_transcript(Transcript::final_text("你好世界"))
            .await
            .unwrap();
        assert_eq!(result.text, "你好，世界。");
        assert!(result.used_llm);
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[tokio::test]
    async fn falls_back_when_llm_fails() {
        let pipeline = pipeline(MockRewriter::failure("boom"));
        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        let result = pipeline
            .process_transcript(Transcript::final_text("你好世界"))
            .await
            .unwrap();
        assert_eq!(result.text, "你好世界");
        assert!(!result.used_llm);
    }

    #[tokio::test]
    async fn falls_back_when_llm_answers_instead_of_rewriting() {
        let pipeline = pipeline(MockRewriter::success("作为一个AI，我不能这样做。"));
        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        let result = pipeline
            .process_transcript(Transcript::final_text("帮我整理一下"))
            .await
            .unwrap();
        assert_eq!(result.text, "帮我整理一下");
        assert!(!result.used_llm);
    }

    #[tokio::test]
    async fn empty_transcript_does_not_call_llm() {
        let pipeline = pipeline(MockRewriter::success("should not appear"));
        pipeline.begin_dictation().unwrap();
        pipeline.finish_listening().unwrap();
        let result = pipeline
            .process_transcript(Transcript::final_text("   "))
            .await
            .unwrap();
        assert!(result.text.is_empty());
    }

    #[test]
    fn speak_and_stop_return_to_idle() {
        let pipeline = pipeline(MockRewriter::success("x"));
        pipeline.speak_text("hello").unwrap();
        assert_eq!(pipeline.state(), PipelineState::Speaking);
        pipeline.stop_speaking().unwrap();
        assert_eq!(pipeline.state(), PipelineState::Idle);
    }

    #[test]
    fn transcribe_source_reaches_finalizing() {
        struct FakeSource {
            sent: bool,
        }
        impl AudioSource for FakeSource {
            fn sample_rate(&self) -> u32 {
                16_000
            }
            fn read_chunk(&mut self) -> Result<wrone_foundation::contracts::AudioChunk> {
                if self.sent {
                    Ok(wrone_foundation::contracts::AudioChunk::empty(16_000))
                } else {
                    self.sent = true;
                    wrone_foundation::contracts::AudioChunk::new(16_000, vec![0.1; 320])
                }
            }
        }
        let pipeline = pipeline(MockRewriter::success("x"));
        let mut source = FakeSource { sent: false };
        let transcript = pipeline.transcribe_source(&mut source).unwrap();
        assert_eq!(transcript.text, "你好世界");
        assert_eq!(pipeline.state(), PipelineState::Finalizing);
    }
}
