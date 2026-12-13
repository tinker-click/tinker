package com.gepsoft.tinker

import android.content.Context
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.text.KeyboardOptions
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.text.NumberFormat
import java.time.LocalDate
import java.time.YearMonth
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

// /my-account (the desktop's View > My account…, ui/js/commands/my-account.js and account-rows.js): who is signed
// in, their credit with Add credit, what they used of the model, and their data: a copy of all of it, the privacy
// log and notice, sending error reports, and deleting their apps, their files or the whole account (the GDPR's
// rights of access, portability and erasure; App Review's 5.1.1(v)). With the library on the device there is no
// account, credit or usage, and the copy is the library itself. The out-of-credit card and the pack list
// (CreditChrome) share the credit and usage rows.

/** The role's name, as the desktop's `role.*`. */
private fun Role.label(): String = when (this) {
    Role.Administrator -> tr("Administrator")
    Role.PowerUser -> tr("Power user")
    Role.VerifiedUser -> tr("Verified user")
    Role.User -> tr("User")
    Role.Guest -> tr("Guest")
}

private fun calls(n: Int) = if (n == 1) tr("1 request") else tr("%lld requests", n)

private fun savedApps(n: Int) = if (n == 1) tr("1 saved app") else tr("%lld saved apps", n)

private val locale: Locale get() = Locale.forLanguageTag(Strings.language)

private fun num(n: Long): String = NumberFormat.getIntegerInstance(locale).format(n)

/** "2026-11" as the month's name in the interface language. */
private fun monthName(ym: String): String = runCatching {
    YearMonth.parse(ym).format(DateTimeFormatter.ofPattern("LLLL yyyy", locale)).replaceFirstChar { it.titlecase(locale) }
}.getOrDefault(ym)

// MARK: the account's data

/** A ZIP with all of the person's data, for the share sheet (save it, send it): `library.sqlite`, the whole
 *  library, and `account.json`, all the server keeps about them besides (the desktop's `export_my_data`). */
suspend fun AppModel.downloadMyData() {
    val (library, account) = if (onDevice) {
        call { it.exportLibrary() } to JSONObject().put("library", "on this device")
            .put("note", "The library is on this device; nothing about you is kept on a server.").toString(2)
    } else {
        call { it.accountLibrary() } to pretty(call { it.accountData() })
    }
    val context: Context = getApplication()
    val file = withContext(Dispatchers.IO) {
        val dir = File(context.cacheDir, "export").apply { mkdirs() }
        File(dir, "tinker-my-data-${LocalDate.now(ZoneOffset.UTC)}.zip").apply {
            ZipOutputStream(outputStream()).use { z ->
                z.putNextEntry(ZipEntry("account.json"))
                z.write(account.toByteArray())
                z.closeEntry()
                z.putNextEntry(ZipEntry("library.sqlite"))
                z.write(library)
                z.closeEntry()
            }
        }
    }
    shareFile(context, file, "application/zip")
}

/** Delete every saved app, for good (the desktop's `clear_library`); the stages showing them start afresh. */
suspend fun AppModel.clearApps() {
    call { it.rpcJson("clear_apps") }
    refreshNow()
    reloadStages()
}

// MARK: rows

/** One row of a group: a title, a line under it, and an optional button (the desktop's `row`). */
@Composable
private fun AccountRow(
    title: String, desc: String?, button: String? = null, primary: Boolean = false, danger: Boolean = false,
    enabled: Boolean = true, onClick: () -> Unit = {},
) {
    ListItem(
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        headlineContent = { Text(title) },
        supportingContent = desc?.takeIf { it.isNotEmpty() }?.let { { Text(it) } },
        trailingContent = button?.let {
            {
                if (primary) Button(onClick = onClick, enabled = enabled) { Text(it) }
                else TextButton(onClick = onClick, enabled = enabled) {
                    Text(it, color = if (danger && enabled) MaterialTheme.colorScheme.error else Color.Unspecified)
                }
            }
        },
    )
}

/** A titled group of rows, with an optional note under the title (the desktop's `group`). */
private fun LazyListScope.group(key: String, title: String, note: String? = null, content: @Composable () -> Unit) {
    item(key = key) {
        Column(Modifier.padding(vertical = 8.dp)) {
            Header(title)
            note?.let { Note(it) }
            content()
        }
        HorizontalDivider(Modifier.padding(horizontal = 16.dp))
    }
}

