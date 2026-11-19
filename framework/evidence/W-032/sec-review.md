# W-032 Independent Security Review — v1.0.0 GA candidate

- **Reviewer:** DeepSeek V4.1 Flash Free (OpenCode), non-author reviewer
- **Date:** 2026-11-19
- **Target:** `fafb51ef0d79d607bc20c0d75ffd89acef4fd876` (`release(w-032): prepare v1.0.0 GA candidate [W-032]`), branch `release/w-032-ga`
- **Worktree:** `/home/user/.local/share/opencode/worktree/4d7d0f/release-w-032-ga`
- **Scope:** F-01/F-02/F-03/F-04/F-06/F-07, IPC authentication and permissions, focus-triggered dictation exclusion, clipboard/injection paths, release signing and provenance.
- **Method:** read-only review of source, frozen baseline, ADRs, release scripts and existing evidence. Commands used were file reads, `git show/diff/log/status`, `grep`/`rg`, and short inspection commands only. No builds, tests, soak runs, VM runs, or product code changes were made. Nothing was committed.
- **Tree state:** `git diff --name-only fafb51e` contains only `README.md`, `RELEASE-NOTES.md`, `framework/**` and generated evidence; no `crates/**`, `scripts/**`, `packaging/**`, `Cargo.toml` or `Cargo.lock` product change. The review applies to commit `fafb51e`.
- **Verdict:** **No GA-blocking product security vulnerability was found in `fafb51e`.** The freeze-clause security properties below pass code inspection. GA is nevertheless **not approvable**: GA signing is `NOT_RUN` (B-009 key absent, artifact unsigned), the independent-review ARCH decision file is missing, and the known W-009/W-025/W-028/W-029 evidence blockers remain. One Medium release-provenance finding (M-1) must be fixed before the signing ceremony.

## 1. Freeze-clause results

| Clause | Result | Basis |
|---|---|---|
| **F-01** IBus is the only text submit path | **PASS** | The IME emits IBus `CommitText` only (`crates/wrone-ime/src/service.rs:440-446`). No `clipboard`, `wl-copy`, `xclip`, `xsel`, `ydotool`, `uinput`, `wtype`, `arboard` or `enigo` references were found in `crates/`, `packaging/` or `scripts/`. |
| **F-02** Fully offline, explicit failure | **PASS** | Real daemon assembly refuses to fall back to mock without an explicit `--mock` (`crates/wrone-core/src/runtime.rs:734-744`). Missing ASR/TTS model directories return `WroneError::ModelMissing` with searched paths (`runtime.rs:1147-1180`). TTS `high` hard-fails when HQ preflight fails; `auto` downgrade is explicit and warning-logged (`crates/wrone-tts/src/quality.rs:139-190`, `:212-223`). No system/cloud ASR or TTS fallback was found. |
| **F-03** Privacy defaults and permissions | **PASS** | Runtime dir is 0700 and the socket is 0600 (`crates/wrone-foundation/src/paths.rs:37-49`, `:74-80`; `crates/wrone-core/src/daemon.rs:135-153`, `:212-217`). Logs carry character counts, not transcript/prompt text (`crates/wrone-core/src/pipeline.rs:715-722`; `crates/wrone-foundation/src/logging.rs:18-27`). Privacy defaults are `log_transcripts=false`, `retain_history=true` (memory only, limit 100) (`crates/wrone-foundation/src/config.rs:141-151`). TTS cache files are 0700/0600 (`crates/wrone-tts/src/cache.rs:102-118`). Caveat L-4: TTS cache is on by default and stores synthesized speech. |
| **F-04** No inference on IBus/D-Bus/main thread | **PASS** | Dictation runs on a dedicated audio worker thread (`crates/wrone-core/src/runtime.rs:365-368`); the HQ second ASR pass uses a dedicated thread with a timeout (`crates/wrone-core/src/pipeline.rs:566-573`); IBus effect emission runs on its own async task (`crates/wrone-ime/src/service.rs:295-300`). Caveat L-6: TTS synthesis runs inline on the daemon IPC task rather than a dedicated TTS worker; no IBus/D-Bus/UI thread is blocked. |
| **F-06** LLM has no side effects; validate and fall back | **PASS** | Fixed post-processing prompt with no tools (`crates/wrone-llm/src/prompt.rs:5-16`); loopback-only base URL and `no_proxy` (`crates/wrone-llm/src/rewriter.rs:85-89`, `:276-294`); reserved `llama-server` flags cannot be overridden (`crates/wrone-llm/src/server.rs:470-500`). `sanitize_output` rejects code fences, assistant-style output, language flips, length explosion, and non-subsequence rewrites (`crates/wrone-llm/src/validate.rs:17-56`). Timeout/error/validator rejection falls back to the raw transcript (`crates/wrone-core/src/pipeline.rs:758-777`). Caveats L-5 (voice-command claim) and L-7 (control characters). |
| **F-07** llama-server loopback isolation | **PASS** | Host is validated to loopback (`crates/wrone-llm/src/server.rs:462-466`) and the spawn arguments hardcode `--host 127.0.0.1`, `--no-webui`, and `--api-key` (`server.rs:435-452`). Default `llm.port = 0` (kernel-assigned) and `llm.api_key = None` generate a 128-bit key from `/dev/urandom` (`crates/wrone-foundation/src/config.rs:99-100`; `crates/wrone-llm/src/server.rs:58-80`, `:508-518`). Caveats L-2 (port/key can be pinned in config) and L-3 (key is visible in argv). |
| **F-13** No silent TTS downshift | **PASS** | `high` is a hard error when HQ preflight fails; `auto` records a visible downgrade reason and emits a notice. No system TTS engine is constructed (`crates/wrone-tts/src/quality.rs:139-190`, `:212-223`). |
| **Release signing / provenance** | **NOT_RUN (GA gate cannot pass)** | No GA key/signature. `dist/SHA256SUMS` is unsigned and `dist/` contains no `.asc`, public key, or fingerprint. `release-check.sh --ga` requires `WRONE_SIGNING_KEY` (`scripts/release-check.sh:100-110`); `W-030` rejects the local preview key (`framework/evidence/W-030/verify.sh:101-108`). See section 4 and M-1. |

