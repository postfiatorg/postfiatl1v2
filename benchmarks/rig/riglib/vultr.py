"""The few Vultr calls the rig makes, and the one rule that guards them.

Every machine the rig creates carries the tag `perf-rig`. The only request
that removes a machine is `delete_instance`, and it refuses a machine whose
own record lacks that tag. Nothing here stops, reboots or changes a machine.
"""

from __future__ import annotations

import json
import os
import urllib.error
import urllib.parse
import urllib.request

from .network import RigError

API = "https://api.vultr.com/v2"
KEY_VARIABLE = "VULTR_API_KEY"
TAG = "perf-rig"
RUN_TAG_PREFIX = "perf-rig-run-"
SSH_KEY_PREFIX = "perf-rig-run-"
PAGE_SIZE = 500


class Refused(RigError):
    """The provider answered with an error status."""

    def __init__(self, status, detail):
        super().__init__(f"the provider refused the request ({status}): {detail}")
        self.status = status


def http_transport(method, url, body, key):
    """One HTTPS request. Returns (status, parsed JSON or None)."""
    data = json.dumps(body).encode() if body is not None else None
    request = urllib.request.Request(url, data=data, method=method, headers={
        "Authorization": f"Bearer {key}", "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=60) as reply:
            text = reply.read().decode()
            return reply.status, json.loads(text) if text.strip() else None
    except urllib.error.HTTPError as error:
        text = error.read().decode(errors="replace")
        try:
            return error.code, json.loads(text)
        except ValueError:
            return error.code, {"error": text[:300]}


def key_from_environment():
    key = os.environ.get(KEY_VARIABLE, "").strip()
    if not key:
        raise RigError(f"set {KEY_VARIABLE} in the environment for this command")
    return key


def tagged(instance):
    return TAG in (instance.get("tags") or [])


class Vultr:
    def __init__(self, key, transport=http_transport):
        self._key = key
        self._transport = transport

    def _call(self, method, path, body=None, query=None):
        url = API + path + ("?" + urllib.parse.urlencode(query) if query else "")
        status, reply = self._transport(method, url, body, self._key)
        if status >= 400:
            raise Refused(status, str((reply or {}).get("error", reply))[:300])
        return reply or {}

    def _pages(self, path, field, query=None):
        query = {"per_page": PAGE_SIZE, **(query or {})}
        while True:
            reply = self._call("GET", path, query=query)
            yield from reply.get(field, [])
            cursor = ((reply.get("meta") or {}).get("links") or {}).get("next")
            if not cursor:
                return
            query = {**query, "cursor": cursor}

    def rig_instances(self):
        """Machines carrying the rig tag. The request asks for that tag only, and
        any machine in the answer without it is dropped unseen."""
        return [instance for instance in self._pages("/instances", "instances", {"tag": TAG})
                if tagged(instance)]

    def create_instance(self, *, region, plan, os_id, label, run_id, ssh_key_id):
        body = {"region": region, "plan": plan, "os_id": os_id, "label": label, "hostname": label,
                "tags": [TAG, RUN_TAG_PREFIX + run_id], "sshkey_id": [ssh_key_id],
                "backups": "disabled", "enable_ipv6": False, "activation_email": False}
        return self._call("POST", "/instances", body)["instance"]

    def delete_instance(self, instance):
        """The only request that removes a machine. An untagged machine is refused here,
        before any request leaves."""
        if not tagged(instance):
            raise RigError("refusing to delete a machine without the perf-rig tag")
        self._call("DELETE", f"/instances/{urllib.parse.quote(instance['id'], safe='')}")

    def os_id(self, name):
        for system in self._pages("/os", "os"):
            if system.get("name") == name:
                return system["id"]
        raise RigError(f"the provider does not list the system image {name!r}")

    def plan_prices(self):
        """Hourly price in dollars per plan id, where the provider states one."""
        prices = {}
        for plan in self._pages("/plans", "plans"):
            hourly = plan.get("hourly_cost")
            if hourly is None and plan.get("monthly_cost") is not None:
                hourly = plan["monthly_cost"] / 672  # the provider's hourly rate is monthly over 672
            if hourly is not None:
                prices[plan["id"]] = float(hourly)
        return prices

    def create_ssh_key(self, name, public_key):
        if not name.startswith(SSH_KEY_PREFIX):
            raise RigError("the rig only registers keys named perf-rig-run-…")
        return self._call("POST", "/ssh-keys", {"name": name, "ssh_key": public_key})["ssh_key"]["id"]

    def rig_ssh_keys(self):
        return [key for key in self._pages("/ssh-keys", "ssh_keys")
                if str(key.get("name", "")).startswith(SSH_KEY_PREFIX)]

    def delete_ssh_key(self, key):
        if not str(key.get("name", "")).startswith(SSH_KEY_PREFIX):
            raise RigError("refusing to remove a key the rig did not register")
        self._call("DELETE", f"/ssh-keys/{urllib.parse.quote(key['id'], safe='')}")
