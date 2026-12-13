// Documents and text files dropped on the message box: the backend reads their text
// (`extract_text`: Word, PowerPoint, OpenDocument, PDF, and text or code in any language),
// which goes to the model with the next request, never into the message box. CSV and Excel
// files are stored and attached as they are: when the request is sent, the backend puts all
// their data in one SQLite database for the model. A row of chips above the box shows what is
// attached.

import { call, callBytes } from "../core/api.js";
import { form, input } from "../core/dom.js";
import { fileIcon } from "./fileicon.js";
import { scaleImage } from "./image.js";
import { tabular } from "../commands/files.js";
import { errText, L, rawErr } from "../core/i18n.js";
import { flash } from "../stage/layout.js";
import { infoCard } from "../overlays.js";
import { esc } from "../core/util.js";

/** Larger files are not read (the backend refuses them too). */
const MAX_BYTES = 64 * 1048576;

/** Pictures, CSV and Excel files are stored with the person's files rather than read here (spreadsheets are then attached with `attachSheet`). */
export const isStored = (file, tabular) => file.type.startsWith("image/") || isPicture(file) || tabular(file.name);

/** Zips are unpacked into the person's files (drop.js). */
const ZIPS = ["application/zip", "application/x-zip-compressed"];

/** Picture extensions, for a dropped file the system gives no type (Windows does that for some). */
const PICTURE_EXT = /\.(png|jpe?g|gif|webp|bmp|avif|heic|heif|tiff?|ico)$/i;

/** Camera raw photos (`RAW_PHOTOS` in the backend), stored as the JPEG the camera put in them. */
export const RAW_EXT = /\.(cr2|cr3|nef|nrw|arw|srf|sr2|dng|orf|pef|rw2|raf|srw|erf|kdc|3fr|mef|mos)$/i;

/** The backend makes a picture over the upload limit smaller (a GIF, SVG or WebP excepted), so only a far larger one is refused before it is read. */
export const MAX_PICTURE_BYTES = 256 * 1048576;
export const uploadCap = (file, limit) =>
  isPicture(file) && !/\.(gif|svg|webp)$/i.test(file.name || "") ? Math.max(limit, MAX_PICTURE_BYTES) : limit;

/** A picture the model can be sent: by its type (a dropped File's `type`, a stored file's `mime`) or else its name. An SVG is not one: it is stored like any other file. */
export const isPicture = (file) => {
  if (RAW_EXT.test(file?.name || "")) return true; // whatever type the system gives it
  const type = file?.type || file?.mime || "";
  if (type) return type.startsWith("image/") && !type.includes("svg");
  return PICTURE_EXT.test(file?.name || "");
};

/** While dragging only the type is known: true when no dragged file is a zip or an SVG. */
export const draggingAttachable = (e) => {
  const items = [...(e.dataTransfer?.items || [])].filter((i) => i.kind === "file");
  return items.length > 0 && items.every((i) => !ZIPS.includes(i.type) && (!i.type.startsWith("image/") || isPicture(i)));
};

/** The drag type an attachment chip carries (its name). */
export const CHIP_TYPE = "application/x-tinker-attachment";

/** At most this many pictures go with one message (the backend refuses more). */
const MAX_IMAGES = 8;

// { name, text, file }; for a picture { name, image: { media_type, data }, file, blob }, for a
// stored picture not fetched yet { name, file, picture: true } (fetched when sent or viewed), or
// for a stored CSV or Excel file { name, file, sheet: true }.
const docs = [];

const box = document.createElement("div");
box.id = "attachments";
box.hidden = true;
form.before(box);

