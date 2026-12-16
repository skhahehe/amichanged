#!/usr/bin/env python3
"""iFixit parts catalog for MacBook / MacBook Air / MacBook Pro / MacBook Neo.

iFixit's REST API now answers 401 without a key, so this crawls the public /Parts/ pages and
decodes the product records the page embeds (Next.js flight data). Each product carries a
"worksin" list like  'MacBook Pro 15" Touch Bar 2018 A1990 (EMC 3215 MacBookPro15,1) 2.2 GHz',
which maps it to an exact hw_model, so parts never need to be joined on A-number alone.
Output: data/scraped/ifixit_parts.json
"""
import json
import re
import sys
import urllib.parse

from _common import FetchError, fetch, now_iso, read_scraped, write_scraped

BASE = "https://www.ifixit.com/Parts/"
ROOTS = ["MacBook_Pro", "MacBook_Air", "MacBook", "MacBook_Neo"]
PAGE_SIZE = 24  # products rendered server-side per page; above this we also walk item-type subpages
HW_RE = re.compile(r"\b(MacBook(?:Pro|Air)?\d+,\d+|Mac\d+,\d+)\b")
FIT_RE = re.compile(r"\b(A\d{4})\b[^()]*\((?:EMC\s*(\d{4}[A-Z]?)\s*)?([^)]*)\)")
APPLE_PN_RE = re.compile(r"\b((?:661|923|820|821|817|076|604|607|630)-\d{4,5}(?:-[A-Z0-9]{1,2})?)\b")


def device_url(title):
    return BASE + urllib.parse.quote(title.replace(" ", "_"), safe="_/")


def decode(page):
    """Return (productList dict or None, [product dicts]) from an iFixit /Parts/ page."""
    plist, products = None, []
    for m in re.finditer(r"self\.__next_f\.push\(\[1,(\".*?\")\]\)</script>", page, re.S):
        chunk = json.loads(m.group(1))
        if '"productList"' not in chunk and '"identifiers"' not in chunk:
            continue
        try:
            data = json.loads(chunk[chunk.find(":") + 1:])
        except json.JSONDecodeError:
            continue
        stack = [data]
        while stack:
            o = stack.pop()
            if isinstance(o, dict):
                if plist is None and isinstance(o.get("productList"), dict):
                    plist = o["productList"]
                if "identifiers" in o and "title" in o and "productid" in o:
                    products.append(o)
                stack.extend(o.values())
            elif isinstance(o, list):
                stack.extend(o)
    return plist, products


def first_float(pattern, text):
    m = re.search(pattern, text, re.I)
    return float(m.group(1).replace(",", "")) if m else None


def normalize(p, url):
    text = " ".join(str(p.get(k) or "") for k in ("title", "short_description", "description"))
    text = re.sub(r"<[^>]+>", " ", text)
    ids = [str(x) for x in (p.get("identifiers") or []) + (p.get("compatible_part_numbers") or [])]
    fits = []
    for w in p.get("worksin") or []:
        for a_num, emc, inner in FIT_RE.findall(w):
            for hw in HW_RE.findall(inner):
                fits.append({"hw_model": hw, "a_number": a_num, "emc": emc or None, "worksin": w})
        if not FIT_RE.search(w):
            fits += [{"hw_model": hw, "a_number": None, "emc": None, "worksin": w} for hw in HW_RE.findall(w)]
    tags = (p.get("facet_tags") or {}).get("Item Type")
    return {
        "productid": p.get("productid"), "productcode": p.get("productcode"), "title": p.get("title"),
        "url": "https://www.ifixit.com" + p["url"] if str(p.get("url", "")).startswith("/") else p.get("url"),
        "found_on": url, "item_types": tags if isinstance(tags, list) else ([tags] if tags else []),
        "description": re.sub(r"\s+", " ", re.sub(r"<[^>]+>", " ", str(p.get("short_description") or p.get("description") or ""))).strip(),
        "apple_pns": sorted(set(APPLE_PN_RE.findall(" ".join(ids) + " " + text))),
        "a_number_codes": sorted({x for x in ids if re.fullmatch(r"A\d{4}", x)}),
        "battery": {
            "mah": first_float(r"(\d[\d,]{2,5})\s*mAh", text),
            "wh": first_float(r"(\d+(?:\.\d+)?)\s*(?:Watt[- ]Hours|Wh)\b", text),
            "volts": first_float(r"(\d+(?:\.\d+)?)\s*(?:Volts|V)\b", text),
        },
        "fits": fits,
    }


def crawl():
    seen_pages, products, errors, leaves = set(), {}, [], 0
    queue = [BASE + r for r in ROOTS]
    while queue:
        url = queue.pop(0)
        if url in seen_pages:
            continue
        seen_pages.add(url)
        try:
            page = fetch(url, "ifixit")
        except FetchError as e:
            errors.append(str(e))
            continue
        plist, items = decode(page)
        for p in items:
            products.setdefault(p["productid"], normalize(p, url))
        children = (plist or {}).get("children") or []
        for c in children:
            title = c.get("deviceTitle") or (c.get("title") or "").removesuffix(" Parts")
            if title:
                queue.append(device_url(title))
        total = re.search(r"([\d,]+)\s+results", page)
        is_subpage = url.count("/", len(BASE)) > 0
        if not children and not is_subpage:
            leaves += 1
            if total and int(total.group(1).replace(",", "")) > PAGE_SIZE:
                path = urllib.parse.urlparse(url).path
                for sub in sorted(set(re.findall(r'href="(%s/[A-Za-z_]+)"' % re.escape(path), page))):
                    queue.append("https://www.ifixit.com" + sub)
        print(f"  {len(seen_pages):4d} pages  {len(products):5d} products  queue {len(queue):4d}  {url[len(BASE):]}", flush=True)
    return products, errors, leaves, len(seen_pages)


def main():
    products, errors, leaves, pages = crawl()
    mac_products = [p for p in products.values() if p["fits"]]
    if not mac_products:
        print("iFixit unreachable or format changed; keeping previous ifixit_parts.json", errors[:3], file=sys.stderr)
        return 0
    prev = read_scraped("ifixit_parts")
    write_scraped("ifixit_parts", {"source": BASE, "retrieved_at": now_iso(), "pages_crawled": pages,
                                   "device_leaves": leaves, "errors": errors,
                                   "products": sorted(mac_products, key=lambda p: p["productid"])})
    print(f"ifixit: {len(mac_products)} Mac-mapped products from {pages} pages ({leaves} devices), "
          f"{len(errors)} errors (previous run: {len(prev['products']) if prev else 0} products)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
