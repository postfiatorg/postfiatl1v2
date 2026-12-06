#!/usr/bin/env python3
"""Time a certified transfer on each six-process disposable benchmark genesis."""
import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time


def measure(binary, parent, out, count):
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
        print(f"{count} rows, origin initialization {time.monotonic()-now:.2f}s",flush=True)
        # All replicas start from the same *offline disposable* height-zero store.
        # Subsequent writes have independent directories and per-validator keys.
        for d in dirs[1:]:
            subprocess.run(["cp","-a","--reflink=auto",dirs[0],d],check=True)
            run("engine-benchmark-replica","--data-dir",d,"--node-id",d.name)
        keys = json.loads((dirs[0]/"validator_keys.json").read_text())["validators"]
        for d in dirs:
            (d/"validator_keys.json").write_text(json.dumps(dict(validators=[next(k for k in keys if k["node_id"]==d.name)])))
        batch = p/"transfer.json"
        run("batch-transfer","--data-dir",dirs[1],"--key-file",p/"faucet.json","--to","pf"+"a"*40,
            "--amount","100","--batch-file",batch)
        topology = p/"topology.json"
        for base in range(41012,48000,20):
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
        procs=[]
        try:
            for i in (0,2,3,4,5):
                ready=p/f"ready-{i}"
                d=dirs[i]
                with (out/f"listener-{i}.log").open("w") as log:
                    process=subprocess.Popen([binary,"transport-validator-serve","--unsafe-devnet-file-signer",
                        "--data-dir",d,"--topology",topology,"--key-file",d/"validator_keys.json",
                        "--vote-dir",d/"votes","--bind-host","127.0.0.1","--timeout-ms","180000",
                        "--max-connections","1000"],stderr=log,stdout=subprocess.DEVNULL,
                        env={**os.environ,"POSTFIAT_PREWARM_SHIELDED_VERIFIER":"1",
                             "POSTFIAT_TRANSPORT_VALIDATOR_READY_FILE":str(ready)})
                procs.append(process)
                deadline=time.monotonic()+1800
                while not ready.exists():
                    if process.poll() is not None or time.monotonic()>deadline:
                        raise RuntimeError(f"validator {i} did not become ready")
                    time.sleep(0.1)
            d=dirs[1]
            result,err=run("transport-peer-certified-batch-round","--measure-warm-engine","--data-dir",d,
                "--topology",topology,"--key-file",d/"validator_keys.json","--batch-file",batch,
                "--require-local-proposer","--artifact-dir",p/"round","--height","1","--timeout-ms","180000")
            assert f"Warmed {count} authenticated accounts" in err, err[:500]
            assert result["round_ok"] and result["local_accepted_count"]==1 and len(result["sends"])==5
            states=[result["local_state"]]+[r["ack"]["certified_state"] for r in result["sends"]]
            assert len({(r["block_height"],r["state_root"],r["block_tip_hash"]) for r in states})==1
            assert len({r["node_id"] for r in states})==6
            (out/"round.json").write_text(json.dumps(result,indent=2)+"\n")
            print(f"{count} rows, six matching hashes, whole block {result['timings']['total_ms']:.3f}ms",flush=True)
        finally:
            for proc in procs: proc.terminate()
            for proc in procs:
                try: proc.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--work-parent",type=Path,required=True)
    parser.add_argument("--results",type=Path,required=True)
    parser.add_argument("--sizes",type=int,nargs="+",default=[1,1000000,5000000],choices=[1,1000000,5000000])
    args=parser.parse_args()
    os.umask(0o077)
    for count in args.sizes:
        measure(args.binary,args.work_parent,args.results/str(count),count)
