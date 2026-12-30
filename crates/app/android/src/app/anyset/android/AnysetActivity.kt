package app.anyset.android

import android.os.Bundle
import dev.rune.RuneActivity

/**
 * Thin [RuneActivity] subclass wiring Anyset's window `FLAG_KEEP_SCREEN_ON`,
 * runtime `POST_NOTIFICATIONS` permission request, and foreground timer service teardown.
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

    override fun onDestroy() {
        if (isChangingConfigurations) {
            AnysetTimerBridge.detachActivity(this)
        } else {
            AnysetTimerBridge.onAppTeardown(this)
        }
        super.onDestroy()
    }
}
