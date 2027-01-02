package org.byo.host.widgets

import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.LocalMinimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import kotlinx.coroutines.awaitCancellation
import org.byo.host.engine.Item
import org.byo.host.engine.Widget
import org.byo.host.playing.VideoWidget
import org.byo.host.system.Symbols

/** These are where lines begin, if there is more space than they need. */
private val atStart = setOf("checkbox", "switch", "radio-group", "spinner", "hyperlink")

/** A control of Material for each widget, as large as the engine says */
@Composable
internal fun WidgetView(item: Item, widget: Widget) {
    val start = widget.name in atStart
    val direction = if (widget.has("rtl")) LayoutDirection.Rtl else LayoutDirection.Ltr
    CompositionLocalProvider(LocalLayoutDirection provides direction) {
        Box(
            // The engine has the focus, and says where to show it.
            Modifier.focusProperties { canFocus = false },
            contentAlignment = if (start) Alignment.CenterStart else Alignment.Center,
            // The one with tabs would make each as wide as all of them.
            propagateMinConstraints = !start && widget.name != "tab-bar",
        ) {
            WidgetBody(widget, item.chosen, Act(item))
        }
    }
}

/** The same whether it is on the screen or only measured */
@Composable
internal fun WidgetBody(widget: Widget, chosen: String?, act: Act) {
    // Our layout decides how far they are from each other.
    CompositionLocalProvider(LocalMinimumInteractiveComponentSize provides Dp.Unspecified) {
        when (widget.name) {
            "button" -> ButtonWidget(widget, act)
            "checkbox", "switch" -> ToggleWidget(widget, chosen, act)
            "radio-group" -> RadioWidget(widget, chosen, act)
            "segmented" -> SegmentedWidget(widget, chosen, act)
            "tabs" -> TabsWidget(widget, chosen, act)
            "select" -> SelectWidget(widget, chosen, act)
            "slider" -> SliderWidget(widget, chosen, act)
            "stepper" -> StepperWidget(widget, chosen, act)
            "progress-bar" -> ProgressWidget(widget)
            "spinner" -> SpinnerWidget(widget)
            "hyperlink" -> LinkWidget(widget, act)
            "video" -> VideoWidget(widget, act.item?.session?.players)
            "web" -> WebWidget(widget, act.item)
            "text-frame" -> TextFrameWidget(widget)
            "toolbar" -> act.item?.let { ToolbarWidget(widget, it) }
            "tab-bar" -> act.item?.let { TabBarWidget(widget, it) }
            "source-item" -> act.item?.let { SourceItemWidget(widget, it) }
        }
    }
}

/** Shows by itself that it is pressed or has the focus, if the engine says so. */
@Composable
internal fun states(widget: Widget): MutableInteractionSource {
    val source = remember { MutableInteractionSource() }
    val isPressed = widget.has("pressed")
    LaunchedEffect(isPressed) {
        if (!isPressed) return@LaunchedEffect
        // The control only listens once it is there.
        withFrameNanos {}
        val press = PressInteraction.Press(Offset.Unspecified)
        source.emit(press)
        try {
            awaitCancellation()
        } finally {
            source.tryEmit(PressInteraction.Release(press))
        }
    }
    val hasFocus = widget.hasFocus || widget.has("focused")
    LaunchedEffect(hasFocus) {
        if (!hasFocus) return@LaunchedEffect
        withFrameNanos {}
        val focus = FocusInteraction.Focus()
        source.emit(focus)
        try {
            awaitCancellation()
        } finally {
            source.tryEmit(FocusInteraction.Unfocus(focus))
        }
    }
    return source
}

internal val Widget.isEnabled get() = !has("disabled")

/** The icon, if there is no symbol for it and one misses it. The daemon puts one of ours there then, and we only leave space for it. */
internal fun Widget.missingIcon(symbols: Symbols): String? {
    val icon = text("icon")
    if (icon.isEmpty() || has("drawn-icon")) return null
    val isNeeded = name == "source-item" || name == "button" && (has("toolbar") || text("label").isEmpty())
    return icon.takeIf { isNeeded && symbols.find(icon) == null }
}
