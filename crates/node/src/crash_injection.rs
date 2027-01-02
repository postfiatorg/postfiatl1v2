//! Deterministic crash-injection cutpoints and hold/release barriers for
//! validator-loop crash-and-restart recovery verification.
//!
//! All active hook logic is compiled ONLY under
//! `#[cfg(all(debug_assertions, target_os = "linux"))]`. Release builds compile
//! every entry point down to an `#[inline(always)]` no-op with zero overhead
//! and cannot arm cutpoints, sync errors, or barriers.

use std::io;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarrierOutcome {
    Release,
    Drop,
}

#[cfg(all(debug_assertions, target_os = "linux"))]
mod imp {
    use super::BarrierOutcome;
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    pub const CUTPOINT_ENV: &str = "POSTFIAT_CRASH_CUTPOINT";
    pub const CASE_ENV: &str = "POSTFIAT_CRASH_CASE";
    pub const BARRIER_DIR_ENV: &str = "POSTFIAT_CRASH_BARRIER_DIR";

    const BARRIER_POLL_INTERVAL: Duration = Duration::from_millis(10);
    const BARRIER_MAX_HOLD: Duration = Duration::from_secs(15);

    const VALID_CUTPOINTS: &[&str] = &[
        "wal_synced_pre_sign",
        "signed_pre_send",
        "locked_pre_reproposal",
        "mid_timeout_qc_formation",
        "mid_lanes_wal_append",
        "receipt_release",
        "mid_storage_commit",
        "simultaneous_f_validator_kills",
        "post_poison_restart_refusal",
    ];

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct CrashSelector {
        pub cutpoint_id: String,
        pub case: Option<String>,
        pub height: Option<u64>,
        pub view: Option<u64>,
        pub occurrence: u64,
    }

