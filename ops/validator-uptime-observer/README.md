# Validator uptime observer

Three independent observers watch the chain and each signs what it saw. Anybody can bundle the three signed attestations into the feed that Task Node, `postfiat-node top` and the validator directory read. The contract is [`docs/specs/validator-uptime-feed-v1.md`](../../docs/specs/validator-uptime-feed-v1.md).

An observer only reads. It holds its own signing key and nothing else: no validator key, no governance key. It must not run inside a validator's data directory and refuses to.

## What an observer needs

- `postfiat-node` from a signed release (it signs and verifies).
- `scripts/validator-uptime-observer.py` and `scripts/validator_uptime_contract.py`, installed together in `/usr/local/lib/postfiat/`. Python 3.11 or newer, no packages.
- Read access to at least one RPC endpoint of the chain. To count the votes that certificates leave out, it needs the RPC of each validator whose blocks should count in full: a validator serves the vote records only for the blocks it proposed. For a proposer it cannot reach, the certificates alone count.

## Set up one observer

```bash
sudo useradd --system --home /nonexistent --shell /usr/sbin/nologin postfiat-observer
sudo install -d -m 0750 -o postfiat-observer -g postfiat-observer /var/lib/postfiat-observer
sudo install -d -m 0755 -o postfiat-observer -g postfiat-observer /var/lib/postfiat-observer/public
sudo install -d /usr/local/lib/postfiat
sudo install -m 0755 scripts/validator-uptime-observer.py /usr/local/lib/postfiat/
sudo install -m 0644 scripts/validator_uptime_contract.py /usr/local/lib/postfiat/

# The observer's own key. The private half stays in this file, mode 0600.
sudo postfiat-node observer-key-create --key-file /etc/postfiat/uptime-observer.key.json \
  --observer-id observer-us-east-1 --region us-east --operator-group my-organisation
sudo chown postfiat-observer: /etc/postfiat/uptime-observer.key.json

sudo install -m 0644 ops/validator-uptime-observer/postfiat-uptime-observer.service \
  ops/validator-uptime-observer/postfiat-uptime-observer.timer /etc/systemd/system/
sudo install -m 0640 -o root -g postfiat-observer ops/validator-uptime-observer/uptime-observer.env.example /etc/postfiat/uptime-observer.env
sudo systemctl daemon-reload && sudo systemctl enable --now postfiat-uptime-observer.timer
```

`observer-key-create` prints the public entry (`observer_id`, `region`, `operator_group`, `public_key_hex`). The three entries, with the chain, make the keyset file every consumer pins ([schema](../../docs/specs/schemas/postfiat-observer-keyset-v1.schema.json)). The three observers have three different regions and three different operator groups.

The observer writes `/var/lib/postfiat-observer/public/attestation.json` every run. Serve that one file over HTTPS, or copy it to whoever bundles.

## What costs an observer a day

An observer dates blocks by when it saw them. If two reads are more than 15 minutes apart, or the head moved between two reads that straddle UTC midnight, it cannot date those blocks and marks the day incomplete: that day does not count for or against any validator in this observer's attestation. The other two observers still carry the feed. The timer runs every 5 minutes for that reason.

It stops, and writes nothing, when the source is on another chain, behind what it already saw, or shows a block that does not follow the last one it saw.

## Block paging (2026-11-30)

The observer script from #351 (`64409caa6`) retries a `blocks` read that
returns `rpc_response_too_large` with half as many blocks, down to one. It
continues from the same height, so a smaller page does not skip history.
A single block that still exceeds the reply limit, or any other RPC error,
remains a failure; paging does not truncate the observation or relax checks.
Install that script with its matching `validator_uptime_contract.py`; the
script change does not require a new validator binary.

The [public read servers](../../docs/rpc/overview.md#public-devnet-2-reads-2026-11-30)
can supply blocks and certificates over TCP port 27700. Configure them as
unlabelled sources, not `validator-id=` sources: they are replicas, not the
proposers, and cannot establish each proposer's omitted vote records.

## Sources and the first run

Give every validator's own RPC as `--source validator-id=<endpoint>`. A proposer's vote record is not signed, so the observer takes it only from the proposer itself and only for the blocks that validator proposed. A source without `validator-id=` is used for blocks and certificates and never for vote records; with only such sources a healthy but slow validator can score below 95%.

On its first run the observer finds validators already in the registry. It did not see them ratified. Put their ratification dates in a file and pass it once:

```json
{"validator-0": "2026-07-17", "validator-1": "2026-07-17"}
```

Without the file those validators are taken to be older than the 30-day ramp-in: they keep access, and this observer reports `insufficient_observed_days` (no credit from its claim) until it has observed 25 days. A validator that joins while the observer runs is dated from the day it appears. Losing the state file has the same effect as a first run, so back it up.

## Bundle the feed

On any host, with the pinned keyset at `/etc/postfiat/observer-keyset.json`:

```bash
sudo install -m 0644 ops/validator-uptime-observer/postfiat-uptime-bundle.service \
  ops/validator-uptime-observer/postfiat-uptime-bundle.timer /etc/systemd/system/
sudo install -m 0640 -o root -g postfiat-observer ops/validator-uptime-observer/uptime-bundle.env.example /etc/postfiat/uptime-bundle.env
sudo systemctl daemon-reload && sudo systemctl enable --now postfiat-uptime-bundle.timer
```

It writes `/var/lib/postfiat-observer/public/validator-uptime-feed.json`. Bundling needs no key and adds no trust: a consumer verifies the three signatures itself and rebuilds every row.

## Read a feed

```bash
postfiat-node observer-uptime-verify --feed-file validator-uptime-feed.json --keyset-file /etc/postfiat/observer-keyset.json
```

It prints who signed, whose attestation was dropped and why, and the rows. With fewer than two attestations that count, `indeterminate` is true: new bindings and new credit wait, and nobody is revoked.
