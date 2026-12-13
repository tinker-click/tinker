// Files dropped on the message box are attached to the next request when they are documents
// or text (attachments.js); CSV and Excel files are stored with the person's files (/files) and
// attached too, and so are pictures (as a chip that sends the picture itself); anything else is
// stored, and a zip's contents go there in a folder named after it.
// Dropped anywhere else they are refused, so the page never opens them.

import { call, callBytes } from "../core/api.js";
import { form, input } from "../core/dom.js";
import { setInput } from "../core/util.js";
import { errText, L } from "../core/i18n.js";
import { flash, setCaption, whileLoading } from "../stage/layout.js";
import { front } from "../stage/tasks.js";
import { addedText, askName, isZip, storeZip, tabular } from "../commands/files.js";
import { attach, attachSheet, attachStoredImage, CHIP_TYPE, draggingAttachable, isPicture, isStored, uploadCap } from "./attachments.js";

const hasFiles = (e) => [...(e.dataTransfer?.types || [])].includes("Files");
const onComposer = (e) => form.contains(e.target);

// Outside the message box a file is "not allowed" and never reaches the page.
for (const type of ["dragover", "drop"]) {
  document.addEventListener(type, (e) => {
    if (!hasFiles(e) || onComposer(e)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "none";
  });
}

let depth = 0; // dragenter/dragleave fire for every child of the form
const show = (on, e) => {
  if (on) form.dataset.dropLabel = L(draggingAttachable(e) ? "docs.drop_here" : "files.drop_here");
  form.classList.toggle("file-over", on);
};
form.addEventListener("dragenter", (e) => {
  if (!hasFiles(e)) return;
  e.preventDefault();
  depth++;
  show(true, e);
});
form.addEventListener("dragover", (e) => {
  if (!hasFiles(e)) return;
  e.preventDefault();
  e.dataTransfer.dropEffect = "copy";
});
form.addEventListener("dragleave", (e) => {
  if (!hasFiles(e)) return;
  if (--depth <= 0) ((depth = 0), show(false));
});
form.addEventListener("drop", (e) => {
  if (!hasFiles(e)) return;
  e.preventDefault();
  depth = 0;
  show(false);
  dropped([...e.dataTransfer.files]);
});

/** Attach the documents and text files to the next request and store the rest, with the orb showing while they are read and stored (a large photo takes a while to make smaller); then ask, file by file, what the stored ones that are not attached should be called. */
async function dropped(files) {
  // Under the message box meanwhile: "Processing image…" (a large photo takes a while), or "Adding files…"; not
  // while a reply is being written, whose own caption is there.
  const t = front;
  const pictures = files.filter((f) => isPicture(f)).length;
  if (!t.busy) setCaption(t, { activity: L(pictures > 1 ? "files.processing_images" : pictures ? "files.processing_image" : "files.importing") });
  const said = t.busy ? null : t.cap;
  const named = await whileLoading(t, async () => {
    const kept = (f) => isStored(f, tabular) || isZip(f);
    const { failed, others } = await attach(files.filter((f) => !kept(f)));
    const rest = [...files.filter(kept), ...others];
    if (rest.length) return store(rest, failed);
    if (failed.length) flash(L("docs.failed", { list: failed.join("; ") }), true);
    return [];
  }).finally(() => {
    if (t.cap === said) setCaption(t); // nothing was said about the files since
  });
  for (const file of named) await askName(file);
}

/** Store the dropped files one by one and say what became of them (with `failed`: files that could not be attached); then attach the CSV and Excel files and pictures. The other stored files, to be named. */
async function store(files, failed = []) {
  if (!files.length) return [];
  let limit = Infinity;
  try {
    limit = (await call("get_settings")).max_upload_mb * 1048576;
  } catch {
    // The backend checks the size anyway.
  }
  const r = { added: 0, duplicates: 0, skipped: 0, failed: [...failed] };
  const stored = [];
  for (const file of files) {
    try {
      if (isZip(file)) {
        const z = await storeZip(file);
        r.added += z.added;
        r.duplicates += z.duplicates;
        r.skipped += z.skipped;
        r.failed.push(...z.failed.map((f) => `${file.name}/${f}`));
        continue;
      }
      // Too large: say so without reading it (the backend would refuse it too). A picture over the limit is made smaller instead.
      const cap = uploadCap(file, limit);
      if (file.size > cap) {
        throw L("files.too_large", { mb: Math.round((cap / 1048576) * 10) / 10 });
      }
      const bytes = new Uint8Array(await file.arrayBuffer());
      const { file: kept, added } = await callBytes("vfile_drop", bytes, {
        "x-name": encodeURIComponent(file.name),
        "x-modified": String(file.lastModified || ""),
      });
      added ? r.added++ : r.duplicates++;
      stored.push({ ...kept, added, blob: file });
    } catch (err) {
      r.failed.push(`${file.name}: ${errText(err)}`);
    }
  }
  const parts = [addedText(r)];
  if (r.skipped) parts.push(L("files.skipped", { n: r.skipped }));
  flash(parts.filter(Boolean).join(", ") || L("files.nothing_added"), r.failed.length > 0);
  window.dispatchEvent(new Event("tk-files-dropped"));
  // Spreadsheets and pictures become chips; anything else is named.
  const tooMany = [];
  const others = [];
  for (const { blob, ...file } of stored) {
    if (tabular(file.name)) attachSheet(file);
    else if (isPicture(blob) || isPicture(file)) {
      try {
        // A picture stored as a JPEG instead (a HEIC photo) is fetched as stored: the page may not read the original.
        attachStoredImage(file, file.name === blob.name ? blob : null);
      } catch (err) {
        tooMany.push(`${file.name}: ${errText(err)}`);
      }
    } else others.push(file);
  }
  if (tooMany.length) flash(L("docs.failed", { list: tooMany.join("; ") }), true);
  return others;
}

// An attachment chip dragged into the message box: its name is added to the text, after a space when there is some.
const hasChip = (e) => [...(e.dataTransfer?.types || [])].includes(CHIP_TYPE);
form.addEventListener("dragover", (e) => {
  if (!hasChip(e)) return;
  e.preventDefault();
  e.dataTransfer.dropEffect = "copy";
});
form.addEventListener("drop", (e) => {
  if (!hasChip(e)) return;
  e.preventDefault();
  const v = input.value;
  setInput(v + (v && !/\s$/.test(v) ? " " : "") + e.dataTransfer.getData(CHIP_TYPE));
  input.focus();
});
