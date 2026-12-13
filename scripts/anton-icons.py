#!/usr/bin/env python3
"""Make app icons from the tinker.click font: "Tk" in Anton on a rounded tile,
drawn as playfully as the old corner badge (docs/brand/click/badge/corner-f-*):
the T leans and tips, a smaller k tucks under its arm, and a sparkle flies off the
T's tip. A white set (ink T, blue k) and a dark one (cream T, light-blue k); the
sparkle is the orange of the logo mark's tail in both.

    python3 scripts/anton-icons.py ui/fonts/Anton-Regular.ttf [out-dir]

Writes <out-dir>/{white,dark}/icon-<n>.png and an .ico of each; the default out-dir is
docs/brand/anton.
"""
import math
import sys
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT = Path(sys.argv[2]) if len(sys.argv) > 2 else ROOT / "docs/brand/anton"

BIG = 2048
FILL = 0.70          # the letters' longer side, as a fraction of the tile
LEAN = 0.10          # the T's italic shear
TIP = -7             # and its tilt, in degrees (negative: clockwise, its right arm dips)
K = 0.64             # the k's size against the T's
SIZES = (16, 24, 32, 48, 64, 128, 256, 512, 1024)

STYLES = {
    # tile, T, k, sparkle
    "white": ("#FFFFFF", "#121212", "#2B4DFF", "#FF5F00"),
    "dark": ("#121212", "#EEE9E2", "#7590FF", "#FF7A2E"),
}


def letter(font, ch, color):
    """`ch` on its own transparent layer, with its ink box."""
    layer = Image.new("RGBA", (BIG, BIG), (0, 0, 0, 0))
    ImageDraw.Draw(layer).text((BIG / 4, BIG / 4), ch, font=font, fill=color)
    return layer


def lean(layer):
    """Shear the layer into an italic, then tip it, about its centre."""
    c = BIG / 2
    sheared = layer.transform(layer.size, Image.AFFINE, (1, LEAN, -LEAN * c, 0, 1, 0), Image.BICUBIC)
    return sheared.rotate(TIP, Image.BICUBIC, center=(c, c))


def sparkle(d, x, y, r, color):
    """Four long rays and four short ones, thinning out from a bright centre."""
    for i in range(8):
        a = math.radians(i * 45 + 12)
        length = r if i % 2 == 0 else r * 0.55
        w = r * (0.09 if i % 2 == 0 else 0.07)
        ex, ey = x + math.cos(a) * length, y + math.sin(a) * length
        # a thin wedge from the centre out to a point
        px, py = -math.sin(a) * w, math.cos(a) * w
        d.polygon([(x + px, y + py), (ex, ey), (x - px, y - py)], fill=color)
    d.ellipse((x - r * 0.12, y - r * 0.12, x + r * 0.12, y + r * 0.12), fill=color)


def icon(font_path, tile, t_color, k_color, spark):
    em = round(BIG * 0.5)
    big = ImageFont.truetype(font_path, em)
    small = ImageFont.truetype(font_path, round(em * K))

    t = lean(letter(big, "T", t_color))
    tx0, ty0, tx1, ty1 = t.getbbox()
    # the k sits under the T's right arm, its baseline a little below the T's foot
    k = Image.new("RGBA", (BIG, BIG), (0, 0, 0, 0))
    kd = ImageDraw.Draw(k)
    kb = small.getbbox("k")
    kx = tx1 - (tx1 - tx0) * 0.30 - kb[0]
    ky = ty1 + (ty1 - ty0) * 0.04 - kb[3]
    kd.text((kx, ky), "k", font=small, fill=k_color)

    group = t.copy()
    group.alpha_composite(k)
    # the sparkle flies off the T's right arm, between the arm and the k
    sx, sy = tx1 - (tx1 - tx0) * 0.02, ty0 + (ty1 - ty0) * 0.22
    sparkle(ImageDraw.Draw(group), sx, sy, (ty1 - ty0) * 0.13, spark)

    # scale the group's longer side to FILL of the tile and centre it
    box = group.getbbox()
    g = group.crop(box)
    s = FILL * BIG / max(g.size)
    g = g.resize((round(g.width * s), round(g.height * s)), Image.LANCZOS)

    img = Image.new("RGBA", (BIG, BIG), (0, 0, 0, 0))
    shape = Image.new("L", (BIG, BIG))
    ImageDraw.Draw(shape).rounded_rectangle((0, 0, BIG - 1, BIG - 1), radius=round(BIG * 0.22), fill=255)
    img.paste(Image.new("RGB", (BIG, BIG), tile), (0, 0), shape)
    img.alpha_composite(g, ((BIG - g.width) // 2, (BIG - g.height) // 2))
    img.putalpha(ImageChops.multiply(img.getchannel("A"), shape))
    return img


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    for style, colors in STYLES.items():
        big = icon(sys.argv[1], *colors)
        out = OUT / style
        out.mkdir(parents=True, exist_ok=True)
        for n in SIZES:
            big.resize((n, n), Image.LANCZOS).save(out / f"icon-{n}.png")
        ico = [big.resize((n, n), Image.LANCZOS) for n in SIZES if n <= 256]
        ico[-1].save(out / "icon.ico", sizes=[im.size for im in ico], append_images=ico[:-1])
        print(f"wrote {out}")


if __name__ == "__main__":
    main()
