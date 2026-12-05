//! Thread-local probes for the validator path regression.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Counts {
    pub ledger_reads: usize,
    pub decodes: usize,
    pub encodes: usize,
    pub sidecar_writes: usize,
    pub anchor_reads: usize,
    pub writes: usize,
}
thread_local! {
    static COUNTS: std::cell::Cell<Counts> = std::cell::Cell::default();
}
pub(super) fn increment(field: impl FnOnce(&mut Counts) -> &mut usize) {
    COUNTS.with(|counts| {
        let mut next = counts.get();
        *field(&mut next) += 1;
        counts.set(next);
    });
}
pub fn take() -> Counts {
    COUNTS.with(|counts| counts.take())
}

pub fn ledger_encoded() {
    increment(|c| &mut c.encodes);
}

pub fn sidecar_published() {
    increment(|c| &mut c.sidecar_writes);
}
