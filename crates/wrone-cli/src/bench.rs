//! Performance bench for the release budgets (W-019).
//!
//! The report is a single JSON document with the budgets and the measured
//! values. Heavy stages run as child processes of this binary, so a crashed or
//! timed-out model cannot take the reporting process with it, and a build
//! without the `sherpa`/`llama` features reports `not_run` instead of a fake
//! number. `not_run` never counts as a pass (F-08/F-10).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{Value, json};
use wrone_audio::PwPlaySink;
use wrone_foundation::contracts::{AudioBuffer, AudioSink};

/// N-01: streaming ASR must run at least twice as fast as real time.
const BUDGET_ASR_RTF: f64 = 0.5;
/// N-02: balanced second pass.
const BUDGET_SECOND_PASS_MS: f64 = 800.0;
/// ADR-010 revised the quality-tier LLM target from 500 ms to 900 ms.
const BUDGET_LLM_P95_MS: f64 = 900.0;
/// N-04: Kokoro first packet.
const BUDGET_TTS_FIRST_PACKET_MS: f64 = 800.0;
/// N-04: HQ first packet (one-shot llama-tts).
const BUDGET_TTS_HQ_FIRST_PACKET_MS: f64 = 2_000.0;
/// N-05: stopping playback.
const BUDGET_STOP_MS: f64 = 200.0;
/// N-06: lightweight tiers.
const BUDGET_RSS_MB: f64 = 3_072.0;
/// N-06: HQ TTS (Qwen3-TTS 0.6B) measured ~6.4 GiB peak RSS.
const BUDGET_RSS_HQ_MB: f64 = 10_240.0;

// W-013 measured 6.38 GiB peak RSS for the 0.6B model; the HQ budget must
// stay above that and the HQ first-packet budget is fixed at 2 s by N-04.
const _: () = {
    assert!(BUDGET_RSS_HQ_MB >= 6_532.0);
    assert!(BUDGET_TTS_HQ_FIRST_PACKET_MS == 2_000.0);
};
/// N-07: default tier and HQ tier VRAM.
const BUDGET_VRAM_MB: f64 = 2_048.0;
const BUDGET_VRAM_HQ_MB: f64 = 4_096.0;

const DEFAULT_LLM_TEXTS: &[&str] = &[
    "嗯那个我们今天下午三点开会",
    "we should ship the offline build today",
];
const DEFAULT_TTS_TEXT: &str = "离线语音输入测试，offline speech test.";

#[derive(Debug, Clone)]
pub struct BenchOptions {
    pub wav: Option<PathBuf>,
    pub asr_model_dir: Option<PathBuf>,
    pub asr_final_dir: Option<PathBuf>,
    pub llm_model: Option<PathBuf>,
    pub tts_model_dir: Option<PathBuf>,
    pub tts_quality: String,
    pub llm_repeat: usize,
    pub json_out: Option<PathBuf>,
    pub require_all: bool,
    pub config: Option<PathBuf>,
}

#[derive(Debug, Clone)]
struct Metric {
    status: &'static str,
    source: &'static str,
    budget: f64,
    actual: Option<f64>,
    unit: &'static str,
    detail: String,
    pass: Option<bool>,
}

impl Metric {
    fn measured(
        budget: f64,
        actual: f64,
        unit: &'static str,
        source: &'static str,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            status: "measured",
            source,
            budget,
            actual: Some(actual),
            unit,
            detail: detail.into(),
            pass: Some(actual <= budget),
        }
    }

    fn not_run(
        budget: f64,
        unit: &'static str,
        source: &'static str,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            status: "not_run",
            source,
            budget,
            actual: None,
            unit,
            detail: reason.into(),
            pass: None,
        }
    }
}

/// Telemetry from the TTS stage, including the tier that actually ran after
/// the `auto` policy. `streaming` stays false for the one-shot HQ backend so a
/// total-duration number is never mistaken for a true first packet.
#[derive(Debug, Default)]
struct TtsReport {
    tier: Option<String>,
    cache: Option<String>,
    hq_total_ms: Option<f64>,
    hq_child_peak_rss_mb: Option<f64>,
}

