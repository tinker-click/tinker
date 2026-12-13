package com.gepsoft.tinker

import android.app.Activity
import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.android.billingclient.api.BillingClient
import com.android.billingclient.api.BillingClientStateListener
import com.android.billingclient.api.BillingFlowParams
import com.android.billingclient.api.BillingResult
import com.android.billingclient.api.PendingPurchasesParams
import com.android.billingclient.api.ProductDetails
import com.android.billingclient.api.Purchase
import com.android.billingclient.api.PurchasesUpdatedListener
import com.android.billingclient.api.QueryProductDetailsParams
import com.android.billingclient.api.QueryPurchasesParams
import com.android.billingclient.api.queryProductDetails
import com.android.billingclient.api.queryPurchasesAsync
import org.json.JSONArray
import org.json.JSONObject

// Credit on Google Play (docs/MOBILE-CREDIT-DESIGN.md): the plan and credit the server keeps for the person
// (`GET /v1/billing`), and Add credit as a consumable in-app product. The app never adds credit itself: it sends
// each purchase to the server (`POST /v1/billing/google`), which asks Google about it, credits it once and
// consumes it. Purchases the server has not seen yet (a crash, no network, a pending payment that went through
// later) are sent again at launch and whenever the app comes back to the front; the server's dedupe makes that safe.

/** A pack the server sells in a store: the store's product, and the credit it gives (set on the server). */
data class StorePack(val productId: String, val name: String, val credit: String)

/** What `GET /v1/billing` says. `googlePacks` is empty unless Google sells (older servers have no `stores`). */
data class Billing(
    val plan: String,
    val balance: String,
    val planCredit: String,
    val boughtCredit: String,
    val subscription: JSONObject?,
    /** Plan key → its name. */
    val plans: Map<String, String>,
    /** This person's token, which Play keeps with the purchase so the server can tell it is theirs. */
    val storeAccount: String?,
    val googlePacks: List<StorePack>,
) {
    /** The plan, as a line: pay as you go, or which plan and when it renews or ends (the desktop's `planLine`). */
    val planLine: String
        get() {
            val s = subscription
            val status = s?.optString("status") ?: ""
            if (s == null || plan == "payg" || status !in setOf("active", "trialing", "past_due", "paused")) return tr("Pay as you go")
            val name = plans[plan] ?: plan
            val date = s.optStringOrNull("period_ends_at")?.substringBefore('T') ?: ""
            return when (status) {
                "active" -> if (s.optStringOrNull("scheduled_change") == "cancel") tr("%1\$@, ends on %2\$@", name, date)
                    else tr("%1\$@, renews on %2\$@", name, date)
                "trialing" -> tr("%1\$@, renews on %2\$@", name, date)
                "paused" -> tr("%@, paused", name)
                else -> tr("%@: the last payment did not go through", name)
            }
        }

    /** "$x from your plan, until it renews, and $y bought.", when part of the credit is the plan's. */
    val creditParts: String?
        get() = if (planCredit.isNotEmpty() && planCredit != "$0.00") tr("%1\$@ from your plan, until it renews, and %2\$@ bought.", planCredit, boughtCredit) else null

    companion object {
        fun from(o: JSONObject): Billing {
            val plans = o.optJSONArray("plans")?.let { a ->
                (0 until a.length()).mapNotNull { a.optJSONObject(it) }.associate { it.optString("key") to it.optString("name") }
            } ?: emptyMap()
            val google = o.optJSONObject("stores")?.optJSONObject("google")
            val packs = if (google?.optBoolean("ready") == true) google.optJSONArray("packs")?.let { a ->
                (0 until a.length()).mapNotNull { a.optJSONObject(it) }.map {
                    StorePack(it.optString("product_id"), it.optString("name"), it.optString("credit"))
                }.filter { it.productId.isNotEmpty() }
            } ?: emptyList() else emptyList()
            return Billing(
                plan = o.optString("plan"),
                balance = o.optString("balance"),
                planCredit = o.optString("plan_credit"),
                boughtCredit = o.optString("bought_credit"),
                subscription = o.optJSONObject("subscription"),
                plans = plans,
                storeAccount = o.optStringOrNull("store_account")?.ifEmpty { null },
                googlePacks = packs,
            )
        }
    }
}

