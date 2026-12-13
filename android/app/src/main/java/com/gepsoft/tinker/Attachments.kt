package com.gepsoft.tinker

import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.media.ExifInterface
import android.net.Uri
import android.os.Build
import android.util.Base64
import android.webkit.MimeTypeMap
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.TextButton
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.tinker_ffi.AttachedDocument
import uniffi.tinker_ffi.DocumentRead
import uniffi.tinker_ffi.TurnImage
import uniffi.tinker_ffi.documentsContext
import uniffi.tinker_ffi.readDocument
import java.util.UUID

// Documents and text files attached to the message box (Attachments.swift; the desktop's
// `ui/js/composer/attachments.js`): Word, PowerPoint, OpenDocument and PDF files and text or
// code in any language are read by the engine (`readDocument`), shown as chips above the
// box, and go to the model with the next request, never into the box. CSV and Excel files are
// stored with the person's files and attached as they are: when the request is sent, their data
// goes into one SQLite database for the model (Tabular.kt). Pictures (picked in Photos or Files,
// pasted, or a stored one) become chips too and go to the model as pictures, scaled down as on the
// desktop (`ui/js/composer/image.js`), each named so a name in the request is known to be that
// picture; one from Files is also kept with the stored files (the desktop's dropped picture), one
// from Photos or the clipboard only goes with the request (the desktop's pasted one).

/** A document on its way to the next request. `fileId`: the stored file it came from, if any.
 *  `sheet`: a stored CSV or Excel file, which reaches the model as a database, not as text.
 *  `picture`: a picture, scaled for the model, and `thumbnail` what its chip shows. */
data class Attachment(val name: String, val text: String, val fileId: Int? = null, val id: String = UUID.randomUUID().toString(),
                      val sheet: Boolean = false, val picture: TurnImage? = null, val thumbnail: ImageBitmap? = null)

/** Pictures for the model, as the desktop's `ui/js/composer/image.js` (and iOS's `Pictures`): turned
 *  upright, scaled to fit 1568 pixels (the model scales larger ones down itself, so more only costs
 *  tokens) and re-encoded as JPEG on white, which also leaves their metadata behind. */
object AttachedPictures {
    /** At most this many go with one request (the engine refuses more). */
    const val MAX = 8
    private const val SIDE = 1568
    private const val QUALITY = 85

    /** A picture the model can be sent: by its type, else its name's; an SVG is not one (it is stored as a file). */
    fun isPicture(name: String, mime: String?): Boolean {
        val type = mime?.takeIf { it.isNotEmpty() && it != "application/octet-stream" }
            ?: MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
            ?: return false
        return type.startsWith("image/") && !type.contains("svg")
    }

    /** `data` decoded, upright and scaled, as JPEG; null when it is not a picture Android can read. */
    fun scaled(data: ByteArray): Pair<ByteArray, Bitmap>? {
        val decoded = decode(data) ?: return null
        val scale = minOf(1f, SIDE.toFloat() / maxOf(decoded.width, decoded.height))
        val w = maxOf(1, Math.round(decoded.width * scale))
        val h = maxOf(1, Math.round(decoded.height * scale))
        // JPEG has no transparency: a see-through picture would turn black.
        val out = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        Canvas(out).apply {
            drawColor(android.graphics.Color.WHITE)
            drawBitmap(decoded, null, android.graphics.Rect(0, 0, w, h), Paint(Paint.FILTER_BITMAP_FLAG))
        }
        if (decoded !== out) decoded.recycle()
        val jpeg = java.io.ByteArrayOutputStream().use { s -> out.compress(Bitmap.CompressFormat.JPEG, QUALITY, s); s.toByteArray() }
        return jpeg to out
    }

    /** Decoded at about the size needed (a large photo is not decoded in full), turned upright. */
    private fun decode(data: ByteArray): Bitmap? = runCatching {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            // ImageDecoder applies the photo's orientation and reads HEIF too.
            android.graphics.ImageDecoder.decodeBitmap(android.graphics.ImageDecoder.createSource(java.nio.ByteBuffer.wrap(data))) { d, info, _ ->
                val s = info.size
                val f = minOf(1f, SIDE.toFloat() / maxOf(s.width, s.height))
                if (f < 1f) d.setTargetSize(maxOf(1, Math.round(s.width * f)), maxOf(1, Math.round(s.height * f)))
                d.allocator = android.graphics.ImageDecoder.ALLOCATOR_SOFTWARE
            }
        } else {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(data, 0, data.size, bounds)
            var sample = 1
            while (maxOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= SIDE) sample *= 2
            val bitmap = BitmapFactory.decodeByteArray(data, 0, data.size, BitmapFactory.Options().apply { inSampleSize = sample })
                ?: return@runCatching null
            val degrees = when (ExifInterface(data.inputStream()).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)) {
                ExifInterface.ORIENTATION_ROTATE_90 -> 90f
                ExifInterface.ORIENTATION_ROTATE_180 -> 180f
                ExifInterface.ORIENTATION_ROTATE_270 -> 270f
                else -> 0f
            }
            if (degrees == 0f) bitmap
            else Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, bitmap.height, Matrix().apply { postRotate(degrees) }, true)
        }
    }.getOrNull()
}

