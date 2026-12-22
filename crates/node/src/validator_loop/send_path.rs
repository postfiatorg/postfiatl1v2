//! Measurement aids for the path that sends a copy of each admitted
//! transaction to every peer (`PeerWorkers` and `send_validator_loop_message`).
//!
//! * `POSTFIAT_VALIDATOR_SEND_TIMERS=1` times each per-peer copy and writes one
//!   `forward_send_timings` event per send to the validator loop event log.
//! * `POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE=1` stops the per-peer copies.
//! * `POSTFIAT_TEST_VALIDATOR_UNSIGNED_TX_SHARE=1` sends the copies without the
//!   link-key signature, and accepts unsigned copies from peers.
//!
//! The two `POSTFIAT_TEST_` switches change what a validator sends and
//! accepts, so they are honoured only on a chain whose id is a test name
//! (`test_chain_id`). On any other chain they log one line and stay off.
//! A setting is on only when its trimmed value is exactly `1`. All three are
//! read once, when the validator loop starts (`SendPathSettings::from_env`).
//! With every setting unset this module changes nothing on the wire.
//!
//! Two more settings are for real networks and are not tied to the chain
//! id (docs/specs/tx-share-over-session-v1.md). Each is off unless set:
//!
//! * `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session` makes this validator take a
//!   transaction copy from a peer on a v2 validator session.
//! * `POSTFIAT_VALIDATOR_TX_SHARE=session` sends each copy over a validator
//!   session kept for copies, with no link-key signature, and with no new
//!   connection while a usable session is kept. A peer that does not take
//!   such copies gets signed ones (`SessionShareState`). A validator that
//!   sends this way also accepts this way.

use super::*;
use std::cell::Cell;

pub(crate) const SEND_TIMERS_ENV: &str = "POSTFIAT_VALIDATOR_SEND_TIMERS";
pub(crate) const TEST_NO_TX_SHARE_ENV: &str = "POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE";
pub(crate) const TEST_UNSIGNED_TX_SHARE_ENV: &str = "POSTFIAT_TEST_VALIDATOR_UNSIGNED_TX_SHARE";
pub(super) const SEND_TIMINGS_EVENT: &str = "forward_send_timings";
pub(crate) const TX_SHARE_ENV: &str = "POSTFIAT_VALIDATOR_TX_SHARE";
pub(crate) const TX_SHARE_ACCEPT_ENV: &str = "POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT";

/// The most tries of one copy on a session. Fewer are made when the copy's
/// deadline is seen to pass, when the peer refuses, or when the peer is
/// moved to signed copies. A copy that runs out of tries is dropped, as a
/// failed copy is dropped today; the loop's timeout paths send what still
/// matters again.
pub(super) const SESSION_SHARE_ATTEMPTS: u32 = 3;

/// A peer whose session exchanges end `NotTaken` this many times in a row
/// (closed without an answer, or the hello answered with a plain refusal)
/// is treated as a program that does not take copies on a session.
pub(super) const SESSION_SHARE_NOT_TAKEN_LIMIT: u32 = 2;

/// How long such a peer gets signed copies before the session is tried again.
pub(super) const SESSION_SHARE_RECHECK: Duration = Duration::from_secs(600);

/// A chain id must start with one of these, and have a name after it, for a
/// test switch to be honoured.
const TEST_CHAIN_ID_PREFIXES: [&str; 2] = ["perf-rig-", "local-"];

