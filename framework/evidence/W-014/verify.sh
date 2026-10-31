#!/usr/bin/env bash
# W-014: two-pass pipeline, fallback, cancel, single-flight, history.
set -euo pipefail

export RUSTUP_TOOLCHAIN=stable
export CARGO_NET_OFFLINE=true

echo "== wrone-core tests =="
cargo test -p wrone-core

echo "== pipeline test inventory =="
cargo test -p wrone-core -- --list | grep '^pipeline::tests::' | sort

echo "== CLI selftest =="
cargo run -p wrone-cli -- selftest
