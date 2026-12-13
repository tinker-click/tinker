package com.gepsoft.tinker

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

// Public themes in Settings → Theme (Themes.swift's ThemePicker): make a theme you made
// public, so other people on the server can use it, or private again; and the themes
// other people made public, kept on this device so one in use works offline.

/** What a theme row says under the name: what it is, whether it is public. Who made it has a line of its own. */
fun themeDetail(theme: Theme): String =
    listOfNotNull(theme.about, if (theme.isPublic) tr("Public") else null)
        .filter { it.isNotEmpty() }.joinToString(" · ")

/** Make one of your themes public, or private again (an item of its menu). */
@Composable
fun ThemePublicItem(model: AppModel, theme: Theme, close: () -> Unit) {
    DropdownMenuItem(
        text = { Text(if (theme.isPublic) tr("Make private") else tr("Make public")) },
        onClick = {
            close()
            model.launch {
                if (model.themes.setPublic(theme.id, !theme.isPublic, model.client)) {
                    model.show(
                        if (theme.isPublic) tr("%@ is private again.", theme.name)
                        else tr("%@ is public. Other people on this server can use it.", theme.name),
                    )
                }
            }
        },
    )
}

/** The themes other people on the server made public, under their heading. */
fun LazyListScope.sharedThemes(model: AppModel) {
    val store = model.themes
    item(key = "shared-header") {
        Text(
            tr("Shared by other people").uppercase(), Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 6.dp),
            style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
    items(store.sharedThemes, key = { it.id }) { theme ->
        val chosen = theme.id == store.current?.id
        ListItem(
            modifier = Modifier.clip(RoundedCornerShape(12.dp)).clickable {
                store.select(theme.id)
                model.launch { store.fetchLogoInUse(model.client) }
            },
            leadingContent = { Swatches(theme) },
            headlineContent = { Text(theme.name, fontWeight = if (chosen) FontWeight.SemiBold else FontWeight.Normal) },
            supportingContent = {
                Column {
                    themeDetail(theme).takeIf { it.isNotEmpty() }?.let { Text(it, maxLines = 2, overflow = TextOverflow.Ellipsis) }
                    theme.owner?.takeIf { it.isNotEmpty() }?.let { Text(tr("By %@", it), maxLines = 2, overflow = TextOverflow.Ellipsis) }
                }
            },
            trailingContent = { if (chosen) Icon(Icons.Default.Check, contentDescription = tr("In use"), tint = MaterialTheme.colorScheme.primary) },
        )
    }
    val note = when {
        store.sharedThemes.isEmpty() && store.sharedFailed -> tr("The themes other people shared could not be loaded.")
        store.sharedThemes.isEmpty() && store.sharedLoaded -> tr("Nobody has made a theme public yet.")
        store.sharedThemes.isEmpty() -> tr("Loading the themes other people shared…")
        store.sharedFailed -> tr("The themes other people shared could not be loaded.")
        else -> null
    }
    if (note != null) item(key = "shared-footer") {
        Text(
            note, Modifier.padding(horizontal = 16.dp, vertical = 4.dp), style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
