#!/usr/bin/env bash
# Check that Generated.lean is what the pinned tools produce from the committed Rust.
# With --write, accept the current Rust and update Generated.lean and source.sha256.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(git -C "$here" rev-parse --show-toplevel)"
src="crates/execution/src/market_policy.rs"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
if [ "${1:-}" != "--write" ]; then (cd "$root" && sha256sum -c "$here/source.sha256"); fi
"$here/translate.sh" "$root" "$tmp/Generated.lean"
if [ "${1:-}" = "--write" ]; then
  (cd "$root" && sha256sum "$src") > "$here/source.sha256"
  cp "$tmp/Generated.lean" "$here/MarketPolicy/Generated.lean"
  echo "updated"
else
  diff -u "$here/MarketPolicy/Generated.lean" "$tmp/Generated.lean"
  echo "Generated.lean is identical to a fresh translation: $(sha256sum < "$tmp/Generated.lean" | cut -c1-64)"
fi
