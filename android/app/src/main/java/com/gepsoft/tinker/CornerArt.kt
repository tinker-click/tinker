package com.gepsoft.tinker

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.BitmapFactory
import android.graphics.Color as AndroidColor
import android.util.Base64
import android.webkit.WebView
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.FilterChip
import androidx.compose.material3.ListItem
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import org.json.JSONObject

// A theme's picture in a corner of the stage (Themes.swift's CornerArt; the
// desktop's /art): behind the app, so apps without a background of their own let
// it show, and on an empty stage. Where it sits, its size and how strong it is are
// kept per theme on this device.

/** Where and how a theme's picture shows. */
data class CornerArtStyle(
    val hidden: Boolean = false,
    val corner: Corner = Corner.BottomRight,
    val scale: Float = 1f,
    /** Null: the theme's own (`logo_opacity`), else 0.9. */
    val opacity: Float? = null,
    /** How far from the corner's two edges, in dp (null: the theme's own). */
    val insetX: Float? = null,
    val insetY: Float? = null,
    /** Extra CSS declarations for the picture (the desktop's "Extra CSS for body::after"),
     *  such as `filter: grayscale(1);`. */
    val css: String? = null,
) {
    enum class Corner(val label: String, val alignment: Alignment) {
        BottomRight("Bottom right", Alignment.BottomEnd),
        BottomLeft("Bottom left", Alignment.BottomStart),
        TopRight("Top right", Alignment.TopEnd),
        TopLeft("Top left", Alignment.TopStart),
    }

    companion object {
        /** Bumped on every change, so the pictures on screen follow at once. */
        val revision = mutableIntStateOf(0)

        private fun prefs(context: Context) = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)

        private fun all(context: Context): JSONObject = runCatching { JSONObject(prefs(context).getString("art", "{}") ?: "{}") }.getOrDefault(JSONObject())

        /** The desktop's `safeArtCss`: declarations only, nothing that could leave the rule. */
        fun validCss(css: String) = Regex("""^[^{}<>@\\]*$""").matches(css)

        fun load(context: Context, themeId: String): CornerArtStyle {
            val o = all(context).optJSONObject(themeId) ?: return CornerArtStyle()
            fun number(key: String) = if (o.has(key)) o.optDouble(key).toFloat() else null
            return CornerArtStyle(
                o.optBoolean("hidden"),
                Corner.entries.firstOrNull { it.name == o.optString("corner") } ?: Corner.BottomRight,
                o.optDouble("scale", 1.0).toFloat(),
                number("opacity"),
                number("insetX"),
                number("insetY"),
                o.optString("css").ifEmpty { null },
            )
        }
    }

    fun save(context: Context, themeId: String) {
        val all = all(context)
        if (this == CornerArtStyle()) all.remove(themeId) else all.put(themeId, JSONObject()
            .put("hidden", hidden).put("corner", corner.name).put("scale", scale.toDouble())
            .apply {
                opacity?.let { put("opacity", it.toDouble()) }
                insetX?.let { put("insetX", it.toDouble()) }
                insetY?.let { put("insetY", it.toDouble()) }
                css?.let { put("css", it) }
            })
        prefs(context).edit().putString("art", all.toString()).apply()
        revision.intValue++
    }
}

/** The current theme's picture in its corner, filling the space it is given (behind the app). */
@Composable
fun CornerArt(model: AppModel, modifier: Modifier = Modifier) {
    val theme = model.themes.current ?: return
    // A public theme's comes on its own: the list has no pictures. It outlasts this screen: it is kept with the list.
    if (theme.shared && theme.logo == null) LaunchedEffect(theme.id) { model.launch { model.themes.fetchLogoInUse(model.client) } }
    val logo = theme.logo ?: return
    val context = LocalContext.current
    CornerArtStyle.revision.intValue
    val style = CornerArtStyle.load(context, theme.id)
    if (style.hidden) return
    BoxWithConstraints(modifier.fillMaxSize()) {
        // A built-in theme's own scaling: the Tinker orb is small and tucked into the corner.
        val tuck = theme.logoScale?.toFloat() ?: 1f
        val w = minOf(300.dp, maxWidth * 0.46f) * style.scale * tuck
        val h = minOf(180.dp, maxHeight * 0.3f) * style.scale * tuck
        val inset = if (tuck < 1f) 0f else 24f
        LogoImage(
            logo, style.opacity ?: theme.logoOpacity?.toFloat() ?: 0.9f,
            Modifier.align(style.corner.alignment)
                .padding(horizontal = (style.insetX ?: inset).dp, vertical = (style.insetY ?: inset).dp).size(w, h),
            style.css?.takeIf { CornerArtStyle.validCss(it) }?.trim()?.ifEmpty { null },
        )
    }
}

/** A `data:` image: raster ones directly, SVG (or any picture with extra CSS, `css`) through a
 *  small web view that takes no touches. (The SVG's strength is set in its page: a web view in a
 *  translucent layer draws nothing.) */
