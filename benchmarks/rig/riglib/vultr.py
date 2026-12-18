"""The few Vultr calls the rig makes, and the rules that guard them.

A machine is the rig's only if its `tags` are a list of exactly two strings:
`perf-rig` and one well-formed run tag. Every reply is checked against a
strict shape; anything else is `Uncertain`, which callers treat as failure.
The one request that removes a machine first fetches that machine again by id
and checks its tags. Nothing here stops, reboots or changes a machine.

Only this module reads the provider key.
"""

from __future__ import annotations

import base64
import hashlib
import json
import math
import os
import re
import urllib.error
import urllib.parse
import urllib.request

from .network import RigError

API = "https://api.vultr.com/v2"
KEY_VARIABLE = "VULTR_API_KEY"
TAG = "perf-rig"
RUN_TAG_PREFIX = "perf-rig-run-"
RUN_ID = re.compile(r"[0-9]{8}-[0-9]{6}-[0-9a-f]{4}")
KEY_SHAPE = re.compile(r"[A-Za-z0-9]{16,128}")
PAGE_SIZE = 500
MAX_PAGES = 200


class Refused(RigError):
    """The provider answered with an error status."""

    def __init__(self, status, detail):
        super().__init__(f"the provider refused the request ({status}): {detail}")
        self.status = status


class Uncertain(RigError):
    """A reply was malformed, incomplete or never came. Nothing may be concluded from it."""


class Untagged(Uncertain):
    """A machine was created, but its reply does not show the rig's tags. It is not
    provably the rig's, so the rig never deletes it; its id is kept until it is gone."""

    def __init__(self, instance_id):
        super().__init__(f"machine {sanitise(instance_id)} was created without the rig's tags; "
                         "the rig will not delete it: remove it by hand")
        self.instance_id = instance_id


def run_tag(run_id):
    if not isinstance(run_id, str) or not RUN_ID.fullmatch(run_id):
        raise RigError("malformed run id")
    return RUN_TAG_PREFIX + run_id


def owner_run(instance):
    """The run id if this record is a rig machine, else None.

    Ours means: `tags` is a list of exactly two strings, `perf-rig` and one
    `perf-rig-run-<id>`. A label, a tag that merely looks similar, a third
    tag or a tag of another type all mean it is not ours.
    """
    tags = instance.get("tags") if isinstance(instance, dict) else None
    if not isinstance(tags, list) or len(tags) != 2 or not all(isinstance(tag, str) for tag in tags):
        return None
    if TAG not in tags:
        return None
    other = tags[1] if tags[0] == TAG else tags[0]
    if not other.startswith(RUN_TAG_PREFIX) or not RUN_ID.fullmatch(other[len(RUN_TAG_PREFIX):]):
        return None
    return other[len(RUN_TAG_PREFIX):]


def checked_instance(record):
    """A machine record with the fields every decision relies on, or Uncertain."""
    if (not isinstance(record, dict) or not isinstance(record.get("id"), str) or not record["id"]
            or not isinstance(record.get("tags"), list)
            or not all(isinstance(tag, str) for tag in record["tags"])):
        raise Uncertain("a machine record from the provider is malformed")
    return record


def fingerprint(public_key):
    """SHA-256 fingerprint of an OpenSSH public key line, as `ssh-keygen -l` prints it."""
    parts = public_key.split() if isinstance(public_key, str) else []
    try:
        blob = base64.b64decode(parts[1], validate=True)
    except (IndexError, ValueError):
        raise Uncertain("an access key from the provider is malformed") from None
    return "SHA256:" + base64.b64encode(hashlib.sha256(blob).digest()).decode().rstrip("=")


def sanitise(text, key=""):
    """Provider text made safe to print: no key, no control characters, short."""
    text = str(text)
    if key:
        text = text.replace(key, "[key]")
    return "".join(char if 32 <= ord(char) < 127 else "?" for char in text)[:200]


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):  # the key must not follow a redirect
        return None


def http_transport(method, url, body, key):
    """One request. Returns (status, parsed JSON or None). Redirects are not followed."""
    data = json.dumps(body).encode() if body is not None else None
    request = urllib.request.Request(url, data=data, method=method, headers={
        "Authorization": f"Bearer {key}", "Content-Type": "application/json"})
    opener = urllib.request.build_opener(_NoRedirect)
    try:
        with opener.open(request, timeout=60) as reply:
            status, text = reply.status, reply.read().decode(errors="replace")
    except urllib.error.HTTPError as error:
        status, text = error.code, error.read().decode(errors="replace")
    except (urllib.error.URLError, OSError, TimeoutError) as error:
        raise Uncertain(f"the provider could not be reached: {sanitise(error, key)}") from None
    if not text.strip():
        return status, None
    try:
        return status, json.loads(text)
    except ValueError:
        return status, {"error": text}


def key_from_environment():
    key = os.environ.get(KEY_VARIABLE, "").strip()
    if not key:
        raise RigError(f"set {KEY_VARIABLE} in the environment for this command")
    if not KEY_SHAPE.fullmatch(key):
        raise RigError(f"{KEY_VARIABLE} does not look like a provider key")
    return key


