"""Run the full matrices serially. Linux, strace and a dedicated scratch path are required."""
import csv
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent
OUT = ROOT / "results"
DATA = Path(os.environ["SPEED_DATA"]).resolve()
BIN = Path(os.environ["CARGO_TARGET_DIR"]).resolve() / "release"
PROTO = DATA / "prototype"
assert (DATA / ".state-speed-run").is_file()
OUT.mkdir(exist_ok=True)
# Four logical CPUs (two SMT cores on the measured host). Blocking readers share that allowance.
cpus=sorted(os.sched_getaffinity(0))[:4]
os.sched_setaffinity(0,cpus)
env = {**os.environ, "RAYON_NUM_THREADS": str(len(cpus))}

def run(args, stdout=None, stderr=None, **kw):
    subprocess.run([str(a) for a in args], check=True, stdout=stdout, stderr=stderr, env=env, **kw)

def stamp(label):
    with (OUT/"stages.tsv").open("a") as f:
        free=shutil.disk_usage(DATA).free
        print(f"{time.time():.3f}",label,*os.getloadavg(),free,sep="\t",file=f,flush=True)
    print(label,flush=True)

def traced(name, cmd, extra=()):
    stamp(name)
    with (DATA/(name+".stdout")).open("w") as out,(DATA/(name+".stderr")).open("w") as err:
        run(["strace","--seccomp-bpf","-f","-qq","-ttt","-T","-e","trace=fsync,fdatasync","-o",DATA/(name+".sync"),*cmd],out,err,pass_fds=extra)
    stamp(name+"-checked")

def syncs(name):
    # strace may split a syscall across lines when another thread becomes runnable.
    ongoing={}
    calls=[]
    for line in (DATA/(name+".sync")).read_text().splitlines():
        pid,t,body=line.split(None,2)
        method="fdatasync" if "fdatasync" in body else "fsync"
        if "<unfinished ...>" in body:
            ongoing[pid]=(float(t),method)
            continue
        resumed=" resumed>" in body
        start,method=ongoing.pop(pid) if resumed else (float(t),method)
        m=re.search(r"= 0\s+<([\d.]+)>",body)
        if m:
            calls.append((start,float(m[1]),method))
    return calls

def annotate(name, rows, start_col, end_col):
    calls=syncs(name)
    for r in rows:
        lo,hi=map(float,[r[start_col],r[end_col]])
        selected=[dt for t,dt,_ in calls if lo<=t<=hi]
        yield [*r,len(selected),f"{1000*sum(selected):.3f}"]

def save(name, header, rows):
    with (OUT/name).open("w") as f:
        writer=csv.writer(f,delimiter="\t",lineterminator="\n")
        writer.writerow(header.split());writer.writerows(rows)

def evidence():
    samples=[]
    for name in ["profile","wal","fjall","sqlite"]:
        calls=syncs(name)
        with (OUT/(name+".tsv")).open() as f:
            for row in csv.DictReader(f,delimiter="\t"):
                lo,hi=float(row["begin"]),float(row["end"])
                matched=[(t,dt,method) for t,dt,method in calls if lo<=t<=hi]
                assert len(matched)==int(row["syncs"])
                for t,dt,method in matched:
                    samples.append([name,row["block"],row["load1,5,15"],method,f"{t:.6f}",f"{dt*1000:.3f}"])
    save("sync-calls.tsv","engine block load1,5,15 syscall start duration_ms",samples)

def profile():
    args=[BIN/"profile","--dir",PROTO,"--resume","true","--sizes","11000000","--touch","1000","--blocks","30","--cache-mb","1024","--flat-max","0"]
    # The seed image was just written sequentially. Start the native run with a
    # scoped clean-page eviction hint, then allow the caches to warm across blocks.
    with (PROTO/"state.redb").open("rb") as f:
        os.posix_fadvise(f.fileno(),0,0,os.POSIX_FADV_DONTNEED)
    traced("profile",args)
    lines=(DATA/"profile.stderr").read_text().splitlines()
    rows=[l.split("\t")[1:] for l in lines if l.startswith("PROFILE\t")]
    assert len(rows)==30
    save("profile.tsv","block begin end load1,5,15 path_lookup_ms value_lookup_ms hash_ms mutate_ms commit_ms total_ms write_bytes delta_bytes physical_read_bytes read_syscalls syncs sync_ms",annotate("profile",rows,1,2))
    save("profile-io.tsv","block load1,5,15 writes bytes unique_4k_pages commit_pwrite_ms precommit_pread_ms commit_pread_ms",
         [l.split("\t")[1:] for l in lines if l.startswith("IO\t")])
    save("profile-roots.tsv","block root",[l.split("\t")[1:] for l in lines if l.startswith("ROOT\t")])
    for f in PROTO.glob("blocks*.tsv"):
        with f.open() as src:
            reader=csv.DictReader(src,delimiter="\t")
            save("original-phases.tsv"," ".join(reader.fieldnames)+" load1,5,15",
                 [[*r.values(),rows[int(r["block"])][3]] for r in reader])
    stats=[]
    for f in sorted(PROTO.glob("ops-*.bin")):
        raw=f.read_bytes();off=0;puts=[0]*4; dels=[0]*4; sizes=[0]*4
        while off<len(raw):
            tab=raw[off];kl=int.from_bytes(raw[off+1:off+5],"little");vl=int.from_bytes(raw[off+5:off+9],"little")
            delete=vl==2**32-1
            (dels if delete else puts)[tab]+=1
            step=9+kl+(0 if delete else vl);off+=step;sizes[tab]+=step
        assert off==len(raw)
        stats.append([f.stem,*puts,*dels,*sizes,len(raw),hashlib.sha256(raw).hexdigest()])
    save("mutations.tsv","block put_state put_nodes put_stale put_meta del_state del_nodes del_stale del_meta bytes_state bytes_nodes bytes_stale bytes_meta total_bytes sha256",stats)

