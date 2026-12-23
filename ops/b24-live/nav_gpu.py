"""One isolated B24 proof, with instance-specific SSH and a separate destruction timer."""

import base64
import hashlib
import ipaddress
from pathlib import Path
import secrets
import subprocess
import sys
import time

import requests
from nav_issuer import WORK, load, require, save

BUNDLE = Path.home() / "var/colab-prover/bundle"
SERVER = BUNDLE / "sp1-6.3.1/sp1-gpu-server"
SUMS = BUNDLE / "dep/circuits.sha256"
READER = Path(__file__).resolve().parents[2] / ".nav-reader-r14"
FETCH = READER / "ops/colab-prover/fetch-circuits.py"
KEY = Path.home() / ".config/vastai/vast_api_key"
API = "https://console.vast.ai/api/v0/"
PINS = {
    SERVER: "7e9c5be8030a5ccf0285eee40a2f54ea6906a32d5bdb5b06c069e64da0cd08fe",
    SUMS: "3b83ab395c848eb13b703ad3b5b944046e46a71d0af2a927a1bb87c893247eb8",
    FETCH: "42bf76bc8dcd05100f3fff2a046fe0afd86cac39edafb8fddcaab4415aed10a7",
}


def api(method, path, data=None):
    reply = requests.request(
        method,
        API + path,
        headers={"Authorization": "Bearer " + KEY.read_text().strip()},
        json=data,
        timeout=25,
        allow_redirects=False,
    )
    if method == "GET" and reply.status_code == 404 and path.startswith("instances/"):
        return {"instances": None}
    require(200 <= reply.status_code < 300, f"Vast {method} HTTP {reply.status_code}")
    return reply.json()


def offer():
    require(not KEY.stat().st_mode & 0o077, "check API key permissions")
    for path, pin in PINS.items():
        require(hashlib.sha256(path.read_bytes()).hexdigest() == pin, "prover bundle changed")
    query = dict(
        verified={"eq": True},
        external={"eq": False},
        rentable={"eq": True},
        rented={"eq": False},
        num_gpus={"eq": 1},
        gpu_ram={"gte": 32000},
        cpu_ram={"gte": 64000},
        cpu_cores_effective={"gte": 24},
        inet_down={"gte": 3000},
        disk_space={"gte": 60},
        cuda_max_good={"gte": 12.8},
        reliability2={"gte": 0.98},
        dph_total={"lte": 4},
        type="on-demand",
        order=[["score", "desc"]],
        limit=60,
        allocated_storage=60,
    )
    rows = api("POST", "bundles/", query)["offers"]
    candidates = [
        r
        for r in rows
        if r["verification"] == "verified"
        and r["direct_port_count"] > 0
        and r["gpu_name"].startswith(("RTX 5090", "RTX PRO 6000", "H100", "A100"))
        and 0 < r["dph_total"] <= 4
        and 0 <= r["inet_down_cost"] <= 0.02
        and 0 <= r["inet_up_cost"] <= 0.02
    ]
    require(candidates and float(api("GET", "users/current/")["credit"]) >= 5, "no funded GPU offer")
    return max(
        candidates,
        key=lambda r: (
            r["inet_down"] >= 8000,
            r["cpu_cores_effective"] >= 32,
            r["gpu_name"].startswith(("RTX 5090", "H100")),
            r["inet_down"],
        ),
    )


def instance(label):
    rows = api("GET", "instances/?owner=me")["instances"]
    matches = [r for r in rows if r.get("label") == label]
    require(len(matches) <= 1, "ambiguous rental")
    return matches[0] if matches else None


def cleanup(directory):
    record = load(directory / "rental.json")
    label = record["label"]
    require(
        label == "b24-" + directory.name and directory.parent == WORK / "gpu", "wrong cleanup target"
    )
    for attempt in range(8):
        try:
            row = instance(label)
            if not row:
                if record.get("id") or attempt >= 4:
                    save(directory / "closed.json", {"label": label, "absent_at": time.time()})
                    return
            else:
                require(
                    row["id"] == record.get("id", row["id"])
                    and row["start_date"] >= record["start"] - 60,
                    "rental mismatch",
                )
                api("DELETE", f"instances/{int(row['id'])}/", {})
        except (ValueError, requests.RequestException):
            if attempt == 7:
                raise
        time.sleep(4)
    raise RuntimeError("unconfirmed GPU destruction")


def start_script():
    def write(path):
        return "echo " + base64.b64encode(path.read_bytes()).decode() + " | base64 -d > " + path.name

    return "\n".join(
        [
            "set -eu",
            "mkdir -p /content /root/.sp1/bin",
            "cd /content",
            "command -v python3 || (apt-get update -qq && apt-get install -y -qq python3)",
            write(FETCH),
            write(SUMS),
            "python3 fetch-circuits.py /content/circuits.sha256",
            "touch /content/ready",
        ]
    )


def budget():
    root = WORK / "gpu"
    root.mkdir(mode=0o700, exist_ok=True)
    require(all((p.parent / "closed.json").exists() for p in root.glob("*/rental.json")), "open rental")
    # Reserve $5 for each attempt, including bandwidth. Never credit a short or failed run back.
    require(len(list(root.glob("*/rental.json"))) < 8, "GPU budget exhausted")
    return root


