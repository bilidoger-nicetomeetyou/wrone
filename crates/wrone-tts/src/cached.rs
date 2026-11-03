//! Cache decorator for any [`TtsEngine`].
//!
//! The cache key includes the full text, the voice and the speed, so changing
//! either never returns a stale clip. Callers should give each backend profile
//! its own cache directory (W-013 gives HQ its own namespace).

use tracing::{debug, warn};

use wrone_foundation::Result;
use wrone_foundation::contracts::{AudioBuffer, TtsRequest};

use crate::TtsEngine;
use crate::cache::TtsCache;

pub struct CachedTts<E: TtsEngine> {
    inner: E,
    cache: TtsCache,
}

impl<E: TtsEngine> CachedTts<E> {
    pub fn new(inner: E, cache: TtsCache) -> Self {
        Self { inner, cache }
    }

    pub fn cache(&self) -> &TtsCache {
        &self.cache
    }

    pub fn inner(&self) -> &E {
        &self.inner
    }

    /// Synthesize through the cache and report whether the cache was hit.
    ///
    /// A cache write failure is logged but never fails speech playback: the
    /// audio is already synthesized and valid.
    pub fn synthesize_cached(&self, request: &TtsRequest) -> Result<(AudioBuffer, bool)> {
        let path = self
            .cache
            .path_for(&request.text, request.voice.as_deref(), request.speed);
        if let Some(audio) = self.cache.load(&path)? {
            debug!(
                engine = self.inner.name(),
                chars = request.text.chars().count(),
                "TTS cache hit"
            );
            return Ok((audio, true));
        }

        let audio = self.inner.synthesize(request)?;
        if let Err(err) = self.cache.store(&path, &audio) {
            warn!(error = %err, "cannot write the TTS cache; playback continues");
        }
        Ok((audio, false))
    }
}

impl<E: TtsEngine> TtsEngine for CachedTts<E> {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    fn synthesize(&self, request: &TtsRequest) -> Result<AudioBuffer> {
        self.synthesize_cached(request)
            .map(|(audio, _cached)| audio)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use wrone_foundation::contracts::AudioBuffer;

    use super::*;

    struct CountingTts {
        calls: Arc<AtomicUsize>,
    }

    impl TtsEngine for CountingTts {
        fn name(&self) -> &str {
            "counting"
        }

        fn sample_rate(&self) -> u32 {
            24_000
        }

        fn synthesize(&self, request: &TtsRequest) -> Result<AudioBuffer> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let samples = vec![0.1; (request.text.chars().count() * 240).max(240)];
            Ok(AudioBuffer {
                sample_rate: 24_000,
                samples,
            })
        }
    }

    fn counting(calls: &Arc<AtomicUsize>) -> CountingTts {
        CountingTts {
            calls: Arc::clone(calls),
        }
    }

    fn assert_close(left: &AudioBuffer, right: &AudioBuffer) {
        assert_eq!(left.sample_rate, right.sample_rate);
        assert_eq!(left.samples.len(), right.samples.len());
        for (left, right) in left.samples.iter().zip(&right.samples) {
            assert!((left - right).abs() <= 1.0 / 32_768.0);
        }
    }

    #[test]
    fn second_request_is_served_from_cache() {
        let dir = tempfile::tempdir().unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let tts = CachedTts::new(counting(&calls), TtsCache::new(dir.path()));
        let request = TtsRequest::new("你好，世界。");

        let (first, hit) = tts.synthesize_cached(&request).unwrap();
        assert!(!hit);
        let (second, hit) = tts.synthesize_cached(&request).unwrap();
        assert!(hit);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_close(&first, &second);
    }

    #[test]
    fn voice_and_speed_changes_miss() {
        let dir = tempfile::tempdir().unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let tts = CachedTts::new(counting(&calls), TtsCache::new(dir.path()));

        let mut request = TtsRequest::new("hello");
        tts.synthesize_cached(&request).unwrap();
        request.voice = Some("0".into());
        tts.synthesize_cached(&request).unwrap();
        request.speed = 1.2;
        tts.synthesize_cached(&request).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn trait_synthesis_uses_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let tts = CachedTts::new(counting(&calls), TtsCache::new(dir.path()));
        let request = TtsRequest::new("测试");

        let first = tts.synthesize(&request).unwrap();
        let second = tts.synthesize(&request).unwrap();
        assert_close(&first, &second);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(tts.name(), "counting");
        assert_eq!(tts.sample_rate(), 24_000);
    }
}
