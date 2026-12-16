"""Shared helpers: cached + throttled HTTP, paths, JSON I/O.

Every scraper writes its parsed result to pipeline/data/scraped/<name>.json (committed to git),
so 05_build_db.py works offline. Raw responses go to pipeline/raw_cache/ (gitignored, large).
"""
import gzip
import hashlib
import json
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

PIPELINE = Path(__file__).resolve().parent.parent
RAW_CACHE = PIPELINE / "raw_cache"
SCRAPED = PIPELINE / "data" / "scraped"
CONTRIB = PIPELINE / "contrib"
DIST = PIPELINE / "dist"
APP_DATA = PIPELINE.parent / "app" / "src-tauri" / "data"

UA = ("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15 "
      "(KHTML, like Gecko) Version/17.0 Safari/605.1.15")
DELAY_S = 1.5
_last_request = 0.0


class FetchError(Exception):
    pass


def now_iso():
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat()


def fetch(url, subdir, retries=3, refresh=False):
    """Return response text for url, from raw_cache/<subdir>/ when present.

    Throttled to one request per DELAY_S, retried with backoff. Raises FetchError on final failure
    (callers decide whether that is fatal). HTTP 401/403/404 are not retried: they will not change.
    """
    global _last_request
    key = hashlib.sha1(url.encode()).hexdigest()[:16]
    path = RAW_CACHE / subdir / f"{key}.gz"
    if path.exists() and not refresh:
        return gzip.decompress(path.read_bytes()).decode("utf-8", "replace")
    last_err = None
    for attempt in range(retries):
        wait = DELAY_S - (time.monotonic() - _last_request)
        if wait > 0:
            time.sleep(wait)
        _last_request = time.monotonic()
        try:
            req = urllib.request.Request(url, headers={"User-Agent": UA, "Accept-Language": "en-US,en"})
            with urllib.request.urlopen(req, timeout=40) as r:
                body = r.read()
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(gzip.compress(body))
            (path.parent / "index.tsv").open("a").write(f"{key}\t{now_iso()}\t{url}\n")
            return body.decode("utf-8", "replace")
        except urllib.error.HTTPError as e:
            last_err = e
            if e.code in (401, 403, 404, 410):
                break
        except (urllib.error.URLError, TimeoutError, ConnectionError) as e:
            last_err = e
        time.sleep(2 ** attempt)
    raise FetchError(f"{url}: {last_err}")


def write_scraped(name, payload):
    SCRAPED.mkdir(parents=True, exist_ok=True)
    out = SCRAPED / f"{name}.json"
    out.write_text(json.dumps(payload, indent=1, ensure_ascii=False, sort_keys=True) + "\n")
    print(f"wrote {out.relative_to(PIPELINE)}")
    return out


def read_scraped(name):
    p = SCRAPED / f"{name}.json"
    return json.loads(p.read_text()) if p.exists() else None
