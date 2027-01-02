package org.byo.host

import android.media.MediaPlayer
import android.os.Looper
import org.byo.host.playing.Players
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowMediaPlayer
import org.robolectric.shadows.util.DataSource
import java.io.IOException
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
class PlayersTest {
    @get:Rule
    internal val onScreen = OnScreen()
    private val said = Said()
    private val session = sessionWith(said, materialSymbols)
    private lateinit var media: MediaPlayer

    @Before
    fun prepare() {
        session.players = Players(session, RuntimeEnvironment.getApplication())
        session.isReady = true
        ShadowMediaPlayer.addMediaInfo(DataSource.toDataSource("/m/a.mp3"), ShadowMediaPlayer.MediaInfo(5000, 10))
        ShadowMediaPlayer.addException(DataSource.toDataSource("/m/broken.mp3"), IOException("no such file"))
        ShadowMediaPlayer.setCreateListener { new, _ -> media = new }
    }

    private fun rest(milliseconds: Long) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(milliseconds))

    private fun player(vararg props: Pair<String, String>) {
        val player = JSONObject(mapOf("id" to 7, "name" to "media:m1-player", "props" to JSONObject(props.toMap())))
        said.waiting += """{"players":[$player]}"""
        session.update()
        rest(50)
    }

    private fun told() = said.words()

    @Test
    fun itPlaysToTheEnd() {
        val file = arrayOf("source" to "/m/a.mp3", "opened" to "1", "start" to "1.000", "volume" to "1.00", "speed" to "1.00")
        player(*file, "seek" to "0 0.000", "playing" to "")
        assertTrue(media.isPlaying)
        val first = told()
        assertTrue("$first", first.any { "playing 7" in it && "state=ready" in it && "duration=5.0" in it && "opened=1" in it })

        player(*file, "seek" to "0 0.000")
        assertFalse(media.isPlaying)
        player(*file, "seek" to "1 4.000", "playing" to "")
        assertTrue(media.isPlaying && media.currentPosition in 4000..4100)
        told()
        rest(1500)
        val last = told().last()
        assertTrue(last, "state=ended" in last && "position=5.0" in last)
        // The engine still says for a moment that it plays.
        player(*file, "seek" to "1 4.000", "playing" to "", "volume" to "0.50")
        assertFalse(media.isPlaying)
        player(*file, "seek" to "2 0.000", "playing" to "")
        assertTrue(media.isPlaying)

        said.waiting += """{"players_gone":[7]}"""
        session.update()
        assertEquals(ShadowMediaPlayer.State.END, shadowOf(media).state)
    }

    @Test
    fun whatIsNoFile() {
        player("source" to "/m/broken.mp3", "opened" to "3", "playing" to "")
        val last = told().last { "playing 7" in it }
        assertTrue(last, "state=error" in last && "error=format" in last && "opened=3" in last)
    }
}
