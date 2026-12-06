//! Node-local checkpoint state, sealed to the installed engine manifest.
use super::*;

const CHUNK: usize = 1 << 20;

impl NodeStore {
    pub fn write_engine_anchor(&self, manifest: &[u8; 32], body: &[u8]) -> io::Result<()> {
        self.ensure_writable()?;
        let dir = self.data_dir.join("ledger-engine-anchors");
        fs::create_dir_all(&dir)?;
        sync_parent_dir(&self.data_dir)?;
        let label = format!("engine-anchor-{}", to_hex(manifest));
        let mut tags = Vec::new();
        for chunk in body.chunks(CHUNK) {
            let tag = to_hex(&self.integrity_key.mac(b"engine-anchor-chunk-v1", chunk));
            let path = dir.join(&tag);
            // Rewriting also repairs a truncated chunk after an interrupted copy.
            atomic_write(path, chunk)?;
            tags.push(tag);
        }
        let bytes =
            self.write_bounded_json_with_mac(&label, &serde_json::to_vec(&tags)?, 1 << 20)?;
        atomic_write(dir.join(&label), bytes)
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