/** The plan, and the credit with Add credit (the desktop's `creditRows`); what the last purchase did under them. */
@Composable
fun CreditRows(model: AppModel) {
    val credit = model.credit
    val b = credit.billing ?: return
    AccountRow(tr("Plan"), b.planLine)
    AccountRow("${tr("Credit")}: ${b.balance.ifEmpty { "—" }}", b.creditParts, tr("Add credit"), primary = true) {
        credit.note = null
        credit.showPacks = true
    }
    credit.note?.let { Note(it) }
}

/** The usage asked of the server: not yet, nothing counted (null), or what it said. */
private sealed interface Asked {
    data object Waiting : Asked
    data class Done(val usage: Usage?) : Asked
}

@Composable
private fun rememberUsage(model: AppModel): Asked {
    var asked by remember { mutableStateOf<Asked>(Asked.Waiting) }
    LaunchedEffect(Unit) { asked = Asked.Done(runCatching { model.call { it.accountUsage() } }.getOrNull()) }
    return asked
}

/** What the person used (the desktop's `usageRows`): this month by model and the months before, or with `week`
 *  the last seven days by model (this month's, from a server too old to say). */
@Composable
private fun UsageRows(asked: Asked, week: Boolean = false) {
    val label = if (week) tr("Last 7 days") else tr("This month")
    val usage = when (asked) {
        Asked.Waiting -> return AccountRow(label, tr("Counting…"))
        is Asked.Done -> asked.usage ?: return AccountRow(label, tr("This server does not count usage."))
    }
    val part = if (week) usage.week ?: usage.month else usage.month
    val title = if (part === usage.month) tr("This month") else label
    AccountRow("$title: ${part.cost}", calls(part.calls))
    for (m in part.models) {
        AccountRow(m.model, "${calls(m.calls)} · ${tr("%1\$@ tokens in, %2\$@ out", num(m.input), num(m.output))} · ${m.cost}")
    }
    if (!week) {
        val now = YearMonth.now(ZoneOffset.UTC).toString()
        val earlier = usage.months.dropWhile { it.first == now }.take(5)
        if (earlier.isNotEmpty()) {
            AccountRow(tr("Earlier months"), earlier.joinToString(" · ") { (month, cost) -> "${monthName(month)}: $cost" })
        }
    }
}

// MARK: My account