    pub(super) fn expected_cutpoint_for_case(case: &str) -> Option<&'static str> {
        match case {
            "C1a" | "C1b" => Some("wal_synced_pre_sign"),
            "C2a" | "C2b" | "C2c" | "C2d" => Some("signed_pre_send"),
            "C3a" | "C3b" => Some("locked_pre_reproposal"),
            "C4a" | "C4b-local" | "C4b-received" | "C4c" | "C4c-all" => {
                Some("mid_timeout_qc_formation")
            }
            "C5a" | "C5b" => Some("mid_lanes_wal_append"),
            "A2-before" | "A2-staging" | "A2-certificate" | "A2-job" | "A2-directory"
            | "A2-tip" | "A2-renamed" | "A2-synced" | "A2-staged" => Some("receipt_release"),
            "C6a-pre" | "C6a-post" | "C6a-post-missing" | "C6b-journal" | "C6b-state"
            | "C6b-history" | "C6b-tip" => Some("mid_storage_commit"),
            "C7f" | "C7plus" => Some("simultaneous_f_validator_kills"),
            "C8c" | "C8l" | "C8c-waiter" | "C8l-waiter" => Some("post_poison_restart_refusal"),
            _ => None,
        }
    }

    pub(super) fn parse_selector(
        cutpoint_raw: Option<&str>,
        case_raw: Option<&str>,
    ) -> Result<Option<CrashSelector>, String> {
        let Some(raw) = cutpoint_raw else {
            if let Some(case) = case_raw {
                if expected_cutpoint_for_case(case).is_none() {
                    return Err(format!("unknown POSTFIAT_CRASH_CASE `{case}`"));
                }
            }
            return Ok(None);
        };
        if raw.is_empty() {
            return Err("POSTFIAT_CRASH_CUTPOINT cannot be empty".to_string());
        }
        let mut parts = raw.split(':');
        let cutpoint_id = parts
            .next()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| "missing cutpoint id".to_string())?;
        if !VALID_CUTPOINTS.contains(&cutpoint_id) {
            return Err(format!("unknown crash cutpoint id `{cutpoint_id}`"));
        }

        let mut height: Option<u64> = None;
        let mut view: Option<u64> = None;
        let mut occurrence: Option<u64> = None;
        let mut last_rank = 0u8;

        for token in parts {
            let (key, value) = token
                .split_once('=')
                .ok_or_else(|| format!("malformed crash selector segment `{token}`"))?;
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!(
                    "crash selector `{key}` must be an unsigned decimal integer, got `{value}`"
                ));
            }
            let parsed = value
                .parse::<u64>()
                .map_err(|_| format!("crash selector `{key}` overflowed u64: `{value}`"))?;
            let rank = match key {
                "height" => {
                    if height.is_some() {
                        return Err("duplicate `height` in crash selector".to_string());
                    }
                    height = Some(parsed);
                    1
                }
                "view" => {
                    if view.is_some() {
                        return Err("duplicate `view` in crash selector".to_string());
                    }
                    view = Some(parsed);
                    2
                }
                "occurrence" => {
                    if occurrence.is_some() {
                        return Err("duplicate `occurrence` in crash selector".to_string());
                    }
                    if parsed == 0 {
                        return Err("crash selector `occurrence` must be >= 1".to_string());
                    }
                    occurrence = Some(parsed);
                    3
                }
                other => {
                    return Err(format!("unknown crash selector parameter `{other}`"));
                }
            };
            if rank <= last_rank {
                return Err(format!(
                    "crash selector parameter `{key}` is out of canonical order (height, view, occurrence)"
                ));
            }
            last_rank = rank;
        }

        let case = match case_raw {
            Some(c) => {
                let expected = expected_cutpoint_for_case(c)
                    .ok_or_else(|| format!("unknown POSTFIAT_CRASH_CASE `{c}`"))?;
                if expected != cutpoint_id {
                    return Err(format!(
                        "POSTFIAT_CRASH_CASE `{c}` requires cutpoint `{expected}`, got `{cutpoint_id}`"
                    ));
                }
                Some(c.to_string())
            }
            None => None,
        };

        Ok(Some(CrashSelector {
            cutpoint_id: cutpoint_id.to_string(),
            case,
            height,
            view,
            occurrence: occurrence.unwrap_or(1),
        }))
    }

    static SELECTOR: OnceLock<Result<Option<CrashSelector>, String>> = OnceLock::new();
    static BARRIER_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    static OCCURRENCE: AtomicU64 = AtomicU64::new(0);
    static PARK_SEQ: AtomicU64 = AtomicU64::new(0);

    fn active_selector() -> Option<&'static CrashSelector> {
        SELECTOR
            .get_or_init(|| {
                let cutpoint = std::env::var(CUTPOINT_ENV).ok();
                let case = std::env::var(CASE_ENV).ok();
                parse_selector(cutpoint.as_deref(), case.as_deref())
            })
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
    }

    fn barrier_dir() -> Option<&'static Path> {
        BARRIER_DIR
            .get_or_init(|| {
                std::env::var(BARRIER_DIR_ENV)
                    .ok()
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            })
            .as_deref()
    }

    pub fn initialize() -> io::Result<()> {
        let parsed = SELECTOR.get_or_init(|| {
            let cutpoint = std::env::var(CUTPOINT_ENV).ok();
            let case = std::env::var(CASE_ENV).ok();
            parse_selector(cutpoint.as_deref(), case.as_deref())
        });
        if let Err(reason) = parsed {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, reason.clone()));
        }
        let _ = barrier_dir();
        Ok(())
    }

    pub(super) fn selector_matches(
        selector: &CrashSelector,
        case: &str,
        height: Option<u64>,
        view: Option<u64>,
    ) -> bool {
        let Some(expected_id) = expected_cutpoint_for_case(case) else {
            return false;
        };
        if selector.cutpoint_id != expected_id {
            return false;
        }
        if let Some(ref armed_case) = selector.case {
            // Allow base C6a-post selector to match C6a-post-missing if armed explicitly,
            // and exact match otherwise.
            if armed_case != case {
                return false;
            }
        }
        if let Some(target_h) = selector.height {
            if height != Some(target_h) {
                return false;
            }
        }
        if let Some(target_v) = selector.view {
            if view != Some(target_v) {
                return false;
            }
        }
        true
    }

    fn marker_path(dir: &Path, cutpoint_id: &str) -> PathBuf {
        dir.join(format!(".crash-fired-{cutpoint_id}"))
    }

    fn sync_dir(dir: &Path) -> io::Result<()> {
        File::open(dir)?.sync_all()
    }

    /// Atomically creates the crash marker file. Returns `Ok(true)` if this
    /// call created the marker (caller should fire), or `Ok(false)` if the
    /// marker already existed (suppress firing on restart).
    pub(super) fn claim_marker(
        dir: &Path,
        cutpoint_id: &str,
        case: &str,
        height: Option<u64>,
        view: Option<u64>,
        occurrence: u64,
    ) -> io::Result<bool> {
        fs::create_dir_all(dir)?;
        let path = marker_path(dir, cutpoint_id);
        let mut file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
            Err(error) => return Err(error),
        };
        let payload = serde_json::json!({
            "cutpoint": cutpoint_id,
            "case": case,
            "pid": std::process::id(),
            "height": height,
            "view": view,
            "occurrence": occurrence,
        });
        let encoded = serde_json::to_vec_pretty(&payload)
            .map_err(|error| io::Error::other(format!("crash marker encode: {error}")))?;
        file.write_all(&encoded)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        sync_dir(dir)?;
        Ok(true)
    }

    fn check_and_advance(
        case: &str,
        dir: &Path,
        height: Option<u64>,
        view: Option<u64>,
    ) -> Option<(&'static CrashSelector, u64)> {
        let selector = active_selector()?;
        if !selector_matches(selector, case, height, view) {
            return None;
        }
        if marker_path(dir, &selector.cutpoint_id).exists() {
            return None;
        }
        let occ = OCCURRENCE.fetch_add(1, Ordering::SeqCst) + 1;
        if occ != selector.occurrence {
            return None;
        }
        Some((selector, occ))
    }

    fn raise_sigkill() -> ! {
        // SAFETY: raising SIGKILL terminates the process immediately without
        // running Rust destructors or flushing user-space buffers, matching an
        // abrupt kernel process death.
        unsafe {
            libc::raise(libc::SIGKILL);
        }
        std::process::abort();
    }

    pub fn cut(case: &str, dir: &Path, height: Option<u64>, view: Option<u64>) {
        let Some((selector, occ)) = check_and_advance(case, dir, height, view) else {
            return;
        };
        match claim_marker(dir, &selector.cutpoint_id, case, height, view, occ) {
            Ok(true) => raise_sigkill(),
            Ok(false) => {}
            Err(error) => {
                panic!(
                    "crash_injection marker creation failed for {case} in {}: {error}",
                    dir.display()
                );
            }
        }
    }

    /// Split-write helper for C4b-received (`received-certificate.json`) and
    /// C4b-local (temporary file next to `certificate.json`).
    ///
    /// When armed for `case` and matching coordinates, writes the first half of
    /// `bytes` to `target_path` without syncing, records the marker in `dir`,
    /// and immediately raises `SIGKILL`. Returns `Ok(false)` when unarmed.
    pub fn split_write_and_kill(
        case: &str,
        dir: &Path,
        height: Option<u64>,
        view: Option<u64>,
        target_path: &Path,
        bytes: &[u8],
    ) -> io::Result<bool> {
        let Some((selector, occ)) = check_and_advance(case, dir, height, view) else {
            return Ok(false);
        };
        let half = (bytes.len() / 2).max(1).min(bytes.len());
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(target_path)?;
        file.write_all(&bytes[..half])?;
        drop(file);
        if claim_marker(dir, &selector.cutpoint_id, case, height, view, occ)? {
            raise_sigkill();
        }
        Ok(false)
    }

    /// Split-append helper for C5a/C5b (`lanes.wal`).
    ///
    /// Writes the first half of `line` (strictly before its terminating `\n`)
    /// without calling `sync_data`, records the marker in `guard_dir`, and
    /// immediately raises `SIGKILL`.
    pub fn split_append_lanes_and_kill(
        guard_dir: &Path,
        file: &mut File,
        line: &[u8],
    ) -> io::Result<bool> {
        let Some(selector) = active_selector() else {
            return Ok(false);
        };
        if selector.cutpoint_id != "mid_lanes_wal_append" {
            return Ok(false);
        }
        let case = selector.case.as_deref().unwrap_or("C5a");
        let Some((selector, occ)) = check_and_advance(case, guard_dir, None, None) else {
            return Ok(false);
        };
        let max_no_lf = line.len().saturating_sub(1);
        let half = (line.len() / 2).max(1).min(max_no_lf);
        file.write_all(&line[..half])?;
        if claim_marker(guard_dir, &selector.cutpoint_id, case, None, None, occ)? {
            raise_sigkill();
        }
        Err(io::Error::other(
            "crash_injection marker race after partial lanes WAL write",
        ))
    }

    /// One-shot `EIO` sync error injection for C8c (`write_state`) and C8l
    /// (`FastPayLedger::append`). Leaves the signer daemon alive so the test
    /// harness can verify fail-closed refusal and independent record health.
    pub fn maybe_inject_sync_error(case: &str, guard_dir: &Path) -> io::Result<()> {
        let Some(selector) = active_selector() else {
            return Ok(());
        };
        if selector.cutpoint_id != "post_poison_restart_refusal" {
            return Ok(());
        }
        let matches_case = match selector.case.as_deref() {
            Some("C8c") | Some("C8c-waiter") => case == "C8c",
            Some("C8l") | Some("C8l-waiter") => case == "C8l",
            Some(other) => other == case,
            None => true,
        };
        if !matches_case {
            return Ok(());
        }
        if marker_path(guard_dir, &selector.cutpoint_id).exists() {
            return Ok(());
        }
        let occ = OCCURRENCE.fetch_add(1, Ordering::SeqCst) + 1;
        if occ != selector.occurrence {
            return Ok(());
        }
        let reported_case = selector.case.as_deref().unwrap_or(case);
        if claim_marker(
            guard_dir,
            &selector.cutpoint_id,
            reported_case,
            None,
            None,
            occ,
        )? {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }
        Ok(())
    }

    fn sanitize_key(s: &str) -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    }

    fn find_active_hold(dir: &Path, keys: &[String]) -> Option<String> {
        for key in keys {
            let hold = dir.join(format!("hold-{key}"));
            let release = dir.join(format!("release-{key}"));
            let drop_file = dir.join(format!("drop-{key}"));
            if hold.exists() && !release.exists() && !drop_file.exists() {
                return Some(key.clone());
            }
        }
        None
    }

    fn record_parked(dir: &Path, key: &str) {
        let seq = PARK_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
        let path = dir.join(format!("parked-{key}.{}.{seq}", std::process::id()));
        let _ = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|mut f| writeln!(f, "{}", std::process::id()));
    }

    fn wait_for_keys(keys: &[String]) -> BarrierOutcome {
        let Some(dir) = barrier_dir() else {
            return BarrierOutcome::Release;
        };
        for key in keys {
            if dir.join(format!("drop-{key}")).exists()
                && !dir.join(format!("release-{key}")).exists()
            {
                return BarrierOutcome::Drop;
            }
        }
        let Some(matched_key) = find_active_hold(dir, keys) else {
            return BarrierOutcome::Release;
        };
        record_parked(dir, &matched_key);
        let release = dir.join(format!("release-{matched_key}"));
        let drop_file = dir.join(format!("drop-{matched_key}"));
        let started = Instant::now();
        while started.elapsed() < BARRIER_MAX_HOLD {
            if drop_file.exists() {
                return BarrierOutcome::Drop;
            }
            if release.exists() {
                return BarrierOutcome::Release;
            }
            std::thread::sleep(BARRIER_POLL_INTERVAL);
        }
        let _ = fs::write(
            dir.join(format!("expired-{matched_key}.{}", std::process::id())),
            b"expired\n",
        );
        eprintln!(
            "WARN crash_injection barrier `{matched_key}` expired after {BARRIER_MAX_HOLD:?}"
        );
        BarrierOutcome::Release
    }

    pub fn barrier(id: &str) -> BarrierOutcome {
        let keys = vec![format!("{id}-any"), id.to_string()];
        wait_for_keys(&keys)
    }

    pub fn proposal_held(height: u64, view: u64) -> bool {
        let Some(dir) = barrier_dir() else {
            return false;
        };
        let keys = [
            format!("proposal_entry-h{height}-v{view}"),
            format!("proposal_entry-v{view}"),
            "proposal_entry-any".to_string(),
        ];
        if let Some(matched) = find_active_hold(dir, &keys) {
            let marker = dir.join(format!("parked-{matched}"));
            if !marker.exists() {
                let _ = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(marker)
                    .and_then(|mut f| writeln!(f, "{}", std::process::id()));
            }
            return true;
        }
        false
    }

    pub fn vote_barrier(id: &str, height: u64, view: u64, peer: Option<&str>) -> BarrierOutcome {
        if barrier_dir().is_none() {
            return BarrierOutcome::Release;
        }
        let mut keys = Vec::with_capacity(4);
        if let Some(peer) = peer {
            let peer = sanitize_key(peer);
            keys.push(format!("{id}-h{height}-v{view}-peer-{peer}"));
            keys.push(format!("{id}-peer-{peer}"));
        }
        keys.push(format!("{id}-h{height}-v{view}"));
        keys.push(format!("{id}-any"));
        wait_for_keys(&keys)
    }

    pub fn timeout_barrier(has_votes: bool, height: u64, view: u64, peer: &str) -> BarrierOutcome {
        let id = if has_votes {
            "timeout_vote"
        } else {
            "timeout_tc"
        };
        vote_barrier(id, height, view, Some(peer))
    }
}

