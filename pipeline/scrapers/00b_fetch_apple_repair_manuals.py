#!/usr/bin/env python3
"""Apple Self Service Repair manuals -> official orderable parts (661-/923- numbers).

Each manual (support.apple.com/en-us/<id>, "<Model> Repair Manual") links to an
"Exploded View and Orderable Parts" page listing every part name with its Apple part number(s),
with color or configuration qualifiers (e.g. one logic-board PN per CPU/GPU/RAM/SSD config).
Manuals are found via Apple Support search and mapped to hw_models by matching the manual's
model name to the names on Apple's identify pages (data/scraped/apple_specs.json).
Output: data/scraped/apple_repair_manuals.json
"""
import html
import re
import sys
import urllib.parse

from _common import FetchError, fetch, now_iso, read_scraped, write_scraped

SEARCH = "https://support.apple.com/kb/index?page=search&locale=en_US&q={q}&currentPage={p}"
QUERIES = ["MacBook Pro Repair Manual", "MacBook Air Repair Manual", "MacBook Neo Repair Manual", "MacBook Repair Manual"]
MAX_PAGES = 6
PN_LINE = re.compile(r"^((?:661|923|820|076|630|607|604|922|946|949)-\d{4,5}(?:-[A-Z0-9]{1,2})?)\s*(?:,\s*(.*))?$")
STOP = ("Manual ID", "Copyright", "Published Date", "Helpful?")


def lines_of(page):
    page = re.sub(r"<(script|style)\b.*?</\1>", "", page, flags=re.S)
    text = html.unescape(re.sub(r"<[^>]+>", "\n", page)).replace("\xa0", " ")
    return [re.sub(r"\s+", " ", l).strip() for l in text.split("\n") if l.strip()]


def norm(name):
    name = re.sub(r"^x(?=Mac)", "", name.strip())             # Apple prefixes archived manuals with "x"
    name = name.replace("MacBookPro (", "MacBook Pro (")      # typo seen on a live manual title
    return re.sub(r"[^a-z0-9]", "", name.lower())


def find_manuals(names):
    """Broad family queries (paged), then one exact-name query per known release name."""
    found, errors = {}, []
    queries = [(q, MAX_PAGES) for q in QUERIES] + [(f"{n} Repair Manual", 1) for n in names]
    for q, pages in queries:
        if pages == 1 and any(norm(t).startswith(norm(q.removesuffix(" Repair Manual"))) for t in found.values()):
            continue
        for p in range(1, pages + 1):
            try:
                page = fetch(SEARCH.format(q=urllib.parse.quote(q), p=p), "apple_manuals")
            except FetchError as e:
                errors.append(str(e))
                break
            hits = re.findall(r"data-docid='(\d+)'><h2[^>]*>([^<]+)</h2>", page)
            new = [(d, html.unescape(t).strip()) for d, t in hits
                   if t.strip().endswith("Repair Manual") and "MacBook" in t]
            for d, t in new:
                found.setdefault(d, t)
            if not new:
                break
    return found, errors


def parse_parts(page):
    lines = lines_of(page)
    try:
        start = next(i for i, l in enumerate(lines) if l == "Part Name") + 1
    except StopIteration:
        return []
    items, cur = [], None
    for i in range(start, len(lines)):
        l = lines[i]
        if l.startswith(STOP):
            break
        m = re.match(r"^(\d+)\.\s*(.*)$", l)
        if m:
            cur = {"ref": int(m.group(1)), "name": m.group(2) or None, "numbers": []}
            items.append(cur)
            continue
        pn = PN_LINE.match(l)
        if pn and cur:
            cur["numbers"].append({"pn": pn.group(1), "qualifier": (pn.group(2) or "").strip() or None})
        elif cur and cur["name"] is None and l != "Number":
            cur["name"] = l
    # the exploded view repeats some callouts (same name + PN): keep the first
    seen, out = set(), []
    for it in items:
        key = (it["name"], tuple(n["pn"] for n in it["numbers"]))
        if it["name"] and it["numbers"] and key not in seen:
            seen.add(key)
            out.append(it)
    return out


def main():
    apple = read_scraped("apple_specs")
    if not apple:
        sys.exit("run 00_fetch_apple_specs.py first (needed to map manual names to hw_models)")
    by_name = {}  # Apple identify names first, AppleDB full names (e.g. "..., M3, Nov 2023") as fallback
    appledb = (read_scraped("appledb") or {}).get("releases", [])
    for r in apple["models"] + appledb:
        if r["marketing_name"]:
            by_name.setdefault(norm(r["marketing_name"]), set()).update(r["hw_models"])
        if r.get("spec_title"):  # Tech Specs titles use the same full names as the manuals
            by_name.setdefault(norm(r["spec_title"].split(" - ")[0]), set()).update(r["hw_models"])
    names = sorted({r["marketing_name"] for r in apple["models"] + appledb if r["marketing_name"]})
    manuals, errors = find_manuals(names)
    out, unmapped = [], []
    for docid, title in sorted(manuals.items()):
        model_name = title.removesuffix("Repair Manual").strip()
        hws = sorted(by_name.get(norm(model_name), []))
        rec = {"docid": docid, "title": title, "url": f"https://support.apple.com/en-us/{docid}",
               "model_name": re.sub(r"^x(?=Mac)", "", model_name), "hw_models": hws,
               "parts_url": None, "manual_id": None, "parts": []}
        try:
            page = fetch(rec["url"], "apple_manuals")
            m = re.search(r'href="([^"]+)"[^>]*>\s*Exploded View[^<]*<', page)
            mid = re.search(r"Manual ID:\s*([A-Z0-9]+)", html.unescape(re.sub(r"<[^>]+>", " ", page)))
            rec["manual_id"] = mid.group(1) if mid else None
            if m:
                rec["parts_url"] = urllib.parse.urljoin(rec["url"], m.group(1))
                rec["parts"] = parse_parts(fetch(rec["parts_url"], "apple_manuals"))
        except FetchError as e:
            errors.append(str(e))
        if not hws:
            unmapped.append(title)
        out.append(rec)
    if not out:
        print("no manuals found (offline?); keeping previous apple_repair_manuals.json", errors[:3], file=sys.stderr)
        return 0
    write_scraped("apple_repair_manuals", {"source": "support.apple.com repair manuals", "retrieved_at": now_iso(),
                                           "errors": errors, "unmapped": unmapped, "manuals": out})
    print(f"apple manuals: {len(out)} found, {len(out) - len(unmapped)} mapped to hw_models, "
          f"{sum(len(r['parts']) for r in out)} part entries, {len(errors)} errors; unmapped: {unmapped}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