#[derive(Debug)]
struct StageResult {
    success: bool,
    code: Option<i32>,
    stdout: String,
    stderr: String,
    elapsed_ms: u128,
    peak_vram_mb: Option<u64>,
}

pub fn run(options: BenchOptions) -> Result<()> {
    anyhow::ensure!(
        (1..=20).contains(&options.llm_repeat),
        "--llm-repeat must be in 1..=20 (got {})",
        options.llm_repeat
    );
    anyhow::ensure!(
        matches!(
            options.tts_quality.as_str(),
            "fast" | "balanced" | "high" | "auto"
        ),
        "--tts-quality must be fast, balanced, high or auto (got {})",
        options.tts_quality
    );

    let hq = options.tts_quality == "high";
    let mut metrics = BTreeMap::new();
    let mut rss_peak_kb = own_peak_rss_kb();
    let mut vram_peak_mb = None;
    let mut gpu_stage_ran = false;
    let vram_baseline_mb = sample_vram_mb();

    metrics.insert("stop_latency_ms".into(), measure_stop_latency());
    run_asr(&options, &mut metrics, &mut rss_peak_kb, &mut vram_peak_mb);
    run_llm(
        &options,
        &mut metrics,
        &mut rss_peak_kb,
        &mut vram_peak_mb,
        &mut gpu_stage_ran,
    );
    let tts_report = run_tts(
        &options,
        &mut metrics,
        &mut rss_peak_kb,
        &mut vram_peak_mb,
        &mut gpu_stage_ran,
    );

    // `auto` can select HQ after the preflight; budgets must follow the tier
    // that actually ran, not only the requested quality.
    let selected_hq = hq || tts_report.tier.as_deref() == Some("high");
    let rss_budget = if selected_hq {
        BUDGET_RSS_HQ_MB
    } else {
        BUDGET_RSS_MB
    };
    metrics.insert(
        "peak_rss_mb".into(),
        Metric::measured(
            rss_budget,
            rss_peak_kb as f64 / 1024.0,
            "MB",
            "real",
            "max VmHWM across the bench process and measured stages",
        ),
    );

    let vram_budget = if selected_hq {
        BUDGET_VRAM_HQ_MB
    } else {
        BUDGET_VRAM_MB
    };
    metrics.insert(
        "peak_vram_mb".into(),
        vram_metric(gpu_stage_ran, vram_baseline_mb, vram_peak_mb, vram_budget),
    );

    let budgets = json!({
        "asr_rtf": BUDGET_ASR_RTF,
        "asr_second_pass_ms": BUDGET_SECOND_PASS_MS,
        "llm_p95_ms": BUDGET_LLM_P95_MS,
        "tts_first_packet_ms": if selected_hq { BUDGET_TTS_HQ_FIRST_PACKET_MS } else { BUDGET_TTS_FIRST_PACKET_MS },
        "stop_latency_ms": BUDGET_STOP_MS,
        "peak_rss_mb": rss_budget,
        "peak_vram_mb": vram_budget,
    });
    let tts_model = if selected_hq {
        wrone_tts::HqConfig::from_env()
            .ok()
            .map(|hq| (hq.binary, hq.model, hq.mmproj))
    } else {
        None
    };
    let tts = json!({
        "requested_quality": options.tts_quality,
        "tier": tts_report.tier,
        "backend": if selected_hq { Some("llama-tts") } else { Some("kokoro") },
        "streaming": false,
        "first_packet_source": if selected_hq {
            "one-shot-total"
        } else {
            "first-segment"
        },
        "cache": tts_report.cache,
        "hq_total_ms": tts_report.hq_total_ms,
        "child_peak_rss_mb": tts_report.hq_child_peak_rss_mb,
        "binary": tts_model.as_ref().map(|(binary, _, _)| binary.display().to_string()),
        "model": tts_model.as_ref().map(|(_, model, _)| model.display().to_string()),
        "mmproj": tts_model.as_ref().map(|(_, _, mmproj)| mmproj.display().to_string()),
    });
    let metrics_json: serde_json::Map<String, Value> = metrics
        .iter()
        .map(|(name, metric)| (name.clone(), metric_json(metric)))
        .collect();
    let failed = metrics.values().filter(|m| m.pass == Some(false)).count();
    let not_run = metrics.values().filter(|m| m.actual.is_none()).count();
    let measured = metrics.len() - not_run;
    let status = overall_status(&metrics);

    let report = json!({
        "schema": "wrone.bench.v1",
        "version": env!("CARGO_PKG_VERSION"),
        "host": host_json(),
        "tts": tts,
        "budgets": budgets,
        "metrics": metrics_json,
        "overall": {
            "status": status,
            "measured": measured,
            "not_run": not_run,
            "failed": failed,
            "budgets_met": failed == 0,
            "require_all": options.require_all,
        },
    });
    let rendered = serde_json::to_string_pretty(&report)?;
    println!("{rendered}");
    if let Some(path) = &options.json_out {
        std::fs::write(path, format!("{rendered}\n"))?;
    }

    eprintln!("bench: {status} (measured={measured} not_run={not_run} failed={failed})");
    for (name, metric) in &metrics {
        match metric.actual {
            Some(actual) => {
                let verdict = if metric.pass == Some(false) {
                    "  FAIL"
                } else {
                    ""
                };
                eprintln!(
                    "  {name:<22} {actual:>9.3} {:<5} budget {}{verdict}",
                    metric.unit, metric.budget
                );
            }
            None => eprintln!("  {name:<22} not_run: {}", metric.detail),
        }
    }

    if failed > 0 {
        anyhow::bail!("{failed} benchmark metric(s) are over budget");
    }
    if not_run > 0 && options.require_all {
        anyhow::bail!("{not_run} benchmark metric(s) were not run (--require-all)");
    }
    Ok(())
}

