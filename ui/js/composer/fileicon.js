// A file's icon: a coloured page with a short label, by what the file is (Word, PDF, Excel, …).

const WORD = ["#2b579a", "W"];
const SHEET = ["#217346", "X"];
const KINDS = {
  doc: WORD, docx: WORD, odt: WORD, rtf: WORD,
  pdf: ["#e5252a", "PDF"],
  xls: SHEET, xlsx: SHEET, xlsm: SHEET, ods: SHEET,
  csv: ["#217346", "CSV"],
  ppt: ["#d24726", "P"], pptx: ["#d24726", "P"],
  txt: ["#6b7280", "TXT"], md: ["#6b7280", "MD"],
  json: ["#b7791f", "JSON"], html: ["#e44d26", "HTML"], zip: ["#8b6b2f", "ZIP"],
};
const BY_CATEGORY = { image: ["#0f9d9a", "IMG"], audio: ["#8e44ad", "AUD"], video: ["#c0392b", "VID"], archive: ["#8b6b2f", "ZIP"] };

const NS = "http://www.w3.org/2000/svg";

/** An `<svg>` icon for the file called `name`; `category` is the stored file's kind (image, audio, …) when known. */
export function fileIcon(name, category = "") {
  const ext = (/\.([^.]+)$/.exec(name)?.[1] || "").toLowerCase();
  const [color, label] = KINDS[ext] || BY_CATEGORY[category] || ["#6b7280", ext.slice(0, 4).toUpperCase()];
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  const size = label.length === 1 ? 11 : label.length <= 3 ? 6.5 : 5.2;
  svg.innerHTML = `<path d="M5 2h9l5 5v15H5z" fill="${color}" stroke="none" />
    <path d="M14 2v5h5z" fill="#fff" fill-opacity="0.4" stroke="none" />
    <text x="12" y="${label.length === 1 ? 19 : 18.5}" text-anchor="middle" font-family="system-ui, sans-serif" font-weight="700" font-size="${size}" fill="#fff" stroke="none">${label}</text>`;
  return svg;
}

/** An `<svg>` folder icon, a yellow folder as in the system's file explorer (`open`: its front flap tilted). */
export function folderIcon(open = false) {
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.innerHTML = `<path d="M2 6.5A2.5 2.5 0 0 1 4.5 4h4.6l2.2 2.2h8.2A2.5 2.5 0 0 1 22 8.7V10H2z" fill="#d99a1e" stroke="none" />
    <path d="${open ? "M4.2 10h18.3l-2.3 8.3a2.4 2.4 0 0 1-2.3 1.7H4.4A2.4 2.4 0 0 1 2 17.6V12z" : "M2 9.2h20v8.3a2.5 2.5 0 0 1-2.5 2.5h-15A2.5 2.5 0 0 1 2 17.5z"}" fill="#f6c343" stroke="none" />`;
  return svg;
}
