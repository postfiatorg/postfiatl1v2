#!/usr/bin/env python3
"""Time consecutive certified transfers on each six-process disposable benchmark genesis."""
import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import statistics
import threading
import queue
import subprocess
import tempfile
import time


def read_rounds(stream, response):
    lines = []
    for line in stream:
        if line.rstrip() == "END-GROWTH-ROUND":
            response.put("".join(lines))
            lines.clear()
        else:
            lines.append(line)
    response.put(None)


def resident_kib(pid):
    status = Path(f"/proc/{pid}/status").read_text().splitlines()
    return int(next(line.split()[1] for line in status if line.startswith("VmRSS:")))


def largest_record(segment):
    end = os.fstat(segment.fileno()).st_size
    segment.seek(0)
    largest = 0
    while prefix := segment.read(8):
        length = int.from_bytes(prefix, "big")
        if len(prefix) != 8 or length < 8 or segment.tell() - 8 + length > end:
            raise ValueError("invalid engine WAL record length")
        largest = max(largest, length)
        segment.seek(length - 8, 1)
    return largest



def checkpoint_usage(directory, height):
    engine = directory / "ledger-engine"
    manifest = (engine / "CURRENT").read_bytes().hex()
    generation = engine / "gen" / manifest
    with (generation / "manifest").open("rb") as stream:
        stream.seek(54)
        installed = int.from_bytes(stream.read(8), "big")
    if installed != height:
        return None
    packs = list((engine / "gen").iterdir())
    segments = list((engine / "wal").iterdir())
    anchors = list((directory / "ledger-engine-anchors").glob("engine-anchor-*"))
    if len(packs) != 2 or len(segments) != 1 or len(anchors) != 1:
        return None
    origin = engine / "gen" / (engine / "GENESIS").read_bytes().hex()
    groups = {
        "origin": list(origin.iterdir()),
        "pack": list(generation.iterdir()),
        "wal": segments,
        "anchors": list(anchors[0].parent.iterdir()),
        "archive": list((engine / "archive").iterdir()),
    }
    return {
        "height": installed,
        "allocated_bytes": {
            label: sum(path.stat().st_blocks * 512 for path in paths)
            for label, paths in groups.items()
        },
        "pack_bytes": sum(f.stat().st_size for f in generation.iterdir()),
        "wal_bytes": segments[0].stat().st_size,
        "anchor_bytes": sum(f.stat().st_size for f in anchors[0].parent.iterdir()),
        "archive_bytes": sum(f.stat().st_size for f in (engine / "archive").iterdir()),
    }


def measure_checkpoint(dirs, procs, height):
    started = time.monotonic()
    while time.monotonic() - started < 600:
        try:
            states = [checkpoint_usage(d, height) for d in dirs]
        except FileNotFoundError:
            states = [None]
        if all(states):
            return {
                "seconds_after_commit": time.monotonic() - started,
                "replicas": states,
                "rss_kib": [resident_kib(proc.pid) for proc in procs.values()],
            }
        if any(proc.poll() is not None for proc in procs.values()):
            raise RuntimeError(f"validator exited during checkpoint at {height}")
        time.sleep(0.05)
    raise RuntimeError(f"checkpoint at height {height} did not finish on all validators")

