# Changelog

All notable user-facing changes to Wrone are recorded here. The project uses
`MAJOR.MINOR.PATCH` versions; the current artifact is a preview release, not a
GA declaration. See [RELEASE-NOTES.md](RELEASE-NOTES.md) for the verification
scope and known limitations.

## [0.1.0] - 2026-11-05

### Added

- Fully offline dictation daemon with a deterministic mock pipeline and a real
  `sherpa,llama` engine build. Missing models fail explicitly; there is no
  cloud or system-ASR fallback.
- zbus-based IBus engine with preedit updates and direct `commit_text`
  submission. No clipboard, `ydotool`, or `uinput` injection path.
- XDG GlobalShortcuts portal integration that selects the `wrone` engine before
  recording starts.
- PipeWire capture through `pw-record`, VAD endpointing, streaming zipformer
  ASR, and an optional SenseVoice second pass.
- Local llama.cpp rewrite sidecar bound to loopback with a per-start API key,
  bounded context size, and prompt/output validation. Failed or rejected
  rewrites fall back to the raw transcript.
- Kokoro TTS with `fast`/`balanced`/`high`/`auto` tiers, stop support, and a
  local cache. HQ Qwen3-TTS runs as an optional one-shot subprocess.
- Unix-socket IPC protocol v1 with a typed event stream for partials, finals,
  state changes, and errors.
- CLI commands for configuration, model import/verification, `doctor`,
  `selftest`, and performance benchmarks.
- StatusNotifierItem/DBusMenu tray with daemon reconnect and seven pipeline
  states.
- Real-engine `.deb` packaging plus a no-sudo `~/.local` installer and a
  manifest-scoped uninstaller. Configuration and imported models survive
  upgrades and uninstall.
- Task-card evidence gates, performance budgets, a security audit script, and
  CI checks for formatting, linting, tests, selftest, security, and the bench
  JSON contract.

### Changed

- `llama-server` now receives an explicit `ctx_size` (default 4096) instead of
  inheriting the model's full training context. The default-tier VRAM peak
  dropped from roughly 4.7 GB to about 1 GB.
- TTS cache directories and files are created with `0700`/`0600` permissions.
- `WRONE_LOG` now takes precedence over `RUST_LOG`; the default remains
  `wrone=info,warn`.

### Fixed

- Release `.deb` binaries no longer embed the developer's absolute sherpa-onnx
  wheel path. Packages carry only `$ORIGIN/../lib/wrone`; local dev and test
  builds still get the absolute library path they need.
- `WRONE_LOG=debug` was previously ignored because logging only read
  `RUST_LOG`.
- Security contract tests now use a consistent `security_*` prefix so the card
  command actually selects them.
- The real-engine `sherpa,llama` clippy build is clean under `-D warnings`.

### Security

- Added a static scan for shell execution, wildcard binds, cloud endpoints,
  and non-loopback URLs in production Rust.
- Added runtime checks for private runtime directories, sockets, pid files,
  configuration, and TTS cache files.
- Added a redaction canary that exercises a full mock dictation with
  `WRONE_LOG=debug` and greps for transcript text and API keys.
- Documented the threat model and residual risks R-01..R-09 in
  `framework/docs/PROJECT-000/03-security.md`.

### Known limitations

The 0.1.0 artifact is a preview/release candidate. It is **not** a GA release:
physical desktop hotkey replay, real-application IBus submission, the GTK
settings window, and several manual desktop checks are still unverified. See
[RELEASE-NOTES.md](RELEASE-NOTES.md) for the complete list.
