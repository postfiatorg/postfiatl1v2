//! Tables of a redb file: entries and byte counts, and current_state_v1 value sizes.
use redb::{ReadOnlyDatabase, ReadableDatabase, ReadableTable, ReadableTableMetadata, TableDefinition, TableHandle};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: redb-stats FILE")?;
    let db = ReadOnlyDatabase::open(&path)?;
    let tx = db.begin_read()?;
    println!("table\tentries\tstored_bytes\tmetadata_bytes\tfragmented_bytes\tleaf_pages\tbranch_pages\ttree_height");
    let names: Vec<String> = tx.list_tables()?.map(|t| t.name().to_string()).collect();
    for name in &names {
        let table = tx.open_table(TableDefinition::<&[u8], &[u8]>::new(name))?;
        let s = table.stats()?;
        println!("{name}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", table.len()?, s.stored_bytes(), s.metadata_bytes(),
            s.fragmented_bytes(), s.leaf_pages(), s.branch_pages(), s.tree_height());
    }
    let state = tx.open_table(TableDefinition::<&[u8], &[u8]>::new("current_state_v1"))?;
    println!("\ncurrent_state_v1 key\tvalue_bytes (1-byte version + 48-byte MAC + JSON)");
    for entry in state.iter()? {
        let (k, v) = entry?;
        println!("{}\t{}", String::from_utf8_lossy(k.value()), v.value().len());
    }
    Ok(())
}
