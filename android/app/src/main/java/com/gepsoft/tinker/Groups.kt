package com.gepsoft.tinker

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import org.json.JSONArray
import org.json.JSONObject
import java.net.URLEncoder
import java.text.DateFormat
import java.util.Calendar
import java.util.Date

// Groups (docs/GROUPS-DESIGN.md; the desktop's Groups menu, ui/js/commands/groups.js): the
// groups you are in, each with its chat and its gallery of shared apps; making one and inviting
// people by address; asking to join one; invitations and requests to join (also in the Inbox);
// and the people you blocked. All of it on the library's server.

// MARK: the server

data class GroupSummary(
    val id: String, val name: String, val ownerName: String, val ownerEmail: String,
    /** Yours in it: `owner` or `member`. */
    val role: String, val members: Int, val requests: Int, val createdAt: Long,
) {
    val owned get() = role == "owner"
    val maker get() = ownerName.ifEmpty { ownerEmail }

    companion object {
        fun from(o: JSONObject) = GroupSummary(
            o.getString("id"), o.optString("name"), o.optString("owner_name"), o.optString("owner_email"),
            o.optString("role"), o.optInt("members"), o.optInt("requests"), o.optLong("created_at"),
        )
    }
}

data class GroupMember(val id: String, val name: String, val email: String, val role: String, val joinedAt: Long) {
    companion object {
        fun from(o: JSONObject) = GroupMember(o.getString("id"), o.optString("name"), o.optString("email"), o.optString("role"), o.optLong("joined_at"))
    }
}

data class GroupPendingInvite(val id: Int, val email: String, val sentAt: Long, val external: Boolean) {
    companion object {
        fun from(o: JSONObject) = GroupPendingInvite(o.getInt("id"), o.optString("email"), o.optLong("sent_at"), o.optBoolean("external"))
    }
}

/** One group with who is in it; `chat` is its space on GUN (`<owner pub>/<uid>`), when it has one. */
data class GroupDetail(val group: GroupSummary, val members: List<GroupMember>, val invites: List<GroupPendingInvite>, val chat: String?) {
    companion object {
        fun from(o: JSONObject) = GroupDetail(
            GroupSummary.from(o),
            o.optJSONArray("members")?.objects()?.map(GroupMember::from) ?: emptyList(),
            o.optJSONArray("invites")?.objects()?.map(GroupPendingInvite::from) ?: emptyList(),
            o.optStringOrNull("chat"),
        )
    }
}

data class InviteOutcome(val email: String, val outcome: String) {
    companion object {
        fun from(o: JSONObject) = InviteOutcome(o.optString("email"), o.optString("outcome"))
    }
}

data class GroupApp(
    val ownerId: String, val ownerName: String, val appId: Int, val title: String,
    val description: String, val sharedAt: Long, val mine: Boolean,
) {
    companion object {
        fun from(o: JSONObject) = GroupApp(
            o.getString("owner_id"), o.optString("owner_name"), o.getInt("app_id"), o.optString("title"),
            o.optString("description"), o.optLong("shared_at"), o.optBoolean("mine"),
        )
    }
}

data class GroupInvitation(val id: Int, val groupId: String, val groupName: String, val fromName: String, val fromEmail: String, val message: String, val sentAt: Long) {
    val sender get() = fromName.ifEmpty { fromEmail }

    companion object {
        fun from(o: JSONObject) = GroupInvitation(
            o.getInt("id"), o.optString("group_id"), o.optString("group_name"), o.optString("from_name"),
            o.optString("from_email"), o.optString("message"), o.optLong("sent_at"),
        )
    }
}

data class JoinRequest(val id: Int, val groupId: String, val groupName: String, val fromName: String, val fromEmail: String, val note: String, val sentAt: Long) {
    val sender get() = fromName.ifEmpty { fromEmail }

    companion object {
        fun from(o: JSONObject) = JoinRequest(
            o.getInt("id"), o.optString("group_id"), o.optString("group_name"), o.optString("from_name"),
            o.optString("from_email"), o.optString("note"), o.optLong("sent_at"),
        )
    }
}

data class GroupInbox(val invitations: List<GroupInvitation>, val requests: List<JoinRequest>) {
    val count get() = invitations.size + requests.size

    companion object {
        val empty = GroupInbox(emptyList(), emptyList())
        fun from(o: JSONObject) = GroupInbox(
            o.optJSONArray("invitations")?.objects()?.map(GroupInvitation::from) ?: emptyList(),
            o.optJSONArray("requests")?.objects()?.map(JoinRequest::from) ?: emptyList(),
        )
    }
}

data class BlockedPerson(val id: String, val name: String, val email: String, val at: Long) {
    companion object {
        fun from(o: JSONObject) = BlockedPerson(o.getString("id"), o.optString("name"), o.optString("email"), o.optLong("at"))
    }
}

private fun enc(s: String): String = URLEncoder.encode(s, "UTF-8").replace("+", "%20")

/** The language the server writes invitation emails in, as the desktop names it. */
private fun mailLanguage(): String = when (val l = Strings.language) {
    "pt-PT" -> "pt"
    else -> l.lowercase()
}

suspend fun ApiClient.groups(): List<GroupSummary> = JSONArray(request("v1/groups", auth = true)).objects().map(GroupSummary::from)

suspend fun ApiClient.group(id: String): GroupDetail = GroupDetail.from(parse(request("v1/groups/${enc(id)}", auth = true)))

suspend fun ApiClient.createGroup(name: String, emails: List<String>, message: String): Pair<GroupSummary, List<InviteOutcome>> {
    val body = JSONObject().put("name", name).put("emails", JSONArray(emails)).put("message", message).put("lang", mailLanguage())
    val o = parse(request("v1/groups", "POST", body.toString(), auth = true))
    return GroupSummary.from(o.getJSONObject("group")) to (o.optJSONArray("invites")?.objects()?.map(InviteOutcome::from) ?: emptyList())
}

