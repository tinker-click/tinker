package com.gepsoft.tinker

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.clarifierCheck

// Two screens of Settings the desktop has as cards: the classification model set up on this device
// (/classification-login, ui/js/commands/account.js) and the hosts allowed for good
// (View > Allowed domains, ui/js/commands/allowed-domains.js).

/** What the card starts with: TypeSafe's Jev. Every field can be changed, for any provider with the same API. */
private val JEV = OwnClarifierLogin("TypeSafe's Jev", "https://api.typesafe.ai", "jev-latest")

/** Time the login being set up has to answer. */
private const val CHECK_WAIT_MS = 10_000UL

/** It must answer a small question first: nothing is saved if it does not. A key left empty keeps the stored one. */
@Composable
internal fun ClassificationPage(model: AppModel, done: () -> Unit) {
    val config = model.config
    val stored = config.ownClarifierLogin
    val start = stored ?: JEV
    var name by remember { mutableStateOf(start.name) }
    var key by remember { mutableStateOf("") }
    var endpoint by remember { mutableStateOf(start.endpoint) }
    var modelId by remember { mutableStateOf(start.model) }
    var checking by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()

    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(tr("The model that reads each request first, to pick the questions, the prompt and the tools."))
        OutlinedTextField(name, { name = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Name")) })
        OutlinedTextField(
            key, { key = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("API key")) },
            placeholder = if (stored != null) ({ Text(tr("Leave empty to keep the stored key")) }) else null,
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
        )
        OutlinedTextField(
            endpoint, { endpoint = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Address")) },
            placeholder = { Text(JEV.endpoint) },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false),
        )
        OutlinedTextField(
            modelId, { modelId = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text(tr("Model id")) },
            placeholder = { Text(JEV.model) }, keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
        )
        Text(
            tr("Keys stay encrypted on this device. Each request's text is sent to this address, which must answer TypeSafe's /v1/systemone API."),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(
                enabled = !checking && name.isNotBlank() && endpoint.isNotBlank() && modelId.isNotBlank(),
                onClick = {
                    val address = endpoint.trim().trimEnd('/').removeSuffix("/v1").trimEnd('/')
                    if (listOf("https://", "http://").none { address.startsWith(it) && address.length > it.length }) {
                        error = tr("Enter the address as a web address, e.g. https://api.typesafe.ai")
                        return@Button
                    }
                    val typed = key.trim().ifEmpty { null }
                    // A stored key goes only to the address it was entered for.
                    val saved = if (stored?.endpoint == address) config.clarifierKey() else null
                    val use = typed ?: saved
                    if (use == null) {
                        error = if (stored != null) tr("The address changed: enter the API key again.") else tr("Enter the API key.")
                        return@Button
                    }
                    checking = true
                    error = null
                    scope.launch {
                        try {
                            clarifierCheck(address, use, modelId.trim(), CHECK_WAIT_MS)
                            if (model.setOwnClarifier(OwnClarifierLogin(name.trim(), address, modelId.trim()), typed)) {
                                model.show(tr("Connected to %@.", name.trim()))
                                done()
                            } else {
                                error = tr("Could not save it")
                            }
                        } catch (e: CoreException) {
                            error = tr("Could not connect: %@", e.describe())
                        } finally {
                            checking = false
                        }
                    }
                },
            ) { Text(tr("Connect")) }
            if (checking) {
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                Text(tr("Checking the connection…"), style = MaterialTheme.typography.bodySmall)
            }
            if (stored != null && !checking) {
                OutlinedButton(onClick = {
                    model.setOwnClarifier(null, null)
                    model.show(tr("Logged out of %@.", stored.name))
                    done()
                }) { Text(tr("Log out")) }
            }
        }
    }
}

/** The hosts whose web requests and pages open without asking. */
@Composable
internal fun AllowedDomainsPage(model: AppModel) {
    var hosts by remember { mutableStateOf<List<String>?>(null) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(Unit) {
        hosts = runCatching { model.call { it.allowedHosts() } }.getOrDefault(emptySet()).sorted()
    }
    LazyColumn(Modifier.fillMaxWidth()) {
        item {
            Text(
                tr("Web requests and pages on these hosts open without asking."),
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        val list = hosts
        if (list != null && list.isEmpty()) item { ListItem(headlineContent = { Text(tr("None")) }) }
        items(list ?: emptyList(), key = { it }) { host ->
            ListItem(
                headlineContent = { Text(host) },
                trailingContent = {
                    TextButton(onClick = {
                        scope.launch {
                            model.perform(tr("Could not delete it")) {
                                model.call { it.removeHost(host) }
                                model.allowedHosts?.remove(host)
                                hosts = hosts?.minus(host)
                            }
                        }
                    }) { Text(tr("Delete")) }
                },
            )
        }
    }
}
