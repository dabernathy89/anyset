package app.anyset.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log

/**
 * Foreground Service keeping active workout rest & myo-rep short-pause countdowns accurate
 * across screen lock and app switching by anchoring deadlines to [SystemClock.elapsedRealtime].
 *
 * Displays an ongoing notification with `chronometerCountDown = true`, exercise/next-set summary,
 * and `timer_id`-scoped `+15s` / `Skip` quick actions.
 */
class TimerForegroundService : Service() {

    private val handler = Handler(Looper.getMainLooper())
    private var wakeLock: PowerManager.WakeLock? = null

    private var hasActiveTimer: Boolean = false
    private var activeTimerId: Long = 0L
    private var activeKind: Int = TimerAlertPlayer.TIMER_KIND_LONG_REST
    private var activeAlertMode: Int = TimerAlertPlayer.ALERT_MODE_SOUND_AND_VIBE
    private var activeTitle: String = "LONG REST"
    private var activeSubtitle: String = "Next set"
    private var endElapsedRealtimeMs: Long = 0L
    private var completedWallMs: Long = 0L
    private var alertFired: Boolean = false
    private var isForeground: Boolean = false
    private var latestStartId: Int = -1

    private val checkDeadlineRunnable = object : Runnable {
        override fun run() {
            if (!hasActiveTimer) return
            val remainingMs = endElapsedRealtimeMs - SystemClock.elapsedRealtime()
            if (remainingMs <= 0L) {
                onCountdownCompleted()
            } else {
                // Re-check against monotonic elapsedRealtime so locked-screen sleep cannot drift.
                handler.postDelayed(this, remainingMs.coerceAtMost(5_000L))
            }
        }
    }

