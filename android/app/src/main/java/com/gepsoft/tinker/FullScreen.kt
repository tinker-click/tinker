package com.gepsoft.tinker

import android.graphics.Color
import android.view.View
import android.view.ViewGroup
import android.webkit.WebChromeClient
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * A page's own full screen (`element.requestFullscreen()`, a video's button): WebView
 * hands over a view to show, which goes over everything until the page leaves it or the
 * person presses Back or Esc. (The app alone on the screen is `Workbench.fullScreen`.)
 */
object PageFullScreen {
    var active by mutableStateOf(false)
        private set

    private var activity: ComponentActivity? = null
    private var view: View? = null
    private var callback: WebChromeClient.CustomViewCallback? = null
    private val back = object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() = exit()
    }

    /** Called from the activity's onCreate. */
    fun register(activity: ComponentActivity) {
        this.activity = activity
    }

    /** Called from the activity's onDestroy: the page goes with it (rotating, closing). */
    fun release(activity: ComponentActivity) {
        if (this.activity !== activity) return
        exit()
        this.activity = null
    }

    fun show(view: View, callback: WebChromeClient.CustomViewCallback, backdrop: Int) {
        val activity = activity
        if (activity == null || this.view != null) return callback.onCustomViewHidden()
        view.setBackgroundColor(backdrop)
        activity.findViewById<ViewGroup>(android.R.id.content)
            .addView(view, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        activity.onBackPressedDispatcher.addCallback(activity, back)
        this.view = view
        this.callback = callback
        active = true
    }

    /** The page left full screen. */
    fun hide() {
        view?.let { (it.parent as? ViewGroup)?.removeView(it) }
        view = null
        callback = null
        back.remove()
        active = false
    }

    /** The person left full screen: the page is told. */
    fun exit() {
        val told = callback
        hide()
        told?.onCustomViewHidden()
    }
}

/** A page in a web view can go full screen. */
open class FullScreenChrome : WebChromeClient() {
    /** Behind what the page leaves transparent. */
    open val backdrop: Int get() = Color.BLACK

    override fun onShowCustomView(view: View, callback: CustomViewCallback) = PageFullScreen.show(view, callback, backdrop)
    override fun onHideCustomView() = PageFullScreen.hide()
}
