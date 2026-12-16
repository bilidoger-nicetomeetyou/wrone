# Wrone gettext catalogs

Wrone uses GNU gettext message catalogs for its CLI, tray and GTK settings
window. English (`en`) is the source language (the msgid itself); Simplified
Chinese (`zh_CN`) is shipped alongside it.

## Files

- `LINGUAS`: whitespace-separated catalog languages (currently `en zh_CN`).
- `POTFILES.in`: Rust source files that contain `gettext(...)` /
  `gettext_args(...)` calls.
- `<lang>.po`: UTF-8 PO catalogs with the same msgid set. Translation strings
  may reorder `{name}` placeholders, but must keep the same placeholder set.

## How catalogs are built

`crates/wrone-foundation/build.rs` parses `LINGUAS` and every `po/<lang>.po`
at build time, compiles each catalog to GNU MO bytes and embeds it into
`wrone-foundation`. No `msgfmt`/`gettext` tools or network access are needed.

`wrone compile-po <input.po> <output.mo>` (hidden helper command) compiles a
single PO file for packaging and local checks. `scripts/package-deb.sh` and
`scripts/install-user.sh` use it to install:

- system package: `/usr/share/locale/<lang>/LC_MESSAGES/wrone.mo`
- per-user install: `$XDG_DATA_HOME/wrone/locale/<lang>/LC_MESSAGES/wrone.mo`

At runtime an installed `.mo` file overrides the embedded catalog for that
locale. Missing entries fall back to the embedded catalog, and unknown locales
fall back to the English source strings.

## Locale selection

The process locale resolves in this order:

1. `WRONE_LOCALE` (explicit Wrone override)
2. `LANGUAGE` (list separated by `:`, ignored when the base locale is C/POSIX)
3. `LC_ALL` > `LC_MESSAGES` > `LANG` (C/POSIX disables translation)

`en_US.UTF-8`, `zh_CN.UTF-8`, `zh` and `zh-TW` normalize to the shipped `en`
and `zh_CN` catalogs; `LANG=en` and `LANG=zh_CN` work as well.

## Validation and repro

```bash
# Check POTFILES, catalog completeness, placeholders and empty strings
python3 scripts/check-i18n.py

# Verify runtime switching, clap help coverage and external .mo overrides
cargo test -p wrone-foundation --test i18n
cargo test -p wrone-cli --test i18n
cargo test -p wrone-cli --bin wrone every_clap_help_text_has_a_chinese_translation

# Check the packaged catalogs (structural mock package)
WRONE_VERSION=1.2.0-local bash scripts/package-deb.sh --mock --force
dpkg-deb --fsys-tarfile dist/wrone_1.2.0-local+mock_amd64.deb | tar -tf - \
  | grep '/usr/share/locale/'
```

When adding a user-visible string, wrap the English literal in
`gettext("...")` (or `gettext_args("... {name} ...", &[...])`), add dynamic
or clap-generated msgids to `scripts/check-i18n.py` if they are not literals,
add the msgid to both `po/en.po` and `po/zh_CN.po`, then run the checks above.