fn overall_status(metrics: &BTreeMap<String, Metric>) -> &'static str {
    if metrics.values().any(|metric| metric.pass == Some(false)) {
        "fail"
    } else if metrics.values().any(|metric| metric.actual.is_none()) {
        "incomplete"
    } else {
        "pass"
    }
}

fn vram_metric(
    gpu_stage_ran: bool,
    baseline_mb: Option<u64>,
    peak_mb: Option<u64>,
    budget_mb: f64,
) -> Metric {
    if !gpu_stage_ran {
        return Metric::not_run(
            budget_mb,
            "MB",
            "real",
            "no GPU-backed stage ran (pass --llm-model)",
        );
    }
    match (baseline_mb, peak_mb) {
        (Some(baseline), Some(peak)) => Metric::measured(
            budget_mb,
            peak.saturating_sub(baseline) as f64,
            "MB",
            "real",
            format!("nvidia-smi baseline {baseline} MB, absolute peak {peak} MB"),
        ),
        (None, Some(peak)) => Metric::measured(
            budget_mb,
            peak as f64,
            "MB",
            "real",
            format!("no nvidia-smi baseline; absolute peak {peak} MB"),
        ),
        _ => Metric::not_run(
            budget_mb,
            "MB",
            "real",
            "nvidia-smi unavailable while the GPU-backed stage ran",
        ),
    }
}

fn metric_json(metric: &Metric) -> Value {
    json!({
        "status": metric.status,
        "source": metric.source,
        "budget": metric.budget,
        "actual": metric.actual,
        "unit": metric.unit,
        "pass": metric.pass,
        "detail": metric.detail,
    })
}

fn host_json() -> Value {
    json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "cpus": thread::available_parallelism().map(|count| count.get()).unwrap_or(0),
        "gpu": gpu_name(),
    })
}

