package com.gepsoft.tinker

import android.content.Context
import android.content.SharedPreferences
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey

/** The session token and the model providers' API keys live in encrypted preferences
 *  (Keystore-backed; the keychain on iOS); the rest is in plain preferences. */
class SecureStore(context: Context) {
    private val secure: SharedPreferences = EncryptedSharedPreferences.create(
        context,
        "tinker_secure",
        MasterKey.Builder(context).setKeyScheme(MasterKey.KeyScheme.AES256_GCM).build(),
        EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
        EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM,
    )

    var token: String?
        get() = get("token")
        set(v) = set("token", v)

    fun get(key: String): String? = secure.getString(key, null)?.ifEmpty { null }

    fun set(key: String, value: String?) =
        secure.edit().apply { if (value.isNullOrEmpty()) remove(key) else putString(key, value) }.apply()
}
