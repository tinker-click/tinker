package com.gepsoft.tinker

import android.content.Context
import android.provider.Settings
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

// Settings > Reduce motion (the desktop's, ui/theme.js): System follows Android's "Remove
// animations"; On and Off force it. Kept on this device. Busy spinners keep moving.
object Motion {
    val choices = listOf("system", "on", "off")

    private var appContext: Context? = null
    var choice by mutableStateOf("system")
        private set

    fun load(context: Context) {
        appContext = context.applicationContext
        choice = prefs(context).getString("motion", null)?.takeIf { it in choices } ?: "system"
    }

    fun set(value: String) {
        choice = value
        appContext?.let { prefs(it).edit().putString("motion", value).apply() }
    }

    fun label(id: String): String = when (id) {
        "on" -> tr("On")
        "off" -> tr("Off")
        else -> tr("System")
    }

    val reduced: Boolean
        get() = when (choice) {
            "on" -> true
            "off" -> false
            else -> appContext?.let {
                Settings.Global.getFloat(it.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
            } ?: false
        }

    /** `enter`, or none while motion is reduced. */
    fun enter(enter: EnterTransition): EnterTransition = if (reduced) EnterTransition.None else enter
    fun exit(exit: ExitTransition): ExitTransition = if (reduced) ExitTransition.None else exit

    private fun prefs(context: Context) = context.getSharedPreferences("tinker", Context.MODE_PRIVATE)
}
