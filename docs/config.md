# Configuration reference

Wrone reads a single TOML file, `$XDG_CONFIG_HOME/wrone/config.toml` (usually
`~/.config/wrone/config.toml`), created with mode `0600`. Inspect and edit it
through the CLI:

```bash
wrone config list                       # every key and its effective value
wrone config get llm.timeout_ms         # one value
wrone config set llm.timeout_ms 900     # write one value (atomic, validated)
wrone config unset audio.device         # clear an optional value
```

The flat list printed by `wrone config list` is the source of truth for the
keys below; each key appears exactly once here. Defaults are the values from
`WroneConfig::default()` when the file (or a section) is absent. The type is
inferred from the current value, so `config set` keeps numbers as numbers,
booleans as booleans, and accepts a string for an optional (`null`) field.
Arrays use JSON syntax, for example `'["--no-webui","--threads","4"]'`.

`llm.api_key` is printed as `<redacted>` by `config get` and `config list`; the
real value stays in the `0600` file.

## Apply mode

"Hot" means the running daemon can apply the change without a restart through
the settings window (`SetConfig`, see
[ADR-015](../framework/docs/adr/ADR-015-runtime-config-hot-apply.md)). "Restart"
means the value is written to the file and validated, but the running daemon
keeps the old value until it is restarted. Only these six keys are hot-applied:

`asr.endpoint_silence_ms`, `tts.quality`, `tts.voice`, `tts.speed`,
`privacy.log_transcripts`, `privacy.retain_history`

Every other key is restart-required. Any new key is restart-required unless it
is deliberately added to the allowlist. `wrone config set` writes the file
directly and never goes through `SetConfig`, so even a hot key needs the
settings window (or a daemon restart) to reach a running daemon.

## Keys

