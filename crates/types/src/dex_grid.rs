//! Signed, height-scheduled market parameters. The smaller asset ID is base,
//! so both directions use the same price lattice and the same executable lot.
use crate::{offer_book_key, GovernanceState};

pub const DEX_GRID_PREFIX: &str = "dex_tick_lot_v1:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DexGrid {
    lot: u64,
    tick: u64,
}

impl DexGrid {
    /// The amendment value is its execution height. Bind both resolutions
    /// into the signed kind and reject aliases of the same market or number.
    pub fn parse(kind: &str) -> Result<(&str, &str, Self), String> {
        let invalid = || "expected dex_tick_lot_v1:base:quote:lot:tick".to_string();
        let mut fields = kind
            .strip_prefix(DEX_GRID_PREFIX)
            .ok_or_else(invalid)?
            .split(':');
        let base = fields.next().ok_or_else(invalid)?;
        let quote = fields.next().ok_or_else(invalid)?;
        offer_book_key(base, quote)?;
        if base >= quote {
            return Err("DEX base must precede quote in asset ID order".into());
        }
        let resolution = |s: &str| {
            s.parse::<u64>()
                .ok()
                .filter(|n| *n >= 2 && n.to_string() == s)
                .ok_or_else(|| "DEX lot and tick must each be at least two atoms".to_string())
        };
        let lot = resolution(fields.next().ok_or_else(invalid)?)?;
        let tick = resolution(fields.next().ok_or_else(invalid)?)?;
        if fields.next().is_some() {
            return Err(invalid());
        }
        Ok((base, quote, Self { lot, tick }))
    }

    /// Return the smallest executable (sell, buy) lot. Exact division avoids
    /// rounding an ask down or a bid up, including at u64::MAX.
    pub fn units(self, sells_base: bool, sell: u64, buy: u64) -> Result<(u64, u64), &'static str> {
        let (base, quote) = if sells_base { (sell, buy) } else { (buy, sell) };
        if base < self.lot || !base.is_multiple_of(self.lot) {
            return Err("offer_invalid_lot");
        }
        let lots = base / self.lot;
        let price = quote / lots;
        if price < self.tick || !quote.is_multiple_of(lots) || !price.is_multiple_of(self.tick) {
            return Err("offer_invalid_tick");
        }
        Ok(if sells_base {
            (self.lot, price)
        } else {
            (price, self.lot)
        })
    }
}

impl GovernanceState {
    /// Latest effective height wins, then latest commitment for a tied height.
    pub fn dex_grid(&self, a: &str, b: &str, height: u64) -> Option<DexGrid> {
        let (base, quote) = if a < b { (a, b) } else { (b, a) };
        self.amendments
            .iter()
            .filter(|am| {
                am.value > 0
                    && u64::from(am.value) <= height
                    && am.kind.starts_with(DEX_GRID_PREFIX)
            })
            .filter_map(|am| {
                let (x, y, grid) = DexGrid::parse(&am.kind).ok()?;
                ((x, y) == (base, quote)).then_some((am.value, grid))
            })
            .max_by_key(|&(at, _)| at)
            .map(|(_, grid)| grid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dex_grid_canonical_pair_exact_ticks_and_extreme_amounts() {
        let id = "a".repeat(96);
        let parse = |params: &str| {
            DexGrid::parse(&format!("{DEX_GRID_PREFIX}PFT:{id}:{params}")).map(|(_, _, g)| g)
        };
        for bad in [
            "0:2",
            "1:2",
            "2:1",
            "2:0",
            "02:2",
            "2:+2",
            "2:2:2",
            "2:18446744073709551616",
        ] {
            assert!(parse(bad).is_err());
        }
        assert!(DexGrid::parse(&format!("{DEX_GRID_PREFIX}{id}:PFT:10:2")).is_err());
        let g = parse("10:2").unwrap();
        assert_eq!(g.units(true, 30, 18), Ok((10, 6)));
        assert_eq!(g.units(false, 18, 30), Ok((6, 10)));
        assert_eq!(g.units(true, 30, 19), Err("offer_invalid_tick"));
        assert_eq!(g.units(false, 15, 30), Err("offer_invalid_tick"));
        assert_eq!(g.units(false, 1, 30), Err("offer_invalid_tick"));
        assert_eq!(g.units(true, 11, 12), Err("offer_invalid_lot"));
        let max = u64::MAX;
        let g = parse(&format!("{max}:{max}")).unwrap();
        assert_eq!(g.units(true, max, max), Ok((max, max)));
        assert_eq!(g.units(true, max, max - 1), Err("offer_invalid_tick"));
    }
}
