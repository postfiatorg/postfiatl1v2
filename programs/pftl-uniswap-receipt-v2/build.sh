#!/usr/bin/env bash
# Stable source, dependency and target paths are part of the SP1 program identity.
set -euo pipefail
cd "$(dirname "$0")"
root=$(cd ../.. && pwd -P)
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR to an absolute build directory}"
cache=${CARGO_HOME:-$HOME/.cargo}
image=ghcr.io/succinctlabs/sp1@sha256:7c1c8201de6f63e3f1fb9075bd9a67a4c5fc8c2d546d11a5ff71587bb51e6eb3
cargo fetch --locked
mkdir -p "$CARGO_TARGET_DIR/export-docker" "$CARGO_TARGET_DIR/export-elf"
docker run --rm --platform linux/amd64 --network none \
    -v "$root:/src:ro" -v "$cache/registry:/cargo/registry:ro" -v "$cache/git:/cargo/git:ro" \
    -v "$CARGO_TARGET_DIR/export-docker:/build" -w /src/programs/pftl-uniswap-receipt-v2 \
    -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/build -e RUSTUP_TOOLCHAIN=succinct -e RUSTC_BOOTSTRAP=1 \
    -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" -e "BUILD_OWNER=$(id -u):$(id -g)" \
    -i --entrypoint /bin/bash "$image" -se <<'BUILD'
trap 'chown -R "$BUILD_OWNER" /build' EXIT
# SP1 v6.3.1 build flags for the RV64 guest.
export RUSTFLAGS='-Cpasses=lower-atomic -Clink-arg=--image-base=2013265920 -Cpanic=abort --cfg getrandom_backend="custom" -Cllvm-args=-misched-prera-direction=bottomup -Cllvm-args=-misched-postra-direction=bottomup'
cargo build --frozen --release --target riscv64im-succinct-zkvm-elf
BUILD
binary=pftl-uniswap-receipt-v2-program
output="$CARGO_TARGET_DIR/export-elf/$binary"
staged=$(mktemp "$output.XXXXXX")
trap 'rm -f "$staged"' EXIT
install -m 644 "$CARGO_TARGET_DIR/export-docker/riscv64im-succinct-zkvm-elf/release/$binary" "$staged"
mv -f "$staged" "$output"
sha256sum "$output"
