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

use super::*;
use std::cell::Cell;

pub(crate) const SEND_TIMERS_ENV: &str = "POSTFIAT_VALIDATOR_SEND_TIMERS";
pub(crate) const TEST_NO_TX_SHARE_ENV: &str = "POSTFIAT_TEST_VALIDATOR_NO_TX_SHARE";
pub(crate) const TEST_UNSIGNED_TX_SHARE_ENV: &str = "POSTFIAT_TEST_VALIDATOR_UNSIGNED_TX_SHARE";
pub(super) const SEND_TIMINGS_EVENT: &str = "forward_send_timings";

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

/// The three settings, resolved once when the validator loop starts and
/// never changed afterwards. Nothing on the message path reads the
/// environment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SendPathSettings {
    pub(super) timers: bool,
    pub(super) no_tx_share: bool,
    pub(super) unsigned_tx_share: bool,
}

impl SendPathSettings {
    /// Reads the environment and reports each requested test switch on
    /// standard error. Call once, at start-up, with the chain id of the
    /// local topology.
    pub(super) fn from_env(chain_id: &str) -> Self {
        let read = |name: &str| std::env::var(name).ok();
        Self::from_values(
            read(SEND_TIMERS_ENV).as_deref(),
            read(TEST_NO_TX_SHARE_ENV).as_deref(),
            read(TEST_UNSIGNED_TX_SHARE_ENV).as_deref(),
            chain_id,
            &mut std::io::stderr(),
        )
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

fn duration_ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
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
        }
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