#[cfg(not(all(debug_assertions, target_os = "linux")))]
mod imp {
    use super::BarrierOutcome;
    use std::fs::File;
    use std::io;
    use std::path::Path;

    #[inline(always)]
    pub fn initialize() -> io::Result<()> {
        Ok(())
    }

    #[inline(always)]
    pub fn cut(_case: &str, _dir: &Path, _height: Option<u64>, _view: Option<u64>) {}

    #[inline(always)]
    pub fn split_write_and_kill(
        _case: &str,
        _dir: &Path,
        _height: Option<u64>,
        _view: Option<u64>,
        _target_path: &Path,
        _bytes: &[u8],
    ) -> io::Result<bool> {
        Ok(false)
    }

    #[inline(always)]
    pub fn split_append_lanes_and_kill(
        _guard_dir: &Path,
        _file: &mut File,
        _line: &[u8],
    ) -> io::Result<bool> {
        Ok(false)
    }

    #[inline(always)]
    pub fn maybe_inject_sync_error(_case: &str, _guard_dir: &Path) -> io::Result<()> {
        Ok(())
    }

    #[inline(always)]
    pub fn barrier(_id: &str) -> BarrierOutcome {
        BarrierOutcome::Release
    }

    #[inline(always)]
    pub fn proposal_held(_height: u64, _view: u64) -> bool {
        false
    }