/// The one rule for whether a chain may honour the test switches. Public
/// networks are named `postfiat-...` and never match.
pub(super) fn test_chain_id(chain_id: &str) -> bool {
    TEST_CHAIN_ID_PREFIXES
        .iter()
        .any(|prefix| chain_id.len() > prefix.len() && chain_id.starts_with(prefix))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TestSwitch {
    Off,
    /// Requested on a chain that is not a test chain: behaves as off.
    Refused,
    On,
}

/// A setting is requested only when its trimmed value is exactly `1`.
fn requested(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

pub(super) fn decide_test_switch(value: Option<&str>, chain_id: &str) -> TestSwitch {
    if !requested(value) {
        TestSwitch::Off
    } else if test_chain_id(chain_id) {
        TestSwitch::On
    } else {
        TestSwitch::Refused
    }
}

/// One line per requested test switch. A failed write is ignored.
fn report_test_switch(out: &mut dyn std::io::Write, name: &str, decision: TestSwitch, chain: &str) {
    let _ = match decision {
        TestSwitch::Off => Ok(()),
        TestSwitch::On => writeln!(
            out,
            "validator-loop test switch {name}=1 is ON for test chain `{chain}`"
        ),
        TestSwitch::Refused => writeln!(
            out,
            "validator-loop test switch {name}=1 REFUSED: chain `{chain}` is not a test chain \
             (its id must start with `perf-rig-` or `local-`); running as if unset"
        ),
    };
}

/// The send-path settings, resolved once when the validator loop starts
/// and never changed afterwards. The sending code does not read them from
/// the environment again. (Opening a session reads the hello setting from
/// the environment each time; that setting is not one of these.)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SendPathSettings {
    pub(super) timers: bool,
    pub(super) no_tx_share: bool,
    pub(super) unsigned_tx_share: bool,
    /// `POSTFIAT_VALIDATOR_TX_SHARE=session`.
    pub(super) tx_share_session: bool,
    /// `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session`, or implied by sending
    /// on sessions: this validator takes a copy from a peer's v2 session.
    pub(super) tx_share_accept: bool,
}

#[cfg(test)]
thread_local! {
    /// The settings for a validator loop started on this test thread, in
    /// place of the process environment: several validators with different
    /// settings run in one test process.
    pub(super) static TEST_SETTINGS: Cell<Option<SendPathSettings>> =
        const { Cell::new(None) };
}

impl SendPathSettings {
    /// Reads the environment and reports each requested test switch on
    /// standard error. Call once, at start-up, with the chain id of the
    /// local topology.
    pub(super) fn from_env(chain_id: &str) -> Self {
        #[cfg(test)]
        if let Some(settings) = TEST_SETTINGS.with(|settings| settings.get()) {
            return settings;
        }
        let read = |name: &str| std::env::var(name).ok();
        let settings = Self::from_values(
            read(SEND_TIMERS_ENV).as_deref(),
            read(TEST_NO_TX_SHARE_ENV).as_deref(),
            read(TEST_UNSIGNED_TX_SHARE_ENV).as_deref(),
            chain_id,
            &mut std::io::stderr(),
        );
        settings.with_network_settings(
            read(TX_SHARE_ENV).as_deref(),
            read(TX_SHARE_ACCEPT_ENV).as_deref(),
        )
    }

    /// The two real-network settings. Each is on only when its trimmed
    /// value is exactly `session`; unset or any other value leaves today's
    /// behaviour. Sending on sessions implies accepting.
    pub(super) fn with_network_settings(
        self,
        tx_share: Option<&str>,
        tx_share_accept: Option<&str>,
    ) -> Self {
        let session = |value: Option<&str>| value.map(str::trim) == Some("session");
        Self {
            tx_share_session: session(tx_share),
            tx_share_accept: session(tx_share) || session(tx_share_accept),
            ..self
        }
    }

    /// The setting that needs sessions on this chain, if one is on.
    pub(super) fn session_setting(self) -> Option<String> {
        if self.tx_share_session {
            Some(format!("{TX_SHARE_ENV}=session"))
        } else if self.tx_share_accept {
            Some(format!("{TX_SHARE_ACCEPT_ENV}=session"))
        } else {
            None
        }
    }

    pub(super) fn from_values(
        timers: Option<&str>,
        no_tx_share: Option<&str>,
        unsigned_tx_share: Option<&str>,
        chain_id: &str,
        report: &mut dyn std::io::Write,
    ) -> Self {
        let mut switch = |name: &str, value: Option<&str>| {
            let decision = decide_test_switch(value, chain_id);
            report_test_switch(report, name, decision, chain_id);
            decision == TestSwitch::On
        };
        Self {
            timers: requested(timers),
            no_tx_share: switch(TEST_NO_TX_SHARE_ENV, no_tx_share),
            unsigned_tx_share: switch(TEST_UNSIGNED_TX_SHARE_ENV, unsigned_tx_share),
            tx_share_session: false,
            tx_share_accept: false,
        }
    }
}

/// True once a validator loop in this process has started with the
/// unsigned-copy switch on. While it is false a receiver refuses an unsigned
/// copy without looking anything up.
static UNSIGNED_TX_SHARE_EVER_ON: AtomicBool = AtomicBool::new(false);

impl SendPathSettings {
    /// Called once at start-up, after `from_env`.
    pub(super) fn announce(self) {
        if self.unsigned_tx_share {
            UNSIGNED_TX_SHARE_EVER_ON.store(true, Ordering::Release);
        }
    }
}

/// Receiver side of the unsigned-copy switch. Only a transaction share that
/// carries no signature can be accepted unsigned; a signed envelope, and
/// every other schema, is always checked in full. `settings` looks up what
/// the local validator loop resolved at start-up.
pub(super) fn unsigned_tx_share_accepted(
    schema: &str,
    has_auth: bool,
    chain_id: &str,
    settings: impl FnOnce() -> Option<SendPathSettings>,
) -> bool {
    unsigned_tx_share_decision(
        schema,
        has_auth,
        chain_id,
        || UNSIGNED_TX_SHARE_EVER_ON.load(Ordering::Acquire),
        settings,
    )
}

/// The order is part of the contract: the chain id is checked before
/// anything else is read, so a chain that is not a test chain refuses with
/// string comparisons alone; then the process-wide flag, read without a
/// lock; and only then the settings lookup.
pub(super) fn unsigned_tx_share_decision(
    schema: &str,
    has_auth: bool,
    chain_id: &str,
    ever_on: impl FnOnce() -> bool,
    settings: impl FnOnce() -> Option<SendPathSettings>,
) -> bool {
    !has_auth
        && schema == VALIDATOR_LOOP_TX_SHARE_SCHEMA
        && test_chain_id(chain_id)
        && ever_on()
        && settings().is_some_and(|settings| settings.unsigned_tx_share)
}

thread_local! {
    /// `Some` while this thread times one signing call: the time that call
    /// has spent in the link-key store read so far.
    static KEY_LOOKUP: Cell<Option<Duration>> = const { Cell::new(None) };
}

/// Called around the store read in `sign_transport_envelope_auth`. Returns
/// `None`, and reads no clock, unless this thread is timing a send.
#[cfg(feature = "new-devnet-accounts")]
pub(crate) fn key_lookup_started() -> Option<Instant> {
    KEY_LOOKUP.with(|spent| spent.get().map(|_| Instant::now()))
}

#[cfg(feature = "new-devnet-accounts")]
pub(crate) fn key_lookup_finished(started: Option<Instant>) {
    if let Some(started) = started {
        KEY_LOOKUP.with(|spent| {
            spent.set(spent.get().map(|total| total + started.elapsed()));
        });
    }
}

thread_local! {
    /// The deadline of the copy this thread is signing, while it signs one
    /// that has a deadline.
    static SIGNATURE_DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Sets this thread's signature deadline for one signing call and puts the
/// earlier value back when dropped, also when the call panics.
struct SignatureDeadlineScope(Option<Instant>);

impl SignatureDeadlineScope {
    fn enter(deadline: Option<Instant>) -> Self {
        Self(SIGNATURE_DEADLINE.with(|current| current.replace(deadline)))
    }
}

impl Drop for SignatureDeadlineScope {
    fn drop(&mut self) {
        SIGNATURE_DEADLINE.with(|current| current.set(self.0));
    }
}

#[cfg(test)]
thread_local! {
    /// Test hook: a pause on this thread after the key lookup, before the
    /// last deadline check and the signing call.
    pub(super) static TEST_PAUSE_AFTER_KEY_LOOKUP: Cell<Duration> =
        const { Cell::new(Duration::ZERO) };
}

/// Called by `sign_transport_envelope_auth` after the key lookup, as the
/// last operation before each signing call. An error when this thread signs
/// a copy and this check observes that the copy's deadline has passed;
/// otherwise, and for every message without a deadline, nothing.
///
/// The check and the signing call are two operations. What is guaranteed is
/// that signing is refused when this last check sees an expired deadline.
/// When the signing work itself begins after a check that passed is not
/// controlled here: a signer process decides that for itself.
pub(crate) fn signature_may_start() -> Result<(), String> {
    #[cfg(test)]
    thread::sleep(TEST_PAUSE_AFTER_KEY_LOOKUP.with(|pause| pause.get()));
    match SIGNATURE_DEADLINE.with(|deadline| deadline.get()) {
        Some(deadline) if Instant::now() >= deadline => {
            Err("the copy's deadline passed after the key lookup, before its signature".to_string())
        }
        _ => {
            #[cfg(test)]
            CountedSignature::passed_the_last_check();
            Ok(())
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The copy this thread is signing, for the test counters: its sending
    /// data directory, whether it is a fallback copy, and whether its
    /// signature has passed the last check.
    static COUNTED_SIGNATURE: std::cell::RefCell<Option<(PathBuf, bool, bool)>> =
        const { std::cell::RefCell::new(None) };
}

/// Test counters of one signing call of a copy. A signature is counted, and
/// a fallback signature is counted as in progress, at the last deadline
/// check, when that check lets the signing call go ahead; a refused one is
/// not counted. In progress ends when this is dropped, also on a panic.
#[cfg(test)]
struct CountedSignature;

#[cfg(test)]
impl CountedSignature {
    fn enter(data_dir: &Path, fallback: bool) -> Self {
        COUNTED_SIGNATURE
            .with(|copy| *copy.borrow_mut() = Some((data_dir.to_path_buf(), fallback, false)));
        Self
    }

    fn passed_the_last_check() {
        COUNTED_SIGNATURE.with(|copy| {
            if let Some((data_dir, fallback, passed)) = copy.borrow_mut().as_mut() {
                if !*passed {
                    *passed = true;
                    count_share_signature(data_dir);
                    if *fallback {
                        let now = FALLBACK_IN_PROGRESS.fetch_add(1, Ordering::SeqCst) + 1;
                        FALLBACK_PEAK.fetch_max(now, Ordering::SeqCst);
                    }
                }
            }
        });
    }
}

#[cfg(test)]
impl Drop for CountedSignature {
    fn drop(&mut self) {
        if let Some((_, true, true)) = COUNTED_SIGNATURE.with(|copy| copy.borrow_mut().take()) {
            FALLBACK_IN_PROGRESS.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn duration_ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Receiver side of a copy that arrived on a validator session whose peer is
/// `session_peer`. The session stands in for the link-key signature, so the
/// copy must carry none, must be a transaction copy, and must name the
/// session peer as its sender. Timeout votes and batch pulls keep their
/// signature and are refused here. `accepted` is this validator's own
/// setting; the listener has already closed the connection without it.
pub(super) fn check_session_copy(
    schema: &str,
    has_auth: bool,
    frame_from: &str,
    session_peer: &str,
    accepted: bool,
) -> Result<(), String> {
    if schema != VALIDATOR_LOOP_TX_SHARE_SCHEMA {
        return Err("only a transaction copy travels on a validator session".to_string());
    }
    if !accepted {
        return Err("this validator does not take transaction copies on a session".to_string());
    }
    if has_auth {
        return Err("request differs from authenticated validator session".to_string());
    }
    if frame_from != session_peer {
        return Err("validator loop tx share sender is not the session peer".to_string());
    }
    Ok(())
}

/// The length of the `auth` object a signed copy from `signer` carries on a
/// chain with registered profiles: every field has a fixed length.
pub(super) fn signed_copy_auth_len(signer: &str) -> usize {
    let scheme = postfiat_types::validator_profile::EMERGENCY;
    serde_json::to_string(&TransportEnvelopeAuth {
        schema: TRANSPORT_AUTH_SCHEMA.into(),
        signer: signer.into(),
        algorithm_id: scheme.algorithm_id().into(),
        public_key_hex: "0".repeat(2 * scheme.public_key_len()),
        signature_hex: "0".repeat(2 * scheme.signature_len()),
    })
    .map_or(0, |json| json.len())
}

/// A session copy is accepted up to the size at which the same copy with
/// its link-key signature would still fit one frame. So the largest copy
/// the signed path takes is the largest the session path takes.
pub(super) fn check_session_copy_size(
    line_len: usize,
    signer: &str,
    frame_limit: u64,
) -> Result<(), String> {
    // The signed line with its newline, which the frame reader counts.
    let signed_len = line_len
        .saturating_sub("null".len())
        .saturating_add(signed_copy_auth_len(signer))
        .saturating_add(1);
    if signed_len as u64 > frame_limit {
        return Err(format!(
            "transaction copy is {signed_len} bytes with a signature, above the frame limit {frame_limit}"
        ));
    }
    Ok(())
}

/// How one copy left this validator.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SharePath {
    /// A new connection and a link-key signature: the default.
    #[default]
    Signed,
    /// A validator session kept for copies, no link-key signature.
    Session,
    /// The signed path, for a peer judged not to take copies on a session.
    SignedFallback,
}

impl SharePath {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Signed => "signed",
            Self::Session => "session",
            Self::SignedFallback => "signed_fallback",
        }
    }
}

/// Why a copy sent on a session did not get an ack.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    all(not(test), not(feature = "new-devnet-accounts")),
    expect(
        dead_code,
        reason = "a build without validator sessions never sends on one"
    )
)]
pub(super) enum SessionSendError {
    /// Transient: no connection to the peer.
    Unreachable(String),
    /// Transient: the peer took the connection and did not take the copy on
    /// a session. Two causes: it closed the connection without an answer,
    /// at set-up or after the copy; or it answered the hello with a plain
    /// refusal line in place of a session reply.
    NotTaken(String),
    /// Transient: a timeout or a local error before an answer.
    Failed(String),
    /// Transient: the peer answered that its store is busy.
    Busy(String),
    /// Terminal: the peer answered with a refusal. Not tried again.
    Refused(String),
    /// Protocol error: the peer answered with something that is neither an
    /// ack for this copy nor a refusal. Not tried again, and logged.
    Protocol(String),
}

/// What an exchange on a session tells the sender about its peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ShareOutcome {
    /// The peer answered on the session: an ack, a refusal, or anything else.
    Answered,
    /// The peer took the connection and either closed it without an
    /// answer, or answered the hello with a plain refusal line.
    NotTaken,
    /// No answer for another reason: no connection, a timeout, a local error.
    NoAnswer,
}

impl SessionSendError {
    pub(super) fn message(&self) -> &str {
        match self {
            Self::Unreachable(message)
            | Self::NotTaken(message)
            | Self::Failed(message)
            | Self::Busy(message)
            | Self::Refused(message)
            | Self::Protocol(message) => message,
        }
    }

    /// Whether the same copy may be tried again on a session.
    pub(super) fn transient(&self) -> bool {
        matches!(
            self,
            Self::Unreachable(_) | Self::NotTaken(_) | Self::Failed(_) | Self::Busy(_)
        )
    }

    pub(super) fn outcome(&self) -> ShareOutcome {
        match self {
            Self::NotTaken(_) => ShareOutcome::NotTaken,
            Self::Unreachable(_) | Self::Failed(_) => ShareOutcome::NoAnswer,
            Self::Busy(_) | Self::Refused(_) | Self::Protocol(_) => ShareOutcome::Answered,
        }
    }
}

/// What one sending thread knows about its peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SharePeerState {
    /// Copies go on the session. `closes` counts the session exchanges in a
    /// row, up to now, that ended `NotTaken`: 0 or 1.
    Session { closes: u32 },
    /// Copies go the signed way until `until`.
    Signed { until: Instant },
}

