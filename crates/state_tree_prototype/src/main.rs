//! `state-tree-bench`: slice 0 of `docs/specs/ledger-state-by-key-v1.md`.
//!
//! Grows one store through a list of sizes. Every size holds one account for
//! ten fast-payment entries. At each size it applies blocks that touch `k`
//! entries and reports the time of each step, then proof sizes and one
//! whole-state hash pass (today's method) for contrast.
//!
//! ```text
//! state-tree-bench --dir <new empty dir> [--sizes 11000,110000,1100000,11000000]
//!     [--touch 10,100,1000] [--blocks 30] [--cache-mb 1024] [--flat-max 11000000]
//!     [--keep-versions 0] [--resume true] [--prune-after true] [--cold true]
//!     [--in-place true] [--retain 0] [--warmup-blocks 0]
//! ```
//!
//! `--keep-versions` is how many earlier versions of the tree stay stored
//! after each measured block; a large number means no pruning in the block.
//! `--resume true` continues on the store a finished run left in `--dir`.
//! `--prune-after true` prunes after each measured block in a durable
//! transaction of its own and reports its time (use with a large
//! `--keep-versions`). `--cold true` asks the operating system to drop its
//! cached pages of the store before every measured block, so the block's
//! reads come from the disk except what the store's own cache holds.
//! `--in-place true` keeps one version of the tree, overwritten by each
//! block, so nothing is pruned; pass it on every run of the same store.
//! `--retain N` (with `--prune-after true`) keeps the last N versions of the
//! tree: the pruning transaction after block `v` deletes what was replaced
//! at or before `v - N`. `--warmup-blocks M` first applies M untimed durable
//! blocks of the largest `--touch` size without pruning, so that with
//! `--retain` there are old nodes to prune. With `--cold` the cache is also
//! dropped before each pruning transaction.
//!
//! Every durable commit uses the node's settings (two-phase commit, quick
//! repair) and every stored row carries the store's integrity tag. The hash
//! is fixed at build time: the cargo feature `sha-384` selects SHA-384.

use postfiat_state_tree_prototype::{key_hash, verify_proof, Store, DIGEST_BYTES};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

/// Bytes of one stored account and of one fast-payment fence without its
/// certificate, from the live chain at height 2,259 (accounts: 0.2 MB over
/// 103; a fence: 53,412 bytes of which 52,572 are the certificate).
const ACCOUNT_VALUE_BYTES: usize = 2_000;
const FENCE_VALUE_BYTES: usize = 840;
const LOAD_CHUNK: u64 = 200_000;

fn split_mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Entry `index` is an account when `index % 11 == 0`, else a fence.
fn is_account(index: u64) -> bool {
    index.is_multiple_of(11)
}

fn entry_key(index: u64) -> Vec<u8> {
    let id = key_hash(&index.to_be_bytes());
    let mut key = if is_account(index) {
        b"account/".to_vec()
    } else {
        b"fastpay_fence/".to_vec()
    };
    key.extend_from_slice(&id[..if is_account(index) { 20 } else { DIGEST_BYTES }]);
    key
}

fn entry_value(index: u64, revision: u64) -> Vec<u8> {
    let len = if is_account(index) {
        ACCOUNT_VALUE_BYTES
    } else {
        FENCE_VALUE_BYTES
    };
    let mut seed = index ^ revision.rotate_left(32) ^ 0x5bd1_e995;
    let mut value = Vec::with_capacity(len + 8);
    while value.len() < len {
        value.extend_from_slice(&split_mix(&mut seed).to_le_bytes());
    }
    value.truncate(len);
    value
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    }
}

fn max(values: &[f64]) -> f64 {
    values.iter().copied().fold(0.0, f64::max)
}

fn ms(nanos: u64) -> f64 {
    nanos as f64 / 1e6
}

struct Args {
    dir: PathBuf,
    sizes: Vec<u64>,
    touch: Vec<u64>,
    blocks: u64,
    cache_mb: usize,
    flat_max: u64,
    keep_versions: u64,
    resume: bool,
    prune_after: bool,
    cold: bool,
    in_place: bool,
    retain: u64,
    warmup_blocks: u64,
}

