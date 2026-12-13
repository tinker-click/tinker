#!/usr/bin/env node
// Makes ios/Tinker/Tone.json: for each language the desktop offers in two tones (de/de-formal, nl/nl-formal,
// es/es-formal, pt/pt-informal), the wording of the strings that the iOS catalog (Localizable.xcstrings) and the
// desktop's locale files both have and that differ between the tones. The iOS key is its English text; the
// desktop strings are matched by their English text too ({placeholders} stand for %@ / %lld).
// Run from the repository root after adding keys to the catalog:  node scripts/ios-tone.mjs
import fs from "node:fs";

const packs = {};
globalThis.i18n = { add: (code, _meta, strings) => (packs[code] = Object.assign(packs[code] || {}, strings)) };
for (const dir of fs.readdirSync("ui/locales")) {
  for (const file of fs.readdirSync(`ui/locales/${dir}`)) (0, eval)(fs.readFileSync(`ui/locales/${dir}/${file}`, "utf8"));
}

const catalog = JSON.parse(fs.readFileSync("ios/Tinker/Localizable.xcstrings", "utf8")).strings;
const SPEC = /%(?:\d+\$)?(?:@|lld|d|\.?\d*f)/g;
const shape = (s) => s.replace(/\{\w+\}/g, "§").replace(SPEC, "§");
const byEnglish = new Map();
for (const [k, v] of Object.entries(packs.en)) {
  if (!byEnglish.has(shape(v))) byEnglish.set(shape(v), k);
}

/** A desktop translation with {name} turned into the iOS key's specifiers, by position in the English text. */
function convert(deskKey, text, iosKey) {
  const names = [...packs.en[deskKey].matchAll(/\{(\w+)\}/g)].map((m) => m[1]);
  const specs = iosKey.match(SPEC) || [];
  if (names.length !== specs.length) return null;
  if (!names.length) return text;
  let ok = true;
  const out = text.replace(/\{(\w+)\}/g, (_, n) => {
    const i = names.indexOf(n);
    if (i < 0) return (ok = false), "";
    return specs.length === 1 ? specs[0].replace(/^%\d+\$/, "%") : "%" + (i + 1) + "$" + specs[i].replace(/^%(?:\d+\$)?/, "");
  });
  return ok ? out : null;
}

const pairs = { de: ["de", "de-formal", "informal"], nl: ["nl", "nl-formal", "informal"], es: ["es", "es-formal", "informal"], pt: ["pt", "pt-informal", "formal"] };
const result = {};
for (const [lang, [plain, other, plainTone]] of Object.entries(pairs)) {
  const otherTone = plainTone === "formal" ? "informal" : "formal";
  const tones = { [plainTone]: {}, [otherTone]: {} };
  for (const key of Object.keys(catalog)) {
    const dk = byEnglish.get(shape(key));
    if (!key || !dk || !(dk in packs[plain]) || !(dk in packs[other])) continue;
    const a = packs[plain][dk];
    const b = packs[other][dk];
    if (a === b || /Ctrl|Strg|Ctrl\+/.test(a + b)) continue;
    const ca = convert(dk, a, key);
    const cb = convert(dk, b, key);
    if (ca == null || cb == null) continue;
    tones[plainTone][key] = ca;
    tones[otherTone][key] = cb;
  }
  result[lang] = tones;
  console.log(lang, Object.keys(tones[plainTone]).length, "strings differ");
}
fs.writeFileSync("ios/Tinker/Tone.json", JSON.stringify(result, null, 1) + "\n");
