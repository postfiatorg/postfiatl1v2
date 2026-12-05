# Validator hash signature microbenchmark

Measures key generation, sequential signing and warm verification with disposable keys in memory. The payload is the 417 bytes used by the sibling account-signatures benchmark. The FIPS algorithms use its transaction context. HSS and XMSS sign the payload directly. Each operation discards ten warmups and reports sorted samples 101 and 191 out of 201, in microseconds. Sizes on stderr are bytes of the encoded public key, private key and detached signature. Private-key size excludes rebuildable working memory.

## Rust

From this directory, with a recent stable Rust toolchain (tested with 1.99.1):

```sh
cargo build --release --locked
for scheme in ml87 slh256s hss-rust xmss256 xmss192 xmss256-d4 xmss192-d4
do
    cargo run --quiet --release --locked -- "$scheme"
done
```

| Argument | Implementation | Parameters |
|---|---|---|
| ml87 | Repository provider, vendored fips204 0.4.6 | ML-DSA-87 |
| slh256s | fips205 0.5.0 | SLH-DSA-SHA2-256s |
| hss-rust | hbs-lms 0.2.0-alpha.1 | Seven H5 trees, SHA-256/256, W8, no auxiliary cache |
| xmss256, xmss192 | pq-xmss 0.2.0 | XMSSMT-SHA2_40/8_256 and _192 |
| xmss256-d4, xmss192-d4 | pq-xmss 0.2.0 | XMSSMT-SHA2_40/4_256 and _192 |

Append `--verify-only` after the scheme to make a fresh key/signature once and time only verification. The four-layer XMSS sets take several minutes for the full key-generation sample. ML verification goes through the provider, SLH and XMSS import public key bytes for each verify, and HSS parses the public key during verification. FIPS 205 uses a resident signing key. XMSS keeps its traversal cache between signatures. All stateful signing samples advance one key throughout.

## Cisco HSS reference

The C harness uses the same sampling and message. It measures the mixed-height H5/H15/H15 hierarchy (W8 at every level) with SHA-256 and SHA-256/192. The pinned upstream revision includes the registered 192-bit type codes. Requires Git, make, a C compiler and OpenSSL development headers. Run from this directory on Linux:

```sh
build=$(mktemp -d)
git clone --quiet https://github.com/cisco/hash-sigs.git "$build/hash-sigs"
git -C "$build/hash-sigs" checkout --quiet d711fa7c8a7a00e234dc4d58af05abd71f7181a5
make -C "$build/hash-sigs" -j4 hss_lib.a
cc -O3 -Wall -Wextra -I"$build/hash-sigs" hss.c "$build/hash-sigs/hss_lib.a" -lcrypto -o "$build/hss-bench"
"$build/hss-bench" hss256 --rollover
"$build/hss-bench" hss192
```

Key generation constructs the compact key and public root. A separate single cold load builds the working key with an 8 MiB memory target, no auxiliary data and the single-threaded library. With `--rollover`, signing continues through global index 32,768, checks the bottom-tree index at every step, and verifies the signatures on both sides of the transition. The sweep reports mean and maximum signing time separately from the 201-sample results.

fips204, fips205 and pq-xmss are dual MIT/Apache-2.0. hbs-lms is Apache-2.0. The Cisco reference is BSD-3-Clause. The harness measures software primitives. Persistent storage, hardware signers, network transport and consensus execution are outside the timed regions.