suspend fun ApiClient.inviteToGroup(id: String, emails: List<String>, message: String): List<InviteOutcome> {
    val body = JSONObject().put("emails", JSONArray(emails)).put("message", message).put("lang", mailLanguage())
    return JSONArray(request("v1/groups/${enc(id)}/invites", "POST", body.toString(), auth = true)).objects().map(InviteOutcome::from)
}

suspend fun ApiClient.renameGroup(id: String, name: String): GroupSummary =
    GroupSummary.from(parse(request("v1/groups/${enc(id)}", "POST", JSONObject().put("name", name).toString(), auth = true)))

suspend fun ApiClient.deleteGroup(id: String) {
    request("v1/groups/${enc(id)}", "DELETE", auth = true)
}

/** Take someone out (the owner), or leave (`user` = `me`). */
suspend fun ApiClient.removeFromGroup(id: String, user: String) {
    request("v1/groups/${enc(id)}/members/${enc(user)}", "DELETE", auth = true)
}

suspend fun ApiClient.cancelGroupInvite(id: String, invite: Int) {
    request("v1/groups/${enc(id)}/invites/$invite", "DELETE", auth = true)
}

suspend fun ApiClient.groupInbox(): GroupInbox = GroupInbox.from(parse(request("v1/groups/invitations", auth = true)))

/** `answer`: accept, refuse or block. Accepting answers the group you are in now. */
suspend fun ApiClient.answerInvitation(id: Int, answer: String): GroupSummary? {
    val text = request("v1/groups/invitations/$id", "POST", JSONObject().put("answer", answer).toString(), auth = true)
    return if (text.isBlank()) null else runCatching { GroupSummary.from(JSONObject(text)) }.getOrNull()
}

/** The answer is the same whether such a group exists or not. */
suspend fun ApiClient.askToJoin(name: String, ownerEmail: String, note: String) {
    val body = JSONObject().put("name", name).put("owner_email", ownerEmail).put("note", note)
    request("v1/groups/join", "POST", body.toString(), auth = true)
}

/** `answer`: approve, refuse or block. */
suspend fun ApiClient.answerJoinRequest(id: Int, answer: String) {
    request("v1/groups/requests/$id", "POST", JSONObject().put("answer", answer).toString(), auth = true)
}

suspend fun ApiClient.groupApps(id: String): List<GroupApp> = JSONArray(request("v1/groups/${enc(id)}/apps", auth = true)).objects().map(GroupApp::from)

suspend fun ApiClient.shareToGroup(id: String, app: Int) {
    request("v1/groups/${enc(id)}/apps", "POST", JSONObject().put("app", app).toString(), auth = true)
}

suspend fun ApiClient.unshareFromGroup(id: String, owner: String, app: Int) {
    request("v1/groups/${enc(id)}/apps/${enc(owner)}/$app", "DELETE", auth = true)
}

/** One app of a group's gallery with its HTML; null when it is gone. */
suspend fun ApiClient.groupApp(id: String, owner: String, app: Int): JSONObject? {
    val (text, status) = response("v1/groups/${enc(id)}/apps/${enc(owner)}/$app", auth = true, allowMissing = true)
    return if (status == 404) null else runCatching { JSONObject(text) }.getOrNull()
}

suspend fun ApiClient.groupAppThumb(id: String, owner: String, app: Int): String? {
    val (text, status) = response("v1/groups/${enc(id)}/apps/${enc(owner)}/$app/thumb", auth = true, allowMissing = true)
    return if (status == 404) null else text
}

suspend fun ApiClient.blockedPeople(): List<BlockedPerson> = JSONArray(request("v1/blocks", auth = true)).objects().map(BlockedPerson::from)

suspend fun ApiClient.unblock(user: String) {
    request("v1/blocks/${enc(user)}", "DELETE", auth = true)
}

/** Open an app of a group's gallery: your own as it is, anyone else's as a copy in your library
 *  (one already there, the same to the letter, is the one opened). Returns its id. */
suspend fun AppModel.openGroupApp(group: String, app: GroupApp): Int {
    if (app.mine) return app.appId
    val id = call { c ->
        val got = c.groupApp(group, app.ownerId, app.appId) ?: throw ApiError.Server(tr("That is no longer there: the group, the invitation or the app may be gone, or you are no longer in the group."))
        val html = got.getString("html")
        c.findByHtml(html) ?: run {
            val made = c.insertApp(app.title, app.title, html, "shared", "", "")
            got.opt("windows")?.takeIf { it != JSONObject.NULL }?.let { runCatching { c.setWindows(made, it) } }
            runCatching { c.groupAppThumb(group, app.ownerId, app.appId) }.getOrNull()
                ?.takeIf { it.startsWith("data:image/") }?.let { runCatching { c.setAppThumb(made, it) } }
            made
        }
    }
    refreshNow()
    return id
}

/** A refusal of the server, in the person's language when the catalog has it. */
private val Throwable.said: String
    get() = when (val m = message ?: toString()) {
        "Not found.", "" -> tr("That is no longer there: the group, the invitation or the app may be gone, or you are no longer in the group.")
        else -> Regex("""^You already have a group called (.+)\.$""").find(m)?.let { tr("You already have a group called %@.", it.groupValues[1]) } ?: tr(m)
    }

private val addressSplit = Regex("""[\s,;]+""")
private fun addresses(text: String) = text.split(addressSplit).map { it.trim() }.filter { it.isNotEmpty() }
private fun looksLikeEmail(s: String) = Regex("""^[^\s@]+@[^\s@]+\.[^\s@]+$""").matches(s.trim())

