package org.byo.host.widgets

import android.app.Activity
import android.view.View
import android.view.ViewGroup
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Recomposer
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import org.byo.host.engine.Measured
import org.byo.host.engine.Widget
import org.byo.host.system.HostTheme
import org.byo.host.system.Symbols
import kotlin.coroutines.CoroutineContext

/**
 * Has Compose say at once how large a widget wants to be, as the engine waits for that in the middle of its layout.
 *
 * Usually, Compose only changes something with the next frame of the display. This has a `Recomposer` of its own, whose frames are made
 * here, and which runs on no thread but the one that asks. Its view is in the window, as it needs that, but nobody sees it.
 */
internal class Measuring(activity: Activity, symbols: Symbols) {
    private class Asked(val widget: Widget, val width: Float?)

    private object AtOnce : CoroutineDispatcher() {
        override fun dispatch(context: CoroutineContext, block: Runnable) = block.run()
    }

    private val clock = BroadcastFrameClock()
    private val recomposer = Recomposer(AtOnce + clock)
    private var asked by mutableStateOf<Asked?>(null)
    private val view = ComposeView(activity)
    private val density = { activity.resources.displayMetrics.density }
    private var count = 0L

    init {
        CoroutineScope(AtOnce + clock).launch(start = CoroutineStart.UNDISPATCHED) {
            recomposer.runRecomposeAndApplyChanges()
        }
        view.setParentCompositionContext(recomposer)
        view.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        view.visibility = View.INVISIBLE
        view.setContent {
            // Neither letters nor colors matter for the size.
            HostTheme(isDark = false, symbols) {
                val asked = asked ?: return@HostTheme
                // Nothing of the last one should be used for this one.
                key(asked) {
                    Box(if (asked.width == null) Modifier else Modifier.width(asked.width.dp)) {
                        WidgetBody(asked.widget, null, Act(null))
                    }
                }
            }
        }
        activity.addContentView(view, ViewGroup.LayoutParams(0, 0))
    }

    fun ask(widget: Widget, width: Float?): Measured {
        if (!view.isAttachedToWindow) return Measured.NONE
        asked = Asked(widget, width)
        Snapshot.sendApplyNotifications()
        count += 1
        clock.sendFrame(count * 16_000_000)
        val any = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED)
        view.forceLayout()
        view.measure(any, any)
        return Measured(view.measuredWidth / density(), view.measuredHeight / density())
    }

    fun end() {
        view.disposeComposition()
        (view.parent as? ViewGroup)?.removeView(view)
        recomposer.cancel()
    }
}
