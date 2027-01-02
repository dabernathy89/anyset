#!/usr/bin/env bash
# Source this file before running `rune android build/run`:
#   source scripts/android-env.sh
export JAVA_HOME="${JAVA_HOME:-$HOME/.local/tools/jdk-21}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
if [[ -z "${ANDROID_NDK_HOME:-}" ]]; then
  _anyset_ndk="$(find "$ANDROID_HOME/ndk" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -V | tail -n 1 || true)"
  export ANDROID_NDK_HOME="${_anyset_ndk:-$ANDROID_HOME/ndk/31.0.0-beta1}"
  unset _anyset_ndk
fi
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64)         _anyset_ndk_host="linux-x86_64" ;;
  Linux-aarch64|Linux-arm64) _anyset_ndk_host="linux-arm64" ;;
  Darwin-*)             _anyset_ndk_host="darwin-x86_64" ;;
  *)                    _anyset_ndk_host="linux-x86_64" ;;
esac
export CC_aarch64_linux_android="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$_anyset_ndk_host/bin/aarch64-linux-android26-clang"
export AR_aarch64_linux_android="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$_anyset_ndk_host/bin/llvm-ar"
unset _anyset_ndk_host
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$HOME/.local/bin:$JAVA_HOME/bin:$HOME/.local/tools/kotlinc/bin:$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$PATH"
