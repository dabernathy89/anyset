package app.anyset.android

import android.content.pm.PackageManager
import android.os.Bundle
import dev.rune.RuneActivity

/**
 * Thin [RuneActivity] subclass wiring Anyset's window `FLAG_KEEP_SCREEN_ON`,
 * runtime `POST_NOTIFICATIONS` permission callback, and foreground timer service teardown.
 */
class AnysetActivity : RuneActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        AnysetTimerBridge.attachActivity(this)
        super.onCreate(savedInstanceState)
        AnysetTimerBridge.reapplyKeepScreenOn(this)
    }

    override fun onResume() {
        super.onResume()
        AnysetTimerBridge.attachActivity(this)
        AnysetTimerBridge.reapplyKeepScreenOn(this)
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == AnysetTimerBridge.REQUEST_CODE_TIMER_NOTIFICATIONS &&
            grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED
        ) {
            AnysetTimerBridge.onNotificationPermissionGranted(applicationContext)
        }
    }

    override fun onDestroy() {
        if (isChangingConfigurations) {
            AnysetTimerBridge.detachActivity(this)
        } else {
            AnysetTimerBridge.onAppTeardown(this)
        }
        super.onDestroy()
    }
}
