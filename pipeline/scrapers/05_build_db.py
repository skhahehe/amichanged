#!/usr/bin/env python3
"""Merge every source into dist/mac_hardware.db + dist/mac_hardware.json (+ copy into the app).

Honesty rules:
  * Every candidate value from every source is stored in `provenance`; the chosen one has chosen=1.
  * Single-valued fields are chosen by source priority (PRIORITY). Disagreements stay visible in
    the `conflicts` view instead of being silently dropped.
  * Multi-valued fields (A-numbers, EMC numbers) are unions across sources.
  * Nothing is guessed: if no source has a value, the column is NULL.
  * Always keyed on hw_model, never on A-number (A2338 / A2442 span several hw_models).
Works offline: reads only data/seed_macs.json, data/scraped/*.json and contrib/ aggregates.
"""
import json
import re
import shutil
import sqlite3
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from _common import APP_DATA, DIST, PIPELINE, now_iso, read_scraped  # noqa: E402

SCHEMA_VERSION = 1
PRIORITY = ["manual", "measured", "apple", "appledb", "ifixit", "opencore", "everymac", "derived", "assumption"]
MULTI = {("models", "a_number"), ("models", "emc_number"), ("models", "board_id")}
ARCH = {"x86": "i386", "x86-64": "x86_64", "arm64e": "arm64", "arm64": "arm64"}
PART_CATEGORIES = [  # (title regex, category) checked in order; first hit wins
    (r"battery (?:daughter|board|cable|connector|indicator|management)|adhesive|screw|strip|cowling|bumper|foam|shield", None),
    (r"upper case|top case|keyboard(?! cable)", "Top Case / Keyboard"),
    (r"\bbattery\b", "Battery"),
    (r"display assembly|^display\b|\bscreen\b|\blcd\b", "Display Assembly"),
    (r"logic board", "Logic Board"),
    (r"trackpad (?:flex )?cable", "Trackpad Flex Cable"),
    (r"trackpad", "Trackpad"),
    (r"touch id", "Touch ID Sensor"),
    (r"speaker", "Speakers"),
    (r"\bfans?\b", "Cooling Fans"),
    (r"i/o board|usb-c board|magsafe.*board|dc-?in board|usb board", "USB-C / MagSafe I/O Board"),
    (r"lower case|bottom case", "Bottom Case"),
]
COLORS = ["Space Gray", "Space Grey", "Space Black", "Silver", "Midnight", "Starlight", "Gold", "Rose Gold",
          "Sky Blue", "Blush", "Citrus", "Indigo", "Black", "White"]

SCHEMA = """
CREATE TABLE models (
    hw_model TEXT PRIMARY KEY, a_number TEXT, emc_number TEXT, board_id TEXT, logic_board_num TEXT,
    family TEXT NOT NULL, marketing_name TEXT NOT NULL, arch TEXT NOT NULL, chip_family TEXT,
    cpu_options TEXT, gpu_options TEXT, ram_specs TEXT, ssd_specs TEXT, display_specs TEXT, ports_io TEXT,
    intro_ym INTEGER, disc_ym INTEGER, serial_model_codes TEXT
);
CREATE TABLE batteries (
    hw_model TEXT PRIMARY KEY REFERENCES models(hw_model), battery_part TEXT, apple_service_pn TEXT,
    design_mah INTEGER,            -- NULL until a measured probe or a parts listing states it
    mah_tolerance INTEGER DEFAULT 45, design_wh REAL, nominal_v REAL, cells_series INTEGER,
    gauge_ic TEXT, temp_unit TEXT NOT NULL
);
CREATE TABLE parts (
    id INTEGER PRIMARY KEY AUTOINCREMENT, hw_model TEXT NOT NULL REFERENCES models(hw_model),
    category TEXT NOT NULL, part_name TEXT NOT NULL, apple_service_pn TEXT, part_code TEXT,
    color_variant TEXT, notes TEXT, source TEXT NOT NULL, source_url TEXT,
    UNIQUE(hw_model, category, part_name, color_variant)
);
CREATE TABLE battery_oems (
    id INTEGER PRIMARY KEY AUTOINCREMENT, hw_model TEXT NOT NULL, oem_code TEXT NOT NULL,
    oem_name TEXT NOT NULL, serial_prefix TEXT NOT NULL,
    samples INTEGER NOT NULL,            -- real Macs this pair was measured on
    verified_genuine INTEGER NOT NULL,   -- 1 if any sample's owner reported original/Apple-replaced
    UNIQUE(hw_model, oem_code, serial_prefix)
);
CREATE TABLE releases (
    hw_model TEXT NOT NULL REFERENCES models(hw_model), marketing_name TEXT NOT NULL, a_numbers TEXT,
    released TEXT, discontinued TEXT, colors TEXT, order_numbers TEXT, source TEXT NOT NULL, source_url TEXT
);
CREATE TABLE provenance (
    entity TEXT NOT NULL, key TEXT NOT NULL, field TEXT NOT NULL, value TEXT NOT NULL,
    source TEXT NOT NULL, ref TEXT, chosen INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE build_info (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE VIEW conflicts AS
    SELECT entity, key, field, COUNT(DISTINCT value) AS n_values,
           GROUP_CONCAT(source || '=' || value, ' | ') AS candidates
    FROM provenance
    WHERE NOT (entity = 'models' AND field IN ('a_number', 'emc_number', 'board_id'))  -- MULTI: unions by design
      AND field NOT LIKE '%\\_rejected' ESCAPE '\\'                                   -- audit notes, not values
    GROUP BY entity, key, field HAVING COUNT(DISTINCT value) > 1;
CREATE INDEX idx_parts_hw ON parts(hw_model);
CREATE INDEX idx_prov_key ON provenance(entity, key);
"""