// MARK: what is open

/** The forms and lists of Groups that open over everything (`GroupsChrome`). */
sealed interface GroupSheet {
    data object New : GroupSheet
    data class Invite(val group: GroupSummary) : GroupSheet
    data class Rename(val group: GroupSummary) : GroupSheet
    data object Join : GroupSheet
    /** Share this app with a group: pick one. */
    data class ShareApp(val app: AppSummary) : GroupSheet
    /** Share one of your apps with this group: pick one. */
    data class PickApp(val group: GroupSummary) : GroupSheet
    data object Invitations : GroupSheet
    data object Blocked : GroupSheet
    data class Outcomes(val group: String, val outcomes: List<InviteOutcome>) : GroupSheet
}

/** Where Groups go: the phone's Groups tab, or the tablet's Groups window. */
fun Workbench.showGroups(wide: Boolean, group: String? = null) {
    openGroup = group
    if (wide) overlay = Workbench.Overlay.Groups
    else {
        phoneApp = null
        phoneTab = Workbench.PhoneTab.Groups
    }
}

// MARK: the list

/** The groups you are in, with making one, asking to join one, what waits for an answer and who you blocked. */
@Composable
fun GroupsList(model: AppModel, modifier: Modifier = Modifier) {
    val workbench = model.workbench
    var groups by remember { mutableStateOf<List<GroupSummary>?>(null) }
    var waiting by remember { mutableStateOf(GroupInbox.empty) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(workbench.groupsChanged) {
        try {
            groups = model.call { it.groups() }
            waiting = runCatching { model.call { it.groupInbox() } }.getOrDefault(GroupInbox.empty)
            error = null
        } catch (e: Exception) {
            error = e.said
        }
    }
    Column(modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = { workbench.groupSheet = GroupSheet.New }) { Text(tr("New group…")) }
            OutlinedButton(onClick = { workbench.groupSheet = GroupSheet.Join }) { Text(tr("Join a group…")) }
            if (waiting.count > 0) OutlinedButton(onClick = { workbench.groupSheet = GroupSheet.Invitations }) { Text("${tr("Invitations and requests")} (${waiting.count})") }
            TextButton(onClick = { workbench.groupSheet = GroupSheet.Blocked }) { Text(tr("Blocked people…")) }
        }
        val l = groups
        when {
            error != null -> Message(tr("Could not load your groups"), error!!, warning = true)
            l == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
            l.isEmpty() -> Message(tr("My groups"), tr("You are not in any group yet. Make one, or ask to join one."))
            else -> LazyColumn(Modifier.fillMaxSize()) {
                items(l, key = { it.id }) { g ->
                    ListItem(
                        headlineContent = { Text(g.name, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                        supportingContent = {
                            val by = if (g.owned) tr("Made by you") else tr("Made by %@", g.maker)
                            Text("$by · " + if (g.members == 1) tr("%lld member", g.members) else tr("%lld members", g.members))
                        },
                        leadingContent = { AppPicture(g.name, null, Modifier.size(44.dp), corner = 10.dp) },
                        trailingContent = {
                            if (g.requests > 0) Text(
                                if (g.requests == 1) tr("%lld request to join", g.requests) else tr("%lld requests to join", g.requests),
                                style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary,
                            )
                        },
                        modifier = Modifier.clickable { workbench.openGroup = g.id },
                    )
                    HorizontalDivider()
                }
            }
        }
    }
}

/** The tablet's Groups window: the list, or the group open in it. */
@Composable
fun GroupsOverlay(model: AppModel) {
    val workbench = model.workbench
    val open = workbench.openGroup
    Column(Modifier.padding(start = 20.dp, end = 20.dp, top = 20.dp).fillMaxSize()) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (open != null) TextButton(onClick = { workbench.openGroup = null }) { Text(tr("Back")) }
            Text(tr("My groups"), Modifier.weight(1f), style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.SemiBold)
            TextButton(onClick = { workbench.overlay = null }) { Text(tr("Close")) }
        }
        if (open != null) GroupPage(model, open) else GroupsList(model)
    }
}

// MARK: one group

