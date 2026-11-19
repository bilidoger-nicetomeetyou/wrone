# Changelog

All notable user-facing changes to Wrone are recorded here. The project uses
`MAJOR.MINOR.PATCH` versions. See [RELEASE-NOTES.md](RELEASE-NOTES.md) for the
verification scope and known limitations of the 1.0.0 release.

## [1.0.0] - 2026-11-18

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
- Runtime configuration updates are transactional (ADR-015): `SetConfig`
  validates the complete document, hot-applies the supported fields, returns
  `ConfigApplied`, and maps failures to `config`/`busy`/`tts`/`unsupported`
  errors without leaving a half-applied file.
- The tray's always-failing `Read selection aloud` action was replaced with
  `Read latest transcript`. The last committed transcript stays in memory only,
  is never logged or persisted, and is dropped on restart even when
  `privacy.retain_history=false`.
- The IME reconnects after the daemon closes the IPC socket instead of leaving
  the command channel permanently unread.

### Added

- `wrone models download|bundle|import` provides controlled ModelScope
  downloads, offline bundles, SHA-256 verification, and atomic imports.
- Settings/tray/accessibility coverage on physical GNOME Wayland: light/dark
  and real 200% screenshots, keyboard-only save, Orca/AT-SPI, D-BusMenu
  actions, an explicit settings error page, and persistent UI state.
- Physical login/autostart/upgrade/journald acceptance: logout/GDM login,
  systemd user units, single-instance sockets at 0700/0600, reboot autostart,
  and system-journal transcript redaction.
- Long-run and fault-injection evidence: 2 h mock soak, 25 fault cases,
  suspend/resume with real S3, audio hotplug, live IBus focus switching, and
  daemon kill during dictation.
- Release supply chain: CycloneDX SBOM, pinned RustSec advisory snapshot,
  reproducible two-clean-build gate, OpenPGP detached signatures, provenance,
  and tamper-failure tests.

### Fixed

- Corrupt or truncated ONNX models are rejected before the sherpa C API can
  abort the process.
- A daemon main-loop error exits non-zero, and startup cleanup only removes
  paths that are actually sockets.
- `pw-play` failing immediately after spawn is reported as an audio error
  instead of silent playback.
- Focus-out, late `ContentType`, duplicate `FocusInId`, and stale commit
  effects cannot authorize text on a password/PIN/terminal/private/hidden or
  no-longer-focused context.

### Known limitations

- W-009 real-human bilingual CER has not run: the 20-recording corpus is not
  available, so CER is not claimed.
- W-031 HQ TTS first packet is 14.7–15.1 s against the 2 s budget. `high`
  remains non-default and `auto` logs a visible downgrade; release notes do
  not claim HQ is default-ready.
- The real internal ModelScope mirror has not been exercised; offline bundles
  and the public ModelScope transfer are verified.
- The GA signing key ceremony (B-009) is separate from this source change. The
  local preview key is not a long-term trust anchor.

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