class Vultr:
    def __init__(self, key, transport=http_transport, api=API):
        self._key, self._transport, self._api = key, transport, api

    def _call(self, method, path, body=None, query=None, missing_ok=False):
        url = self._api + path + ("?" + urllib.parse.urlencode(query) if query else "")
        status, reply = self._transport(method, url, body, self._key)
        if missing_ok and status == 404:
            return None
        if not isinstance(status, int) or status >= 300 or status < 200:
            detail = sanitise(reply.get("error", "") if isinstance(reply, dict) else "", self._key)
            # Only a plain client error is a definite "no". A server error, a timeout
            # status or a rate limit leaves it unknown whether the request took effect.
            if isinstance(status, int) and 400 <= status < 500 and status not in (408, 425, 429):
                raise Refused(status, detail)
            raise Uncertain(f"the provider answered {sanitise(status)}; the outcome is unknown: {detail}")
        if reply is not None and not isinstance(reply, dict):
            raise Uncertain("a reply from the provider is not an object")
        return reply or {}

    def _pages(self, path, field, query=None, strict=True):
        """Every item of a paged listing. A missing field, a repeated cursor or a count
        that does not match the stated total makes the whole listing Uncertain.

        `strict=False` is for the image and plan lists only, which decide no deletion:
        a reply without paging data is taken as the one complete page.
        """
        query = {"per_page": PAGE_SIZE, **(query or {})}
        items, seen, total = [], set(), None
        for _ in range(MAX_PAGES):
            reply = self._call("GET", path, query=query)
            page, meta = reply.get(field), reply.get("meta")
            if not strict and meta is None and isinstance(page, list):
                return items + page
            links = meta.get("links") if isinstance(meta, dict) else None
            if (not isinstance(page, list) or not isinstance(links, dict)
                    or type(meta.get("total")) is not int or not isinstance(links.get("next"), str)):
                raise Uncertain(f"the {field} listing is malformed")
            if total is None:
                total = meta["total"]
            elif total != meta["total"]:
                raise Uncertain(f"the {field} listing changed while it was read")
            items += page
            cursor = links["next"]
            if not cursor:
                if len(items) != total:
                    raise Uncertain(f"the {field} listing is incomplete: {len(items)} of {total}")
                return items
            if cursor in seen:
                raise Uncertain(f"the {field} listing repeats a page")
            seen.add(cursor)
            query = {**query, "cursor": cursor}
        raise Uncertain(f"the {field} listing does not end")

    def inventory(self):
        """Every machine of the account, unfiltered, each record checked. A machine
        listed twice makes the listing Uncertain."""
        records = [checked_instance(record) for record in self._pages("/instances", "instances")]
        if len({record["id"] for record in records}) != len(records):
            raise Uncertain("the machine listing names a machine twice")
        return records

    def rig_instances(self):
        """The rig's machines: the full inventory, matched here by the exact tag rule.
        The provider's own tag filter is not relied on."""
        return [instance for instance in self.inventory() if owner_run(instance)]

    def instance(self, instance_id):
        """One machine by id, or None when the provider no longer has it."""
        reply = self._call("GET", f"/instances/{urllib.parse.quote(instance_id, safe='')}",
                           missing_ok=True)
        if reply is None:
            return None
        record = checked_instance(reply.get("instance"))
        if record["id"] != instance_id:
            raise Uncertain("the provider answered with a different machine")
        return record

    def create_instance(self, *, region, plan, os_id, label, run_id, ssh_key_id):
        tags = [TAG, run_tag(run_id)]
        body = {"region": region, "plan": plan, "os_id": os_id, "label": label, "hostname": label,
                "tags": tags, "sshkey_id": [ssh_key_id], "backups": "disabled",
                "enable_ipv6": False, "activation_email": False}
        made = self._call("POST", "/instances", body).get("instance")
        if not isinstance(made, dict) or not isinstance(made.get("id"), str) or not made["id"]:
            raise Uncertain("the create reply names no machine; check the account by hand")
        if owner_run(made) != run_id:
            raise Untagged(made["id"])
        return made

    def delete_instance(self, instance_id, run_id=None):
        """The only request that removes a machine. The machine is fetched again
        first; it is deleted only if its tags are the rig's (and the given run's).
        Returns False when it was already gone."""
        current = self.instance(instance_id)
        if current is None:
            return False
        owner = owner_run(current)
        if owner is None or (run_id is not None and owner != run_id):
            raise RigError(f"machine {sanitise(instance_id)} no longer carries the rig's tags; not deleted")
        self._call("DELETE", f"/instances/{urllib.parse.quote(instance_id, safe='')}")
        return True

    def os_id(self, name):
        for system in self._pages("/os", "os", strict=False):
            if isinstance(system, dict) and system.get("name") == name and type(system.get("id")) is int:
                return system["id"]
        raise RigError(f"the provider does not list the system image {name!r}")

    @staticmethod
    def _micro(hourly, plan):
        if type(hourly) not in (int, float) or not math.isfinite(hourly) or hourly <= 0:
            raise Uncertain(f"the provider lists no usable hourly price for {plan}")
        return math.ceil(hourly * 1_000_000 - 1e-6)

    def plan_rates(self, plan, regions):
        """Hourly price of a plan in each region, in millionths of a dollar, from the
        provider's list only. Returns ({region: price}, how the prices were read).

        A plan entry has one `hourly_cost`, the `locations` it is sold in, and a
        `location_cost` object holding only the regions whose price differs, each
        with its own `hourly_cost`. A region the plan is not sold in is refused.
        """
        for entry in self._pages("/plans", "plans", strict=False):
            if isinstance(entry, dict) and entry.get("id") == plan:
                sold, differing = entry.get("locations"), entry.get("location_cost") or {}
                if not isinstance(sold, list) or not isinstance(differing, dict):
                    raise Uncertain(f"the plan entry for {plan} is malformed")
                missing = [region for region in regions if region not in sold]
                if missing:
                    raise RigError(f"plan {plan} is not sold in {', '.join(missing)}")
                rates = {}
                for region in regions:
                    own = differing.get(region)
                    if own is not None and not isinstance(own, dict):
                        raise Uncertain(f"the price of {plan} in {region} is malformed")
                    rates[region] = self._micro((own or entry).get("hourly_cost"), plan)
                return rates, "the provider's plan list, with a region's own price where it differs"
        raise RigError(f"the provider does not list plan {plan}")

    def plan_specs(self):
        """Every plan the provider lists, as {id: {"cores", "memory_mb"}} where it states both."""
        specs = {}
        for entry in self._pages("/plans", "plans", strict=False):
            if (isinstance(entry, dict) and isinstance(entry.get("id"), str)
                    and type(entry.get("vcpu_count")) is int and type(entry.get("ram")) is int):
                specs[entry["id"]] = {"cores": entry["vcpu_count"], "memory_mb": entry["ram"]}
        return specs

    def available_plans(self, region):
        """The plans that can be ordered in a region right now. A plan can be on sale in a
        region and still be out of stock there."""
        reply = self._call("GET", f"/regions/{urllib.parse.quote(region, safe='')}/availability")
        plans = reply.get("available_plans")
        if not isinstance(plans, list) or not all(isinstance(plan, str) for plan in plans):
            raise Uncertain(f"the availability reply for {region} is malformed")
        return set(plans)

    def account_identity(self):
        """A fingerprint of the provider account the key belongs to."""
        account = self._call("GET", "/account").get("account")
        if (not isinstance(account, dict) or not isinstance(account.get("email"), str)
                or not account["email"] or not isinstance(account.get("name"), str)):
            raise Uncertain("the account reply is malformed")
        return hashlib.sha256(f"{account['name']}\n{account['email']}".encode()).hexdigest()

    def key_hash(self, salt):
        """A salted fingerprint of the key in use, to tell a changed key without storing it."""
        return hashlib.sha256(f"{salt}:{self._key}".encode()).hexdigest()

    def create_ssh_key(self, name, public_key):
        made = self._call("POST", "/ssh-keys", {"name": name, "ssh_key": public_key}).get("ssh_key")
        if not isinstance(made, dict) or not isinstance(made.get("id"), str) or not made["id"]:
            raise Uncertain("the access key reply is malformed")
        if fingerprint(made.get("ssh_key")) != fingerprint(public_key):
            raise Uncertain("the provider stored a different access key")
        return {"id": made["id"], "fingerprint": fingerprint(public_key)}

    def delete_ssh_key(self, record):
        """Remove a key the rig registered: by its recorded id, and only while the
        key stored under that id still has the recorded fingerprint."""
        path = f"/ssh-keys/{urllib.parse.quote(record['id'], safe='')}"
        reply = self._call("GET", path, missing_ok=True)
        if reply is None:
            return False
        current = reply.get("ssh_key")
        if (not isinstance(current, dict) or current.get("id") != record["id"]
                or fingerprint(current.get("ssh_key")) != record["fingerprint"]):
            raise RigError("the access key under the recorded id has changed; not removed")
        self._call("DELETE", path)
        return True


class Guard:
    """Proof, asked for again before every connection, that an address still belongs to
    the machine the run recorded: same id, exactly this run's tags, same address."""

    def __init__(self, client, run):
        self._client, self._run = client, run

    def __call__(self, address):
        machines = [m for m in self._run.get("machines") or [] if m.get("address") == address]
        if len(machines) != 1 or not isinstance(machines[0].get("id"), str):
            raise RigError("that address is not one machine of this run; nothing was contacted")
        current = self._client.instance(machines[0]["id"])
        if (current is None or owner_run(current) != self._run["run_id"]
                or current.get("main_ip") != address):
            raise RigError(f"{sanitise(machines[0].get('name'))} no longer matches the provider's record; "
                           "nothing was contacted. Run cloud sweep")
        return address