function render() {
  box.hidden = !docs.length;
  box.replaceChildren(
    ...docs.map((doc, i) => {
      const chip = document.createElement("span");
      chip.className = "attachment";
      chip.title = doc.name;
      // Dragged into the message box, a chip adds its name to the text (drop.js).
      chip.draggable = true;
      chip.addEventListener("dragstart", (e) => {
        e.dataTransfer.effectAllowed = "copy";
        e.dataTransfer.setData(CHIP_TYPE, doc.name);
      });
      chip.innerHTML = `<span class="name"></span><button type="button" class="remove"><span aria-hidden="true">✕</span></button>`;
      chip.querySelector(".name").textContent = doc.name;
      chip.prepend(fileIcon(doc.name));
      if (doc.image || doc.picture) {
        // A picture: the chip offers to show it full size.
        const view = document.createElement("button");
        view.type = "button";
        view.className = "makedb";
        view.title = L("docs.view_image");
        view.setAttribute("aria-label", `${L("docs.view_image")}: ${doc.name}`);
        view.innerHTML = `<svg data-sf="plus.magnifyingglass" viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="6" /><path d="M20 20l-4.5-4.5M11 8v6M8 11h6" /></svg>`;
        view.addEventListener("click", () => viewImage(doc));
        chip.querySelector(".remove").before(view);
      }
      const remove = chip.querySelector(".remove");
      remove.setAttribute("aria-label", L("docs.remove", { name: doc.name }));
      remove.addEventListener("click", () => {
        docs.splice(i, 1);
        render();
      });
      return chip;
    })
  );
}

/** Show an attached picture full size (the original, not the copy scaled for the model) in a card. */
async function viewImage(doc) {
  if (doc.picture && !doc.blob) {
    try {
      doc.blob = await fetchPicture(doc.file);
    } catch (err) {
      return flash(L("docs.failed", { list: `${doc.name}: ${errText(err)}` }), true);
    }
  }
  // A data: URL, since the CSP's img-src does not allow blob: URLs.
  const src = doc.blob ? await dataUrl(doc.blob) : `data:${doc.image.media_type};base64,${doc.image.data}`;
  await infoCard(doc.name, `<div class="full-image"><img alt="" src="${esc(src)}" /></div>`, "picture");
}

const dataUrl = (blob) =>
  new Promise((done, fail) => {
    const reader = new FileReader();
    reader.onload = () => done(reader.result);
    reader.onerror = () => fail(reader.error);
    reader.readAsDataURL(blob);
  });

/**
 * Read the files' text and attach them. Returns what could not be read ("name: why") and
 * the files that are neither documents nor text, for the caller to store instead.
 */
export async function attach(files) {
  const failed = [];
  const others = [];
  for (const file of files) {
    try {
      if (file.size > MAX_BYTES) throw "too_large";
      const text = await callBytes("extract_text", new Uint8Array(await file.arrayBuffer()), {
        "x-name": encodeURIComponent(file.name),
      });
      if (text == null) {
        others.push(file);
        continue;
      }
      const same = docs.findIndex((d) => d.name === file.name);
      if (same >= 0) docs.splice(same, 1); // dropped again: the newer copy wins
      docs.push({ name: file.name, text });
    } catch (err) {
      const code = rawErr(err);
      const why = ["too_large", "empty", "unreadable"].includes(code) ? L("docs." + code) : errText(err);
      failed.push(`${file.name}: ${why}`);
    }
  }
  render();
  return { failed, others };
}

/** Attach text already read (a stored file's), the same as a dropped document; the newer copy of a name wins. */
export function attachText(name, text, file = null) {
  const same = docs.findIndex((d) => d.name === name);
  if (same >= 0) docs.splice(same, 1);
  docs.push({ name, text, file });
  render();
}

/** A name no attachment has yet: "image.png", then "image (2).png". */
function freeName(name) {
  const dot = name.lastIndexOf(".");
  const [stem, ext] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ""];
  let n = 1;
  let free = name;
  while (docs.some((d) => d.name === free)) free = `${stem} (${++n})${ext}`;
  return free;
}

/**
 * Attach a picture (a Blob) as a chip: it is scaled here and goes to the model with the next
 * request. `file` is the stored file it came from, if any. Throws when it cannot be read.
 */
export async function attachImage(blob, name, file = null) {
  if (pictureCount() >= MAX_IMAGES) throw L("docs.too_many_images", { n: MAX_IMAGES });
  const image = await scaleImage(blob);
  docs.push({ name: freeName(name), image, file, blob });
  render();
}

