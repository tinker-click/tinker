plugins {
    id("com.android.application") version "8.13.2" apply false
    id("org.jetbrains.kotlin.android") version "2.0.21" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.0.21" apply false
    // Uploads to Google Play (app/build.gradle.kts). 4.x needs AGP 9.
    id("com.github.triplet.play") version "3.13.0" apply false
}
