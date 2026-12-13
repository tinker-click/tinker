package com.gepsoft.tinker

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import uniffi.tinker_ffi.CoreException
import uniffi.tinker_ffi.StoredValue
import uniffi.tinker_ffi.vaultMetaKeys
import uniffi.tinker_ffi.vaultNewKey
import uniffi.tinker_ffi.vaultNewPassword
import uniffi.tinker_ffi.vaultPasswordKey
import uniffi.tinker_ffi.vaultReseal

// The vault (the desktop's /security, src-tauri/src/vault.rs, in its format: ffi/src/vault.rs;
// Security.swift): the connectors' secrets are sealed in the library with a key kept encrypted on
// this device, or with one a password gives, whose salt and check value the library keeps. With a
// password the same library opens on every device and on the desktop; with the device's key each
// device has its own, so a secret saved elsewhere has to be entered again here.

class VaultStore(private val store: SecureStore) {
    enum class Mode { Device, Password }

    var mode by mutableStateOf(Mode.Device); private set
    /** The key, base64: null while a password has not been entered (or nothing is loaded). */
    var key by mutableStateOf<String?>(null); private set
    var loaded by mutableStateOf(false); private set

    val locked get() = loaded && key == null

    private val keys = vaultMetaKeys()
    /** The encrypted store's entry of this library's device key. */
    private var account = ""

    /** Read the library's mode; with the device's key it is there at once (made the first time). */
    suspend fun load(model: AppModel) {
        account = if (model.onDevice) "vault-key:device" else "vault-key:${model.serverUrl}|${model.user?.email ?: ""}"
        val stored = runCatching { model.call { it.metaGet(keys.mode) } }.getOrNull()
        mode = if (stored == "password") Mode.Password else Mode.Device
        key = if (mode == Mode.Device) deviceKey() else null
        loaded = true
        model.privacy.setKey(key)
    }

    fun forget(model: AppModel) {
        key = null
        loaded = false
        model.privacy.setKey(null)
    }

    private fun deviceKey(): String {
        store.get(account)?.let { return it }
        val made = vaultNewKey()
        store.set(account, made)
        return made
    }

    private suspend fun passwordKey(model: AppModel, password: String): String {
        val salt = model.call { it.metaGet(keys.salt) }
        val check = model.call { it.metaGet(keys.check) }
        return engine { vaultPasswordKey(salt, check, password) }
    }

    suspend fun unlock(model: AppModel, password: String) {
        if (mode != Mode.Password) return
        key = passwordKey(model, password)
        model.privacy.setKey(key)
        model.data.load(model)
    }

    /** Every connector secret sealed with `old` sealed again with `new`. */
    private suspend fun reseal(model: AppModel, old: String, new: String) {
        for (state in model.data.states(model)) {
            val rows = state.values.filter { it.secret }
            if (rows.isEmpty()) continue
            // A secret this key cannot open (saved on another device) is left as it is.
            val resealed = rows.mapNotNull { row ->
                runCatching { vaultReseal(old, new, "${state.id}/${row.key}", row.value) }.getOrNull()?.let { StoredValue(row.key, it, true) }
            }
            model.data.write(model, state.id, resealed)
        }
    }

    /** Switch to a password, or change it (`current` is the one set, when there is one). */
    suspend fun setPassword(model: AppModel, current: String, new: String) {
        val made = engine { vaultNewPassword(new) }
        val old = if (mode == Mode.Password) passwordKey(model, current) else deviceKey()
        reseal(model, old, made.key)
        model.call { c ->
            c.metaSet(keys.salt, made.salt)
            c.metaSet(keys.check, made.check)
            c.metaSet(keys.mode, "password")
        }
        mode = Mode.Password
        key = made.key
        model.privacy.setKey(key)
        model.data.load(model)
    }

    /** Back to this device's key; needs the password. */
    suspend fun removePassword(model: AppModel, current: String) {
        if (mode != Mode.Password) return
        val old = passwordKey(model, current)
        val new = deviceKey()
        reseal(model, old, new)
        model.call { c ->
            // The desktop's word for a key kept by the device.
            c.metaSet(keys.mode, "keychain")
            c.metaDelete(keys.salt)
            c.metaDelete(keys.check)
        }
        mode = Mode.Device
        key = new
        model.privacy.setKey(key)
        model.data.load(model)
    }