    private val overrunAutoStopRunnable = Runnable {
        stopTimerAndSelf(latestStartId.takeIf { it > 0 })
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureNotificationChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        latestStartId = startId
        when (intent?.action) {
            ACTION_START, ACTION_UPDATE -> {
                val shouldCancelAfterPromote =
                    AnysetTimerBridge.onServiceStartCommand(wasForegroundStart = true)

                val timerId = intent.getLongExtra(EXTRA_TIMER_ID, activeTimerId)
                val kind = intent.getIntExtra(EXTRA_KIND, TimerAlertPlayer.TIMER_KIND_LONG_REST)
                val remainingMs = intent.getLongExtra(EXTRA_REMAINING_MS, 0L).coerceAtLeast(0L)
                val title = intent.getStringExtra(EXTRA_TITLE) ?: defaultTitle(kind)
                val subtitle = intent.getStringExtra(EXTRA_SUBTITLE) ?: ""
                val alertMode = intent.getIntExtra(
                    EXTRA_ALERT_MODE,
                    TimerAlertPlayer.ALERT_MODE_SOUND_AND_VIBE,
                )

                val keepOverrunAnchor =
                    (intent.action == ACTION_UPDATE && remainingMs == 0L && hasActiveTimer && alertFired && completedWallMs > 0L)

                hasActiveTimer = true
                activeTimerId = timerId
                activeKind = kind
                activeAlertMode = alertMode
                activeTitle = title
                activeSubtitle = subtitle
                endElapsedRealtimeMs = SystemClock.elapsedRealtime() + remainingMs
                alertFired = remainingMs == 0L
                completedWallMs = when {
                    keepOverrunAnchor -> completedWallMs
                    remainingMs == 0L -> System.currentTimeMillis()
                    else -> 0L
                }

                // Always satisfy Android's `startForeground()` contract first so a racing
                // cancel never triggers `ForegroundServiceDidNotStartInTimeException`.
                val notification = buildNotification(remainingMs = remainingMs, completed = remainingMs == 0L)
                promoteOrUpdateNotification(notification)

                if (shouldCancelAfterPromote) {
                    stopTimerAndSelf(startId)
                    return START_NOT_STICKY
                }

                handler.removeCallbacks(checkDeadlineRunnable)
                handler.removeCallbacks(overrunAutoStopRunnable)
                if (remainingMs > 0L) {
                    acquireBoundedWakeLock(remainingMs + 4_000L)
                    handler.postDelayed(checkDeadlineRunnable, remainingMs.coerceAtMost(5_000L))
                } else {
                    releaseWakeLock()
                    scheduleOverrunAutoStop()
                }
            }

            ACTION_ADD_15S -> {
                val intentTimerId = intent.getLongExtra(EXTRA_TIMER_ID, 0L)
                if (!hasActiveTimer) {
                    // Late +15s after cancellation: do not spawn a phantom timer.
                    stopTimerAndSelf(startId)
                    return START_NOT_STICKY
                }
                if (intentTimerId != 0L && intentTimerId != activeTimerId) {
                    // Stale action from an older notification instance.
                    return START_NOT_STICKY
                }

                val nowElapsed = SystemClock.elapsedRealtime()
                val base = if (endElapsedRealtimeMs > nowElapsed) endElapsedRealtimeMs else nowElapsed
                endElapsedRealtimeMs = base + 15_000L
                val remainingMs = (endElapsedRealtimeMs - nowElapsed).coerceAtLeast(0L)
                alertFired = false
                completedWallMs = 0L

                AnysetTimerBridge.onServiceTimerExtended(activeTimerId, endElapsedRealtimeMs)
                val notification = buildNotification(remainingMs = remainingMs, completed = false)
                promoteOrUpdateNotification(notification)

                handler.removeCallbacks(checkDeadlineRunnable)
                handler.removeCallbacks(overrunAutoStopRunnable)
                acquireBoundedWakeLock(remainingMs + 4_000L)
                handler.postDelayed(checkDeadlineRunnable, remainingMs.coerceAtMost(5_000L))

                AnysetTimerBridge.dispatchActionToRust(
                    AnysetTimerBridge.ACTION_CODE_ADD_15S,
                    activeTimerId,
                )
            }

            ACTION_SKIP -> {
                val intentTimerId = intent.getLongExtra(EXTRA_TIMER_ID, 0L)
                if (!hasActiveTimer) {
                    stopTimerAndSelf(startId)
                    return START_NOT_STICKY
                }
                if (intentTimerId != 0L && intentTimerId != activeTimerId) {
                    // Stale Skip tap (e.g. double-tapping Skip during Short Pause) must not
                    // skip the next timer.
                    return START_NOT_STICKY
                }
                val skippedTimerId = activeTimerId
                AnysetTimerBridge.dispatchActionToRust(
                    AnysetTimerBridge.ACTION_CODE_SKIP,
                    skippedTimerId,
                )
                stopTimerAndSelf(startId)
            }

            ACTION_CANCEL -> {
                AnysetTimerBridge.onServiceStartCommand(wasForegroundStart = false)
                stopTimerAndSelf(startId)
            }

            else -> {
                stopTimerAndSelf(startId)
            }
        }
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        stopTimerAndSelf(null)
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        handler.removeCallbacks(checkDeadlineRunnable)
        handler.removeCallbacks(overrunAutoStopRunnable)
        releaseWakeLock()
        hasActiveTimer = false
        isForeground = false
        AnysetTimerBridge.onServiceStopped()
        super.onDestroy()
    }

    private fun onCountdownCompleted() {
        if (!hasActiveTimer) return
        val shouldPlay = !alertFired
        alertFired = true
        if (completedWallMs == 0L) {
            completedWallMs = System.currentTimeMillis()
        }
        val notification = buildNotification(remainingMs = 0L, completed = true)
        promoteOrUpdateNotification(notification)
        scheduleOverrunAutoStop()

        if (shouldPlay) {
            // Keep the bounded PARTIAL_WAKE_LOCK alive until audio playback completes.
            acquireBoundedWakeLock(4_000L)
            TimerAlertPlayer.playOnce(this, activeTimerId, activeKind, activeAlertMode) {
                handler.post {
                    if (!hasActiveTimer || alertFired) {
                        releaseWakeLock()
                    }
                }
            }
        } else {
            releaseWakeLock()
        }
    }