class Claims:
    def __init__(self):
        self.rows = []  # (entity, key, field, value, source, ref)

    def add(self, entity, key, field, value, source, ref=None):
        if value is None or value == "" or value == []:
            return
        self.rows.append((entity, key, field, value, source, ref))

    def resolve(self):
        """-> {(entity, key): {field: (value, source)}}, plus list of provenance rows with chosen flag."""
        grouped = defaultdict(list)
        for r in self.rows:
            grouped[(r[0], r[1], r[2])].append(r)
        chosen, prov = defaultdict(dict), []
        for (entity, key, field), rs in grouped.items():
            if (entity, field) in MULTI:
                vals = sorted({v.strip() for r in rs for v in str(r[3]).split(",") if v.strip()})
                chosen[(entity, key)][field] = (", ".join(vals), "+".join(sorted({r[4] for r in rs})))
                prov += [(*r[:3], str(r[3]), r[4], r[5], 1) for r in rs]
                continue
            best_rank = min(PRIORITY.index(r[4]) for r in rs)
            top = [r for r in rs if PRIORITY.index(r[4]) == best_rank]
            # within the winning source, take the most frequent value (e.g. several parts listings)
            value = Counter(str(r[3]) for r in top).most_common(1)[0][0]
            win = next(r for r in top if str(r[3]) == value)
            chosen[(entity, key)][field] = (win[3], win[4])
            prov += [(*r[:3], str(r[3]), r[4], r[5], int(r is win)) for r in rs]
        return chosen, prov


def ym(date):
    m = re.match(r"(\d{4})-(\d{2})", date or "")
    return int(m.group(1)) * 100 + int(m.group(2)) if m else None


def part_category(title):
    t = title.lower()
    for pat, cat in PART_CATEGORIES:
        if re.search(pat, t):
            return cat
    return None


def load_sources():
    seed = json.loads((PIPELINE / "data" / "seed_macs.json").read_text())
    src = {n: read_scraped(n) for n in ("apple_specs", "apple_repair_manuals", "appledb", "opencore", "ifixit_parts", "everymac", "probes")}
    return seed, src


