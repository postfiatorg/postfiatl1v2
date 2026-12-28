//! An offline checkpoint is a standalone PFCHK3 directory. Only the origin,
//! selected cut and its verified archive prefix belong in that directory.
use super::*;

fn input(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(bad("invalid checkpoint input file"));
    }
    Ok(file)
}

fn copy_file(source: &Path, dest: &Path, config: &Config) -> Result<()> {
    let mut src = input(source)?;
    let length = src.metadata()?.len();
    let mut out = File::create_new(dest)?;
    disk_space(dest, config.disk_reserve.saturating_add(length))?;
    if io::copy(&mut (&mut src).take(length), &mut out)? != length {
        return Err(bad("checkpoint file shortened"));
    }
    pack::eof(&mut src)?;
    out.sync_all()?;
    config.event("checkpoint copy sync")
}

fn copy_archive(source: &Path, dest: &Path, cut: u64, config: &Config) -> Result<()> {
    let mut height = 0u64;
    while height < cut {
        let name = format!("{:016x}", height + 1);
        let path = dest.join(&name);
        copy_file(&source.join(name), &path, config)?;
        // Read only the segment filenames reached by its exact PFARC1 framing.
        // Engine::open independently executes their contents before installation.
        let mut file = File::open(path)?;
        let mut left = file.metadata()?.len();
        if left == 0 {
            return Err(bad("empty checkpoint archive segment"));
        }
        while left > 0 {
            let mut header = [0; 4];
            file.read_exact(&mut header)?;
            let n = u32::from_be_bytes(header);
            if n as usize > config.record_budget || height == cut {
                return Err(bad("checkpoint archive framing"));
            }
            left = left
                .checked_sub(4 + u64::from(n))
                .ok_or_else(|| bad("short checkpoint archive"))?;
            file.seek_relative(i64::from(n))?;
            height += 1;
        }
    }
    pack::sync_dir(dest, config)
}

impl Engine {
    /// Export the last installed checkpoint. The live WAL may be newer.
    /// The returned identity can be pinned outside this local-seal backup.
    pub fn export_checkpoint(&self, dest: &Path) -> Result<Anchor> {
        self.ready()?;
        let cut = Anchor {
            chain_id: self.view.config.chain.clone(),
            genesis_digest: self.view.config.genesis,
            height: self.base.height,
            tip_id: self.base.id,
            manifest: self.installed,
        };
        let verify = self.verify.clone();
        Self::import_checkpoint(
            &self.dir,
            dest,
            &cut,
            (*self.view.config).clone(),
            move |view, evidence| verify(view, evidence),
            None,
        )?;
        Ok(cut)
    }

    /// Install a copy of a PFCHK3 checkpoint into a fresh directory, retaining
    /// the original local seal. The caller supplies the config and cut
    /// identity independently. This always verifies the archive from genesis.
    pub fn import_checkpoint(
        source: &Path,
        dest: &Path,
        cut: &Anchor,
        mut config: Config,
        verify: impl Fn(&View, &[u8]) -> Result<Block> + Send + Sync + 'static,
        witness: Option<Arc<dyn Witness>>,
    ) -> Result<Self> {
        if dest.try_exists()? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let parent = dest
            .parent()
            .ok_or_else(|| bad("checkpoint destination parent"))?;
        if parent.canonicalize()?.starts_with(source.canonicalize()?) {
            return Err(bad("checkpoint destination inside source"));
        }
        if cut.chain_id != config.chain
            || cut.genesis_digest != config.genesis
            || pack::pointer(source, "CURRENT")? != cut.manifest
        {
            return Err(bad("checkpoint identity mismatch"));
        }
        let next = cut
            .height
            .checked_add(1)
            .ok_or_else(|| bad("checkpoint height overflow"))?;
        let genesis = pack::pointer(source, "GENESIS")?;
        let temp = tempfile::tempdir_in(parent)?;
        let root = temp.path();
        for sub in ["archive", "gen", "wal"] {
            fs::create_dir(root.join(sub))?;
        }
        for sum in std::collections::BTreeSet::from([genesis, cut.manifest]) {
            let relative = Path::new("gen").join(hex::encode(sum));
            let target = root.join(&relative);
            fs::create_dir(&target)?;
            for file in ["manifest", "rows"] {
                copy_file(
                    &source.join(&relative).join(file),
                    &target.join(file),
                    &config,
                )?;
            }
            pack::sync_dir(&target, &config)?;
        }
        pack::sync_dir(&root.join("gen"), &config)?;
        copy_archive(
            &source.join("archive"),
            &root.join("archive"),
            cut.height,
            &config,
        )?;
        pack::write_file(&root.join("GENESIS"), &genesis, &config)?;
        pack::write_file(&root.join("CURRENT"), &cut.manifest, &config)?;
        new_segment(root, next, &config)?;
        pack::sync_dir(root, &config)?;
        config.anchor = None;
        let verify = Arc::new(verify);
        let callback = verify.clone();
        let mut db = Self::open(root, config.clone(), move |v, e| callback(v, e), None)?;
        if (db.view.height, db.view.id) != (cut.height, cut.tip_id) {
            return Err(bad("verified checkpoint tip mismatch"));
        }
        if witness.is_some() {
            drop(db);
            db = Self::open(root, config, move |v, e| verify(v, e), witness)?;
        }
        db.publish_new(dest, "checkpoint copy publish")
    }
}
