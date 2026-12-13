# whisper.cpp (the `speech` feature of tinker-core, built by whisper-rs-sys through the `cmake` crate)
# for Android. The NDK's own toolchain file builds for armeabi-v7a unless told `ANDROID_ABI`, and
# the cmake crate passes cmake only the CMAKE_*, GGML_* and WHISPER_* variables from the
# environment, so this wrapper picks the ABI from the target cargo is building for
# (CARGO_CFG_TARGET_ARCH, set for the build script and so for cmake) and then hands over to the NDK's.
# android/app/build.gradle.kts points CMAKE_TOOLCHAIN_FILE here and sets ANDROID_NDK_HOME.
if(NOT DEFINED ANDROID_ABI)
  if("$ENV{CARGO_CFG_TARGET_ARCH}" STREQUAL "aarch64")
    set(ANDROID_ABI arm64-v8a)
  elseif("$ENV{CARGO_CFG_TARGET_ARCH}" STREQUAL "x86_64")
    set(ANDROID_ABI x86_64)
  elseif("$ENV{CARGO_CFG_TARGET_ARCH}" STREQUAL "arm")
    set(ANDROID_ABI armeabi-v7a)
  elseif("$ENV{CARGO_CFG_TARGET_ARCH}" STREQUAL "x86")
    set(ANDROID_ABI x86)
  else()
    message(FATAL_ERROR "android-abi.toolchain.cmake: unknown CARGO_CFG_TARGET_ARCH '$ENV{CARGO_CFG_TARGET_ARCH}'")
  endif()
endif()
set(ANDROID_PLATFORM android-26) # minSdk
set(ANDROID_STL c++_shared)      # what whisper-rs-sys links (libc++_shared.so goes in the APK)
if(NOT DEFINED ENV{ANDROID_NDK_HOME})
  message(FATAL_ERROR "android-abi.toolchain.cmake: ANDROID_NDK_HOME is not set")
endif()
include("$ENV{ANDROID_NDK_HOME}/build/cmake/android.toolchain.cmake")