/// The fallback state machine of one peer. The whole table, which
/// `record` and `route` implement line for line:
///
/// | State        | Event                                  | Next state            |
/// |--------------|----------------------------------------|-----------------------|
/// | Session(0)   | exchange: Answered                     | Session(0)            |
/// | Session(0)   | exchange: NoAnswer                     | Session(0)            |
/// | Session(0)   | exchange: NotTaken                     | Session(1)            |
/// | Session(1)   | exchange: Answered                     | Session(0)            |
/// | Session(1)   | exchange: NoAnswer                     | Session(0)            |
/// | Session(1)   | exchange: NotTaken                     | Signed(now + recheck) |
/// | Signed(t)    | next copy, now < t                     | Signed(t)             |
/// | Signed(t)    | next copy, now >= t                    | Session(0)            |
/// | Signed(t)    | result of a signed copy, any           | Signed(t)             |
/// | any          | the process starts again               | Session(0)            |
///
/// The state lives in memory, per peer, and carries from one copy to the
/// next. "In a row" is literal: any other outcome in between starts the
/// count again.
#[derive(Debug)]
pub(super) struct SessionShareState {
    state: SharePeerState,
    recheck: Duration,
}

/// Test hook: a recheck time in milliseconds in place of ten minutes, for
/// sending threads started after it is set; 0 leaves ten minutes.
#[cfg(test)]
pub(super) static TEST_RECHECK_MS: AtomicU64 = AtomicU64::new(0);

