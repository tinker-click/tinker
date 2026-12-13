#!/usr/bin/env python3
"""Export the desktop's themes (ui/theme.js, ui/css/base.css, ui/themes/*.css) as
JSON for the mobile apps: for each theme, its name and description and the `--tk-*`
tokens running apps get, in light and in dark, the same values the desktop's
theme-sync.js sends (colours, fonts, the message box's corner radius, border
width and shadow), and the two colours of its fire (`fire`, light and dark).

    python3 scripts/export-themes.py [out.json]   (default: ios/Tinker/Runtime/themes.json)

scripts/build-ios-core.sh runs it on every build when python3 is there; the output
is committed, so a build without python3 still has it.
"""
import base64
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
UI = ROOT / "ui"
OUT = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "ios/Tinker/Runtime/themes.json"

# Host variable -> widget token (theme-sync.js THEME_TOKENS).
TOKENS = [("--bg", "--tk-bg"), ("--surface", "--tk-surface"), ("--surface-2", "--tk-surface-2"),
          ("--fg", "--tk-fg"), ("--muted", "--tk-muted"), ("--border", "--tk-border"),
          ("--accent", "--tk-accent"), ("--accent-fg", "--tk-accent-fg"), ("--danger", "--tk-danger")]


def hex_rgb(value):
    """#rgb or #rrggbb as (r, g, b); None for anything else."""
    m = re.fullmatch(r"#([0-9a-fA-F]{3}|[0-9a-fA-F]{6})", value.strip())
    if not m:
        return None
    h = m.group(1)
    if len(h) == 3:
        h = "".join(c * 2 for c in h)
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


def plain_color(value):
    """A colour as #rrggbb, working out `color-mix(in srgb, A N%, B)` of two plain
    colours (the phones read only plain ones); "" when it cannot."""
    named = {"white": (255, 255, 255), "black": (0, 0, 0)}
    rgb = hex_rgb(value)
    if rgb is None:
        m = re.fullmatch(r"color-mix\(\s*in srgb\s*,\s*(\S+)\s+([\d.]+)%\s*,\s*(\S+?)\s*\)", value.strip())
        if not m:
            return ""
        a = hex_rgb(m.group(1)) or named.get(m.group(1))
        b = hex_rgb(m.group(3)) or named.get(m.group(3))
        if a is None or b is None:
            return ""
        w = float(m.group(2)) / 100
        rgb = tuple(round(x * w + y * (1 - w)) for x, y in zip(a, b))
    return "#%02x%02x%02x" % rgb


def strip_comments(css):
    return re.sub(r"/\*.*?\*/", "", css, flags=re.S)


def declarations(body):
    out = {}
    for part in body.split(";"):
        if ":" in part:
            k, v = part.split(":", 1)
            out[k.strip()] = " ".join(v.split())
    return out


def blocks(css):
    """(selector, body, in_dark_media) for every rule, one level of @media deep."""
    out, i = [], 0
    while True:
        m = re.compile(r"([^{}]+)\{").search(css, i)
        if not m:
            return out
        sel = m.group(1).strip()
        if sel.startswith("@media"):
            depth, j = 1, m.end()
            while depth and j < len(css):
                depth += {"{": 1, "}": -1}.get(css[j], 0)
                j += 1
            dark = "prefers-color-scheme: dark" in sel
            if "max-width" not in sel:
                out += [(s, b, dark or d) for s, b, d in blocks(css[m.end():j - 1])]
            i = j
        else:
            j = css.index("}", m.end())
            out.append((sel, css[m.end():j], False))
            i = j + 1


MIME = {".svg": "image/svg+xml", ".webp": "image/webp", ".png": "image/png"}


def corner_art(rules, sel):
    """The theme's picture for the corner of the stage, from its `body::after` rule:
    {"logo": data: URI, "logoOpacity", "logoScale"} or {}. Pictures drawn through a mask
    (sumi) are left out."""
    art = {}
    for s, b, d in rules:
        if f"{sel} body::after" not in [x.strip() for x in s.split(",")] or d:
            continue
        decl = declarations(b)
        m = re.search(r'url\("([^"]+)"\)', decl.get("background", ""))
        if m and Path(m[1]).suffix in MIME and "mask" not in decl and "-webkit-mask" not in decl:
            f = UI / "themes" / m[1]
            art["logo"] = f"data:{MIME[f.suffix]};base64," + base64.b64encode(f.read_bytes()).decode()
            art["logoOpacity"] = float(decl.get("opacity", 1))
            sc = re.search(r"scale\(([\d.]+)\)", decl.get("transform", ""))
            if sc:
                art["logoScale"] = float(sc[1])
    return art


def theme_list():
    js = (UI / "theme.js").read_text()
    return [dict(id=a, name=b, about=c) for a, b, c in
            re.findall(r'\{ id: "([^"]+)", name: "([^"]+)", about: "([^"]*)" \}', js)]


def export():
    """Every theme in theme.js order, with its light and dark `--tk-*` tokens."""
    base = blocks(strip_comments((UI / "css/base.css").read_text()))
    light = next(declarations(b) for s, b, d in base if s == ":root" and not d)
    dark = {**light, **next(declarations(b) for s, b, d in base if s == ":root" and d)}
    dock = blocks(strip_comments((UI / "css/dock.css").read_text()))
    composer = next(declarations(b) for s, b, d in dock if s == "#composer")
    themes = []
    for t in theme_list():
        path = UI / "themes" / f"{t['id']}.css"
        rules = blocks(strip_comments(path.read_text())) if path.exists() else []
        sel = f'html[data-theme="{t["id"]}"]'
        lt, dk, box = dict(light), dict(dark), dict(composer)
        for s, b, d in rules:
            selectors = [x.strip() for x in s.split(",")]
            if sel in selectors:
                decl = declarations(b)
                (dk if d else lt).update(decl)
                if not d:
                    dk.update({k: v for k, v in decl.items() if k not in ("--bg", "--surface", "--surface-2", "--fg", "--muted", "--border", "--accent", "--accent-fg", "--danger", "--shadow")})
            if f"{sel} #composer" in selectors:
                box.update(declarations(b))
        radius = box.get("border-radius") or "22px"
        width = box.get("border-width") or "1px"
        if width == "1px" and box.get("border", "").startswith("1px"):
            width = "1px"
        flat = box.get("box-shadow") == "none"

        def tokens(v, is_dark):
            out = {tk: v.get(src, "") for src, tk in TOKENS}
            out["--tk-success"] = "#4ade80" if is_dark else "#15803d"
            out["--tk-font"] = v.get("--font", "")
            out["--tk-font-display"] = v.get("--serif", "")
            out["--tk-mono"] = v.get("--mono", "")
            out["--tk-radius"] = radius
            out["--tk-border-width"] = width
            out["--tk-shadow"] = "none" if flat else v.get("--shadow", "none")
            return out

        # The fire shown while work goes on (fire.js), in the theme's two colours: apart from the tokens,
        # which running apps get, as the desktop's apps do not get these.
        fire = {mode: [plain_color(v.get(k, "")) for k in ("--fire", "--fire-2")] for mode, v in (("light", lt), ("dark", dk))}
        themes.append({**t, "light": tokens(lt, False), "dark": tokens(dk, True), "fire": fire, **corner_art(rules, sel)})
    return themes


def main():
    themes = export()
    text = json.dumps({"default": "tinker", "themes": themes}, indent=1, ensure_ascii=False) + "\n"
    if not OUT.exists() or OUT.read_text() != text:
        OUT.write_text(text)
        print(f"updated {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
