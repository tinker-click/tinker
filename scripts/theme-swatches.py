#!/usr/bin/env python3
"""Make a paint swatch for every built-in theme from its source (ui/themes/<id>.css,
read as scripts/export-themes.py reads it): ui/themes/<id>-swatch.svg, a strip of
colour chips, the light palette on top and the dark one below. The /theme card
shows it next to the theme's name. Custom themes (create_theme) get the same
picture from tinker_core::theme::swatch_svg.

    python3 scripts/theme-swatches.py

Run it after adding or changing a theme; the swatches are committed.
"""
import importlib.util
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
THEMES = ROOT / "ui/themes"

# Left to right, as in tinker_core::theme::SWATCH_CHIPS.
CHIPS = ["--tk-bg", "--tk-surface", "--tk-surface-2", "--tk-muted", "--tk-fg", "--tk-accent", "--tk-danger"]


def load_export():
    sys.dont_write_bytecode = True
    spec = importlib.util.spec_from_file_location("export_themes", ROOT / "scripts/export-themes.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod.export


def swatch(light, dark):
    chips = "".join(
        f'<rect x="{i * 12}" y="{row * 18}" width="12" height="18" fill="{palette.get(key) or "#808080"}"/>'
        for row, palette in enumerate([light, dark])
        for i, key in enumerate(CHIPS)
    )
    edge = light.get("--tk-border") or "#808080"
    return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 84 36" width="84" height="36">'
            '<clipPath id="c"><rect width="84" height="36" rx="6"/></clipPath>'
            f'<g clip-path="url(#c)">{chips}</g>'
            f'<rect x=".5" y=".5" width="83" height="35" rx="5.5" fill="none" stroke="{edge}"/></svg>\n')


def main():
    for t in load_export()():
        out = THEMES / f"{t['id']}-swatch.svg"
        text = swatch(t["light"], t["dark"])
        if not out.exists() or out.read_text(encoding="utf-8") != text:
            out.write_text(text, encoding="utf-8", newline="\n")
            print(f"updated {out.relative_to(ROOT)}")


main()
