# Changelog

All notable user-facing changes to Wrone are recorded here. The project uses
`MAJOR.MINOR.PATCH` versions; the current artifact is `1.1.0` (GA). See
[RELEASE-NOTES.md](RELEASE-NOTES.md) for the verification scope and known
limitations.

## [Unreleased] - floating dictation bar (W-041)

### Removed

- `ime.continuous_hotkey` and the `Super+Alt+R` entry point. Old TOML files
  still load; the key is ignored. The input method no longer intercepts key
  events for dictation.

### Added

- Native IBus lookup-table floating bar while Wrone is the current input
  method: a wide, highlighted Start/Stop row and a compact continuous
  checkbox row that only appears where continuous dictation is allowed.
- `DictationMode::Single`: one Start click opens the microphone, VAD stops
  after one sentence, commits it and returns the button to Start. Single-shot
  works in every focused text field, including terminals and
  PASSWORD/PIN/PRIVATE/HIDDEN_TEXT fields.
- Sensitive single-shot fields use raw mode: no partial preedit, no local
  rewriting, no transcript history, only the final ASR text is committed.

### Changed

- Continuous dictation starts only after checking `连续` and clicking Start.
  It remains limited to `ime.continuous_apps`, excludes terminals and
  sensitive fields, and the checkbox resets to off on every new focus,
  session end, error or app change.
- Only a plain primary-button click is accepted; `ibus-daemon` sender, focus epoch and
  bar visibility are validated, and repeated or late clicks are ignored.
- Tray controls still expose no dictation entry point.

## [1.1.0] - 2026-12-13

### Removed

- Focus-triggered auto-dictation. Focusing a text field no longer opens the
  microphone (ADR-020). `DictationMode::Focus` and the 3 s no-speech focus
  budget are gone.
- Terminal dictation and `ime.allow_terminal`. Terminals are permanently
  excluded; a terminal entry in the app allowlist is rejected by config
  validation.
- `ime.continuous_dictation`. Old config files keep the key, but it is ignored.

### Added

- `ime.continuous_hotkey` (default `Super+Alt+R`) toggles continuous
  dictation from the Wrone IBus engine. The second tap stops capture, commits
  the last sentence and closes the microphone.
- `ime.continuous_apps` allowlist (GNOME Text Editor, LibreOffice Writer,
  Thunderbird by default). Only allowlisted applications may start; an empty
  list denies everything.
- AT-SPI foreground-app watcher for GNOME Wayland, where every text input
  reports the `gnome-shell` IBus client. Unknown apps and a foreground app
  switch cancel the session. The watcher reads application names and the
  `ACTIVE` state bit only.
- `wrone completions bash|zsh|fish` prints a shell completion script to
  stdout; other shells exit with an error.
- `wrone doctor --json` emits machine-readable diagnostics for automation and
  bug reports.
- A configuration reference now documents all 35 keys, defaults, and
  validation rules.

### Changed

- Continuous sessions keep one microphone stream open with forced VAD,
  auto-submit every `asr.endpoint_silence_ms` pause, and have no overall
  duration cap. Per-sentence audio still respects
  `audio.max_recording_seconds`.
- Capture and commit are decoupled by a bounded queue. Overflow aborts with an
  explicit error instead of silently dropping audio; the VAD split point is
  preserved for the next sentence.
- `ime.continuous_hotkey` and `ime.continuous_apps` are hot-applied.

### Fixed

- Uninstall is now complete. `apt remove wrone` only deletes `/usr` files, so
  the per-user install kept running. `scripts/uninstall-user.sh` (shipped as
  `wrone-uninstall`) stops and disables the user units, ends leftover daemon,
  tray and `llama-server` processes, removes the manifest-owned files, the
  IBus component and its registry entry, and accepts `--purge-data` for the
  config, cache and model symlinks. The package `postrm` prints the per-user
  paths dpkg cannot remove.

## [1.0.1] - 2026-12-11

### Fixed

- Package metadata no longer uses the `example.invalid` maintainer address.
- The packaged README no longer embeds a local `/home/...` path or the stale
  "W-032 pending" status.
- Release documentation and version references updated to 1.0.1.

### Changed

- Version bumped to 1.0.1. Product behavior is unchanged; the only code delta
  from 1.0.0 is the already-merged clippy-equivalent `validate.rs` simplification.

## [1.0.0] - 2026-11-24

