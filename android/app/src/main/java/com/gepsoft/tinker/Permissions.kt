package com.gepsoft.tinker

import android.content.Context
import android.content.pm.PackageManager
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CompletableDeferred

/** Android's own permissions (the camera and microphone for `tinker.media`), asked
 *  for once the user has allowed the app in Tinker's approval. */
object Permissions {
    private var launcher: ActivityResultLauncher<Array<String>>? = null
    private var pending: CompletableDeferred<Boolean>? = null

    /** Called from the activity's onCreate. */
    fun register(activity: ComponentActivity) {
        launcher = activity.registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { result ->
            pending?.complete(result.values.all { it })
            pending = null
        }
    }

    /** True when every permission is granted (asking for the missing ones). */
    suspend fun request(context: Context, permissions: List<String>): Boolean {
        val missing = permissions.filter { ContextCompat.checkSelfPermission(context, it) != PackageManager.PERMISSION_GRANTED }
        if (missing.isEmpty()) return true
        val launcher = launcher ?: return false
        pending?.complete(false)
        val answer = CompletableDeferred<Boolean>().also { pending = it }
        launcher.launch(missing.toTypedArray())
        return answer.await()
    }
}