fn gpu_name() -> Option<String> {
    let output = Command::new("nvidia-smi")
        .args(["--query-gpu=name", "--format=csv,noheader"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
}

fn sample_vram_mb() -> Option<u64> {
    let output = Command::new("nvidia-smi")
        .args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()?
        .trim()
        .parse()
        .ok()
}

fn run_asr(
    options: &BenchOptions,
    metrics: &mut BTreeMap<String, Metric>,
    rss_peak_kb: &mut u64,
    vram_peak_mb: &mut Option<u64>,
) {
    let Some(wav) = &options.wav else {
        metrics.insert(
            "asr_rtf".into(),
            Metric::not_run(BUDGET_ASR_RTF, "ratio", "real", "no --wav"),
        );
        if options.asr_final_dir.is_some() {
            metrics.insert(
                "asr_second_pass_ms".into(),
                Metric::not_run(BUDGET_SECOND_PASS_MS, "ms", "real", "no --wav"),
            );
        }
        return;
    };
    let Some(model_dir) = &options.asr_model_dir else {
        let reason = "no --asr-model-dir / WRONE_ASR_MODEL_DIR";
        metrics.insert(
            "asr_rtf".into(),
            Metric::not_run(BUDGET_ASR_RTF, "ratio", "real", reason),
        );
        if options.asr_final_dir.is_some() {
            metrics.insert(
                "asr_second_pass_ms".into(),
                Metric::not_run(BUDGET_SECOND_PASS_MS, "ms", "real", reason),
            );
        }
        return;
    };

    let mut args: Vec<OsString> = vec![
        "transcribe".into(),
        "--wav".into(),
        wav.clone().into(),
        "--model-dir".into(),
        model_dir.clone().into(),
    ];
    if let Some(final_dir) = &options.asr_final_dir {
        args.push("--final-dir".into());
        args.push(final_dir.clone().into());
    }
    if let Some(config) = &options.config {
        args.push("--config".into());
        args.push(config.clone().into());
    }

    match run_stage(args) {
        Ok(stage) if stage.success => {
            *rss_peak_kb = (*rss_peak_kb).max(parse_peak_rss_kb(&stage.stdout).unwrap_or(0));
            *vram_peak_mb = (*vram_peak_mb).max(stage.peak_vram_mb);
            match parse_rtf(&stage.stdout) {
                Some(rtf) => {
                    metrics.insert(
                        "asr_rtf".into(),
                        Metric::measured(
                            BUDGET_ASR_RTF,
                            rtf,
                            "ratio",
                            "real",
                            format!("streaming decode in {} ms", stage.elapsed_ms),
                        ),
                    );
                }
                None => {
                    metrics.insert(
                        "asr_rtf".into(),
                        Metric::not_run(
                            BUDGET_ASR_RTF,
                            "ratio",
                            "real",
                            "transcribe output has no `rtf` value",
                        ),
                    );
                }
            }
            if options.asr_final_dir.is_some() {
                let metric = match parse_second_pass_ms(&stage.stdout) {
                    Some(ms) => Metric::measured(
                        BUDGET_SECOND_PASS_MS,
                        ms,
                        "ms",
                        "real",
                        "SenseVoice second pass",
                    ),
                    None => Metric::not_run(
                        BUDGET_SECOND_PASS_MS,
                        "ms",
                        "real",
                        "transcribe output has no `second-pass` timing",
                    ),
                };
                metrics.insert("asr_second_pass_ms".into(), metric);
            }
        }
        Ok(stage) => {
            let reason = stage_failure(&stage);
            metrics.insert(
                "asr_rtf".into(),
                Metric::not_run(BUDGET_ASR_RTF, "ratio", "real", reason.clone()),
            );
            if options.asr_final_dir.is_some() {
                metrics.insert(
                    "asr_second_pass_ms".into(),
                    Metric::not_run(BUDGET_SECOND_PASS_MS, "ms", "real", reason),
                );
            }
        }
        Err(err) => {
            metrics.insert(
                "asr_rtf".into(),
                Metric::not_run(BUDGET_ASR_RTF, "ratio", "real", err.clone()),
            );
            if options.asr_final_dir.is_some() {
                metrics.insert(
                    "asr_second_pass_ms".into(),
                    Metric::not_run(BUDGET_SECOND_PASS_MS, "ms", "real", err),
                );
            }
        }
    }
}

fn run_llm(
    options: &BenchOptions,
    metrics: &mut BTreeMap<String, Metric>,
    rss_peak_kb: &mut u64,
    vram_peak_mb: &mut Option<u64>,
    gpu_stage_ran: &mut bool,
) {
    let Some(model) = &options.llm_model else {
        metrics.insert(
            "llm_p95_ms".into(),
            Metric::not_run(BUDGET_LLM_P95_MS, "ms", "real", "no --llm-model"),
        );
        return;
    };

    let mut args: Vec<OsString> = vec![
        "rewrite".into(),
        "--model".into(),
        model.clone().into(),
        "--repeat".into(),
        options.llm_repeat.to_string().into(),
    ];
    for text in DEFAULT_LLM_TEXTS {
        args.push("--text".into());
        args.push((*text).into());
    }
    if let Some(config) = &options.config {
        args.push("--config".into());
        args.push(config.clone().into());
    }

    let metric = match run_stage(args) {
        Ok(stage) if stage.success => {
            *gpu_stage_ran = true;
            *rss_peak_kb = (*rss_peak_kb).max(parse_peak_rss_kb(&stage.stdout).unwrap_or(0));
            *vram_peak_mb = (*vram_peak_mb).max(stage.peak_vram_mb);
            match parse_rewrite_summary(&stage.stdout) {
                Some((p50, p95)) => Metric::measured(
                    BUDGET_LLM_P95_MS,
                    p95,
                    "ms",
                    "real",
                    format!(
                        "p50 {p50} ms, {} LLM inputs, child {} ms",
                        DEFAULT_LLM_TEXTS.len(),
                        stage.elapsed_ms
                    ),
                ),
                None => Metric::not_run(
                    BUDGET_LLM_P95_MS,
                    "ms",
                    "real",
                    "rewrite output has no p50/p95 summary",
                ),
            }
        }
        Ok(stage) => Metric::not_run(BUDGET_LLM_P95_MS, "ms", "real", stage_failure(&stage)),
        Err(err) => Metric::not_run(BUDGET_LLM_P95_MS, "ms", "real", err),
    };
    metrics.insert("llm_p95_ms".into(), metric);
}

fn run_tts(
    options: &BenchOptions,
    metrics: &mut BTreeMap<String, Metric>,
    rss_peak_kb: &mut u64,
    vram_peak_mb: &mut Option<u64>,
    gpu_stage_ran: &mut bool,
) -> TtsReport {
    let requested_hq = options.tts_quality == "high";
    if options.tts_model_dir.is_none() && !requested_hq {
        metrics.insert(
            "tts_first_packet_ms".into(),
            Metric::not_run(
                BUDGET_TTS_FIRST_PACKET_MS,
                "ms",
                "real",
                "no --tts-model-dir / WRONE_TTS_MODEL_DIR",
            ),
        );
        return TtsReport::default();
    }

    let output = std::env::temp_dir().join(format!("wrone-bench-{}.wav", std::process::id()));
    let mut args: Vec<OsString> = vec![
        "speak".into(),
        DEFAULT_TTS_TEXT.into(),
        "--no-cache".into(),
        "--output".into(),
        output.clone().into(),
        "--quality".into(),
        options.tts_quality.clone().into(),
    ];
    // HQ uses its own model paths and never needs the Kokoro directory.
    if let Some(model_dir) = &options.tts_model_dir {
        args.push("--model-dir".into());
        args.push(model_dir.clone().into());
    }
    if let Some(config) = &options.config {
        args.push("--config".into());
        args.push(config.clone().into());
    }

    let stage = run_stage(args);
    let _ = std::fs::remove_file(&output);
    let mut report = TtsReport::default();
    if let Ok(stage) = &stage {
        report.tier = parse_quality_tier(&stage.stdout);
        report.cache = parse_cache(&stage.stdout);
        report.hq_total_ms = parse_key_value_ms(&stage.stdout, "hq_total_ms");
        report.hq_child_peak_rss_mb = parse_peak_rss_kb(&stage.stdout).map(|kb| kb as f64 / 1024.0);
    }
    let selected_hq =
        report.tier.as_deref() == Some("high") || (report.tier.is_none() && requested_hq);
    let budget = if selected_hq {
        BUDGET_TTS_HQ_FIRST_PACKET_MS
    } else {
        BUDGET_TTS_FIRST_PACKET_MS
    };

    let metric = match stage {
        Ok(stage) if stage.success => {
            *rss_peak_kb = (*rss_peak_kb).max(parse_peak_rss_kb(&stage.stdout).unwrap_or(0));
            *vram_peak_mb = (*vram_peak_mb).max(stage.peak_vram_mb);
            if selected_hq {
                // The HQ stage samples nvidia-smi even though llama-tts runs
                // with -ngl 0; the delta proves the CPU-only design allocates
                // no model VRAM.
                *gpu_stage_ran = true;
            }
            match parse_tts_first_packet_ms(&stage.stdout) {
                Some(ms) => Metric::measured(
                    budget,
                    ms,
                    "ms",
                    "real",
                    format!(
                        "tier {}, child {} ms",
                        report.tier.as_deref().unwrap_or(&options.tts_quality),
                        stage.elapsed_ms
                    ),
                ),
                None => Metric::not_run(
                    budget,
                    "ms",
                    "real",
                    "speak output has no first-packet timing",
                ),
            }
        }
        Ok(stage) => Metric::not_run(budget, "ms", "real", stage_failure(&stage)),
        Err(err) => Metric::not_run(budget, "ms", "real", err),
    };
    metrics.insert("tts_first_packet_ms".into(), metric);
    report
}

/// Parse the `quality:` line printed by `wrone speak`. A downgrade notice
/// (`tts quality auto downgraded to balanced: ...`) reports the tier that ran.
fn parse_quality_tier(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let Some(rest) = line.trim().strip_prefix("quality:") else {
            continue;
        };
        let rest = rest.trim();
        if let Some(notice) = rest.strip_prefix("tts quality ") {
            let (_, tier) = notice.split_once(" downgraded to ")?;
            return tier.split([':', ' ']).next().map(str::to_string);
        }
        return rest.split_whitespace().next().map(str::to_string);
    }
    None
}

fn parse_cache(stdout: &str) -> Option<String> {
    stdout.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("cache:")?.trim();
        (!rest.is_empty()).then(|| rest.to_string())
    })
}