fn parse_list(text: &str) -> Vec<u64> {
    text.split(',')
        .map(|part| part.trim().parse().expect("a list of whole numbers"))
        .collect()
}

fn parse_args() -> Args {
    let mut args = Args {
        dir: PathBuf::new(),
        sizes: vec![11_000, 110_000, 1_100_000, 11_000_000],
        touch: vec![10, 100, 1_000],
        blocks: 30,
        cache_mb: 1024,
        flat_max: 11_000_000,
        keep_versions: 0,
        resume: false,
        prune_after: false,
        cold: false,
        in_place: false,
        retain: 0,
        warmup_blocks: 0,
    };
    let mut input = std::env::args().skip(1);
    while let Some(flag) = input.next() {
        let value = input
            .next()
            .unwrap_or_else(|| panic!("{flag} needs a value"));
        match flag.as_str() {
            "--dir" => args.dir = PathBuf::from(value),
            "--sizes" => args.sizes = parse_list(&value),
            "--touch" => args.touch = parse_list(&value),
            "--blocks" => args.blocks = value.parse().expect("--blocks"),
            "--cache-mb" => args.cache_mb = value.parse().expect("--cache-mb"),
            "--flat-max" => args.flat_max = value.parse().expect("--flat-max"),
            "--keep-versions" => args.keep_versions = value.parse().expect("--keep-versions"),
            "--resume" => args.resume = value.parse().expect("--resume true|false"),
            "--prune-after" => args.prune_after = value.parse().expect("--prune-after true|false"),
            "--cold" => args.cold = value.parse().expect("--cold true|false"),
            "--in-place" => args.in_place = value.parse().expect("--in-place true|false"),
            "--retain" => args.retain = value.parse().expect("--retain"),
            "--warmup-blocks" => args.warmup_blocks = value.parse().expect("--warmup-blocks"),
            other => panic!("unknown flag {other}"),
        }
    }
    assert!(
        !args.dir.as_os_str().is_empty(),
        "--dir <new empty dir> is required"
    );
    args
}

/// Asks the operating system to drop its cached pages of `file`. Pages that
/// are dirty stay; after a durable commit none are.
fn drop_page_cache(file: &std::path::Path) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    let handle = std::fs::File::open(file)?;
    // SAFETY: the descriptor is open for the whole call and the call only
    // advises the kernel about cached pages of that file.
    let result =
        unsafe { libc::posix_fadvise(handle.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(result))
    }
}

