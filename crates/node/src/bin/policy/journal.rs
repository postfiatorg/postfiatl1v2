use super::Result;
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};
pub(super) fn reserve(journal: &Path, slot: &str, bytes: &[u8]) -> Result<()> {
    let mark = journal.join(slot);
    // A crash during a write leaves a closed slot. Never reply until both
    // file and parent directory are durable. Retrying identical bytes is safe.
    match File::create_new(&mark) {
        Ok(mut f) => {
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if fs::read(&mark)? != bytes {
                return Err("conflicting commitment".into());
            }
            File::open(&mark)?.sync_all()?;
        }
        Err(e) => return Err(e.into()),
    }
    File::open(journal)?.sync_all()?;
    Ok(())
}
