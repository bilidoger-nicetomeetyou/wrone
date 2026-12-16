#![forbid(unsafe_code)]

mod bench;
mod config_cmd;
mod doctor;
mod models_cmd;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::{CommandFactory as _, FromArgMatches as _, Parser, Subcommand};
use wrone_asr::mock::MockAsr;
use wrone_audio::{NullSink, PwRecordSource};
use wrone_core::daemon::request_once;
use wrone_core::{Pipeline, PipelineDeps};
use wrone_foundation::config::WroneConfig;
use wrone_foundation::contracts::Transcript;
use wrone_foundation::i18n::{gettext, gettext_args};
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
        /// Emit the machine-readable `wrone.doctor.v1` JSON report.
        #[arg(long)]
        json: bool,
    },
    /// Run the deterministic headless pipeline gate.
    Selftest {
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Measure performance budgets and emit a JSON report (W-019).
    Bench {
        /// WAV file used for the streaming ASR RTF measurement.
        #[arg(long)]
        wav: Option<PathBuf>,
        /// Streaming zipformer profile directory.
        #[arg(long)]
        asr_model_dir: Option<PathBuf>,
        /// SenseVoice profile directory; enables the second-pass metric.
        #[arg(long)]
        asr_final_dir: Option<PathBuf>,
        /// GGUF model used for the llama-server p50/p95 measurement.
        #[arg(long)]
        llm_model: Option<PathBuf>,
        /// Kokoro model directory for the first-packet metric. Not needed for
        /// `--tts-quality high`; HQ paths come from WRONE_TTS_HQ_*.
        #[arg(long)]
        tts_model_dir: Option<PathBuf>,
        /// TTS tier: fast, balanced, high or auto.
        #[arg(long, default_value = "balanced")]
        tts_quality: String,
        /// Repetitions per LLM input.
        #[arg(long, default_value_t = 5)]
        llm_repeat: usize,
        /// Also write the JSON report to this path.
        #[arg(long)]
        json_out: Option<PathBuf>,
        /// Exit non-zero when any budgeted metric could not be measured.
        #[arg(long)]
        require_all: bool,
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Run the local IPC daemon (background by default, like systemd services).
    Daemon {
        #[arg(long)]
        config: Option<PathBuf>,
        /// Stay attached to the terminal (systemd units use this).
        #[arg(long)]
        foreground: bool,
        /// Use the deterministic mock pipeline instead of real engines.
        #[arg(long)]
        mock: bool,
        /// Deprecated compatibility no-op; global shortcuts were removed.
        #[arg(long, hide = true)]
        no_hotkeys: bool,
    },
    /// Query the running daemon over its Unix socket.
    Status {
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Read or modify configuration values by dotted path.
    Config {
        #[command(subcommand)]
        action: config_cmd::ConfigAction,
    },
    /// List, import or verify local model assets.
    Models {
        #[command(subcommand)]
        action: models_cmd::ModelsAction,
    },
    /// Print the effective configuration path.
    ConfigPath,
    /// Print a shell completion script to stdout.
    #[command(hide = true)]
    Completions {
        /// Target shell: bash, zsh or fish.
        shell: String,
    },
    /// Compile a gettext .po catalog into a GNU .mo file.
    #[command(hide = true)]
    CompilePo {
        /// Input .po catalog.
        input: PathBuf,
        /// Output .mo catalog.
        output: PathBuf,
    },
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
        /// Quality tier: fast, balanced, high or auto (defaults to tts.quality).
        #[arg(long)]
        quality: Option<String>,
        /// Override the llama-tts executable (HQ tier).
        #[arg(long)]
        hq_binary: Option<PathBuf>,
        /// Override the Qwen3-TTS GGUF (HQ tier).
        #[arg(long)]
        hq_model: Option<PathBuf>,
        /// Override the Qwen3-TTS mmproj GGUF (HQ tier).
        #[arg(long)]
        hq_mmproj: Option<PathBuf>,
        /// HQ language hint: auto, zh or en.
        #[arg(long)]
        hq_lang: Option<String>,
        /// HQ synthesis timeout in seconds (1-300).
        #[arg(long)]
        hq_timeout_secs: Option<u64>,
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

fn localize_command(command: clap::Command) -> clap::Command {
    let command = command.mut_args(|arg| {
        let help = arg.get_help().map(|help| help.to_string());
        let long_help = arg.get_long_help().map(|help| help.to_string());
        let mut arg = arg;
        if let Some(help) = help {
            arg = arg.help(gettext(&help));
        }
        if let Some(long_help) = long_help {
            arg = arg.long_help(gettext(&long_help));
        }
        arg
    });
    let about = command.get_about().map(|about| about.to_string());
    let long_about = command.get_long_about().map(|about| about.to_string());
    let mut command = command;
    if let Some(about) = about {
        command = command.about(gettext(&about));
    }
    if let Some(long_about) = long_about {
        command = command.long_about(gettext(&long_about));
    }
    command.mut_subcommands(localize_command)
}

fn parse_cli() -> Cli {
    let command = localize_command(Cli::command());
    let matches = command.get_matches();
    Cli::from_arg_matches(&matches).unwrap_or_else(|err| err.exit())
}

fn compile_po(input: &std::path::Path, output: &std::path::Path) -> Result<()> {
    wrone_foundation::i18n::compile_po_file(input, output).map_err(anyhow::Error::msg)
}

fn main() -> Result<()> {
    let cli = parse_cli();
    wrone_foundation::logging::init(cli.debug);

    match cli.command {
        Command::Doctor { config, json } => doctor(config, json),
        Command::Selftest { config } => selftest(config),
        Command::Bench {
            wav,
            asr_model_dir,
            asr_final_dir,
            llm_model,
            tts_model_dir,
            tts_quality,
            llm_repeat,
            json_out,
            require_all,
            config,
        } => bench::run(bench::BenchOptions {
            wav,
            asr_model_dir,
            asr_final_dir,
            llm_model,
            tts_model_dir,
            tts_quality,
            llm_repeat,
            json_out,
            require_all,
            config,
        }),
        Command::Daemon {
            config,
            foreground,
            mock,
            no_hotkeys,
        } => daemon(config, foreground, mock, no_hotkeys),
        Command::Status { config } => status(config),
        Command::Config { action } => config_cmd::run(action),
        Command::Models { action } => models_cmd::run(action),
        Command::ConfigPath => {
            let paths = WronePaths::discover()?;
            println!("{}", paths.config_file().display());
            Ok(())
        }
        Command::Completions { shell } => completions(&shell),
        Command::CompilePo { input, output } => compile_po(&input, &output),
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
            quality,
            hq_binary,
            hq_model,
            hq_mmproj,
            hq_lang,
            hq_timeout_secs,
            config,
        } => speak(SpeakOptions {
            text,
            model_dir,
            voice,
            speed,
            output,
            no_cache,
            quality,
            hq_binary,
            hq_model,
            hq_mmproj,
            hq_lang,
            hq_timeout_secs,
            config,
        }),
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
        "{}",
        gettext("--seconds must be in 0..600")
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
        "{}",
        gettext_args(
            "recorded {duration} ms (requested {requested} ms, drift {drift} ms) to {path}",
            &[
                ("duration", &duration_ms.to_string()),
                ("requested", &expected_ms.to_string()),
                ("drift", &drift.to_string()),
                ("path", &wav.display().to_string()),
            ]
        )
    );
    let default_device = gettext("<default>");
    println!(
        "{}",
        gettext_args(
            "capture wall time {wall} ms, peak {peak}, rms {rms}, device {device}",
            &[
                ("wall", &started.elapsed().as_millis().to_string()),
                ("peak", &format!("{:.3}", audio.peak())),
                ("rms", &format!("{:.4}", audio.rms())),
                ("device", device.as_deref().unwrap_or(&default_device)),
            ]
        )
    );
    anyhow::ensure!(
        drift < 50,
        "{}",
        gettext_args(
            "captured duration drifted {drift} ms from the request",
            &[("drift", &drift.to_string())]
        )
    );
    Ok(())
}

fn load_config(explicit: Option<PathBuf>) -> Result<(WronePaths, WroneConfig)> {
    let paths = WronePaths::discover()?;
    paths.ensure()?;
    let path = explicit.unwrap_or_else(|| paths.config_file());
    let config = WroneConfig::load_or_default(&path).with_context(|| {
        gettext_args(
            "cannot load config {path}",
            &[("path", &path.display().to_string())],
        )
    })?;
    Ok((paths, config))
}

fn doctor(explicit: Option<PathBuf>, json: bool) -> Result<()> {
    if json {
        return doctor::run_json(explicit);
    }
    let (paths, config) = load_config(explicit)?;
    println!("{}", gettext("wrone doctor"));
    println!(
        "{}",
        gettext_args(
            "  config:   {path}",
            &[("path", &paths.config_file().display().to_string())]
        )
    );
    println!(
        "{}",
        gettext_args(
            "  models:   {path}",
            &[("path", &paths.models_dir().display().to_string())]
        )
    );
    println!(
        "{}",
        gettext_args(
            "  runtime:  {path}",
            &[("path", &paths.runtime_dir.display().to_string())]
        )
    );
    println!(
        "{}",
        gettext_args(
            "  audio:    {command} @ {rate} Hz",
            &[
                ("command", &config.audio.capture_command),
                ("rate", &config.audio.sample_rate.to_string()),
            ]
        )
    );
    println!(
        "{}",
        gettext_args(
            "  asr:      {backend} / {profile}",
            &[
                ("backend", &config.asr.backend),
                ("profile", &config.asr.profile),
            ]
        )
    );
    println!(
        "{}",
        gettext_args(
            "  llm:      {binary} (enabled={enabled})",
            &[
                ("binary", &config.llm.server_binary.display().to_string()),
                ("enabled", &config.llm.enabled.to_string()),
            ]
        )
    );
    println!(
        "{}",
        gettext_args(
            "  tts:      {backend} / {profile}",
            &[
                ("backend", &config.tts.backend),
                ("profile", &config.tts.profile),
            ]
        )
    );

    for binary in ["pw-record", "pw-play"] {
        match doctor::which(binary) {
            Some(path) => println!(
                "{}",
                gettext_args(
                    "  [ok] {binary}: {path}",
                    &[("binary", binary), ("path", &path.display().to_string())]
                )
            ),
            None => println!(
                "{}",
                gettext_args(
                    "  [warn] {binary}: not found in PATH",
                    &[("binary", binary)]
                )
            ),
        }
    }
    match doctor::which("curl") {
        Some(path) => println!(
            "{}",
            gettext_args(
                "  [ok] curl: {path}",
                &[("path", &path.display().to_string())]
            )
        ),
        None => println!(
            "{}",
            gettext(
                "  [warn] curl: not found in PATH (model downloads disabled; use an offline bundle or manual import)"
            )
        ),
    }
    if config.llm.enabled {
        match doctor::which(&config.llm.server_binary.to_string_lossy()) {
            Some(path) => println!(
                "{}",
                gettext_args(
                    "  [ok] llama-server: {path}",
                    &[("path", &path.display().to_string())]
                )
            ),
            None => println!(
                "{}",
                gettext_args(
                    "  [warn] llama-server: not found ({path})",
                    &[("path", &config.llm.server_binary.display().to_string())]
                )
            ),
        }
    }
    if config
        .asr
        .model_dir
        .as_ref()
        .is_none_or(|path| !path.is_dir())
    {
        println!(
            "{}",
            gettext("  [warn] ASR model dir is not configured/imported (W-008)")
        );
        println!(
            "{}",
            gettext_args(
                "         next: wrone models list; wrone models download {profile} (or bundle/import)",
                &[("profile", &config.asr.profile)]
            )
        );
    }
    if config
        .tts
        .model_dir
        .as_ref()
        .is_none_or(|path| !path.is_dir())
    {
        println!(
            "{}",
            gettext("  [warn] TTS model dir is not configured/imported (W-012)")
        );
        println!(
            "{}",
            gettext_args(
                "         next: wrone models list; wrone models download {profile} (or bundle/import)",
                &[("profile", &config.tts.profile)]
            )
        );
    }
    if config.llm.enabled && config.llm.model.as_ref().is_none_or(|path| !path.is_file()) {
        println!(
            "{}",
            gettext("  [warn] LLM model file is not configured/imported")
        );
        println!(
            "{}",
            gettext(
                "         next: wrone models list; wrone models download <profile> (or bundle/import)"
            )
        );
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let ibus = runtime.block_on(async {
        let control = wrone_core::ibus_control::ZbusIbusControl::connect().await?;
        control.get_global_engine().await
    });
    match ibus {
        Ok(engine) => println!(
            "{}",
            gettext_args(
                "  [ok] IBus global engine: {engine}",
                &[("engine", &engine)]
            )
        ),
        Err(err) => println!(
            "{}",
            gettext_args("  [warn] IBus: {err}", &[("err", &err.to_string())])
        ),
    }

    println!(
        "{}",
        gettext("doctor completed (warnings do not fail the S0 gate)")
    );
    Ok(())
}

fn selftest(explicit: Option<PathBuf>) -> Result<()> {
    let (_, mut config) = load_config(explicit)?;
    // The selftest injects deterministic mocks below. A user config that
    // disables the real LLM/TTS must not turn the self-check into a false
    // failure; force only the in-memory flags, never the file (W-035).
    config.llm.enabled = true;
    config.tts.enabled = true;
    let pipeline = Pipeline::new(
        config,
        PipelineDeps {
            asr: Arc::new(MockAsr::new("你好世界", "你好")),
            rewriter: Arc::new(MockRewriter::success("你好，世界。")),
            tts: Arc::new(MockTts::new()),
            sink: Arc::new(NullSink),
            finalizer: None,
            tts_factory: None,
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
        "{}",
        gettext_args("unexpected rewrite: {text}", &[("text", &result.text)])
    );
    anyhow::ensure!(result.used_llm, "{}", gettext("expected LLM path"));

    pipeline.speak_text("自检通过")?;
    pipeline.stop_speaking()?;
    anyhow::ensure!(
        pipeline.state() == wrone_foundation::contracts::PipelineState::Idle,
        "{}",
        gettext("pipeline did not return to idle")
    );
    println!(
        "{}",
        gettext("selftest PASS: state machine + rewrite + playback lifecycle")
    );
    Ok(())
}

fn daemon(explicit: Option<PathBuf>, foreground: bool, mock: bool, no_hotkeys: bool) -> Result<()> {
    if no_hotkeys {
        tracing::debug!("--no-hotkeys is a deprecated no-op (ADR-013)");
    }
    let (paths, config) = load_config(explicit.clone())?;
    paths.ensure()?;
    if !foreground {
        return spawn_background_daemon(explicit, mock, &paths);
    }
    let config_path = explicit.unwrap_or_else(|| paths.config_file());
    let options = wrone_core::runtime::DaemonOptions { mock, config_path };
    wrone_core::runtime::run_daemon(paths, config, options).map_err(Into::into)
}

/// Start a detached daemon and wait long enough to catch immediate failures
/// (missing models, bind errors). `systemd` should use `--foreground` instead.
fn spawn_background_daemon(
    explicit: Option<PathBuf>,
    mock: bool,
    paths: &WronePaths,
) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    if daemon_socket_alive(paths) {
        anyhow::bail!(
            "{}",
            gettext_args(
                "a daemon is already listening on {socket}; use `wrone status`",
                &[("socket", &paths.socket_path().display().to_string())]
            )
        );
    }
    let executable =
        std::env::current_exe().with_context(|| gettext("cannot resolve the wrone executable"))?;
    let log_path = paths.cache_dir.join("daemon.log");
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(&log_path)
        .with_context(|| {
            gettext_args(
                "cannot open {path}",
                &[("path", &log_path.display().to_string())],
            )
        })?;
    let stderr = log
        .try_clone()
        .with_context(|| gettext("cannot duplicate the daemon log"))?;

    let mut command = Command::new(&executable);
    command.arg("daemon").arg("--foreground");
    if mock {
        command.arg("--mock");
    }
    if let Some(config) = explicit {
        command.arg("--config").arg(config);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(stderr)
        .spawn()
        .with_context(|| {
            gettext_args(
                "cannot start {path}",
                &[("path", &executable.display().to_string())],
            )
        })?;
    // Real engines load 3+ GB of models before binding; wait for the socket
    // instead of assuming a fixed startup time.
    let ready = wait_for_socket(&mut child, &paths.socket_path(), Duration::from_secs(30));
    if let Err(err) = ready {
        let _ = child.kill();
        let _ = child.wait();
        let log = tail_lines(&log_path, 15);
        anyhow::bail!(
            "{}",
            gettext_args(
                "{err}\nlast daemon log lines:\n{log}",
                &[("err", &err.to_string()), ("log", &log)]
            )
        );
    }
    println!(
        "{}",
        gettext_args(
            "daemon started in the background (pid {pid})",
            &[("pid", &child.id().to_string())]
        )
    );
    println!(
        "{}",
        gettext_args("log: {path}", &[("path", &log_path.display().to_string())])
    );
    Ok(())
}

fn tail_lines(path: &std::path::Path, count: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(count)..].join("\n")
}

fn wait_for_socket(
    child: &mut std::process::Child,
    socket: &std::path::Path,
    timeout: std::time::Duration,
) -> Result<()> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            let status = status.to_string();
            anyhow::bail!(
                "{}",
                gettext_args(
                    "daemon exited during startup ({status})",
                    &[("status", &status)]
                )
            );
        }
        if socket.exists() {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            anyhow::bail!(
                "{}",
                gettext_args(
                    "daemon did not create {socket} within {seconds} s",
                    &[
                        ("socket", &socket.display().to_string()),
                        ("seconds", &timeout.as_secs().to_string()),
                    ]
                )
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn daemon_socket_alive(paths: &WronePaths) -> bool {
    let socket = paths.socket_path();
    if !socket.exists() {
        return false;
    }
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return false;
    };
    runtime.block_on(async {
        tokio::time::timeout(
            std::time::Duration::from_millis(300),
            request_once(
                &socket,
                Request::Hello {
                    client: "wrone-cli".into(),
                },
            ),
        )
        .await
        .ok()
        .and_then(|result| result.ok())
        .is_some()
    })
}

fn status(explicit: Option<PathBuf>) -> Result<()> {
    let (paths, _) = load_config(explicit)?;
    if let Ok(pid) = std::fs::read_to_string(paths.runtime_dir.join("daemon.pid")) {
        println!("{}", gettext_args("pid: {pid}", &[("pid", pid.trim())]));
    }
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
        } => println!(
            "{}",
            gettext_args(
                "daemon: {server} (protocol v{version})",
                &[
                    ("server", &server),
                    ("version", &protocol_version.to_string()),
                ]
            )
        ),
        Response::Error { code, message } => anyhow::bail!("{code}: {message}"),
        other => {
            let other = format!("{other:?}");
            anyhow::bail!(
                "{}",
                gettext_args("unexpected hello response: {other}", &[("other", &other)])
            );
        }
    }
    match state {
        Response::State { state, playback } => {
            println!(
                "{}",
                gettext_args("state: {state}", &[("state", &format!("{state:?}"))])
            );
            println!(
                "{}",
                gettext_args(
                    "playback: {playback}",
                    &[("playback", &format!("{playback:?}"))]
                )
            );
        }
        Response::Error { code, message } => anyhow::bail!("{code}: {message}"),
        other => {
            let other = format!("{other:?}");
            anyhow::bail!(
                "{}",
                gettext_args("unexpected state response: {other}", &[("other", &other)])
            );
        }
    }
    Ok(())
}

fn completions(shell: &str) -> Result<()> {
    render_completions(shell, &mut std::io::stdout())
}

fn render_completions(shell: &str, out: &mut impl std::io::Write) -> Result<()> {
    use clap::CommandFactory;
    use clap_complete::Shell;

    let shell = match shell {
        "bash" => Shell::Bash,
        "zsh" => Shell::Zsh,
        "fish" => Shell::Fish,
        other => {
            let other = format!("{other:?}");
            anyhow::bail!(
                "{}",
                gettext_args(
                    "unsupported shell {shell}: expected bash, zsh or fish",
                    &[("shell", &other)]
                )
            );
        }
    };
    clap_complete::generate(shell, &mut Cli::command(), "wrone", out);
    Ok(())
}

#[cfg(feature = "sherpa")]
#[derive(Debug)]
struct SpeakOptions {
    text: Vec<String>,
    model_dir: Option<PathBuf>,
    voice: Option<String>,
    speed: f32,
    output: Option<PathBuf>,
    no_cache: bool,
    quality: Option<String>,
    hq_binary: Option<PathBuf>,
    hq_model: Option<PathBuf>,
    hq_mmproj: Option<PathBuf>,
    hq_lang: Option<String>,
    hq_timeout_secs: Option<u64>,
    config: Option<PathBuf>,
}

#[cfg(feature = "sherpa")]
fn speak(options: SpeakOptions) -> Result<()> {
    use std::time::{Duration, Instant};
    use wrone_foundation::contracts::{TtsQuality, TtsRequest};
    use wrone_tts::TtsEngine;
    use wrone_tts::cache::TtsCache;
    use wrone_tts::quality::{HqPreflightReport, QualityTts, TtsTier, decide};
    use wrone_tts::sherpa::{KokoroModelPaths, SherpaKokoroTts};

    let (paths, config) = load_config(options.config)?;
    let text = options.text.join(" ");
    anyhow::ensure!(
        !text.trim().is_empty(),
        "{}",
        gettext("text must not be empty")
    );
    anyhow::ensure!(
        (0.5..=2.0).contains(&options.speed),
        "{}",
        gettext("--speed must be between 0.5 and 2.0")
    );

    let quality = match options.quality.as_deref() {
        Some(raw) => TtsQuality::parse(raw)?,
        None => config.tts.quality,
    };
    let request = TtsRequest {
        text,
        voice: options.voice.clone().or_else(|| config.tts.voice.clone()),
        speed: options.speed,
    };
    let output = options
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from("wrone-speak.wav"));

    // HQ settings and preflight are only touched for tiers that can use HQ;
    // a malformed WRONE_TTS_HQ_* variable must not break balanced playback.
    let hq = if matches!(quality, TtsQuality::High | TtsQuality::Auto) {
        let mut hq = wrone_tts::HqConfig::from_env()?;
        if let Some(binary) = options.hq_binary.clone() {
            hq.binary = binary;
        }
        if let Some(model) = options.hq_model.clone() {
            hq.model = model;
        }
        if let Some(mmproj) = options.hq_mmproj.clone() {
            hq.mmproj = mmproj;
        }
        if let Some(language) = options.hq_lang.clone() {
            anyhow::ensure!(
                matches!(language.as_str(), "auto" | "zh" | "en"),
                "{}",
                gettext("--hq-lang must be auto, zh or en")
            );
            hq.language = language;
        }
        if let Some(seconds) = options.hq_timeout_secs {
            anyhow::ensure!(
                (1..=300).contains(&seconds),
                "{}",
                gettext("--hq-timeout-secs must be between 1 and 300")
            );
            hq.timeout = Duration::from_secs(seconds);
        }
        Some(hq)
    } else {
        None
    };

    let report = match &hq {
        Some(hq) => {
            println!("hq_binary: {}", hq.binary.display());
            println!("hq_model:  {}", hq.model.display());
            println!("hq_mmproj: {}", hq.mmproj.display());
            println!("hq_lang:   {}", hq.language);
            println!("hq_timeout_ms: {}", hq.timeout.as_millis());
            let report = hq.preflight();
            for check in &report.checks {
                println!(
                    "{}",
                    gettext_args(
                        "preflight {name}: {status} ({detail})",
                        &[
                            ("name", &check.name),
                            ("status", if check.passed { "PASS" } else { "FAIL" }),
                            ("detail", &check.detail),
                        ]
                    )
                );
            }
            report
        }
        None => HqPreflightReport::new(Vec::new(), 0, 0),
    };

    let decision = decide(quality, &report)?;
    match decision.notice() {
        Some(notice) => println!("quality: {notice}"),
        None => println!("quality:  {}", decision.tier.as_str()),
    }

    // A cache hit must not pay model load, warmup or a llama-tts child.
    // HQ ignores Kokoro's voice/speed, so those do not fragment its keys.
    let cache_voice = if decision.tier == TtsTier::High {
        None
    } else {
        request.voice.as_deref()
    };
    let cache_speed = if decision.tier == TtsTier::High {
        1.0
    } else {
        request.speed
    };
    let mut cache_target = None;
    if config.tts.cache_enabled && !options.no_cache {
        let cache = TtsCache::new(paths.tts_cache_dir().join(decision.tier.cache_namespace()));
        let path = cache.path_for(&request.text, cache_voice, cache_speed);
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

    let kokoro_dir = options.model_dir.clone();
    let kokoro_config = config.clone();
    let kokoro_paths_handle = paths.clone();
    let high_config = hq.clone();
    let tts = QualityTts::select(
        quality,
        &report,
        || {
            let dir = kokoro_model_dir(kokoro_dir.clone(), &kokoro_config, &kokoro_paths_handle)?;
            let kokoro_paths = KokoroModelPaths::from_model_dir(&dir)?;
            println!("model:    {}", kokoro_paths.model.display());
            match sha12(&kokoro_paths.model) {
                Ok(digest) => println!("sha256:   {}  {}", digest, kokoro_paths.model.display()),
                Err(err) => tracing::warn!(error = %err, "cannot hash the Kokoro model"),
            }
            let load_started = Instant::now();
            let engine = SherpaKokoroTts::new(kokoro_paths)?;
            println!("load:     {} ms", load_started.elapsed().as_millis());
            println!("sample_rate: {}", engine.sample_rate());
            println!("speakers: {}", engine.speakers());
            // First Kokoro call pays onnxruntime/thread-pool initialization
            // (measured 200-300 ms extra). Warm up once and report it
            // separately; the first-packet budget applies after warmup.
            let warmup_ms = engine.warmup()?;
            println!("warmup:   {warmup_ms} ms");
            Ok(engine)
        },
        || {
            let hq = high_config.clone().ok_or_else(|| {
                wrone_foundation::WroneError::Config(gettext(
                    "internal error: HQ tier selected without HQ config",
                ))
            })?;
            Ok(wrone_tts::LlamaTtsEngine::new(hq))
        },
    )?;

    let (audio, kokoro_timings, hq_total_ms) = if let Some(engine) = tts.as_balanced() {
        let (audio, timings) = engine.synthesize_with_timings(&request)?;
        (audio, Some(timings), None)
    } else {
        let engine = tts.as_high().expect("quality policy selected a backend");
        let started = Instant::now();
        let audio = engine.synthesize(&request)?;
        (audio, None, Some(started.elapsed().as_millis()))
    };

    if let Some((cache, path)) = &cache_target
        && let Err(err) = cache.store(path, &audio)
    {
        tracing::warn!(error = %err, "cannot write the TTS cache");
    }

    wrone_audio::wav::write_wav(&output, audio.sample_rate, &audio.samples)
        .map_err(anyhow::Error::msg)?;

    println!("cache:    miss");
    if let Some(timings) = kokoro_timings {
        println!("segments: {}", timings.segments);
        println!("first_segment_ms: {}", timings.first_segment_ms);
        println!("synth_total_ms: {}", timings.total_ms);
    }
    if let Some(total_ms) = hq_total_ms {
        println!("hq_total_ms: {total_ms}");
        // llama-tts is one-shot: the file (and therefore the first playable
        // packet) only exists after the whole sentence has been decoded.
        println!("first_packet_ms: {total_ms}");
        if let Some(engine) = tts.as_high() {
            println!("peak_rss_kb: {}", engine.last_peak_rss_kb());
        }
    } else {
        println!("peak_rss_kb: {}", peak_rss_kb());
    }
    println!("wav:      {}", output.display());
    println!("duration_ms: {}", audio.duration_ms());
    Ok(())
}

#[cfg(feature = "sherpa")]
fn kokoro_model_dir(
    explicit: Option<PathBuf>,
    config: &WroneConfig,
    paths: &WronePaths,
) -> wrone_foundation::Result<PathBuf> {
    if let Some(dir) = explicit {
        return Ok(dir);
    }
    if let Some(dir) = std::env::var_os("WRONE_TTS_MODEL_DIR").map(PathBuf::from) {
        return Ok(dir);
    }
    if let Some(dir) = config.tts.model_dir.clone() {
        return Ok(dir);
    }
    let default = paths.models_dir().join("tts/kokoro-multi-lang-v1_1");
    if default.is_dir() {
        Ok(default)
    } else {
        let path = default.display().to_string();
        Err(wrone_foundation::WroneError::ModelMissing(gettext_args(
            "{path} (pass --model-dir or set WRONE_TTS_MODEL_DIR)",
            &[("path", &path)],
        )))
    }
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
        .with_context(|| {
            gettext("no streaming model: pass --model-dir or set WRONE_ASR_MODEL_DIR")
        })?;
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

    let mut source = WavSource::open(&wav).with_context(|| {
        gettext_args(
            "cannot open {path}",
            &[("path", &wav.display().to_string())],
        )
    })?;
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
            println!(
                "{}",
                gettext("second-pass: skipped (no --final-dir / WRONE_ASR_FINAL_DIR)")
            );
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
    let mut file = std::fs::File::open(path).with_context(|| {
        gettext_args(
            "cannot open {path}",
            &[("path", &path.display().to_string())],
        )
    })?;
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
        other => {
            anyhow::bail!(
                "{}",
                gettext_args(
                    "--language must be auto, zh, en or mixed (got {language})",
                    &[("language", other)]
                )
            );
        }
    };
    anyhow::ensure!(
        !text.is_empty(),
        "{}",
        gettext("pass at least one --text value")
    );
    anyhow::ensure!(
        (1..=20).contains(&repeat),
        "{}",
        gettext_args(
            "--repeat must be in 1..=20 (got {repeat})",
            &[("repeat", &repeat.to_string())]
        )
    );
    let (_, mut config) = load_config(config)?;
    anyhow::ensure!(
        config.llm.enabled,
        "{}",
        gettext("llm.enabled is false in the configuration")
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
        Err(err) => eprintln!(
            "{}",
            gettext_args(
                "warning: warmup failed: {err}",
                &[("err", &err.to_string())]
            )
        ),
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
        "{}",
        gettext_args(
            "llama-server child {pid} was not reaped",
            &[("pid", &pid.to_string())]
        )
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
        "{}",
        gettext("--seconds must be in 0..120")
    );
    let (_, mut config) = load_config(config)?;
    anyhow::ensure!(
        config.llm.enabled,
        "{}",
        gettext("llm.enabled is false in the configuration")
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
            let code = format!("{code:?}");
            anyhow::bail!(
                "{}",
                gettext_args(
                    "llama-server exited early: code={code} success={success}",
                    &[("code", &code), ("success", &success.to_string())]
                )
            )
        }
    }

    let pid = server.pid();
    server.shutdown().map_err(anyhow::Error::msg)?;
    anyhow::ensure!(
        !std::path::Path::new(&format!("/proc/{pid}")).exists(),
        "{}",
        gettext_args(
            "llama-server child {pid} was not reaped",
            &[("pid", &pid.to_string())]
        )
    );
    println!("shutdown:   pid {pid} reaped");
    Ok(())
}

