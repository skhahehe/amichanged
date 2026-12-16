"""Schema, join-key, provenance and bounds checks on the built database (builds it first, offline)."""
import importlib.util
import json
import re
import sqlite3
import sys
from pathlib import Path

import pytest

PIPE = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(PIPE / "scrapers"))


def load(name):
    spec = importlib.util.spec_from_file_location(name.replace(".py", ""), PIPE / "scrapers" / name)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


build = load("05_build_db.py")
ifixit = load("03_fetch_ifixit_parts.py")


@pytest.fixture(scope="module")
def db():
    assert build.main() == 0
    con = sqlite3.connect(PIPE / "dist" / "mac_hardware.db")
    yield con
    con.close()


def q(db, sql, *a):
    return db.execute(sql, a).fetchall()


def test_schema(db):
    names = {r[0] for r in q(db, "SELECT name FROM sqlite_master WHERE type IN ('table','view')")}
    assert {"models", "batteries", "parts", "battery_oems", "build_info", "releases", "provenance", "conflicts"} <= names


def test_key_models_present(db):
    have = {r[0] for r in q(db, "SELECT hw_model FROM models")}
    must = {"MacBookPro15,1", "MacBookPro17,1", "MacBookPro18,1", "MacBookPro18,2", "MacBookPro18,3",
            "MacBookPro18,4", "MacBookAir10,1", "Mac14,7", "Mac15,3", "Mac16,1", "Mac17,2", "Mac17,5", "Mac18,1"}
    assert must <= have, must - have
    assert len(have) >= 100
    assert q(db, "SELECT family FROM models WHERE hw_model='Mac17,5'")[0][0] == "MacBook Neo"


def test_arch_values(db):
    for hw, arch in q(db, "SELECT hw_model, arch FROM models"):
        assert arch in {"i386", "x86_64", "arm64"}
        if re.fullmatch(r"Mac\d+,\d+", hw):
            assert arch == "arm64", hw


def test_dates(db):
    for hw, intro, disc in q(db, "SELECT hw_model, intro_ym, disc_ym FROM models WHERE intro_ym IS NOT NULL"):
        assert 200601 <= intro <= 203012 and 1 <= intro % 100 <= 12, hw
        if disc is not None:
            assert disc == 999912 or (intro <= disc and 1 <= disc % 100 <= 12), (hw, intro, disc)


def test_referential_integrity(db):
    assert q(db, "PRAGMA foreign_key_check") == []
    for t in ("batteries", "parts", "releases"):
        assert q(db, f"SELECT COUNT(*) FROM {t} WHERE hw_model NOT IN (SELECT hw_model FROM models)")[0][0] == 0, t
    assert q(db, "SELECT COUNT(*) FROM models")[0][0] == q(db, "SELECT COUNT(*) FROM batteries")[0][0]


def test_battery_bounds(db):
    for hw, mah, wh, v, cells, unit in q(db, "SELECT hw_model, design_mah, design_wh, nominal_v, cells_series, temp_unit FROM batteries"):
        assert mah is None or 1000 <= mah <= 12000, (hw, mah)
        assert wh is None or 20 <= wh <= 110, (hw, wh)
        assert v is None or 7 <= v <= 16, (hw, v)
        assert cells is None or 2 <= cells <= 4, (hw, cells)
        assert unit in {"deciK", "centiK"}
        if mah and wh and v:  # mAh, Wh and V must agree to within 8 %
            assert abs(mah * v / 1000 - wh) / wh < 0.08, (hw, mah, wh, v)


def test_a_number_reuse_is_kept_apart(db):
    """A2338 is both the M1 and M2 13-inch Pro: joining on A-number would merge two machines."""
    hws = {r[0] for r in q(db, "SELECT hw_model FROM models WHERE a_number LIKE '%A2338%'")}
    assert {"MacBookPro17,1", "Mac14,7"} <= hws


