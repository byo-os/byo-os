package org.byo.host

import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Looper
import android.view.KeyEvent
import android.view.Window
import android.view.inspector.WindowInspector
import androidx.activity.ComponentActivity
import org.byo.host.engine.Input
import org.byo.host.engine.Key
import org.byo.host.input.Typed
import org.byo.host.system.Symbols
import org.junit.rules.ExternalResource
import org.robolectric.Robolectric
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.shadows.ShadowChoreographer
import java.io.File
import java.time.Duration

/** An activity for a test */
internal class OnScreen : ExternalResource() {
    private val frame = Duration.ofMillis(16)
    private lateinit var controller: ActivityController<ComponentActivity>
    val activity: ComponentActivity get() = controller.get()

    override fun before() {
        // As on a display, or there would be a frame for each millisecond
        ShadowChoreographer.setPaused(true)
        ShadowChoreographer.setFrameDelay(frame)
        controller = Robolectric.buildActivity(ComponentActivity::class.java)
        controller.get().setTheme(android.R.style.Theme_DeviceDefault_DayNight)
        controller.get().requestWindowFeature(Window.FEATURE_NO_TITLE)
        controller.setup().visible()
        settle()
    }

    /** Until nothing moves any more. Nobody draws windows here, but Compose does a part of its layout only then. */
    fun settle() {
        val canvas = Canvas(Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888))
        repeat(60) {
            shadowOf(Looper.getMainLooper()).idleFor(frame)
            if (it % 10 == 0) for (view in WindowInspector.getGlobalWindowViews()) view.draw(canvas)
        }
    }

    /** Compose has one dispatcher for the process. What it has posted must not be lost with the looper of this test. */
    override fun after() {
        controller.pause().stop().destroy()
        settle()
    }
}

/** Nobody types. */
internal object Nobody : Typed {
    override fun send(input: Input) {}

    override fun press(key: Key) {}

    override fun key(event: KeyEvent) {}
}

/** Those in the repository. Gradle runs tests in the folder of the module. */
internal val materialSymbols = Symbols(File(System.getenv("BYO_ASSETS") ?: "../../../assets", "symbols/Material/symbolic"))

/** Somebody may want to look at it. */
internal fun Bitmap.keep(name: String) {
    val folder = System.getenv("BYO_PICTURES") ?: return
    File(folder, "$name.png").outputStream().use { compress(Bitmap.CompressFormat.PNG, 100, it) }
}
