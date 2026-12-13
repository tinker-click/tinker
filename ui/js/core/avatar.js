// The person's picture: a circle in the bottom-left corner of the app, and the preview on the
// create-your-account card. Someone without a picture gets the first two letters of their name,
// drawn like the wordmark (Anton, the first letter in ink, the second in blue).

import { call, onStatus, status } from "./api.js";
import { L } from "./i18n.js";
import { esc } from "./util.js";

/** The size the picture is made before it goes to the server (it keeps 256 KB at most). */
const SIDE = 256;

/** The first two letters (or digits) of `name`, else of the email before its @; upper case. */
export function initials(name = "", email = "") {
  const pick = (s) => [...String(s ?? "").normalize("NFC")].filter((c) => /[\p{L}\p{N}]/u.test(c)).slice(0, 2).join("");
  return (pick(name) || pick(String(email ?? "").split("@")[0])).toLocaleUpperCase();
}

/** What goes inside an avatar circle: the picture, or the letters. */
export function avatarInner(picture, name, email) {
  if (picture) return `<img src="${esc(picture)}" alt="">`;
  const [a = "", b = ""] = [...initials(name, email)];
  return `<span class="av-letters" aria-hidden="true"><span class="av-1">${esc(a)}</span><span class="av-2">${esc(b)}</span></span>`;
}

/**
 * A picked file as a square `data:` URL of SIDE by SIDE, cut from its middle: a JPEG, or a PNG
 * when that is smaller. Rejects when the file is not a picture the webview can draw.
 */
export async function pictureFromFile(file) {
  // Some systems give a picture no type (or a generic one): its name says what it is then.
  const looksLikePicture = /^image\//.test(file?.type || "") || /\.(jpe?g|jfif|png|webp|gif|bmp|heic|avif)$/i.test(file?.name || "");
  if (!file || !looksLikePicture) throw new Error(L("avatar.bad"));
  const img = await decode(file).catch(() => null);
  const width = img?.width ?? 0;
  const height = img?.height ?? 0;
  const side = Math.min(width, height);
  if (!side) throw new Error(L("avatar.bad"));
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = SIDE;
  const ctx = canvas.getContext("2d");
  ctx.imageSmoothingQuality = "high";
  ctx.fillStyle = "#fff"; // a transparent picture gets white behind it in the JPEG
  ctx.fillRect(0, 0, SIDE, SIDE);
  ctx.drawImage(img, (width - side) / 2, (height - side) / 2, side, side, 0, 0, SIDE, SIDE);
  img.close?.();
  const jpeg = canvas.toDataURL("image/jpeg", 0.86);
  return jpeg.length < 340 * 1024 ? jpeg : canvas.toDataURL("image/jpeg", 0.7);
}

/**
 * The file's picture, upright. Straight from its bytes, because the desktop's content policy
 * lets pictures load only from the app and from `data:` URLs (no `blob:`); a `data:` URL when
 * the webview cannot do that.
 */
async function decode(file) {
  if (typeof createImageBitmap === "function") {
    try {
      return await createImageBitmap(file, { imageOrientation: "from-image" });
    } catch {
      /* try the other way */
    }
  }
  const url = await new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(r.result);
    r.onerror = () => reject(r.error);
    r.readAsDataURL(file);
  });
  return new Promise((resolve, reject) => {
    const i = new Image();
    i.onload = () => resolve(Object.assign(i, { width: i.naturalWidth, height: i.naturalHeight }));
    i.onerror = reject;
    i.src = url;
  });
}

/** Save the person's picture (a `data:` URL), or with null go back to their letters. */
export async function saveAvatar(picture) {
  await call("set_avatar", { picture });
  shown = { key: shown.key, picture };
  draw();
}

/** The picture the corner shows (a `data:` URL), or null while it shows the letters. */
export const currentPicture = () => shown.picture;

// The corner: who it is of, and their picture once fetched.
let shown = { key: "", picture: null };
let fetching = null;
let openAccount = () => {};

function corner() {
  let el = document.getElementById("avatar");
  if (!el) {
    el = document.createElement("button");
    el.type = "button";
    el.id = "avatar";
    el.className = "avatar";
    el.hidden = true;
    el.addEventListener("click", () => openAccount());
    document.body.append(el);
  }
  return el;
}

function draw() {
  const el = corner();
  const me = status?.me;
  el.hidden = !me;
  if (!me) return;
  el.innerHTML = avatarInner(shown.picture, me.name, me.email);
  const who = me.name || me.email;
  el.title = L("avatar.title", { name: who });
  el.setAttribute("aria-label", el.title);
}

/** Fetch the picture of whoever `status.me` is, when that changed. */
function refresh() {
  const me = status?.me;
  const key = me ? `${status.storage_location}|${me.email}` : "";
  if (key !== shown.key) {
    shown = { key, picture: null };
    if (key) {
      const asked = (fetching = call("get_avatar")
        .then((picture) => {
          if (fetching === asked && shown.key === key) shown.picture = picture || null;
        })
        .catch(() => {}) // no picture: the letters stay
        .finally(() => fetching === asked && draw()));
    }
  }
  draw();
}

/** Show the corner and keep it with the status. `open` runs when it is clicked (My account). */
export function initAvatar(open) {
  openAccount = open;
  onStatus(refresh);
  // The letters follow the language only in the title; draw again when it changes.
  window.addEventListener("languagechange", draw);
  refresh();
}
