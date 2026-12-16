#!/usr/bin/env bash
# W-042 (BO-018) bounded acceptance gate: gettext catalog coverage, runtime
# locale switching (en/zh_CN), external .mo override and packaging/install
# catalog flow. Lean enough to run in CI; the full mock .deb build is recorded
# separately in logs/package-mock.log.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
cd "$ROOT"

export RUSTUP_TOOLCHAIN="${RUSTUP_TOOLCHAIN:-stable}"
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"

WORK="$(mktemp -d /tmp/opencode/w042-verify.XXXXXX)"
trap 'rm -rf "$WORK"' EXIT

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

PASS=0
pass() {
  echo "PASS: $*"
  PASS=$((PASS + 1))
}

echo "== catalog files and reproducible validation =="
for path in \
  po/LINGUAS po/POTFILES.in po/en.po po/zh_CN.po po/README.md \
  crates/wrone-foundation/build.rs \
  crates/wrone-foundation/src/i18n/mod.rs \
  crates/wrone-foundation/src/i18n/mo.rs \
  crates/wrone-foundation/tests/i18n.rs \
  crates/wrone-cli/tests/i18n.rs \
  scripts/check-i18n.py; do
  [[ -s "$path" ]] || fail "missing $path"
done
grep -qxF "en" po/LINGUAS || fail "po/LINGUAS does not list en"
grep -qxF "zh_CN" po/LINGUAS || fail "po/LINGUAS does not list zh_CN"
python3 scripts/check-i18n.py
pass "catalog files, LINGUAS and check-i18n.py"

echo "== runtime i18n tests =="
cargo test -p wrone-foundation --test i18n
cargo test -p wrone-cli --test i18n
cargo test -p wrone-cli --bin wrone every_clap_help_text_has_a_chinese_translation
pass "embedded locale switch, external .mo override and clap help coverage"

echo "== real binary LANG=en / LANG=zh_CN =="
cargo build -p wrone-cli >/dev/null
BIN="$ROOT/target/debug/wrone"
sandbox="$WORK/home"
mkdir -p "$sandbox/.config" "$WORK/data" "$WORK/cache" "$WORK/run" "$WORK/locale"
run_wrone() {
  env -u LANGUAGE -u LC_ALL -u LC_MESSAGES -u WRONE_LOCALE -u WRONE_LOCALE_DIR \
    -u WRONE_MODELS_DIR -u WRONE_MODELS_MANIFEST \
    HOME="$sandbox" XDG_CONFIG_HOME="$sandbox/.config" \
    XDG_DATA_HOME="$WORK/data" XDG_CACHE_HOME="$WORK/cache" \
    XDG_RUNTIME_DIR="$WORK/run" WRONE_LOCALE_DIR="$WORK/locale" \
    LANG="$1" "$BIN" "${@:2}"
}
en_help="$(run_wrone en --help)"
zh_help="$(run_wrone zh_CN --help)"
grep -Fq "Offline voice input for Ubuntu" <<<"$en_help" || fail "LANG=en help is not English"
grep -Fq "适用于 Ubuntu 的离线语音输入" <<<"$zh_help" || fail "LANG=zh_CN help is not Chinese"
if grep -Fq "适用于 Ubuntu 的离线语音输入" <<<"$en_help"; then
  fail "LANG=en help unexpectedly contains Chinese"
fi
if grep -Fq "Offline voice input for Ubuntu" <<<"$zh_help"; then
  fail "LANG=zh_CN help unexpectedly contains English about"
fi
zh_config="$(run_wrone zh_CN config set llm.timeout_ms 2500)"
grep -Fq "已写入" <<<"$zh_config" || fail "zh_CN config output was not translated"
en_config="$(run_wrone en config set llm.timeout_ms 2600)"
grep -Fq "wrote" <<<"$en_config" || fail "en config output was not English"
pass "real binary switches with LANG=en and LANG=zh_CN"

echo "== compile-po reproduces a GNU .mo catalog =="
run_wrone C compile-po po/zh_CN.po "$WORK/zh_CN.mo"
magic="$(od -An -tx1 -N4 "$WORK/zh_CN.mo" | tr -d ' \n')"
[[ "$magic" == "de120495" ]] || fail "compiled catalog is not a little-endian GNU MO: $magic"
[[ -s "$WORK/zh_CN.mo" ]] || fail "compiled catalog is empty"
pass "wrone compile-po emits GNU MO ($magic)"

echo "== package and user-install catalog flow =="
bash -n scripts/package-deb.sh scripts/install-user.sh scripts/uninstall-user.sh
grep -Fq 'compile-po' scripts/package-deb.sh || fail "package-deb.sh does not compile catalogs"
grep -Fq 'usr/share/locale' scripts/package-deb.sh || fail "package-deb.sh lacks /usr/share/locale"
grep -Fq 'compile-po' scripts/install-user.sh || fail "install-user.sh does not compile catalogs"
grep -Fq 'wrone/locale' crates/wrone-foundation/src/i18n/mod.rs || fail "runtime lacks wrone/locale search path"
grep -Fq 'LC_MESSAGES/wrone.mo' scripts/uninstall-user.sh || fail "uninstaller lacks locale whitelist"
bash scripts/test-uninstall-user.sh
pass "package-deb/install-user/uninstall-user carry locale catalogs"

echo "== summary =="
echo "PASS=$PASS FAIL=0"
