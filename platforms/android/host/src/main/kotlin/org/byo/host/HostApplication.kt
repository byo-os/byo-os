package org.byo.host

import android.app.Application
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.util.JsonReader
import android.util.Log
import org.byo.host.engine.Input
import org.byo.host.engine.Measured
import org.byo.host.engine.Native
import org.byo.host.engine.Reading
import org.byo.host.engine.RealEngine
import org.byo.host.engine.Session
import org.byo.host.engine.TAG
import org.byo.host.playing.NowPlaying
import org.byo.host.playing.Players
import org.byo.host.system.Folders
import org.byo.host.system.Given
import org.byo.host.system.Picked
import org.byo.host.system.Symbols
import org.byo.host.system.Tasks
import org.byo.host.system.isDark
import org.byo.host.system.surroundings
import org.byo.host.widgets.Measures
import org.byo.host.widgets.Measuring
import java.io.StringReader
import kotlin.concurrent.thread

/** The process of an app. The engine and all programs are in it, also while there is no window. */
class HostApplication : Application() {
    internal lateinit var host: Host
        private set

    override fun onCreate() {
        super.onCreate()
        host = Host(this)
    }
}

/** What is there once for the process, however often Android makes the activity again */
internal class Host(private val context: Context) {
    private val handler = Handler(Looper.getMainLooper())
    private val folders = Folders(context)
    private val given = Given(context, folders)
    private val picked = Picked(context, folders)

    /** What others have given to the app before the engine was there */
    private var early: MutableList<Intent>? = mutableListOf()
    private var isStarted = false

    /** The programs have ended, so nothing of this can go on. */
    private var isOver = false
    private var isDrawn = false
    private var activity: MainActivity? = null
    private var measuring: Measuring? = null
    private val measures = Measures { widget, width -> measuring?.ask(widget, width) ?: Measured.NONE }
    private val isNative: Boolean

    /** There is none until all files are there. */
    var session: Session? = null
        private set
    var screen: Screen? = null
        private set
    val nowPlaying get() = session?.nowPlaying

    init {
        System.loadLibrary("byo_app")
        isNative = Native.look() == "native"
        Native.onWake = { session?.wake() }
        Native.onEnd = { code -> handler.post { end(code) } }
        Native.onMeasure = { asked ->
            val widget = JsonReader(StringReader(asked.decodeToString())).use { Reading(it).asked() }
            measures.measure(widget)
        }
    }

    /** Only the first time in a process, as others only show again what is there. */
    fun start(arguments: List<String>) {
        if (isStarted) return
        isStarted = true
        thread(name = "unpacking") {
            folders.unpack()
            picked.begin()
            handler.post { startEngine(arguments) }
        }
    }

    private fun startEngine(arguments: List<String>) {
        folders.setVariables(Native.look())
        val types = if (isNative) TYPES else "window file-dialog no-folder photo-picker player now-playing"
        Native.attach(context.applicationContext)
        val isThere = Native.start(
            types.encodeToByteArray(), "system-ui".encodeToByteArray(),
            arguments.joinToString("\u0000").encodeToByteArray(),
        )
        if (!isThere) return end(1)
        val session = Session(RealEngine, Symbols(folders.symbols))
        session.players = Players(session, context)
        session.nowPlaying = NowPlaying(session, context)
        session.tasks = Tasks(session, context)
        val screen = Screen(session, picked)
        this.session = session
        this.screen = screen
        session.onFrame = { frame ->
            val wasDark = screen.isDark
            screen.take(frame)
            if (screen.isDark != wasDark) tellSurroundings()
            if (!isDrawn && screen.front?.item?.children?.isNotEmpty() == true) {
                isDrawn = true
                activity?.onNextFrame { Log.i(TAG, "drawn") }
            }
        }
        session.onBroken = { if (!isOver) end(1) }
        tellSurroundings()
        activity?.let(::connect)
        val waiting = early.orEmpty()
        early = null
        waiting.forEach(::take)
    }

    /** Another app has opened or shared something with this one. */
    fun take(intent: Intent) {
        early?.let {
            it += intent
            return
        }
        thread(name = "given") {
            val input = given.read(intent) ?: return@thread
            handler.post { session?.send(input) }
        }
    }

    /** There is an activity, which may have others before it. */
    fun connect(activity: MainActivity) {
        this.activity = activity
        val (session, screen) = (session ?: return) to (screen ?: return)
        measuring?.end()
        activity.show(session, screen)
        // The first view of Compose in a window is the one that the activity uses for its content, so this can't be it.
        measuring = Measuring(activity, session.symbols)
        screen.isActive = activity.isInFront
        changeStyle()
        // Nothing can be measured before its view is in the window.
        activity.window.decorView.post { if (this.activity === activity) session.isReady = true }
    }

    fun disconnect(old: MainActivity) {
        if (activity !== old) return
        session?.isReady = false
        measuring?.end()
        measuring = null
        activity = null
        if (isOver) Process.killProcess(Process.myPid())
    }

    /** People have chosen something else in the system, such as larger letters. */
    fun changeStyle() {
        measures.forget()
        tellSurroundings()
        session?.send(Input.restyle())
    }

    private fun tellSurroundings() {
        val context = activity ?: context
        val isShownDark = screen?.isDark ?: context.resources.configuration.isDark
        session?.send(surroundings(context, isNative, isShownDark))
    }

    /** Programs have threads that still run, so `exit` would take away what they use. */
    private fun end(code: Int) {
        Log.i(TAG, "ended with $code")
        isOver = true
        session?.isReady = false
        activity?.finishAndRemoveTask() ?: Process.killProcess(Process.myPid())
    }

    private companion object {
        /** What works here of platforms/WIDGETS.md. All others are drawn by us. */
        const val TYPES = "window button checkbox switch radio-group segmented tabs select slider stepper " +
            "progress-bar spinner hyperlink text-frame toolbar toolbar-title button-group bubble source-item tab-bar menu alert file-dialog no-folder photo-picker player now-playing"
    }
}
