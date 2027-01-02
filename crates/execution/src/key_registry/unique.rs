//! Reject repeated names before a typed map could overwrite a value.
use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use std::{collections::BTreeSet, fmt};
pub(super) struct Unique(bool);

pub(super) fn check(bytes: &[u8]) -> super::Result<()> {
    let Unique(deposit) = serde_json::from_slice(bytes).map_err(|_| "invalid or duplicate JSON")?;
    if deposit {
        return Err("fastpay_deposit requires joined tree");
    }
    Ok(())
}
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(Unique(false))
    }
}
impl<'de> Visitor<'de> for Unique {
    type Value = Self;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unique JSON members")
    }
    fn visit_unit<E>(self) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_str<E>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self, A::Error> {
        while seq.next_element::<Self>()?.is_some() {}
        Ok(self)
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self, A::Error> {
        let mut seen = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key) {
                return Err(A::Error::custom("duplicate field"));
            }
            map.next_value::<Self>()?;
        }
        Ok(Unique(seen.contains("fastpay_deposit")))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_are_scanned_as_text() {
        // u128 amounts exceed u64. The scan must not depend on a decimal conversion.
        for ok in [
            "{\"a\":18446744073709551616}",
            "{\"a\":340282366920938463463374607431768211455}",
        ] {
            assert!(super::check(ok.as_bytes()).is_ok(), "{ok}");
        }
        assert!(super::check(b"{\"a\":1,\"a\":18446744073709551616}").is_err());
    }
}