fn main() -> postfiat_state_tree_prototype::Result<()> {
    let args = parse_args();
    std::fs::create_dir_all(&args.dir)?;
    if !args.resume && std::fs::read_dir(&args.dir)?.next().is_some() {
        return Err("--dir must be a new or empty directory".into());
    }
    eprintln!("hash: {:?}", postfiat_state_tree_prototype::hash_kind());
    let file = args.dir.join("state.redb");
    let store = Store::open_with(&file, args.cache_mb << 20, args.in_place)?;

    let suffix = match (args.resume, args.cold, args.prune_after) {
        (false, _, _) => "",
        (true, true, true) => "-cold-prune-after",
        (true, true, false) => "-cold",
        (true, false, true) => "-prune-after",
        (true, false, false) => "-resumed",
    };

    let mut blocks_tsv = String::from(
        "entries\ttouched\tblock\tread_ms\tvalues_ms\ttree_ms\tprune_ms\tcommit_ms\thashes\tnodes_read\tnodes_written\tnodes_pruned\tprune_after_ms\tprune_after_nodes\n",
    );
    let mut summary = String::from(
        "| Entries | Touched per block | Read | Write values | Update tree and root | Prune | Durable commit | Sum, median | Sum, worst | Hashes | Tree nodes written | Prune after, own transaction |\n|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    let mut sizes_table = String::from(
        "| Entries | Database file | Tree nodes | Proof siblings, mean (max) | Proof bytes, mean (max) | Verify one proof | Whole-state hash pass (today's method) |\n|---:|---:|---:|---:|---:|---:|---:|\n",
    );

    // Entries are numbered 0, 1, 2, ... in the order they were added, so the
    // entry count of a store left by a finished run is its next index.
    let mut version = store.root()?.0;
    let mut size = store.counts()?.0;
    let mut seed = 0x706f_7374_6669_6174u64;

    for &target in &args.sizes {
        let load_started = Instant::now();
        let loaded_any = size < target;
        let mut next_report = ((size / 1_000_000) + 1) * 1_000_000;
        while size < target {
            let end = (size + LOAD_CHUNK).min(target);
            let writes: Vec<_> = (size..end)
                .map(|index| (entry_key(index), Some(entry_value(index, 0))))
                .collect();
            version += 1;
            store.apply_block(version, &writes, false, 0)?;
            size = end;
            if size >= next_report && size < target {
                eprintln!(
                    "loading {size}/{target} entries ({:.1} s)",
                    load_started.elapsed().as_secs_f64()
                );
                next_report += 1_000_000;
            }
        }
        if loaded_any {
            // One durable empty block so the load is on disk before timing.
            // Skipped when resuming an already-loaded store so retained stale
            // versions are not pruned before `--retain` runs.
            version += 1;
            store.apply_block(version, &[], true, 0)?;
        }
        eprintln!(
            "loaded {size} entries in {:.1} s",
            load_started.elapsed().as_secs_f64()
        );

        if args.warmup_blocks > 0 {
            let touched = args.touch.iter().copied().max().unwrap_or(1_000);
            let started = Instant::now();
            for step in 0..args.warmup_blocks {
                let writes: Vec<_> = (0..touched)
                    .map(|slot| {
                        let index = if slot % 4 == 3 {
                            size += 1;
                            size - 1
                        } else {
                            split_mix(&mut seed) % size
                        };
                        (entry_key(index), Some(entry_value(index, version + 1)))
                    })
                    .collect();
                version += 1;
                // Flush durably every 64 untimed warmup blocks and on the final
                // warmup block so freed B-tree pages are recycled and all
                // retained versions are durable on disk before timing begins.
                let flush = (step + 1).is_multiple_of(64) || step + 1 == args.warmup_blocks;
                store.apply_block(version, &writes, flush, u64::MAX / 2)?;
                if (step + 1).is_multiple_of(128) {
                    eprintln!(
                        "warmup {}/{} blocks ({:.1} s)",
                        step + 1,
                        args.warmup_blocks,
                        started.elapsed().as_secs_f64()
                    );
                }
            }
            eprintln!(
                "warmed up with {} blocks of {touched} writes in {:.1} s",
                args.warmup_blocks,
                started.elapsed().as_secs_f64()
            );
        }

        for &touched in &args.touch {
            let (mut read, mut values, mut tree, mut prune, mut commit, mut sum) =
                (vec![], vec![], vec![], vec![], vec![], vec![]);
            let (mut hashes, mut written, mut prune_after, mut prune_after_nodes) =
                (vec![], vec![], vec![], vec![]);
            for block in 0..args.blocks {
                // Half the touches change an existing account, a quarter
                // change an existing fence, a quarter add a new entry.
                let mut writes = Vec::with_capacity(touched as usize);
                let mut next_new = size;
                for slot in 0..touched {
                    let index = match slot % 4 {
                        0 | 1 => (split_mix(&mut seed) % size.div_ceil(11)) * 11,
                        2 => loop {
                            let index = split_mix(&mut seed) % size;
                            if !is_account(index) {
                                break index;
                            }
                        },
                        _ => {
                            next_new += 1;
                            next_new - 1
                        }
                    };
                    writes.push((entry_key(index), Some(entry_value(index, version + 1))));
                }
                size = next_new;
                let keys: Vec<Vec<u8>> = writes.iter().map(|(key, _)| key.clone()).collect();

                if args.cold {
                    drop_page_cache(&file)?;
                }
                let started = Instant::now();
                store.read_many(&keys)?;
                let read_ns = started.elapsed().as_nanos() as u64;

                version += 1;
                let work = store
                    .apply_block(version, &writes, true, args.keep_versions)?
                    .work;
                let (pruned_after, prune_after_ns) = if args.prune_after {
                    if args.cold {
                        drop_page_cache(&file)?;
                    }
                    store.prune_through(version.saturating_sub(args.retain), true)?
                } else {
                    (0, 0)
                };
                prune_after.push(ms(prune_after_ns));
                prune_after_nodes.push(pruned_after as f64);
                writeln!(
                    blocks_tsv,
                    "{size}\t{touched}\t{block}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{}\t{}\t{}\t{}\t{:.3}\t{}",
                    ms(read_ns),
                    ms(work.values_ns),
                    ms(work.tree_ns),
                    ms(work.prune_ns),
                    ms(work.commit_ns),
                    work.hashes,
                    work.nodes_read,
                    work.nodes_written,
                    work.nodes_pruned,
                    ms(prune_after_ns),
                    pruned_after,
                )?;
                read.push(ms(read_ns));
                values.push(ms(work.values_ns));
                tree.push(ms(work.tree_ns));
                prune.push(ms(work.prune_ns));
                commit.push(ms(work.commit_ns));
                sum.push(ms(read_ns
                    + work.values_ns
                    + work.tree_ns
                    + work.prune_ns
                    + work.commit_ns));
                hashes.push(work.hashes as f64);
                written.push(work.nodes_written as f64);
            }
            let worst = max(&sum);
            writeln!(
                summary,
                "| {target} | {touched} | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} ms | {:.2} ms | {:.0} | {:.0} | {:.2} ms |",
                median(&mut read),
                median(&mut values),
                median(&mut tree),
                median(&mut prune),
                median(&mut commit),
                median(&mut sum),
                worst,
                median(&mut hashes),
                median(&mut written),
                median(&mut prune_after),
            )?;
            eprintln!(
                "measured {target} entries, {touched} touched per block (prune_after median nodes: {:.0})",
                median(&mut prune_after_nodes)
            );
        }

        let (_, root) = store.root()?;
        let (mut siblings, mut plain, mut verify_ns) = (vec![], vec![], vec![]);
        for probe in 0..400u64 {
            // Every other probe asks for a key that is not in the store.
            let index = if probe.is_multiple_of(2) {
                split_mix(&mut seed) % size
            } else {
                u64::MAX - probe
            };
            let key = entry_key(index);
            let proof = store.prove(&key)?;
            let target_hash = key_hash(&key);
            let started = Instant::now();
            let proven = verify_proof(&root, &target_hash, &proof);
            verify_ns.push(started.elapsed().as_nanos() as f64);
            let proven = proven.ok_or("a proof made by the store did not verify")?;
            if proven.is_some() != probe.is_multiple_of(2) {
                return Err("a proof proved the wrong presence".into());
            }
            siblings.push(proof.siblings.len() as f64);
            plain.push(proof.plain_bytes() as f64);
        }
        let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len() as f64;
        let flat = if target <= args.flat_max {
            let started = Instant::now();
            let (_, entries, bytes) = store.flat_hash()?;
            format!(
                "{:.0} ms over {entries} entries, {:.1} MB",
                started.elapsed().as_secs_f64() * 1e3,
                bytes as f64 / 1e6
            )
        } else {
            "not run".to_string()
        };
        let (_, nodes, _) = store.counts()?;
        writeln!(
            sizes_table,
            "| {target} | {:.2} GB | {nodes} | {:.1} ({:.0}) | {:.0} ({:.0}) | {:.1} µs | {flat} |",
            std::fs::metadata(&file)?.len() as f64 / 1e9,
            mean(&siblings),
            max(&siblings),
            mean(&plain),
            max(&plain),
            median(&mut verify_ns) / 1e3,
        )?;
        // Save after every size so a long run does not lose finished sizes.
        std::fs::write(args.dir.join(format!("blocks{suffix}.tsv")), &blocks_tsv)?;
        let partial = format!("{summary}\n{sizes_table}");
        std::fs::write(args.dir.join(format!("summary{suffix}.md")), &partial)?;
    }

    let report = format!("{summary}\n{sizes_table}");
    println!("{report}");
    Ok(())
}