def build(seed, src):
    c = Claims()
    releases = []
    apple = (src["apple_specs"] or {}).get("models", [])
    appledb = (src["appledb"] or {}).get("releases", [])
    known = {hw for r in apple for hw in r["hw_models"]} | {hw for r in appledb for hw in r["hw_models"]}

    # --- AppleDB: identity, A-numbers, boards, dates
    dates = defaultdict(lambda: {"released": [], "discontinued": [], "active": False})
    names_appledb = defaultdict(list)
    for r in appledb:
        ref = f"https://appledb.dev/device/{r['key']}"
        for hw in r["hw_models"]:
            M = ("models", hw)
            c.add(*M, "family", r["family"], "appledb", ref)
            c.add(*M, "arch", ARCH.get(r.get("arch")) or ("arm64" if str(r.get("arch")).startswith("arm64") else None),
                  "appledb", ref)  # also covers variants like "arm64e.x1" (M6)
            c.add(*M, "a_number", ", ".join(r["a_numbers"]), "appledb", ref)
            c.add(*M, "board_id", r.get("board_id") or r.get("board_config"), "appledb", ref)
            c.add(*M, "chip_family", r.get("soc"), "appledb", ref)
            names_appledb[hw].append(r["marketing_name"])
            d = dates[hw]
            d["released"] += [x for x in r["released"] if x]
            d["discontinued"] += [x for x in r["discontinued"] if x]
            if r["released"] and len(r["discontinued"]) < len(r["released"]):
                d["active"] = True
            releases.append((hw, r["marketing_name"], ", ".join(r["a_numbers"]), ", ".join(r["released"]),
                             ", ".join(r["discontinued"]), ", ".join(r["colors"]), None, "appledb", ref))
    for hw, ns in names_appledb.items():
        c.add("models", hw, "marketing_name_appledb", " / ".join(dict.fromkeys(ns)), "appledb")
    for hw, d in dates.items():
        if d["released"]:
            c.add("models", hw, "intro_ym", min(ym(x) for x in d["released"]), "appledb")
        if d["active"]:
            c.add("models", hw, "disc_ym", 999912, "appledb", "no discontinued date for a release")
        elif d["discontinued"]:
            c.add("models", hw, "disc_ym", max(ym(x) for x in d["discontinued"]), "appledb")

    # --- Apple: names + official specs (a hw_model can span releases, e.g. MacBookPro15,1 = 2018 and 2019)
    per_hw, apple_wh = defaultdict(list), {}
    for r in apple:
        for hw in r["hw_models"]:
            per_hw[hw].append(r)
            releases.append((hw, r["marketing_name"], None, None, None, r.get("colors"), r.get("order_numbers"),
                             "apple", r.get("spec_url") or r["identify_url"]))
    for hw, rs in per_hw.items():
        M, ref = ("models", hw), rs[0].get("spec_url") or rs[0]["identify_url"]
        c.add(*M, "family", rs[0]["family"], "apple", ref)
        c.add(*M, "marketing_name", " / ".join(dict.fromkeys(r["marketing_name"] for r in rs if r["marketing_name"])), "apple", ref)
        for field, key in [("cpu_options", "cpu"), ("gpu_options", "gpu"), ("ram_specs", "ram"), ("ssd_specs", "ssd"),
                           ("display_specs", "display"), ("ports_io", "ports"), ("chip_spec", "chip")]:
            texts = [(r["marketing_name"], r.get("specs", {}).get(key)) for r in rs if r.get("specs", {}).get(key)]
            if len({t for _, t in texts}) == 1:
                c.add(*M, field, texts[0][1], "apple", ref)
            elif texts:
                c.add(*M, field, " || ".join(f"[{n}] {t}" for n, t in texts), "apple", ref)
        whs = sorted({w for r in rs for w in (r.get("battery_wh") or [])})
        if len(whs) == 1:
            c.add("batteries", hw, "design_wh", whs[0], "apple", ref)
            apple_wh[hw] = whs[0]
        elif whs:  # page lists several batteries (e.g. per chip option): ambiguous for this hw_model
            c.add("batteries", hw, "design_wh_candidates", ", ".join(map(str, whs)), "apple", ref)

    # --- Apple Self Service Repair manuals: official orderable parts
    parts = []
    for man in (src["apple_repair_manuals"] or {}).get("manuals", []):
        for item in man["parts"]:
            cat = part_category(item["name"]) or "Other"
            for n in item["numbers"]:
                q = n["qualifier"] or ""
                color = next((col for col in COLORS if re.search(r"\b%s\b" % col, q, re.I)), None)
                rest = re.sub(r"\b%s\b,?\s*" % color, "", q, flags=re.I).strip(" ,") if color else q
                name = f"{item['name']} ({rest})" if rest else item["name"]
                for hw in man["hw_models"]:
                    known.add(hw)
                    parts.append((hw, cat, name, n["pn"], None, color or "All",
                                  f"Apple Self Service Repair manual {man['manual_id'] or man['docid']}", "apple",
                                  man["parts_url"] or man["url"]))
            if item["name"].strip().lower() == "battery":
                for hw in man["hw_models"]:
                    c.add("batteries", hw, "apple_service_pn", ", ".join(n["pn"] for n in item["numbers"]), "apple",
                          man["parts_url"])

    # --- OpenCore: Intel reference CPU + serial model codes
    for hw, o in ((src["opencore"] or {}).get("models", {})).items():
        known.add(hw)
        c.add("models", hw, "chip_family", o.get("reference_cpu") and f"Intel ({o['reference_cpu']})", "opencore")
        c.add("models", hw, "serial_model_codes", ", ".join(o.get("model_codes", [])), "opencore")

    # --- EveryMac (hand-saved pages)
    for r in (src["everymac"] or {}).get("models", []):
        for hw in r["hw_models"]:
            c.add("models", hw, "a_number", ", ".join(r["a_numbers"]), "everymac", r["origin"])
            c.add("models", hw, "emc_number", ", ".join(r["emc"]), "everymac", r["origin"])
            c.add("models", hw, "intro_ym", r.get("intro_ym"), "everymac", r["origin"])
            c.add("models", hw, "disc_ym", r.get("disc_ym"), "everymac", r["origin"])

    # --- iFixit: parts, EMC numbers, battery electrical ratings
    for p in (src["ifixit_parts"] or {}).get("products", []):
        cat = part_category(p["title"])
        if cat is None and re.search(PART_CATEGORIES[0][0], p["title"].lower()):
            cat = p["item_types"][0] if p["item_types"] else "Other"
        cat = cat or (p["item_types"][0] if p["item_types"] else "Other")
        pns = [x for x in p["apple_pns"] if x.startswith(("661-", "923-"))]
        codes = p["a_number_codes"] + [x for x in p["apple_pns"] if not x.startswith(("661-", "923-"))]
        color = next((col for col in COLORS if col.lower() in p["title"].lower()), "All")
        for hw in sorted({f["hw_model"] for f in p["fits"]}):
            known.add(hw)
            b, note = p["battery"], (p["description"] or "")[:400] or None
            # iFixit often lists one battery as fitting several generations; if its own Wh disagrees with
            # Apple's spec for this hw_model, it is not this model's battery: keep the listing, use none of its ratings.
            wrong_pack = cat == "Battery" and b["wh"] and hw in apple_wh and abs(b["wh"] - apple_wh[hw]) / apple_wh[hw] > 0.03
            if wrong_pack:
                note = f"[Rated {b['wh']} Wh, but Apple specifies {apple_wh[hw]} Wh for this model: another generation's pack, or a replacement rated differently from Apple's original] " + (note or "")
                c.add("batteries", hw, "ifixit_battery_rejected", f"{p['title']} ({b['wh']} Wh vs Apple {apple_wh[hw]} Wh)",
                      "ifixit", p["url"])
            parts.append((hw, cat, p["title"], ", ".join(pns) or None, ", ".join(codes) or None, color,
                          note, "ifixit", p["url"]))
            if cat == "Battery" and not wrong_pack:
                # a listing whose own mAh x V contradicts its own Wh has a bad mAh figure (seen on the 13" 2016-17 pack)
                if b["mah"] and b["volts"] and b["wh"] and abs(b["mah"] * b["volts"] / 1000 - b["wh"]) / b["wh"] > 0.03:
                    c.add("batteries", hw, "ifixit_mah_rejected",
                          f"{int(b['mah'])} mAh x {b['volts']} V = {b['mah'] * b['volts'] / 1000:.1f} Wh, listing says {b['wh']} Wh",
                          "ifixit", p["url"])
                else:
                    c.add("batteries", hw, "design_mah", int(b["mah"]) if b["mah"] else None, "ifixit", p["url"])
                c.add("batteries", hw, "design_wh", b["wh"], "ifixit", p["url"])
                c.add("batteries", hw, "nominal_v", b["volts"], "ifixit", p["url"])
                c.add("batteries", hw, "battery_part", ", ".join(p["a_number_codes"]) or None, "ifixit", p["url"])
                c.add("batteries", hw, "apple_service_pn", ", ".join(pns) or None, "ifixit", p["url"])
            if cat == "Logic Board":
                c.add("models", hw, "logic_board_num", ", ".join(x for x in p["apple_pns"] if x.startswith("820-")) or None,
                      "ifixit", p["url"])
        for f in p["fits"]:
            c.add("models", f["hw_model"], "a_number", f["a_number"], "ifixit", p["url"])
            c.add("models", f["hw_model"], "emc_number", f["emc"], "ifixit", p["url"])

    # --- Real-Mac probes (measured)
    oems = []
    oem_names = {k: v for k, v in seed.get("oem_codes", {}).items() if not k.startswith("_")}
    for hw, a in ((src["probes"] or {}).get("models", {})).items():
        known.add(hw)
        ref = f"{a['samples']} contrib sample(s)"
        if a["design_mah"]:
            c.add("batteries", hw, "design_mah", int(Counter(a["design_mah"]).most_common(1)[0][0]), "measured", ref)
        if a["gauge_ic"]:
            c.add("batteries", hw, "gauge_ic", Counter(a["gauge_ic"]).most_common(1)[0][0], "measured", ref)
        pairs = defaultdict(lambda: [0, 0])
        for k, n in a["oems"].items():
            code, prefix, history = k.split("|")
            pairs[(code, prefix)][0] += n
            pairs[(code, prefix)][1] |= history in ("original", "apple")
        for (code, prefix), (n, genuine) in pairs.items():
            oems.append((hw, code, oem_names.get(code, "Unknown (code not in seed oem_codes)"), prefix, n, int(genuine)))

    # --- Manual overrides (highest priority, must cite a ref)
    for hw, fields in seed.get("overrides", {}).get("models", {}).items():
        for tf, o in fields.items():
            if not o.get("ref"):
                raise ValueError(f"seed override {hw}.{tf} has no ref")
            table, field = tf.split(".", 1)
            c.add(table, hw, field, o["value"], "manual", o["ref"])

    # --- Derived / assumed fields (always marked as such in provenance)
    chosen, _ = c.resolve()
    for hw in known:
        b = chosen.get(("batteries", hw), {})
        if "nominal_v" in b:
            c.add("batteries", hw, "cells_series", round(float(b["nominal_v"][0]) / 3.8), "derived", "nominal_v / 3.8 V per Li-ion cell")
        arch = chosen.get(("models", hw), {}).get("arch", (None,))[0]
        if arch:
            c.add("batteries", hw, "temp_unit", "centiK" if arch == "arm64" else "deciK", "assumption",
                  "arch rule from project spec; unverified - see contrib temperature_raw")
        if not chosen.get(("models", hw), {}).get("marketing_name") and chosen.get(("models", hw), {}).get("marketing_name_appledb"):
            c.add("models", hw, "marketing_name", chosen[("models", hw)]["marketing_name_appledb"][0], "appledb")
        if not arch and re.fullmatch(r"Mac\d+,\d+", hw):
            c.add("models", hw, "arch", "arm64", "derived", "every Mac<N>,<N> laptop identifier is Apple Silicon")
            c.add("batteries", hw, "temp_unit", "centiK", "assumption", "arch rule from project spec; unverified - see contrib temperature_raw")
        if not chosen.get(("models", hw), {}).get("family"):
            fam = "MacBook Pro" if hw.startswith("MacBookPro") else "MacBook Air" if hw.startswith("MacBookAir") \
                else "MacBook" if hw.startswith("MacBook") else None
            c.add("models", hw, "family", fam, "derived", "from hw_model prefix")
    return c, releases, parts, oems


