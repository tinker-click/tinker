"""Render the installer artwork (NSIS sidebar/header, MSI dialog/banner) as BMPs.

The art is the tinker.click look: the orange-to-blue strand mark (ui/brand/tinker-mark.svg,
drawn by scripts/brand-icons.py) over the wordmark, TINKER in ink with a smaller blue CLICK
in Anton (spaced as scripts/brand-wordmark.py spaces it), on the site's cream for the
welcome/finish panel and side by side on white for the inner pages' header.

Usage: python tools/make_installer_art.py
"""
import importlib.util
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
ANTON = ROOT / "ui" / "fonts" / "Anton-Regular.ttf"
OUT = ROOT / "src-tauri" / "installer"

CREAM = (238, 233, 226)  # #EEE9E2, the site's background
INK = (18, 18, 18)  # #121212, TINKER
BLUE = (43, 77, 255)  # #2B4DFF, CLICK
WHITE = (255, 255, 255)

# (text, size, letter-spacing in em, colour), and the gap between the words in em, as brand-wordmark.py.
WORDS = [("TINKER", 1.0, -0.012, INK), ("CLICK", 0.4, 0.02, BLUE)]
GAP = 0.06

spec = importlib.util.spec_from_file_location("brand_icons", ROOT / "scripts" / "brand-icons.py")
brand_icons = importlib.util.module_from_spec(spec)
spec.loader.exec_module(brand_icons)


def wordmark(em=800):
    """The wordmark on a transparent image, cropped to its ink."""
    img = Image.new("RGBA", (em * 6, em * 2), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    x, base = em * 0.1, em * 1.5
    for i, (text, scale, track, colour) in enumerate(WORDS):
        font = ImageFont.truetype(str(ANTON), round(em * scale))
        if i:
            x += GAP * em
        for ch in text:
            d.text((x, base), ch, font=font, fill=colour, anchor="ls")
            x += font.getlength(ch) + track * em * scale
    return img.crop(img.getbbox())


def strand():
    """The strand mark on a transparent square, cropped to its ink."""
    img = brand_icons.mark(brand_icons.strokes(), 0.02)
    return img.crop(img.getbbox())


WORDMARK = wordmark()
MARK = strand()


def place(img, art, width, center):
    """Paste `art` scaled to `width`, centred on `center`."""
    h = round(art.height * width / art.width)
    a = art.resize((width, h), Image.LANCZOS)
    img.paste(a, (center[0] - width // 2, center[1] - h // 2), a)
    return img


def panel(size):
    """The welcome/finish panel: the mark over the wordmark on cream, with the site's ink rule."""
    w, h = size
    img = Image.new("RGB", size, CREAM)
    place(img, MARK, 76, (w // 2, round(h * 0.36)))
    place(img, WORDMARK, 120, (w // 2, round(h * 0.36) + 70))
    ImageDraw.Draw(img).rectangle((22, h - 30, 22 + 28, h - 27), fill=INK)
    return img


def lockup(size, mark_h, word_w, right):
    """The mark beside the wordmark on white, its right edge `right` px from the image's."""
    w, h = size
    img = Image.new("RGB", size, WHITE)
    word_h = round(WORDMARK.height * word_w / WORDMARK.width)
    gap = round(mark_h * 0.3)
    x1 = w - right
    place(img, WORDMARK, word_w, (x1 - word_w // 2, h // 2))
    place(img, MARK, round(MARK.width * mark_h / MARK.height), (x1 - word_w - gap - mark_h // 2, h // 2))
    assert word_h < h
    return img


OUT.mkdir(parents=True, exist_ok=True)

# NSIS welcome/finish sidebar, 164x314.
panel((164, 314)).save(OUT / "sidebar.bmp")

# NSIS header strip on the inner pages, 150x57 (sits on the white header bar).
lockup((150, 57), 30, 92, 10).save(OUT / "header.bmp")

# MSI welcome/finish dialog, 493x312: brand panel on the left, white body.
dialog = Image.new("RGB", (493, 312), WHITE)
dialog.paste(panel((164, 312)), (0, 0))
dialog.save(OUT / "msi-dialog.bmp")

# MSI banner on the inner dialogs, 493x58: WiX draws its title text on the left.
lockup((493, 58), 30, 92, 14).save(OUT / "msi-banner.bmp")
print("wrote", OUT)
