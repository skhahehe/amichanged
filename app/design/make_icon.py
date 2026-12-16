#!/usr/bin/env python3
"""App icon concepts: a cartoon laptop lying upside down (underside up) with a screwdriver in front.

Writes app/design/icon/concepts/<underside>-<colour>.svg and a comparison board (board.html).
No Apple logo or wording: the laptop is unbranded.
Usage: python3 app/design/make_icon.py
"""
import math
from pathlib import Path

OUT = Path(__file__).parent / "icon" / "concepts"

# Laptop underside in local units, projected to a 3/4 view by an affine map.
W, H, R = 600, 420, 36
A, B, C, D = 0.92, -0.23, 0.376, 0.78   # x-axis -> (A, B), y-axis -> (C, D)
TX, TY = 512, 430
# Edge seen from the front: aluminium base, a dark seam, then the closed display lid below it.
BASE, SEAM, LID = 22, 5, 20

PALETTES = {
    "green": dict(tile=("#5BE07D", "#1F9B45", "#0E6B2C"), handle=("#FF8A5C", "#E2421B", "#9E2509")),
    "blue": dict(tile=("#5C9DFF", "#2557E0", "#102C86"), handle=("#FFD35C", "#F5A200", "#A86400")),
    "amber": dict(tile=("#FFD27A", "#F59B1B", "#B85F00"), handle=("#6FB6FF", "#1E6FE0", "#0C3C8F")),
}
UNDERSIDES = {
    "closed": "Panel on, screws showing",
    "lifting": "Panel lifting, battery peeking out",
    "open": "Panel off, battery showing",
}


def mat(a, b, c, d, e, f):
    return f"matrix({a:.4f} {b:.4f} {c:.4f} {d:.4f} {e:.2f} {f:.2f})"


MAIN = mat(A, B, C, D, TX, TY)


def lid_matrix(angle_deg, lift_px=1.0):
    """Panel hinged on the back edge (local y = -H/2), front edge raised by angle_deg."""
    t = math.radians(angle_deg)
    cs, sn = math.cos(t), math.sin(t)
    h0 = -H / 2
    # local y' = h0 + cs*(y - h0); screen y gets an extra -sn*(y - h0)*lift_px
    a, b = A, B
    c, d = C * cs, D * cs - sn * lift_px
    e = TX + C * (h0 - cs * h0)
    f = TY + D * (h0 - cs * h0) + sn * lift_px * h0
    return mat(a, b, c, d, e, f)


def rrect(x, y, w, h, r, **attrs):
    extra = " ".join(f'{k.replace("_", "-")}="{v}"' for k, v in attrs.items())
    return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{r}" {extra}/>'


def defs(p):
    t1, t2, t3 = p["tile"]
    h1, h2, h3 = p["handle"]
    return f"""
  <defs>
    <linearGradient id="tile" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="{t1}"/><stop offset="0.55" stop-color="{t2}"/><stop offset="1" stop-color="{t3}"/>
    </linearGradient>
    <radialGradient id="tileGloss" cx="0.5" cy="0" r="0.75">
      <stop offset="0" stop-color="#fff" stop-opacity="0.45"/><stop offset="1" stop-color="#fff" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="alu" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#FAFBFD"/><stop offset="0.5" stop-color="#D9DEE5"/><stop offset="1" stop-color="#AEB5C0"/>
    </linearGradient>
    <linearGradient id="aluSide" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#8E96A3"/><stop offset="1" stop-color="#5D6470"/>
    </linearGradient>
    <linearGradient id="lidSide" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#6A717C"/><stop offset="1" stop-color="#3E444D"/>
    </linearGradient>
    <linearGradient id="gloss" x1="0" y1="0" x2="0.6" y2="1">
      <stop offset="0" stop-color="#fff" stop-opacity="0.75"/><stop offset="0.45" stop-color="#fff" stop-opacity="0"/>
    </linearGradient>
    <linearGradient id="cell" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#7CD4FF"/><stop offset="0.5" stop-color="#2E8BF0"/><stop offset="1" stop-color="#1655B8"/>
    </linearGradient>
    <linearGradient id="pcb" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#2FA36A"/><stop offset="1" stop-color="#16603C"/>
    </linearGradient>
    <linearGradient id="handle" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="{h1}"/><stop offset="0.5" stop-color="{h2}"/><stop offset="1" stop-color="{h3}"/>
    </linearGradient>
    <linearGradient id="steel" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#F4F6F9"/><stop offset="0.45" stop-color="#B8BFC9"/><stop offset="1" stop-color="#6C7480"/>
    </linearGradient>
    <filter id="soft" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="16"/></filter>
    <filter id="softSmall" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="6"/></filter>
    <clipPath id="tileClip"><rect x="100" y="100" width="824" height="824" rx="185"/></clipPath>
  </defs>"""


