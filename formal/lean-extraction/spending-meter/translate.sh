#!/usr/bin/env bash
# Translate SpendingMeter::after_debit from root_accounts.rs to Lean. Usage: translate.sh REPO_ROOT OUT_DIR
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
(cd "$root/crates/types" &&
  charon cargo --preset=aeneas --start-from "crate::root_accounts::SpendingMeter::after_debit" --dest-file "$work/meter.llbc" -- --locked --lib) >&2
aeneas -backend lean -split-files -subdir SpendExtraction -use-lean-modules false "$work/meter.llbc" -dest "$work" >&2
mkdir -p "$out"
mv "$work"/SpendExtraction/{Types,Funs,FunsExternal_Template}.lean "$out"
