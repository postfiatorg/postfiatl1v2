#!/usr/bin/env bash
# Translate the fee functions of fee_schedule_v1.rs to Lean. Usage: translate.sh REPO_ROOT OUT_DIR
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
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export PATH="$tools:$PATH" CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$tools/target}"
args=()
for f in ceil_div_u64 canonical_state_bytes minimum_fee_v1 tx_proof_units_v1; do
  args+=(--start-from "crate::fee_schedule_v1::$f")
done
# The fee constants live in another crate, so each one has to be named to get its value.
for c in $(grep -oE 'FEE_V1_[A-Z0-9_]+' "$root/crates/execution/src/fee_schedule_v1.rs" | sort -u); do
  args+=(--include "postfiat_types::$c")
done
(cd "$root/crates/execution" &&
  charon cargo --preset=aeneas "${args[@]}" --dest-file "$work/fee.llbc" -- --locked --lib) >&2
aeneas -backend lean -split-files -subdir FeeExtraction -use-lean-modules false "$work/fee.llbc" -dest "$work" >&2
mkdir -p "$out"
mv "$work"/FeeExtraction/{Types,Funs,FunsExternal_Template}.lean "$out"