@Composable
fun MyAccountView(model: AppModel, close: () -> Unit) {
    val context = LocalContext.current
    val uriHandler = LocalUriHandler.current
    val credit = model.credit
    val usage = if (model.onDevice) Asked.Done(null) else rememberUsage(model)
    LaunchedEffect(Unit) { credit.refresh() }
    var clearing by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf(false) }
    var gathering by remember { mutableStateOf(false) }
    var dataNote by remember { mutableStateOf<String?>(null) }
    /** Changing the picture: under way, and what went wrong. */
    var pictureBusy by remember { mutableStateOf(false) }
    var pictureNote by remember { mutableStateOf<String?>(null) }
    fun changingPicture(work: suspend () -> Unit) {
        pictureBusy = true
        pictureNote = null
        model.launch {
            try { work() } catch (e: ApiError) { pictureNote = e.message }
            pictureBusy = false
        }
    }
    val pickPicture = rememberAvatarPicker { p ->
        if (p == null) pictureNote = tr("That picture could not be read.") else changingPicture { model.setAvatar(p) }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        group("account", tr("Account")) {
            val user = model.user
            if (model.onDevice || user == null) {
                AccountRow(tr("No account"), tr("The library is on this device. Nothing about you is kept on a server."))
            } else {
                AccountRow(listOf(user.name, user.email).filter { it.isNotEmpty() }.distinct().joinToString(" · "),
                    "${user.accountRole.label()} · ${model.serverUrl}")
                // The picture in the corner of the app: theirs, or their initials.
                ListItem(
                    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                    leadingContent = { Avatar(model.avatar, user.name, user.email, 48.dp) },
                    headlineContent = { Text(tr("Picture")) },
                    supportingContent = {
                        Column {
                            Text(tr("Your initials show when there is no picture."))
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                TextButton(onClick = { pickPicture() }, enabled = !pictureBusy) {
                                    Text(if (model.avatar == null) tr("Add picture") else tr("Change picture"))
                                }
                                if (model.avatar != null) {
                                    TextButton(onClick = { changingPicture { model.removeAvatar() } }, enabled = !pictureBusy) {
                                        Text(tr("Remove picture"))
                                    }
                                }
                                if (pictureBusy) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                            }
                        }
                    },
                )
                pictureNote?.let { Note(it) }
            }
        }
        if (credit.sells) group("credit", tr("Credit")) { CreditRows(model) }
        if (!model.onDevice) {
            group("usage", tr("Usage"), (usage as? Asked.Done)?.usage?.let { tr("What went through the Tinker server. A model provider you set up yourself bills you directly.") }) {
                UsageRows(usage)
            }
        }
        group("data", tr("Your data"), tr("Under the GDPR you may see, take away and erase your data.")) {
            AccountRow(
                tr("Download my data"),
                if (model.onDevice) tr("A ZIP with your whole library.") else tr("A ZIP with your whole library and everything the server keeps about you."),
                tr("Download"), enabled = !gathering,
            ) {
                gathering = true
                dataNote = tr("Gathering your data…")
                model.launch {
                    dataNote = try {
                        model.downloadMyData()
                        null
                    } catch (e: ApiError) {
                        e.message
                    } catch (e: java.io.IOException) {
                        e.message
                    }
                    gathering = false
                }
            }
            dataNote?.let { Note(it) }
            // The desktop shows it where /privacy-log is available: the Tools menu's.
            if (model.role.usesTools) {
                AccountRow(tr("Privacy log"), tr("See what was sent to the model while a database had privacy on"), tr("Open")) {
                    model.workbench.commandSheet = CommandSheet.PrivacyLog
                }
            }
            AccountRow(tr("Privacy notice"), tr("What Tinker does with your data, and your rights."), tr("Open")) {
                uriHandler.openUri(PRIVACY_NOTICE_URL)
            }
            // The same switch as Settings > Problems; a library on the device never reports.
            var reports by remember { mutableStateOf(!model.onDevice && ErrorReports.enabled(context)) }
            ListItem(
                modifier = Modifier.clickable(enabled = !model.onDevice) { reports = !reports; ErrorReports.setEnabled(context, reports) },
                colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                headlineContent = { Text(tr("Send error reports")) },
                supportingContent = {
                    Text(if (model.onDevice) tr("A library on this device never sends error reports.")
                        else tr("Errors go to your server so its administrator can fix what went wrong: only the error, where it happened, the app's version and the system, never your apps or data."))
                },
                trailingContent = { Switch(reports, { reports = it; ErrorReports.setEnabled(context, it) }, enabled = !model.onDevice) },
            )
        }
        group("delete", tr("Delete")) {
            val n = model.apps.size
            AccountRow(tr("Delete all my apps"), savedApps(n), tr("Delete"), danger = true, enabled = n > 0) { clearing = true }
            if (model.role.createsApps) StoredFilesRow(model)
            if (!model.onDevice) {
                AccountRow(tr("Delete my account"), tr("Your account and everything that is yours on the server, for good."), tr("Delete account"), danger = true) {
                    deleting = true
                }
            }
        }
    }
    if (clearing) {
        val n = model.apps.size
        AlertDialog(
            onDismissRequest = { clearing = false },
            icon = { Text("⚠", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.error) },
            title = { Text(tr("Delete everything?"), color = MaterialTheme.colorScheme.error) },
            text = { Text(tr("This will permanently delete all %lld saved apps. They cannot be recovered. They are gone forever, with no undo and no trash. Your prompt history is kept.", n)) },
            confirmButton = {
                TextButton(onClick = {
                    clearing = false
                    model.launch { model.perform(tr("Delete all my apps")) { model.clearApps() } }
                }) { Text(tr("Delete forever"), color = MaterialTheme.colorScheme.error) }
            },
            // Cancel is the default: nothing confirms it by accident.
            dismissButton = { TextButton(onClick = { clearing = false }) { Text(tr("Cancel")) } },
        )
    }
    if (deleting) DeleteAccountDialog(model, { deleting = false }, close)
}

