# Keep Anyset Kotlin Android timer/audio/wake-lock bridge classes and JNI entry points
# when building with R8/ProGuard (`--minify` or `--compact`).
-keep class app.anyset.android.** { *; }
