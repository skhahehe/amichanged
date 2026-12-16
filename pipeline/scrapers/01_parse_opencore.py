#!/usr/bin/env python3
"""Acidanthera OpenCorePkg macserial/modelinfo_autogen.h (Intel Macs only).

Per hw_model: reference CPU, serial "model codes" (last 4 chars of a 12-char Apple serial),
board codes, production years. The model codes let the app map a serial number to its hw_model.
Output: data/scraped/opencore.json
"""
import re
import sys

from _common import FetchError, fetch, now_iso, write_scraped

URL = "https://raw.githubusercontent.com/acidanthera/OpenCorePkg/master/Utilities/macserial/modelinfo_autogen.h"


def array_body(src, name):
    m = re.search(r"\b%s\s*\[[^=]*=\s*\{(.*?)\n\};" % re.escape(name), src, re.S)
    if not m:
        raise ValueError(f"array {name} not found: header format changed")
    return m.group(1)


def per_model_rows(body):
    """Rows look like:  /* MacBookPro15,1 */ {"JG5H", ...},  -> {hw_model: [values]}"""
    return {m.group(1): re.findall(r'"([^"]*)"|\b(\d+)\b', m.group(2))
            for m in re.finditer(r"/\*\s*([A-Za-z]+\d+,\d+)\s*\*/\s*\{([^}]*)\}", body)}


def parse(src):
    enum = re.search(r"typedef enum \{(.*?)\}", src, re.S).group(1)
    cpus = {m.group(1).replace("_", ","): m.group(2).strip()
            for m in re.finditer(r"^\s*([A-Za-z]+\d+_\d+),\s*//\s*(.+)$", enum, re.M)}
    samples = dict(re.findall(r'\{\s*"([A-Za-z]+\d+,\d+)",\s*"([A-Z0-9]+)"\s*\}', array_body(src, "ApplePlatformData")))
    codes = per_model_rows(array_body(src, "AppleModelCode"))
    boards = per_model_rows(array_body(src, "AppleBoardCode"))
    years = per_model_rows(array_body(src, "AppleModelYear"))
    flat = lambda rows: [a or b for a, b in rows if (a or b) and (a or b) != "0"]
    out = {}
    for hw in samples:
        if not hw.startswith("MacBook"):
            continue
        out[hw] = {"reference_cpu": cpus.get(hw), "sample_serial": samples[hw],
                   "model_codes": flat(codes.get(hw, [])), "board_codes": flat(boards.get(hw, [])),
                   "years": sorted({int(y) for y in flat(years.get(hw, []))})}
    return out


def main():
    try:
        src = fetch(URL, "opencore")
    except FetchError as e:
        print(f"OpenCore unreachable, keeping previous opencore.json: {e}", file=sys.stderr)
        return 0
    models = parse(src)
    write_scraped("opencore", {"source": URL, "retrieved_at": now_iso(), "models": models})
    print(f"opencore: {len(models)} MacBook hw_models")
    return 0


if __name__ == "__main__":
    sys.exit(main())