impl Default for SessionShareState {
    fn default() -> Self {
        #[cfg(test)]
        if let recheck @ 1.. = TEST_RECHECK_MS.load(Ordering::Acquire) {
            return Self::with_recheck(Duration::from_millis(recheck));
        }
        Self::with_recheck(SESSION_SHARE_RECHECK)
    }
}

impl SessionShareState {
    pub(super) fn with_recheck(recheck: Duration) -> Self {
        Self {
            state: SharePeerState::Session { closes: 0 },
            recheck,
        }
    }

    #[cfg(test)]
    pub(super) fn in_state(state: SharePeerState) -> Self {
        Self {
            state,
            ..Self::with_recheck(SESSION_SHARE_RECHECK)
        }
    }

    #[cfg(test)]
    pub(super) fn state(&self) -> SharePeerState {
        self.state
    }

    /// How the next copy goes. Leaves `Signed` once its time has passed.
    pub(super) fn route(&mut self, now: Instant) -> SharePath {
        match self.state {
            SharePeerState::Session { .. } => SharePath::Session,
            SharePeerState::Signed { until } if now < until => SharePath::SignedFallback,
            SharePeerState::Signed { .. } => {
                self.state = SharePeerState::Session { closes: 0 };
                SharePath::Session
            }
        }
    }

