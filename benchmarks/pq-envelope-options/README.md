# Private note envelope measurements

This standalone crate measures candidate KEM combinations and spend-signature operations on synthetic keys. The `ml` row calls the repository's actual PFSH03 seal and wallet trial-decryption functions. Every other row is an experimental format. Nothing in the validator reads these formats.

## Reproduce

Use Rust, Cargo, CMake, a C compiler and libclang with its matching resource headers. Use a release build. Set `LIBCLANG_PATH` and `BINDGEN_EXTRA_CLANG_ARGS=-resource-dir=...` if libclang is outside the system search paths. From this directory run

```sh
cargo build --locked --release
for suite in ml ml-x ml-hqc ml-frodo-aes ml-mce ml-x-hqc ml-x-frodo-aes ml-x-mce ml-frodo ml-x-frodo; do
  cargo run --locked --release --bin pq-envelope-options -- "$suite" 100000
done
cargo run --locked --release --bin spend-auth
```

The last argument is the number of scan trials. Use 32 for a smoke run. On Linux, prefix a command with `taskset -c N` to pin it to an available logical CPU. Key material is generated in memory and discarded. Only counts and timings are printed.

## Suites and transcript

All rows include FIPS 203 ML-KEM-1024. `x` adds RFC 9180 DHKEM(X25519, HKDF-SHA256), base mode. `hqc` adds HQC-256. `mce` adds Classic McEliece 8192128f. `frodo-aes` adds the salted, reusable-key FrodoKEM-1344-AES. For historical comparisons `frodo` uses liboqs 0.13.0's unsalted FrodoKEM-1344-SHAKE. That version has the shorter ciphertext associated with today's ephemeral variant. Use the salted measurements for published receive keys. [RFC 9180 §4.1](https://www.rfc-editor.org/rfc/rfc9180.html#section-4.1) · [FrodoKEM variants](https://frodokem.org/)

Each hybrid uses independent component key generation and encapsulation. The wire is three one-byte fields (envelope version, suite, note version), then the ordered fixed-width encapsulations, then an 86-byte encrypted opening and its 16-byte GCM tag. The fixed domain and suite specify the entire algorithm order and encoding. SHA3-256 hashes **all** component secrets, then **all** encapsulations, then **all** public keys, then the domain and tags. This follows NIST's CCA-preserving combiner in the random-oracle model, generalized in suite order. Two separately labeled HMAC-SHA-384 evaluations under that combined secret bind the tags and coin, producing the AES-256 key and 96-bit nonce. The coin is AEAD associated data. All rows use the existing commitment for the opening check. There is no alternate-key or weaker-suite retry. This measures content confidentiality operations. Recipient anonymity of the composite requires separate analysis. [SP 800-227 §§4.6.1–4.6.3, Eq. 15](https://nvlpubs.nist.gov/nistpubs/SpecialPublications/NIST.SP.800-227.pdf)

The HQC row uses RustCrypto hqc-kem 0.1.0-rc.0 and its implicit-rejection decapsulation. This crate tracks the upstream February 2026 reference revision. Its level-5 weights are 131 and 149. The submitters' later parameter update uses 132 and 150. Give a revised KEM a separate suite ID and rerun its vectors and measurements before adoption. The encapsulation key and ciphertext lengths in this row are 7,237 and 14,421 bytes for the HQC component alone. [Crate source](https://docs.rs/crate/hqc-kem/0.1.0-rc.0/source/) · [HQC parameters](https://www.pqc-hqc.org/)

## What the results count

[results.csv](results.csv) records the run on a shared x86-64 AMD EPYC with Rust 1.95.0, release defaults, no target-cpu overrides. Each suite used one pinned logical CPU. Suite processes ran concurrently on distinct physical cores. The OQS build used its vendored C library with runtime CPU dispatch where supported. The HQC Rust backend supports runtime PCLMULQDQ selection on this architecture. These numbers are local, warm, single-key costs.

- Public key and ciphertext are the sums for the KEM components. Envelope lengths come from the serialized output. Two envelopes are counted per payment.
- Proof length comes from the PFSH03 inner length field in the checked-in native L1 pay fixture. The measured binary has a 72-byte L1 prefix, a 14,170-byte inner prefix and a 135,340-byte proof. Modeled payment size holds that proof, both spend-auth blocks and all other framing fixed and changes the envelopes only. Transport encoding, batch archive overhead, registration and any future circuit changes are outside it.
- Encapsulation and successful decapsulation include the combiner and processing the component keys. Seal adds symmetric encryption. Hit includes AEAD and recomputing the coin. Timings are medians of nine batch means, eight operations per batch for encap, decap and seal, 32 for hits. The nonmatch number is elapsed time divided by the full trial count. It includes ordinary rejection work for a wallet with one unrelated key. Each 100,000-trial run cycles through 32 valid, distinct envelopes. This measures a warm scan loop and excludes network, disk, JSON, wallet sync, checkpoint and index work.
- Setup checks all 32 openings with the right and wrong keys. It checks an authentic envelope with the wrong opening, a changed coin, truncation, each component ciphertext, the AEAD tag and each hybrid format tag. The bare KEM must agree on both sides. The measurement exits on a failed check.
- [spend-auth.csv](spend-auth.csv) records one pinned-core run with fresh synthetic keypairs and different 48-byte messages. It discards one warmup. Each signature is verified. Keygen and signing medians are separate. The ML signers use the wallet's deterministic signing mode. SLH uses hedged signing. Context hashing, key serialization, proof construction and verification are outside the signing timer.

[proof-controls.csv](proof-controls.csv) records separate runs of the repository's existing two-real-input prover benchmark. The two rows use the PFSH02 parent and PFSH03 study-base commits identified in the CSV. In each revision, build the standalone prover from its own lockfile, then run the command below on the same logical CPU. It verifies the warmup and each timed payment. Sender time includes building the payment and proof. This comparison does not isolate the cost of signatures because the revisions also differ elsewhere.

```sh
RAYON_NUM_THREADS=1 taskset -c 2 cargo run --locked --release \
  --manifest-path tools/pft-binius-shielded-pq/rust-prover/Cargo.toml \
  -- bench --trials 3 --out /tmp/pq-proof-control.json
```

## Versions and licences

[Cargo.lock](Cargo.lock) pins the build. [licenses.tsv](licenses.tsv) lists every resolved crate, including build and target-specific packages, with its version and declared licence. The local prover is `pft-binius-shielded 0.1.0` at base `cd480946c5ea48a96d1ca20aafbcfe77341dc210`.

The C code in `oqs-sys 0.11.0+liboqs-0.13.0` has additional notices. liboqs is MIT with per-component exceptions. Classic McEliece is SUPERCOP-20221025 via PQClean, public domain. The historical Frodo code is Microsoft PQCrypto-LWEKE 669522db63850fa64d1a24a47e138e80a59349db, MIT. [Pinned liboqs licence](https://github.com/open-quantum-safe/liboqs/blob/0.13.0/LICENSE.txt) · [Classic McEliece source](https://github.com/open-quantum-safe/liboqs/tree/0.13.0/src/kem/classic_mceliece) · [Frodo upstream](https://github.com/microsoft/PQCrypto-LWEKE/tree/669522db63850fa64d1a24a47e138e80a59349db)
