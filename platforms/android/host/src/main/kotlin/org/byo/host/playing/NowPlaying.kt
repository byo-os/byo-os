package org.byo.host.playing

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.IBinder
import android.util.Log
import org.byo.host.HostApplication
import org.byo.host.engine.Input
import org.byo.host.engine.NodeID
import org.byo.host.engine.PlayerState
import org.byo.host.engine.Session
import org.byo.host.engine.TAG

private const val CHANNEL = "playing"
private const val NUMBER = 1

/** What the system does for each word in `can` */
private val actions = mapOf(
    "play" to (PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PLAY_PAUSE),
    "pause" to (PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE),
    "next" to PlaybackState.ACTION_SKIP_TO_NEXT,
    "previous" to PlaybackState.ACTION_SKIP_TO_PREVIOUS,
    "seek" to PlaybackState.ACTION_SEEK_TO,
)

/**
 * Shows what an app plays on the lock screen and so on, where people can also stop it: the last `media-player` object that began to play. See
 * services/DESKTOP.md. While it does, the system lets the app run, also if nobody sees it.
 */
internal class NowPlaying(private val session: Session, private val context: Context) {
    private val all = LinkedHashMap<NodeID, PlayerState>()
    private var shown: NodeID? = null
    private var media: MediaSession? = null
    private var isRunning = false

    /** Without that, the system ends the app for starting a service. */
    private val mayRun = context.checkSelfPermission(Manifest.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK) ==
        PackageManager.PERMISSION_GRANTED

    fun take(new: List<PlayerState>, gone: List<NodeID>) {
        if (new.isEmpty() && gone.isEmpty()) return
        all.keys.removeAll(gone.toSet())
        for (state in new) {
            val begins = state.isPlaying && all[state.id]?.isPlaying != true
            all[state.id] = state
            if (begins) shown = state.id
        }
        val state = all[shown] ?: all.values.lastOrNull()
        shown = state?.id
        if (state == null) hide() else show(state)
    }

    private fun show(state: PlayerState) {
        val media = media ?: start().also { media = it }
        val about = MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, state.text("title"))
            .putString(MediaMetadata.METADATA_KEY_ARTIST, state.text("artist"))
            .putString(MediaMetadata.METADATA_KEY_ALBUM, state.text("album"))
        state.number("duration")?.takeIf { it > 0 }?.let { about.putLong(MediaMetadata.METADATA_KEY_DURATION, it.toLong()) }
        media.setMetadata(about.build())
        val can = state.text("can").split(' ').mapNotNull(actions::get).fold(0L, Long::or)
        val how = if (state.isPlaying) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED
        val position = state.number("position")?.toLong() ?: PlaybackState.PLAYBACK_POSITION_UNKNOWN
        val rate = state.number("rate") ?: 1f
        media.setPlaybackState(PlaybackState.Builder().setActions(can).setState(how, position, rate).build())
        if (!mayRun) return
        if (state.isPlaying && !isRunning) {
            try {
                context.startForegroundService(Intent(context, PlayingService::class.java))
                isRunning = true
            } catch (e: IllegalStateException) {
                // Nobody has used the app for a while. It plays for as long as the system lets it.
                Log.w(TAG, "the app may be stopped while it plays", e)
            }
        } else if (!state.isPlaying && isRunning) {
            isRunning = false
            // What is shown about it stays, so that it can go on.
            PlayingService.current?.rest()
        }
        if (PlayingService.current != null) manager.notify(NUMBER, notification())
    }

    private fun hide() {
        isRunning = false
        media?.release()
        media = null
        PlayingService.current?.stopSelf()
        manager.cancel(NUMBER)
    }

    val hasAny get() = media != null
    private val manager get() = context.getSystemService(NotificationManager::class.java)
    private val name get() = context.applicationInfo.loadLabel(context.packageManager)

    private fun start(): MediaSession {
        val channel = NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_LOW)
        manager.createNotificationChannel(channel)
        val media = MediaSession(context, TAG)
        media.setCallback(object : MediaSession.Callback() {
            override fun onPlay() = tell("play")
            override fun onPause() = tell("pause")
            override fun onStop() = tell("pause")
            override fun onSkipToNext() = tell("next")
            override fun onSkipToPrevious() = tell("previous")
            override fun onSeekTo(position: Long) = tell("seek", "position" to "$position")
        })
        media.isActive = true
        return media
    }

    private fun tell(event: String, vararg props: Pair<String, String>) {
        shown?.let { session.send(Input.widget(it, event, props.toList())) }
    }

    /** The system makes what people see from it, with what the session says. */
    fun notification(): Notification {
        val new = Notification.Builder(context, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentTitle(all[shown]?.text("title") ?: name)
            .setContentText(all[shown]?.text("artist"))
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setStyle(Notification.MediaStyle().setMediaSession(media?.sessionToken))
        context.packageManager.getLaunchIntentForPackage(context.packageName)?.let {
            new.setContentIntent(PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE))
        }
        return new.build()
    }
}

/** It does nothing by itself, but the system lets the app run for as long as it is there. */
class PlayingService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        val playing = (application as HostApplication).host.nowPlaying
        if (playing == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        current = this
        startForeground(NUMBER, playing.notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
        // It had to say that, also if there is nothing any more.
        if (!playing.hasAny) stopSelf()
        return START_NOT_STICKY
    }

    internal fun rest() = stopForeground(STOP_FOREGROUND_DETACH)

    /** Someone has thrown the app away. */
    override fun onTaskRemoved(intent: Intent?) = stopSelf()

    override fun onDestroy() {
        if (current === this) current = null
        super.onDestroy()
    }

    internal companion object {
        /** All of it is on the main thread. */
        var current: PlayingService? = null
            private set
    }
}
