# Security Policy

Wrone is a local, offline voice input method. It handles microphone audio,
transcripts, local model files, and a local llama-server API key. Security and
privacy bugs are treated seriously. See [PRIVACY.md](PRIVACY.md) for the
data-handling and local-storage policy.

## Supported versions

| Version | Supported |
|---|---|
| 1.2.x | Yes |
| < 1.2 | No |

Only the latest 1.2.x release receives security fixes. If you are testing an
older tag or a development commit, reproduce on the latest `main` or release
when possible.

## Reporting a vulnerability

**Do not open a public issue with exploit details, transcripts, audio, keys, or
personal data.**

Preferred path: if the repository's Security tab shows a **Report a
vulnerability** button, use GitHub's private vulnerability reporting:

<https://github.com/bilidoger-nicetomeetyou/wrone/security/advisories/new>

If that page is unavailable, open an issue titled `Security: private contact
request` with no technical details. A maintainer will reply with a private
channel. If the report concerns the maintainer, use GitHub's report abuse flow.

Include, when possible:

- Wrone version (`wrone --version`) or commit (`git rev-parse HEAD`).
- Ubuntu version, desktop/compositor, IBus version, and install method.
- Affected component: IBus engine, daemon/IPC, audio capture, ASR, LLM, TTS,
  settings window, packaging, or model import.
- Impact and attack preconditions.
- Minimal reproduction steps or a proof of concept that does not include real
  user audio, transcripts, or secrets.
- Redacted logs. Remove tokens, prompts, transcripts, and absolute paths.

## Response targets

- Acknowledge receipt within 72 hours.
- Initial triage within 7 days.
- Agree on a disclosure timeline with the reporter. The default target is
  90 days from triage, shorter for actively exploited issues.
- Credit the reporter in the advisory unless they prefer to remain anonymous.

These are targets, not a paid support contract. This is a single-maintainer
project; if a deadline cannot be met, the maintainer will say so.

## Scope

In scope:

- Memory-safety or logic bugs in the Rust crates and the GTK settings window.
- IPC authentication, socket/directory permissions, and protocol parsing.
- IBus focus tracking, commit-context checks, and cross-application text
  boundaries.
- Model import/download path traversal, symlink handling, checksum bypass, or
  bundle verification gaps.
- Config-file permissions and secret redaction.
- LLM output validation bypass that could change text unexpectedly.
- Packaging and install/uninstall scripts that write outside the documented
  user-level paths.
- Accidental collection or logging of audio, transcripts, prompts, or keys.

Out of scope:

- Vulnerabilities in third-party model weights or upstream dependencies.
  Report those upstream, and tell us if Wrone needs a mitigation.
- Physical access attacks, malicious same-UID processes, or a compromised
  desktop session. The trust boundary is the logged-in OS user.
- Denial of service caused by a local user or by intentionally oversized local
  input outside the documented limits.
- Social engineering and issues that require the user to disable documented
  security controls.

## Safe harbor

Good-faith security research is welcome. We will not pursue legal action for
research that:

- Stays within your own test accounts and machines.
- Avoids real user data, audio, transcripts, and third-party systems.
- Does not degrade availability, destroy data, or use social engineering.
- Gives the maintainer a reasonable opportunity to fix the issue before public
  disclosure.

If you are unsure whether a test is in scope, ask first through the private
reporting path.

## No bug bounty

There is no bug bounty program at this time. We can credit reporters in the
advisory and release notes. Do not assume a payment is available.
