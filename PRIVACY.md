# Wrone Privacy Policy

**Last updated:** 2026-12-16

**Applies to:** Wrone 1.2.x and the current `main` branch.

Wrone is an open-source, local-first offline voice input method for Ubuntu,
distributed from [bilidoger-nicetomeetyou/wrone](https://github.com/bilidoger-nicetomeetyou/wrone).
This policy describes what data the software handles, where it stays, and the
controls you have. It describes the current implementation; the technical
security model, trust boundaries, and residual risks are documented in
[`framework/docs/PROJECT-000/03-security.md`](framework/docs/PROJECT-000/03-security.md),
and every setting is listed in [`docs/config.md`](docs/config.md).

This policy covers the Wrone software in this repository and its release
artifacts. It does not cover third-party model weights, external sidecar
binaries you supply, download mirrors, or the GitHub service; those have their
own terms and privacy practices.

## 1. Summary

- **No account, no telemetry.** Wrone has no accounts, analytics, usage
  metrics, crash reporting, advertising, tracking, or "phone home" feature. The
  project does not collect, receive, sell, or share your data.
- **Local processing by default.** Microphone audio, transcripts, LLM polish
  prompts/outputs, and read-aloud text are processed on your machine. There is
  no cloud ASR or TTS fallback, and Wrone does not upload content to us or to
  third parties.
- **Network access is explicit.** The only outbound network operation initiated
  by `wrone` itself is `wrone models download`, which fetches model files from
  ModelScope or an HTTPS mirror you choose. The managed `llama-server` sidecar
  is loopback-only.
- **You control stored data.** In-memory history, the TTS cache, configuration,
  model files, and logs stay in user-owned XDG locations, the local user
  journal, or a private user log file; the next sections list each one and how
  to disable or delete it.

## 2. Data Wrone handles

| Data | Purpose | Where it lives | Default retention | Sent off-device? |
|---|---|---|---|---|
| Microphone audio | Capture speech for dictation or an explicit `wrone record` command | In process memory during the active utterance; `wrone record --wav PATH` writes only the path you specify | Discarded after commit/cancel or when the session ends; explicit `record` files remain until you delete them | No |
| Streaming and second-pass transcripts; read-aloud text | Local speech recognition, UI/preedit display, and reading text you select or the latest transcript | Process memory; in-memory history and latest transcript are described below | Current utterance; history limit default 100 entries (`privacy.retain_history=false` disables the history list) | No |
| LLM polish prompt and output | Optional local rewriting of a transcript | Process memory | Discarded after the request; not logged or written to disk | No (local loopback only) |
| TTS synthesized audio and cache | Local read-aloud and `wrone speak` output | Process memory; cache files under `$XDG_CACHE_HOME/wrone/tts/` (`0700` directories, `0600` files); `wrone speak --output PATH` writes the path you specify | Cache is enabled by default (`tts.cache_enabled=true`); disable it (restart required) or delete the cache directory at any time | No |
| HQ TTS prompt (optional `llama-tts` child) | High-quality Qwen3-TTS synthesis | A `0600` prompt file in a private temporary workspace under the system temp directory | Deleted with the temporary workspace after the request finishes, fails, or times out | No |
| In-memory history and latest transcript | Tray history access and the explicit "Read latest transcript" action | Daemon process memory only | Lost when the daemon exits/restarts; `privacy.retain_history=false` clears and disables the history list; the latest transcript stays only for the explicit tray action | No |
| Configuration and environment | Settings, paths, optional `llm.api_key`, and `daemon.env` loaded by the systemd user service | `$XDG_CONFIG_HOME/wrone/config.toml` (`0600`) and `$XDG_CONFIG_HOME/wrone/daemon.env` (`0600`; may contain environment values you add) | Until you edit/delete them or run `uninstall-user.sh --purge-data` | No |
| Model files and manifest | Local ASR, TTS, and optional LLM models | `$XDG_DATA_HOME/wrone/models/` and `$XDG_DATA_HOME/wrone/models.toml`; models are not in the package or Git; downloads keep resumable staging under `.downloads/` (`0700`) and record `download.json` (profile, source, hashes) | Until you delete them; staging is removed on success or checksum failure, or kept for resume after a failed download | Model download requests contact the download host; model files are never uploaded |
| Runtime IPC state | Local daemon/client communication | `$XDG_RUNTIME_DIR/wrone/` (`0700`), `daemon.sock` and `daemon.pid` (`0600`) | Ephemeral for the login session | No |
| Application logs | Diagnostics, status, timing, error codes | Your local systemd user journal (service), stderr in foreground mode, or `$XDG_CACHE_HOME/wrone/daemon.log` (`0600`) for `wrone daemon` background mode | Controlled by your local journald configuration or filesystem; no content logs | No |
| Model download request metadata | Fetching a model file you requested | Handled by the remote download host (ModelScope or your mirror) | Controlled by that host | Yes: standard HTTP request data (see §3) |
| Local files you explicitly request | `wrone record --wav`, `wrone transcribe --wav`, `wrone speak --output`, `wrone bench --json-out`, `wrone models bundle create --output`, shell completions | Paths you pass on the command line, or stdout | Until you delete them | No |
| Installed files, locale catalogs, docs | Installation, localization, library and license files | User-level XDG paths plus `~/.local/bin` and `~/.local/lib/wrone`, or system paths under `/usr` for the `.deb` (see §4) | Until uninstalled | No |

### Content-free logging

By default, Wrone logs only content-free operational details such as lengths,
character counts, timings, states, and error codes. It does not log audio,
transcript text, prompts, or API keys. `WRONE_LOG=debug` enables more verbose
diagnostics; `WRONE_LOG=trace` can also include internal details from
third-party libraries and is not recommended for production. `wrone config
get|list` prints `llm.api_key` as `<redacted>`, and the local `llama-server`
API key is redacted in debug output.

`privacy.log_transcripts` defaults to `false`. Current releases have no code
path that writes transcript content to logs even if this compatibility switch
is enabled, but leaving it `false` is recommended. Redact paths, tokens, and
personal data before sharing any log or `wrone doctor` output.

## 3. Network activity

- **No background network calls.** Wrone does not include an update checker,
  telemetry endpoint, cloud speech recognizer, cloud TTS service, or remote
  analytics SDK. It does not require an internet connection for dictation,
  rewriting, read-aloud, or settings.
- **Explicit model downloads.** Running `wrone models download <profile>`
  invokes the system `curl` tool (`-q`, so no curl config file is read) to
  request files declared in its model manifest (installed from
  `framework/models.toml`) from `modelscope.cn` or an HTTPS mirror/base URL you
  specify. Download bases must use HTTPS; plain HTTP is accepted only for
  loopback test fixtures. The request limits redirects to HTTPS (at most 5),
  requires TLS 1.2 or newer, verifies file size and SHA-256, and does not
  include your audio, transcripts, prompts, configuration, or API key. Like any
  HTTP request, the download host receives standard request metadata such as
  your IP address, requested URL path, and HTTP headers; any proxy configured
  for `curl` also handles the request. The host's own privacy policy applies.
  For a fully offline install, use `wrone models bundle import` or `wrone
  models import` with files you already have.
- **Managed `llama-server` sidecar only.** When local polishing is enabled,
  Wrone starts a user-supplied `llama-server` binary on a loopback-only address
  (`127.0.0.1`/loopback; default port `0` lets the kernel choose, or the
  configured port), with a per-launch random API key unless you configured
  `llm.api_key`, and with `--no-webui`. Non-loopback hosts and URLs are
  rejected, and `llm.extra_args` cannot override the host, port, API key, or
  web-UI safety flags. Its output is validated and falls back to the raw
  transcript on timeout or validation failure. You are responsible for any
  third-party sidecar binary and model you supply.
- **Optional HQ TTS is local.** The high-quality TTS tier runs a user-supplied
  `llama-tts` binary as one short-lived child process per request, not as a
  network server. The text is written to a `0600` prompt file in a private
  temporary workspace instead of argv, and stderr is redacted.
- **Downloads and release installation are user commands.** The commands in
  the README (`git clone`, `gh release download`, `curl`, etc.) contact GitHub
  or the model host only when you run them. Those hosts have their own privacy
  policies; Wrone does not receive the data they collect.
- **No third-party data sharing.** The project does not sell, rent, share, or
  disclose user data. There are no advertising or analytics SDKs, and no
  project-operated servers that store user data.

## 4. Local storage, permissions, and system integration

Wrone runs as your normal desktop user and does not require root or setuid
privileges at runtime. The user-level installer writes only the files recorded
in its manifest:

- `~/.local/bin/{wrone,wrone-daemon,wrone-ibus,wrone-tray,wrone-settings}`
- `~/.local/lib/wrone/` (bundled sherpa-onnx runtime libraries, when present)
- `$XDG_CONFIG_HOME/wrone/config.toml` and `daemon.env` (`0600`, created only
  if missing; `config.toml` may contain `llm.api_key`)
- `$XDG_DATA_HOME/wrone/` (models, `models.toml`, `config.toml.example`,
  `daemon.env.example`, `locale/<lang>/LC_MESSAGES/wrone.mo`,
  `install-manifest.txt`, and downloaded-model staging)
- `$XDG_DATA_HOME/ibus/component/wrone-ibus.component.xml`
- `$XDG_CONFIG_HOME/systemd/user/{wrone-daemon.service,wrone-tray.service}` and
  the IBus session drop-in `org.freedesktop.IBus.session.GNOME.service.d/wrone-component.conf`
- `$XDG_DATA_HOME/doc/wrone/` (README, `PRIVACY.md`, licenses, copyright)
- `$XDG_CACHE_HOME/wrone/tts/` (`0700` directory, `0600` cache files) and
  `$XDG_CACHE_HOME/wrone/daemon.log` (`0600`, background daemon mode)
- `$XDG_RUNTIME_DIR/wrone/` (`0700` directory, `0600` socket/pid; ephemeral)

If you install the `.deb` package, system files live under `/usr` (binaries in
`/usr/bin`, runtime libraries in `/usr/lib/wrone`, systemd user units in
`/usr/lib/systemd/user`, IBus component in `/usr/share/ibus/component`,
locale catalogs in `/usr/share/locale`, examples in `/usr/share/wrone`, and
docs in `/usr/share/doc/wrone`). User configuration, cache, runtime state, and
models still live in the same user XDG directories described above.

System integration and permission boundaries:

- **Microphone:** Wrone opens PipeWire capture (via `pw-record`, or the
  configured `audio.capture_command`) only for an active dictation or an
  explicit `wrone record` command. It does not register a global shortcut or
  portal, does not start recording automatically when a field gains focus, and
  stops capture at the end of a sentence or when continuous dictation is
  stopped or cancelled. Audio is consumed locally by the ASR engine and is not
  saved by the daemon.
- **IBus:** Wrone runs as an IBus input-method engine. It receives input
  context events needed for dictation, commits finalized text through IBus to
  the focused application, and uses IBus surrounding-text context for
  read-aloud selection. It does not use the clipboard as a commit path or read
  or write clipboard contents. Surrounding text and the latest transcript stay
  in process memory and are not logged or persisted.
- **Sensitive fields:** For fields flagged by the application as
  password/PIN/private/hidden text, Wrone allows single-sentence raw dictation:
  no partial preedit is emitted, the text is not sent through LLM rewriting or
  added to transcript history or the latest-transcript memory, and only the
  final ASR text is delivered when you commit the utterance. Continuous
  dictation is permanently unavailable in sensitive fields and terminals, and
  is restricted to applications on the `ime.continuous_apps` allowlist.
- **Local services:** The tray uses the desktop StatusNotifierItem/DBusMenu
  D-Bus interfaces, the settings window uses GTK 4/Adwaita locally, and
  services run as systemd user units. Wrone does not grant itself additional
  permissions or modify system-wide configuration during a user-level install.

## 5. Your choices and deletion

- **Turn off history:** Edit `privacy.retain_history` to `false` with
  `wrone config set privacy.retain_history false` (or in `config.toml`), then
  restart the daemon; or change it in the settings window while the daemon is
  running, which applies this switch immediately and clears the in-memory
  history list. `privacy.history_limit` (default 100) takes effect on the next
  daemon start. The explicit "Read latest transcript" tray action still keeps
  the most recently committed utterance in process memory (never logged or
  persisted, dropped on restart).
- **Turn off the TTS cache:** `wrone config set tts.cache_enabled false`, then
  restart the daemon, then remove `$XDG_CACHE_HOME/wrone/tts/` if you want to
  delete existing synthesized audio. Cache files contain synthesized speech,
  not raw microphone audio.
- **Avoid network downloads:** Do not run `wrone models download`; use
  `wrone models bundle import` or `wrone models import` with local files
  instead.
- **Remove or rotate the LLM API key:** Run `wrone config unset llm.api_key`,
  edit `config.toml`, or delete the file, then restart the daemon. If a key may
  have been exposed, rotate it with its provider.
- **Remove the installation:** `bash scripts/uninstall-user.sh` removes only
  installer-owned files from the manifest and preserves configuration, cache,
  and models by default. `bash scripts/uninstall-user.sh --purge-data`
  additionally removes `$XDG_CONFIG_HOME/wrone`, `$XDG_CACHE_HOME/wrone`,
  `$XDG_STATE_HOME/wrone`, `$XDG_RUNTIME_DIR/wrone`, and `$XDG_DATA_HOME/wrone`
  (models, locale catalogs, examples, and the install manifest; symlinks are
  removed without touching their targets). A system-package removal
  (`apt remove wrone`) removes the system package only; per-user files remain
  until you remove them with the uninstaller. Remove
  `$XDG_CACHE_HOME/wrone/daemon.log` and clear or rotate local journal logs
  according to your own systemd-journald settings.
- **Model licenses:** Model weights are third-party assets with their own
  licenses and terms (recorded in `framework/models.toml`, in `download.json`
  for downloaded models, and in bundle license files). Review them before use;
  this policy covers Wrone's software behavior, not the model provider's
  practices.

## 6. Security and residual risks

Wrone uses private permissions (`0600` files, `0700` runtime/cache
directories), a loopback-only local LLM sidecar, content-free logs, SHA-256
verification for model files, and output validation with raw-text fallback. The
Wrone runtime does not use shell execution for capture or model subprocesses.

The trust boundary is your logged-in OS user. Same-UID processes may be able to
connect to the local IPC socket, read your `0600` configuration, logs, or TTS
cache, inspect the local `llama-server` command line (including its per-launch
API key) via `/proc`, or read process memory/crash dumps; a same-UID process
could also access the temporary HQ TTS prompt file while a request runs. Model
integrity relies on the local SHA-256 manifest rather than a cryptographic
signature, and third-party `trace`-level logs have not been individually
audited. For higher-sensitivity use, use a separate OS user or sandbox, disk
encryption, disable the TTS cache and history, and avoid `WRONE_LOG=trace`.
Full details and residual risk IDs are in
[`framework/docs/PROJECT-000/03-security.md`](framework/docs/PROJECT-000/03-security.md).

## 7. Changes and contact

This policy is versioned with the repository. The latest version is always
[`PRIVACY.md`](https://github.com/bilidoger-nicetomeetyou/wrone/blob/main/PRIVACY.md);
the commit history records changes, and material changes will be noted in the
release notes. The project does not operate user accounts or collect personal
data, so there is no account to close or project-side data export to request.

For privacy questions that do not contain sensitive details, open an issue at
<https://github.com/bilidoger-nicetomeetyou/wrone/issues>. For a vulnerability
or a report involving personal data, audio, transcripts, keys, or paths, follow
[`SECURITY.md`](SECURITY.md) and use private vulnerability reporting instead of
a public issue. Please never post real audio, transcripts, API keys, or
unredacted logs publicly.