/** One model's use (`GET /v1/account/usage`). Costs are the server's "$1.23". */
data class ModelUse(val model: String, val calls: Int, val input: Long, val output: Long, val cost: String)

data class UsagePart(val calls: Int, val cost: String, val models: List<ModelUse>) {
    companion object {
        fun from(o: JSONObject) = UsagePart(o.optInt("calls"), o.optString("cost"), o.optJSONArray("models")?.let { a ->
            (0 until a.length()).mapNotNull { a.optJSONObject(it) }.map {
                ModelUse(it.optString("model"), it.optInt("calls"), it.optLong("input"), it.optLong("output"), it.optString("cost"))
            }
        } ?: emptyList())
    }
}

/** This month by model, the last seven days (`week`, null from an older server) and the months before ("2026-11" → cost). */
data class Usage(val month: UsagePart, val week: UsagePart?, val months: List<Pair<String, String>>) {
    companion object {
        fun from(o: JSONObject) = Usage(
            UsagePart.from(o), o.optJSONObject("week")?.let(UsagePart::from),
            o.optJSONArray("months")?.let { a ->
                (0 until a.length()).mapNotNull { a.optJSONObject(it) }.map { it.optString("month") to it.optString("cost") }
            } ?: emptyList(),
        )
    }
}

// MARK: the server

/** The plan and credit; null where nothing is sold or counted (the library on the device, a server too old to say). */
suspend fun ApiClient.billing(): Billing? {
    if (isOnDevice) return null
    val (code, text) = exchange("v1/billing")
    if (code !in 200..299) return null
    return runCatching { Billing.from(JSONObject(text)) }.getOrNull()
}

/** What the person used of the model through the server; null when nothing is counted (an older server). */
suspend fun ApiClient.accountUsage(): Usage? {
    if (isOnDevice) return null
    val (code, text) = exchange("v1/account/usage")
    if (code == 404 || code == 405) return null
    if (code !in 200..299) throw ApiError.Server(text.take(300).ifEmpty { "The server answered $code." })
    return runCatching { Usage.from(JSONObject(text)) }.getOrNull()
}

/** Everything the server keeps about the person outside their library (`GET /v1/account/data`), as JSON text. */
suspend fun ApiClient.accountData(): String = request("v1/account/data", auth = true)

/** The person's library as a SQLite file, whatever their role (`GET /v1/account/library`). */
suspend fun ApiClient.accountLibrary(): ByteArray =
    download("v1/account/library") ?: throw ApiError.Server("The server does not export libraries.")

/** Delete the account and everything that is the person's on the server; `email` is their address, typed again.
 *  A refusal (the only administrator, a plan that still renews, a wrong address) throws with the server's reason. */
suspend fun ApiClient.deleteAccount(email: String) {
    val (code, text) = exchange("v1/account", "DELETE", JSONObject().put("email", email).toString())
    if (code !in 200..299) throw ApiError.Server(text.take(300).ifEmpty { "The server answered $code." })
}

/** A Play purchase, for the server to check and credit: its status and body (the billing summary on 200). */
suspend fun ApiClient.sendGooglePurchase(productId: String, token: String): Pair<Int, String> =
    exchange("v1/billing/google", "POST", JSONObject().put("product_id", productId).put("purchase_token", token).toString())

// MARK: the store

/** A model call was refused for want of credit (the server's `OUT_OF_CREDIT`, seen by `inOwnWords`): when it was. */
object OutOfCredit {
    const val MARKER = "You are out of Tinker credit."
    var noticed by mutableStateOf(0L)
}

/**
 * The plan and credit, and Play Billing. Add credit shows only when the server's Google store sells (`ready`
 * with packs) and Play's billing client connected: without Google Play (a sideloaded copy, no Play services)
 * it never does, and nothing is offered.
 */