## 2. IPC authentication and permissions

- **Permissions: PASS.** The XDG runtime directory is forced to 0700 (`paths.rs:48`, `:74-80`). After `UnixListener::bind`, the socket is chmod 0600 (`daemon.rs:150-153`, `:212-217`). Stale-path handling removes only an existing socket, never an arbitrary file (`daemon.rs:135-149`). The pid file is 0600 (`runtime.rs:1345-1362`).
- **Protocol: PASS.** The daemon rejects a wrong protocol version (`crates/wrone-foundation/src/ipc.rs:166-170`; tested at `daemon.rs:817-829`). Both daemon and IME readers enforce a 1 MiB per-line cap (`ipc.rs:18`; `daemon.rs:22-61`; `wrone-ime/src/ipc.rs:24-62`), preventing the unbounded-line DoS fixed in W-026.
- **Peer authentication: Low risk / documented residual.** There is no `SO_PEERCRED`/`UCred` check; the socket permissions are the only gate. A same-UID process can therefore `StartDictation`, `SetConfig`, `Speak`, `Shutdown`, and receive the broadcast `Event::FinalText` stream (events are forwarded to every connection at `daemon.rs:250-290`, map at `:520`). This is the documented W-020 R-01 trust boundary and is not a cross-user vulnerability. Defense in depth: check peer credentials and reject anything outside the daemon's UID; consider restricting `Shutdown`/`SetConfig` to an authenticated client.

## 3. Focus exclusion (ADR-013)

**PASS.** The exclusion is implemented and fails closed:

- Excluded IBus purposes/hints: `PASSWORD` (8), `PIN` (9), `TERMINAL` (10), `PRIVATE` (bit 11), `HIDDEN_TEXT` (bit 12) — `crates/wrone-ime/src/lib.rs:37-43`, `:130-132`.
- A context that was allowed and then becomes excluded revokes an active session, clears preedit, increments the focus epoch, and sends `Cancel` (`lib.rs:679-701`).
- Context/engine cache overflow fails closed (`lib.rs:731-760`, `:781-790`).
- A late `FinalText` is committed only when the session is still active and the engine/context/epoch still match (`lib.rs:889-912`, `:938-967`). The IBus layer additionally queries `CurrentInputContext` with a 250 ms timeout before `CommitText`, re-checks the epoch after the query, and drops the commit on mismatch/timeout (`crates/wrone-ime/src/service.rs:33`, `:341-360`).
- Residual risk: ADR-013 documents the unavoidable check-to-signal TOCTOU window, bounded to at most one already-generated commit per dictation. `UpdatePreedit` is not covered by the `CurrentInputContext` query; it cannot insert committed text. This is accepted in ADR-013, not a new finding.
- Known boundary: a client that never reports `ContentType` is treated as `FREE_FORM`; ADR-013 (`framework/docs/adr/ADR-013-focus-triggered-dictation.md:62-63`) accepts this because exclusion can only be as good as the application's IBus metadata. The cache-inheritance and fail-closed rules above reduce, but cannot eliminate, that risk.

