"""Summarize paired raw samples. Timings in milliseconds. p95 uses nearest rank."""
import csv
import math
import statistics as st
import subprocess
from collections import defaultdict
from io import StringIO
from pathlib import Path

OUT=Path(__file__).resolve().parent/"results"
BASE="50bfc614eaca37428fdfd0953ecff6fb50816eac"

def parse(text):
    return list(csv.DictReader(StringIO(text),delimiter="\t"))

def rows(file):
    return parse((OUT/file).read_text())

def nums(rs,col):
    return [float(r[col]) for r in rs]

def pct(xs,p):
    return sorted(xs)[math.ceil(len(xs)*p)-1]

def stats(xs):
    return [st.mean(xs), st.median(xs), pct(xs,0.95),max(xs),sum(x<=250 for x in xs),len(xs)]

def line(*args):
    print("| "+" | ".join(f"{x:,.2f}" if isinstance(x,float) else str(x) for x in args)+" |")

def header(*names):
    line(*names);line(*["---"]*len(names))

def historical():
    print("### Archived PR samples\n")
    header("11M / 1,000","read p50","values p50","tree p50","prune p50","commit p50","total p50","p95","max")
    for mode in ["main","retain-1024-warm","retain-1024-cold"]:
        raw=subprocess.check_output(["git","show",f"{BASE}:benchmarks/ledger-state-by-key-v1/validated/{mode}/blocks.tsv"],text=True)
        rs=[r for r in parse(raw) if int(r["touched"])==1000 and int(r["entries"])>=11_000_000]
        assert len(rs)==30
        xs=nums(rs,"read_to_durable_ms")
        line(mode,*[st.median(nums(rs,c)) for c in ["read_ms","values_ms","tree_ms","prune_ms","commit_ms"]],st.median(xs),pct(xs,.95),max(xs))

def profile():
    rs=rows("profile.tsv")
    assert len(rs)==30
    print("\n### Rerun exclusive clocks\n")
    header("Phase","mean","p50","p95","max")
    buckets=["path_lookup_ms","value_lookup_ms","hash_ms","mutate_ms","commit_ms","sync_ms","total_ms"]
    for k in buckets:
        x=nums(rs,k);line(k,*stats(x)[:4])
    for k,x in [("commit less sync",[float(r["commit_ms"])-float(r["sync_ms"]) for r in rs]),
                ("other",[float(r["total_ms"])-sum(float(r[c]) for c in buckets[:5]) for r in rs])]:
        line(k,*stats(x)[:4])
    print("\n### Exact mutation stream, same 30 blocks\n")
    header("Store","batch mean","commit mean","lookup mean","write total p50","write p95","max","barriers min..max","barrier p50","4 KiB write equivalents p50")
    for engine in ["redb","wal","fjall","sqlite"]:
        es=rs if engine=="redb" else rows(engine+".tsv")
        if engine=="redb":
            build=nums(rs,"mutate_ms");lookup=[a+b for a,b in zip(nums(rs,"path_lookup_ms"),nums(rs,"value_lookup_ms"))]
        else:build=nums(es,"build_ms");lookup=nums(es,"lookup_ms")
        commit=nums(es,"commit_ms");tot=[a+b for a,b in zip(build,commit)] if engine=="redb" else nums(es,"total_ms")
        counts=list(map(int,nums(es,"syncs")))
        line(engine,st.mean(build),st.mean(commit),st.mean(lookup),st.median(tot),pct(tot,.95),max(tot),f"{min(counts)}..{max(counts)}",st.median(nums(es,"sync_ms")),st.median(nums(es,"write_bytes"))/4096)
    print("\n### Same-layout engine predictions at 11M\n")
    header("Store","read mean","hash + control mean","batch + durable mean","predicted mean","p50","p95","max","within 250 / 30")
    cpu=[float(r["total_ms"])-sum(float(r[c]) for c in ["path_lookup_ms","value_lookup_ms","mutate_ms","commit_ms"]) for r in rs]
    for name in ["redb","fjall","sqlite"]:
        if name=="redb":
            lookup=[a+b for a,b in zip(nums(rs,"path_lookup_ms"),nums(rs,"value_lookup_ms"))]
            write=[a+b for a,b in zip(nums(rs,"mutate_ms"),nums(rs,"commit_ms"))]
        else:
            es=rows(name+".tsv");lookup=nums(es,"lookup_ms");write=nums(es,"total_ms")
        totals=[r+h+w for r,h,w in zip(lookup,cpu,write)]
        line(name,st.mean(lookup),st.mean(cpu),st.mean(write),*stats(totals)[:5])

def tree():
    allrows=rows("trees.tsv");groups=defaultdict(list)
    for r in allrows:groups[(r["entries"],r["shape"],r["digest_bytes"],r["mode"])].append(r)
    assert len(groups)==25
    roots=[r["root"] for r in rows("profile-roots.tsv")]
    assert [r["root"] for r in groups[("11000000","Binary","48","memory")]]==roots
    print("\n### Memory-only tree update\n")
    header("Entries","Shape","Digest","read + authenticate p50","hash/update p50","hash/update p95","max hash/update")
    for (n,sh,d,m),rs in groups.items():
        assert len(rs)==30 and [int(r["block"]) for r in rs]==list(range(30))
        if m!="memory":continue
        h=nums(rs,"hash_update_ms")
        line(n,sh,"SHA3-384" if d=="48" else "SHA-256",st.median(nums(rs,"read_ms")),st.median(h),pct(h,.95),max(h))
    print("\n### Integrated 21M durable run\n")
    header("Shape","Digest","Value cache","read mean","hash/update + frame mean","append/sync mean","sum means","observed p50","p95","max","within 250 / 30","median physical read KiB")
    for (n,sh,d,m),rs in groups.items():
        if m=="memory":continue
        assert [r["root"] for r in rs]==[r["root"] for r in groups[n,sh,d,"memory"]]
        components=[st.mean(nums(rs,k)) for k in ["read_ms","hash_update_ms","write_ms"]]
        line(sh,"SHA3-384" if d=="48" else "SHA-256",m,*components,sum(components),*stats(nums(rs,"total_ms"))[1:5],st.median(nums(rs,"physical_read_bytes"))/1024)

    print("\n### Quiet local NVMe sensitivity at 21M\n")
    header("Shape","Digest","Cold-value policy","warm-read + update + durable base ms","physical 4 KiB equivalents","at 60k/s ms","at 20k/s ms","break-even equivalents/s")
    for (n,sh,d,m),rs in groups.items():
        if m not in {"cold","accounts"}:continue
        warm=groups[n,sh,d,"warm"]
        base=st.median(nums(warm,"read_ms"))+st.median(nums(rs,"hash_update_ms"))+st.median(nums(rs,"write_ms"))
        pages=st.median(nums(rs,"physical_read_bytes"))/4096
        line(sh,"SHA3-384" if d=="48" else "SHA-256",m,base,pages,base+pages/60,base+pages/20,round(pages*1000/(250-base)))

if __name__=="__main__":
    print("# Ledger state results\n")
    print("Thirty blocks of 1,000 updates per configuration. Times are milliseconds. p95 is the nearest rank. "
          "Native redb read-to-durable and integrated 21M totals are observed wall time. Same-layout alternative-engine predictions "
          "reuse native CPU/control and the measured lookup and write batch for each identical block. "
          "The NVMe scenario keeps measured warm-read, cold update and shared-volume durable-write medians and varies achieved cold 4 KiB page throughput.\n")
    historical()
    if (OUT/"sqlite.tsv").exists():profile()
    if (OUT/"trees.tsv").exists():tree()