/** Attach text already read; a name attached again is replaced by the newer copy. */
fun StageSession.attach(name: String, text: String, fileId: Int? = null) {
    attachments = attachments.filter { it.name != name || it.sheet } + Attachment(name, text, fileId)
}

/** Attach a stored CSV or Excel file (once). */
fun StageSession.attachSheet(name: String, fileId: Int) {
    if (attachments.any { it.sheet && it.fileId == fileId }) return
    attachments = attachments + Attachment(name, "", fileId, sheet = true)
}

fun StageSession.removeAttachment(a: Attachment) {
    attachments = attachments.filter { it.id != a.id }
}

/** A name no attachment has yet: "image.png", then "image (2).png". */
private fun StageSession.freeName(name: String): String {
    val taken = attachments.map { it.name }.toSet()
    if (name !in taken) return name
    val dot = name.lastIndexOf('.').takeIf { it > 0 }
    val base = dot?.let { name.substring(0, it) } ?: name
    val ext = dot?.let { name.substring(it) } ?: ""
    var n = 2
    while ("$base ($n)$ext" in taken) n++
    return "$base ($n)$ext"
}

/** Attach a picture as a chip: scaled here, it goes to the model with the next request. `stored`:
 *  the stored file it came from, if any. Throws (with what to say) past the limit or when it cannot be read. */
suspend fun StageSession.attachPicture(data: ByteArray, name: String, stored: String? = null, fileId: Int? = null) {
    if (attachments.count { it.picture != null } >= AttachedPictures.MAX) throw ApiError.Server(tr("At most %lld pictures fit in one message.", AttachedPictures.MAX))
    val (jpeg, bitmap) = withContext(Dispatchers.Default) { AttachedPictures.scaled(data) } ?: throw ApiError.Server(tr("It is not a picture Tinker can read."))
    val shown = freeName(name)
    val picture = TurnImage("image/jpeg", Base64.encodeToString(jpeg, Base64.NO_WRAP), shown, stored)
    attachments = attachments + Attachment(shown, "", fileId, picture = picture, thumbnail = bitmap.asImageBitmap())
}

/** Pictures picked in the photo picker, attached as chips; they are not stored. */
suspend fun StageSession.attachPhotos(context: Context, uris: List<Uri>) {
    val failed = mutableListOf<String>()
    for (uri in uris) {
        val ext = MimeTypeMap.getSingleton().getExtensionFromMimeType(context.contentResolver.getType(uri)) ?: "jpg"
        val name = "photo.$ext"
        try {
            val data = withContext(Dispatchers.IO) { context.contentResolver.openInputStream(uri)?.use { it.readBytes() } }
                ?: throw ApiError.Server(tr("Could not read it."))
            attachPicture(data, name)
        } catch (e: ApiError) {
            failed += "$name: ${e.message}"
        } catch (e: java.io.IOException) {
            failed += "$name: ${e.message}"
        } catch (e: SecurityException) {
            failed += "$name: ${e.message}"
        }
    }
    if (failed.isNotEmpty()) model.show(tr("Couldn't attach: %@", failed.joinToString("; ")))
}