fn run_stage(args: Vec<OsString>) -> std::result::Result<StageResult, String> {
    let exe =
        std::env::current_exe().map_err(|err| format!("cannot locate the wrone binary: {err}"))?;
    let started = Instant::now();
    let mut child = Command::new(&exe)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("cannot run {}: {err}", exe.display()))?;
    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "bench child has no stdout pipe".to_string())?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "bench child has no stderr pipe".to_string())?;
    let stdout_reader = thread::spawn(move || {
        let mut buffer = String::new();
        let _ = stdout_pipe.read_to_string(&mut buffer);
        buffer
    });
    let stderr_reader = thread::spawn(move || {
        let mut buffer = String::new();
        let _ = stderr_pipe.read_to_string(&mut buffer);
        buffer
    });

    let mut peak_vram_mb = None;
    let mut next_sample = Instant::now();
    let status = loop {
        if next_sample.elapsed() >= Duration::from_millis(200) {
            if let Some(used) = sample_vram_mb() {
                peak_vram_mb = peak_vram_mb.max(Some(used));
            }
            next_sample = Instant::now();
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(err) => return Err(format!("cannot wait for the bench child: {err}")),
        }
    };

    Ok(StageResult {
        success: status.success(),
        code: status.code(),
        stdout: stdout_reader.join().unwrap_or_default(),
        stderr: stderr_reader.join().unwrap_or_default(),
        elapsed_ms: started.elapsed().as_millis(),
        peak_vram_mb,
    })
}