/** Deleting the account: the desktop's warning, and Delete account only once the email address is typed again. */
@Composable
private fun DeleteAccountDialog(model: AppModel, dismiss: () -> Unit, close: () -> Unit) {
    val email = model.user?.email ?: ""
    var typed by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var working by remember { mutableStateOf(false) }
    val matches = email.isNotEmpty() && typed.trim().equals(email, ignoreCase = true)
    AlertDialog(
        onDismissRequest = { if (!working) dismiss() },
        icon = { Text("⚠", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.error) },
        title = { Text(tr("Delete your account?"), color = MaterialTheme.colorScheme.error) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text(tr("This permanently deletes the account %@ and everything that is yours on the server: apps, files, published pages, groups and sign-ins. Unspent credit is lost. It cannot be undone. Records of what you paid and used are kept for accounting.", email))
                OutlinedTextField(
                    typed, { typed = it; error = null }, Modifier.fillMaxWidth().padding(top = 12.dp), singleLine = true,
                    label = { Text(tr("Type your email address to confirm")) },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email, autoCorrectEnabled = false),
                )
                // Deleting can be refused (the only administrator, a plan that still renews): why, here.
                error?.let { Text(it, Modifier.padding(top = 8.dp), color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = {
            TextButton(enabled = matches && !working, onClick = {
                working = true
                model.launch {
                    try {
                        model.call { it.deleteAccount(typed.trim()) }
                        dismiss()
                        close()
                        // Then signed out, as /tinker-logout does.
                        model.signOut()
                        model.show(tr("Your account was deleted."))
                    } catch (e: ApiError) {
                        error = e.message
                    } finally {
                        working = false
                    }
                }
            }) { Text(tr("Delete account"), color = if (matches) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant) }
        },
        dismissButton = { TextButton(onClick = dismiss, enabled = !working) { Text(tr("Cancel")) } },
    )
}

// MARK: Add credit, and out of credit

/** The out-of-credit card and the pack list, over whatever is on screen. A model call refused for want of credit
 *  (`OutOfCredit`) opens the card, when this store sells. */
@Composable
fun CreditChrome(model: AppModel) {
    val credit = model.credit
    val noticed = OutOfCredit.noticed
    LaunchedEffect(noticed) { if (noticed > 0) credit.offer(noticed) }
    if (credit.showOutOfCredit) OutOfCreditDialog(model)
    if (credit.showPacks) PacksDialog(model)
}

/** The desktop's out-of-credit card: the credit with Add credit, and what the last seven days used, by model. */
@Composable
private fun OutOfCreditDialog(model: AppModel) {
    val credit = model.credit
    val usage = rememberUsage(model)
    val close = { credit.showOutOfCredit = false }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(tr("Your credit has run out")) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text(tr("Sorry for the interruption. Please add some credit and you can carry on right where you left off. Here is what you used over the last week."))
                Header(tr("Credit"))
                CreditRows(model)
                Header(tr("Usage"))
                if ((usage as? Asked.Done)?.usage != null) Note(tr("What went through the Tinker server. A model provider you set up yourself bills you directly."))
                UsageRows(usage, week = true)
            }
        },
        confirmButton = { TextButton(onClick = close) { Text(tr("Close")) } },
    )
}

/** Add credit: the packs the server sells here, each with the store's price and the credit it gives. */
@Composable
private fun PacksDialog(model: AppModel) {
    val credit = model.credit
    val activity = LocalContext.current.findActivity()
    val close = { credit.showPacks = false }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(tr("Add credit")) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                val packs = credit.packs
                if (packs.isEmpty()) Text(tr("Purchases aren't available on this device."))
                else Text(tr("Choose how much credit to add."))
                for ((pack, details) in packs) {
                    ListItem(
                        modifier = Modifier.clickable(enabled = !credit.buying && activity != null) { activity?.let { credit.buy(it, pack) } },
                        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                        headlineContent = { Text(details.oneTimePurchaseOfferDetails?.formattedPrice ?: pack.name) },
                        supportingContent = { Text(tr("%@ of credit", pack.credit)) },
                    )
                }
                Text(tr("Credit is in US dollars and never expires."), style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (credit.buying) Row(Modifier.padding(top = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                    Text(tr("Buying…"))
                }
                credit.note?.let { Text(it, Modifier.padding(top = 8.dp)) }
            }
        },
        confirmButton = { TextButton(onClick = close) { Text(tr("Close")) } },
    )
}
