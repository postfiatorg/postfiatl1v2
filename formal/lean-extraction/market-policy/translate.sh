#!/usr/bin/env bash
# Translate the pinned functions of market_policy.rs to Lean. Usage: translate.sh REPO_ROOT OUT_FILE
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$1" && pwd)"
out="$2"
tools="${AENEAS_TOOLS:-$here/.tools}"
url="https://github.com/AeneasVerif/aeneas/releases/download/nightly-2026.12.21-6aaefc2/aeneas-linux-x86_64.tar.gz"
sum="95f26748677273e24d451bc9e2e02367343121b0a6011b6f842f9f166b40ee97"
if [ ! -x "$tools/aeneas" ]; then
  mkdir -p "$tools"
  curl -fsSL --retry 3 -o "$tools/aeneas.tar.gz" "$url"
  echo "$sum  $tools/aeneas.tar.gz" | sha256sum -c - >&2
  tar -xzf "$tools/aeneas.tar.gz" -C "$tools"
  rm "$tools/aeneas.tar.gz"
fi
start=()
for f in mul_div_floor mul_div_ceil compute_nav_floor_with_unit_scale \
  compute_backing_capacity_with_rounding post_mint_backing_invariant_holds compute_mint_cap; do
  start+=(--start-from "crate::market_policy::$f")
done
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export PATH="$tools:$PATH" CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$tools/target}"
(cd "$root/crates/execution" &&
  charon cargo --preset=aeneas "${start[@]}" --dest-file "$work/generated.llbc" -- --locked --lib) >&2
aeneas -backend lean "$work/generated.llbc" -dest "$work" >&2
mv "$work/Generated.lean" "$out"
