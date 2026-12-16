#!/usr/bin/env python3
"""AppleDB (api.appledb.dev) MacBook releases + optional local Mactracker.app catalog.

AppleDB gives per release: hw_model(s), A-number(s), board_id (Intel) / board config (Apple
Silicon), SoC, arch, colors, announced/released/discontinued dates.
Mactracker: checked Dec 2026, its catalog (Resources/CoreCollection.data) is encrypted. Decrypting
it would bypass the developer's protection, so it is deliberately NOT used as a source; this script
only reports whether the app is present.
Output: data/scraped/appledb.json
"""
import json
import sys
from pathlib import Path

from _common import FetchError, fetch, now_iso, write_scraped

URL = "https://api.appledb.dev/device/main.json"
TYPES = {"MacBook", "MacBook Air", "MacBook Pro", "MacBook Neo"}
MACTRACKER = Path("/Applications/Mactracker.app/Contents/Resources")


def as_list(v):
    return v if isinstance(v, list) else ([v] if v else [])


def parse(devices):
    out = []
    for d in devices:
        if d.get("type") not in TYPES or d.get("internal"):  # internal = unreleased prototype (e.g. Mac15,1)
            continue
        boards = as_list(d.get("board"))
        out.append({
            "key": d.get("key"), "family": d["type"], "marketing_name": d.get("name"),
            "hw_models": as_list(d.get("identifier")), "a_numbers": as_list(d.get("model")),
            # Intel board-ids look like Mac-XXXXXXXX; Apple Silicon boards are configs like J316sAP.
            "board_id": next((b for b in boards if b.startswith("Mac-")), None),
            "board_config": next((b for b in boards if not b.startswith("Mac-")), None),
            "soc": d.get("soc"), "arch": d.get("arch"),
            "colors": [c.get("name") for c in d.get("colors", []) if c.get("name")],
            "announced": d.get("announced"),
            "released": as_list(d.get("released")), "discontinued": as_list(d.get("discontinued")),
        })
    return out


def main():
    try:
        releases = parse(json.loads(fetch(URL, "appledb")))
        write_scraped("appledb", {"source": URL, "retrieved_at": now_iso(), "releases": releases})
        print(f"appledb: {len(releases)} MacBook releases")
    except FetchError as e:
        print(f"AppleDB unreachable, keeping previous appledb.json: {e}", file=sys.stderr)
    if MACTRACKER.exists():
        print("Mactracker.app found: its catalog is encrypted, so it is not used as a source (see docstring).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
