#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use wrone_asr::mock::MockAsr;
use wrone_audio::{NullSink, PwRecordSource};
use wrone_core::daemon::{Daemon, request_once};
use wrone_core::ibus_control::IbusEngineControl;
use wrone_core::{Pipeline, PipelineDeps};
use wrone_foundation::config::WroneConfig;
use wrone_foundation::contracts::Transcript;
use wrone_foundation::ipc::{Request, Response};
use wrone_foundation::paths::WronePaths;
use wrone_llm::mock::MockRewriter;
use wrone_tts::mock::MockTts;

#[derive(Debug, Parser)]
#[command(name = "wrone", version, about = "Offline voice input for Ubuntu")]
struct Cli {
    /// Enable debug logging.
    #[arg(long, global = true)]
    debug: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Check runtime dependencies, paths and configuration.
    Doctor {
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Run the deterministic headless pipeline gate.
    Selftest {
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Run the local IPC daemon (foreground; systemd manages it in production).
    Daemon {
        #[arg(long)]
        config: Option<PathBuf>,
        /// Accepted for compatibility; the daemon always runs in the foreground.
        #[arg(long, default_value_t = true)]
        foreground: bool,
        /// Skip portal global shortcut registration (used by automated gates).
        #[arg(long)]
        no_hotkeys: bool,
    },
    /// Query the running daemon over its Unix socket.
    Status {
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Print the effective configuration path.
    ConfigPath,
    /// Capture microphone audio to a 16 kHz mono WAV file.
    Record {
        /// Destination WAV path.
        #[arg(long)]
        wav: PathBuf,
        /// Recording duration in seconds.
        #[arg(long, default_value_t = 3.0)]
        seconds: f32,
        /// PipeWire target device (defaults to the configured device).
        #[arg(long)]
        device: Option<String>,
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Rewrite transcripts through the local llama-server.
    #[cfg(feature = "llama")]
    Rewrite {
        /// Override llm.server_binary.
        #[arg(long)]
        binary: Option<PathBuf>,
        /// Override llm.model (a local .gguf file).
        #[arg(long)]
        model: Option<PathBuf>,
        /// Transcript to clean; repeat for several inputs.
        #[arg(long, action = clap::ArgAction::Append)]
        text: Vec<String>,
        /// How many times each input is measured.
        #[arg(long, default_value_t = 1)]
        repeat: usize,
        /// Expected transcript language (auto, zh, en, mixed).
        #[arg(long, default_value = "auto")]
        language: String,
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Start the managed llama-server, probe /health and shut it down.
    #[cfg(feature = "llama")]
    LlamaSmoke {
        /// Override llm.server_binary.
        #[arg(long)]
        binary: Option<PathBuf>,
        /// Override llm.model (a local .gguf file).
        #[arg(long)]
        model: Option<PathBuf>,
        /// How long to keep the server alive before shutdown.
        #[arg(long, default_value_t = 2.0)]
        seconds: f32,
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Synthesize speech with the local Kokoro model and write a WAV.
    #[cfg(feature = "sherpa")]
    Speak {
        /// Text to speak. Multiple arguments are joined with spaces.
        #[arg(required = true)]
        text: Vec<String>,
        /// Kokoro model directory (defaults to tts.model_dir).
        #[arg(long)]
        model_dir: Option<PathBuf>,
        /// Voice: numeric speaker id, zh, en or default.
        #[arg(long)]
        voice: Option<String>,
        /// Speaking speed (0.5-2.0).
        #[arg(long, default_value_t = 1.0)]
        speed: f32,
        /// Destination WAV path.
        #[arg(long)]
        output: Option<PathBuf>,
        /// Bypass the WAV cache for this run.
        #[arg(long)]
        no_cache: bool,
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Transcribe a WAV file with the real streaming + second-pass models.
    #[cfg(feature = "sherpa")]
    Transcribe {
        #[arg(long)]
        wav: PathBuf,
        /// Streaming zipformer profile directory.
        #[arg(long)]
        model_dir: Option<PathBuf>,
        /// SenseVoice profile directory (omit to skip the second pass).
        #[arg(long)]
        final_dir: Option<PathBuf>,
        /// Print the SenseVoice result without running the streaming pass.
        #[arg(long, default_value_t = true)]
        second_pass: bool,
        #[arg(long)]
        config: Option<PathBuf>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    wrone_foundation::logging::init(cli.debug);

    match cli.command {
        Command::Doctor { config } => doctor(config),
        Command::Selftest { config } => selftest(config),
        Command::Daemon {
            config, no_hotkeys, ..
        } => daemon(config, no_hotkeys),
        Command::Status { config } => status(config),
        Command::ConfigPath => {
            let paths = WronePaths::discover()?;
            println!("{}", paths.config_file().display());
            Ok(())
        }
        Command::Record {
            wav,
            seconds,
            device,
            config,
        } => record(wav, seconds, device, config),
        #[cfg(feature = "llama")]
        Command::Rewrite {
            binary,
            model,
            text,
            repeat,
            language,
            config,
        } => rewrite(binary, model, text, repeat, &language, config),
        #[cfg(feature = "llama")]
        Command::LlamaSmoke {
            binary,
            model,
            seconds,
            config,
        } => llama_smoke(binary, model, seconds, config),
        #[cfg(feature = "sherpa")]
        Command::Speak {
            text,
            model_dir,
            voice,
            speed,
            output,
            no_cache,
            config,
        } => speak(text, model_dir, voice, speed, output, no_cache, config),
        #[cfg(feature = "sherpa")]
        Command::Transcribe {
            wav,
            model_dir,
            final_dir,
            second_pass,
            config,
        } => transcribe(wav, model_dir, final_dir, second_pass, config),
    }
}

fn record(
    wav: PathBuf,
    seconds: f32,
    device: Option<String>,
    config: Option<PathBuf>,
) -> Result<()> {
    anyhow::ensure!(
        seconds > 0.0 && seconds <= 600.0,
        "--seconds must be in 0..600"
    );
    let (_, config) = load_config(config)?;
    let device = device.or(config.audio.device.clone());
    let millis = (seconds * 1_000.0).round().max(1.0) as u64;

    let mut source = PwRecordSource::start(device.as_deref(), config.audio.sample_rate)
        .map_err(anyhow::Error::msg)?;
    let started = std::time::Instant::now();
    let audio = wrone_audio::record_duration(&mut source, millis).map_err(anyhow::Error::msg)?;
    source.stop().map_err(anyhow::Error::msg)?;
    wrone_audio::wav::write_wav(&wav, audio.sample_rate, &audio.samples)
        .map_err(anyhow::Error::msg)?;

    let duration_ms = audio.duration_ms();
    let expected_ms = millis;
    let drift = duration_ms.abs_diff(expected_ms);
    println!(
        "recorded {} ms (requested {expected_ms} ms, drift {drift} ms) to {}",
        duration_ms,
        wav.display()
    );
    println!(
        "capture wall time {} ms, peak {:.3}, rms {:.4}, device {}",
        started.elapsed().as_millis(),
        audio.peak(),
        audio.rms(),
        device.as_deref().unwrap_or("<default>")
    );
    anyhow::ensure!(
        drift < 50,
        "captured duration drifted {drift} ms from the request"
    );
    Ok(())
}

fn load_config(explicit: Option<PathBuf>) -> Result<(WronePaths, WroneConfig)> {
    let paths = WronePaths::discover()?;
    paths.ensure()?;
    let path = explicit.unwrap_or_else(|| paths.config_file());
    let config = WroneConfig::load_or_default(&path)
        .with_context(|| format!("cannot load config {}", path.display()))?;
    Ok((paths, config))
}

fn doctor(explicit: Option<PathBuf>) -> Result<()> {
    let (paths, config) = load_config(explicit)?;
    println!("wrone doctor");
    println!("  config:   {}", paths.config_file().display());
    println!("  models:   {}", paths.models_dir().display());
    println!("  runtime:  {}", paths.runtime_dir.display());
    println!(
        "  audio:    {} @ {} Hz",
        config.audio.capture_command, config.audio.sample_rate
    );
    println!(
        "  asr:      {} / {}",
        config.asr.backend, config.asr.profile
    );
    println!(
        "  llm:      {} (enabled={})",
        config.llm.server_binary.display(),
        config.llm.enabled
    );
    println!(
        "  tts:      {} / {}",
        config.tts.backend, config.tts.profile
    );

    for binary in ["pw-record", "pw-play"] {
        match which(binary) {
            Some(path) => println!("  [ok] {binary}: {}", path.display()),
            None => println!("  [warn] {binary}: not found in PATH"),
        }
    }
    if config.llm.enabled {
        match which(&config.llm.server_binary.to_string_lossy()) {
            Some(path) => println!("  [ok] llama-server: {}", path.display()),
            None => println!(
                "  [warn] llama-server: not found ({})",
                config.llm.server_binary.display()
            ),
        }
    }
    if config
        .asr
        .model_dir
        .as_ref()
        .is_none_or(|path| !path.is_dir())
    {
        println!("  [warn] ASR model dir is not configured/imported (W-008)");
    }
    if config
        .tts
        .model_dir
        .as_ref()
        .is_none_or(|path| !path.is_dir())
    {
        println!("  [warn] TTS model dir is not configured/imported (W-012)");
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let ibus = runtime.block_on(async {
        let control = wrone_core::ibus_control::ZbusIbusControl::connect().await?;
        control.get_global_engine().await
    });
    match ibus {
        Ok(engine) => println!("  [ok] IBus global engine: {engine}"),
        Err(err) => println!("  [warn] IBus: {err}"),
    }

    println!("doctor completed (warnings do not fail the S0 gate)");
    Ok(())
}

fn selftest(explicit: Option<PathBuf>) -> Result<()> {
    let (_, config) = load_config(explicit)?;
    let pipeline = Pipeline::new(
        config,
        PipelineDeps {
            asr: Arc::new(MockAsr::new("你好世界", "你好")),
            rewriter: Arc::new(MockRewriter::success("你好，世界。")),
            tts: Arc::new(MockTts::new()),
            sink: Arc::new(NullSink),
            finalizer: None,
        },
    );

    pipeline.begin_dictation()?;
    pipeline.finish_listening()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result =
        runtime.block_on(pipeline.process_transcript(Transcript::final_text("你好世界")))?;
    anyhow::ensure!(
        result.text == "你好，世界。",
        "unexpected rewrite: {}",
        result.text
    );
    anyhow::ensure!(result.used_llm, "expected LLM path");

    pipeline.speak_text("自检通过")?;
    pipeline.stop_speaking()?;
    anyhow::ensure!(
        pipeline.state() == wrone_foundation::contracts::PipelineState::Idle,
        "pipeline did not return to idle"
    );
    println!("selftest PASS: state machine + rewrite + playback lifecycle");
    Ok(())
}

fn daemon(explicit: Option<PathBuf>, no_hotkeys: bool) -> Result<()> {
    let (paths, config) = load_config(explicit)?;
    let pipeline = Arc::new(Pipeline::new(
        config,
        PipelineDeps {
            asr: Arc::new(MockAsr::new("你好世界", "你好")),
            rewriter: Arc::new(MockRewriter::success("你好，世界。")),
            tts: Arc::new(MockTts::new()),
            sink: Arc::new(NullSink),
            finalizer: None,
        },
    ));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let (hotkey_tx, hotkey_rx) = tokio::sync::watch::channel(false);
        if !no_hotkeys {
            let pipeline = Arc::clone(&pipeline);
            let hotkeys = pipeline.config().hotkeys.clone();
            tokio::spawn(async move {
                match run_hotkeys(pipeline, hotkeys, hotkey_rx).await {
                    Ok(()) => tracing::info!("global shortcut service stopped"),
                    Err(err) => {
                        // Portal or IBus missing must not take the daemon down:
                        // the IPC surface keeps working in degraded mode.
                        tracing::warn!(error = %err, "global shortcut service unavailable; continuing in degraded mode");
                    }
                }
            });
        }
        let daemon = Arc::new(Daemon::new(pipeline, paths.socket_path()));
        println!(
            "wrone-daemon listening on {} (protocol v{})",
            paths.socket_path().display(),
            wrone_foundation::PROTOCOL_VERSION
        );
        let result = daemon.run().await;
        let _ = hotkey_tx.send(true);
        result
    })?;
    Ok(())
}

async fn run_hotkeys(
    pipeline: Arc<Pipeline>,
    hotkeys: wrone_foundation::config::HotkeyConfig,
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    let engine = wrone_core::ibus_control::ZbusIbusControl::connect().await?;
    let portal = wrone_core::portal::ZbusPortal::new();
    let notifier = wrone_core::portal::CommandNotifier;
    let shortcuts = wrone_core::portal::shortcuts_from_config(&hotkeys);
    let service = wrone_core::portal::HotkeyService {
        portal: &portal,
        engine: &engine,
        pipeline: &pipeline,
        notifier: &notifier,
    };
    service.run(&shortcuts, shutdown).await.map_err(Into::into)
}

fn status(explicit: Option<PathBuf>) -> Result<()> {
    let (paths, _) = load_config(explicit)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let socket = paths.socket_path();
    let (hello, state) = runtime.block_on(async {
        let hello = request_once(
            &socket,
            Request::Hello {
                client: "wrone-cli".into(),
            },
        )
        .await?;
        let state = request_once(&socket, Request::GetState).await?;
        Ok::<_, wrone_foundation::WroneError>((hello, state))
    })?;

    match hello {
        Response::Hello {
            server,
            protocol_version,
        } => println!("daemon: {server} (protocol v{protocol_version})"),
        Response::Error { code, message } => anyhow::bail!("{code}: {message}"),
        other => anyhow::bail!("unexpected hello response: {other:?}"),
    }
    match state {
        Response::State { state, playback } => {
            println!("state: {state:?}");
            println!("playback: {playback:?}");
        }
        Response::Error { code, message } => anyhow::bail!("{code}: {message}"),
        other => anyhow::bail!("unexpected state response: {other:?}"),
    }
    Ok(())
}

fn which(binary: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(binary))
        .find(|candidate| candidate.is_file())
}

#[cfg(feature = "sherpa")]
fn speak(
    text: Vec<String>,
    model_dir: Option<PathBuf>,
    voice: Option<String>,
    speed: f32,
    output: Option<PathBuf>,
    no_cache: bool,
    config: Option<PathBuf>,
) -> Result<()> {
    use std::time::Instant;
    use wrone_foundation::contracts::TtsRequest;
    use wrone_tts::TtsEngine;
    use wrone_tts::cache::TtsCache;
    use wrone_tts::sherpa::{KokoroModelPaths, SherpaKokoroTts};

    let (paths, config) = load_config(config)?;
    let text = text.join(" ");
    anyhow::ensure!(!text.trim().is_empty(), "text must not be empty");
    anyhow::ensure!(
        (0.5..=2.0).contains(&speed),
        "--speed must be between 0.5 and 2.0"
    );

    let model_dir = model_dir
        .or_else(|| std::env::var_os("WRONE_TTS_MODEL_DIR").map(PathBuf::from))
        .or_else(|| config.tts.model_dir.clone())
        .or_else(|| {
            let default = paths.models_dir().join("tts/kokoro-multi-lang-v1_1");
            default.is_dir().then_some(default)
        })
        .context("no Kokoro model: pass --model-dir or set WRONE_TTS_MODEL_DIR")?;

    let request = TtsRequest {
        text,
        voice: voice.or_else(|| config.tts.voice.clone()),
        speed,
    };
    let output = output.unwrap_or_else(|| PathBuf::from("wrone-speak.wav"));

    // A cache hit must not pay model load or warmup. Resolve it before the
    // engine is created so repeated daemon requests are effectively free.
    let mut cache_target = None;
    if config.tts.cache_enabled && !no_cache {
        let cache = TtsCache::new(paths.tts_cache_dir().join("kokoro"));
        let path = cache.path_for(&request.text, request.voice.as_deref(), request.speed);
        if let Some(audio) = cache.load(&path)? {
            wrone_audio::wav::write_wav(&output, audio.sample_rate, &audio.samples)
                .map_err(anyhow::Error::msg)?;
            println!("cache:    hit");
            println!("wav:      {}", output.display());
            println!("duration_ms: {}", audio.duration_ms());
            println!("peak_rss_kb: {}", peak_rss_kb());
            return Ok(());
        }
        cache_target = Some((cache, path));
    }

    let kokoro_paths = KokoroModelPaths::from_model_dir(&model_dir)?;
    println!("model:    {}", kokoro_paths.model.display());
    println!(
        "sha256:   {}  {}",
        sha12(&kokoro_paths.model)?,
        kokoro_paths.model.display()
    );

    let load_started = Instant::now();
    let engine = SherpaKokoroTts::new(kokoro_paths).map_err(anyhow::Error::msg)?;
    println!("load:     {} ms", load_started.elapsed().as_millis());
    println!("sample_rate: {}", engine.sample_rate());
    println!("speakers: {}", engine.speakers());

    // First Kokoro call pays onnxruntime/thread-pool initialization (measured
    // 200-300 ms extra). Warm up once and report it separately, exactly like
    // the LLM client does; the first-packet budget applies after warmup.
    let warmup_ms = engine.warmup().map_err(anyhow::Error::msg)?;
    println!("warmup:   {warmup_ms} ms");

    let (audio, timings) = engine
        .synthesize_with_timings(&request)
        .map_err(anyhow::Error::msg)?;
    if let Some((cache, path)) = &cache_target
        && let Err(err) = cache.store(path, &audio)
    {
        tracing::warn!(error = %err, "cannot write the TTS cache");
    }

    wrone_audio::wav::write_wav(&output, audio.sample_rate, &audio.samples)
        .map_err(anyhow::Error::msg)?;

    println!("cache:    miss");
    println!("segments: {}", timings.segments);
    println!("first_segment_ms: {}", timings.first_segment_ms);
    println!("synth_total_ms: {}", timings.total_ms);
    println!("wav:      {}", output.display());
    println!("duration_ms: {}", audio.duration_ms());
    println!("peak_rss_kb: {}", peak_rss_kb());
    Ok(())
}

#[cfg(feature = "sherpa")]
fn transcribe(
    wav: PathBuf,
    model_dir: Option<PathBuf>,
    final_dir: Option<PathBuf>,
    second_pass: bool,
    config: Option<PathBuf>,
) -> Result<()> {
    use std::time::Instant;
    use wrone_asr::model::{OfflineModelPaths, StreamingModelPaths};
    use wrone_asr::{AsrEngine, SenseVoiceFinalizer, SherpaStreamingAsr, StreamingOptions};
    use wrone_audio::WavSource;
    use wrone_foundation::contracts::AudioSource;

    let (paths, config) = load_config(config)?;
    let model_dir = model_dir
        .or_else(|| std::env::var_os("WRONE_ASR_MODEL_DIR").map(PathBuf::from))
        .or_else(|| config.asr.model_dir.clone())
        .context("no streaming model: pass --model-dir or set WRONE_ASR_MODEL_DIR")?;
    let final_dir = final_dir
        .or_else(|| std::env::var_os("WRONE_ASR_FINAL_DIR").map(PathBuf::from))
        .or_else(|| {
            let default = paths.models_dir().join("asr/sensevoice");
            default.is_dir().then_some(default)
        });

    let streaming_paths = StreamingModelPaths::from_dir(&model_dir)?;
    println!("encoder: {}", streaming_paths.encoder.display());
    println!("decoder: {}", streaming_paths.decoder.display());
    println!("joiner:  {}", streaming_paths.joiner.display());
    for path in [
        &streaming_paths.encoder,
        &streaming_paths.decoder,
        &streaming_paths.joiner,
        &streaming_paths.tokens,
    ] {
        println!("sha256:  {}  {}", sha12(path)?, path.display());
    }

    let load_started = Instant::now();
    let engine = SherpaStreamingAsr::new(&streaming_paths, StreamingOptions::default())
        .map_err(anyhow::Error::msg)?;
    println!("load:    {} ms", load_started.elapsed().as_millis());

    let mut source =
        WavSource::open(&wav).with_context(|| format!("cannot open {}", wav.display()))?;
    let mut session = engine.create_session().map_err(anyhow::Error::msg)?;
    let mut samples = Vec::new();
    let mut partials = 0_usize;
    let mut last_partial = String::new();
    let decode_started = Instant::now();
    loop {
        let chunk = source.read_chunk().map_err(anyhow::Error::msg)?;
        if chunk.is_empty() {
            break;
        }
        samples.extend_from_slice(&chunk.samples);
        if let Some(partial) = session.accept(&chunk).map_err(anyhow::Error::msg)? {
            partials += 1;
            last_partial = partial.text;
        }
    }
    let streaming = session.finish().map_err(anyhow::Error::msg)?;
    let decode_elapsed = decode_started.elapsed();
    let audio_ms = samples.len() as u64 * 1_000 / u64::from(source.sample_rate());
    let rtf = decode_elapsed.as_secs_f64() / (audio_ms as f64 / 1_000.0);
    println!(
        "streaming: {:?} (audio {} ms, partials {partials}, decode {} ms, rtf {rtf:.3})",
        streaming.text,
        audio_ms,
        decode_elapsed.as_millis()
    );
    println!("partial:   {last_partial:?}");

    if second_pass {
        let Some(final_dir) = final_dir else {
            println!("second-pass: skipped (no --final-dir / WRONE_ASR_FINAL_DIR)");
            println!("peak_rss_kb: {}", peak_rss_kb());
            return Ok(());
        };
        let offline_paths = OfflineModelPaths::from_dir(&final_dir)?;
        for path in [&offline_paths.model, &offline_paths.tokens] {
            println!("sha256:  {}  {}", sha12(path)?, path.display());
        }
        let finalizer = SenseVoiceFinalizer::new(&offline_paths, 2).map_err(anyhow::Error::msg)?;
        let audio = wrone_foundation::contracts::AudioChunk::new(source.sample_rate(), samples)
            .map_err(anyhow::Error::msg)?;
        let started = Instant::now();
        let refined = finalizer.transcribe(&audio).map_err(anyhow::Error::msg)?;
        println!(
            "second-pass: {:?} ({} ms)",
            refined.text,
            started.elapsed().as_millis()
        );
    }
    println!("peak_rss_kb: {}", peak_rss_kb());
    Ok(())
}

#[cfg(feature = "sherpa")]
fn sha12(path: &std::path::Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut file =
        std::fs::File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    let digest = hex::encode(hasher.finalize());
    Ok(digest[..12].to_string())
}

#[cfg(feature = "sherpa")]
fn peak_rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with("VmHWM:"))
                .and_then(|line| line.split_whitespace().nth(1)?.parse().ok())
        })
        .unwrap_or(0)
}

#[cfg(feature = "llama")]
fn rewrite(
    binary: Option<PathBuf>,
    model: Option<PathBuf>,
    text: Vec<String>,
    repeat: usize,
    language: &str,
    config: Option<PathBuf>,
) -> Result<()> {
    use std::time::{Duration, Instant};
    use wrone_foundation::contracts::{Language, RewriteRequest};
    use wrone_llm::{LlamaRewriter, LlamaServer, LlamaServerConfig, TextRewriter};

    let language = match language {
        "auto" => Language::Auto,
        "zh" => Language::Zh,
        "en" => Language::En,
        "mixed" => Language::Mixed,
        other => anyhow::bail!("--language must be auto, zh, en or mixed (got {other})"),
    };
    anyhow::ensure!(!text.is_empty(), "pass at least one --text value");
    anyhow::ensure!(
        (1..=20).contains(&repeat),
        "--repeat must be in 1..=20 (got {repeat})"
    );
    let (_, mut config) = load_config(config)?;
    anyhow::ensure!(
        config.llm.enabled,
        "llm.enabled is false in the configuration"
    );
    if let Some(binary) = binary {
        config.llm.server_binary = binary;
    }
    if let Some(model) = model {
        config.llm.model = Some(model);
    }

    let server_config =
        LlamaServerConfig::from_app_config(&config.llm).map_err(anyhow::Error::msg)?;
    let mut server = LlamaServer::start(server_config).map_err(anyhow::Error::msg)?;
    println!(
        "server: pid={} port={} health={:?}",
        server.pid(),
        server.port(),
        server.health().map_err(anyhow::Error::msg)?
    );

    let timeout = Duration::from_millis(config.llm.timeout_ms.max(1));
    let rewriter = LlamaRewriter::from_server(&server, timeout, config.llm.max_tokens)
        .map_err(anyhow::Error::msg)?;

    let runtime = tokio::runtime::Runtime::new()?;

    // The first inference after model load pays CUDA kernel launch and prompt
    // cache costs. Warm up with a generous budget so the measured p50/p95
    // reflect steady state and the production timeout stays meaningful.
    let warmup_rewriter =
        LlamaRewriter::from_server(&server, Duration::from_secs(30), config.llm.max_tokens)
            .map_err(anyhow::Error::msg)?;
    let warmup_started = Instant::now();
    match runtime.block_on(warmup_rewriter.rewrite(RewriteRequest {
        text: text[0].clone(),
        language,
    })) {
        Ok(_) => println!("warmup: {} ms", warmup_started.elapsed().as_millis()),
        Err(err) => eprintln!("warning: warmup failed: {err}"),
    }

    let mut samples: Vec<u128> = Vec::new();
    let mut used_llm = 0_usize;
    let mut total = 0_usize;

    for (index, input) in text.iter().enumerate() {
        for run in 0..repeat {
            let started = Instant::now();
            let result = runtime
                .block_on(rewriter.rewrite(RewriteRequest {
                    text: input.clone(),
                    language,
                }))
                .map_err(anyhow::Error::msg)?;
            let elapsed = started.elapsed().as_millis();
            samples.push(elapsed);
            total += 1;
            if result.used_llm {
                used_llm += 1;
            }
            println!(
                "[{}/{}] {} ms used_llm={} reason={:?}",
                index + 1,
                run + 1,
                elapsed,
                result.used_llm,
                result.reason
            );
            println!("  in:  {input}");
            println!("  out: {}", result.text);
        }
    }

    samples.sort_unstable();
    let percentile = |p: f64| -> u128 {
        let rank = ((p / 100.0) * total as f64).ceil() as usize;
        samples[rank.saturating_sub(1).min(samples.len() - 1)]
    };
    println!(
        "summary: runs={total} used_llm={used_llm} p50_ms={} p95_ms={} max_ms={}",
        percentile(50.0),
        percentile(95.0),
        samples.last().copied().unwrap_or(0)
    );

    let pid = server.pid();
    server.shutdown().map_err(anyhow::Error::msg)?;
    anyhow::ensure!(
        !std::path::Path::new(&format!("/proc/{pid}")).exists(),
        "llama-server child {pid} was not reaped"
    );
    println!("shutdown: pid {pid} reaped");
    Ok(())
}

#[cfg(feature = "llama")]
fn llama_smoke(
    binary: Option<PathBuf>,
    model: Option<PathBuf>,
    seconds: f32,
    config: Option<PathBuf>,
) -> Result<()> {
    use std::time::Duration;
    use wrone_llm::server::{LlamaServer, LlamaServerConfig, ServerStatus};

    anyhow::ensure!(
        seconds > 0.0 && seconds <= 120.0,
        "--seconds must be in 0..120"
    );
    let (_, mut config) = load_config(config)?;
    anyhow::ensure!(
        config.llm.enabled,
        "llm.enabled is false in the configuration"
    );
    if let Some(binary) = binary {
        config.llm.server_binary = binary;
    }
    if let Some(model) = model {
        config.llm.model = Some(model);
    }

    let server_config =
        LlamaServerConfig::from_app_config(&config.llm).map_err(anyhow::Error::msg)?;
    let mut server = LlamaServer::start(server_config).map_err(anyhow::Error::msg)?;
    println!("pid:        {}", server.pid());
    println!("port:       {}", server.port());
    println!("base_url:   {}", server.base_url());
    println!(
        "health:     {:?}",
        server.health().map_err(anyhow::Error::msg)?
    );
    println!("api_key_len: {}", server.api_key().len());

    std::thread::sleep(Duration::from_secs_f32(seconds));
    match server.status().map_err(anyhow::Error::msg)? {
        ServerStatus::Running => println!("status:     running"),
        ServerStatus::Exited { code, success } => {
            anyhow::bail!("llama-server exited early: code={code:?} success={success}")
        }
    }

    let pid = server.pid();
    server.shutdown().map_err(anyhow::Error::msg)?;
    anyhow::ensure!(
        !std::path::Path::new(&format!("/proc/{pid}")).exists(),
        "llama-server child {pid} was not reaped"
    );
    println!("shutdown:   pid {pid} reaped");
    Ok(())
}