    /// Records the outcome of one session exchange. True when the peer is
    /// now judged not to take copies on a session.
    pub(super) fn record(&mut self, outcome: ShareOutcome, now: Instant) -> bool {
        let SharePeerState::Session { closes } = self.state else {
            // Outcomes of signed copies do not move the state.
            return false;
        };
        self.state = match outcome {
            ShareOutcome::Answered | ShareOutcome::NoAnswer => {
                SharePeerState::Session { closes: 0 }
            }
            ShareOutcome::NotTaken if closes + 1 < SESSION_SHARE_NOT_TAKEN_LIMIT => {
                SharePeerState::Session { closes: closes + 1 }
            }
            ShareOutcome::NotTaken => SharePeerState::Signed {
                until: now + self.recheck,
            },
        };
        matches!(self.state, SharePeerState::Signed { .. })
    }
}

/// Signed transaction copies (default and fallback) of this process pass here one at a time: a turn
/// is held from before the call until it returns. So whatever state the
/// peers are in, this process is inside at most one such call.
static FALLBACK_SIGNATURES: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// One turn at the transaction signing gate; the turn ends when this is dropped.
struct FallbackTurn;

impl FallbackTurn {
    /// Waits for the turn and asks to wait no longer than `deadline`. The
    /// deadline is looked at once more at the moment the turn would be
    /// granted: a copy whose deadline is seen to have passed then gets none.
    fn take(deadline: Option<Instant>) -> Result<Self, String> {
        let expired = || deadline.is_some_and(|deadline| Instant::now() >= deadline);
        let late = || Err("the copy's deadline passed while it waited to be signed".to_string());
        let (busy, freed) = &FALLBACK_SIGNATURES;
        let mut taken = busy.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        while *taken {
            let wait = match deadline {
                Some(deadline) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return late();
                    }
                    left
                }
                None => Duration::from_secs(1),
            };
            taken = freed
                .wait_timeout(taken, wait)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        if expired() {
            return late();
        }
        *taken = true;
        Ok(Self)
    }
}

