"""Materialize the pinned research prototype and add exclusive clocks and mutation capture."""
from pathlib import Path
import subprocess

REV = "50bfc614eaca37428fdfd0953ecff6fb50816eac"
dest = Path(__file__).resolve().parent / "generated/src"
dest.mkdir(parents=True, exist_ok=True)
def upstream(name):
    return subprocess.check_output(["git","show",f"{REV}:crates/state_tree_prototype/src/{name}"], text=True)
def sub(old, new):
    global src
    assert src.count(old) == 1, old
    src = src.replace(old,new)
src = upstream("lib.rs")
sub("pub const DIGEST_BYTES", '#[path = "../../src/perf.rs"]\npub mod perf;\npub const DIGEST_BYTES')
sub("    let mut stream = Stream::new();\n    stream.update(&[tag]);","    perf::timed(perf::HASH, || {\n    let mut stream = Stream::new();\n    stream.update(&[tag]);")
sub("    stream.finish()\n}", "    stream.finish()\n    })\n}")
sub("        let mut hasher = Sha3_384::new();\n        hasher.update(self.inner);", "        perf::timed(perf::HASH, || {\n        let mut hasher = Sha3_384::new();\n        hasher.update(self.inner);")
sub("        out\n    }\n\n    fn seal", "        out\n        })\n    }\n\n    fn seal")
sub("let guard = nodes\n        .get(key.as_slice())?", "let guard = perf::timed(perf::READ, || nodes.get(key.as_slice()))?")
sub("let value = table\n                    .get(key.as_slice())?", "let guard = perf::timed(perf::VALUE_GET, || table.get(key.as_slice()))?;\n                perf::lookup(0,key,guard.as_ref().map(|g|g.value()));\n                let value = guard")
sub("let node = decode_node(guard.value())?;", "perf::lookup(1,&key,Some(guard.value()));\n    let node = decode_node(guard.value())?;")
sub("    fn seal(&self,", "    pub fn seal(&self,")
sub("    fn open<'a>(&self,", "    pub fn open<'a>(&self,")
def put(old, table, target, key, val):
    sub(old,f"""let prev = perf::timed(perf::WRITE, || {target}.insert({key}, {val}))?;
        perf::record({table}, {key}, Some({val}), prev.as_ref().map(|v| v.value()));""")
put("self.nodes.insert(key.as_slice(), row.as_slice())?;",1,"self.nodes","key.as_slice()","row.as_slice()")
put("self.stale.insert(stale_key.as_slice(), [].as_slice())?;",2,"self.stale","stale_key.as_slice()","[].as_slice()")
put("state.insert(key.as_slice(), row.as_slice())?;",0,"state","key.as_slice()","row.as_slice()")
sub("meta.insert(META_ROOT, encode_root(version, new_root).as_slice())?;", "let root_row = encode_root(version, new_root);\n            META_PUT")
put("META_PUT",3,"meta","META_ROOT","root_row.as_slice()")
sub("if nodes.remove(&key[8..])?.is_none() {","let prev = perf::timed(perf::WRITE, || nodes.remove(&key[8..]))?;\n        perf::record(1, &key[8..], None, prev.as_ref().map(|v| v.value()));\n        if prev.is_none() {")
sub("stale.remove(key.as_slice())?;","let prev = perf::timed(perf::WRITE, || stale.remove(key.as_slice()))?;\n        perf::record(2, key, None, prev.as_ref().map(|v| v.value()));")
sub(".set_cache_size(cache_bytes)\n            .create(path)?", ".set_cache_size(cache_bytes)\n            .create_with_backend(perf::FileIo::open(path)?)?")
sub("        transaction.commit()?;\n        work.commit_ns", "        perf::in_commit(true);\n        transaction.commit()?;\n        perf::in_commit(false);\n        work.commit_ns")
(dest/"lib.rs").write_text(src)
(dest/"tests.rs").write_text(upstream("tests.rs"))
src = upstream("main.rs")
sub("if args.warmup_blocks > 0", 'if std::env::var_os("SPEED_LOAD_ONLY").is_some() { return Ok(()); }\n        if args.warmup_blocks > 0')
sub("let started = Instant::now();\n                store.read_many", """use postfiat_state_tree_prototype::perf;
                let begin_epoch = perf::epoch();
                let old_written = perf::written();
                perf::start();
                let started = Instant::now();
                store.read_many""")
sub("let (pruned_after, prune_after_ns)", """let end_epoch = perf::epoch();
                perf::finish(&args.dir, block, begin_epoch, end_epoch, perf::written() - old_written,
                             ms(total_ns), ms(work.commit_ns))?;
                let (pruned_after, prune_after_ns)""")
sub("let work = store\n                    .apply_block(version, &writes, true, args.keep_versions)?\n                    .work;", "let outcome=store.apply_block(version, &writes, true, args.keep_versions)?;\n                let work=outcome.work;")
sub("let end_epoch = perf::epoch();","let end_epoch = perf::epoch();\n                eprintln!(\"ROOT\\t{block}\\t{}\", outcome.root.iter().map(|b| format!(\"{b:02x}\")).collect::<String>());")
(dest/"prototype.rs").write_text(src)
