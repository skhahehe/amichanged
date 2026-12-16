#!/usr/bin/env python3
"""Apple's own "Identify your MacBook model" pages + each linked Tech Specs page.

This is the highest-authority source: hw_model <-> marketing name, colors, order part numbers,
and official specs (processor/chip, memory, storage, graphics, display, battery Wh, ports).
Output: data/scraped/apple_specs.json
"""
import html
import re
import sys

from _common import FetchError, fetch, now_iso, read_scraped, write_scraped

IDENTIFY_PAGES = {
    "MacBook Pro": "https://support.apple.com/en-us/108052",
    "MacBook Air": "https://support.apple.com/en-us/102869",
    "MacBook": "https://support.apple.com/en-us/103257",
    # MacBook Neo identify page: add its URL here once Apple publishes one (AppleDB covers it meanwhile).
}
HW_RE = re.compile(r"\b(MacBook(?:Pro|Air)?\d+,\d+|Mac\d+,\d+)\b")
SPEC_HEADINGS = {
    "Chip": "chip", "Processor": "cpu", "Memory": "ram", "Storage": "ssd", "Graphics": "gpu",
    "Display": "display", "Battery and Power": "battery", "Charging and Expansion": "ports",
    "Connections and Expansion": "ports", "Ports": "ports", "Expansion": "ports",
}
STOP_HEADINGS = {"Operating Requirements", "Size and Weight", "Keyboard and Trackpad", "Wireless",
                 "Camera", "Audio", "Video Support", "In the Box", "Configure to order",
                 "Operating System", "Environmental Requirements", "Electrical and Operating Requirements",
                 "Accessibility", "Built-in Apps", "Environment", "Touch ID", "Security", "Video Calling",
                 "Microphones", "Speakers", "Configure-to-order options", "Mac and the Environment"}


def to_lines(page, keep_links=False):
    if keep_links:
        page = re.sub(r'<a\b[^>]*href="([^"]+)"[^>]*>(.*?)</a>',
                      lambda m: " ⟦%s|%s⟧ " % (m.group(1), re.sub(r"<[^>]+>", "", m.group(2)).strip()),
                      page, flags=re.S)
    page = re.sub(r"<(script|style)\b.*?</\1>", "", page, flags=re.S)
    text = html.unescape(re.sub(r"<[^>]+>", "\n", page)).replace("\xa0", " ")
    return [re.sub(r"\s+", " ", l).strip() for l in text.split("\n") if l.strip()]


def field_value(lines, i, label):
    after = lines[i].split(":", 1)[1].strip() if ":" in lines[i] else ""
    return after or (lines[i + 1] if i + 1 < len(lines) else "")


def parse_identify(page, family, url):
    lines = to_lines(page, keep_links=True)
    idx = [i for i, l in enumerate(lines) if l.startswith("Model Identifier")]
    out = []
    for n, i in enumerate(idx):
        end = idx[n + 1] if n + 1 < len(idx) else len(lines)
        start = idx[n - 1] if n else 0
        name = next((lines[j] for j in range(i - 1, start, -1)
                     if lines[j].startswith(("MacBook", "Mac ")) and "⟦" not in lines[j]
                     and not lines[j].startswith(("Tech Specs", "User Guide", "Quick Start"))), None)
        rec = {"family": family, "marketing_name": name, "identify_url": url,
               "hw_models": HW_RE.findall(field_value(lines, i, "Model Identifier")),
               "colors": None, "order_numbers": None, "spec_url": None}
        for j in range(start + 1, end):
            if lines[j].startswith("Colors") and j < i:
                rec["colors"] = field_value(lines, j, "Colors")
            if lines[j].startswith("Part Numbers") and j > i:
                rec["order_numbers"] = field_value(lines, j, "Part Numbers")
        for j in range(i, end):
            for href, text in re.findall(r"⟦([^|]+)\|([^⟧]*)⟧", lines[j]):
                if rec["spec_url"] is None and re.search(r"(support\.apple\.com/|^/)(en-us/\d+|kb/SP\d+|\w\w-\w\w/\d+)", href) \
                        and not text.startswith(("User Guide", "Quick Start")) and "PDF" not in text:
                    rec["spec_url"] = href if href.startswith("http") else "https://support.apple.com" + href
        if rec["hw_models"]:
            out.append(rec)
    return out


def parse_spec(page):
    lines = to_lines(page)
    specs, cur = {}, None
    for l in lines:
        if l in SPEC_HEADINGS:
            cur = SPEC_HEADINGS[l]
            continue
        if l in STOP_HEADINGS:
            cur = None
            continue
        if cur and len(specs.get(cur, "")) < 1200 and not re.fullmatch(r"\d{1,2}", l):  # skip footnote markers
            specs[cur] = (specs[cur] + " / " + l) if cur in specs else l
    # Battery section only: footnotes elsewhere quote other models' ratings and the 100 Wh airline limit
    wh = sorted({float(x) for x in re.findall(r"(\d+(?:\.\d+)?)[-\u2010\u2011 ]watt[-\u2010\u2011 ]hour",
                                              specs.get("battery", ""), re.I)})
    # "Actual rating of 69.6 watt-hours (14-inch model) or 99.6 ..." refines a rounded "70-watt-hour"
    actual = [float(x) for x in re.findall(r"(\d+\.\d+)[-\u2010\u2011 ]watt[-\u2010\u2011 ]hours?",
                                           " ".join(l for l in lines if "ctual rating" in l), re.I)]
    wh = sorted({next((a for a in actual if abs(a - w) < 1.0), w) for w in wh})
    title = next((l for l in lines if l.startswith(("MacBook", "Mac ")) and len(l) < 90), None)
    return specs, wh, title


def main():
    prev = read_scraped("apple_specs") or {"models": []}
    models, errors = [], []
    for family, url in IDENTIFY_PAGES.items():
        try:
            models += parse_identify(fetch(url, "apple"), family, url)
        except FetchError as e:
            errors.append(str(e))
    if not models:
        print("Apple unreachable; keeping previous apple_specs.json", errors, file=sys.stderr)
        return 0
    for m in models:
        if not m["spec_url"]:
            continue
        try:
            specs, wh, title = parse_spec(fetch(m["spec_url"], "apple"))
            m.update(specs=specs, battery_wh=wh, spec_title=title)
        except FetchError as e:
            errors.append(str(e))
    write_scraped("apple_specs", {"source": "support.apple.com", "retrieved_at": now_iso(),
                                  "errors": errors, "models": models})
    print(f"apple: {len(models)} releases, {sum(1 for m in models if m.get('specs'))} with specs, "
          f"{len(errors)} errors (previous run had {len(prev['models'])})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
