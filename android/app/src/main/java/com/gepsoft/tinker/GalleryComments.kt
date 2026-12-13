package com.gepsoft.tinker

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties

// A comments button on each Discover app that shows everything people said about it
// (GalleryComments.swift; the desktop's ui/js/commands/discover.js `comments`), without
// opening the app's page.

/** A speech bubble (Material's "chat bubble outline"; the core icons have none). */
private val SpeechBubble: ImageVector by lazy {
    ImageVector.Builder("SpeechBubble", 24.dp, 24.dp, 24f, 24f).addPath(
        addPathNodes("M20,2H4c-1.1,0 -2,0.9 -2,2v18l4,-4h14c1.1,0 2,-0.9 2,-2V4c0,-1.1 -0.9,-2 -2,-2zM20,16H6l-2,2V4h16v12z"),
        fill = SolidColor(Color.Black),
    ).build()
}

/** The speech bubble on a gallery tile or row; it opens the app's comments. `background`:
 *  on a tile's picture, a round backing so it shows on any picture. */
@Composable
fun CommentsButton(model: AppModel, app: PublicApp, modifier: Modifier = Modifier, background: Boolean = false) {
    if (!model.ratingsOn) return
    var showing by remember(app.key) { mutableStateOf(false) }
    val backing = if (background) Modifier.padding(8.dp).size(34.dp) else Modifier
    Surface(modifier.then(backing), shape = CircleShape, color = if (background) MaterialTheme.colorScheme.surface.copy(alpha = 0.85f) else Color.Transparent) {
        IconButton(onClick = { showing = true }, Modifier.size(34.dp)) {
            Icon(SpeechBubble, contentDescription = tr("Show comments"), Modifier.size(18.dp))
        }
    }
    if (showing) CommentsDialog(model, app) { showing = false }
}

/** Every comment left on one app, with its average. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CommentsDialog(model: AppModel, app: PublicApp, dismiss: () -> Unit) {
    var ratings by remember(app.key) { mutableStateOf<List<AppRating>?>(null) }
    var error by remember(app.key) { mutableStateOf<String?>(null) }
    LaunchedEffect(app.key) {
        try { ratings = model.call { it.ratings(app.owner, app.appId) } } catch (e: ApiError) { error = e.message }
    }
    /** The ratings that came with words. */
    val said = (ratings ?: emptyList()).filter { it.comment.isNotBlank() }
    Dialog(onDismissRequest = dismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Surface(Modifier.widthIn(max = 560.dp).fillMaxWidth(0.94f).fillMaxSize(0.7f), shape = RoundedCornerShape(22.dp)) {
            Scaffold(
                topBar = {
                    TopAppBar(
                        title = { Text(app.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        actions = { TextButton(onClick = dismiss) { Text(tr("Done")) } },
                    )
                },
            ) { padding ->
                Box(Modifier.padding(padding).fillMaxSize()) {
                    when {
                        error != null -> Message(tr("Could not load the comments"), error!!, warning = true)
                        ratings == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
                        else -> LazyColumn(Modifier.fillMaxSize()) {
                            if (app.ratings > 0) item {
                                Row(Modifier.padding(horizontal = 20.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                                    Stars(app.rating, 14)
                                    Text(
                                        "  ${"%.1f".format(app.rating)} (${app.ratings})",
                                        style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                                HorizontalDivider()
                            }
                            items(said) { r ->
                                Column(Modifier.padding(horizontal = 20.dp, vertical = 8.dp)) {
                                    Row(verticalAlignment = Alignment.CenterVertically) {
                                        Text(if (r.mine) tr("You") else r.userName, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                                        Spacer(Modifier.size(6.dp))
                                        Stars(r.stars.toDouble(), 11)
                                        Spacer(Modifier.weight(1f))
                                        if (r.updated > 0) {
                                            Text(relative(r.updated), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                        }
                                    }
                                    Text(r.comment, style = MaterialTheme.typography.bodyMedium)
                                }
                                HorizontalDivider()
                            }
                            if (said.isEmpty()) item {
                                Box(Modifier.fillMaxWidth().padding(32.dp), Alignment.Center) {
                                    Text(tr("No comments yet."), color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