/** The pictures on the clipboard (copied from another app), or none. */
fun clipboardPictures(context: Context): List<Uri> {
    val clip = context.getSystemService(ClipboardManager::class.java)?.primaryClip ?: return emptyList()
    return (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
        .filter { uri -> runCatching { context.contentResolver.getType(uri) }.getOrNull()?.let { it.startsWith("image/") && !it.contains("svg") } == true }
}

/** Whether the clipboard holds a picture, without reading it (Android shows a notice when an app reads it). */
fun clipboardHasPicture(context: Context): Boolean {
    val desc = context.getSystemService(ClipboardManager::class.java)?.primaryClipDescription ?: return false
    return (0 until desc.mimeTypeCount).any { desc.getMimeType(it).let { t -> t.startsWith("image/") && !t.contains("svg") } }
}

/** The pictures on the clipboard, attached as chips (the desktop's paste into the message box). */
suspend fun StageSession.pastePictures(context: Context) {
    val uris = clipboardPictures(context)
    val failed = mutableListOf<String>()
    for (uri in uris) {
        val name = "image.png"
        try {
            val data = withContext(Dispatchers.IO) { context.contentResolver.openInputStream(uri)?.use { it.readBytes() } }
                ?: throw ApiError.Server(tr("Could not read it."))
            attachPicture(data, name)
        } catch (e: ApiError) {
            failed += "$name: ${e.message}"
        } catch (e: java.io.IOException) {
            failed += "$name: ${e.message}"
        } catch (e: SecurityException) {
            failed += "$name: ${e.message}"
        }
    }
    if (uris.isEmpty()) failed += tr("It is not a picture Tinker can read.")
    if (failed.isNotEmpty()) model.show(tr("Couldn't attach: %@", failed.joinToString("; ")))
}

/** The attached pictures, for the request being sent. */
val StageSession.attachedPictures: List<TurnImage>
    get() = attachments.mapNotNull { it.picture }

/** What the model gets after the request (empty without attachments); spreadsheets and pictures are not in it. */
val StageSession.attachedContext: String
    get() = documentsContext(attachments.filter { !it.sheet && it.picture == null }.map { AttachedDocument(it.name, it.text) })

/** The attached spreadsheets (name, stored file id), for `Tabular.attachDatabase`. */
val StageSession.attachedSheets: List<Pair<String, Int>>
    get() = attachments.filter { it.sheet }.mapNotNull { a -> a.fileId?.let { a.name to it } }

/** Reading can take a moment (a long PDF): off the main thread. */
private suspend fun read(name: String, data: ByteArray): DocumentRead = withContext(Dispatchers.Default) { readDocument(name, data) }

/** Attach files picked: documents and text are read and attached, CSV and Excel files and pictures are
 *  stored and attached, anything else goes to the stored files. Says what could not be read. */
suspend fun StageSession.attachFiles(context: Context, uris: List<Uri>) {
    val failed = mutableListOf<String>()
    var stored = 0
    val names = uris.map { displayName(context, it) ?: "file" }
    model.processingPictures(names.count(::isFittablePicture)) {
        for ((uri, name) in uris.zip(names)) {
            try {
                val data = withContext(Dispatchers.IO) { context.contentResolver.openInputStream(uri)?.use { it.readBytes() } }
                    ?: throw ApiError.Server(tr("Could not read it."))
                // A zip goes to the stored files as a folder of what is in it.
                if (isZip(name)) { unpackZip(model, name, data, null); continue }
                // A CSV or Excel file is stored and attached as it is; its data reaches the model as a database.
                if (Tabular.isTabular(name)) {
                    val saved = model.saveFile(name, data, context.contentResolver.getType(uri), "", emptyList(), "added by you")
                    val id = saved.optJSONObject("file")?.optInt("id", 0)?.takeIf { it > 0 } ?: throw ApiError.Server(tr("Could not read it."))
                    attachSheet(name, id)
                    continue
                }
                // A picture is kept with the stored files and goes to the model as a picture (the desktop's dropped one).
                // A camera raw photo is stored as the JPEG in it, and a picture over the limit smaller, not refused.
                val (fitted, bytes) = model.fitPicture(name, data)
                val mime = if (fitted == name) context.contentResolver.getType(uri) else "image/jpeg"
                if (AttachedPictures.isPicture(fitted, mime)) {
                    val saved = model.saveFile(fitted, bytes, mime, "", emptyList(), "added by you").optJSONObject("file")
                    attachPicture(bytes, fitted, saved?.optString("name")?.takeIf { it.isNotEmpty() } ?: fitted,
                        saved?.optInt("id", 0)?.takeIf { it > 0 })
                    continue
                }
                when (val r = read(name, data)) {
                    is DocumentRead.Text -> attach(name, r.text)
                    DocumentRead.NotADocument -> {
                        model.saveFile(name, data, context.contentResolver.getType(uri), "", emptyList(), "added by you")
                        stored++
                    }
                    DocumentRead.TooLarge -> failed += "$name: " + tr("It is larger than 64 MB.")
                    DocumentRead.Empty -> failed += "$name: " + tr("There is no text in it (a scanned PDF has only pictures of text).")
                    DocumentRead.Unreadable -> failed += "$name: " + tr("It could not be read; it may be damaged or password-protected.")
                }
            } catch (e: ApiError) {
                failed += "$name: ${e.message}"
            } catch (e: java.io.IOException) {
                failed += "$name: ${e.message}"
            }
        }
    }
    if (stored > 0) {
        model.show(if (stored == 1) tr("Not a document: it is in your stored files.")
            else tr("%lld files are not documents: they are in your stored files.", stored))
    }
    if (failed.isNotEmpty()) model.show(tr("Couldn't attach: %@", failed.joinToString("; ")))
}

/** Attach a stored file as if it had been picked: a document or text file by its text, a CSV or
 *  Excel file or a picture as itself, anything else as a pointer the model follows with the `vfile_*` tools. */
suspend fun StageSession.attachStored(file: StoredFile) {
    if (Tabular.isTabular(file.name)) return attachSheet(file.name.substringAfterLast('/'), file.id)
    try {
        val data = model.call { it.fileData(file.id) }
        // A picture goes to the model itself, scaled.
        if (AttachedPictures.isPicture(file.name, file.mime)) return attachPicture(data, file.name.substringAfterLast('/'), file.name, file.id)
        when (val r = read(file.name, data)) {
            is DocumentRead.Text -> attach(file.name, r.text, file.id)
            DocumentRead.TooLarge -> model.show("${file.name}: " + tr("It is larger than 64 MB."))
            DocumentRead.Empty -> model.show("${file.name}: " + tr("There is no text in it (a scanned PDF has only pictures of text)."))
            DocumentRead.Unreadable -> model.show("${file.name}: " + tr("It could not be read; it may be damaged or password-protected."))
            DocumentRead.NotADocument -> attach(
                file.name,
                "This stored file is attached: \"${file.name}\" (${file.kind}, ${file.mime}). Find it with vfile_list and read it with vfile_read or vfile_info.",
                file.id,
            )
        }
    } catch (e: ApiError) {
        model.show(e.message ?: "")
    }
}

/** The chips above the message box: what is attached, each with ✕; a picture's thumbnail shows it larger. */
@Composable
fun AttachmentChips(session: StageSession, modifier: Modifier = Modifier) {
    if (session.attachments.isEmpty()) return
    var viewing by remember { mutableStateOf<Attachment?>(null) }
    viewing?.let { a ->
        AlertDialog(
            onDismissRequest = { viewing = null },
            confirmButton = { TextButton(onClick = { viewing = null }) { Text(tr("Done")) } },
            title = { Text(a.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            text = { a.thumbnail?.let { Image(it, contentDescription = a.name, Modifier.fillMaxWidth(), contentScale = ContentScale.Fit) } },
        )
    }
    Row(
        modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 4.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        for (a in session.attachments) {
            Surface(shape = RoundedCornerShape(50), tonalElevation = 3.dp) {
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(start = 10.dp)) {
                    val thumb = a.thumbnail
                    if (thumb != null) {
                        Image(
                            thumb, contentDescription = tr("View full size"),
                            Modifier.size(22.dp).clip(RoundedCornerShape(4.dp)).clickable { viewing = a },
                            contentScale = ContentScale.Crop,
                        )
                    } else {
                        Icon(PaperclipIcon, contentDescription = null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Text(
                        a.name, Modifier.padding(start = 6.dp).widthIn(max = 220.dp), maxLines = 1, overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    IconButton(onClick = { session.removeAttachment(a) }, Modifier.size(32.dp)) {
                        Icon(Icons.Default.Close, contentDescription = tr("Remove %@", a.name), Modifier.size(16.dp),
                            tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
    }
}

/** Material's paperclip (`attach_file`; not in the core icon set), for the message box's Attach files. */
val PaperclipIcon: ImageVector by lazy {
    ImageVector.Builder("AttachFile", 24.dp, 24.dp, 24f, 24f).addPath(
        addPathNodes(
            "M16.5,6v11.5c0,2.21 -1.79,4 -4,4s-4,-1.79 -4,-4V5c0,-1.38 1.12,-2.5 2.5,-2.5s2.5,1.12 2.5,2.5v10.5" +
                "c0,0.55 -0.45,1 -1,1s-1,-0.45 -1,-1V6H10v9.5c0,1.38 1.12,2.5 2.5,2.5s2.5,-1.12 2.5,-2.5V5" +
                "c0,-2.21 -1.79,-4 -4,-4S7,2.79 7,5v12.5c0,3.04 2.46,5.5 5.5,5.5s5.5,-2.46 5.5,-5.5V6h-1.5z",
        ),
        fill = SolidColor(Color.Black),
    ).build()
}