#[cfg(test)]
thread_local! {
    /// Test hook: a pause on this thread between the grant of the fallback
    /// turn and the signature.
    pub(super) static TEST_PAUSE_BEFORE_SIGNATURE: Cell<Duration> =
        const { Cell::new(Duration::ZERO) };
}

impl Drop for FallbackTurn {
    fn drop(&mut self) {
        let (busy, freed) = &FALLBACK_SIGNATURES;
        *busy.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = false;
        // Every waiter is woken: one that finds its deadline passed leaves
        // without the turn, and the others must not sleep on beside a free
        // gate.
        freed.notify_all();
    }
}

/// Test counters, by sending data directory: signing calls for transaction
/// copies that the last deadline check let through, and the most fallback
/// signatures in progress at once.
#[cfg(test)]
pub(super) static SHARE_SIGNATURES: Mutex<BTreeMap<PathBuf, usize>> = Mutex::new(BTreeMap::new());
#[cfg(test)]
pub(super) static FALLBACK_IN_PROGRESS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
#[cfg(test)]
pub(super) static FALLBACK_PEAK: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[cfg(test)]
fn count_share_signature(data_dir: &Path) {
    *SHARE_SIGNATURES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .entry(data_dir.to_path_buf())
        .or_default() += 1;
}

#[cfg(test)]
pub(super) fn share_signatures(data_dir: &Path) -> usize {
    SHARE_SIGNATURES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(data_dir)
        .copied()
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy)]
pub(super) enum SendStep {
    Connect,
    Write,
    Answer,
}