def tile():
    return f"""
  <rect x="100" y="118" width="824" height="824" rx="185" fill="#000" opacity="0.28" filter="url(#soft)"/>
  <rect x="100" y="100" width="824" height="824" rx="185" fill="url(#tile)"/>
  <rect x="100" y="100" width="824" height="824" rx="185" fill="url(#tileGloss)"/>
  <rect x="101.5" y="101.5" width="821" height="821" rx="184" fill="none" stroke="#fff" stroke-opacity="0.35" stroke-width="3"/>"""


def slab(matrix, thick, fill, shape, start=0):
    """Fake extrusion: the face shape stacked downward (screen space) from `start` to `start + thick`."""
    copies = "".join(f'<g transform="translate(0 {dy})"><g transform="{matrix}">{shape}</g></g>' for dy in range(start + thick, start, -2))
    return f'<g fill="{fill}">{copies}</g>'


FACE = rrect(-W / 2, -H / 2, W, H, R)


def underside_panel():
    """Aluminium bottom case: feet, vent and screws."""
    feet = "".join(rrect(x - 40, y - 11, 80, 22, 11, fill="#2E323A") for x in (-215, 215) for y in (-165, 165))
    screws = []
    for x, y in [(x, y) for x in (-262, -88, 88, 262) for y in (-190, 190)] + [(-282, 0), (282, 0)]:
        screws.append(
            f'<circle cx="{x}" cy="{y}" r="11" fill="#545B66"/>'
            f'<circle cx="{x}" cy="{y}" r="11" fill="none" stroke="#fff" stroke-opacity="0.6" stroke-width="2"/>'
            f'<path d="M{x-6} {y} h12 M{x} {y-6} v12" stroke="#1E2228" stroke-width="3" stroke-linecap="round"/>'
        )
    return (
        f'{rrect(-W/2, -H/2, W, H, R, fill="url(#alu)")}'
        f'{rrect(-W/2+3, -H/2+3, W-6, H-6, R-3, fill="none", stroke="#fff", stroke_opacity="0.8", stroke_width="4")}'
        f'{rrect(-230, -186, 460, 12, 6, fill="#6E7682")}'
        + feet + "".join(screws)
        + rrect(-W / 2, -H / 2, W, H, R, fill="url(#gloss)", opacity="0.55")
    )


def interior():
    """Open case: logic board and fans at the back, six battery cells at the front."""
    cells = []
    for col, x in enumerate((-250, -82, 86)):
        for row, y in enumerate((-10, 98)):
            cells.append(
                rrect(x, y, 164, 96, 16, fill="url(#cell)", stroke="#0E3F8C", stroke_width="3")
                + rrect(x + 12, y + 8, 140, 22, 11, fill="#fff", opacity="0.45")
                + f'<path d="M{x+130} {y+62} h16 M{x+138} {y+54} v16" stroke="#fff" stroke-width="4" stroke-linecap="round" opacity="0.9"/>'
            )
    fans = "".join(
        f'<circle cx="{x}" cy="-118" r="52" fill="#2B3038" stroke="#8C94A0" stroke-width="5"/>'
        + "".join(
            f'<path d="M{x} -118 q{18*math.cos(math.radians(a))+10*math.cos(math.radians(a+90)):.1f} {18*math.sin(math.radians(a))+10*math.sin(math.radians(a+90)):.1f} {40*math.cos(math.radians(a)):.1f} {40*math.sin(math.radians(a)):.1f}" stroke="#A9B1BC" stroke-width="7" fill="none" stroke-linecap="round"/>'
            for a in range(0, 360, 45)
        )
        + f'<circle cx="{x}" cy="-118" r="12" fill="#C9CFD7"/>'
        for x in (-205, 205)
    )
    chips = (
        rrect(-120, -168, 110, 90, 10, fill="#1C1F24")
        + rrect(-112, -160, 94, 20, 8, fill="#fff", opacity="0.18")
        + rrect(20, -160, 60, 50, 8, fill="#1C1F24")
        + rrect(20, -96, 60, 22, 6, fill="#D8B24A")
    )
    return (
        f'{rrect(-W/2, -H/2, W, H, R, fill="url(#alu)")}'
        f'{rrect(-W/2+16, -H/2+16, W-32, H-32, R-12, fill="#22262D")}'
        f'{rrect(-150, -180, 300, 135, 14, fill="url(#pcb)")}'
        + chips + fans + "".join(cells)
        + rrect(-W / 2, -H / 2, W, H, R, fill="url(#gloss)", opacity="0.35")
    )


def notch():
    """Thumb notch at the front of the seam, the cue that says 'closed laptop'."""
    fx, fy = TX + C * H / 2, TY + D * H / 2 + BASE + SEAM / 2
    ang = math.degrees(math.atan2(B, A))
    return f'<g transform="translate({fx:.1f} {fy:.1f}) rotate({ang:.1f})">{rrect(-55, -9, 110, 18, 9, fill="#0B0D10")}</g>'


