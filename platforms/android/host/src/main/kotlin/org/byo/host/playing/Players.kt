package org.byo.host.playing

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.SurfaceTexture
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.view.Surface
import android.view.TextureView
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import org.byo.host.engine.Input
import org.byo.host.engine.NodeID
import org.byo.host.engine.PlayerState
import org.byo.host.engine.Session
import org.byo.host.engine.Widget

/** Everything that plays. See “Players” in platforms/WIDGETS.md. */
internal class Players(private val session: Session, private val context: Context) {
    private class Known(val name: String, val player: Player)

    private val all = HashMap<NodeID, Known>()

    /** Where videos are shown, by the name of their player. Either can come first. */
    private val surfaces = HashMap<String, Surface>()
    private val sound = context.getSystemService(AudioManager::class.java)

    /** Other apps stop while we play, and we do for them. */
    private val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(PLAYS).setWillPauseWhenDucked(true)
        .setOnAudioFocusChangeListener { if (it < 0) interrupt() }.build()
    private var hasFocus = false

    /** Headphones are gone, and nobody wants to hear it from the loudspeaker then. */
    private val onUnplugged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = interrupt()
    }

    fun take(new: List<PlayerState>, gone: List<NodeID>) {
        for (id in gone) all.remove(id)?.player?.close()
        for (state in new) {
            val known = all[state.id]
            if (known != null) {
                known.player.take(state)
                continue
            }
            val tell = { said: Map<String, String> -> session.send(Input.widget(state.id, "playing", said.toList())) }
            val player = Player(context, state, tell, ::mayPlay)
            all[state.id] = Known(state.name, player)
            player.surface = surfaces[state.name]
        }
        if (hasFocus && all.isEmpty()) {
            hasFocus = false
            sound.abandonAudioFocusRequest(request)
            context.unregisterReceiver(onUnplugged)
        }
    }

    private fun mayPlay(): Boolean {
        if (sound.requestAudioFocus(request) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return false
        if (!hasFocus) {
            val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
            context.registerReceiver(onUnplugged, filter, Context.RECEIVER_NOT_EXPORTED)
        }
        hasFocus = true
        return true
    }

    private fun interrupt() = all.values.forEach { it.player.interrupt() }

    /** Nobody sees the app now. What one only hears goes on. */
    fun hide() = all.values.filter { it.player.hasVideo }.forEach { it.player.interrupt() }

    fun show(name: String, surface: Surface?) {
        if (surface == null) surfaces -= name else surfaces[name] = surface
        all.values.filter { it.name == name }.forEach { it.player.surface = surface }
    }
}

/** The video of a player, as large as the widget, which has its shape */
@Composable
internal fun VideoWidget(widget: Widget, players: Players?) {
    val name = widget.text("player")
    val isPlaying = widget.has("keep-awake")
    AndroidView(
        ::VideoView, Modifier.fillMaxSize(),
        onRelease = { it.follow(null, "") },
    ) {
        it.follow(players, name)
        it.keepScreenOn = isPlaying
    }
}

/** It is drawn with everything else, so corners are round and something can be on top of it. */
private class VideoView(context: Context) : TextureView(context), TextureView.SurfaceTextureListener {
    private var players: Players? = null
    private var name = ""
    private var surface: Surface? = null

    init {
        surfaceTextureListener = this
    }

    fun follow(new: Players?, wanted: String) {
        if (players === new && name == wanted) return
        players?.show(name, null)
        players = new
        name = wanted
        surface?.let { players?.show(name, it) }
    }

    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
        surface = Surface(texture)
        players?.show(name, surface)
    }

    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) {}

    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
        players?.show(name, null)
        surface?.release()
        surface = null
        return true
    }

    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) {}
}