def measure(binary, parent, out, count, blocks):
    if shutil.disk_usage(parent).free < 16 * 1024**3:
        raise RuntimeError("less than 16 GiB free for this six-node scratch run")
    out.mkdir(parents=True, exist_ok=True)
    def run(*args):
        result = subprocess.run([binary, *map(str, args)], text=True, capture_output=True, timeout=2700)
        if result.returncode:
            raise RuntimeError(f"{args[0]}: {result.stderr.split('usage:')[0][-1200:]}")
        return json.loads(result.stdout), result.stderr
    with tempfile.TemporaryDirectory(prefix=f"ledger-growth-{count}-", dir=parent) as tmp:
        p = Path(tmp)
        dirs = [p/f"validator-{i}" for i in range(6)]
        gen = p/"genesis.json"
        gen.write_text(json.dumps(dict(chain_id=f"ledger-engine-growth-{count}",protocol_version=1,validator_count=6,
             native_supply_atoms=1000000000,replicated_state_v2_activation_height=1,ordered_history_v2_activation_height=1,
             ledger_engine_row_version=1,ledger_engine_activation_height=1,consensus_v2_activation_height=1)))
        now=time.monotonic()
        run("init", "--data-dir", dirs[0], "--node-id", dirs[0].name, "--genesis-file", gen,
            "--faucet-key-output", p/"faucet.json")
        initialization = time.monotonic() - now
        print(f"{count} rows, origin initialization {initialization:.2f}s",flush=True)
        # All replicas start from the same *offline disposable* height-zero store.
        # Subsequent writes have independent directories and per-validator keys.
        for d in dirs[1:]:
            subprocess.run(["cp","-a","--reflink=auto",dirs[0],d],check=True)
            run("engine-benchmark-replica","--data-dir",d,"--node-id",d.name)
        # The height-one cut may unlink its WAL. An open descriptor retains its bytes.
        first_wal = (dirs[0] / "ledger-engine/wal/0000000000000001").open("rb")
        keys = json.loads((dirs[0]/"validator_keys.json").read_text())["validators"]
        for d in dirs:
            (d/"validator_keys.json").write_text(json.dumps(dict(validators=[next(k for k in keys if k["node_id"]==d.name)])))
        topology = p/"topology.json"
        for base in range(25012,29000,20):
            sockets=[]
            try:
                for offset in (0,100):
                    for i in range(6):
                        sock=socket.socket()
                        sockets.append(sock)
                        sock.bind(("127.0.0.1",base+offset+2*i))
                break
            except OSError:
                continue
            finally:
                for sock in sockets: sock.close()
        else:
            raise RuntimeError("no available loopback port block")
        run("topology","--genesis-file",gen,"--base-port",base,"--rpc-base-port",base+100,
            "--hosts",",".join(["127.0.0.1"]*6),"--output",topology)
        procs = {}
        try:
            startup = []
            responses = {}
            def start_validator(i):
                start = time.monotonic()
                ready=p/f"ready-{i}"
                ready.unlink(missing_ok=True)
                d=dirs[i]
                with (out/f"listener-{i}.log").open("a") as log:
                    process=subprocess.Popen([binary,"engine-benchmark-session","--faucet-key-file",p/"faucet.json","--unsafe-devnet-file-signer",
                        "--data-dir",d,"--topology",topology,"--key-file",d/"validator_keys.json",
                        "--vote-dir",d/"votes","--bind-host","127.0.0.1","--timeout-ms","180000",
                        "--max-connections",str(max(1000, (blocks + 1) * 12))],stderr=log,stdout=subprocess.PIPE,stdin=subprocess.PIPE,text=True,
                        env={**os.environ,"POSTFIAT_PREWARM_SHIELDED_VERIFIER":"1",
                             "POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE":str(ready)})
                procs[i] = process
                deadline=time.monotonic()+1800
                while not ready.exists():
                    if process.poll() is not None or time.monotonic()>deadline:
                        raise RuntimeError(f"validator {i} did not become ready")
                    time.sleep(0.1)
                response = queue.Queue()
                responses[i] = response
                threading.Thread(target=read_rounds, args=(process.stdout, response), daemon=True).start()
                return time.monotonic() - start

            startup = [start_validator(i) for i in range(6)]
            restart = None
            restart_to_vote = None
            samples = []
            for height in range(1, blocks + 2):
                proposer = height % 6
                if height == blocks + 1:
                    procs[proposer].stdin.close()
                    procs[proposer].wait(timeout=30)
                    restart_start = time.monotonic()
                    restart = start_validator(proposer)
                procs[proposer].stdin.write(f"{height}\n")
                procs[proposer].stdin.flush()
                if height > blocks:
                    directory = dirs[proposer]
                    vote = directory/f"round-{height}"/"votes"/f"{directory.name}.block_vote.json"
                    while not vote.exists():
                        if procs[proposer].poll() is not None or time.monotonic() - restart_start > 2400:
                            raise RuntimeError(f"restarted validator failed to vote at height {height}")
                        time.sleep(0.01)
                    restart_to_vote = time.monotonic() - restart_start
                raw = responses[proposer].get(timeout=600)
                if raw is None:
                    raise RuntimeError(f"proposer {proposer} exited at height {height}")
                decoder = json.JSONDecoder()
                _, offset = decoder.raw_decode(raw)
                result = json.loads(raw[offset:].strip())
                assert result["round_ok"] and result["local_accepted_count"] == 1 and result["all_sends_verified"]
                if height > blocks:
                    assert vote == Path(result["local_vote_file"])
                states = [result["local_state"]] + [r["ack"]["certified_state"] for r in result["sends"]]
                assert len(states) == len({r["node_id"] for r in states}) == 6
                assert {r["block_height"] for r in states} == {height}
                assert len({(r["state_root"], r["block_tip_hash"]) for r in states}) == 1
                (out/f"round-{height:02}.json").write_text(json.dumps(result) + "\n")
                timings = result["timings"]
                signatures = [target["vote_request_breakdown"]["remote_handling"]["block_vote_breakdown"]["mldsa_signing_ms"]
                              for target in timings["vote_request_targets"]]
                durability = [target["transactional_work"]["durable_commit_micros"]/1000
                              for target in timings["certified_send_targets"]]
                samples.append(dict(height=height, proposer=proposer, total_ms=timings["total_ms"],
                    execution_ms=timings["local_apply_breakdown"]["execute_batch_ms"],
                    storage_ms=statistics.median(durability), signing_ms=statistics.median(signatures),
                    network_ms=sum(timings[k] for k in ("vote_requests_ms", "consensus_v2_precommit_votes_ms", "certified_sends_ms")),
                    rss_kib=[resident_kib(procs[i].pid) for i in range(6)], after_restart=height > blocks))
                if height == 1 or height % 256 == 0:
                    checkpoint = measure_checkpoint(dirs, procs, height)
                    (out / f"checkpoint-{height}.json").write_text(json.dumps(checkpoint, indent=2) + "\n")
                (out/"samples.json").write_text(json.dumps(dict(accounts=count, initialization_seconds=initialization,
                    startup_seconds=startup, restart_seconds=restart, restart_to_vote_seconds=restart_to_vote,
                    blocks=samples), indent=2) + "\n")
                print(f"{count} accounts, height {height}, six matching hashes, {timings['total_ms']:.2f} ms", flush=True)
        finally:
            for proc in procs.values():
                if not proc.stdin.closed: proc.stdin.close()
            for proc in procs.values():
                try: proc.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
        with first_wal:
            largest = largest_record(first_wal)
        for segment in (dirs[0] / "ledger-engine" / "wal").iterdir():
            with segment.open("rb") as f:
                largest = max(largest, largest_record(f))
        (out / "record-size.json").write_text(json.dumps({"largest_wal_record_bytes": largest}) + "\n")
        audit, _ = run("engine-audit-native-supply", "--data-dir", dirs[0])
        (out/"supply-audit.json").write_text(json.dumps(audit, indent=2) + "\n")



if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--work-parent",type=Path,required=True)
    parser.add_argument("--results",type=Path,required=True)
    parser.add_argument("--sizes",type=int,nargs="+",default=[1,1000000,5000000],choices=[1,1000000,5000000])
    parser.add_argument("--blocks", type=int, default=20)
    args=parser.parse_args()
    if args.blocks < 1:
        parser.error("--blocks must be positive")
    os.umask(0o077)
    for count in args.sizes:
        measure(args.binary,args.work_parent,args.results/str(count),count,args.blocks)
