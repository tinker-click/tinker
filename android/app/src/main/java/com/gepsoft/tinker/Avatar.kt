package com.gepsoft.tinker

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.ByteArrayOutputStream

// The person's picture (`/v1/account/avatar`): the one they uploaded, else the first two letters of their name
// in the wordmark's style (Anton, the first letter in ink and the second in blue). It sits in a circle in the
// bottom-left corner of the main screen; tapping it opens My account, where it can be changed or removed.

// MARK: the server

/** The person's picture as the server keeps it; null when they have none (204), or from an older server (404). */
suspend fun ApiClient.avatar(): ByteArray? {
    if (isOnDevice) return null // the library on the device keeps no picture: initials there
    return download("v1/account/avatar")?.takeIf { it.isNotEmpty() }
}

/** Keep `data` (PNG, JPEG or WebP, at most 256 KiB) as the person's picture. A refusal throws with the server's reason. */
suspend fun ApiClient.putAvatar(data: ByteArray, type: String) {
    if (isOnDevice) throw ApiError.Server(tr("This needs a Tinker server; the library is on this device."))
    try {
        upload("v1/account/avatar", data, mapOf("Content-Type" to type), method = "PUT")
    } catch (e: ApiError.Server) {
        val reason = e.message?.let { runCatching { JSONObject(it).optString("error") }.getOrNull() }
        throw if (reason.isNullOrEmpty()) e else ApiError.Server(reason)
    }
}

/** Forget the person's picture: their initials show again. */
suspend fun ApiClient.deleteAvatar() {
    if (isOnDevice) return
    val (code, text) = exchange("v1/account/avatar", "DELETE")
    if (code !in 200..299 && code != 404) throw ApiError.Server(text.take(300).ifEmpty { "The server answered $code." })
}

// MARK: the picture

/** A picture made fit to upload: square, 256 by 256, JPEG of at most 256 KiB; `bitmap` to show it before then. */
class AvatarPicture(val data: ByteArray, val type: String, val bitmap: ImageBitmap)

object Avatars {
    const val SIDE = 256
    const val MAX_BYTES = 256 * 1024

    /** The picture at `uri`, upright, cut to its middle square and scaled; null when Android cannot read it. */
    fun prepare(context: Context, uri: Uri): AvatarPicture? = runCatching {
        val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: return null
        val upright = AttachedPictures.scaled(bytes)?.second ?: return null
        val side = minOf(upright.width, upright.height)
        val square = Bitmap.createBitmap(upright, (upright.width - side) / 2, (upright.height - side) / 2, side, side)
        val out = Bitmap.createScaledBitmap(square, SIDE, SIDE, true)
        var quality = 85
        var data = jpeg(out, quality)
        while (data.size > MAX_BYTES && quality > 30) {
            quality -= 15
            data = jpeg(out, quality)
        }
        if (data.size > MAX_BYTES) null else AvatarPicture(data, "image/jpeg", out.asImageBitmap())
    }.getOrNull()

    /** The server's bytes, to show; null when they are not a picture. */
    fun decode(data: ByteArray): ImageBitmap? =
        runCatching { BitmapFactory.decodeByteArray(data, 0, data.size)?.asImageBitmap() }.getOrNull()

    private fun jpeg(bitmap: Bitmap, quality: Int): ByteArray =
        ByteArrayOutputStream().use { s -> bitmap.compress(Bitmap.CompressFormat.JPEG, quality, s); s.toByteArray() }
}

/** The first two letters or digits of the name (spaces and punctuation skipped), else of the email before
 *  its `@`, in capitals; one when there is only one, none when there are none. */
fun initials(name: String, email: String): String {
    fun take(s: String): String {
        val out = StringBuilder()
        var i = 0
        while (i < s.length && out.codePointCount(0, out.length) < 2) {
            val cp = s.codePointAt(i)
            if (Character.isLetterOrDigit(cp)) out.appendCodePoint(cp)
            i += Character.charCount(cp)
        }
        return out.toString().uppercase()
    }
    return take(name).ifEmpty { take(email.substringBefore('@')) }
}

// MARK: views

/** Space kept free at the stage's bottom left, where the picture sits over it on a wide screen (MainScreen). */
val LocalCornerInset = compositionLocalOf { 0.dp }

/** Anton, the wordmark's typeface (bundled with the intro, from the desktop's ui/fonts). */
@Composable
private fun anton(): FontFamily {
    val assets = LocalContext.current.assets
    return remember(assets) {
        runCatching { FontFamily(Font("intro/fonts/Anton-Regular.ttf", assets)) }.getOrDefault(FontFamily.Default)
    }
}

/** A round picture of someone: theirs, else their initials in the wordmark's colours. */
@Composable
fun Avatar(picture: ImageBitmap?, name: String, email: String, size: Dp, modifier: Modifier = Modifier) {
    val dark = MaterialTheme.colorScheme.background.luminance() < 0.5f
    Box(
        modifier.size(size).clip(CircleShape)
            .background(if (dark) Color(0xFF1A1A20) else Color(0xFFF3EFE7))
            .border(Dp.Hairline, MaterialTheme.colorScheme.outlineVariant, CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        if (picture != null) {
            Image(picture, contentDescription = null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        } else {
            val letters = initials(name, email)
            val first = if (dark) Color(0xFFEEE9E2) else Color(0xFF121212)
            val second = if (dark) Color(0xFF7590FF) else Color(0xFF2B4DFF)
            // In dp, not sp: the letters fill the circle whatever the text size setting.
            val fontSize = with(LocalDensity.current) { (size * 0.46f).toSp() }
            Text(
                buildAnnotatedString {
                    val split = if (letters.isEmpty()) 0 else letters.offsetByCodePoints(0, 1)
                    withStyle(SpanStyle(color = first)) { append(letters.substring(0, split)) }
                    withStyle(SpanStyle(color = second)) { append(letters.substring(split)) }
                },
                style = TextStyle(
                    fontFamily = anton(), fontSize = fontSize, lineHeight = fontSize,
                    lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.Both),
                ),
                maxLines = 1,
            )
        }
    }
}

/** The signed-in person's picture, for the corner of the main screen: opens My account. Nothing for
 *  no one, or for the library on the device, which has no name to show. */
@Composable
fun AccountAvatar(model: AppModel, size: Dp = 48.dp, modifier: Modifier = Modifier) {
    val user = model.user ?: return
    val picture = model.avatar
    if (picture == null && initials(user.name, user.email).isEmpty()) return
    val label = tr("My account")
    // What waits in the inbox is counted on the circle's top-right, over its edge (Stage.kt `InboxBadge`).
    Box(modifier) {
        Avatar(
            picture, user.name, user.email, size,
            Modifier.semantics { contentDescription = label }
                .clip(CircleShape)
                .clickable(role = androidx.compose.ui.semantics.Role.Button) { model.workbench.commandSheet = CommandSheet.MyAccount },
        )
        InboxBadge(model, Modifier.align(Alignment.TopEnd).offset(x = 9.dp, y = (-7).dp))
    }
}

/** Opens the system's photo picker; what was picked comes back made fit to upload, or null when it could not be read. */
@Composable
fun rememberAvatarPicker(picked: (AvatarPicture?) -> Unit): () -> Unit {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) scope.launch { picked(withContext(Dispatchers.IO) { Avatars.prepare(context, uri) }) }
    }
    return { launcher.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }
}