### Changed

- Dictation now starts when an editable field gains focus while Wrone is the
  active IBus engine (ADR-013). The XDG GlobalShortcuts portal, global engine
  switching, engine key chords, and tray start/stop-dictation actions are gone.
- The `[hotkeys]` config table and the settings-window Hotkeys group were
  removed. Existing files with `[hotkeys]` still load; the table is ignored.
- Packaging no longer installs `dev.wrone.Wrone.desktop`; the IBus component is
  the only desktop integration.
- `wrone bench --tts-quality high` now reports the selected tier, backend,
  cache state, HQ child RSS, and VRAM, and switches the RSS/VRAM budgets based
  on the tier that actually ran. `high` no longer needs a Kokoro model
  directory. HQ first packet remains the one-shot total and is not reported as
  a streaming first packet.

## [0.2.0-preview.2] - 2026-11-05

### Fixed

- IBus text submission (W-005): `wrone-ibus` now emits a serialized
  `IBusText` object in `CommitText` (`(v)`) and `UpdatePreeditText`
  (`(vubu)`), with the nested `IBusAttrList` (`(sa{sv}av)`). The
  preview.1 package sent bare strings; `ibus-daemon` rejected every signal
  with `ibus_serializable_deserialize_object: should not be reached` and
  `text != NULL`, so dictated text never reached the focused application.
- The W-005 gate now rebuilds `wrone-ibus` every run and asserts the
  serialized wire format instead of the flattened `gdbus monitor` output.

### Verified

- Real Ubuntu 26.04 VM, installed `.deb`, real sherpa-onnx ASR +
  SenseVoice second pass + Kokoro TTS: `Ctrl+Alt+Space` → GTK4 entry commit
  passes with zero IBus serialization criticals. The preview.1 artifact
  fails the same test; the A/B evidence is in
  `framework/evidence/W-022/vm-usage/`.
- This is still a preview release: real GNOME Wayland visual/interaction,
  physical portal hotkey, tray screenshot, W-009 CER and the W-013 HQ TTS
  budget remain unverified or failing. See
  [RELEASE-NOTES.md](RELEASE-NOTES.md).

## [0.2.0] - 2026-11-05

### Added

- GTK4/libadwaita settings window (`wrone-settings`, W-022) with pages for
  audio, recognition, text-to-speech, local polish, hotkeys and privacy. It
  validates through `WroneConfig::validate`, writes the TOML file atomically
  with `0600`, and preserves model paths, the API key, the port and
  `extra_args` that the window does not expose.
- Explicit settings error page: a malformed configuration is never replaced
  with defaults, and a rejected value keeps the previous file intact.
- Reproducible GUI build behind the optional `gui` feature:
  `scripts/gtk-dev.Dockerfile` (Ubuntu 26.04, GTK 4.22, libadwaita 1.9) plus
  `scripts/build-gui.sh`, which uses the host toolchain when the GTK headers
  are present and Docker otherwise.
- The tray's `Settings` action now launches the sibling `wrone-settings`
  binary, falls back to `PATH`, and only shows a notification if the binary
  cannot start.
- `.deb` and no-sudo installs ship `wrone-settings` and declare the
  `libgtk-4-1` / `libadwaita-1-0 (>= 1.4.0)` runtime dependencies. GTK
  development packages remain out of the dependency list.

### Changed

- The default workspace build still does not link GTK and does not need
  `pkg-config` or GTK/Adw development headers. Only `--features gui` builds
  the settings binary.
- `wrone-settings --smoke-test` maps the window under Xvfb, verifies that it
  was presented, and exits without writing the configuration; used by the
  W-022 gate.

### Known limitations

The 0.2.0 artifact is a preview/release candidate, **not** a GA release.
**The preview.1 artifact's `wrone-ibus` fails real IBus submission:** it sends
`CommitText`/`UpdatePreeditText` as bare strings, which `ibus-daemon` rejects
with serialization criticals, so dictated text never reaches the focused
application. This is fixed in `0.2.0-preview.2` (`4e7a1e2`) and re-verified in
a real VM. Physical desktop hotkey replay, the GTK window's real GNOME Wayland
visual review, the tray screenshot, W-009 CER and the W-013 HQ first-packet
budget are still unverified or failing. See
[RELEASE-NOTES.md](RELEASE-NOTES.md) for the complete list.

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