def laptop(kind):
    shadow = f'<g transform="translate(18 70)" opacity="0.35" filter="url(#soft)"><g transform="{MAIN}">{rrect(-W/2, -H/2, W, H, R, fill="#000")}</g></g>'
    body = (
        slab(MAIN, LID, "url(#lidSide)", FACE, BASE + SEAM)
        + slab(MAIN, SEAM, "#14171C", FACE, BASE)
        + slab(MAIN, BASE, "url(#aluSide)", FACE)
        + notch()
    )
    edge = f'<g transform="translate(0 2)"><g transform="{MAIN}">{rrect(-W/2, -H/2, W, H, R, fill="#C3C9D2")}</g></g>'
    if kind == "closed":
        return shadow + body + edge + f'<g transform="{MAIN}">{underside_panel()}</g>'
    if kind == "open":
        return shadow + body + edge + f'<g transform="{MAIN}">{interior()}</g>'
    # lifting: interior, then the panel hinged at the back and raised at the front
    lid = lid_matrix(24)
    lid_shadow = f'<g opacity="0.45" filter="url(#softSmall)" transform="translate(0 30)"><g transform="{lid}">{rrect(-W/2, -H/2, W, H, R, fill="#000")}</g></g>'
    lid_body = slab(lid, 14, "url(#aluSide)", FACE)
    return (
        shadow + body + edge
        + f'<g transform="{MAIN}">{interior()}</g>'
        + lid_shadow + lid_body
        + f'<g transform="{lid}">{underside_panel()}</g>'
    )


def screwdriver(kind):
    # Tip on a front screw for the closed case; resting in front otherwise.
    # Tip lands on the front-right screw at local (88, 190); the tool is scaled 1.15.
    ang, length = -35, 404 * 1.15
    tip_x, tip_y = TX + A * 88 + C * 190, TY + B * 88 + D * 190
    x0 = tip_x - length * math.cos(math.radians(ang))
    y0 = tip_y - length * math.sin(math.radians(ang))
    ridges = "".join(rrect(x, -26, 14, 52, 7, fill="#000", opacity="0.18") for x in (40, 78, 116, 154))
    tool = (
        rrect(0, -38, 200, 76, 38, fill="url(#handle)")
        + ridges
        + rrect(14, -32, 170, 20, 10, fill="#fff", opacity="0.45")
        + rrect(192, -20, 34, 40, 8, fill="url(#steel)")
        + rrect(222, -10, 160, 20, 6, fill="url(#steel)")
        + '<path d="M380 -10 L404 -4 L404 4 L380 10 Z" fill="#7B838F"/>'
        + rrect(226, -8, 150, 5, 2.5, fill="#fff", opacity="0.7")
    )
    shadow = f'<g transform="translate({x0+14:.1f} {y0+34:.1f}) rotate({ang}) scale(1.15)" opacity="0.4" filter="url(#softSmall)">{rrect(0, -38, 404, 76, 38, fill="#000")}</g>'
    return shadow + f'<g transform="translate({x0:.1f} {y0:.1f}) rotate({ang}) scale(1.15)">{tool}</g>'


def icon(kind, colour):
    p = PALETTES[colour]
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024">'
        + defs(p)
        + tile()
        + f'<g clip-path="url(#tileClip)">{laptop(kind)}{screwdriver(kind)}</g>'
        + "</svg>\n"
    )


def board(names):
    cells = []
    for kind, label in UNDERSIDES.items():
        for colour in PALETTES:
            n = f"{kind}-{colour}"
            sizes = "".join(f'<img src="{n}.svg" width="{s}" height="{s}" alt="">' for s in (64, 32, 16))
            cells.append(
                f'<figure><img src="{n}.svg" width="256" height="256" alt="{label}, {colour}">'
                f'<div class="small">{sizes}</div><figcaption><b>{n}</b><br>{label} · {colour} tile</figcaption></figure>'
            )
    return f"""<!doctype html><meta charset="utf-8"><title>Am I Changed? icon concepts</title>
<style>
body {{ font: 13px -apple-system, sans-serif; margin: 24px; background: #ececee; color: #1d1d1f; }}
@media (prefers-color-scheme: dark) {{ body {{ background: #1e1e20; color: #f2f2f4; }} }}
h1 {{ font-size: 18px; }} .grid {{ display: grid; grid-template-columns: repeat(3, 280px); gap: 20px; }}
figure {{ margin: 0; }} .small {{ display: flex; gap: 10px; align-items: flex-end; margin: 6px 0; }}
figcaption {{ color: #777; }} figcaption b {{ color: inherit; }}
</style>
<h1>Am I Changed? icon concepts ({len(names)}): rows = underside, columns = tile colour</h1>
<p>Each concept is shown at 256 px, then at Dock/Finder sizes 64, 32 and 16 px.</p>
<div class="grid">{"".join(cells)}</div>
"""


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    names = []
    for kind in UNDERSIDES:
        for colour in PALETTES:
            n = f"{kind}-{colour}"
            (OUT / f"{n}.svg").write_text(icon(kind, colour))
            names.append(n)
    (OUT / "board.html").write_text(board(names))
    print(f"wrote {len(names)} concepts and board.html to {OUT}")


if __name__ == "__main__":
    main()