    private fun scheduleOverrunAutoStop() {
        handler.removeCallbacks(overrunAutoStopRunnable)
        val graceMs = if (activeKind == TimerAlertPlayer.TIMER_KIND_SHORT_PAUSE) {
            SHORT_PAUSE_OVERRUN_GRACE_MS
        } else {
            LONG_REST_OVERRUN_GRACE_MS
        }
        handler.postDelayed(overrunAutoStopRunnable, graceMs)
    }

    private fun stopTimerAndSelf(startId: Int?) {
        handler.removeCallbacks(checkDeadlineRunnable)
        handler.removeCallbacks(overrunAutoStopRunnable)
        hasActiveTimer = false
        releaseWakeLock()

        val pendingNewStart = AnysetTimerBridge.hasPendingForegroundStart()
        if (!pendingNewStart) {
            if (isForeground) {
                stopForeground(STOP_FOREGROUND_REMOVE)
                isForeground = false
            }
            val nm = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
            nm?.cancel(NOTIFICATION_ID)
        }
        if (startId != null) {
            stopSelf(startId)
        } else {
            stopSelf()
        }
    }

    private fun promoteOrUpdateNotification(notification: Notification) {
        if (!isForeground) {
            try {
                if (Build.VERSION.SDK_INT >= 34) {
                    startForeground(
                        NOTIFICATION_ID,
                        notification,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE,
                    )
                } else {
                    startForeground(NOTIFICATION_ID, notification)
                }
                isForeground = true
                return
            } catch (t: Throwable) {
                Log.w(TAG, "startForeground failed; falling back to NotificationManager.notify", t)
            }
        }
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
        try {
            nm?.notify(NOTIFICATION_ID, notification)
        } catch (t: Throwable) {
            Log.w(TAG, "NotificationManager.notify failed", t)
        }
    }