fn stage_failure(stage: &StageResult) -> String {
    let detail = first_error_line(&stage.stderr);
    format!("child exited {:?}: {detail}", stage.code)
}

fn first_error_line(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("no stderr output")
        .to_string()
}

fn measure_stop_latency() -> Metric {
    if crate::doctor::which("pw-play").is_none() {
        return Metric::not_run(BUDGET_STOP_MS, "ms", "real", "pw-play not found");
    }

    let sample_rate = 24_000_u32;
    let samples = (0..sample_rate as usize * 5)
        .map(|index| {
            let phase = index as f32 * 440.0 * std::f32::consts::TAU / sample_rate as f32;
            phase.sin() * 0.0001
        })
        .collect();
    let sink = PwPlaySink::new();
    let mut handle = match sink.play(&AudioBuffer {
        sample_rate,
        samples,
    }) {
        Ok(handle) => handle,
        Err(err) => {
            return Metric::not_run(
                BUDGET_STOP_MS,
                "ms",
                "real",
                format!("cannot start pw-play: {err}"),
            );
        }
    };
    thread::sleep(Duration::from_millis(100));
    if !handle.is_playing() {
        let _ = sink.stop();
        return Metric::not_run(
            BUDGET_STOP_MS,
            "ms",
            "real",
            "pw-play exited before the stop measurement",
        );
    }

    let started = Instant::now();
    let result = handle.stop();
    let elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0;
    let _ = sink.stop();
    match result {
        Ok(()) => Metric::measured(
            BUDGET_STOP_MS,
            elapsed_ms,
            "ms",
            "real",
            "PwPlaySink::stop on a live silent pw-play child",
        ),
        Err(err) => Metric::not_run(BUDGET_STOP_MS, "ms", "real", format!("stop failed: {err}")),
    }
}

