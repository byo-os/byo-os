package org.byo.host.widgets

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.triStateToggleable
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilledTonalIconButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TooltipAnchorPosition
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.TriStateCheckbox
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.scale
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import org.byo.host.engine.Widget
import org.byo.host.system.LocalSymbols

@Composable
internal fun ButtonWidget(widget: Widget, act: Act) = when {
    widget.has("toolbar") -> BarButton(widget, act)
    widget.text("variant") == "bubble" -> Bubble(widget, act)
    widget.text("label").isEmpty() && widget.text("icon").isNotEmpty() -> IconOnly(widget, act)
    else -> OrdinaryButton(widget, act)
}

/** What it is called, if one doesn't see that or sees something else */
private fun named(widget: Widget): Modifier {
    val name = widget.props["aria-label"]
        ?: if (widget.has("drawn-icon") || widget.has("toolbar")) widget.text("label") else return Modifier
    return Modifier.semantics { contentDescription = name }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun OrdinaryButton(widget: Widget, act: Act) {
    val usual = when (widget.text("size")) {
        "sm" -> ButtonDefaults.ExtraSmallContainerHeight
        "lg", "xl" -> ButtonDefaults.MediumContainerHeight
        else -> ButtonDefaults.MinHeight
    }
    // Our layout can have made it much higher, such as the keys of a calculator. Its letters are larger then.
    val own = act.item?.rect?.d?.dp ?: usual
    val isTall = own > usual + 3.dp
    val height = if (isTall) own else usual
    val padding = ButtonDefaults.contentPaddingFor(height)
    val modifier = named(widget).heightIn(min = usual)
    val content: @Composable () -> Unit = { Caption(widget, height) }
    val press = { act.press() }
    val shapes = ButtonDefaults.shapesFor(height)
    val inside = if (isTall) PaddingValues(4.dp) else padding
    val states = states(widget)
    when (widget.text("variant")) {
        "primary" -> Button(
            press, shapes, modifier, widget.isEnabled, contentPadding = inside,
            interactionSource = states,
        ) { content() }
        "danger" -> Button(
            press, shapes, modifier, widget.isEnabled,
            ButtonDefaults.buttonColors(
                MaterialTheme.colorScheme.error, MaterialTheme.colorScheme.onError,
            ),
            contentPadding = inside, interactionSource = states,
        ) { content() }
        "plain" -> TextButton(
            press, shapes, modifier, widget.isEnabled,
            contentPadding = if (isTall) inside else ButtonDefaults.TextButtonContentPadding,
            interactionSource = states,
        ) { content() }
        else -> FilledTonalButton(
            press, shapes, modifier, widget.isEnabled, contentPadding = inside,
            interactionSource = states,
        ) { content() }
    }
}

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Caption(widget: Widget, height: Dp) {
    val symbol = LocalSymbols.current.find(widget.text("icon"))
    Row(
        horizontalArrangement = Arrangement.spacedBy(ButtonDefaults.iconSpacingFor(height)),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (widget.has("drawn-icon")) {
            Spacer(Modifier.size(ICON.dp))
            return@Row
        }
        if (symbol != null) {
            Icon(symbol, null, Modifier.size(ButtonDefaults.iconSizeFor(height)).turned(widget))
        }
        Text(
            widget.props["label"] ?: widget.spoken,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            style = ButtonDefaults.textStyleFor(height),
        )
    }
}

/** The icon, or the space for one of ours */
@Composable
internal fun IconOf(widget: Widget, size: Dp = ICON.dp) {
    val symbol = LocalSymbols.current.find(widget.text("icon"))
    if (symbol == null || widget.has("drawn-icon")) Spacer(Modifier.size(size)) else Icon(symbol, null, Modifier.size(size).turned(widget))
}

/** An arrow to where lines come from points to the other side in languages from right to left. */
private fun Modifier.turned(widget: Widget) = if (widget.has("mirrored-icon")) scale(-1f, 1f) else this

@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun IconOnly(widget: Widget, act: Act) {
    val size = if (widget.text("size") == "sm") 32.dp else 40.dp
    val modifier = named(widget).defaultMinSize(size, size)
    val (shapes, states) = IconButtonDefaults.shapes() to states(widget)
    val icon: @Composable () -> Unit = { IconOf(widget, if (size < 40.dp) 20.dp else ICON.dp) }
    Hinted(widget, act) {
        when (widget.text("variant")) {
            "primary" -> FilledIconButton(
                { act.press() }, shapes, modifier, widget.isEnabled, interactionSource = states,
                content = icon,
            )
            "plain" -> IconButton(
                { act.press() }, shapes, modifier, widget.isEnabled, interactionSource = states,
                content = icon,
            )
            else -> FilledTonalIconButton(
                { act.press() }, shapes, modifier, widget.isEnabled, interactionSource = states,
                content = icon,
            )
        }
    }
}

/** Its name or what it does, while someone holds it or the mouse is on it */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun Hinted(widget: Widget, act: Act, content: @Composable () -> Unit) {
    val hint = widget.props["tooltip"] ?: widget.spoken
    if (act.item == null || hint.isEmpty()) return content()
    TooltipBox(
        TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Below),
        { PlainTooltip { Text(hint) } },
        rememberTooltipState(),
        content = content,
    )
}

