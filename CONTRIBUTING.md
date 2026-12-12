# Contributing to Wrone

Wrone is an offline voice input method for Ubuntu. It commits text through
IBus, runs streaming Chinese/English speech recognition locally, optionally
polishes the transcript with a local llama.cpp server, and can read text aloud
with a local TTS engine. Audio, transcripts, and prompts stay on the machine.

Thank you for helping. This project is maintained by one person, so response
times are best effort. Clear reports and small, focused pull requests are the
fastest way to get a change merged.

## Before you start

- Read the [README](README.md), [AGENTS.md](AGENTS.md), and the
  [architecture](framework/docs/PROJECT-000/02-architecture.md) and
  [security](framework/docs/PROJECT-000/03-security.md) notes.
- For a bug, use the bug report template. For a usage question or an idea,
  use [Discussions](https://github.com/bilidoger-nicetomeetyou/wrone/discussions).
- For anything larger than a typo or a one-line fix, open an issue first and
  describe the problem and the proposed change. This avoids duplicated work.
- Never paste audio, full transcripts, prompts, secrets, tokens, personal
  data, or absolute home-directory paths into an issue, PR, or log.

## Ways to contribute

You do not need to write Rust to help.

- **Bug reports.** Reproduce on a supported platform, include the version or
  commit, the desktop/compositor, and redacted logs.
- **Testing on real hardware.** Reports from AMD, Intel, and NVIDIA systems,
  different Ubuntu releases, X11, and non-GNOME Wayland compositors are
  valuable. State what was tested and what was not.
- **Documentation.** Fix unclear install steps, add troubleshooting notes,
  or improve the English docs. The README also has a Chinese section.
- **Translations.** The settings UI is currently English-only. Translation
  infrastructure is not set up yet; do not start a translation branch until
  the maintainers add it.
- **Code.** Start with an issue labelled `good first issue`, or ask on an
  issue before taking a larger task.
- **Packaging.** `.deb` structure, user-level install/uninstall, and
  reproducible-build checks are all useful areas.

## Development environment

The reference environment is Ubuntu 26.04 LTS, GNOME 50 Wayland, IBus 1.5.34+,
and a current stable Rust toolchain. The project builds without `sudo`; the
user-level installer writes under `$HOME`.

The repository does not pin a `rust-toolchain.toml`. Use the stable toolchain
explicitly:

```bash
git clone https://github.com/bilidoger-nicetomeetyou/wrone.git
cd wrone
RUSTUP_TOOLCHAIN=stable cargo --version
```

The default workspace build uses mock engines, so you do not need model
weights to compile or run the fast checks:

```bash
RUSTUP_TOOLCHAIN=stable cargo fmt --all -- --check
RUSTUP_TOOLCHAIN=stable cargo clippy --workspace --all-targets -- -D warnings
RUSTUP_TOOLCHAIN=stable cargo test --workspace
RUSTUP_TOOLCHAIN=stable cargo run -p wrone-cli -- selftest
bash scripts/verify-all.sh --quick
```

The full gate adds the security audit and packaging checks:

```bash
bash scripts/verify-all.sh
```

The GTK4/libadwaita settings window is behind the optional `gui` feature.
If the host has the development headers, build it directly:

```bash
bash scripts/build-gui.sh
```

If the headers are missing, the script falls back to the checked-in Docker
image. The default workspace build does not link GTK.

Real ASR/TTS/LLM engines are optional and require local model files. Models
are never committed. See the README section "设置与模型" for download,
offline-bundle, and import commands. Tests that need real models must stay
behind the `sherpa`/`llama` features or an explicit environment variable; the
default test suite must not be weakened or skipped.

## Repository map

| Path | Responsibility |
|---|---|
| `crates/wrone-foundation` | Contracts, config, IPC, paths, model manifest |
| `crates/wrone-audio` | PipeWire capture/playback, VAD, resampling |
| `crates/wrone-asr` | Streaming zipformer ASR and SenseVoice second pass |
| `crates/wrone-llm` | llama-server lifecycle, rewrite client, output validation |
| `crates/wrone-tts` | Kokoro TTS, HQ tier, cache, segmentation |
| `crates/wrone-ime` | IBus engine over zbus |
| `crates/wrone-core` | Daemon, pipeline, state, config hot-apply |
| `crates/wrone-ui` | StatusNotifierItem tray and GTK settings window |
| `crates/wrone-cli` | `wrone` command-line interface |
| `packaging/` | IBus component, systemd units, `.deb` scripts |
| `scripts/` | Build, install, release, security, and soak gates |
| `framework/` | Architecture, ADRs, task cards, freeze baseline, evidence |

## Design rules

These are product and security invariants, not style preferences. A change
that violates one needs an ADR and maintainer review before implementation.

1. **IBus is the only text-commit path.** Do not add clipboard, `ydotool`,
   `uinput`, or synthetic key injection as the primary path.
2. **Offline by default.** Do not add a silent cloud or system-engine
   fallback. Missing models must fail explicitly with a useful message.
3. **Privacy defaults.** Do not log audio, full transcripts, prompts, or API
   keys. Keep runtime directories at `0700` and sockets/config files at `0600`.
4. **Do not block input.** Inference must not run on the IBus, D-Bus, or GTK
   main thread.
5. **Models stay out of Git.** Record identity, license, size, and SHA-256 in
   the manifest; test with fixtures or environment variables.
6. **The local LLM has no side effects.** No tools, file access, or network
   actions from model output. Validate output and fall back to the raw
   transcript on failure.
7. **`llama-server` is loopback-only.** Keep the host pinned to `127.0.0.1`,
   use an ephemeral port and an API key, and pass arguments as arrays rather
   than shell strings.
8. **Do not weaken the gates.** Do not add `#[ignore]`, delete tests, relax
   thresholds, or use `#[allow(dead_code)]` to make a change pass. Fix the
   cause or write an ADR.

The full list is in [AGENTS.md](AGENTS.md) and
`framework/freeze/FROZEN-baseline.yaml`.

## Commit style

Use a short imperative subject. A scope is helpful:

```text
fix(ime): drop late commits after focus loss
docs: add troubleshooting for missing models
test(audio): cover VAD silence budget
```

Internal task-card work also includes the card ID:

```text
feat(core): apply TTS quality at runtime [W-027]
```

Keep one logical change per commit. Do not commit build output, model files,
audio, screenshots with personal data, or generated evidence logs that contain
local paths.

## Developer Certificate of Origin

This project uses the [Developer Certificate of Origin 1.1](https://developercertificate.org/),
not a contributor license agreement. Sign off every commit:

```bash
git commit -s
```

The sign-off must use your real name and a reachable address. By signing off,
you certify that you have the right to submit the contribution under the
project license. A pull request without sign-offs may be asked to amend its
commits before review. Existing history predates this policy; do not rewrite
old commits only to add sign-offs.

## Pull requests

1. Fork the repository and create a branch from `main`.
2. Make the change and run the fast checks above.
3. Add or update tests for behavior changes.
4. Update the README or `framework/docs/` when setup or behavior changes.
5. Open a pull request against `main` and fill in the template.
6. Link the issue the PR closes, and list what you ran and what you could not
   run. `NOT_RUN` is acceptable when it is explicit; a false `PASS` is not.
7. Keep the PR focused. A maintainer may ask to split unrelated changes.

Replies are best effort; expect a few days rather than an SLA, and longer
during release weeks. CI must pass before merge. Release-affecting changes
also need the full local release gate; a maintainer will run it when needed.

## Reporting bugs

Include:

- Wrone version (`wrone --version`) or commit (`git rev-parse HEAD`).
- Ubuntu version, desktop/compositor, IBus version, and GPU if relevant.
- Whether the default mock build or a real-model build is in use.
- Minimal steps, expected behavior, and actual behavior.
- Redacted logs. `journalctl --user -u wrone-daemon` and `WRONE_LOG=debug` are
  usually enough. Remove transcripts, prompts, tokens, and absolute paths.

Do not attach audio recordings or full transcripts unless the maintainer
explicitly asks for a minimal, consented sample through a private channel.

## Security

Do not open a public issue for a vulnerability. Follow
[SECURITY.md](SECURITY.md) and use the private reporting path.

## License

Wrone is dual-licensed under MIT OR Apache-2.0. By contributing, you agree
that your contribution is licensed under the same terms. There is no CLA.

## Questions

Use [Discussions](https://github.com/bilidoger-nicetomeetyou/wrone/discussions)
for usage questions and setup help. Use issues for reproducible bugs and
concrete proposals.
