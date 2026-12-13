package com.gepsoft.tinker

import android.text.format.DateUtils
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AccountCircle
import androidx.compose.material.icons.filled.Clear
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The library: search and the apps, newest first (LibraryViews.swift's AppList). */
@OptIn(ExperimentalMaterial3Api::class, androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
fun AppList(model: AppModel, onOpen: (AppSummary) -> Unit, modifier: Modifier = Modifier) {
    var search by rememberSaveable { mutableStateOf("") }
    val q = search.trim()
    val filtered = if (q.isEmpty()) model.apps else model.apps.filter {
        it.title.contains(q, ignoreCase = true) || it.prompt.contains(q, ignoreCase = true)
    }

    Column(modifier.fillMaxSize()) {
        OutlinedTextField(
            value = search, onValueChange = { search = it },
            placeholder = { Text(tr("Search apps")) }, singleLine = true,
            leadingIcon = { Icon(Icons.Default.Search, contentDescription = null) },
            trailingIcon = {
                if (search.isNotEmpty()) {
                    IconButton(onClick = { search = "" }) { Icon(Icons.Default.Clear, contentDescription = tr("Clear search")) }
                }
            },
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
        )
        if (model.offline) {
            Text(
                tr("Offline: the apps kept on this device"),
                Modifier.fillMaxWidth().padding(bottom = 6.dp), textAlign = TextAlign.Center,
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        PullToRefreshBox(isRefreshing = model.isRefreshing, onRefresh = { model.refresh() }, modifier = Modifier.fillMaxSize()) {
            when {
                model.apps.isEmpty() && model.listError != null -> Message(
                    tr("Could not load apps"), model.listError!!, warning = true,
                    action = tr("Try again") to { model.refresh() },
                )
                model.apps.isEmpty() && model.isRefreshing -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
                model.apps.isEmpty() -> Message(tr("No apps yet"), tr("Apps you make in Tinker appear here."))
                filtered.isEmpty() -> Message(tr("No results"), tr("Nothing matches “%@”.", q))
                else -> LazyColumn(Modifier.fillMaxSize()) {
                    items(filtered, key = { it.id }) { app ->
                        var menu by remember { mutableStateOf(false) }
                        Box {
                            DropdownMenu(menu, { menu = false }) { AppMenuItems(model, app) { menu = false } }
                        }
                        ListItem(
                            modifier = Modifier.combinedClickable(onClick = { onOpen(app) }, onLongClick = { menu = true }),
                            leadingContent = {
                                AppPicture(app.title.ifEmpty { tr("Untitled") }, model.thumbs[app.id], Modifier.width(72.dp), corner = 8.dp)
                            },
                            headlineContent = { Text(app.title.ifEmpty { tr("Untitled") }, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                            supportingContent = {
                                Column {
                                    if (app.prompt.isNotEmpty()) Text(app.prompt, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                    Text(
                                        DateUtils.getRelativeTimeSpanString(
                                            app.lastUsedAt * 1000, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS,
                                        ).toString(),
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.outline,
                                    )
                                }
                            },
                        )
                        HorizontalDivider()
                    }
                }
            }
        }
    }
}

/** An app's picture until it has one: a tile coloured from its title, with its initial. */
@Composable
fun AppTile(title: String, size: Dp = 44.dp) {
    val hue = ((title.hashCode() % 360) + 360) % 360
    Box(
        Modifier.size(size).clip(RoundedCornerShape(size / 4)).background(Color.hsv(hue.toFloat(), 0.45f, 0.75f)),
        Alignment.Center,
    ) {
        Text(
            title.trim().firstOrNull()?.uppercase() ?: "?",
            color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = (size.value * 0.42f).sp,
        )
    }
}

/** The account: who is signed in, and Sign out (AccountMenu in LibraryViews.swift). */
@Composable
fun AccountMenu(model: AppModel) {
    var menu by remember { mutableStateOf(false) }
    var confirmSignOut by remember { mutableStateOf(false) }
    Box {
        IconButton(onClick = { menu = true }) {
            Icon(Icons.Default.AccountCircle, contentDescription = tr("Account"))
        }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            val who = if (model.onDevice) tr("Library on this device") else model.user?.let { u ->
                if (u.name.isEmpty()) u.email else "${u.name} · ${u.email}"
            }
            who?.let { DropdownMenuItem(text = { Text(it) }, onClick = {}, enabled = false) }
            DropdownMenuItem(text = { Text(tr("Model and settings")) }, onClick = { menu = false; model.workbench.showSettings = true })
            if (model.onDevice) {
                DropdownMenuItem(text = { Text(tr("Use a Tinker server…")) }, onClick = { menu = false; confirmSignOut = true })
            } else {
                DropdownMenuItem(
                    text = { Text(tr("Sign out"), color = MaterialTheme.colorScheme.error) },
                    onClick = { menu = false; confirmSignOut = true },
                )
            }
        }
    }
    if (confirmSignOut) {
        AlertDialog(
            onDismissRequest = { confirmSignOut = false },
            title = { Text(if (model.onDevice) tr("Use a Tinker server?") else tr("Sign out of Tinker?")) },
            text = if (model.onDevice) {
                {
                    Text(
                        tr("The apps on this device stay here, and come back when you choose to use Tinker without a server again. To take them to a server, export the library in Settings and add it there."),
                    )
                }
            } else null,
            confirmButton = {
                TextButton(onClick = { confirmSignOut = false; model.signOut() }) {
                    Text(if (model.onDevice) tr("Go to sign-in") else tr("Sign out"))
                }
            },
            dismissButton = { TextButton(onClick = { confirmSignOut = false }) { Text(tr("Cancel")) } },
        )
    }
}

@Composable
fun Message(title: String, text: String, warning: Boolean = false, action: Pair<String, () -> Unit>? = null) {
    Column(
        Modifier.fillMaxSize().padding(32.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        if (warning) Icon(Icons.Default.Warning, contentDescription = null, tint = MaterialTheme.colorScheme.error)
        Text(title, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
        Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center, modifier = Modifier.padding(top = 4.dp))
        if (action != null) Button(onClick = action.second, modifier = Modifier.padding(top = 16.dp)) { Text(action.first) }
    }
}