## 4. Release signing and provenance

**Status: NOT_RUN for the GA signature; GA gate cannot pass.**

- The candidate artifact is `dist/wrone_1.0.0_amd64.deb`, sha256 `da00c21339481febfcdf1e53bc4513910b587731b4d692535c886dd7191fe680`, matching `dist/wrone-1.0.0-release-manifest.txt` (`channel: ga`, `commit: fafb51e`). The manifest and SBOM are present and internally consistent.
- `dist/SHA256SUMS` covers only the `.deb`; there is no `SHA256SUMS.asc`, `wrone-release-key.asc`, or `wrone-release-key.fingerprint`. The GA signature stage is therefore `NOT_RUN`.
- B-009 is unresolved: the only usable key recorded by W-032 is the local preview key (`EEFCD019…`, UID contains `local preview`). `W-030` explicitly refuses it for GA (`framework/evidence/W-030/verify.sh:101-108`), and the one-off dry-run key (`2088446BFB744BDE9FC6FD4D6CEEED662302DC11`) is explicitly not a trust anchor.
- `scripts/release-check.sh --ga` sets `--require-signature` and fails without `WRONE_SIGNING_KEY` (`scripts/release-check.sh:100-110`), so the current tree cannot produce a GA `PASS`.
- **Reproducibility:** W-032 README claims two clean builds and `dist` byte-identity, but `framework/evidence/W-032/repro/` is absent (only `capture-repro.sh` is present). `W-032/verify.sh` would report `NOT_RUN` for the pinned two-build hashes. I could not independently rebuild under the read-only constraint, so the claim is **evidence-based, not independently verified**.
- **Supply chain evidence:** `framework/evidence/W-026/audit-latest/supply-chain-report.json` reports `PASS=12 FAIL=0 NOT_RUN=0`; `cve-report.json` reports 0 vulnerabilities; the SBOM has 154 components (151 Rust + 3 native). This is existing evidence, not a rerun.
- **M-1 (Medium, release gate):** The GA signature verifier derives its expected fingerprint from the same artifact bundle it is verifying. `framework/evidence/W-032/verify.sh:276-290` reads `dist/wrone-release-key.fingerprint` and passes it to `verify-release.sh`; `scripts/verify-release.sh:27`, `:69-71`, `:160-163` only compares the signature fingerprint with that supplied value. Only the known preview key is rejected (`W-032/verify.sh:282-283`). A bundle whose key, signature, fingerprint, `SHA256SUMS` and manifest were all replaced together would pass, and the gate cannot prove the signer is the B-009 key. **Fix before signing:** require an out-of-band pinned GA fingerprint (for example `WRONE_RELEASE_FINGERPRINT` from the release ceremony, or a committed `framework/evidence/W-030/ga-key.fingerprint`), fail if it is unset or mismatched, and add a tamper test with a different non-preview key.

## 5. Findings by severity

### Medium

**M-1 — GA signature trust anchor is not pinned.** See section 4. This is a release-provenance gap, not a shipped-code vulnerability. It does not change the current GA verdict because signing is already blocked by B-009, but it must be fixed before the GA signing ceremony.

### Low

**L-1 — No IPC peer-credential check.** Permissions are correct (0700/0600), but the daemon does not verify `SO_PEERCRED`; same-UID clients can use all IPC operations and receive final text. Documented as W-020 R-01. Add peer-credential validation and consider restricting destructive operations.

**L-2 — F-07 random-port/per-start-key wording is weaker than configuration permits.** `LlamaServerConfig::from_app_config` accepts a configured `port` and `api_key` (`crates/wrone-llm/src/server.rs:58-80`), although the defaults are `0`/`None` (`crates/wrone-foundation/src/config.rs:99-100`). A user can pin a fixed port and a static key. The loopback and API-key properties remain, so this is not a cross-user exposure, but the default/GA path should enforce port 0 and key generation (or the deviation must be documented).

**L-3 — API key is passed in `llama-server` argv.** `--api-key <key>` (`crates/wrone-llm/src/server.rs:435-441`) is readable by same-UID processes via `/proc/<pid>/cmdline`; this is the known W-020 R-02 residual. Prefer `--api-key-file` (currently reserved against user overrides at `server.rs:470-500`) or an inherited file descriptor/environment mechanism if upstream supports it.

**L-4 — TTS cache stores synthesized speech by default.** `tts.cache_enabled` defaults to `true` (`crates/wrone-foundation/src/config.rs:133`), and the cache writes WAV files with 0700/0600 permissions (`crates/wrone-tts/src/cache.rs:102-118`). "Read latest transcript" therefore persists a derivative of the transcript on disk. This is documented in W-020 R-03 and can be disabled, but a strict F-03 reading ("no audio by default") would prefer `false` or an explicit first-use notice.