def engine(name,baseline=None,fd=None):
    path=DATA/(name+"-db")
    assert not path.exists()
    args=[BIN/"storage",name,PROTO,path]
    if baseline is not None: args.append(baseline)
    traced(name,args,() if fd is None else (fd,))
    rows=[l.split("\t") for l in (DATA/(name+".stdout")).read_text().splitlines()]
    assert len(rows)==30
    save(name+".tsv","engine block begin end load1,5,15 build_ms commit_ms total_ms ops delta_bytes write_bytes lookup_ms syncs sync_ms",annotate(name,rows,2,3))
    shutil.copy(DATA/(name+".stderr"), OUT/(name+"-verify.txt"))
    if path.is_dir(): shutil.rmtree(path)
    else: path.unlink()

def floor():
    engine("wal")
    export_and_engines()

def export_and_engines():
    # Carry the native baseline through the redb-to-engine handoff without two on-disk
    # full databases. No dataset is created on the system disk.
    with os.fdopen(os.memfd_create("state-speed-baseline"),"w+b") as snapshot:
        # On a shared host a sequential scan does not guarantee page-cache residency.
        # Mirror the finished native database sequentially. Traverse that private image
        # for the untimed baseline export, then release it before timing any new store.
        stamp("mirror-native-image-for-export")
        with os.fdopen(os.memfd_create("state-speed-export-image"),"w+b") as image:
            with (PROTO/"state.redb").open("rb") as src:shutil.copyfileobj(src,image,length=4<<20)
            image.flush()
            stamp("export-original-baseline")
            fd=image.fileno()
            with (OUT/"base-counts.txt").open("w") as err:
                run([BIN/"storage","dump",PROTO,f"/proc/self/fd/{fd}"],snapshot,err,pass_fds=(fd,))
        counts=(OUT/"base-counts.txt").read_text()
        assert re.search(r"baseline rows \[11000000, \d+, 0, 1\]",counts),counts
        size=snapshot.tell();assert size>11_000_000_000
        snapshot.seek(0)
        baseline_hash=hashlib.file_digest(snapshot,"sha256").hexdigest()
        with (OUT/"base-counts.txt").open("a") as f:
            print("snapshot_bytes",size,"sha256",baseline_hash,file=f)
        (PROTO/"state.redb").unlink()
        fd=snapshot.fileno()
        try:
            for name in ["fjall","sqlite"]:
                snapshot.seek(0)
                engine(name,f"/proc/self/fd/{fd}",fd)
        except BaseException:
            for name in ["fjall-db","sqlite-db","sqlite-db-wal","sqlite-db-shm","sqlite-db-journal"]:
                failed=DATA/name
                if failed.is_dir():shutil.rmtree(failed)
                else:failed.unlink(missing_ok=True)
            snapshot.seek(0)
            if shutil.disk_usage(DATA).free>size+2**30:
                with (DATA/"baseline-retry.bin").open("xb") as f:shutil.copyfileobj(snapshot,f,length=4<<20)
            raise

def matrix():
    tree_header="entries shape digest_bytes mode block load1,5,15 read_ms hash_update_ms write_ms total_ms physical_read_bytes record_bytes root"
    save("trees.tsv",tree_header,[])
    (OUT/"tree-setup.txt").write_text("")
    for n in [11_000_000,21_000_000]:
        if n==21_000_000:
            stamp("21M-packed-value-checkpoint")
            run([BIN/"tree",DATA,n,"checkpoint"])
            stamp("21M-packed-value-checkpoint-durable")
        for algo in ["sha3","sha256"]:
            modes="memory"
            if n==21_000_000:
                modes="memory,warm,cold,accounts" if algo=="sha3" else "memory,warm,cold"
            tree(n,"binary,radix,bucket",algo,modes)

def tree(n,shape,algo,mode):
    stamp(f"{n}-{shape}-{algo}-{mode}")
    with (OUT/"trees.tsv").open("a") as out,(OUT/"tree-setup.txt").open("a") as err:
        run([BIN/"tree",DATA,n,shape,algo,mode],out,err)


if __name__=="__main__":
    for step in sys.argv[1:]:
        {"profile":profile,"floor":floor,"export":export_and_engines,"matrix":matrix,"evidence":evidence}[step]()