    /** For a forgotten password: every saved connector goes (their secrets can't be opened), and the password. */
    suspend fun reset(model: AppModel) {
        model.call { c ->
            c.rpcJson("delete_all_connectors")
            for (k in listOf(keys.mode, keys.salt, keys.check)) c.metaDelete(k)
        }
        load(model)
        model.data.load(model)
    }

    private fun <T> engine(work: () -> T): T = try { work() } catch (e: CoreException) { throw ApiError.Server(e.describe()) }
}

/** `/security`: where the key comes from, and the password. */
@Composable
fun SecurityView(model: AppModel) {
    val vault = model.vault
    var current by remember { mutableStateOf("") }
    var new by remember { mutableStateOf("") }
    var again by remember { mutableStateOf("") }
    var unlocking by remember { mutableStateOf("") }
    var working by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var confirmingReset by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    fun run(work: suspend () -> Unit) {
        working = true
        error = null
        scope.launch {
            try { work() } catch (e: ApiError) { error = e.message } finally { working = false }
        }
    }
    val password = vault.mode == VaultStore.Mode.Password

    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(tr("Secrets are sealed with"), Modifier.weight(1f))
            Text(if (password) tr("A password") else tr("This device's encrypted store"), fontWeight = FontWeight.SemiBold)
        }
        if (vault.locked) Text(tr("Locked"), color = MaterialTheme.colorScheme.error, fontWeight = FontWeight.SemiBold)
        VaultNote(
            if (password) tr("Connector passwords and tokens are sealed with a key your password gives. The same library opens with it on your other devices and on the desktop.")
            else tr("Connector passwords and tokens are sealed with a key kept encrypted on this device. Set a password to open them on your other devices and on the desktop too."),
        )
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
        if (vault.locked) {
            VaultHeading(tr("Unlock"))
            VaultSecret(unlocking, { unlocking = it }, tr("Password"))
            Button(enabled = !working && unlocking.isNotEmpty(), onClick = {
                run { vault.unlock(model, unlocking); unlocking = "" }
            }) { Text(tr("Unlock")) }
        }
        VaultHeading(tr("Password"))
        if (password) VaultSecret(current, { current = it }, tr("Current password"))
        VaultSecret(new, { new = it }, tr("New password"))
        VaultSecret(again, { again = it }, tr("New password again"))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(enabled = !working && new.isNotEmpty(), onClick = {
                if (new != again) {
                    error = tr("The two new passwords are not the same.")
                    return@Button
                }
                run {
                    vault.setPassword(model, current, new)
                    current = ""; new = ""; again = ""
                    model.show(tr("The vault has a password now."))
                }
            }) { Text(if (password) tr("Change the password") else tr("Set a password")) }
            if (password) {
                OutlinedButton(enabled = !working && current.isNotEmpty(), onClick = {
                    run {
                        vault.removePassword(model, current)
                        current = ""
                        model.show(tr("Secrets are sealed with this device's key again."))
                    }
                }) { Text(tr("Remove the password")) }
            }
        }
        VaultNote(tr("At least 8 characters. It is never stored: forget it and the saved connectors have to be set up again."))
        TextButton(onClick = { confirmingReset = true }) { Text(tr("Forgot the password…"), color = MaterialTheme.colorScheme.error) }
    }
    if (confirmingReset) {
        AlertDialog(
            onDismissRequest = { confirmingReset = false },
            title = { Text(tr("Delete every saved connector?")) },
            text = { Text(tr("Their passwords and tokens cannot be opened without the password. Your apps and files stay.")) },
            confirmButton = {
                TextButton(onClick = { confirmingReset = false; run { vault.reset(model) } }) {
                    Text(tr("Delete them and the password"), color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = { confirmingReset = false }) { Text(tr("Cancel")) } },
        )
    }
}

@Composable
private fun VaultSecret(value: String, change: (String) -> Unit, label: String) {
    OutlinedTextField(
        value, change, Modifier.fillMaxWidth(), singleLine = true, label = { Text(label) },
        visualTransformation = PasswordVisualTransformation(),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
    )
}

@Composable
private fun VaultHeading(text: String) {
    Text(text.uppercase(), Modifier.padding(top = 8.dp), style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun VaultNote(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}