def test_every_value_has_one_chosen_source(db):
    cols = [r[1] for r in q(db, "PRAGMA table_info(models)") if r[1] != "hw_model"]
    for row in q(db, "SELECT * FROM models"):
        hw = row[0]
        chosen = {r[0] for r in q(db, "SELECT field FROM provenance WHERE entity='models' AND key=? AND chosen=1", hw)}
        for col, val in zip(cols, row[1:]):
            if val is not None and col not in {"cpu_options"}:  # cpu_options may come from chip_spec
                assert col in chosen, (hw, col)


def test_measured_battery_wins(db):
    probes = json.loads((PIPE / "data" / "scraped" / "probes.json").read_text())["models"]
    for hw, a in probes.items():
        if a["design_mah"]:
            src = q(db, "SELECT source FROM provenance WHERE entity='batteries' AND key=? AND field='design_mah' AND chosen=1", hw)
            assert src == [("measured",)], hw


def test_json_matches_db(db):
    bundle = json.loads((PIPE / "dist" / "mac_hardware.json").read_text())
    assert len(bundle["models"]) == q(db, "SELECT COUNT(*) FROM models")[0][0]
    assert sum(len(m["parts"]) for m in bundle["models"]) == q(db, "SELECT COUNT(*) FROM parts")[0][0]
    app_copy = PIPE.parent / "app" / "src-tauri" / "data" / "mac_hardware.json"
    assert app_copy.read_bytes() == (PIPE / "dist" / "mac_hardware.json").read_bytes()


def test_ifixit_worksin_parsing():
    p = {"productid": 1, "title": "MacBook Pro 15\" Retina (Mid 2018-2019) Battery", "identifiers": ["A1953", "661-10359"],
         "short_description": "Replace a 7336 mAh battery ... 83.6 Watt Hours (Wh). 11.4 Volts (V).",
         "worksin": ['MacBook Pro 15" Touch Bar 2018 A1990 (EMC 3215 MacBookPro15,1) 2.2 GHz',
                     'MacBook Pro 15" Touch Bar 2019 A1990 (EMC 3359 MacBookPro15,3) 2.4 GHz Vega'],
         "url": "/products/x", "facet_tags": {"Item Type": "Batteries"}}
    n = ifixit.normalize(p, "u")
    assert [(f["hw_model"], f["emc"]) for f in n["fits"]] == [("MacBookPro15,1", "3215"), ("MacBookPro15,3", "3359")]
    assert n["battery"] == {"mah": 7336.0, "wh": 83.6, "volts": 11.4}
    assert n["apple_pns"] == ["661-10359"] and n["a_number_codes"] == ["A1953"]


def test_part_categories():
    assert build.part_category('MacBook Pro 15" Battery') == "Battery"
    assert build.part_category('MacBook Pro 15" Battery Daughter Board Cable') is None
    assert build.part_category("Trackpad Cable") == "Trackpad Flex Cable"
    assert build.part_category("MacBook Air Logic Board") == "Logic Board"


def test_override_requires_ref():
    seed = {"oem_codes": {}, "overrides": {"models": {"MacBookPro15,1": {"batteries.nominal_v": {"value": 11.4}}}}}
    _, src = build.load_sources()
    with pytest.raises(ValueError):
        build.build(seed, src)


def test_apple_manual_parts(db):
    manuals = json.loads((PIPE / "data" / "scraped" / "apple_repair_manuals.json").read_text())["manuals"]
    assert manuals and all(m["hw_models"] for m in manuals), "every repair manual must map to a hw_model"
    for m in manuals:
        for hw in m["hw_models"]:
            n = q(db, "SELECT COUNT(*) FROM parts WHERE hw_model=? AND source='apple'", hw)[0][0]
            assert n >= 10, (hw, n)
    for (pn,) in q(db, "SELECT apple_service_pn FROM parts WHERE source='apple'"):
        assert re.fullmatch(r"\d{3}-\d{4,5}(-[A-Z0-9]{1,2})?", pn), pn