fn own_peak_rss_kb() -> u64 {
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

fn parse_rtf(stdout: &str) -> Option<f64> {
    stdout.lines().rev().find_map(|line| {
        let index = line.rfind("rtf ")?;
        let token = line[index + 4..].split_whitespace().next()?;
        token.trim_end_matches([')', ',', ';']).parse().ok()
    })
}

fn parse_key_value_ms(stdout: &str, key: &str) -> Option<f64> {
    stdout.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(key)?;
        let rest = rest.trim_start_matches(':').trim();
        rest.split_whitespace().next()?.parse().ok()
    })
}

fn parse_second_pass_ms(stdout: &str) -> Option<f64> {
    stdout.lines().rev().find_map(|line| {
        let rest = line.trim().strip_prefix("second-pass:")?;
        let open = rest.rfind('(')?;
        rest[open + 1..].split_whitespace().next()?.parse().ok()
    })
}

fn parse_tts_first_packet_ms(stdout: &str) -> Option<f64> {
    parse_key_value_ms(stdout, "first_packet_ms")
        .or_else(|| parse_key_value_ms(stdout, "first_segment_ms"))
}

fn parse_rewrite_summary(stdout: &str) -> Option<(f64, f64)> {
    let line = stdout
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with("summary: runs="))?;
    let mut p50 = None;
    let mut p95 = None;
    for token in line.split_whitespace() {
        if let Some(value) = token.strip_prefix("p50_ms=") {
            p50 = value.parse().ok();
        }
        if let Some(value) = token.strip_prefix("p95_ms=") {
            p95 = value.parse().ok();
        }
    }
    Some((p50?, p95?))
}