/** A group: who made it, its members and the owner's tools, its chat, and its gallery. */
@Composable
fun GroupPage(model: AppModel, id: String, modifier: Modifier = Modifier) {
    val workbench = model.workbench
    var detail by remember(id) { mutableStateOf<GroupDetail?>(null) }
    var apps by remember(id) { mutableStateOf<List<GroupApp>>(emptyList()) }
    var error by remember(id) { mutableStateOf<String?>(null) }
    var showMembers by remember(id) { mutableStateOf(false) }
    var confirm by remember(id) { mutableStateOf<String?>(null) } // "delete" | "leave"
    LaunchedEffect(id, workbench.groupsChanged) {
        try {
            detail = model.call { it.group(id) }
            apps = runCatching { model.call { it.groupApps(id) } }.getOrDefault(emptyList())
            error = null
        } catch (e: Exception) {
            error = e.said
        }
    }
    val d = detail
    if (error != null) return Message(tr("My groups"), error!!, warning = true)
    if (d == null) return Box(modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
    val g = d.group
    fun act(work: suspend () -> Unit) = model.launch {
        try { work() } catch (e: Exception) { model.show(e.said) }
    }
    LazyColumn(modifier.fillMaxSize()) {
        item {
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                Text(g.name, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                val by = if (g.owned) tr("Made by you") else tr("Made by %@", g.maker)
                Text(
                    "$by · " + if (d.members.size == 1) tr("%lld member", d.members.size) else tr("%lld members", d.members.size),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Row(Modifier.horizontalScroll(rememberScrollState()).padding(top = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(onClick = { showMembers = !showMembers }) { Text(tr("Members")) }
                    if (g.owned) {
                        OutlinedButton(onClick = { workbench.groupSheet = GroupSheet.Invite(g) }) { Text(tr("Invite…")) }
                        OutlinedButton(onClick = { workbench.groupSheet = GroupSheet.Rename(g) }) { Text(tr("Rename…")) }
                        OutlinedButton(onClick = { confirm = "delete" }) { Text(tr("Delete group"), color = MaterialTheme.colorScheme.error) }
                    } else {
                        OutlinedButton(onClick = { confirm = "leave" }) { Text(tr("Leave"), color = MaterialTheme.colorScheme.error) }
                    }
                }
                confirm?.let { what ->
                    Surface(Modifier.padding(top = 8.dp), shape = RoundedCornerShape(12.dp), tonalElevation = 3.dp) {
                        Column(Modifier.padding(12.dp)) {
                            Text(if (what == "delete") tr("Delete “%@”? Its members, invitations and gallery go. The apps stay in their owners’ libraries.", g.name)
                                else tr("Leave “%@”? The apps you shared leave its gallery with you.", g.name))
                            Row(Modifier.align(Alignment.End)) {
                                TextButton(onClick = { confirm = null }) { Text(tr("Cancel")) }
                                TextButton(onClick = {
                                    confirm = null
                                    act {
                                        if (what == "delete") {
                                            model.call { it.deleteGroup(g.id) }
                                            model.show(tr("“%@” is deleted.", g.name))
                                        } else {
                                            model.call { it.removeFromGroup(g.id, "me") }
                                            model.show(tr("You left “%@”.", g.name))
                                        }
                                        workbench.openGroup = null
                                        workbench.groupsChanged++
                                    }
                                }) { Text(if (what == "delete") tr("Delete group") else tr("Leave"), color = MaterialTheme.colorScheme.error) }
                            }
                        }
                    }
                }
            }
        }
        if (showMembers) {
            items(d.members, key = { "m" + it.id }) { m ->
                ListItem(
                    headlineContent = { Text(m.name.ifEmpty { m.email }) },
                    supportingContent = { Text(m.email + " · " + if (m.role == "owner") tr("Owner") else tr("Joined %@", relative(m.joinedAt))) },
                    trailingContent = {
                        if (g.owned && m.role != "owner") TextButton(onClick = {
                            act {
                                model.call { it.removeFromGroup(g.id, m.id) }
                                model.show(tr("%@ is out of the group.", m.name.ifEmpty { m.email }))
                                workbench.groupsChanged++
                            }
                        }) { Text(tr("Remove"), color = MaterialTheme.colorScheme.error) }
                    },
                )
            }
            items(d.invites, key = { "i" + it.id }) { inv ->
                ListItem(
                    headlineContent = { Text(inv.email, color = MaterialTheme.colorScheme.onSurfaceVariant) },
                    supportingContent = { Text(if (inv.external) tr("Invited by email %@", relative(inv.sentAt)) else tr("Invited %@", relative(inv.sentAt))) },
                    trailingContent = {
                        TextButton(onClick = {
                            act {
                                model.call { it.cancelGroupInvite(g.id, inv.id) }
                                model.show(tr("The invitation to %@ is taken back.", inv.email))
                                workbench.groupsChanged++
                            }
                        }) { Text(tr("Take back")) }
                    },
                )
            }
            item { HorizontalDivider() }
        }
        item { SectionTitle(tr("Chat")) }
        item {
            Box(Modifier.padding(horizontal = 16.dp).fillMaxWidth().height(380.dp).clip(RoundedCornerShape(14.dp)).background(MaterialTheme.colorScheme.surfaceVariant)) {
                val chat = d.chat
                if (chat == null) Text(tr("This server keeps no shared data, so its groups have no chat."), Modifier.align(Alignment.Center).padding(16.dp))
                else GroupChat(model, chat, g.maker)
            }
        }
        item {
            Row(verticalAlignment = Alignment.CenterVertically) {
                SectionTitle(tr("Gallery"), Modifier.weight(1f))
                TextButton(onClick = { workbench.groupSheet = GroupSheet.PickApp(g) }, Modifier.padding(end = 8.dp)) { Text(tr("Share an app…")) }
            }
        }
        if (apps.isEmpty()) item { Text(tr("No apps here yet. Share one of yours with Share an app…"), Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.onSurfaceVariant) }
        items(apps, key = { "a" + it.ownerId + it.appId }) { a ->
            var picture by remember(a.ownerId, a.appId) { mutableStateOf<androidx.compose.ui.graphics.ImageBitmap?>(null) }
            LaunchedEffect(a.ownerId, a.appId) {
                picture = runCatching { model.call { it.groupAppThumb(g.id, a.ownerId, a.appId) } }.getOrNull()?.let(::pictureFromDataUrl)
            }
            ListItem(
                headlineContent = { Text(a.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                supportingContent = {
                    Column {
                        Text((if (a.mine) tr("Shared by you") else tr("By %@", a.ownerName)) + " · " + relative(a.sharedAt), style = MaterialTheme.typography.bodySmall)
                        if (a.description.isNotEmpty()) Text(a.description, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                },
                leadingContent = { AppPicture(a.title, picture, Modifier.size(width = 72.dp, height = 48.dp), corner = 8.dp) },
                trailingContent = {
                    if (a.mine || g.owned) TextButton(onClick = {
                        act {
                            model.call { it.unshareFromGroup(g.id, a.ownerId, a.appId) }
                            apps = apps - a
                            model.show(tr("“%@” is out of the gallery.", a.title))
                        }
                    }) { Text(tr("Take out")) }
                },
                modifier = Modifier.clickable {
                    act {
                        val opened = model.openGroupApp(g.id, a)
                        workbench.overlay = null
                        workbench.open(opened)
                    }
                },
            )
        }
        item { Spacer(Modifier.height(24.dp)) }
    }
}

@Composable
private fun GroupHeading(text: String) {
    Text(
        text.uppercase(), Modifier.padding(start = 20.dp, end = 20.dp, top = 16.dp, bottom = 6.dp),
        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun GroupNote(text: String) {
    Text(
        text, Modifier.padding(horizontal = 20.dp, vertical = 4.dp), style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(
        text.uppercase(), modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 6.dp),
        style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

// MARK: the chat

private data class ChatMessage(val key: String, val text: String, val at: Long, val author: String, val mine: Boolean)

/**
 * A group's chat (ui/js/data/group-chat.js on the desktop): the `messages` of the group's space,
 * through this account's data host (DataHost.kt). Who wrote what is the record's signer, named
 * from the space's members, which the server writes; a message carries only its text.
 */
@Composable
private fun GroupChat(model: AppModel, link: String, ownerName: String) {
    val (owner, uid) = link.split("/", limit = 2).let { it[0] to it.getOrElse(1) { "" } }
    var messages by remember(link) { mutableStateOf<List<ChatMessage>>(emptyList()) }
    var names by remember(link) { mutableStateOf<Map<String, String>>(emptyMap()) }
    var member by remember(link) { mutableStateOf(false) }
    var state by remember(link) { mutableStateOf<String?>(tr("The chat is being set up…")) }
    var draft by remember(link) { mutableStateOf("") }
    var sending by remember(link) { mutableStateOf(false) }
    var seq by remember(link) { mutableStateOf<Long?>(null) }
    val list = rememberLazyListState()

    suspend fun look() {
        val args = JSONObject()
        seq?.let { args.put("since", it) }
        val page = DataHost.shared(model, owner, uid, "shared_list", args) as? JSONObject ?: return
        if (page.optBoolean("unchanged")) return
        seq = page.optLong("seq")
        val role = page.optString("role")
        member = role == "member" || role == "owner"
        val recs = page.optJSONObject("collections")?.optJSONObject("messages")?.optJSONArray("records")?.objects() ?: emptyList()
        messages = recs.mapNotNull { r ->
            val t = (r.opt("value") as? JSONObject)?.optString("t")?.takeIf { it.isNotEmpty() } ?: return@mapNotNull null
            ChatMessage(r.optString("key"), t, r.optLong("at"), r.optString("author"), r.optBoolean("mine"))
        }.sortedWith(compareBy({ it.at }, { it.key }))
        state = when {
            !member -> tr("You are being let into the chat; it opens in a moment.")
            messages.isEmpty() -> tr("No messages yet. Say hello.")
            else -> null
        }
    }
    LaunchedEffect(link) {
        var namesAt = 0L
        while (true) {
            try {
                if (System.currentTimeMillis() - namesAt > 30_000) {
                    namesAt = System.currentTimeMillis()
                    names = runCatching { DataHost.people(model, owner, uid).members.associate { it.pub to it.name } }.getOrDefault(names)
                }
                look()
            } catch (e: Exception) {
                val m = e.message ?: ""
                state = if (Regex("shares nothing yet|cannot be reached").containsMatchIn(m)) tr("The chat is being set up…") else e.said
            }
            delay(2000)
        }
    }
    LaunchedEffect(messages.size) { if (messages.isNotEmpty()) list.animateScrollToItem(messages.size - 1) }
    fun nameOf(m: ChatMessage) = when {
        m.mine -> tr("You")
        m.author == owner || m.author == "owner" -> ownerName
        else -> names[m.author] ?: tr("Someone who left")
    }
    fun send() {
        val t = draft.trim()
        if (t.isEmpty() || !member || sending) return
        if (JSONObject().put("t", t).toString().toByteArray().size > 3500) {
            state = tr("That message is too long.")
            return
        }
        sending = true
        model.launch {
            try {
                DataHost.shared(model, owner, uid, "shared_op", JSONObject().put("op", "add").put("collection", "messages").put("value", JSONObject().put("t", t)))
                draft = ""
                seq = null
                look()
            } catch (e: Exception) {
                state = e.said
            } finally {
                sending = false
            }
        }
    }
    Column(Modifier.fillMaxSize()) {
        LazyColumn(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 10.dp), state = list, verticalArrangement = Arrangement.spacedBy(4.dp)) {
            var lastDay = ""
            var last: ChatMessage? = null
            for (m in messages) {
                val day = dayLabel(m.at)
                if (day != lastDay) {
                    lastDay = day
                    last = null
                    item(key = "d$day") {
                        Box(Modifier.fillMaxWidth().padding(top = 8.dp), Alignment.Center) {
                            Text(day, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
                val showName = !(last != null && last.author == m.author && m.at - last.at < 5 * 60_000)
                last = m
                item(key = m.key) {
                    Box(Modifier.fillMaxWidth(), if (m.mine) Alignment.CenterEnd else Alignment.CenterStart) {
                        Surface(
                            Modifier.widthIn(max = 300.dp),
                            shape = RoundedCornerShape(12.dp),
                            color = if (m.mine) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surface,
                        ) {
                            Column(Modifier.padding(horizontal = 10.dp, vertical = 6.dp)) {
                                if (showName) Text(nameOf(m), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary, fontWeight = FontWeight.SemiBold)
                                Text(m.text)
                                Text(
                                    DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(m.at)), Modifier.align(Alignment.End),
                                    style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                    }
                }
            }
        }
        state?.let { Text(it, Modifier.padding(horizontal = 12.dp, vertical = 4.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        Row(Modifier.fillMaxWidth().padding(8.dp).imePadding(), verticalAlignment = Alignment.Bottom) {
            OutlinedTextField(
                draft, { draft = it }, Modifier.weight(1f), enabled = member,
                placeholder = { Text(tr("Write a message…")) }, maxLines = 5,
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            )
            TextButton(onClick = { send() }, enabled = member && !sending && draft.isNotBlank()) { Text(tr("Send")) }
        }
    }
}

private fun dayLabel(ms: Long): String {
    val c = Calendar.getInstance()
    val today = Calendar.getInstance()
    c.timeInMillis = ms
    fun start(x: Calendar) = (x.clone() as Calendar).apply { set(Calendar.HOUR_OF_DAY, 0); set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0) }.timeInMillis
    val days = ((start(today) - start(c)) / 86_400_000L).toInt()
    return when (days) {
        0 -> tr("Today")
        1 -> tr("Yesterday")
        else -> DateFormat.getDateInstance(DateFormat.FULL).format(Date(ms))
    }
}

// MARK: invitations and requests (their own sheet, and the Inbox's)

/** The invitations waiting for you and the requests to join your groups, with their answers. */
@Composable
fun GroupInboxRows(model: AppModel, inbox: GroupInbox, onAnswered: () -> Unit) {
    var answered by remember(inbox) { mutableStateOf<Map<String, String>>(emptyMap()) }
    var busy by remember(inbox) { mutableStateOf<Set<String>>(emptySet()) }
    fun answer(key: String, work: suspend () -> String) {
        busy = busy + key
        model.launch {
            try {
                answered = answered + (key to work())
                model.workbench.groupsChanged++
                onAnswered()
            } catch (e: Exception) {
                model.show(e.said)
            } finally {
                busy = busy - key
            }
        }
    }
    @Composable
    fun Row3(key: String, title: String, line: String, note: String, yes: String, onYes: () -> Unit, onNo: () -> Unit, onBlock: () -> Unit) {
        Column(Modifier.padding(horizontal = 20.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
            Text(line, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (note.isNotEmpty()) Text(note, color = MaterialTheme.colorScheme.onSurfaceVariant)
            val done = answered[key]
            if (done != null) Text(done, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            else Row(verticalAlignment = Alignment.CenterVertically) {
                val on = key !in busy
                TextButton(onClick = onBlock, enabled = on) { Text(tr("Block"), color = MaterialTheme.colorScheme.error) }
                OutlinedButton(onClick = onNo, enabled = on) { Text(tr("Refuse")) }
                Spacer(Modifier.weight(1f))
                OutlinedButton(onClick = onYes, enabled = on) { Text(yes) }
            }
        }
        HorizontalDivider()
    }
    var blocking by remember { mutableStateOf<Pair<String, () -> Unit>?>(null) }
    blocking?.let { (name, go) ->
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { blocking = null },
            title = { Text(tr("Block")) },
            text = { Text(tr("Refuse, and nothing from this person reaches you again: invitations, requests, apps. They are not told.")) },
            confirmButton = { TextButton(onClick = { blocking = null; go() }) { Text(tr("Block"), color = MaterialTheme.colorScheme.error) } },
            dismissButton = { TextButton(onClick = { blocking = null }) { Text(tr("Cancel")) } },
        )
    }
    for (i in inbox.invitations) {
        val key = "i${i.id}"
        Row3(
            key, i.groupName, tr("%1\$@ invited you · %2\$@", i.sender, relative(i.sentAt)), i.message, tr("Accept"),
            onYes = { answer(key) { model.call { it.answerInvitation(i.id, "accept") }; tr("You are in “%@” now.", i.groupName) } },
            onNo = { answer(key) { model.call { it.answerInvitation(i.id, "refuse") }; tr("Refused.") } },
            onBlock = { blocking = i.sender to { answer(key) { model.call { it.answerInvitation(i.id, "block") }; tr("%@ is blocked.", i.sender) } } },
        )
    }
    for (r in inbox.requests) {
        val key = "r${r.id}"
        Row3(
            key, r.sender, tr("%1\$@ asks to join “%2\$@” · %3\$@", r.sender, r.groupName, relative(r.sentAt)), r.note, tr("Let in"),
            onYes = { answer(key) { model.call { it.answerJoinRequest(r.id, "approve") }; tr("%1\$@ is in “%2\$@” now.", r.sender, r.groupName) } },
            onNo = { answer(key) { model.call { it.answerJoinRequest(r.id, "refuse") }; tr("Refused.") } },
            onBlock = { blocking = r.sender to { answer(key) { model.call { it.answerJoinRequest(r.id, "block") }; tr("%@ is blocked.", r.sender) } } },
        )
    }
}

// MARK: the sheets

/** The Groups forms and lists, attached with the library's (`LibraryChrome`). */
@Composable
fun GroupsChrome(model: AppModel) {
    val workbench = model.workbench
    val close = { workbench.groupSheet = null }
    when (val sheet = workbench.groupSheet) {
        GroupSheet.New -> InviteDialog(model, null, close)
        is GroupSheet.Invite -> InviteDialog(model, sheet.group, close)
        is GroupSheet.Rename -> RenameGroupDialog(model, sheet.group, close)
        GroupSheet.Join -> JoinGroupDialog(model, close)
        is GroupSheet.ShareApp -> ShareToGroupDialog(model, sheet.app, close)
        is GroupSheet.PickApp -> PickAppDialog(model, sheet.group, close)
        GroupSheet.Invitations -> InvitationsDialog(model, close)
        GroupSheet.Blocked -> BlockedDialog(model, close)
        is GroupSheet.Outcomes -> OutcomesDialog(sheet.group, sheet.outcomes, close)
        null -> {}
    }
}

/** New group (`group` null) or Invite people to it. */
@Composable
private fun InviteDialog(model: AppModel, group: GroupSummary?, dismiss: () -> Unit) {
    val workbench = model.workbench
    var name by remember { mutableStateOf("") }
    var emails by remember { mutableStateOf("") }
    var message by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val list = addresses(emails)
    val ready = !busy && list.size <= 20 && (if (group == null) name.isNotBlank() else list.isNotEmpty())
    fun go() {
        busy = true
        error = null
        model.launch {
            try {
                val (g, outcomes) = if (group == null) model.call { it.createGroup(name, list, message) }
                else group to model.call { it.inviteToGroup(group.id, list, message) }
                if (group == null) model.show(tr("“%@” is made.", g.name))
                workbench.groupsChanged++
                workbench.groupSheet = if (outcomes.isEmpty()) null else GroupSheet.Outcomes(g.name, outcomes)
                workbench.showGroups(model.wideScreen, g.id)
            } catch (e: Exception) {
                error = e.said
                busy = false
            }
        }
    }
    SharingDialog(
        if (group == null) tr("New group") else tr("Invite people to “%@”", group.name), dismiss, tr("Cancel"),
        confirm = { TextButton(onClick = { go() }, enabled = ready) { Text(if (group == null) tr("Make the group") else tr("Invite")) } },
    ) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            GroupNote(tr("Invite people by their email address. Those who use this server find the invitation in their Inbox; the others get an email on how to join."))
            if (group == null) {
                GroupHeading(tr("Name"))
                OutlinedTextField(name, { name = it.take(60) }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), singleLine = true, placeholder = { Text(tr("Book club")) })
            }
            GroupHeading(tr("Email addresses"))
            OutlinedTextField(
                emails, { emails = it }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), minLines = 2, maxLines = 6,
                placeholder = { Text(tr("ann@example.com, bob@example.com")) },
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Email),
            )
            GroupNote(tr("Separate them with commas, spaces or new lines. At most 20 at a time."))
            GroupHeading(tr("Message to people without an account (optional)"))
            OutlinedTextField(
                message, { message = it.take(1000) }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), minLines = 3, maxLines = 8,
                placeholder = { Text(tr("Why they might like to join")) },
            )
            ErrorText(error)
        }
    }
}

@Composable
private fun OutcomesDialog(group: String, outcomes: List<InviteOutcome>, dismiss: () -> Unit) {
    SharingDialog(tr("Invitations to “%@”", group), dismiss) {
        LazyColumn(Modifier.fillMaxSize()) {
            items(outcomes) { o ->
                val bad = o.outcome in setOf("invalid", "full", "not_emailed", "no_mail")
                ListItem(
                    headlineContent = { Text(o.email) },
                    supportingContent = { Text(outcomeText(o.outcome), color = if (bad) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant) },
                )
                HorizontalDivider()
            }
        }
    }
}

private fun outcomeText(outcome: String) = when (outcome) {
    "invited" -> tr("The invitation is in their Inbox")
    "emailed" -> tr("Sent an email on how to join")
    "waiting" -> tr("The invitation waits for an account with this address")
    "no_mail" -> tr("This server sends no email: tell them yourself to sign up with this address")
    "not_emailed" -> tr("The email could not be sent (your daily limit?): tell them yourself to sign up with this address")
    "member" -> tr("Already in the group")
    "already" -> tr("Already invited")
    "full" -> tr("Not invited: too many invitations are waiting")
    "yourself" -> tr("That is you")
    else -> tr("Not an email address")
}

@Composable
private fun RenameGroupDialog(model: AppModel, group: GroupSummary, dismiss: () -> Unit) {
    var name by remember { mutableStateOf(group.name) }
    var error by remember { mutableStateOf<String?>(null) }
    SharingDialog(
        tr("Rename the group"), dismiss, tr("Cancel"),
        confirm = {
            TextButton(onClick = {
                model.launch {
                    try {
                        val g = model.call { it.renameGroup(group.id, name) }
                        model.show(tr("The group is called “%@” now.", g.name))
                        model.workbench.groupsChanged++
                        dismiss()
                    } catch (e: Exception) {
                        error = e.said
                    }
                }
            }, enabled = name.isNotBlank()) { Text(tr("Save")) }
        },
    ) {
        GroupHeading(tr("Name"))
        OutlinedTextField(name, { name = it.take(60) }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), singleLine = true)
        ErrorText(error)
    }
}

@Composable
private fun JoinGroupDialog(model: AppModel, dismiss: () -> Unit) {
    var name by remember { mutableStateOf("") }
    var owner by remember { mutableStateOf("") }
    var note by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    SharingDialog(
        tr("Join a group"), dismiss, tr("Cancel"),
        confirm = {
            TextButton(onClick = {
                busy = true
                model.launch {
                    try {
                        model.call { it.askToJoin(name, owner.trim(), note) }
                        model.show(tr("Request sent. Once you are let in, the group is under Groups > My groups."))
                        dismiss()
                    } catch (e: Exception) {
                        error = e.said
                        busy = false
                    }
                }
            }, enabled = !busy && name.isNotBlank() && looksLikeEmail(owner)) { Text(tr("Ask to join")) }
        },
    ) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            GroupNote(tr("Ask whoever made it to let you in. If there is such a group, they see your request."))
            GroupHeading(tr("Name of the group"))
            OutlinedTextField(name, { name = it.take(60) }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), singleLine = true)
            GroupHeading(tr("Email address of whoever made it"))
            OutlinedTextField(
                owner, { owner = it }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), singleLine = true,
                placeholder = { Text(tr("name@example.com")) },
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Email),
            )
            GroupHeading(tr("Note (optional)"))
            OutlinedTextField(note, { note = it.take(500) }, Modifier.fillMaxWidth().padding(horizontal = 20.dp), minLines = 2, placeholder = { Text(tr("Who you are")) })
            ErrorText(error)
        }
    }
}

/** Share this app with a group: one of yours. */
@Composable
private fun ShareToGroupDialog(model: AppModel, app: AppSummary, dismiss: () -> Unit) {
    var groups by remember { mutableStateOf<List<GroupSummary>?>(null) }
    var picked by remember { mutableStateOf<String?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) { try { groups = model.call { it.groups() } } catch (e: Exception) { error = e.said } }
    SharingDialog(
        tr("Share “%@” with a group", app.title), dismiss, tr("Cancel"),
        confirm = {
            TextButton(onClick = {
                val g = groups?.firstOrNull { it.id == picked } ?: return@TextButton
                model.launch {
                    try {
                        model.call { it.shareToGroup(g.id, app.id) }
                        model.show(tr("“%1\$@” is in “%2\$@” now.", app.title, g.name))
                        model.workbench.groupsChanged++
                        dismiss()
                    } catch (e: Exception) {
                        error = e.said
                    }
                }
            }, enabled = picked != null) { Text(tr("Share")) }
        },
    ) {
        val l = groups
        when {
            error != null -> ErrorText(error)
            l == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
            l.isEmpty() -> Message(tr("My groups"), tr("You are not in any group yet: make one with Groups > New group…"))
            else -> LazyColumn(Modifier.fillMaxSize()) {
                items(l, key = { it.id }) { g ->
                    ListItem(
                        headlineContent = { Text(g.name) },
                        supportingContent = { Text(if (g.members == 1) tr("%lld member", g.members) else tr("%lld members", g.members)) },
                        leadingContent = { RadioButton(picked == g.id, onClick = { picked = g.id }) },
                        modifier = Modifier.clickable { picked = g.id },
                    )
                }
            }
        }
    }
}

/** Share one of your apps with this group, from its page. */
@Composable
private fun PickAppDialog(model: AppModel, group: GroupSummary, dismiss: () -> Unit) {
    val mine = model.apps.filter { !it.downloaded }.ifEmpty { model.apps }
    SharingDialog(tr("Share which app with “%@”?", group.name), dismiss, tr("Cancel")) {
        if (mine.isEmpty()) Message(tr("Share an app…"), tr("Your library has no apps to share yet."))
        else LazyColumn(Modifier.fillMaxSize()) {
            items(mine, key = { it.id }) { a ->
                ListItem(
                    headlineContent = { Text(a.title) },
                    modifier = Modifier.clickable {
                        model.launch {
                            try {
                                model.call { it.shareToGroup(group.id, a.id) }
                                model.show(tr("“%1\$@” is in “%2\$@” now.", a.title, group.name))
                                model.workbench.groupsChanged++
                                dismiss()
                            } catch (e: Exception) {
                                model.show(e.said)
                            }
                        }
                    },
                )
                HorizontalDivider()
            }
        }
    }
}

@Composable
private fun InvitationsDialog(model: AppModel, dismiss: () -> Unit) {
    var inbox by remember { mutableStateOf<GroupInbox?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) { try { inbox = model.call { it.groupInbox() } } catch (e: Exception) { error = e.said } }
    // Count again what is left for the message box (InboxWatch).
    androidx.compose.runtime.DisposableEffect(Unit) { onDispose { model.recountInbox() } }
    SharingDialog(tr("Invitations and requests"), dismiss) {
        val l = inbox
        when {
            error != null -> ErrorText(error)
            l == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
            l.count == 0 -> Message(tr("Invitations and requests"), tr("Nothing waiting."))
            else -> Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) { GroupInboxRows(model, l) {} }
        }
    }
}

@Composable
private fun BlockedDialog(model: AppModel, dismiss: () -> Unit) {
    var people by remember { mutableStateOf<List<BlockedPerson>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) { try { people = model.call { it.blockedPeople() } } catch (e: Exception) { error = e.said } }
    SharingDialog(tr("Blocked people"), dismiss) {
        GroupNote(tr("Nothing from them reaches you: invitations, requests to join, apps. They are not told."))
        val l = people
        when {
            error != null -> ErrorText(error)
            l == null -> Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
            l.isEmpty() -> Message(tr("Blocked people"), tr("You have not blocked anyone."))
            else -> LazyColumn(Modifier.fillMaxSize()) {
                items(l, key = { it.id }) { p ->
                    ListItem(
                        headlineContent = { Text(p.name.ifEmpty { p.email }) },
                        supportingContent = { Text(p.email + " · " + tr("Blocked %@", relative(p.at))) },
                        trailingContent = {
                            TextButton(onClick = {
                                model.launch {
                                    try {
                                        model.call { it.unblock(p.id) }
                                        people = people?.filter { it.id != p.id }
                                        model.show(tr("%@ is unblocked.", p.name.ifEmpty { p.email }))
                                    } catch (e: Exception) {
                                        model.show(e.said)
                                    }
                                }
                            }) { Text(tr("Unblock")) }
                        },
                    )
                    HorizontalDivider()
                }
            }
        }
    }
}

/** The phone's Groups tab: the list, or the group open in it (Back goes to the list). */
@Composable
fun GroupsTab(model: AppModel) {
    val workbench = model.workbench
    val open = workbench.openGroup
    BackHandler(enabled = open != null) { workbench.openGroup = null }
    if (open != null) GroupPage(model, open) else GroupsList(model)
}
