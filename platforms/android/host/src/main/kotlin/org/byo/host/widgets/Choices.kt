package org.byo.host.widgets

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.DropdownMenuGroup
import androidx.compose.material3.DropdownMenuPopup
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExperimentalMaterial3ExpressiveApi
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SecondaryTabRow
import androidx.compose.material3.SelectableDropdownMenuItem
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.ToggleButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.constrainWidth
import androidx.compose.ui.unit.dp
import org.byo.host.engine.Widget
import org.byo.host.system.LocalSymbols
import org.byo.host.system.symbol

/** Buttons next to each other that are connected, one of which stays down */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun SegmentedWidget(widget: Widget, chosen: String?, act: Act) {
    val value = chosen ?: widget.props["value"]
    val choices = widget.choices()
    SideBySide(Modifier.selectableGroup().semantics { contentDescription = widget.spoken }) {
        choices.forEachIndexed { index, choice ->
            val isChosen = choice.value == value
            ToggleButton(
                isChosen,
                { if (!isChosen) act.change("value", choice.value) },
                Modifier.semantics { role = Role.RadioButton },
                enabled = widget.isEnabled,
                shapes = when {
                    choices.size == 1 -> ButtonGroupDefaults.connectedMiddleButtonShapes()
                    index == 0 -> ButtonGroupDefaults.connectedLeadingButtonShapes()
                    index == choices.lastIndex -> ButtonGroupDefaults.connectedTrailingButtonShapes()
                    else -> ButtonGroupDefaults.connectedMiddleButtonShapes()
                },
                contentPadding = ButtonDefaults.contentPaddingFor(ButtonDefaults.ExtraSmallContainerHeight),
                interactionSource = states(widget.copy(hasFocus = widget.hasFocus && isChosen)),
            ) { Text(choice.label, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        }
    }
}

/** Puts [buttons] into a row, as [shares] says, and is as wide as they are if all are as wide as the widest one */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
private fun SideBySide(modifier: Modifier, buttons: @Composable () -> Unit) {
    Layout(buttons, modifier) { measurables, limits ->
        if (measurables.isEmpty()) return@Layout layout(limits.minWidth, limits.minHeight) {}
        val gap = ButtonGroupDefaults.ConnectedSpaceBetween.roundToPx()
        val gaps = gap * (measurables.size - 1)
        val needs = measurables.map { it.maxIntrinsicWidth(limits.maxHeight) }
        val width = limits.constrainWidth(needs.max() * needs.size + gaps)
        val placed = measurables.zip(shares(needs, (width - gaps).coerceAtLeast(0))) { button, share ->
            button.measure(Constraints(share, share, 0, limits.maxHeight))
        }
        val height = limits.constrainHeight(placed.maxOf { it.height })
        layout(width, height) {
            var x = 0
            for (button in placed) {
                button.placeRelative(x, (height - button.height) / 2)
                x += button.width + gap
            }
        }
    }
}

/**
 * How wide each of several things is that need that much, and have [space] together. All get the same, unless one
 * needs more than that while others have some left. If there isn't enough, only those that need the most get less.
 */
internal fun shares(needs: List<Int>, space: Int): List<Int> {
    val shares = MutableList(needs.size) { 0 }
    val fits = needs.sum() <= space
    val order = needs.indices.sortedBy { if (fits) -needs[it] else needs[it] }
    var left = space
    for ((done, index) in order.withIndex()) {
        val others = needs.size - done - 1
        val equal = (left + others) / (others + 1)
        shares[index] = if (fits) maxOf(needs[index], equal) else minOf(needs[index], equal)
        left -= shares[index]
    }
    return shares
}

@Composable
internal fun TabsWidget(widget: Widget, chosen: String?, act: Act) {
    val value = chosen ?: widget.props["value"]
    val choices = widget.choices()
    val index = choices.indexOfFirst { it.value == value }
    // While it is measured, nobody knows how wide it can be.
    val modifier = if (act.item == null) Modifier.width((choices.size * 90).dp) else Modifier
    SecondaryTabRow(index.coerceAtLeast(0), modifier) {
        for (choice in choices) {
            val isChosen = choice.value == value
            Tab(
                isChosen,
                { if (!isChosen) act.change("value", choice.value) },
                enabled = widget.isEnabled,
                text = { Text(choice.label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                interactionSource = states(widget.copy(hasFocus = widget.hasFocus && isChosen)),
            )
        }
    }
}

/** A button with its value that opens a menu */
@OptIn(ExperimentalMaterial3ExpressiveApi::class, ExperimentalMaterial3Api::class)
@Composable
internal fun SelectWidget(widget: Widget, chosen: String?, act: Act) {
    val value = chosen ?: widget.props["value"]
    val choices = widget.choices(withSeparators = true)
    val current = choices.firstOrNull { !it.isSeparator && it.value == value }
    var isOpen by remember { mutableStateOf(false) }
    act.item?.let { item ->
        DisposableEffect(item) {
            item.onKey = { key ->
                if (key == " " || key == "Enter" || key == "ArrowDown" || key == "ArrowUp") isOpen = true
            }
            onDispose { item.onKey = null }
        }
    }
    val symbols = LocalSymbols.current
    val icon = current?.let { symbols.find(it.icon) }
    val isBubble = widget.text("variant") == "bubble"
    val scheme = MaterialTheme.colorScheme
    val own = widget.number("width")
    val modifier = when {
        act.item != null -> Modifier.fillMaxWidth()
        own != null -> Modifier.width(own.dp)
        else -> Modifier
    }
    Box(propagateMinConstraints = true) {
        OutlinedButton(
            { isOpen = true },
            modifier.heightIn(min = ButtonDefaults.MinHeight).semantics {
                role = Role.DropdownList
                contentDescription = widget.spoken
                stateDescription = current?.label.orEmpty()
            },
            enabled = widget.isEnabled,
            shape = if (isBubble) ButtonDefaults.shape else MaterialTheme.shapes.medium,
            colors = ButtonDefaults.outlinedButtonColors(contentColor = scheme.onSurface),
            border = if (isBubble) null else ButtonDefaults.outlinedButtonBorder(widget.isEnabled),
            contentPadding = PaddingValues(start = 16.dp, end = 8.dp),
            interactionSource = states(widget),
        ) {
            if (icon != null) Icon(icon, null, Modifier.padding(end = 8.dp).size(20.dp))
            val label = current?.label ?: widget.text("placeholder")
            Text(
                label,
                if (act.item == null && own == null) Modifier else Modifier.weight(1f),
                color = if (current == null) scheme.onSurfaceVariant else scheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodyLarge,
            )
            ExposedDropdownMenuDefaults.TrailingIcon(isOpen, Modifier.padding(start = 4.dp))
        }
        if (act.item != null) {
            DropdownMenuPopup(isOpen, { isOpen = false }) {
                Groups(choices, { it.isSeparator }) { choice, index, count ->
                    val symbol = symbols.find(choice.icon)
                    SelectableDropdownMenuItem(
                        selected = choice === current,
                        onClick = {
                            isOpen = false
                            if (choice !== current) act.change("value", choice.value)
                        },
                        text = { Text(choice.label) },
                        shapes = MenuDefaults.itemShape(index, count),
                        leadingIcon = symbol?.let { { Icon(it, null) } },
                        selectedLeadingIcon = { symbol("checkmark")?.let { Icon(it, null) } },
                    )
                }
            }
        }
    }
}

/** What is between two lines is a group of its own in menus. */
@OptIn(ExperimentalMaterial3ExpressiveApi::class)
@Composable
internal fun <T> Groups(all: List<T>, isLine: (T) -> Boolean, entry: @Composable (T, index: Int, count: Int) -> Unit) {
    val groups = ArrayList<MutableList<T>>()
    var isNew = true
    for (one in all) {
        if (isLine(one)) {
            isNew = true
            continue
        }
        if (isNew) groups += ArrayList<T>()
        isNew = false
        groups.last() += one
    }
    Column(verticalArrangement = Arrangement.spacedBy(MenuDefaults.GroupSpacing)) {
        groups.forEachIndexed { index, group ->
            DropdownMenuGroup(MenuDefaults.groupShape(index, groups.size)) {
                group.forEachIndexed { at, one -> entry(one, at, group.size) }
            }
        }
    }
}
