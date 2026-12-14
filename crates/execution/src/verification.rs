//! Only cache pure cryptographic results for one execute/claim pair. Authority,
//! domain, appointment, sequence and fee checks still run against current state.
use postfiat_crypto_provider::{signature, SignatureError, SignatureScheme};
use std::cell::RefCell;

struct Check {
    scheme: SignatureScheme,
    key: Vec<u8>,
    context: Vec<u8>,
    message: Vec<u8>,
    signature: Vec<u8>,
    result: Result<(), SignatureError>,
}

thread_local! {
    static CHECKS: RefCell<Option<Vec<Check>>> = const { RefCell::new(None) };
    #[cfg(test)]
    pub(crate) static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A synchronous scope on the execution thread, including unwinding and nesting.
pub fn with_transaction_verification<T>(execute: impl FnOnce() -> T) -> T {
    struct Reset(Option<Vec<Check>>);
    impl Drop for Reset {
        fn drop(&mut self) {
            CHECKS.set(self.0.take());
        }
    }
    let _reset = Reset(CHECKS.replace(Some(Vec::new())));
    execute()
}

pub(super) fn verify(
    scheme: SignatureScheme,
    key: &[u8],
    context: &[u8],
    message: &[u8],
    sig: &[u8],
) -> Result<(), SignatureError> {
    let hit = CHECKS.with_borrow(|slot| {
        slot.as_ref()?
            .iter()
            .find(|c| {
                c.scheme == scheme
                    && c.key == key
                    && c.context == context
                    && c.message == message
                    && c.signature == sig
            })
            .map(|c| c.result.clone())
    });
    if let Some(result) = hit {
        return result;
    }
    #[cfg(test)]
    CALLS.set(CALLS.get() + 1);
    let result = signature::verify(scheme, key, context, message, sig);
    // Two legs for swaps. Bound even malformed lengths outside batch validation.
    if key.len() == scheme.public_key_len()
        && sig.len() == scheme.signature_len()
        && context.len() <= 255
        && message.len() <= 1 << 20
    {
        CHECKS.with_borrow_mut(|slot| {
            if let Some(entries) = slot {
                if entries.len() < 2 {
                    entries.push(Check {
                        scheme,
                        key: key.to_vec(),
                        context: context.to_vec(),
                        message: message.to_vec(),
                        signature: sig.to_vec(),
                        result: result.clone(),
                    });
                }
            }
        });
    }
    result
}
