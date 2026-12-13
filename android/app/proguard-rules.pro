# R8 rules for release builds (build.gradle.kts).

# The engine: UniFFI's generated bindings (uniffi.tinker_ffi) call into
# libtinker_ffi.so through JNA, which finds methods, structures and callbacks by
# reflection and by name, so neither may be renamed or removed.
-keep class uniffi.** { *; }
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { *; }
-keepattributes *Annotation*, Signature, InnerClasses, EnclosingMethod
# JNA's desktop parts, never loaded on Android.
-dontwarn java.awt.**
-dontwarn com.sun.jna.**

# Tink (security-crypto, SecureStore.kt) names annotations it only needs when compiling.
-dontwarn com.google.errorprone.annotations.**
-dontwarn javax.annotation.**

# What pages reach through addJavascriptInterface (the bridge, presentations):
# called from JavaScript by name.
-keepclassmembers class * {
    @android.webkit.JavascriptInterface <methods>;
}
