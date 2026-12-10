//! Several execution readers select a first or last eligible record. Authenticate
//! predecessor links keyed by record identity so a splice changes only its edges.
use super::*;

fn links<T: LedgerRecord>(rows: &LedgerVec<T>, tag: u8, out: &mut Rows) -> io::Result<()> {
    let mut previous = None;
    for row in rows {
        let id = row.identity()?;
        identity::insert(out, key(tag, &id), encode(&previous)?)?;
        previous = Some(id);
    }
    Ok(())
}

fn reorder<T: LedgerRecord>(records: &mut LedgerVec<T>, tag: u8, rows: &Rows) -> io::Result<()> {
    let mut successors = BTreeMap::new();
    for row in std::mem::take(records) {
        let id = row.identity()?;
        let previous: Option<Vec<u8>> = read(
            rows.get(&key(tag, &id))
                .ok_or_else(|| bad("missing order link"))?,
        )?;
        if successors.insert(previous, (id, row)).is_some() {
            return Err(bad("branch in ledger order"));
        }
    }
    let mut previous = None;
    while let Some((id, row)) = successors.remove(&previous) {
        records.push(row);
        previous = Some(id);
    }
    if !successors.is_empty() {
        return Err(bad("broken ledger order"));
    }
    Ok(())
}

fn changed<T: LedgerRecord>(
    records: &LedgerVec<T>,
    tag: u8,
    mirror: &Mirror,
    out: &mut Changes,
) -> io::Result<()> {
    let data_tag = tag - 128;
    if let Some((touched, old)) = records.edits(&mirror.epoch, data_tag) {
        let mut candidates = Changes::new();
        for k in old {
            if k[0] == data_tag {
                candidates.insert(key(tag, &k[1..]), None);
            }
        }
        for &i in touched {
            for slot in [i, i + 1] {
                if let Some(row) = records.get(slot) {
                    let previous = slot
                        .checked_sub(1)
                        .map(|j| records[j].identity())
                        .transpose()?;
                    candidates.insert(key(tag, &row.identity()?), Some(encode(&previous)?));
                }
            }
        }
        for (k, v) in candidates {
            mirror.compare(k, v, out);
        }
    } else {
        let mut current = Rows::new();
        links(records, tag, &mut current)?;
        mirror.compare_namespace(tag, &current, out);
        for (k, v) in current {
            mirror.compare(k, Some(v), out);
        }
    }
    Ok(())
}

macro_rules! ordered_fields {
    ($($tag:literal => $field:ident),+ $(,)?) => {
        pub const ORDER_FIELDS: &[(u8, &str)] = &[$(($tag, stringify!($field))),+];
        pub(super) fn is_order_tag(tag: u8) -> bool { matches!(tag, $($tag)|+) }

        pub(super) fn all(l: &LedgerState, out: &mut Rows) -> io::Result<()> {
            $(links(&l.$field,$tag,out)?;)+
            Ok(())
        }
        pub(super) fn changes(l: &LedgerState, m: &Mirror, out: &mut Changes) -> io::Result<()> {
            $(changed(&l.$field,$tag,m,out)?;)+
            Ok(())
        }
        pub(super) fn restore(l: &mut LedgerState, rows: &Rows) -> io::Result<()> {
            $(reorder(&mut l.$field,$tag,rows)?;)+
            Ok(())
        }
    }
}
ordered_fields! {
    146 => vault_bridge_receipts,
    147 => vault_bridge_bucket_states,
    150 => vault_bridge_deposits,
    151 => pftl_uniswap_routes,
    157 => fastpay_recovery_committees,
    166 => fastswap_committees,
    168 => fast_lane_checkpoint_anchors,
    170 => ethereum_arbitrum_finality_states,
    171 => arc_finality_states,
    175 => fast_ingress_campaigns,
}