**L-5 — F-06 documentation claims a voice-command parser that does not exist.** `crates/wrone-llm/src/lib.rs:6` and `framework/docs/PROJECT-000/03-security.md:51`, `:155` state that core deterministically parses voice commands before the LLM. No such parser exists in `crates/wrone-core` (searches for voice-command/parse-command symbols found only config/test paths). There is no spoken-command feature, so no command reaches the LLM and the security property is not violated; the documentation is inaccurate. Either implement the parser with tests or remove the claim.

**L-6 — TTS synthesis is synchronous on an IPC task.** `Request::Speak` calls `pipeline.speak_text` inline (`crates/wrone-core/src/daemon.rs:411-414`), which calls `engine.synthesize` inline (`crates/wrone-core/src/pipeline.rs:837`) on the daemon's 2-worker Tokio runtime (`runtime.rs:1204`). An HQ first synthesis of 15.1 s (W-031) can occupy one IPC worker for that duration. `StopSpeaking` on another connection still returns quickly (0.8 ms evidence), and no IBus/D-Bus/UI thread is blocked, but this is a literal deviation from "ASR/TTS each own an independent worker thread". Prefer `spawn_blocking` or a dedicated TTS worker.

**L-7 — LLM output validator permits control characters.** `sanitize_output` (`crates/wrone-llm/src/validate.rs:17-56`) checks code fences, assistant prefixes, length, language shape and an alphanumeric subsequence; it never rejects C0/C1 control characters. A local model or prompt-injected output containing ESC/CSI could pass if its alphanumeric content is a subsequence, and `CommitText` (`crates/wrone-ime/src/service.rs:440-446`) delivers it to the focused application. Automatic focus dictation excludes `TERMINAL` (`crates/wrone-ime/src/lib.rs:130-132`), which reduces terminal-injection risk, but manual or IPC-triggered dictation in a terminal remains possible. Reject `char::is_control` (and bidi format characters), or allow only newline/tab, with regression tests.

### Info

**L-8 — IME reconnect has no backoff after an accepted connection closes.** `crates/wrone-ime/src/ipc.rs:100-140` sleeps `RECONNECT_DELAY` only when `connect()` fails; if the daemon accepts and immediately closes, the client loops without delay. This is a resilience issue, not a cross-user attack. Sleep/backoff on `ConnectionLost` too.

**L-9 — `privacy.log_transcripts` is exposed but unused.** The UI and config expose "Log transcripts" (`crates/wrone-ui/src/settings/gtk_ui.rs:354`, `wrone-foundation/src/config.rs:141`), but no logging path reads it; only configuration apply, the settings-form round-trip, and tests reference it. Toggling it does not log transcripts, so there is no leak, but the privacy control is misleading. Implement content logging with explicit consent/redaction or remove the switch.

## 6. GA blockers (not all security findings)

1. **B-009 / GA signature:** no non-preview GA key, no GA signature, `dist` unsigned; `release-check.sh --ga` cannot pass. This is the primary release blocker.
2. **M-1:** pin the expected GA fingerprint outside the `dist` bundle and add a negative test before signing.
3. **W-009:** 20 human bilingual CER recordings/reference texts are still missing; CER must remain `NOT_RUN`.
4. **W-028:** the 8 h soak is still running; real-GPU long-run VRAM growth is also `NOT_RUN`.
5. **W-025:** the GA-package downgrade/restart/journal matrix is not fully replayed.
6. **W-029:** the real internal mirror remains `NOT_RUN` (offline bundle and ModelScope are already covered).
7. **Independent-review decision:** `framework/evidence/W-032/verify.sh:261-273` requires both this `sec-review.md` and an ARCH `sec-review-decision.md` containing `GA-BLOCKING: none`. This report alone leaves W-032 at `NOT_RUN`; ARCH must record its decision.
8. **Reproducibility evidence:** commit the two-build hashes under `framework/evidence/W-032/repro/` and rebuild/re-verify after the final source freeze (documentation commits change `SOURCE_DATE_EPOCH` and therefore the artifact).

## 7. Read-only and independence statement

This review was performed read-only against commit `fafb51e`. I did not modify product code, release scripts, packaging, tests, or any tracked file; I did not build, test, soak, or commit. The only file written is this untracked report. I am not an author of the reviewed change and have no stake in the release outcome. Findings are based on code inspection and the repository's existing evidence; checks I could not independently execute are marked `NOT_RUN`, not `PASS`.

**Reviewer model:** DeepSeek V4.1 Flash Free, via OpenCode.
