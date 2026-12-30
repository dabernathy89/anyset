package app.anyset.android

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.os.Build
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.util.Log
import java.util.concurrent.Executors
import kotlin.math.PI
import kotlin.math.exp
import kotlin.math.min
import kotlin.math.sin

/**
 * Distinct Field Instrument audio chimes and vibration patterns with transient music ducking
 * (`AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK`) so Spotify/YouTube Music dips briefly and resumes cleanly.
 */
object TimerAlertPlayer {

    private const val TAG = "AnysetTimerAlert"

    const val TIMER_KIND_LONG_REST = 0
    const val TIMER_KIND_SHORT_PAUSE = 1

    const val ALERT_MODE_SOUND_AND_VIBE = 0
    const val ALERT_MODE_VIBE_ONLY = 1
    const val ALERT_MODE_SILENT = 2

    private const val SAMPLE_RATE = 44100

    private val lock = Any()
    private var lastPlayedTimerId: Long = -1L

    private val audioExecutor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "anyset-timer-audio").apply { isDaemon = true }
    }

    private val longRestPcm: ShortArray by lazy { synthesizeLongRestChime() }
    private val shortPausePcm: ShortArray by lazy { synthesizeShortPausePip() }

    /**
     * Fires the completion alert at most once per unique positive `timerId`, so whichever
     * side reaches 0 first (Foreground Service while locked, or Rust UI frame loop) plays
     * cleanly with zero double-beeps.
     */
    fun playOnce(context: Context, timerId: Long, kind: Int, alertMode: Int) {
        synchronized(lock) {
            if (timerId > 0L && timerId == lastPlayedTimerId) {
                return
            }
            if (timerId > 0L) {
                lastPlayedTimerId = timerId
            }
        }
        if (alertMode == ALERT_MODE_SILENT) {
            return
        }
        val appCtx = context.applicationContext
        playVibration(appCtx, kind)
        if (alertMode == ALERT_MODE_SOUND_AND_VIBE) {
            audioExecutor.execute {
                playDuckedChime(appCtx, kind)
            }
        }
    }

    private fun resolveVibrator(context: Context): Vibrator? {
        return if (Build.VERSION.SDK_INT >= 31) {
            val vm = context.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager
            vm?.defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            context.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
        }
    }

    private fun playVibration(context: Context, kind: Int) {
        try {
            val vibrator = resolveVibrator(context) ?: return
            if (!vibrator.hasVibrator()) return
            val hasAmp = vibrator.hasAmplitudeControl()
            val effect = if (kind == TIMER_KIND_SHORT_PAUSE) {
                // Short Pause done: quick tap pulse
                VibrationEffect.createOneShot(
                    70L,
                    if (hasAmp) 220 else VibrationEffect.DEFAULT_AMPLITUDE,
                )
            } else {
                // Long Rest done: two firm haptic pulses
                val timings = longArrayOf(0L, 140L, 90L, 180L)
                if (hasAmp) {
                    VibrationEffect.createWaveform(timings, intArrayOf(0, 230, 0, 255), -1)
                } else {
                    VibrationEffect.createWaveform(timings, -1)
                }
            }
            if (Build.VERSION.SDK_INT >= 33) {
                val attrs = VibrationAttributes.Builder()
                    .setUsage(VibrationAttributes.USAGE_NOTIFICATION)
                    .build()
                vibrator.vibrate(effect, attrs)
            } else {
                @Suppress("DEPRECATION")
                vibrator.vibrate(effect)
            }
        } catch (t: Throwable) {
            Log.w(TAG, "Vibration alert failed", t)
        }
    }

    private fun playDuckedChime(context: Context, kind: Int) {
        val audioManager = context.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
        val attrs = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
        val focusRequest = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK)
            .setAudioAttributes(attrs)
            .setAcceptsDelayedFocusGain(false)
            .setOnAudioFocusChangeListener {}
            .build()

        var focusGranted = false
        var track: AudioTrack? = null
        try {
            if (audioManager != null) {
                val result = audioManager.requestAudioFocus(focusRequest)
                focusGranted = (result == AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
            }
            val pcm = if (kind == TIMER_KIND_SHORT_PAUSE) shortPausePcm else longRestPcm
            val bufferBytes = pcm.size * 2
            val format = AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(SAMPLE_RATE)
                .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                .build()

            track = AudioTrack.Builder()
                .setAudioAttributes(attrs)
                .setAudioFormat(format)
                .setBufferSizeInBytes(bufferBytes)
                .setTransferMode(AudioTrack.MODE_STATIC)
                .build()

            track.write(pcm, 0, pcm.size)
            track.play()

            val durationMs = ((pcm.size.toLong() * 1000L) / SAMPLE_RATE) + 80L
            Thread.sleep(durationMs)
        } catch (t: Throwable) {
            Log.w(TAG, "Audio chime playback failed", t)
        } finally {
            try {
                track?.stop()
            } catch (_: Throwable) {
            }
            try {
                track?.release()
            } catch (_: Throwable) {
            }
            if (focusGranted && audioManager != null) {
                try {
                    audioManager.abandonAudioFocusRequest(focusRequest)
                } catch (_: Throwable) {
                }
            }
        }
    }

    /** Long Rest done: clear ascending double-tone chime (G5 784 Hz -> C6 1046.5 Hz). */
    private fun synthesizeLongRestChime(): ShortArray {
        val tone1Samples = (SAMPLE_RATE * 0.115).toInt()
        val gapSamples = (SAMPLE_RATE * 0.065).toInt()
        val tone2Samples = (SAMPLE_RATE * 0.195).toInt()
        val out = ShortArray(tone1Samples + gapSamples + tone2Samples)

        writeChimeTone(out, 0, tone1Samples, freqHz = 783.99, amplitude = 0.62, decayRate = 10.0)
        writeChimeTone(
            out,
            tone1Samples + gapSamples,
            tone2Samples,
            freqHz = 1046.50,
            amplitude = 0.70,
            decayRate = 8.5,
        )
        return out
    }

    /** Short Pause done (myo-reps / hands-free pacing): crisp single pip (D6 1174.7 Hz). */
    private fun synthesizeShortPausePip(): ShortArray {
        val samples = (SAMPLE_RATE * 0.085).toInt()
        val out = ShortArray(samples)
        writeChimeTone(out, 0, samples, freqHz = 1174.66, amplitude = 0.65, decayRate = 20.0)
        return out
    }

    private fun writeChimeTone(
        dst: ShortArray,
        offset: Int,
        length: Int,
        freqHz: Double,
        amplitude: Double,
        decayRate: Double,
    ) {
        val attackSamples = min(length / 4, (SAMPLE_RATE * 0.006).toInt().coerceAtLeast(1))
        val releaseSamples = min(length / 3, (SAMPLE_RATE * 0.015).toInt().coerceAtLeast(1))
        for (i in 0 until length) {
            val t = i.toDouble() / SAMPLE_RATE.toDouble()
            val attackEnv = if (i < attackSamples) i.toDouble() / attackSamples.toDouble() else 1.0
            val tailRem = length - 1 - i
            val releaseEnv = if (tailRem < releaseSamples) {
                tailRem.toDouble() / releaseSamples.toDouble()
            } else {
                1.0
            }
            val decayEnv = exp(-decayRate * t)
            val env = attackEnv * releaseEnv * decayEnv
            val fundamental = sin(2.0 * PI * freqHz * t)
            val warmth = 0.14 * sin(2.0 * PI * (freqHz * 2.0) * t)
            val sample = ((fundamental + warmth) * amplitude * env).coerceIn(-1.0, 1.0)
            dst[offset + i] = (sample * Short.MAX_VALUE).toInt().toShort()
        }
    }
}