/// The measured steps of one per-peer copy. A step the send did not reach
/// stays at zero.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct SendTimings {
    pub(super) tx_ids: Vec<String>,
    pub(super) message_id: String,
    pub(super) key_lookup_ms: f64,
    pub(super) sign_ms: f64,
    pub(super) connect_ms: f64,
    pub(super) write_ms: f64,
    pub(super) answer_ms: f64,
}

/// What one call of `send_validator_loop_message` does beyond the default.
/// `SendOptions::default()` is the unchanged behaviour.
#[derive(Debug, Default)]
pub(super) struct SendOptions {
    pub(super) skip_signature: bool,
    pub(super) timings: Option<SendTimings>,
    /// How this copy leaves; named in the timings event.
    pub(super) path: SharePath,
    /// The one deadline of this copy, when it has one: every later step
    /// gets what is left of it.
    pub(super) deadline: Option<Instant>,
    /// When the copy was put in the peer's queue and when its thread took it.
    pub(super) queued: Option<(Instant, Instant)>,
    /// The try this is, from 1, for a copy that may be tried again.
    pub(super) attempt: u32,
    /// Time spent waiting for a turn at the fallback gate.
    pub(super) gate_wait: Duration,
}

impl SendOptions {
    /// `tx_ids` is `Some` for a transaction share when the timers are on.
    pub(super) fn for_message(
        settings: SendPathSettings,
        schema: &str,
        tx_ids: Option<Vec<String>>,
    ) -> Self {
        let share = schema == VALIDATOR_LOOP_TX_SHARE_SCHEMA;
        Self {
            skip_signature: share && settings.unsigned_tx_share,
            timings: tx_ids
                .filter(|_| share && settings.timers)
                .map(|tx_ids| SendTimings {
                    tx_ids,
                    ..SendTimings::default()
                }),
            ..Self::default()
        }
    }

    /// The same message on another path.
    pub(super) fn on_path(mut self, path: SharePath) -> Self {
        self.path = path;
        self
    }

    /// The timeout of the next step: `timeout_ms`, cut to what is left of
    /// the copy's deadline. Without a deadline it is `timeout_ms`, as before.
    pub(super) fn step_timeout_ms(&self, timeout_ms: u64) -> Result<u64, String> {
        let Some(deadline) = self.deadline else {
            return Ok(timeout_ms);
        };
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        if left == 0 {
            return Err("the copy's deadline passed".to_string());
        }
        Ok(timeout_ms.min(left))
    }

    /// The times of one exchange on a session: dial, set-up and sealing as
    /// `connect_ms`; no key lookup and no signature.
    #[cfg(feature = "new-devnet-accounts")]
    pub(super) fn note_session_exchange(&mut self, connect_ms: f64, write_ms: f64, read_ms: f64) {
        if let Some(timings) = self.timings.as_mut() {
            timings.connect_ms = connect_ms;
            timings.write_ms = write_ms;
            timings.answer_ms = read_ms;
        }
    }

