package org.byo.host.widgets

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.SliderState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import org.byo.host.engine.Widget
import org.byo.host.system.symbol
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToInt

/** What is above a slider or a progress bar: what it is, and how much */
@Composable
private fun Heading(label: String, detail: String) {
    if (label.isEmpty() && detail.isEmpty()) return
    Row(
        Modifier.fillMaxWidth().clearAndSetSemantics {},
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            label, Modifier.weight(1f).alignByBaseline(), maxLines = 1, overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.bodyLarge,
        )
        Text(
            detail, Modifier.alignByBaseline(), MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

/** As the daemon writes them: whole numbers have no point. */
private fun plain(number: Float): String {
    val whole = number.roundToInt()
    return if (whole.toFloat() == number) "$whole" else "$number"
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun SliderWidget(widget: Widget, chosen: String?, act: Act) {
    val least = widget.number("min") ?: 0f
    val most = maxOf(widget.number("max") ?: 100f, least)
    val value = (chosen?.toFloatOrNull() ?: widget.number("value") ?: least).coerceIn(least, most)
    val isEnabled = widget.isEnabled && most > least
    // Material only has lines where its steps are.
    val lines = widget.number("ticks")?.toInt()?.coerceIn(0, 100) ?: 0
    val step = widget.number("step") ?: 0f
    val areSteps = lines > 2 && abs((most - least) / (lines - 1) - step) < 0.001f * (most - least)
    val steps = if (areSteps) lines - 2 else 0
    val end = if (most > least) most else least + 1
    val state = remember(steps, least, end) { SliderState(value, steps, least..end) }
    state.value = value
    val states = states(widget)
    // It is filled from the middle then.
    val isCentered = widget.number("from")?.let { abs(it - (least + most) / 2) < 0.001f * (most - least) } == true
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp, Alignment.CenterVertically)) {
        Heading(widget.text("label"), widget.text("text"))
        Slider(
            state = state,
            onValueChange = { act.move(plain(it)) },
            modifier = Modifier.semantics {
                contentDescription = widget.spoken
                stateDescription = widget.props["text"] ?: plain(value)
            },
            enabled = isEnabled,
            // Letting go is the only `!change`.
            onValueChangeFinished = { act.item?.takeIf { it.isHeld }?.chosen?.let { act.change("value", it) } },
            interactionSource = states,
            thumb = { SliderDefaults.Thumb(states, enabled = isEnabled) },
            track = {
                if (isCentered) {
                    SliderDefaults.CenteredTrack(it, enabled = isEnabled)
                } else {
                    SliderDefaults.Track(it, enabled = isEnabled)
                }
            },
        )
    }
}

@Composable
internal fun StepperWidget(widget: Widget, chosen: String?, act: Act) {
    val value = chosen?.toDoubleOrNull() ?: widget.props["value"]?.toDoubleOrNull() ?: 0.0
    val step = widget.props["step"]?.toDoubleOrNull()?.takeIf { it > 0 } ?: 1.0
    /** Nothing if it is at its end already */
    fun next(by: Int): String? {
        var next = value + by * step
        widget.props["min"]?.toDoubleOrNull()?.let { next = maxOf(next, it) }
        widget.props["max"]?.toDoubleOrNull()?.let { next = minOf(next, it) }
        if (next == value) return null
        // 0.1 and 0.2 are 0.3.
        return "%.10f".format(Locale.ROOT, next).trimEnd('0').trimEnd('.')
    }
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Step(widget, "minus", widget.text("less-label"), next(-1), act)
        val text = widget.text("text")
        if (text.isNotEmpty()) {
            Text(
                text, Modifier.semantics { contentDescription = "${widget.spoken}, $text" },
                maxLines = 1, style = MaterialTheme.typography.bodyLarge,
            )
        }
        Step(widget, "plus", widget.text("more-label"), next(1), act)
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Step(widget: Widget, icon: String, name: String, next: String?, act: Act) {
    val now by rememberUpdatedState(next)
    val scope = rememberCoroutineScope()
    var isHeld by remember { mutableStateOf(false) }
    FilledTonalIconButton(
        // What was changed while it was held was it.
        { if (!isHeld) now?.let { act.change("value", it) } },
        IconButtonDefaults.shapes(),
        Modifier.pointerInput(Unit) {
            awaitEachGesture {
                awaitFirstDown(requireUnconsumed = false)
                isHeld = false
                val repeating = scope.launch {
                    delay(400)
                    while (true) {
                        act.change("value", now ?: break)
                        isHeld = true
                        delay(60)
                    }
                }
                waitForUpOrCancellation()
                repeating.cancel()
            }
        }.semantics { contentDescription = "${widget.spoken}, $name" },
        widget.isEnabled && next != null,
    ) { symbol(icon)?.let { Icon(it, null) } }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun ProgressWidget(widget: Widget) {
    val value = widget.number("value")?.coerceIn(0f, 1f)
    val scheme = MaterialTheme.colorScheme
    val state = widget.text("state")
    val color = when (state) {
        "error" -> scheme.error
        "paused" -> scheme.outline
        else -> scheme.primary
    }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp, Alignment.CenterVertically)) {
        Heading(widget.text("label"), widget.text("detail"))
        val modifier = Modifier.fillMaxWidth().semantics {
            contentDescription = widget.spoken
            val name = widget.text("state-label")
            if (name.isNotEmpty()) stateDescription = name
            if (value != null) progressBarRangeInfo = ProgressBarRangeInfo(value, 0f..1f)
        }
        if (value == null) LinearProgressIndicator(modifier, color) else LinearProgressIndicator({ value }, modifier, color)
    }
}