def write_db(path, c, releases, parts, oems, src):
    chosen, prov = c.resolve()
    path.unlink(missing_ok=True)
    db = sqlite3.connect(path)
    db.executescript(SCHEMA)
    model_cols = ["hw_model", "a_number", "emc_number", "board_id", "logic_board_num", "family", "marketing_name",
                  "arch", "chip_family", "cpu_options", "gpu_options", "ram_specs", "ssd_specs", "display_specs",
                  "ports_io", "intro_ym", "disc_ym", "serial_model_codes"]
    skipped = []
    models = sorted(k for (e, k) in chosen if e == "models")
    for hw in models:
        f = {k: v[0] for k, v in chosen[("models", hw)].items()}
        if "cpu_options" not in f and "chip_spec" in f:
            f["cpu_options"] = f["chip_spec"]  # Apple Silicon pages put CPU+GPU under "Chip"
        if not all(f.get(k) for k in ("family", "marketing_name", "arch")):
            skipped.append(hw)
            continue
        db.execute(f"INSERT INTO models VALUES ({','.join('?' * len(model_cols))})",
                   [hw] + [f.get(k) for k in model_cols[1:]])
    present = {r[0] for r in db.execute("SELECT hw_model FROM models")}
    bat_cols = ["battery_part", "apple_service_pn", "design_mah", "design_wh", "nominal_v", "cells_series", "gauge_ic", "temp_unit"]
    for hw in sorted(present):
        b = {k: v[0] for k, v in chosen.get(("batteries", hw), {}).items()}
        db.execute("INSERT INTO batteries (hw_model, mah_tolerance, " + ",".join(bat_cols) + ") VALUES (?,45," +
                   ",".join("?" * len(bat_cols)) + ")", [hw] + [b.get(k) for k in bat_cols])
    db.executemany("INSERT OR IGNORE INTO parts (hw_model,category,part_name,apple_service_pn,part_code,color_variant,notes,source,source_url)"
                   " VALUES (?,?,?,?,?,?,?,?,?)", [p for p in parts if p[0] in present])
    db.executemany("INSERT OR IGNORE INTO battery_oems (hw_model,oem_code,oem_name,serial_prefix,samples,verified_genuine)"
                   " VALUES (?,?,?,?,?,?)", oems)
    db.executemany("INSERT INTO releases VALUES (?,?,?,?,?,?,?,?,?)", [r for r in releases if r[0] in present])
    db.executemany("INSERT INTO provenance VALUES (?,?,?,?,?,?,?)", prov)
    info = {"schema_version": SCHEMA_VERSION, "built_at": now_iso(), "source_priority": " > ".join(PRIORITY),
            "skipped_hw_models": ", ".join(skipped) or "none"}
    for n, s in src.items():
        info[f"source.{n}.retrieved_at"] = (s or {}).get("retrieved_at", "missing")
    for t in ("models", "batteries", "parts", "battery_oems", "releases", "provenance"):
        info[f"count.{t}"] = db.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0]
    info["count.conflicts"] = db.execute("SELECT COUNT(*) FROM conflicts").fetchone()[0]
    db.executemany("INSERT INTO build_info VALUES (?,?)", [(k, str(v)) for k, v in info.items()])
    db.commit()
    return db, info


