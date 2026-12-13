#!/usr/bin/env python3
"""Make the Android app's pictures from the iOS app's, so there is one source:

    ios/Tinker/Assets.xcassets/AppIcon.appiconset/icon-1024.png
        -> android/app/src/main/res/mipmap-*/ic_launcher_foreground.png
           The cream "Tk" lifted off the navy, for the adaptive icon's foreground
           (and monochrome) layer; the navy gradient is a vector drawable
           (drawable/ic_launcher_background.xml, with the colours sampled here).
    ios/Tinker/Assets.xcassets/Wordmark.imageset/wordmark@{2,3}x.png
        -> android/app/src/main/res/drawable-{xhdpi,xxhdpi}/wordmark.png
           Shown tinted, as iOS does (template rendering).
    ios/Tinker/Assets.xcassets/AppIcon.appiconset/icon-1024.png
        -> android/play/icon-512.png, the Play listing's icon.

    python3 scripts/export-android-assets.py

Needs Pillow. The output is committed; run it again when the iOS pictures change.
"""
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
XCASSETS = ROOT / "ios/Tinker/Assets.xcassets"
RES = ROOT / "android/app/src/main/res"
PLAY = ROOT / "android/play"

# An adaptive icon's layers are 108dp square; launchers show the middle 72dp and
# promise only a 66dp circle, so the whole iOS picture is fitted into that.
LAYER_DP, SAFE_DP = 108, 66
DENSITIES = {"mdpi": 1, "hdpi": 1.5, "xhdpi": 2, "xxhdpi": 3, "xxxhdpi": 4}


def foreground(icon):
    """The light glyph on a transparent ground: each pixel's alpha is how far it
    is from the navy of its row (a vertical gradient) towards the cream."""
    w, h = icon.size
    cream = max(icon.getpixel((x, y))[0] for x in range(0, w, 8) for y in range(0, h, 8))
    out = Image.new("RGBA", icon.size)
    src, dst = icon.load(), out.load()
    for y in range(h):
        ground = src[2, y][0]
        for x in range(w):
            a = (src[x, y][0] - ground) / max(cream - ground, 1)
            if a > 0.02:
                dst[x, y] = (243, 238, 228, round(min(a, 1) * 255))
    return out


def main():
    icon = Image.open(XCASSETS / "AppIcon.appiconset/icon-1024.png").convert("RGBA")
    glyph = foreground(icon)
    for name, scale in DENSITIES.items():
        layer, safe = round(LAYER_DP * scale), round(SAFE_DP * scale)
        canvas = Image.new("RGBA", (layer, layer))
        canvas.alpha_composite(glyph.resize((safe, safe), Image.LANCZOS), ((layer - safe) // 2,) * 2)
        folder = RES / f"mipmap-{name}"
        folder.mkdir(parents=True, exist_ok=True)
        canvas.save(folder / "ic_launcher_foreground.png", optimize=True)
        (folder / "ic_launcher_background.png").unlink(missing_ok=True)

    w, h = icon.size
    top, bottom = ("#%02X%02X%02X" % icon.getpixel((w // 2, y))[:3] for y in (2, h - 3))
    (RES / "drawable").mkdir(exist_ok=True)
    (RES / "drawable/ic_launcher_background.xml").write_text(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n"
        "<!-- The iOS icon's navy (scripts/export-android-assets.py). -->\n"
        "<vector xmlns:android=\"http://schemas.android.com/apk/res/android\"\n"
        "    xmlns:aapt=\"http://schemas.android.com/aapt\"\n"
        "    android:width=\"108dp\" android:height=\"108dp\"\n"
        "    android:viewportWidth=\"108\" android:viewportHeight=\"108\">\n"
        "    <path android:pathData=\"M0,0h108v108h-108z\">\n"
        "        <aapt:attr name=\"android:fillColor\">\n"
        "            <gradient android:type=\"linear\" android:startX=\"54\" android:startY=\"0\"\n"
        f"                android:endX=\"54\" android:endY=\"108\" android:startColor=\"{top}\" android:endColor=\"{bottom}\" />\n"
        "        </aapt:attr>\n"
        "    </path>\n"
        "</vector>\n",
        encoding="utf-8",
    )

    for scale, density in (("2x", "xhdpi"), ("3x", "xxhdpi")):
        folder = RES / f"drawable-{density}"
        folder.mkdir(exist_ok=True)
        Image.open(XCASSETS / f"Wordmark.imageset/wordmark@{scale}.png").save(folder / "wordmark.png", optimize=True)

    # Google Play's listing icon: 512 px, square and opaque (Play rounds the corners).
    PLAY.mkdir(parents=True, exist_ok=True)
    icon.convert("RGB").resize((512, 512), Image.LANCZOS).save(PLAY / "icon-512.png", optimize=True)
    print("updated android/app/src/main/res (icon, wordmark) and android/play/icon-512.png")


if __name__ == "__main__":
    main()
