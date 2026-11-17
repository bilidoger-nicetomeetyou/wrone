# W-025 physical seat0/tty2 evidence (2026-11-16)

This directory contains the physical graphical-session evidence for W-025. It
was captured on `wrone-vm` at the real GDM login screen, not in an SSH-only
`tty` session.

## Session and artifact

- Physical session before logout: `Id=11`, `Seat=seat0`, `TTY=tty2`,
  `Type=wayland`, `Class=user`, `Active=yes`.
- After GDM logout/login: `Id=15`, same seat/tty, `Type=wayland`; the new
  session was established 6 s after the QMP keyboard login.
- Installed package at capture time: canonical preview.2
  (`dist/wrone_0.2.0-preview.2_amd64.deb`, SHA-256 `cfeea47c...`). The VM was
  upgraded to `1.0.0~rc1` afterwards; the physical RC settings evidence is in
  `../../W-024/physical/`.
- The test-VM password is supplied through `WRONE_VM_PASSWORD` and is never
  written to these logs; the archived input lines read
  `sent ['<redacted-test-password>']`.

## Files

| File | What it proves |
|---|---|
| `systemd.log` | `--physical` run: wayland session, logout to GDM, QMP login, new daemon/tray PIDs, single instances, 0700/0600 permissions; `RESULT PASS=44 FAIL=0 NOT_RUN=1` |
| `session-before.txt` | `loginctl` session before logout (`Id=11`, seat0/tty2/wayland) |
| `session-after.txt` | `loginctl` session after login (`Id=15`, seat0/tty2/wayland) |
| `greeter-login.log` | GDM greeter detected and QMP keyboard login sequence (password redacted) |
| `boot-autostart.log` | Services auto-started 0 minutes after a real reboot under a new `boot_id` |
| `boot-autostart-1280x800.png` | Post-login desktop with the top-bar microphone tray icon (1280x800 QEMU mode) |
| `journal-redaction.log` | `--physical` user + system journal audit; `RESULT PASS=15 FAIL=0 NOT_RUN=0` |
| `journal-system.log` | Raw system-journal window used by the audit |
| `journal-after-dictation.log` | User-journal excerpt after mock dictation |
| `journal-bad-model.log` | Missing-model error excerpt with `wrone models list/import` hint |
| `dictation-ipc.log` | Mock dictation IPC exchange |
| `config-test.toml` / `config-bad.toml` | Test configurations used for the journal audit (sentinel API key only) |

## Notes

- The only `NOT_RUN` line in `systemd.log` is the real IBus focus-triggered
  dictation commit, which belongs to W-023. W-025 does not claim that commit.
- There is no separate `kill -9` recovery recording; assertion 6's "recording
  or screenshot" is satisfied by the boot/desktop screenshot plus the systemd
  logs.
- The GA `1.0.0` upgrade path is not claimed here; W-032 must rerun it once the
  final artifact exists.