    private fun ensureNotificationChannel() {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
        if (nm.getNotificationChannel(CHANNEL_ID) != null) return
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Workout Rest Timer",
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = "Live countdown and quick controls for active workout rest and myo-rep pauses."
            setSound(null, null)
            enableVibration(false)
            setShowBadge(false)
            lockscreenVisibility = Notification.VISIBILITY_PUBLIC
        }
        nm.createNotificationChannel(channel)
    }

    private fun buildNotification(remainingMs: Long, completed: Boolean): Notification {
        val openIntent = Intent(this, AnysetActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val contentPendingIntent = PendingIntent.getActivity(
            this,
            REQ_OPEN_APP,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        val add15Intent = Intent(this, TimerForegroundService::class.java).apply {
            action = ACTION_ADD_15S
            putExtra(EXTRA_TIMER_ID, activeTimerId)
        }
        val add15PendingIntent = PendingIntent.getService(
            this,
            REQ_ADD_15S,
            add15Intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        val skipIntent = Intent(this, TimerForegroundService::class.java).apply {
            action = ACTION_SKIP
            putExtra(EXTRA_TIMER_ID, activeTimerId)
        }
        val skipPendingIntent = PendingIntent.getService(
            this,
            REQ_SKIP,
            skipIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        val displayTitle = if (completed) {
            if (activeKind == TimerAlertPlayer.TIMER_KIND_SHORT_PAUSE) {
                "GO! MINI-BURST"
            } else {
                "REST COMPLETE"
            }
        } else {
            activeTitle
        }

        // Anchor notification chronometer strictly to remainingMs derived from elapsedRealtime(),
        // preserving the overrun start timestamp across completed-state updates.
        val nowWallMs = System.currentTimeMillis()
        val chronometerAnchorMs = if (completed) {
            if (completedWallMs > 0L) completedWallMs else nowWallMs
        } else {
            nowWallMs + remainingMs
        }

        val category = if (Build.VERSION.SDK_INT >= 31) {
            Notification.CATEGORY_STOPWATCH
        } else {
            Notification.CATEGORY_ALARM
        }

        val builder = Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_anyset_timer)
            .setContentTitle(displayTitle)
            .setContentText(activeSubtitle)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(category)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setContentIntent(contentPendingIntent)
            .setShowWhen(true)
            .setUsesChronometer(true)
            .setChronometerCountDown(!completed)
            .setWhen(chronometerAnchorMs)
            .addAction(
                Notification.Action.Builder(null as Icon?, "+15s", add15PendingIntent).build(),
            )
            .addAction(
                Notification.Action.Builder(null as Icon?, "Skip", skipPendingIntent).build(),
            )

        if (Build.VERSION.SDK_INT >= 31) {
            builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        }

        return builder.build()
    }

    private fun acquireBoundedWakeLock(durationMs: Long) {
        releaseWakeLock()
        try {
            val pm = getSystemService(Context.POWER_SERVICE) as? PowerManager ?: return
            val wl = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, WAKE_LOCK_TAG).apply {
                setReferenceCounted(false)
            }
            val timeoutMs = durationMs.coerceIn(3_000L, MAX_WAKE_LOCK_MS)
            wl.acquire(timeoutMs)
            wakeLock = wl
        } catch (t: Throwable) {
            Log.w(TAG, "Unable to acquire bounded PARTIAL_WAKE_LOCK", t)
        }
    }

    private fun releaseWakeLock() {
        val wl = wakeLock ?: return
        wakeLock = null
        try {
            if (wl.isHeld) {
                wl.release()
            }
        } catch (_: Throwable) {
        }
    }

    private fun defaultTitle(kind: Int): String =
        if (kind == TimerAlertPlayer.TIMER_KIND_SHORT_PAUSE) {
            "SHORT PAUSE · MYO-REP"
        } else {
            "LONG REST"
        }

    companion object {
        private const val TAG = "AnysetTimerService"
        private const val CHANNEL_ID = "anyset_rest_timer"
        private const val NOTIFICATION_ID = 4102
        private const val WAKE_LOCK_TAG = "anyset:RestTimerWakeLock"
        private const val MAX_WAKE_LOCK_MS = 30L * 60L * 1000L
        private const val LONG_REST_OVERRUN_GRACE_MS = 10L * 60L * 1000L
        private const val SHORT_PAUSE_OVERRUN_GRACE_MS = 3L * 60L * 1000L

        private const val REQ_OPEN_APP = 100
        private const val REQ_ADD_15S = 101
        private const val REQ_SKIP = 102

        const val ACTION_START = "app.anyset.android.timer.START"
        const val ACTION_UPDATE = "app.anyset.android.timer.UPDATE"
        const val ACTION_CANCEL = "app.anyset.android.timer.CANCEL"
        const val ACTION_ADD_15S = "app.anyset.android.timer.ADD_15S"
        const val ACTION_SKIP = "app.anyset.android.timer.SKIP"

        private const val EXTRA_TIMER_ID = "timer_id"
        private const val EXTRA_KIND = "kind"
        private const val EXTRA_REMAINING_MS = "remaining_ms"
        private const val EXTRA_TITLE = "title"
        private const val EXTRA_SUBTITLE = "subtitle"
        private const val EXTRA_ALERT_MODE = "alert_mode"

        fun buildIntent(
            context: Context,
            action: String,
            timerId: Long,
            kind: Int,
            remainingMs: Long,
            title: String,
            subtitle: String,
            alertMode: Int,
        ): Intent = Intent(context, TimerForegroundService::class.java).apply {
            this.action = action
            putExtra(EXTRA_TIMER_ID, timerId)
            putExtra(EXTRA_KIND, kind)
            putExtra(EXTRA_REMAINING_MS, remainingMs)
            putExtra(EXTRA_TITLE, title)
            putExtra(EXTRA_SUBTITLE, subtitle)
            putExtra(EXTRA_ALERT_MODE, alertMode)
        }
    }
}