    /// Runs the link-key signature of one copy. Each signature waits
    /// for its turn first and stops waiting when it sees the copy's deadline
    /// has come; the wait is reported apart from `sign_ms`.
    ///
    /// The copy's deadline is checked when the turn is granted, again
    /// before the signing code is entered, and once more inside it, after
    /// the key lookup, as the last operation before the signing call
    /// (`signature_may_start`). Signing is refused when that last check
    /// observes an expired deadline. A signing call that was made is not
    /// interrupted; nothing here bounds when it begins its work or ends.
    pub(super) fn sign_copy<T>(
        &mut self,
        _data_dir: &Path,
        run: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        let _turn = if matches!(self.path, SharePath::Signed | SharePath::SignedFallback) {
            let waited = Instant::now();
            let turn = FallbackTurn::take(self.deadline);
            // Recorded before a refusal is passed on: a copy that spent its
            // whole budget waiting reports that wait.
            self.gate_wait = waited.elapsed();
            Some(turn?)
        } else {
            None
        };
        #[cfg(test)]
        thread::sleep(TEST_PAUSE_BEFORE_SIGNATURE.with(|pause| pause.get()));
        if self
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err("the copy's deadline passed before its signature".to_string());
        }
        // Test counters: the signature is counted where the last check
        // lets it through (`signature_may_start`), not here.
        #[cfg(test)]
        let _counted = CountedSignature::enter(_data_dir, _turn.is_some());
        let _scope = SignatureDeadlineScope::enter(self.deadline);
        self.timed_sign(run)
    }

    pub(super) fn note_message_id(&mut self, message_id: &str) {
        if let Some(timings) = self.timings.as_mut() {
            timings.message_id = message_id.to_string();
        }
    }

    /// Runs the signing call. With timers on, splits its time into the store
    /// read of the link-key lookup and everything else.
    pub(super) fn timed_sign<T>(&mut self, run: impl FnOnce() -> T) -> T {
        let Some(timings) = self.timings.as_mut() else {
            return run();
        };
        KEY_LOOKUP.with(|spent| spent.set(Some(Duration::ZERO)));
        let started = Instant::now();
        let out = run();
        let total = started.elapsed();
        let lookup = KEY_LOOKUP
            .with(|spent| spent.take())
            .unwrap_or_default()
            .min(total);
        timings.key_lookup_ms = duration_ms(lookup);
        timings.sign_ms = duration_ms(total - lookup);
        out
    }

    pub(super) fn timed<T>(&mut self, step: SendStep, run: impl FnOnce() -> T) -> T {
        let Some(timings) = self.timings.as_mut() else {
            return run();
        };
        let started = Instant::now();
        let out = run();
        let ms = duration_ms(started.elapsed());
        match step {
            SendStep::Connect => timings.connect_ms = ms,
            SendStep::Write => timings.write_ms = ms,
            SendStep::Answer => timings.answer_ms = ms,
        }
        out
    }

    /// The fields of the `forward_send_timings` event, when this send was timed.
    pub(super) fn event_fields(&self, target: &str, ok: bool) -> Option<serde_json::Value> {
        let timings = self.timings.as_ref()?;
        Some(serde_json::json!({
            "to": target,
            "message_id": timings.message_id,
            "tx_ids": timings.tx_ids,
            "ok": ok,
            "path": self.path.name(),
            "attempt": self.attempt,
            "queue_wait_ms": self
                .queued
                .map(|(queued, taken)| duration_ms(taken.saturating_duration_since(queued))),
            "gate_wait_ms": duration_ms(self.gate_wait),
            "total_ms": self.queued.map(|(queued, _)| duration_ms(queued.elapsed())),
            "send_timings_ms": {
                "key_lookup_ms": timings.key_lookup_ms,
                "sign_ms": timings.sign_ms,
                "connect_ms": timings.connect_ms,
                "write_ms": timings.write_ms,
                "answer_ms": timings.answer_ms,
            },
        }))
    }
}

#[cfg(test)]
#[path = "send_path_tests.rs"]
mod tests;
