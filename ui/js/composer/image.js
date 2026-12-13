// Pictures for the model: scaled down and re-encoded as JPEG in the page, so a large screenshot
// or photo costs few tokens and stays under the API's size limit (and carries no metadata).

/** The longest side sent; the model scales larger pictures down itself, so more only costs tokens. */
const MAX_SIDE = 1568;

const QUALITY = 0.85;

/** A picture (a Blob or File) as `{ media_type, data }` (base64), scaled to fit `MAX_SIDE`. Throws when it cannot be decoded. */
export async function scaleImage(blob) {
  const bitmap = await createImageBitmap(blob);
  try {
    const scale = Math.min(1, MAX_SIDE / Math.max(bitmap.width, bitmap.height));
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(bitmap.width * scale));
    canvas.height = Math.max(1, Math.round(bitmap.height * scale));
    const ctx = canvas.getContext("2d");
    // JPEG has no transparency: a see-through picture would turn black.
    ctx.fillStyle = "#fff";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    const jpeg = await new Promise((done) => canvas.toBlob(done, "image/jpeg", QUALITY));
    if (!jpeg) throw "unreadable";
    const url = await new Promise((done, fail) => {
      const reader = new FileReader();
      reader.onload = () => done(reader.result);
      reader.onerror = () => fail("unreadable");
      reader.readAsDataURL(jpeg);
    });
    return { media_type: "image/jpeg", data: url.slice(url.indexOf(",") + 1) };
  } finally {
    bitmap.close();
  }
}
