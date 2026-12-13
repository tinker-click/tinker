package com.gepsoft.tinker

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

@Composable
fun LoginScreen(model: AppModel) {
    var server by remember { mutableStateOf(model.serverUrl.ifEmpty { DEFAULT_SERVER }) }
    var email by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    /** Creating an account instead of signing in. */
    var registering by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf("") }
    var again by remember { mutableStateOf("") }
    /** The invite code on the create-account form (a power-user account with model credit). */
    var invite by remember { mutableStateOf("") }
    /** The picture chosen on the create-account form, uploaded once the account exists; none is fine. */
    var picture by remember { mutableStateOf<AvatarPicture?>(null) }
    var providers by remember { mutableStateOf<List<String>>(emptyList()) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val pickPicture = rememberAvatarPicker { p ->
        if (p != null) picture = p else error = tr("That picture could not be read.")
    }
    var pending by remember { mutableStateOf<SignInStart?>(null) }
    var oauthJob by remember { mutableStateOf<Job?>(null) }
    /** The browser sign-in under way was started from the create-account form (with its invite code). */
    var sentInvite by remember { mutableStateOf(false) }
    val context = LocalContext.current
    var reports by remember { mutableStateOf(ErrorReports.enabled(context)) }

    val scope = rememberCoroutineScope()
    val uriHandler = LocalUriHandler.current
    val focus = LocalFocusManager.current
    /** A tablet, for the wording: the smallest side, so rotating does not change it. */
    val wide = LocalConfiguration.current.smallestScreenWidthDp >= 600

    val showPassword = providers.isEmpty() || "password" in providers
    val oauth = providers.filter { it == "google" || it == "github" || it == "apple" }

    suspend fun loadProviders() {
        providers = try {
            ApiClient(ApiClient.normalize(server)).health().auth
        } catch (e: ApiError) {
            emptyList() // Only complain when the person pressed a button; typing is quiet.
        }
    }

    // Look at the server once the person stops typing.
    LaunchedEffect(server) {
        delay(700)
        loadProviders()
    }
    DisposableEffect(Unit) { onDispose { oauthJob?.cancel() } }

    /** The picture from the create-account form, sent once signed in; if that fails the account is still made. */
    fun sendPicture(onlyIfNone: Boolean) {
        val p = picture ?: return
        model.launch {
            try {
                model.setAvatar(p, onlyIfNone)
            } catch (e: ApiError) {
                android.util.Log.w("Tinker", "Could not upload the account picture: ${e.message}")
            }
        }
    }

    /** After an account was made with an invite code: say what it gave. The server ignores the code when
     *  the sign-in found an account that already existed, so this goes by the role it ended up with. */
    fun welcomed(session: SessionInfo, withInvite: Boolean) {
        if (withInvite && invite.isNotBlank() && session.user.role == Role.PowerUser) {
            model.show(tr("Welcome! Your invite makes you a power user, with model credit to start."))
        }
    }

    fun signInWithPassword() {
        error = null
        busy = true
        scope.launch {
            try {
                val base = ApiClient.normalize(server)
                val client = ApiClient(base)
                client.health()
                val session = if (registering) {
                    if (password != again) {
                        error = tr("The two passwords are not the same.")
                        return@launch
                    }
                    client.register(email.trim(), password, name.trim(), invite)
                } else {
                    client.signIn(email.trim(), password)
                }
                password = ""
                again = ""
                model.signedIn(session, base, byPassword = true)
                if (registering) sendPicture(onlyIfNone = false)
                welcomed(session, registering)
            } catch (e: ApiError) {
                error = inviteRefusal(e.message)
            } finally {
                busy = false
            }
        }
    }

    suspend fun poll(client: ApiClient, start: SignInStart, base: String) {
        val deadline = System.currentTimeMillis() + 10 * 60 * 1000
        while (currentCoroutineContext().isActive && System.currentTimeMillis() < deadline) {
            delay(2000)
            val result = try { client.poll(start) } catch (e: ApiError) { continue }
            when (result) {
                SignInPoll.Pending -> continue
                is SignInPoll.Ok -> {
                    pending = null
                    model.signedIn(result.session, base)
                    // Begun on the create-account form: its picture, unless the account found already has one.
                    if (sentInvite) sendPicture(onlyIfNone = true)
                    welcomed(result.session, sentInvite)
                    return
                }
                is SignInPoll.Failed -> { pending = null; error = inviteRefusal(result.message); return }
            }
        }
        pending = null
        error = tr("The sign-in took too long. Please try again.")
    }

    fun startOAuth(provider: String) {
        error = null
        busy = true
        // Browser sign-ups take the code too, from the create-account form.
        sentInvite = registering
        scope.launch {
            try {
                val base = ApiClient.normalize(server)
                val client = ApiClient(base)
                client.health()
                val start = client.startSignIn(provider, if (registering) invite else "")
                pending = start
                uriHandler.openUri(start.url)
                oauthJob?.cancel()
                oauthJob = scope.launch { poll(client, start, base) }
            } catch (e: ApiError) {
                error = inviteRefusal(e.message)
            } finally {
                busy = false
            }
        }
    }

    Column(
        Modifier.fillMaxSize().safeDrawingPadding().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Spacer(Modifier.height(40.dp))
        Wordmark(Modifier.height(52.dp))
        Spacer(Modifier.height(8.dp))
        Text(tr("Ask for a tool, get a tool."), color = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.height(28.dp))

        Column(Modifier.widthIn(max = 420.dp).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            OutlinedTextField(
                value = server, onValueChange = { server = it },
                label = { Text(tr("Server address")) }, placeholder = { Text("https://your.domain") },
                singleLine = true, modifier = Modifier.fillMaxWidth(),
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false,
                    keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next,
                ),
                keyboardActions = KeyboardActions(onNext = { focus.moveFocus(FocusDirection.Down) }),
            )

            val waiting = pending
            if (waiting != null) {
                Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    if (!waiting.code.isNullOrEmpty()) {
                        Text(
                            tr("Check that the page in your browser shows this code, then confirm there:"),
                            textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Text(waiting.code, fontSize = 34.sp, fontWeight = FontWeight.Bold, fontFamily = FontFamily.Monospace)
                    }
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                        Text(tr("Waiting for you to finish in the browser…"))
                    }
                    TextButton(onClick = { uriHandler.openUri(waiting.url) }) { Text(tr("Open the browser again")) }
                    TextButton(onClick = { oauthJob?.cancel(); pending = null }) { Text(tr("Cancel")) }
                }
            } else {
                if (showPassword) {
                    val ready = !busy && server.isNotEmpty() && email.isNotEmpty() && password.isNotEmpty() &&
                        (!registering || (again.isNotEmpty() && name.isNotBlank()))
                    if (registering) {
                        // At the top, as on the desktop's create-your-account card; empty for none.
                        OutlinedTextField(
                            value = invite, onValueChange = { invite = it.trim() },
                            label = { Text(tr("Invite code")) },
                            singleLine = true, modifier = Modifier.fillMaxWidth(),
                            keyboardOptions = KeyboardOptions(
                                capitalization = KeyboardCapitalization.Characters, autoCorrectEnabled = false,
                                imeAction = ImeAction.Next,
                            ),
                            keyboardActions = KeyboardActions(onNext = { focus.moveFocus(FocusDirection.Down) }),
                        )
                        OutlinedTextField(
                            value = name, onValueChange = { name = it },
                            label = { Text(tr("Name")) }, placeholder = { Text(tr("Your name")) },
                            singleLine = true, modifier = Modifier.fillMaxWidth(),
                            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Words, imeAction = ImeAction.Next),
                            keyboardActions = KeyboardActions(onNext = { focus.moveFocus(FocusDirection.Down) }),
                        )
                        // A picture, if the person wants one: their initials (from the name so far) until then.
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Avatar(picture?.bitmap, name, email, 56.dp, Modifier.clip(CircleShape).clickable(enabled = !busy) { pickPicture() })
                            TextButton(onClick = { pickPicture() }, enabled = !busy) {
                                Text(if (picture == null) tr("Add picture") else tr("Change picture"))
                            }
                            if (picture != null) {
                                TextButton(onClick = { picture = null }, enabled = !busy) { Text(tr("Remove picture")) }
                            }
                        }
                    }
                    OutlinedTextField(
                        value = email, onValueChange = { email = it },
                        label = { Text(tr("Email")) }, placeholder = { Text("you@example.com") },
                        singleLine = true, modifier = Modifier.fillMaxWidth(),
                        keyboardOptions = KeyboardOptions(
                            capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false,
                            keyboardType = KeyboardType.Email, imeAction = ImeAction.Next,
                        ),
                        keyboardActions = KeyboardActions(onNext = { focus.moveFocus(FocusDirection.Down) }),
                    )
                    OutlinedTextField(
                        value = password, onValueChange = { password = it },
                        label = { Text(tr("Password")) }, singleLine = true, modifier = Modifier.fillMaxWidth(),
                        visualTransformation = PasswordVisualTransformation(),
                        keyboardOptions = KeyboardOptions(
                            keyboardType = KeyboardType.Password,
                            imeAction = if (registering) ImeAction.Next else ImeAction.Go,
                        ),
                        keyboardActions = KeyboardActions(
                            onNext = { focus.moveFocus(FocusDirection.Down) },
                            onGo = { if (ready) signInWithPassword() },
                        ),
                    )
                    if (registering) {
                        OutlinedTextField(
                            value = again, onValueChange = { again = it },
                            label = { Text(tr("Repeat the password")) }, singleLine = true, modifier = Modifier.fillMaxWidth(),
                            visualTransformation = PasswordVisualTransformation(),
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
                            keyboardActions = KeyboardActions(onGo = { if (ready) signInWithPassword() }),
                        )
                        // The same setting as Settings → Problems, chosen before the account exists.
                        Row(
                            Modifier.fillMaxWidth().clickable { reports = !reports; ErrorReports.setEnabled(context, reports) },
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(tr("Send error reports"), Modifier.weight(1f))
                            Switch(reports, { reports = it; ErrorReports.setEnabled(context, it) })
                        }
                        Text(
                            tr("Error reports go to your server so its administrator can fix what went wrong: only the error, where it happened, the app's version and the system, never your apps or data."),
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Text(tr("You must be at least 16 to create an account."), style = MaterialTheme.typography.bodySmall)
                        TextButton(onClick = { uriHandler.openUri(PRIVACY_NOTICE_URL) }, contentPadding = PaddingValues(0.dp)) {
                            Text(tr("Privacy notice"), style = MaterialTheme.typography.bodySmall)
                        }
                    }
                    Button(onClick = { signInWithPassword() }, enabled = ready, modifier = Modifier.fillMaxWidth()) {
                        if (busy) CircularProgressIndicator(Modifier.size(18.dp).padding(end = 0.dp), strokeWidth = 2.dp)
                        Text(
                            if (registering) tr("Create account") else tr("Sign in"),
                            Modifier.padding(start = if (busy) 8.dp else 0.dp), fontWeight = FontWeight.SemiBold,
                        )
                    }
                    TextButton(
                        onClick = { registering = !registering; error = null },
                        modifier = Modifier.align(Alignment.CenterHorizontally),
                    ) {
                        Text(if (registering) tr("I already have an account") else tr("Create an account"))
                    }
                }
                if (oauth.isNotEmpty()) {
                    if (showPassword) {
                        Text(tr("or"), Modifier.fillMaxWidth(), textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    for (p in oauth) {
                        OutlinedButton(onClick = { startOAuth(p) }, enabled = !busy, modifier = Modifier.fillMaxWidth()) {
                            Text(tr("Continue with %@", when (p) { "github" -> "GitHub"; "apple" -> "Apple"; else -> "Google" }))
                        }
                    }
                }
            }

            error?.let {
                Text(it, Modifier.fillMaxWidth(), color = MaterialTheme.colorScheme.error, textAlign = TextAlign.Center)
            }

            if (pending == null) {
                // The desktop's /app-mode local: no server, no account.
                HorizontalDivider(Modifier.padding(vertical = 10.dp))
                TextButton(
                    onClick = {
                        try { model.useOnDevice() } catch (e: ApiError) { error = e.message }
                    },
                    enabled = !busy, modifier = Modifier.align(Alignment.CenterHorizontally),
                ) { Text(tr("Use Tinker without a server")) }
                Text(
                    if (wide) tr("Your apps stay on this tablet, with the model you set up here. Discover and sharing need a server.")
                    else tr("Your apps stay on this phone, with the model you set up here. Discover and sharing need a server."),
                    Modifier.fillMaxWidth(), style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center,
                )
            }
        }
    }
}

/** The server's refusal of an invite code (server/src/auth/invites.rs), in the person's language;
 *  anything else as it came (the desktop's `err.invite_*`, ui/js/core/i18n.js). */
fun inviteRefusal(message: String?): String? {
    val m = message ?: return null
    for (known in listOf(
        "That invite code does not exist. Check it for typos.",
        "That invite code has already been used.",
        "That invite code has expired.",
        "That invite code has been withdrawn.",
    )) if (m.contains(known.substringBefore(" Check"))) return tr(known)
    return m
}

/** The server offered until another one is used. */
const val DEFAULT_SERVER = "https://app.tinker.click"

/** What Tinker does with personal data (the tinker.click site's /privacy/ page). */
const val PRIVACY_NOTICE_URL = "https://tinker.click/privacy/"