const pictureCount = () => docs.filter((d) => d.image || d.picture).length;

/** What the model is told about a stored file it gets no text or picture of. */
export const pointerText = (f) =>
  `This stored file is attached: "${f.name}" (${f.kind}, ${f.mime}). Find it with vfile_list and read it with vfile_read or vfile_info.`;

/** A stored CSV or Excel file goes to the next request as a chip; its data reaches the model as a database. Attached once. */
export function attachSheet(f) {
  if (docs.some((d) => d.sheet && d.file.id === f.id)) return;
  docs.push({ name: freeName(f.name), file: f, sheet: true });
  render();
}

/** A stored picture's bytes, as a Blob. */
async function fetchPicture(f) {
  const { mime, data } = await call("vfile_picture", { id: f.id });
  // Decoded here: the CSP's connect-src does not allow fetching a data: URL.
  return new Blob([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], { type: mime });
}

/** A stored picture goes to the next request as a chip; it is only fetched when sent (or viewed), unless its bytes (`blob`) are already here. Throws past the picture limit. */
export function attachStoredImage(f, blob = null) {
  if (pictureCount() >= MAX_IMAGES) throw L("docs.too_many_images", { n: MAX_IMAGES });
  docs.push({ name: freeName(f.name), file: f, picture: true, ...(blob && { blob }) });
  render();
}

// A picture pasted into the message box becomes a chip instead of text.
input.addEventListener("paste", (e) => {
  const pictures = [...(e.clipboardData?.files || [])].filter((f) => f.type.startsWith("image/"));
  if (!pictures.length) return;
  e.preventDefault();
  (async () => {
    const failed = [];
    for (const file of pictures) {
      try {
        await attachImage(file, file.name || "image.png");
      } catch (err) {
        const code = rawErr(err);
        failed.push(`${file.name || "image"}: ${["too_large", "empty", "unreadable"].includes(code) ? L("docs." + code) : errText(err)}`);
      }
    }
    if (failed.length) flash(L("docs.failed", { list: failed.join("; ") }), true);
  })();
});

/** A stored file goes into the conversation as if dropped on the message box: a document or text file is attached, a picture or a spreadsheet as itself, anything else as a pointer to the stored file. */
export async function useFile(f) {
  if (tabular(f.name)) return attachSheet(f);
  // A picture goes to the model itself (scaled), fetched only when the request is sent.
  if (f.mime?.startsWith("image/") && !f.mime.includes("svg")) {
    try {
      attachStoredImage(f);
    } catch (err) {
      flash(err, true);
    }
    return;
  }
  let text = null;
  try {
    text = await call("vfile_text", { id: f.id });
  } catch (err) {
    const code = rawErr(err);
    if (!["too_large", "empty", "unreadable"].includes(code)) throw err;
    return flash(L("docs.failed", { list: `${f.name}: ${L("docs." + code)}` }), true);
  }
  // Anything not readable as text is pointed at.
  attachText(f.name, text ?? pointerText(f), f);
}

/** Drop everything attached, unsent (signing out). */
export function clearAttachments() {
  docs.length = 0;
  render();
}

/** The attached documents, pictures and spreadsheets (stored file ids) for the request being sent; the box is emptied. Stored pictures are fetched and scaled now; one that cannot be read is pointed at instead. */
export async function takeAttachments() {
  const taken = docs.splice(0);
  render();
  for (const d of taken) {
    if (!d.picture) continue;
    try {
      d.image = await scaleImage(d.blob ?? (await fetchPicture(d.file)));
    } catch {
      d.text = pointerText(d.file);
    }
  }
  return {
    documents: taken.filter((d) => !d.image && !d.sheet),
    // Each picture carries its chip's name (and its stored file's), so the model knows a name in the text is that picture.
    images: taken.filter((d) => d.image).map((d) => ({ ...d.image, name: d.name, stored: d.file?.name ?? null })),
    sheets: taken.filter((d) => d.sheet).map((d) => d.file.id),
  };
}
