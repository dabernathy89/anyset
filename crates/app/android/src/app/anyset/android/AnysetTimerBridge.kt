package app.anyset.android

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import android.view.WindowManager
import java.lang.ref.WeakReference

/**
 * Process-wide Kotlin <-> Rust JNI bridge for Anyset's foreground rest timer service,
 * audio/haptic alerts, notification quick actions, and `FLAG_KEEP_SCREEN_ON`.
 */
object AnysetTimerBridge {

    private const val TAG = "AnysetTimerBridge"
    private const val REQUEST_CODE_TIMER_NOTIFICATIONS = 0x5271

    const val ACTION_CODE_ADD_15S = 1
    const val ACTION_CODE_SKIP = 2

    private val lock = Any()
    private var activityRef: WeakReference<Activity>? = null
    @Volatile
    private var keepScreenOnEnabled: Boolean = false
    @Volatile
    private var notificationPermissionRequested: Boolean = false
    @Volatile
    private var nativeReady: Boolean = false
    private val pendingActions = ArrayDeque<Int>()

    /** Registered by Rust (`anyset-android-bridge`) via JNI `RegisterNatives`. */
    @JvmStatic
    external fun nativeOnTimerAction(actionCode: Int)

    fun attachActivity(activity: Activity) {
        synchronized(lock) {
            activityRef = WeakReference(activity)
        }
        reapplyKeepScreenOn(activity)
    }

    fun detachActivity(activity: Activity) {
        synchronized(lock) {
            if (activityRef?.get() === activity) {
                activityRef = null
            }
        }
    }

    fun onAppTeardown(activity: Activity) {
        detachActivity(activity)
        cancelTimer(activity.applicationContext)
    }

    fun reapplyKeepScreenOn(activity: Activity) {
        val enabled = keepScreenOnEnabled
        activity.runOnUiThread {
            if (activity.isDestroyed || activity.isFinishing) return@runOnUiThread
            if (enabled) {
                activity.window?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            } else {
                activity.window?.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            }
        }
    }

    private fun maybeRequestNotificationPermission() {
        if (Build.VERSION.SDK_INT < 33 || notificationPermissionRequested) {
            return
        }
        val activity = synchronized(lock) { activityRef?.get() } ?: return
        if (activity.isDestroyed || activity.isFinishing) return
        val granted = activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) ==
            PackageManager.PERMISSION_GRANTED
        if (granted) {
            notificationPermissionRequested = true
            return
        }
        notificationPermissionRequested = true
        activity.runOnUiThread {
            if (activity.isDestroyed || activity.isFinishing) return@runOnUiThread
            try {
                activity.requestPermissions(
                    arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                    REQUEST_CODE_TIMER_NOTIFICATIONS,
                )
            } catch (t: Throwable) {
                Log.w(TAG, "Unable to request POST_NOTIFICATIONS permission", t)
            }
        }
    }

    @JvmStatic
    fun markNativeReady() {
        val queued: List<Int>
        synchronized(lock) {
            nativeReady = true
            queued = if (pendingActions.isEmpty()) {
                emptyList()
            } else {
                val out = pendingActions.toList()
                pendingActions.clear()
                out
            }
        }
        for (code in queued) {
            try {
                nativeOnTimerAction(code)
            } catch (t: Throwable) {
                Log.w(TAG, "Failed to flush pending timer action $code", t)
            }
        }
    }

    fun dispatchActionToRust(actionCode: Int) {
        val ready = synchronized(lock) {
            if (!nativeReady) {
                if (pendingActions.size < 16) {
                    pendingActions.addLast(actionCode)
                }
                false
            } else {
                true
            }
        }
        if (ready) {
            try {
                nativeOnTimerAction(actionCode)
            } catch (t: Throwable) {
                Log.w(TAG, "Failed to dispatch timer action $actionCode to Rust", t)
            }
        }
    }

    @JvmStatic
    fun startTimer(
        context: Context,
        timerId: Long,
        kind: Int,
        remainingMs: Long,
        title: String,
        subtitle: String,
        alertMode: Int,
    ) {
        maybeRequestNotificationPermission()
        val intent = TimerForegroundService.buildIntent(
            context = context,
            action = TimerForegroundService.ACTION_START,
            timerId = timerId,
            kind = kind,
            remainingMs = remainingMs,
            title = title,
            subtitle = subtitle,
            alertMode = alertMode,
        )
        try {
            context.startForegroundService(intent)
        } catch (t: Throwable) {
            Log.w(TAG, "Could not start TimerForegroundService", t)
        }
    }

    @JvmStatic
    fun updateTimer(
        context: Context,
        timerId: Long,
        kind: Int,
        remainingMs: Long,
        title: String,
        subtitle: String,
        alertMode: Int,
    ) {
        val intent = TimerForegroundService.buildIntent(
            context = context,
            action = TimerForegroundService.ACTION_UPDATE,
            timerId = timerId,
            kind = kind,
            remainingMs = remainingMs,
            title = title,
            subtitle = subtitle,
            alertMode = alertMode,
        )
        try {
            context.startForegroundService(intent)
        } catch (t: Throwable) {
            Log.w(TAG, "Could not update TimerForegroundService", t)
        }
    }

    @JvmStatic
    fun cancelTimer(context: Context) {
        try {
            context.stopService(Intent(context, TimerForegroundService::class.java))
        } catch (t: Throwable) {
            Log.w(TAG, "Could not stop TimerForegroundService", t)
        }
    }

    @JvmStatic
    fun playTimerAlert(context: Context, timerId: Long, kind: Int, alertMode: Int) {
        TimerAlertPlayer.playOnce(context, timerId, kind, alertMode)
    }

    @JvmStatic
    fun setKeepScreenOn(enabled: Boolean) {
        keepScreenOnEnabled = enabled
        val activity = synchronized(lock) { activityRef?.get() } ?: return
        reapplyKeepScreenOn(activity)
    }
}