fn parse_peak_rss_kb(stdout: &str) -> Option<u64> {
    parse_key_value_ms(stdout, "peak_rss_kb").map(|value| value as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_asr_rtf_and_rss() {
        let output = "streaming: \"你好\" (audio 10053 ms, partials 16, decode 525 ms, rtf 0.052)\npeak_rss_kb: 123456";
        assert_eq!(parse_rtf(output), Some(0.052));
        assert_eq!(parse_peak_rss_kb(output), Some(123_456));
    }

    #[test]
    fn parses_second_pass_and_both_tts_tiers() {
        let kokoro = "second-pass: \"你好\" (123 ms)\nfirst_segment_ms: 404\nsynth_total_ms: 900";
        assert_eq!(parse_second_pass_ms(kokoro), Some(123.0));
        assert_eq!(parse_tts_first_packet_ms(kokoro), Some(404.0));

        let hq = "hq_total_ms: 8414\nfirst_packet_ms: 8414";
        assert_eq!(parse_tts_first_packet_ms(hq), Some(8414.0));
    }

    #[test]
    fn parses_tts_tier_and_cache_state() {
        assert_eq!(parse_quality_tier("quality:  high"), Some("high".into()));
        assert_eq!(
            parse_quality_tier("quality:  balanced"),
            Some("balanced".into())
        );
        assert_eq!(
            parse_quality_tier("quality: tts quality auto downgraded to balanced: model missing"),
            Some("balanced".into())
        );
        assert_eq!(parse_quality_tier("wav: x"), None);

        assert_eq!(parse_cache("cache:    miss"), Some("miss".into()));
        assert_eq!(parse_cache("cache:    hit"), Some("hit".into()));
        assert_eq!(parse_cache("wav: x"), None);
    }

    #[test]
    fn parses_llm_summary() {
        let output = "warming up\nsummary: runs=15 used_llm=15 p50_ms=652 p95_ms=850 max_ms=850";
        assert_eq!(parse_rewrite_summary(output), Some((652.0, 850.0)));
        assert_eq!(parse_rewrite_summary("no summary"), None);
    }

    #[test]
    fn missing_values_are_none_not_zero() {
        assert_eq!(parse_rtf("streaming: \"x\" (audio 1 ms)"), None);
        assert_eq!(parse_tts_first_packet_ms("wav: x"), None);
    }

    #[test]
    fn not_run_metric_never_passes() {
        let metric = Metric::not_run(800.0, "ms", "real", "no model");
        assert_eq!(metric.status, "not_run");
        assert_eq!(metric.pass, None);
        let json = metric_json(&metric);
        assert!(json["actual"].is_null());
        assert!(json["pass"].is_null());
    }

    #[test]
    fn vram_without_a_gpu_stage_is_not_run_even_if_samples_exist() {
        let metric = vram_metric(false, Some(13), Some(13), 2048.0);
        assert_eq!(metric.status, "not_run");
        assert!(metric.actual.is_none());

        let measured = vram_metric(true, Some(13), Some(1006), 2048.0);
        assert_eq!(measured.status, "measured");
        assert_eq!(measured.actual, Some(993.0));
        assert_eq!(measured.pass, Some(true));
    }

    #[test]
    fn budget_boundary_is_inclusive() {
        assert_eq!(
            Metric::measured(800.0, 800.0, "ms", "real", "").pass,
            Some(true)
        );
        assert_eq!(
            Metric::measured(800.0, 800.1, "ms", "real", "").pass,
            Some(false)
        );
    }

    #[test]
    fn overall_status_prefers_fail_then_incomplete() {
        let mut metrics = BTreeMap::new();
        metrics.insert("a".into(), Metric::not_run(1.0, "ms", "real", "missing"));
        metrics.insert("b".into(), Metric::measured(1.0, 2.0, "ms", "real", "over"));
        assert_eq!(overall_status(&metrics), "fail");

        metrics.remove("b");
        assert_eq!(overall_status(&metrics), "incomplete");

        metrics.remove("a");
        metrics.insert("c".into(), Metric::measured(1.0, 0.5, "ms", "real", "ok"));
        assert_eq!(overall_status(&metrics), "pass");
    }
}
