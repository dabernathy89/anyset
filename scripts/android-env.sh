#!/usr/bin/env bash
# Source this file before running `rune android build/run`:
#   source scripts/android-env.sh
export JAVA_HOME="${JAVA_HOME:-$HOME/.local/tools/jdk-21}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$HOME/Android/Sdk/ndk/31.0.0-beta1}"
export CC_aarch64_linux_android="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-arm64/bin/aarch64-linux-android26-clang"
export AR_aarch64_linux_android="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-arm64/bin/llvm-ar"
export PATH="$HOME/.cargo/bin:$JAVA_HOME/bin:$HOME/.local/tools/kotlinc/bin:$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$PATH"
