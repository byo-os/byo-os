package org.byo.host.playing

import android.content.Context
import android.media.AudioAttributes
import android.media.MediaMetadataRetriever
import android.media.MediaPlayer
import android.media.PlaybackParams
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Surface
import org.byo.host.engine.PlayerState
import org.byo.host.engine.TAG
import java.io.IOException
import kotlin.concurrent.thread

/** How often the position is told while something plays */
private const val OFTEN = 250L

/** What all of ours are, for the volume and for other apps */
internal val PLAYS: AudioAttributes = AudioAttributes.Builder()
    .setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build()

/** Plays one file after the other, as the props of a `native-player` say. `send` gets what belongs into `!playing`. */
internal class Player(
    private val context: Context,
    private var state: PlayerState,
    private val send: (Map<String, String>) -> Unit,
    /** Whether it may begin to play now */
    private val mayPlay: () -> Boolean,
) {
    private val handler = Handler(Looper.getMainLooper())
    private val often = object : Runnable {
        override fun run() {
            say("ready")
            handler.postDelayed(this, OFTEN)
        }
    }
    private var media: MediaPlayer? = null
    private var isReady = false
    private var isOver = false

    /** How many times it has gone somewhere else in this file */
    private var seeks = 0L

    /** As the system knows it */
    private var speed = 1f

    /** What is known about the file */
    private var facts = emptyMap<String, String>()

    /** Where the video is shown, if it is */
    var surface: Surface? = null
        set(value) {
            if (field === value) return
            field = value
            media?.setSurface(value)
        }

    /** Something can be seen and not only heard. */
    val hasVideo get() = isReady && (media?.videoWidth ?: 0) > 0
    val isPlaying get() = isReady && media?.isPlaying == true

    init {
        open()
    }

    fun take(new: PlayerState) {
        val isOther = new.opened != state.opened || new.source != state.source
        state = new
        if (isOther) open() else follow()
    }

    private fun open() {
        close()
        if (state.source.isEmpty()) return
        val new = MediaPlayer()
        media = new
        new.setAudioAttributes(PLAYS)
        // What one of them still says after that is about a file that nobody plays any more.
        new.setOnPreparedListener { if (it === media) begin() }
        new.setOnVideoSizeChangedListener { it, _, _ -> if (it === media && isReady) say("ready") }
        new.setOnCompletionListener {
            if (it !== media || !isReady) return@setOnCompletionListener
            isOver = true
            handler.removeCallbacks(often)
            say("ended")
        }
        new.setOnErrorListener { it, what, extra ->
            Log.w(TAG, "a file can't be played: $what, $extra")
            val isNetwork = extra == MediaPlayer.MEDIA_ERROR_IO || extra == MediaPlayer.MEDIA_ERROR_TIMED_OUT
            if (it === media) fail(isNetwork && state.isRemote)
            true
        }
        surface?.let(new::setSurface)
        try {
            if (state.isRemote) new.setDataSource(context, Uri.parse(state.source)) else new.setDataSource(state.source)
            new.prepareAsync()
        } catch (e: IOException) {
            Log.w(TAG, "a file can't be opened", e)
            fail(state.isRemote)
        } catch (e: RuntimeException) {
            // It may be no address, or one that the system doesn't let us have.
            Log.w(TAG, "a file can't be opened", e)
            fail(false)
        }
        if (!state.isRemote) readFacts(state)
    }

    private fun begin() {
        isReady = true
        if (state.start > 0) go(state.start)
        say("ready")
        follow()
    }

    private fun fail(isNetwork: Boolean) {
        close()
        tell(mapOf("state" to "error", "error" to if (isNetwork) "network" else "format"))
    }

    /** Be as the props say. */
    private fun follow() {
        val media = media ?: return
        if (!isReady) return
        val volume = if (state.has("muted")) 0f else state.number("volume") ?: 1f
        media.setVolume(volume, volume)
        media.isLooping = state.has("loop")
        val (count, position) = state.seek
        if (count != seeks) {
            seeks = count
            go(position)
        }
        val isWanted = state.has("playing")
        if (isWanted && !isOver) {
            if (!media.isPlaying) {
                if (!mayPlay()) return tell(mapOf("state" to "ready", "playing" to "false"))
                media.start()
                handler.removeCallbacks(often)
                handler.postDelayed(often, OFTEN)
            }
            // Before that, this would begin to play by itself.
            val speed = state.number("speed") ?: 1f
            if (speed > 0 && speed != this.speed) {
                this.speed = speed
                try {
                    media.playbackParams = PlaybackParams().setSpeed(speed)
                } catch (e: RuntimeException) {
                    Log.w(TAG, "it can't be played $speed times as fast", e)
                }
            }
        } else if (!isWanted && media.isPlaying) {
            media.pause()
            handler.removeCallbacks(often)
            say("ready")
        }
    }

    private fun go(position: Double) {
        isOver = false
        media?.seekTo((position * 1000).toLong(), MediaPlayer.SEEK_CLOSEST)
    }

    /** Something else needs the sound, or nobody sees it any more. */
    fun interrupt() {
        if (!isPlaying) return
        media?.pause()
        handler.removeCallbacks(often)
        say("ready", "playing" to "false")
    }

    /** Always with the file that it is about */
    private fun tell(said: Map<String, String>) = send(said + ("opened" to state.opened))

    private fun say(how: String, vararg more: Pair<String, String>) {
        val media = media ?: return
        val props = facts.toMutableMap()
        props["state"] = how
        // There is none of a live stream.
        val length = media.duration
        if (length > 0) props["duration"] = seconds(length)
        props["position"] = seconds(if (how == "ended" && length > 0) length else media.currentPosition)
        if (media.videoWidth > 0) {
            props["width"] = "${media.videoWidth}"
            props["height"] = "${media.videoHeight}"
        }
        props += more
        tell(props)
    }

    private fun seconds(milliseconds: Int) = "${milliseconds / 1000.0}"

    /** Who made it and so on. That can take a while. */
    private fun readFacts(of: PlayerState) = thread(name = "facts") {
        val names = mapOf(
            "title" to MediaMetadataRetriever.METADATA_KEY_TITLE,
            "artist" to MediaMetadataRetriever.METADATA_KEY_ARTIST,
            "album" to MediaMetadataRetriever.METADATA_KEY_ALBUM,
        )
        val found = try {
            MediaMetadataRetriever().use { reader ->
                reader.setDataSource(of.source)
                names.mapNotNull { (name, key) -> reader.extractMetadata(key)?.takeIf(String::isNotBlank)?.let { name to it } }
            }
        } catch (_: RuntimeException) {
            // Most files without any are like that.
            emptyList()
        } catch (_: IOException) {
            emptyList()
        }
        if (found.isNotEmpty()) handler.post { if (state.opened == of.opened && media != null) learn(found.toMap()) }
    }

    private fun learn(new: Map<String, String>) {
        facts = new
        if (isReady) say(if (isOver) "ended" else "ready")
    }

    fun close() {
        handler.removeCallbacks(often)
        media?.release()
        media = null
        isReady = false
        isOver = false
        seeks = 0
        speed = 1f
        facts = emptyMap()
    }
}
