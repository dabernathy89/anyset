package app.anyset.android

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.view.WindowManager
import java.lang.ref.WeakReference

/**
 * Process-wide Kotlin <-> Rust JNI bridge for Anyset's foreground rest timer service,
 * audio/haptic alerts, `timer_id`-scoped notification actions, and `FLAG_KEEP_SCREEN_ON`.
 *
 * Coordinates queued `startForegroundService()` commands with cancellations so Android never
 * throws `ForegroundServiceDidNotStartInTimeException` when a cancel races a pending start.
 */
object AnysetTimerBridge {

    private const val TAG = "AnysetTimerBridge"
    const val REQUEST_CODE_TIMER_NOTIFICATIONS = 0x5271

    const val ACTION_CODE_ADD_15S = 1
    const val ACTION_CODE_SKIP = 2

    private data class CachedTimerSpec(
        val timerId: Long,
        val kind: Int,
        val endElapsedRealtimeMs: Long,
        val title: String,
        val subtitle: String,
        val alertMode: Int,
    )

    private data class QueuedAction(
        val actionCode: Int,
        val timerId: Long,
    )

    private val lock = Any()
    private var activityRef: WeakReference<Activity>? = null
    @Volatile
    private var keepScreenOnEnabled: Boolean = false
    @Volatile
    private var notificationPermissionRequested: Boolean = false
    @Volatile
    private var nativeReady: Boolean = false

    private var pendingFgStarts: Int = 0
    private var serviceRunning: Boolean = false
    private var cancelPending: Boolean = false
    private var lastActiveSpec: CachedTimerSpec? = null
    private val pendingActions = ArrayDeque<QueuedAction>()

    /** Registered by Rust (`anyset-android-bridge`) via JNI `RegisterNatives`. */
    @JvmStatic
    external fun nativeOnTimerAction(actionCode: Int, timerId: Long)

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

    @JvmStatic
    fun requestNotificationPermission() {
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

    /** Re-posts the live notification immediately if the user grants `POST_NOTIFICATIONS` mid-rest. */
    fun onNotificationPermissionGranted(context: Context) {
        val spec = synchronized(lock) {
            if (cancelPending) null else lastActiveSpec
        } ?: return
        val remainingMs = (spec.endElapsedRealtimeMs - SystemClock.elapsedRealtime()).coerceAtLeast(0L)
        updateTimer(
            context = context.applicationContext,
            timerId = spec.timerId,
            kind = spec.kind,
            remainingMs = remainingMs,
            title = spec.title,
            subtitle = spec.subtitle,
            alertMode = spec.alertMode,
        )
    }

    @JvmStatic
    fun markNativeReady() {
        val queued: List<QueuedAction>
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
        for (item in queued) {
            try {
                nativeOnTimerAction(item.actionCode, item.timerId)
            } catch (t: Throwable) {
                Log.w(TAG, "Failed to flush pending timer action ${item.actionCode}", t)
            }
        }
    }

    fun dispatchActionToRust(actionCode: Int, timerId: Long) {
        val ready = synchronized(lock) {
            if (!nativeReady) {
                if (pendingActions.size < 16) {
                    pendingActions.addLast(QueuedAction(actionCode, timerId))
                }
                false
            } else {
                true
            }
        }
        if (ready) {
            try {
                nativeOnTimerAction(actionCode, timerId)
            } catch (t: Throwable) {
                Log.w(TAG, "Failed to dispatch timer action $actionCode to Rust", t)
            }
        }
    }

    /**
     * Called by [TimerForegroundService.onStartCommand] upon receiving a command.
     * Returns `true` if a cancel arrived while this foreground start was queued and the
     * service should stop immediately AFTER calling `startForeground()`.
     */
    fun onServiceStartCommand(wasForegroundStart: Boolean): Boolean {
        synchronized(lock) {
            serviceRunning = true
            if (wasForegroundStart && pendingFgStarts > 0) {
                pendingFgStarts -= 1
            }
            return cancelPending && pendingFgStarts == 0
        }
    }

    /** Returns `true` when no newer `startForegroundService` start is still queued. */
    fun hasPendingForegroundStart(): Boolean {
        synchronized(lock) {
            return pendingFgStarts > 0
        }
    }

    fun onServiceTimerExtended(timerId: Long, newEndElapsedMs: Long) {
        synchronized(lock) {
            val cur = lastActiveSpec
            if (cur != null && cur.timerId == timerId) {
                lastActiveSpec = cur.copy(endElapsedRealtimeMs = newEndElapsedMs)
            }
        }
    }

    fun onServiceStopped() {
        synchronized(lock) {
            serviceRunning = false
            if (pendingFgStarts == 0) {
                cancelPending = false
                lastActiveSpec = null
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
        requestNotificationPermission()
        enqueueForegroundCommand(
            context = context,
            action = TimerForegroundService.ACTION_START,
            timerId = timerId,
            kind = kind,
            remainingMs = remainingMs,
            title = title,
            subtitle = subtitle,
            alertMode = alertMode,
        )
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
        enqueueForegroundCommand(
            context = context,
            action = TimerForegroundService.ACTION_UPDATE,
            timerId = timerId,
            kind = kind,
            remainingMs = remainingMs,
            title = title,
            subtitle = subtitle,
            alertMode = alertMode,
        )
    }

    private fun enqueueForegroundCommand(
        context: Context,
        action: String,
        timerId: Long,
        kind: Int,
        remainingMs: Long,
        title: String,
        subtitle: String,
        alertMode: Int,
    ) {
        val safeRem = remainingMs.coerceAtLeast(0L)
        synchronized(lock) {
            cancelPending = false
            pendingFgStarts += 1
            lastActiveSpec = CachedTimerSpec(
                timerId = timerId,
                kind = kind,
                endElapsedRealtimeMs = SystemClock.elapsedRealtime() + safeRem,
                title = title,
                subtitle = subtitle,
                alertMode = alertMode,
            )
        }
        val intent = TimerForegroundService.buildIntent(
            context = context,
            action = action,
            timerId = timerId,
            kind = kind,
            remainingMs = safeRem,
            title = title,
            subtitle = subtitle,
            alertMode = alertMode,
        )
        try {
            context.startForegroundService(intent)
        } catch (t: Throwable) {
            synchronized(lock) {
                if (pendingFgStarts > 0) {
                    pendingFgStarts -= 1
                }
            }
            Log.w(TAG, "Could not start/update TimerForegroundService ($action)", t)
        }
    }

    @JvmStatic
    fun cancelTimer(context: Context) {
        val shouldDispatchCancelIntent: Boolean
        synchronized(lock) {
            lastActiveSpec = null
            cancelPending = true
            // If any `startForegroundService()` is still queued, do NOT call `stopService()`
            // directly — let `onStartCommand` satisfy `startForeground()` first and then stop.
            shouldDispatchCancelIntent = (pendingFgStarts == 0 && serviceRunning)
        }
        if (!shouldDispatchCancelIntent) {
            return
        }
        val cancelIntent = Intent(context, TimerForegroundService::class.java).apply {
            action = TimerForegroundService.ACTION_CANCEL
        }
        try {
            context.startService(cancelIntent)
        } catch (_: Throwable) {
            try {
                context.stopService(Intent(context, TimerForegroundService::class.java))
            } catch (t: Throwable) {
                Log.w(TAG, "Could not cancel TimerForegroundService", t)
            }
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