#[cfg(test)]
mod cli_tests {
    use super::*;
    use clap::error::ErrorKind;

    #[test]
    fn no_hotkeys_flag_is_accepted_but_hidden_from_help() {
        let parsed = Cli::try_parse_from(["wrone", "daemon", "--no-hotkeys"]).unwrap();
        match parsed.command {
            Command::Daemon { no_hotkeys, .. } => assert!(no_hotkeys),
            other => panic!("unexpected command: {other:?}"),
        }

        let help = Cli::try_parse_from(["wrone", "daemon", "--help"]).unwrap_err();
        assert_eq!(help.kind(), ErrorKind::DisplayHelp);
        assert!(
            !help.to_string().contains("--no-hotkeys"),
            "deprecated no-op must stay hidden"
        );
    }

    #[test]
    fn completions_subcommand_is_hidden_and_parses_a_shell() {
        let parsed = Cli::try_parse_from(["wrone", "completions", "bash"]).unwrap();
        match parsed.command {
            Command::Completions { shell } => assert_eq!(shell, "bash"),
            other => panic!("unexpected command: {other:?}"),
        }

        let help = Cli::try_parse_from(["wrone", "--help"]).unwrap_err();
        assert_eq!(help.kind(), ErrorKind::DisplayHelp);
        assert!(
            !help.to_string().contains("completions"),
            "completions must stay hidden from help"
        );
    }