    #[inline(always)]
    pub fn vote_barrier(
        _id: &str,
        _height: u64,
        _view: u64,
        _peer: Option<&str>,
    ) -> BarrierOutcome {
        BarrierOutcome::Release
    }

    #[inline(always)]
    pub fn timeout_barrier(
        _has_votes: bool,
        _height: u64,
        _view: u64,
        _peer: &str,
    ) -> BarrierOutcome {
        BarrierOutcome::Release
    }
}

#[inline(always)]
pub fn initialize() -> io::Result<()> {
    imp::initialize()
}

#[inline(always)]
pub fn cut(case: &str, dir: &Path, height: Option<u64>, view: Option<u64>) {
    imp::cut(case, dir, height, view);
}

#[inline(always)]
pub fn received(
    dir: &Path,
    height: u64,
    view: u64,
    target_path: &Path,
    bytes: &[u8],
) -> io::Result<bool> {
    imp::split_write_and_kill(
        "C4b-received",
        dir,
        Some(height),
        Some(view),
        target_path,
        bytes,
    )
}

#[cfg(all(debug_assertions, target_os = "linux"))]
#[inline(always)]
pub fn split_local_timeout_cert(
    dir: &Path,
    height: u64,
    view: u64,
    temp_path: &Path,
    bytes: &[u8],
) -> io::Result<bool> {
    imp::split_write_and_kill("C4b-local", dir, Some(height), Some(view), temp_path, bytes)
}

