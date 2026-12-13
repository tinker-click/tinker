#!/usr/bin/env python3
"""Make app icons from the thinking animation (ui/fire.js): one frame of its swirl
of light trails on a rounded tile, blue on white and yellow on dark. The strands
are fire.js's own (same seed, same shapes), drawn with Pillow at one moment.

    python3 scripts/fire-icons.py [out-dir]   (default: docs/brand/fire)

Writes <out-dir>/{white,dark}/icon-<n>.png and an .ico of each. On dark the strands
add light ("lighter", as in fire.js); on white they take light away the same way,
so the swirl reads as ink instead of washing out.
"""
import math
import sys
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
OUT = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "docs/brand/fire"

BIG = 2048           # drawn at this size, then scaled down
FIRE = 0.86          # the swirl's diameter, as a fraction of the tile
WIDTH = 6.0          # stroke widths x this, so the fine trails survive at icon sizes
HAZE = 0.5           # fire.js's haze and glow x these: at full strength they cloud a small tile
GLOW = 0.5
T = 0.6              # the moment drawn, in seconds: the heartbeat's peak

STYLES = {
    # tile, --fire, --fire-2
    "white": ("#FFFFFF", "#2B4DFF", "#4FA8FF"),
    "dark": ("#121212", "#FFB400", "#FFE27A"),
}
SIZES = (16, 24, 32, 48, 64, 128, 256, 512, 1024)


def strands():
    """fire.js's strands: the same Park-Miller sequence from seed 7."""
    seed = 7

    def rnd():
        nonlocal seed
        seed = (seed * 16807) % 2147483647
        return seed / 2147483647

    def between(a, b):
        return a + (b - a) * rnd()

    out = []
    for _ in range(56):
        # dict literals keep fire.js's draw order
        s = {}
        s["r"] = between(0.38, 0.92)
        s["squash"] = between(0.8, 1)
        s["tilt"] = between(0, math.pi)
        s["speed"] = between(0.12, 0.55)
        s["speed"] *= 1 if rnd() < 0.8 else -1
        s["start"] = between(0, math.pi * 2)
        s["span"] = between(1.4, 2.2) * math.pi
        s["amp"] = between(0.02, 0.13)
        s["k"] = 2 + math.floor(rnd() * 3)
        s["phase"] = between(0, math.pi * 2)
        s["drift"] = between(0.2, 0.8)
        s["width"] = between(0.5, 1.5)
        s["mix"] = rnd()
        s["alpha"] = between(0.3, 0.95)
        out.append(s)
    return out


def rgb(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5))


def tinted(mask, color, a):
    """mask (L) coloured `color` at opacity `a`, as RGB to add."""
    return Image.merge("RGB", [mask.point(lambda v, c=c: v * c * a / 255) for c in color])


def fire(base, hot, light):
    """The swirl's light, added onto black. With `light`, the colours are inverted first, so
    inverting the result gives the same swirl taken away from white."""
    if light:
        base, hot = tuple(255 - c for c in base), tuple(255 - c for c in hot)
    half = BIG / 2
    scale = FIRE * BIG / 440  # fire.js draws on a 440px canvas
    pulse = 0.5 + 0.5 * math.sin(T * 2.6)
    acc = Image.new("RGB", (BIG, BIG))
    glow = Image.new("L", (BIG, BIG))

    # the haze under the strands, fire.js's radial gradient from 0.3 to r1 of its canvas's half
    # (the strands reach 0.9 of it): clear, up to `peak` at 0.6 of the way, clear again
    canvas_half = FIRE * half / 0.9
    r0, r1 = 0.3, 0.9 + 0.08 * pulse
    peak = 0.08 + 0.14 * pulse

    def haze(v):  # v / 181: the distance from the centre, 1 at r1 (Pillow's gradient is 181 at its edge)
        f = (v / 181 * r1 - r0) / (r1 - r0)
        if f <= 0 or f >= 1:
            return 0
        return round(255 * HAZE * peak * (f / 0.6 if f < 0.6 else (1 - f) / 0.4))

    grad = Image.radial_gradient("L").resize((round(2 * r1 * canvas_half),) * 2, Image.BILINEAR)
    hz = Image.new("L", (BIG, BIG))
    hz.paste(grad.point(haze), (round(half - grad.width / 2),) * 2)
    acc = ImageChops.add(acc, tinted(hz, base, 1))

    for s in strands():
        cos_t, sin_t = math.cos(s["tilt"]), math.sin(s["tilt"])
        head = s["start"] + s["speed"] * T
        color = tuple(round(b + (h - b) * s["mix"]) for b, h in zip(base, hot))
        chunks, per = 4, 18
        for c in range(chunks):
            pts = []
            for j in range(per + 1):
                f = (c * per + j) / (chunks * per)
                a = head - s["span"] * f
                r = s["r"] * (1 + 0.04 * pulse) * (1 + s["amp"] * math.sin(s["k"] * a + s["phase"] + T * s["drift"]))
                x = math.cos(a) * r * FIRE * half
                y = math.sin(a) * r * s["squash"] * FIRE * half
                pts.append((half + x * cos_t - y * sin_t, half + x * sin_t + y * cos_t))
            fade = 1 - c / chunks
            alpha = min(1, s["alpha"] * fade * fade * (0.8 + 0.2 * pulse))
            width = max(1, round(s["width"] * (0.6 + 0.4 * fade) * (1 + 0.25 * pulse) * scale * WIDTH / 4))
            mask = Image.new("L", (BIG, BIG))
            d = ImageDraw.Draw(mask)
            d.line(pts, fill=255, width=width, joint="curve")
            for px, py in (pts[0], pts[-1]):  # round caps
                d.ellipse((px - width / 2, py - width / 2, px + width / 2, py + width / 2), fill=255)
            acc = ImageChops.add(acc, tinted(mask, color, alpha))
            glow = ImageChops.add(glow, mask.point(lambda v, a=alpha: v * a))

    # fire.js's shadow: each stroke's own blur in the base colour at 0.9
    blur = (4 + 9 * pulse) * scale / 2
    acc = ImageChops.add(acc, tinted(glow.filter(ImageFilter.GaussianBlur(blur)), base, 0.9 * GLOW))
    return ImageChops.invert(acc) if light else acc


def icon(style):
    tile, base, hot = (rgb(h) for h in STYLES[style])
    light = style == "white"
    swirl = fire(base, hot, light)
    if light:
        # taken away from white, then laid on the tile's own colour
        img = ImageChops.multiply(swirl, Image.new("RGB", (BIG, BIG), tile))
    else:
        img = ImageChops.add(swirl, Image.new("RGB", (BIG, BIG), tile))
    shape = Image.new("L", (BIG, BIG))
    ImageDraw.Draw(shape).rounded_rectangle((0, 0, BIG - 1, BIG - 1), radius=round(BIG * 0.22), fill=255)
    img.putalpha(shape)
    return img


def main():
    for style in STYLES:
        big = icon(style)
        out = OUT / style
        out.mkdir(parents=True, exist_ok=True)
        for n in SIZES:
            big.resize((n, n), Image.LANCZOS).save(out / f"icon-{n}.png")
        ico = [big.resize((n, n), Image.LANCZOS) for n in SIZES if n <= 256]
        ico[-1].save(out / "icon.ico", sizes=[im.size for im in ico], append_images=ico[:-1])
        print(f"wrote {out.relative_to(ROOT) if out.is_relative_to(ROOT) else out}")


if __name__ == "__main__":
    main()