class CreditStore(private val app: Application, private val model: AppModel) : PurchasesUpdatedListener {
    /** What the server last said; null until asked, or where nothing is sold. */
    var billing by mutableStateOf<Billing?>(null); private set
    /** Play's billing client is connected. */
    var playReady by mutableStateOf(false); private set
    /** The store's details of the server's packs (the localized price), by product id. */
    var products by mutableStateOf<Map<String, ProductDetails>>(emptyMap()); private set
    /** What happened to the last purchase, for the screens that show the credit. */
    var note by mutableStateOf<String?>(null)
    /** A purchase is on its way: from the Play sheet to the server's answer. */
    var buying by mutableStateOf(false); private set
    /** The pack list (Add credit) and the out-of-credit card. */
    var showPacks by mutableStateOf(false)
    var showOutOfCredit by mutableStateOf(false)

    /** This store sells credit here. */
    val sells: Boolean get() = playReady && billing?.googlePacks?.isNotEmpty() == true

    private var client: BillingClient? = null
    private var connecting = false
    /** The out-of-credit card opens at most once a minute. */
    private var offered = 0L
    private var seen = 0L
    /** Purchase tokens being sent now, so a resume during a send does not send it twice. */
    private val sending = mutableSetOf<String>()

    /** Only a server account that uses the model has credit. */
    private val applies get() = model.phase == AppModel.Phase.Ready && !model.onDevice && model.role.usesModel

    /** Ask the server again, and connect to Play the first time it sells something. */
    suspend fun refresh(): Billing? {
        if (!applies) { billing = null; return null }
        val b = runCatching { model.call { it.billing() } }.getOrNull()
        billing = b
        if (b != null && b.googlePacks.isNotEmpty()) {
            if (playReady) loadProducts() else connect()
        }
        return b
    }

    /** Launch, sign-in, or back to the front: the credit again, and any purchase the server has not seen. */
    fun resumed() {
        if (!applies) return
        model.launch {
            refresh()
            if (playReady) recover()
        }
    }

    /** Signed out: nothing of the account stays. */
    fun reset() {
        billing = null
        note = null
        showPacks = false
        showOutOfCredit = false
        offered = 0L
    }

    private fun connect() {
        if (connecting || playReady) return
        connecting = true
        val c = client ?: BillingClient.newBuilder(app)
            .setListener(this)
            .enablePendingPurchases(PendingPurchasesParams.newBuilder().enableOneTimeProducts().build())
            // Play reconnects by itself when a call finds the service gone.
            .enableAutoServiceReconnection()
            .build().also { client = it }
        try {
            c.startConnection(object : BillingClientStateListener {
                override fun onBillingSetupFinished(result: BillingResult) {
                    connecting = false
                    playReady = result.responseCode == BillingClient.BillingResponseCode.OK
                    if (playReady) model.launch {
                        loadProducts()
                        recover()
                    }
                }

                override fun onBillingServiceDisconnected() {
                    connecting = false
                    playReady = false
                }
            })
        } catch (e: Exception) {
            // No Play Store at all: Add credit stays hidden.
            connecting = false
            playReady = false
        }
    }

    /** The localized prices of the packs the server sells. */
    private suspend fun loadProducts() {
        val c = client ?: return
        val ids = billing?.googlePacks?.map { it.productId } ?: return
        if (ids.isEmpty() || ids.all { it in products }) return
        val params = QueryProductDetailsParams.newBuilder().setProductList(ids.map {
            QueryProductDetailsParams.Product.newBuilder().setProductId(it).setProductType(BillingClient.ProductType.INAPP).build()
        }).build()
        val result = runCatching { c.queryProductDetails(params) }.getOrNull() ?: return
        if (result.billingResult.responseCode == BillingClient.BillingResponseCode.OK) {
            products = result.productDetailsList.orEmpty().associateBy { it.productId }
        }
    }

    /** The packs to offer: those the server sells that Play knows, in the server's order. */
    val packs: List<Pair<StorePack, ProductDetails>>
        get() = billing?.googlePacks?.mapNotNull { p -> products[p.productId]?.let { p to it } } ?: emptyList()

