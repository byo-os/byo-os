package org.byo.host

import android.speech.tts.TextToSpeech
import android.speech.tts.Voice
import java.util.Locale
import org.byo.host.system.Tasks
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class TasksTest {
    private fun voice(name: String, quality: Int, needsNetwork: Boolean = false, features: Set<String> = emptySet()) =
        Voice(name, Locale.US, quality, Voice.LATENCY_NORMAL, needsNetwork, features)

    @Test
    fun onlyVoicesOfThePhoneRead() {
        val missing = setOf(TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED)
        val all = listOf(
            voice("plain", Voice.QUALITY_NORMAL), voice("good", Voice.QUALITY_HIGH),
            voice("cloud", Voice.QUALITY_VERY_HIGH, needsNetwork = true), voice("missing", Voice.QUALITY_HIGH, features = missing),
        )
        assertEquals("good\t\ten-US\nplain\t\ten-US", Tasks.lines(all))
    }
}