def prove(witness, elf, cuda, out):
    require(
        all(p.is_file() for p in (witness, elf, cuda)) and not out.exists(),
        "missing input or repeat proof",
    )
    root = budget()
    choice = offer()
    directory = root / secrets.token_hex(12)
    directory.mkdir(mode=0o700)
    key = directory / "key"
    subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", key], check=True)
    label = "b24-" + directory.name
    record = dict(
        label=label,
        start=time.time(),
        rate=choice["dph_total"],
        down=choice["inet_down_cost"],
        up=choice["inet_up_cost"],
        reserved_usd=5,
    )
    save(directory / "rental.json", record)
    subprocess.run(
        [
            "systemd-run",
            "--user",
            "--collect",
            "--unit=" + label + "-destroy",
            "--on-active=15min",
            "--timer-property=AccuracySec=1s",
            sys.executable,
            str(Path(__file__).resolve()),
            directory,
        ],
        check=True,
        capture_output=True,
    )
    try:
        result = api(
            "PUT",
            f"asks/{int(choice['id'])}/",
            dict(
                client_id="me",
                image="nvidia/cuda:12.8.1-devel-ubuntu24.04",
                disk=60,
                label=label,
                runtype="ssh_direc ssh_proxy",
                onstart=start_script(),
            ),
        )
        require(result["success"], "rental refused")
        ident = int(result["new_contract"])
        record.update(id=ident)
        save(directory / "rental.json", record)
        print("GPU rental", ident, "hourly", record["rate"], flush=True)
        api("POST", f"instances/{ident}/ssh/", {"ssh_key": key.with_suffix(".pub").read_text().strip()})
        deadline = time.monotonic() + 190
        while time.monotonic() < deadline:
            info = api("GET", f"instances/{ident}/?owner=me")["instances"]
            if (
                info
                and info.get("actual_status") == "running"
                and (info.get("ports") or {}).get("22/tcp")
            ):
                require(info["id"] == ident and info["label"] == label, "wrong rental")
                addr = ipaddress.ip_address(info["public_ipaddr"])
                require(addr.is_global and addr.version == 4, "expected a public GPU endpoint")
                port = int(info["ports"]["22/tcp"][0]["HostPort"])
                ssh = [
                    "ssh",
                    "-F",
                    "/dev/null",
                    "-i",
                    str(key),
                    "-o",
                    "IdentitiesOnly=yes",
                    "-o",
                    "BatchMode=yes",
                    "-o",
                    "StrictHostKeyChecking=accept-new",
                    "-o",
                    "UserKnownHostsFile=" + str(directory / "hosts"),
                    "-o",
                    "ConnectTimeout=6",
                    "-p",
                    str(port),
                    "root@" + str(addr),
                ]
                if subprocess.run(ssh + ["true"], capture_output=True, timeout=12).returncode == 0:
                    break
            time.sleep(3)
        else:
            raise TimeoutError("prover SSH not ready")

        def remote(script, data=None, timeout=120):
            result = subprocess.run(ssh + [script], input=data, capture_output=True, timeout=timeout)
            if result.returncode:
                raise RuntimeError("GPU step failed, exit " + str(result.returncode))
            return result.stdout

        for path, target in [
            (SERVER, "server"),
            (cuda, "prover"),
            (elf, "guest.elf"),
            (witness, "witness.json"),
        ]:
            data = path.read_bytes()
            remote(
                f"mkdir -p /content && cd /content && cat > {target} && echo "
                f"'{hashlib.sha256(data).hexdigest()}  {target}' | sha256sum -c -",
                data,
            )
        remote(
            """set -eu
cd /content
chmod 700 server prover
mkdir -p /root/.sp1/bin
ln -sf /content/server /root/.sp1/bin/sp1-gpu-server
export CUDA_VISIBLE_DEVICES=0 SP1_PROVER=cuda RAYON_NUM_THREADS=16
test "$(./server --version)" = 6.3.1
for i in $(seq 1 240); do test -f ready && break; sleep 1; done
test -f ready
./prover prove --elf guest.elf --witness witness.json --output proof > proof.log 2>&1
""",
            timeout=540,
        )
        out.mkdir(mode=0o700)
        for name, limit in [
            ("proof-calldata.bin", 356),
            ("public-values.bin", 584),
            ("proof.bin", 65536),
            ("proof-report.json", 4096),
        ]:
            data = remote(f"head -c {limit + 1} /content/proof/{name}")
            require(0 < len(data) <= limit, "bad proof output size")
            (out / name).write_bytes(data)
        report = load(out / "proof-report.json")
        require(
            report["proof_verified"] is True
            and report["backend"] == "cuda"
            and report["proof_bytes"] == (out / "proof-calldata.bin").stat().st_size == 356
            and report["elf_sha256"] == hashlib.sha256(elf.read_bytes()).hexdigest(),
            "wrong GPU proof report",
        )
    finally:
        key.unlink(missing_ok=True)
        cleanup(directory)
        subprocess.run(["systemctl", "--user", "stop", label + "-destroy.timer"], capture_output=True)


if __name__ == "__main__":
    cleanup(Path(sys.argv[1]))