#[inline(always)]
pub fn split_append_lanes_and_kill(
    guard_dir: &Path,
    file: &mut std::fs::File,
    line: &[u8],
) -> io::Result<bool> {
    imp::split_append_lanes_and_kill(guard_dir, file, line)
}

#[inline(always)]
pub fn maybe_inject_sync_error(case: &str, guard_dir: &Path) -> io::Result<()> {
    imp::maybe_inject_sync_error(case, guard_dir)
}

#[inline(always)]
pub fn barrier(id: &str) -> BarrierOutcome {
    imp::barrier(id)
}

#[inline(always)]
pub fn proposal_held(height: u64, view: u64) -> bool {
    imp::proposal_held(height, view)
}

#[inline(always)]
pub fn vote_barrier(id: &str, height: u64, view: u64, peer: Option<&str>) -> BarrierOutcome {
    imp::vote_barrier(id, height, view, peer)
}

#[inline(always)]
pub fn timeout_barrier(has_votes: bool, height: u64, view: u64, peer: &str) -> BarrierOutcome {
    imp::timeout_barrier(has_votes, height, view, peer)
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod tests {
    use super::imp::{claim_marker, parse_selector, selector_matches};

    #[test]
    fn selector_parser_accepts_valid_tuples_and_defaults_occurrence() {
        let sel = parse_selector(Some("wal_synced_pre_sign:height=5:view=0"), Some("C1a"))
            .unwrap()
            .unwrap();
        assert_eq!(sel.cutpoint_id, "wal_synced_pre_sign");
        assert_eq!(sel.case.as_deref(), Some("C1a"));
        assert_eq!(sel.height, Some(5));
        assert_eq!(sel.view, Some(0));
        assert_eq!(sel.occurrence, 1);

        assert!(selector_matches(&sel, "C1a", Some(5), Some(0)));
        assert!(!selector_matches(&sel, "C1b", Some(5), Some(0)));
        assert!(!selector_matches(&sel, "C1a", Some(6), Some(0)));
        assert!(!selector_matches(&sel, "C1a", Some(5), Some(1)));

        let sel2 = parse_selector(
            Some("mid_storage_commit:height=3:occurrence=2"),
            Some("C6b-history"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(sel2.height, Some(3));
        assert_eq!(sel2.view, None);
        assert_eq!(sel2.occurrence, 2);
        assert!(selector_matches(&sel2, "C6b-history", Some(3), None));
    }

    #[test]
    fn selector_parser_rejects_malformed_and_incompatible_inputs() {
        assert!(parse_selector(Some(""), None).is_err());
        assert!(parse_selector(Some("unknown_cutpoint"), None).is_err());
        assert!(parse_selector(Some("wal_synced_pre_sign:occurrence=0"), None).is_err());
        assert!(parse_selector(Some("wal_synced_pre_sign:height=1:height=2"), None).is_err());
        assert!(parse_selector(Some("wal_synced_pre_sign:view=0:height=1"), None).is_err());
        assert!(parse_selector(Some("wal_synced_pre_sign:height=1:extra"), None).is_err());
        assert!(parse_selector(
            Some("wal_synced_pre_sign:height=999999999999999999999999999"),
            None
        )
        .is_err());
        assert!(parse_selector(Some("wal_synced_pre_sign"), Some("C6b-history")).is_err());
        assert!(parse_selector(Some("wal_synced_pre_sign"), Some("C99")).is_err());
        assert!(parse_selector(None, Some("C99")).is_err());
        assert!(parse_selector(None, None).unwrap().is_none());
    }

    #[test]
    fn marker_creation_is_exclusive_and_suppresses_repeat_firing() {
        let dir = tempfile::tempdir().unwrap();
        let created = claim_marker(
            dir.path(),
            "mid_storage_commit",
            "C6b-history",
            Some(3),
            None,
            1,
        )
        .unwrap();
        assert!(created);
        let second = claim_marker(
            dir.path(),
            "mid_storage_commit",
            "C6b-history",
            Some(3),
            None,
            1,
        )
        .unwrap();
        assert!(!second, "existing marker must suppress re-firing");
        let raw =
            std::fs::read_to_string(dir.path().join(".crash-fired-mid_storage_commit")).unwrap();
        let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(json["case"], "C6b-history");
        assert_eq!(json["height"], 3);
        assert_eq!(json["occurrence"], 1);
    }
}