    #[test]
    fn completions_rejects_an_unknown_shell() {
        let error = completions("powershell").unwrap_err();
        let message = error.to_string();
        assert!(message.contains("unsupported shell"), "{message}");
        assert!(message.contains("bash, zsh or fish"), "{message}");
    }

    #[test]
    fn completions_emits_a_script_for_each_supported_shell() {
        for shell in ["bash", "zsh", "fish"] {
            let mut out = Vec::new();
            render_completions(shell, &mut out).unwrap();
            let script = String::from_utf8(out).unwrap();
            assert!(!script.trim().is_empty(), "{shell} script is empty");
            assert!(script.contains("wrone"), "{shell} script misses the binary");
        }
    }

    #[test]
    fn every_clap_help_text_has_a_chinese_translation() {
        use wrone_foundation::i18n::translate_embedded;

        fn collect(command: &clap::Command, missing: &mut Vec<String>) {
            for text in [command.get_about(), command.get_long_about()]
                .into_iter()
                .flatten()
            {
                let text = text.to_string();
                if translate_embedded("zh_CN", &text) == text {
                    missing.push(text);
                }
            }
            for arg in command.get_arguments() {
                if matches!(arg.get_id().as_str(), "help" | "version") {
                    continue;
                }
                for text in [arg.get_help(), arg.get_long_help()].into_iter().flatten() {
                    let text = text.to_string();
                    if translate_embedded("zh_CN", &text) == text {
                        missing.push(text);
                    }
                }
            }
            for subcommand in command.get_subcommands() {
                if subcommand.get_name() == "help" {
                    continue;
                }
                collect(subcommand, missing);
            }
        }

        let command = Cli::command();
        let mut missing = Vec::new();
        collect(&command, &mut missing);
        assert!(
            missing.is_empty(),
            "missing zh_CN translations for clap help text: {missing:?}"
        );
    }
}