/** Above what is behind it, such as a map */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun Bubble(widget: Widget, act: Act) {
    val isChosen = widget.has("selected") || widget.text("tone") == "accent"
    val scheme = MaterialTheme.colorScheme
    val isDanger = widget.text("tone") == "danger"
    val label = widget.text("label")
    if (label.isNotEmpty() && !widget.has("drawn-icon")) {
        val colors = when {
            isDanger -> ButtonDefaults.buttonColors(scheme.errorContainer, scheme.onErrorContainer)
            isChosen -> ButtonDefaults.buttonColors()
            else -> ButtonDefaults.filledTonalButtonColors()
        }
        Button(
            { act.press() }, ButtonDefaults.shapes(), named(widget).heightIn(min = ButtonDefaults.MinHeight),
            widget.isEnabled, colors, interactionSource = states(widget),
        ) { Caption(widget, ButtonDefaults.MinHeight) }
        return
    }
    val colors = when {
        isDanger -> IconButtonDefaults.filledIconButtonColors(scheme.errorContainer, scheme.onErrorContainer)
        isChosen -> IconButtonDefaults.filledIconButtonColors()
        else -> IconButtonDefaults.filledTonalIconButtonColors()
    }
    Hinted(widget, act) {
        FilledIconButton(
            { act.press() }, IconButtonDefaults.shapes(), named(widget).defaultMinSize(40.dp, 40.dp),
            widget.isEnabled, colors, states(widget),
        ) { IconOf(widget) }
    }
}

/** In a toolbar: one only sees the icon, if there is one. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun BarButton(widget: Widget, act: Act) {
    val scheme = MaterialTheme.colorScheme
    val tone = widget.text("tone")
    if (widget.text("icon").isEmpty() && !widget.has("drawn-icon")) {
        // The one that is the most important, such as Done
        if (tone == "accent") {
            Button(
                { act.press() }, ButtonDefaults.shapes(), Modifier, widget.isEnabled,
                interactionSource = states(widget),
            ) { Caption(widget, ButtonDefaults.MinHeight) }
            return
        }
        val color = if (tone == "danger") scheme.error else scheme.primary
        TextButton(
            { act.press() }, ButtonDefaults.shapes(), Modifier, widget.isEnabled,
            ButtonDefaults.textButtonColors(contentColor = color),
            contentPadding = ButtonDefaults.TextButtonContentPadding, interactionSource = states(widget),
        ) { Caption(widget, ButtonDefaults.MinHeight) }
        return
    }
    val modifier = named(widget).defaultMinSize(40.dp, 40.dp)
    val shapes = IconButtonDefaults.shapes()
    val source = states(widget)
    Hinted(widget, act) {
        when {
            tone == "accent" -> FilledIconButton(
                { act.press() }, shapes, modifier, widget.isEnabled, interactionSource = source,
            ) { IconOf(widget) }
            // On a picture, or as what it is about is there
            widget.has("selected") || widget.has("solid") -> FilledTonalIconButton(
                { act.press() }, shapes, modifier, widget.isEnabled, interactionSource = source,
            ) { IconOf(widget) }
            else -> IconButton(
                { act.press() }, shapes, modifier, widget.isEnabled,
                IconButtonDefaults.iconButtonColors(
                    contentColor = when (tone) {
                        "danger" -> scheme.error
                        "quiet" -> scheme.onSurfaceVariant
                        else -> scheme.onSurface
                    },
                ),
                source,
            ) { IconOf(widget) }
        }
    }
}

/** How high rows with something to choose are. They are easy to hit, also if there are several of them. */
private val rowHeight = 40.dp

@Composable
private fun Label(text: String, isEnabled: Boolean) {
    val color = MaterialTheme.colorScheme.onSurface
    Text(
        text, color = if (isEnabled) color else color.copy(alpha = 0.38f),
        style = MaterialTheme.typography.bodyLarge,
    )
}

@Composable
internal fun ToggleWidget(widget: Widget, chosen: String?, act: Act) {
    val isOn = chosen?.let { it == "true" } ?: widget.has("checked")
    val isMixed = chosen == null && widget.has("mixed")
    val label = widget.text("label")
    val isSwitch = widget.name == "switch"
    val states = states(widget)
    val state = if (isMixed) ToggleableState.Indeterminate else ToggleableState(isOn)
    val toggle = Modifier.triStateToggleable(
        state, states, null, widget.isEnabled, if (isSwitch) Role.Switch else Role.Checkbox,
    ) { act.change("checked", "${isMixed || !isOn}") }
    Row(
        named(widget).then(toggle).heightIn(min = if (label.isEmpty()) 0.dp else rowHeight),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (isSwitch) {
            if (label.isNotEmpty()) Box(Modifier.weight(1f, fill = false)) { Label(label, widget.isEnabled) }
            Switch(isOn, null, enabled = widget.isEnabled, interactionSource = states)
        } else {
            TriStateCheckbox(state, null, enabled = widget.isEnabled, interactionSource = states)
            if (label.isNotEmpty()) Label(label, widget.isEnabled)
        }
    }
}

@Composable
internal fun RadioWidget(widget: Widget, chosen: String?, act: Act) {
    val value = chosen ?: widget.props["value"]
    val rows: @Composable () -> Unit = {
        for (choice in widget.choices()) {
            val isChosen = choice.value == value
            val states = states(widget.copy(hasFocus = widget.hasFocus && isChosen))
            Row(
                Modifier.selectable(isChosen, states, null, widget.isEnabled, Role.RadioButton) {
                    if (!isChosen) act.change("value", choice.value)
                }.heightIn(min = rowHeight),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(isChosen, null, enabled = widget.isEnabled, interactionSource = states)
                Label(choice.label, widget.isEnabled)
            }
        }
    }
    val group = named(widget).selectableGroup()
    if (widget.has("inline")) {
        Row(group, horizontalArrangement = Arrangement.spacedBy(24.dp)) { rows() }
    } else {
        Column(group) { rows() }
    }
}
