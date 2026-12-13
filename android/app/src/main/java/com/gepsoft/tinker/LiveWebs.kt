package com.gepsoft.tinker

import android.app.ActivityManager
import android.content.ComponentCallbacks2
import android.content.Context
import android.content.ContextWrapper
import android.content.res.Configuration
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner

/**
 * Parked apps keep running, as on the desktop (`ui/js/stage/tasks.js`; LiveWebs.swift): when a
 * stage leaves the screen (another app takes the tablet's stage, a phone leaves its New tab) its web views are not torn down. They move to an invisible frame under the
 * activity's content, still attached and never paused so their timers, audio and bridge keep
 * going, and the stage takes the very same web view back when it returns: nothing reloads.
 *
 * Memory: only the most recently parked `LIMIT` web views stay alive; the older ones are let go
 * and reload when their stage comes back. They go with the activity too (rotating recreates it,
 * and a web view belongs to the activity it was made in).
 */
internal object LiveWebs {
    /** Web views kept running off screen at once. */
    const val LIMIT = 4

    /** A window's page, by its address (`peer`). `key` and `html` tell whether it is still the page
     *  wanted (`StageSession.pageKey`). `holder`: the composable that shows it now. Compose builds the
     *  new one before it releases the old (the layout changing width): only the current one may park it. */
    class Entry(val host: WidgetHost, val peer: String, val key: String, val html: String, var holder: Any)

    /** Web views on screen or parked, by the window's address. */
    private val entries = mutableMapOf<String, Entry>()
    /** Parked ones, most recent first. */
    private val parked = mutableListOf<String>()
    private var lot: ViewGroup? = null
    private var lotActivity: ComponentActivity? = null
    private var listening = false

    /** The page a window had when it left, if it is still the same page. */
    fun take(peer: String, key: String, html: String, holder: Any): WidgetHost? {
        purge()
        val e = entries[peer] ?: return null
        parked.remove(peer)
        if (e.key != key || e.html != html) {
            discard(peer)
            return null
        }
        (e.host.root.parent as? ViewGroup)?.removeView(e.host.root)
        e.holder = holder
        return e.host
    }

    /** A window's page is on screen for the first time: remember it. */
    fun register(entry: Entry, context: Context) {
        listen(context)
        entries[entry.peer] = entry
    }

    /** The window left the screen. Its page keeps running if its stage is open and still shows it. */
    fun leave(peer: String, host: WidgetHost, holder: Any) {
        val e = entries[peer]
        // Not this page's entry (a newer page took its place).
        if (e == null || e.host !== host) return host.tearDown()
        // Another composable has taken the page since: leave it be.
        if (e.holder !== holder) return
        val lot = if (wanted(e)) parkingLot(host.activity) else null
        if (lot == null) return discard(peer)
        val root = host.root
        // The size it had, so the page does not lay itself out again while it is away.
        val size = FrameLayout.LayoutParams(
            root.width.takeIf { it > 0 } ?: ViewGroup.LayoutParams.MATCH_PARENT,
            root.height.takeIf { it > 0 } ?: ViewGroup.LayoutParams.MATCH_PARENT,
        )
        host.web?.clearFocus()
        (root.parent as? ViewGroup)?.removeView(root)
        lot.addView(root, size)
        parked.remove(peer)
        parked.add(0, peer)
        while (parked.size > LIMIT) discard(parked.last())
        purge()
    }

    /** A stage closed, the apps changed, or signing out: let go of the pages nothing will come back to. */
    fun purge() {
        for (peer in parked.toList()) {
            val e = entries[peer]
            if (e == null || !wanted(e)) discard(peer)
        }
    }

    /** Tear a page down for good. */
    fun discard(peer: String) {
        parked.remove(peer)
        entries.remove(peer)?.host?.tearDown()
    }

    fun isParked(peer: String) = peer in parked

    private fun wanted(e: Entry): Boolean {
        val session = e.host.session
        return session.model.workbench.isOpen(session) && session.pageKey(e.peer) == e.key
    }

    private fun discardParked() = parked.toList().forEach(::discard)

    /** Short of memory, the parked pages go first (their stages reload on return). From Android 14 an
     *  app is told only that it went to the background, which is not by itself a shortage: the system is asked. */
    @Suppress("DEPRECATION")
    private fun listen(context: Context) {
        if (listening) return
        listening = true
        val app = context.applicationContext
        app.registerComponentCallbacks(object : ComponentCallbacks2 {
            override fun onConfigurationChanged(newConfig: Configuration) {}
            override fun onLowMemory() = discardParked()
            override fun onTrimMemory(level: Int) {
                val short = when {
                    level == ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW || level == ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL -> true
                    level >= ComponentCallbacks2.TRIM_MEMORY_MODERATE -> true
                    level >= ComponentCallbacks2.TRIM_MEMORY_BACKGROUND -> {
                        val info = ActivityManager.MemoryInfo()
                        (app.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager)?.getMemoryInfo(info)
                        info.lowMemory
                    }
                    else -> false
                }
                if (short) discardParked()
            }
        })
    }

    /** An invisible frame under everything in the activity: attached, so the pages keep running, but
     *  never seen or touched. (Transparent, not hidden: a web view that is not VISIBLE slows its timers.) */
    private fun parkingLot(activity: ComponentActivity?): ViewGroup? {
        if (activity == null || activity.isDestroyed || activity.isFinishing) return null
        lot?.takeIf { lotActivity === activity }?.let { return it }
        val content = activity.findViewById<ViewGroup>(android.R.id.content) ?: return null
        val made = ParkingLot(activity)
        content.addView(made, 0, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        lot = made
        lotActivity = activity
        activity.lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onDestroy(owner: LifecycleOwner) {
                discardParked()
                if (lotActivity === activity) {
                    lot = null
                    lotActivity = null
                }
            }
        })
        return made
    }

    private class ParkingLot(context: Context) : FrameLayout(context) {
        init {
            alpha = 0f
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            descendantFocusability = ViewGroup.FOCUS_BLOCK_DESCENDANTS
        }

        // It lies under the Compose view, and what that leaves unhandled would reach a parked page.
        override fun dispatchTouchEvent(ev: MotionEvent) = false
        override fun dispatchGenericMotionEvent(event: MotionEvent) = false
    }
}

/** The activity a web view is made in, behind any wrapper. */
internal tailrec fun Context.findActivity(): ComponentActivity? = when (this) {
    is ComponentActivity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}