@SuppressLint("ClickableViewAccessibility")
@Composable
private fun LogoImage(dataUri: String, opacity: Float, modifier: Modifier, css: String? = null) {
    val svgUri = dataUri.startsWith("data:image/svg+xml")
    if (svgUri || css != null) {
        val extra = css ?: ""
        val svg = remember(dataUri) {
            if (svgUri) runCatching { Base64.decode(dataUri.substringAfter(','), Base64.DEFAULT).decodeToString() }.getOrNull() else null
        }
        val page = if (svgUri) {
            if (!Regex("^data:image/svg\\+xml;base64,[A-Za-z0-9+/=]+$").matches(dataUri) || svg == null) return
            // The SVG itself in the page (the engine checked the ones made here: no scripts, no external
            // references; the web view below runs and fetches nothing anyway: a public theme's is someone else's).
            // Pinned to the view: percentage heights resolve to nothing in a page this small.
            "<!doctype html><meta name=viewport content='width=device-width'><style>html,body{margin:0;background:transparent;overflow:hidden}" +
                "svg{position:fixed;inset:0;width:100%;height:100%;opacity:$opacity;$extra}</style>$svg"
        } else {
            if (!Regex("^data:image/(png|jpeg|gif|webp);base64,[A-Za-z0-9+/=]+$").matches(dataUri)) return
            "<!doctype html><meta name=viewport content='width=device-width'><style>html,body{margin:0;background:transparent;overflow:hidden}" +
                "img{position:fixed;inset:0;width:100%;height:100%;object-fit:contain;opacity:$opacity;$extra}</style><img src=\"$dataUri\">"
        }
        AndroidView(
            modifier = modifier,
            factory = { ctx ->
                WebView(ctx).apply {
                    setBackgroundColor(AndroidColor.TRANSPARENT)
                    isVerticalScrollBarEnabled = false
                    isHorizontalScrollBarEnabled = false
                    settings.allowFileAccess = false
                    settings.blockNetworkLoads = true
                    setOnTouchListener { _, _ -> true }
                    importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO
                    tag = page
                    loadDataWithBaseURL(null, page, "text/html", "utf-8", null)
                }
            },
            // A new strength (Settings) loads the page again.
            update = { if (it.tag != page) { it.tag = page; it.loadDataWithBaseURL(null, page, "text/html", "utf-8", null) } },
            onRelease = { it.destroy() },
        )
    } else {
        val image = remember(dataUri) {
            runCatching {
                val bytes = Base64.decode(dataUri.substringAfter(','), Base64.DEFAULT)
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
            }.getOrNull()
        } ?: return
        Image(image, contentDescription = null, modifier = modifier.alpha(opacity), contentScale = ContentScale.Fit)
    }
}

/** Settings → Theme: show or hide the current theme's picture, its corner, size and strength (the desktop's /art). */
@Composable
fun CornerArtSettings(model: AppModel) {
    val theme = model.themes.current ?: return
    if (theme.logo == null) return
    val context = LocalContext.current
    var style by remember(theme.id) { mutableStateOf(CornerArtStyle.load(context, theme.id)) }
    var css by remember(theme.id) { mutableStateOf(style.css ?: "") }
    val set = { s: CornerArtStyle -> style = s; s.save(context, theme.id) }
    Column {
        ListItem(
            modifier = Modifier.clickable { set(style.copy(hidden = !style.hidden)) },
            headlineContent = { Text(tr("Show")) },
            trailingContent = { Switch(!style.hidden, { set(style.copy(hidden = !it)) }) },
        )
        Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (c in CornerArtStyle.Corner.entries) {
                FilterChip(selected = style.corner == c, onClick = { set(style.copy(corner = c)) }, label = { Text(tr(c.label)) })
            }
        }
        ListItem(
            headlineContent = { Text(tr("Size")) },
            supportingContent = { Slider(style.scale, { style = style.copy(scale = it) }, valueRange = 0.3f..2f, onValueChangeFinished = { set(style) }) },
        )
        ListItem(
            headlineContent = { Text(tr("Strength")) },
            supportingContent = {
                Slider(style.opacity ?: theme.logoOpacity?.toFloat() ?: 0.9f, { style = style.copy(opacity = it) },
                    valueRange = 0.1f..1f, onValueChangeFinished = { set(style) })
            },
        )
        ListItem(
            headlineContent = { Text(tr("Horizontal distance")) },
            supportingContent = { Slider(style.insetX ?: 24f, { style = style.copy(insetX = it) }, valueRange = 0f..160f, onValueChangeFinished = { set(style) }) },
        )
        ListItem(
            headlineContent = { Text(tr("Vertical distance")) },
            supportingContent = { Slider(style.insetY ?: 24f, { style = style.copy(insetY = it) }, valueRange = 0f..160f, onValueChangeFinished = { set(style) }) },
        )
        Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(tr("Extra CSS for the picture (declarations only)"), style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            OutlinedTextField(
                css, { typed ->
                    css = typed
                    // Kept only once it is valid, as the desktop's Save refuses it.
                    val t = typed.trim()
                    if (CornerArtStyle.validCss(t)) set(style.copy(css = t.ifEmpty { null }))
                },
                Modifier.fillMaxWidth(), placeholder = { Text("filter: grayscale(1);") },
                textStyle = LocalTextStyle.current.copy(fontFamily = FontFamily.Monospace),
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
            )
            if (!CornerArtStyle.validCss(css)) {
                Text(tr("Only declarations such as filter: grayscale(1); — no braces, @ rules, < > or \\."),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
        }
        Box(Modifier.padding(horizontal = 8.dp)) {
            TextButton(onClick = { css = ""; set(CornerArtStyle()) }) { Text(tr("Theme default")) }
        }
    }
}
