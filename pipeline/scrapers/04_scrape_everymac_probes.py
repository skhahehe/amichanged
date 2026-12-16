#!/usr/bin/env python3
"""EveryMac spec pages + real battery probes.

EveryMac: answers 403 to scripts, so this tries the live index pages once and otherwise parses
any EveryMac model pages you saved from your browser into pipeline/data/manual/everymac/*.html
(File > Save As > "Page Source"). Extracted per page: Model ID (hw_model), Model No (A-number),
EMC, intro/discontinued dates.

Probes: linux-hardware.org has almost no Apple battery records (checked Dec 2026: 1 battery
among ~1,400 Apple devices), so the real probe source is pipeline/contrib/*.json, written by
tools/collect_this_mac.py on real Macs. Aggregated per hw_model: measured DesignCapacity,
fuel-gauge IC (DeviceName), (Manufacturer, serial prefix) pairs with their known history.
Output: data/scraped/everymac.json, data/scraped/probes.json
"""
import html
import json
import re
import sys
from collections import Counter, defaultdict
from datetime import datetime

from _common import CONTRIB, PIPELINE, FetchError, fetch, now_iso, write_scraped

INDEXES = ["https://everymac.com/systems/apple/macbook_pro/index-macbookpro.html",
           "https://everymac.com/systems/apple/macbook-air/index-macbookair.html",
           "https://everymac.com/systems/apple/macbook/index-macbook.html"]
MANUAL = PIPELINE / "data" / "manual" / "everymac"
HW_RE = r"(MacBook(?:Pro|Air)?\d+,\d+|Mac\d+,\d+)"


def ym(text):
    """'July 12, 2018' / 'July 2018' -> 201807; None if unparseable."""
    text = re.sub(r"\s+", " ", text or "").strip()
    for fmt in ("%B %d, %Y", "%B %Y", "%b %d, %Y", "%b %Y"):
        try:
            d = datetime.strptime(text, fmt)
            return d.year * 100 + d.month
        except ValueError:
            pass
    return None


def parse_everymac_page(page, origin):
    text = re.sub(r"\s+", " ", html.unescape(re.sub(r"<[^>]+>", " ", page)))
    def grab(label, pat=r"([^ ].{0,40}?)(?= [A-Z][a-z]+\.? ?[A-Za-z]*:|$)"):
        m = re.search(label + r"\s*:?\s*" + pat, text)
        return m.group(1).strip() if m else None
    hws = sorted(set(re.findall(r"Model ID:?\s*" + HW_RE, text)))
    if not hws:
        return None
    intro = grab(r"Intro(?:duction|\.)? Date", r"([A-Z][a-z]+ \d{1,2}, \d{4}|[A-Z][a-z]+ \d{4})")
    disc = grab(r"Disc(?:ontinued|\.)? Date", r"([A-Z][a-z]+ \d{1,2}, \d{4}|[A-Z][a-z]+ \d{4}|Current|N/A)")
    return {"origin": origin, "hw_models": hws,
            "a_numbers": sorted(set(re.findall(r"Model No(?:\.|umber)?:?\s*(A\d{4})", text))),
            "emc": sorted(set(re.findall(r"\bEMC:?\s*(\d{4}[A-Z]?)\b", text))),
            "intro_ym": ym(intro), "disc_ym": 999912 if disc == "Current" else ym(disc)}


def everymac():
    pages, errors = [], []
    for url in INDEXES:
        try:
            pages.append((url, fetch(url, "everymac")))
        except FetchError as e:
            errors.append(str(e))
    pages += [(str(p.relative_to(PIPELINE)), p.read_text(errors="replace")) for p in sorted(MANUAL.glob("*.htm*"))]
    recs = [r for r in (parse_everymac_page(t, o) for o, t in pages) if r]
    return {"source": "everymac.com", "retrieved_at": now_iso(), "errors": errors,
            "manual_pages": len(list(MANUAL.glob("*.htm*"))), "models": recs}


def probes():
    by_hw = defaultdict(lambda: {"samples": 0, "design_mah": Counter(), "gauge_ic": Counter(), "chem_id": Counter(),
                                 "oems": Counter(), "manufacture_date_raw": [], "temperature_raw": [], "files": []})
    for f in sorted(CONTRIB.glob("*.json")):
        r = json.loads(f.read_text())
        top, data = r.get("top", {}), r.get("battery_data", {})
        a = by_hw[r["hw_model"]]
        a["samples"] += 1
        a["files"].append(f.name)
        if top.get("DesignCapacity"):
            a["design_mah"][top["DesignCapacity"]] += 1
        if top.get("DeviceName"):
            a["gauge_ic"][top["DeviceName"]] += 1
        if data.get("ChemID"):
            a["chem_id"][data["ChemID"]] += 1
        if top.get("Manufacturer") and r.get("serial_prefix"):
            a["oems"][f'{top["Manufacturer"]}|{r["serial_prefix"]}|{r.get("battery_history", "unknown")}'] += 1
        md = data.get("ManufactureDate", top.get("ManufactureDate"))
        if md is not None:
            a["manufacture_date_raw"].append(md)
        if top.get("Temperature") is not None:
            a["temperature_raw"].append({"arch": r.get("arch"), "Temperature": top["Temperature"],
                                         "VirtualTemperature": top.get("VirtualTemperature")})
    return {"source": "pipeline/contrib (tools/collect_this_mac.py)", "retrieved_at": now_iso(),
            "models": {hw: {k: (dict(v) if isinstance(v, Counter) else v) for k, v in a.items()}
                       for hw, a in sorted(by_hw.items())}}


def main():
    em = everymac()
    write_scraped("everymac", em)
    print(f"everymac: {len(em['models'])} model pages parsed ({em['manual_pages']} saved by hand), "
          f"{len(em['errors'])} live fetch errors")
    pr = probes()
    write_scraped("probes", pr)
    print(f"probes: {sum(m['samples'] for m in pr['models'].values())} real-Mac samples "
          f"across {len(pr['models'])} hw_models")
    return 0


if __name__ == "__main__":
    sys.exit(main())