| Key | Type | Default | Allowed values / range | Apply | Notes |
|---|---|---|---|---|---|
| `audio.capture_command` | string | `pw-record` | command name or path | restart | Audio capture runs as a subprocess with array arguments, never a shell string. |
| `audio.device` | string or null | `null` | PipeWire device name, or null for the default | restart | Optional; `config unset audio.device` clears it. |
| `audio.sample_rate` | integer | `16000` | 8000 to 48000 | restart | Must match the capture source; validated on load and save. |
| `audio.max_recording_seconds` | integer | `60` | 1 to 600 | restart | Upper bound for one dictation. |
| `audio.vad_enabled` | boolean | `true` | `true` / `false` | restart | Voice activity detection trims silence during capture. |
| `asr.backend` | string | `sherpa` | `sherpa` | restart | Local ASR engine; there is no cloud fallback. |
| `asr.profile` | string | `asr-zh-en-streaming` | model profile id | restart | Selects the streaming Chinese/English model. |
| `asr.model_dir` | string or null | `null` | directory path, or null | restart | Path to the ASR model; when null the installed model for the profile is used. |
| `asr.language` | string | `auto` | free-form; `auto`, `zh`, `en` are the usual values | restart | Used by the offline/sensevoice engines; the streaming bilingual model detects language itself. |
| `asr.num_threads` | integer | `2` | 0 to 65535 (values below 1 are treated as 1) | restart | More threads use more CPU. |
| `asr.endpoint_silence_ms` | integer | `600` | 0 to 4294967295 (milliseconds) | hot | Silence after speech that ends an utterance; applied on the next dictation. |
| `asr.quality` | string | `balanced` | `fast`, `balanced`, `high` | restart | `fast` uses the streaming final only; `balanced` and `high` add a second pass with a larger time budget. |
| `llm.enabled` | boolean | `true` | `true` / `false` | restart | Turns transcript polishing on or off. |
| `llm.server_binary` | string | `llama-server` | command name or path | restart | Locally built `llama-server` binary. |
| `llm.model` | string or null | `null` | file path, or null | restart | GGUF model for polishing; a missing model is an explicit error. |
| `llm.mmproj` | string or null | `null` | file path, or null | restart | Optional multimodal projection file. |
| `llm.host` | string | `127.0.0.1` | loopback only (`127.0.0.1`, `::1`, `localhost`, other loopback addresses) | restart | Non-loopback hosts are rejected so the server is never exposed to the network. |
| `llm.port` | integer | `0` | 0 to 65535 | restart | `0` lets the daemon pick a random loopback port. |
| `llm.api_key` | string or null | `null` | free text, or null | restart | When null the daemon generates a random key. Redacted in CLI output; stored in the `0600` config file. Never paste it into an issue or log. |
| `llm.timeout_ms` | integer | `1500` | 100 to 10000 | restart | Polishing timeout; on timeout the original transcript is kept. |
| `llm.max_tokens` | integer | `256` | 1 to 4096 | restart | Output cap for the polish step. |
| `llm.gpu_layers` | integer | `99` | 0 to 65535 | restart | GPU layers offloaded by `llama-server`; `0` is CPU only, more than the model has is clamped. |
| `llm.ctx_size` | integer | `4096` | 512 to 32768 | restart | Context window of the sidecar; keep it small to fit the VRAM budget. |
| `llm.extra_args` | array of strings | `[]` | JSON array of extra `llama-server` arguments | restart | Flags that override `--host`, `--port`, `--api-key`, `--webui` and similar safety flags are rejected. |
| `tts.enabled` | boolean | `true` | `true` / `false` | restart | Turns read-aloud on or off. |
| `tts.backend` | string | `sherpa-kokoro` | `sherpa-kokoro` | restart | Local TTS engine; there is no system or cloud fallback. |
| `tts.profile` | string | `tts-kokoro-zh-en` | model profile id | restart | Selects the TTS model. |
| `tts.quality` | string | `balanced` | `fast`, `balanced`, `high`, `auto` | hot | `fast`/`balanced` use Kokoro; `high` uses Qwen3-TTS and fails hard when unavailable; `auto` downgrades visibly. A quality change rebuilds the engine when idle. |
| `tts.model_dir` | string or null | `null` | directory path, or null | restart | Path to the TTS model directory. |
| `tts.voice` | string or null | `null` | voice name supported by the model, or null for the default | hot | Used by the next read-aloud request. |
| `tts.speed` | float | `1.0` | 0.5 to 2.0 | hot | Playback speed for the next read-aloud request. |
| `tts.cache_enabled` | boolean | `true` | `true` / `false` | restart | Caches synthesized audio under `$XDG_CACHE_HOME/wrone/tts/` (files `0600`, directory `0700`). Disable it if you do not want speech kept on disk. |
| `privacy.log_transcripts` | boolean | `false` | `true` / `false` | hot | Compatibility switch; defaults to `false`, and current releases have no code path that logs transcript content even when enabled. Leave it `false` and scrub paths/tokens before sharing logs. |
| `privacy.retain_history` | boolean | `true` | `true` / `false` | hot | Keeps the in-memory transcript history (never written to disk). Turning it off clears the history immediately; the submitted `history_limit` applies to re-enabling only after a restart. |
| `privacy.history_limit` | integer | `100` | 0 to 10000 | restart | Maximum entries in the in-memory history. `0` disables it. |

## Privacy notes

See [`PRIVACY.md`](../PRIVACY.md) for the full English privacy policy and data
table.

- Audio, transcripts, and prompts stay on the machine. There is no cloud ASR or
  TTS fallback (F-02).
- History is memory only and disappears when the daemon exits. Audio and
  transcript content are not written to disk; synthesized speech is cached only
  when `tts.cache_enabled` is on, and logs stay content-free by default.
- `llm.api_key` and the whole config file are secrets-grade: the file is
  `0600`, and the CLI redacts the key.
- `llm.host` must be loopback, and the daemon always binds the local
  `llama-server` to a loopback address.
