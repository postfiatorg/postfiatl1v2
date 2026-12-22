#!/usr/bin/env bash
# Check that the three generated files are what the pinned tools produce from the committed Rust.
# With --write, accept the current Rust and update the generated files and source.sha256.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(git -C "$here" rev-parse --show-toplevel)"
sources=(crates/types/src/root_accounts.rs formal/lean/account-gov-v1/AccountGovV1/Types.lean)
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
if [ "${1:-}" != "--write" ]; then (cd "$root" && sha256sum -c "$here/source.sha256"); fi
"$here/translate.sh" "$root" "$tmp"
for f in Types Funs FunsExternal_Template; do
  if [ "${1:-}" = "--write" ]; then
    cp "$tmp/$f.lean" "$here/SpendExtraction/$f.lean"
  else
    diff -u "$here/SpendExtraction/$f.lean" "$tmp/$f.lean"
    echo "$f.lean is identical to a fresh translation: $(sha256sum < "$tmp/$f.lean" | cut -c1-64)"
  fi
done
if [ "${1:-}" = "--write" ]; then (cd "$root" && sha256sum "${sources[@]}") > "$here/source.sha256"; echo "updated"; fi