def export_json(db, seed):
    db.row_factory = sqlite3.Row
    rows = lambda q, *a: [dict(r) for r in db.execute(q, a)]
    sources = defaultdict(dict)
    for r in db.execute("SELECT entity, key, field, source FROM provenance WHERE chosen=1"):
        sources[r["key"]][f"{r['entity']}.{r['field']}"] = r["source"]
    models = []
    for m in rows("SELECT * FROM models ORDER BY intro_ym, hw_model"):
        hw = m["hw_model"]
        m["battery"] = rows("SELECT * FROM batteries WHERE hw_model=?", hw)[0]
        m["parts"] = rows("SELECT category, part_name, apple_service_pn, part_code, color_variant, notes, source_url "
                          "FROM parts WHERE hw_model=? ORDER BY category, part_name", hw)
        m["oems"] = rows("SELECT oem_code, oem_name, serial_prefix, samples, verified_genuine FROM battery_oems WHERE hw_model IN (?, '*')", hw)
        m["releases"] = rows("SELECT marketing_name, a_numbers, released, discontinued, colors, order_numbers, source, source_url "
                             "FROM releases WHERE hw_model=?", hw)
        m["sources"] = sources[hw]
        models.append(m)
    return {"build_info": {r["key"]: r["value"] for r in db.execute("SELECT * FROM build_info")},
            "oem_codes": {k: v for k, v in seed.get("oem_codes", {}).items() if not k.startswith("_")},
            "models": models}


def main():
    seed, src = load_sources()
    missing = [n for n in ("apple_specs", "appledb") if not src[n]]
    if missing:
        sys.exit(f"missing core sources {missing}: run scrapers 00-02 once online (outputs are committed afterwards)")
    c, releases, parts, oems = build(seed, src)
    DIST.mkdir(exist_ok=True)
    db, info = write_db(DIST / "mac_hardware.db", c, releases, parts, oems, src)
    bundle = export_json(db, seed)
    out = DIST / "mac_hardware.json"
    out.write_text(json.dumps(bundle, ensure_ascii=False, separators=(",", ":")))
    APP_DATA.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(out, APP_DATA / "mac_hardware.json")
    print("built:", {k: v for k, v in info.items() if k.startswith("count.") or k == "skipped_hw_models"})
    print(f"json: {out.stat().st_size // 1024} KB -> copied to {APP_DATA.relative_to(PIPELINE.parent)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
