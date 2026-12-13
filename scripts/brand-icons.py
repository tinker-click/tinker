#!/usr/bin/env python3
"""Make the desktop app's icons (src-tauri/icons: the window and tray icon, the
installer's .ico, the macOS .icns, the Windows Store tiles) from the tinker.click
mark, ui/brand/tinker-mark.svg: the strand on a white rounded tile that fills the
icon. Sizes of 32px
and under get a fuller mark so it still reads.

    python3 scripts/brand-icons.py
    python3 scripts/brand-icons.py --android
    python3 scripts/brand-icons.py --ios

--ios makes the iOS app's icon (ios/Tinker/Assets.xcassets/AppIcon.appiconset).

--android makes the Android app's launcher icon instead, the same picture as an
adaptive icon: the strand alone on a transparent 108dp layer at each density
(android/app/src/main/res/mipmap-*/ic_launcher_foreground.png, also the themed
icon's monochrome layer), the white tile as drawable/ic_launcher_background.xml,
and android/play/icon-512.png, the Play listing's icon (square and opaque; Play
rounds the corners).

The mark is only round-capped stroked polylines, so Pillow draws it large and
scales it down; no SVG renderer is needed. Run it after changing the mark; the
icons are committed.
"""
import re
import sys
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
MARK = ROOT / "ui/brand/tinker-mark.svg"
OUT = ROOT / "src-tauri/icons"
RES = ROOT / "android/app/src/main/res"
PLAY = ROOT / "android/play"
IOS_ICON = ROOT / "ios/Tinker/Assets.xcassets/AppIcon.appiconset/icon-1024.png"

TILE = "#FFFFFF"
BIG = 2048

PNGS = {
    "32x32.png": 32, "64x64.png": 64, "128x128.png": 128, "128x128@2x.png": 256, "icon.png": 512,
    "icon-1024.png": 1024, "StoreLogo.png": 50,
    **{f"Square{n}x{n}Logo.png": n for n in (30, 44, 71, 89, 107, 142, 150, 284, 310)},
}
ICO = (16, 24, 32, 48, 64, 128, 256)


def strokes():
    """(points, colour, width) for each <path> of the mark, in its 100-unit viewBox."""
    out = []
    for m in re.finditer(r'<path d="([^"]+)" stroke="(#[0-9a-fA-F]{6})" stroke-width="([\d.]+)"', MARK.read_text()):
        pts = [tuple(map(float, p.split())) for p in re.findall(r"[ML]\s*([\d.]+ [\d.]+)", m[1])]
        out.append((pts, m[2], float(m[3])))
    assert out, f"no strokes in {MARK}"
    return out


def mark(segs, pad):
    """The mark on a transparent BIG square, inside `pad` (a fraction of the size) on each side."""
    img = Image.new("RGBA", (BIG, BIG), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    # the strand spans roughly 15..88 of the viewBox; fit that span into the padded box
    lo, hi = 15.0, 88.0
    k = BIG * (1 - 2 * pad) / (hi - lo)
    off = BIG * pad - lo * k
    for pts, color, w in segs:
        r = w * k / 2
        xy = [(x * k + off, y * k + off) for x, y in pts]
        d.line(xy, fill=color, width=max(1, round(w * k)), joint="curve")
        # round caps and joins, so segments of different widths meet without seams
        for x, y in xy:
            d.ellipse((x - r, y - r, x + r, y + r), fill=color)
    return img


def icon(segs, size):
    big = Image.new("RGBA", (BIG, BIG), (0, 0, 0, 0))
    ImageDraw.Draw(big).rounded_rectangle((0, 0, BIG - 1, BIG - 1), radius=round(BIG * 0.22), fill=TILE)
    big.alpha_composite(mark(segs, 0.14 if size <= 32 else 0.2))
    return big.resize((size, size), Image.LANCZOS)


# An adaptive icon's layers are 108dp square; launchers show the middle 72dp (the
# desktop icon's tile) and promise only a 66dp circle, which the strand sits well inside.
LAYER_DP, SHOWN_DP = 108, 72
DENSITIES = {"mdpi": 1, "hdpi": 1.5, "xhdpi": 2, "xxhdpi": 3, "xxxhdpi": 4}


def android(segs):
    # the strand padded as on the desktop tile (0.2 of 72dp), centred in the 108dp layer
    pad = (LAYER_DP - SHOWN_DP * (1 - 2 * 0.2)) / 2 / LAYER_DP
    fg = mark(segs, pad)
    for name, scale in DENSITIES.items():
        folder = RES / f"mipmap-{name}"
        folder.mkdir(parents=True, exist_ok=True)
        n = round(LAYER_DP * scale)
        fg.resize((n, n), Image.LANCZOS).save(folder / "ic_launcher_foreground.png", optimize=True)
    (RES / "drawable").mkdir(exist_ok=True)
    (RES / "drawable/ic_launcher_background.xml").write_text(
        f"""<?xml version="1.0" encoding="utf-8"?>
<!-- The app icon's white tile (made by scripts/brand-icons.py, option android). -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="108dp" android:height="108dp"
    android:viewportWidth="108" android:viewportHeight="108">
    <path android:pathData="M0,0h108v108h-108z" android:fillColor="{TILE}" />
</vector>
""", encoding="utf-8", newline="\n")
    PLAY.mkdir(parents=True, exist_ok=True)
    play = Image.new("RGBA", (BIG, BIG), TILE)
    play.alpha_composite(mark(segs, 0.2))
    play.convert("RGB").resize((512, 512), Image.LANCZOS).save(PLAY / "icon-512.png", optimize=True)
    print("wrote the launcher icon to android/app/src/main/res and android/play/icon-512.png")


def ios(segs):
    """The iOS app icon: the strand on the white tile, square and opaque (iOS rounds the corners)."""
    img = Image.new("RGBA", (BIG, BIG), TILE)
    img.alpha_composite(mark(segs, 0.2))
    img.convert("RGB").resize((1024, 1024), Image.LANCZOS).save(IOS_ICON, optimize=True)
    print(f"wrote {IOS_ICON.relative_to(ROOT)}")


def main():
    segs = strokes()
    if sys.argv[1:] == ["--ios"]:
        return ios(segs)
    if sys.argv[1:] == ["--android"]:
        return android(segs)
    for name, n in PNGS.items():
        icon(segs, n).save(OUT / name)
    icon(segs, ICO[-1]).save(OUT / "icon.ico", sizes=[(n, n) for n in ICO],
                             append_images=[icon(segs, n) for n in ICO[:-1]])
    icon(segs, 1024).save(OUT / "icon.icns")
    print(f"wrote {len(PNGS) + 2} icons to {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
