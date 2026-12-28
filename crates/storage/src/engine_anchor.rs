//! Node-local checkpoint state, sealed to the installed engine manifest.
use super::*;

const CHUNK: usize = 1 << 20;

impl NodeStore {
    pub fn write_engine_anchor(&self, manifest: &[u8; 32], body: &[u8]) -> io::Result<()> {
        self.ensure_writable()?;
        let dir = self.data_dir.join("ledger-engine-anchors");
        fs::create_dir_all(&dir)?;
        sync_parent_dir(&dir)?;
        let label = format!("engine-anchor-{}", to_hex(manifest));
        let mut tags = Vec::new();
        for chunk in body.chunks(CHUNK) {
            let tag = to_hex(&self.integrity_key.mac(b"engine-anchor-chunk-v1", chunk));
            let path = dir.join(&tag);
            // Rewriting also repairs a truncated chunk after an interrupted copy.
            atomic_write(path, chunk)?;
            #[cfg(feature = "test-ledger-faults")]
            transactional::test_ledger_faults::checkpoint_boundary("anchor chunk");
            tags.push(tag);
        }
        let bytes =
            self.write_bounded_json_with_mac(&label, &serde_json::to_vec(&tags)?, 1 << 20)?;
        atomic_write(dir.join(&label), bytes)?;
        #[cfg(feature = "test-ledger-faults")]
        transactional::test_ledger_faults::checkpoint_boundary("anchor manifest");
        Ok(())
    }

    pub fn prune_engine_anchors(&self, manifest: &[u8; 32]) -> io::Result<()> {
        self.ensure_writable()?;
        let dir = self.data_dir.join("ledger-engine-anchors");
        let label = format!("engine-anchor-{}", to_hex(manifest));
        let tags: std::collections::BTreeSet<String> =
            serde_json::from_str(&self.read_body_with_mac(&dir.join(&label), &label)?)?;
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let obsolete_manifest = name != label
                && name
                    .strip_prefix("engine-anchor-")
                    .is_some_and(|digest| digest.len() == 64 && from_hex(digest).is_some());
            let unused_chunk = name.len() == 2 * integrity::MAC_BYTES
                && from_hex(name).is_some()
                && !tags.contains(name);
            if (obsolete_manifest || unused_chunk) && entry.file_type()?.is_file() {
                fs::remove_file(entry.path())?;
            }
        }
        sync_parent_dir(&dir.join(&label))
    }

    pub fn read_engine_anchor(&self, manifest: &[u8; 32]) -> io::Result<Option<Vec<u8>>> {
        let dir = self.data_dir.join("ledger-engine-anchors");
        let label = format!("engine-anchor-{}", to_hex(manifest));
        let body = match self.read_body_with_mac(&dir.join(&label), &label) {
            Ok(body) => body,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let tags: Vec<String> = serde_json::from_str(&body)?;
        let mut bytes = Vec::new();
        for tag in tags {
            if from_hex(&tag).is_none() || tag.len() != 2 * integrity::MAC_BYTES {
                return Err(io::Error::other("invalid engine anchor chunk identity"));
            }
            let start = bytes.len();
            File::open(dir.join(&tag))?
                .take(CHUNK as u64 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() - start > CHUNK
                || to_hex(
                    &self
                        .integrity_key
                        .mac(b"engine-anchor-chunk-v1", &bytes[start..]),
                ) != tag
            {
                return Err(io::Error::other("invalid engine anchor chunk"));
            }
        }
        Ok(Some(bytes))
    }
}