    /** Open Play's purchase sheet for a pack, with the person's store token on it. */
    fun buy(activity: Activity, pack: StorePack) {
        val c = client
        val details = products[pack.productId]
        val account = billing?.storeAccount
        if (c == null || details == null || account == null || !playReady) {
            note = tr("Purchases aren't available on this device.")
            return
        }
        val params = BillingFlowParams.newBuilder()
            .setProductDetailsParamsList(listOf(BillingFlowParams.ProductDetailsParams.newBuilder().setProductDetails(details).build()))
            .setObfuscatedAccountId(account)
            .build()
        note = null
        val result = c.launchBillingFlow(activity, params)
        buying = result.responseCode == BillingClient.BillingResponseCode.OK
        if (!buying) note = result.debugMessage.ifEmpty { tr("Purchases aren't available on this device.") }
    }

    override fun onPurchasesUpdated(result: BillingResult, purchases: MutableList<Purchase>?) {
        when (result.responseCode) {
            BillingClient.BillingResponseCode.OK -> model.launch {
                for (p in purchases.orEmpty()) send(p, quiet = false)
                buying = false
            }
            BillingClient.BillingResponseCode.USER_CANCELED -> buying = false
            // An earlier purchase of this pack that the server has not consumed yet: send it now.
            BillingClient.BillingResponseCode.ITEM_ALREADY_OWNED -> model.launch { recover(); buying = false }
            else -> {
                buying = false
                note = result.debugMessage.ifEmpty { tr("Purchases aren't available on this device.") }
            }
        }
    }

    /** Every purchase Play still holds (not consumed yet: the server has not credited it, or not consumed it). */
    private suspend fun recover() {
        val c = client ?: return
        if (!applies) return
        val params = QueryPurchasesParams.newBuilder().setProductType(BillingClient.ProductType.INAPP).build()
        val result = runCatching { c.queryPurchasesAsync(params) }.getOrNull() ?: return
        if (result.billingResult.responseCode != BillingClient.BillingResponseCode.OK) return
        for (p in result.purchasesList) send(p, quiet = true)
    }

    /** Send a purchase to the server. `quiet`: one found again, which says only when it added credit. */
    private suspend fun send(p: Purchase, quiet: Boolean) {
        if (p.purchaseState == Purchase.PurchaseState.PENDING) {
            if (!quiet) note = tr("Your purchase is waiting for approval. The credit is added once it goes through.")
            return
        }
        if (p.purchaseState != Purchase.PurchaseState.PURCHASED || !sending.add(p.purchaseToken)) return
        try {
            for (product in p.products) {
                val (code, text) = try {
                    model.call { it.sendGooglePurchase(product, p.purchaseToken) }
                } catch (e: ApiError) {
                    // No network or signed out: Play keeps the purchase, and it is sent again next time.
                    if (!quiet) note = e.message
                    return
                }
                when (code) {
                    200 -> {
                        val o = runCatching { JSONObject(text) }.getOrNull()
                        o?.let { billing = Billing.from(it) }
                        val added = o?.optString("added")?.ifEmpty { null }
                        if (added != null && (!quiet || added != "$0.00")) {
                            note = tr("%@ of credit added. Thank you!", added)
                            if (quiet) model.show(note!!)
                        }
                    }
                    202 -> if (!quiet) note = tr("Your purchase is waiting for approval. The credit is added once it goes through.")
                    // Not a purchase for this account, or credited to another one: the server says why.
                    402, 409 -> note = text.take(300).ifEmpty { null }
                    // The store is not set up or cannot be reached: Play keeps it, and it goes again later.
                    else -> if (!quiet) note = text.take(300).ifEmpty { "The server answered $code." }
                }
            }
        } finally {
            sending.remove(p.purchaseToken)
        }
    }

    /** A call was refused for want of credit: the card with the credit and the last week's use, when this store
     *  sells (as the desktop's `offerCredit`), at most once a minute. */
    suspend fun offer(noticedAt: Long) {
        // Each refusal is looked at once, even when the screen that watches for them comes back.
        if (noticedAt <= seen) return
        seen = noticedAt
        if (System.currentTimeMillis() - offered < 60_000) return
        refresh()
        if (!sells) return
        offered = System.currentTimeMillis()
        showOutOfCredit = true
    }
}

/** JSON text, indented, for a person to read (the data in Download my data). */
internal fun pretty(text: String): String = runCatching {
    when (val v = org.json.JSONTokener(text).nextValue()) {
        is JSONObject -> v.toString(2)
        is JSONArray -> v.toString(2)
        else -> text
    }
}.getOrDefault(text)
