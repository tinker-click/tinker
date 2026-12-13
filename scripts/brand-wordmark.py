#!/usr/bin/env python3
"""Draw the tinker.click wordmark into the title of ui/index.html: TINKER, then CLICK
at 0.4x on the same baseline, in Anton, spaced as the site's .wordmark CSS spaces
them. The letters are outlined into SVG paths, since the app's CSP loads no web
fonts; ui/css/layout.css colours the two words (.wm-tinker, .wm-click). The same
paths make the Android app's wordmark, a vector drawable
(android/app/src/main/res/drawable/wordmark.xml) coloured as the desktop's from
values/ and values-night/ colours.xml.

    python3 scripts/brand-wordmark.py ui/fonts/Anton-Regular.ttf
    python3 scripts/brand-wordmark.py --ios     (no font: from the paths already in ui/index.html)

--ios writes the iOS app's wordmark, two single-colour vector images (WordmarkTinker and
WordmarkClick in ios/Tinker/Assets.xcassets, template-rendered), which the app tints ink
and blue, cream and light blue in dark mode.

Needs fontTools (pip install fonttools). The result is committed.
"""
import re
import sys
from pathlib import Path

from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parent.parent
HTML = ROOT / "ui/index.html"
RES = ROOT / "android/app/src/main/res"
ASSETS = ROOT / "ios/Tinker/Assets.xcassets"

# The words' colours, light and dark, as ui/css/layout.css has them.
COLOURS = {"values": ("#121212", "#2B4DFF"), "values-night": ("#EEE9E2", "#7590FF")}

# (text, size, letter-spacing in em), and the gap between the words in em, from the site's CSS.
WORDS = [("TINKER", 1.0, -0.012), ("CLICK", 0.4, 0.02)]
GAP = 0.06


def paths(font_path):
    font = TTFont(font_path)
    glyphs = font.getGlyphSet()
    cmap = font.getBestCmap()
    upm = font["head"].unitsPerEm
    hmtx = font["hmtx"]

    placed = []  # (word, glyph, x, scale)
    x = 0.0
    for i, (text, scale, track) in enumerate(WORDS):
        if i:
            x += GAP * upm
        for ch in text:
            g = cmap[ord(ch)]
            placed.append((i, g, x, scale))
            x += (hmtx[g][0] + track * upm) * scale

    bounds = BoundsPen(glyphs)
    for _, g, gx, s in placed:
        glyphs[g].draw(TransformPen(bounds, (s, 0, 0, s, gx, 0)))
    xmin, ymin, xmax, ymax = bounds.bounds

    out = []
    for i in range(len(WORDS)):
        pen = SVGPathPen(glyphs, ntos=lambda v: f"{v:.1f}".rstrip("0").rstrip("."))
        for wi, g, gx, s in placed:
            if wi == i:
                # flip y and move the top-left of the ink box to the origin
                glyphs[g].draw(TransformPen(pen, (s, 0, 0, -s, gx - xmin, ymax)))
        out.append(pen.getCommands())
    return f"0 0 {xmax - xmin:.0f} {ymax - ymin:.0f}", out


def android(view_box, tinker, click):
    """drawable/wordmark.xml, 40dp tall, and its two colours for day and night."""
    w, h = (float(v) for v in view_box.split()[2:])
    (RES / "drawable/wordmark.xml").write_text(
        f"""<?xml version="1.0" encoding="utf-8"?>
<!-- The tinker.click wordmark, TINKER and a smaller CLICK (scripts/brand-wordmark.py). -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="{40 * w / h:.1f}dp" android:height="40dp"
    android:viewportWidth="{w:.0f}" android:viewportHeight="{h:.0f}">
    <path android:fillColor="@color/wordmark_tinker" android:pathData="{tinker}" />
    <path android:fillColor="@color/wordmark_click" android:pathData="{click}" />
</vector>
""", encoding="utf-8", newline="\n")
    for folder, (ink, blue) in COLOURS.items():
        (RES / folder).mkdir(exist_ok=True)
        (RES / folder / "colors.xml").write_text(
            f"""<?xml version="1.0" encoding="utf-8"?>
<!-- The wordmark's colours (scripts/brand-wordmark.py). -->
<resources>
    <color name="wordmark_tinker">{ink}</color>
    <color name="wordmark_click">{blue}</color>
</resources>
""", encoding="utf-8", newline="\n")


def ios():
    m = re.search(r'<svg class="wordmark" viewBox="([^"]+)".*?class="wm-tinker" d="([^"]+)".*?class="wm-click" d="([^"]+)"',
                  HTML.read_text(encoding="utf-8"), re.S)
    if not m:
        sys.exit(f"no wordmark in {HTML}")
    view_box, *paths = m.groups()
    for name, d in zip(("WordmarkTinker", "WordmarkClick"), paths):
        folder = ASSETS / f"{name}.imageset"
        folder.mkdir(exist_ok=True)
        (folder / f"{name}.svg").write_text(
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view_box}"><path d="{d}"/></svg>\n', encoding="utf-8")
        (folder / "Contents.json").write_text(
            '{\n  "images" : [ { "filename" : "%s.svg", "idiom" : "universal" } ],\n'
            '  "info" : { "author" : "xcode", "version" : 1 },\n'
            '  "properties" : { "preserves-vector-representation" : true, "template-rendering-intent" : "template" }\n}\n' % name,
            encoding="utf-8")
    print(f"wrote the wordmark to {ASSETS.relative_to(ROOT)}")


def main():
    if sys.argv[1:] == ["--ios"]:
        return ios()
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    view_box, (tinker, click) = paths(sys.argv[1])
    android(view_box, tinker, click)
    svg = (f'<svg class="wordmark" viewBox="{view_box}" role="img" aria-label="Tinker Click">'
           f'<path class="wm-tinker" d="{tinker}"/><path class="wm-click" d="{click}"/></svg>')
    html = HTML.read_bytes().decode("utf-8")  # bytes, so the file's line endings stay as they are
    html, n = re.subn(r'(<h1 id="title">).*?(</h1>)', lambda m: m[1] + svg + m[2], html, count=1, flags=re.S)
    if not n:
        sys.exit(f"no <h1 id=\"title\"> in {HTML}")
    HTML.write_bytes(html.encode("utf-8"))
    print(f"wrote the wordmark into {HTML.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
