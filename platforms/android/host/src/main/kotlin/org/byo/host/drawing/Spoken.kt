package org.byo.host.drawing

import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsPropertyReceiver
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.hideFromAccessibility
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.text
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.AnnotatedString
import org.byo.host.engine.Item
import org.byo.host.engine.Look
import org.byo.host.engine.click
import org.byo.host.engine.press
import org.byo.host.widgets.spoken

/** What TalkBack says about what we draw. Controls say themselves what they are. */
internal fun Modifier.spoken(item: Item): Modifier {
    val widget = item.widget
    val aria = Aria(item.aria)
    return when {
        widget?.name == "button-group" -> semantics {
            isTraversalGroup = true
            contentDescription = widget.spoken
        }
        widget?.name == "text-frame" -> clearAndSetSemantics {}
        widget != null -> this
        aria.isHidden -> clearAndSetSemantics {}
        item.look is Look.Letters -> semantics {
            val look = item.look
            if (look is Look.Letters) text = AnnotatedString(aria.label.ifEmpty { look.text.content })
            if (aria.role == "heading") heading()
        }
        aria.all.isEmpty() -> this
        aria.isOne || (aria.role.isEmpty() && item.children.isEmpty()) -> {
            val say: SemanticsPropertyReceiver.() -> Unit = { say(item, aria) }
            // Without a name of its own, it is called like the texts in it.
            if (aria.label.isEmpty()) semantics(mergeDescendants = true, say) else clearAndSetSemantics(say)
        }
        else -> semantics {
            isTraversalGroup = true
            if (aria.has("aria-modal")) {
                paneTitle = aria.label
            } else if (aria.label.isNotEmpty()) {
                contentDescription = aria.label
            }
        }
    }
}

private fun SemanticsPropertyReceiver.say(item: Item, aria: Aria) {
    if (item.form.isInert) hideFromAccessibility()
    if (aria.label.isNotEmpty()) contentDescription = aria.label
    val value = aria.value
    if (value.isNotEmpty()) stateDescription = value
    when (aria.role) {
        "button", "link", "menuitem" -> role = Role.Button
        "checkbox", "menuitemcheckbox" -> role = Role.Checkbox
        "switch" -> role = Role.Switch
        "radio", "menuitemradio", "option" -> role = Role.RadioButton
        "tab" -> role = Role.Tab
        "combobox" -> role = Role.DropdownList
        "img" -> role = Role.Image
        "heading" -> heading()
    }
    aria.all["aria-checked"]?.let {
        when {
            aria.role == "radio" || aria.role == "menuitemradio" -> selected = it == "true"
            it == "mixed" -> toggleableState = ToggleableState.Indeterminate
            else -> toggleableState = ToggleableState(it == "true")
        }
    }
    aria.all["aria-selected"]?.let { selected = it == "true" }
    val now = aria.number("aria-valuenow")
    if (now != null && (aria.isAdjustable || aria.role == "progressbar" || aria.role == "meter")) {
        val least = aria.number("aria-valuemin") ?: 0f
        val most = aria.number("aria-valuemax") ?: 100f
        if (most > least) progressBarRangeInfo = ProgressBarRangeInfo(now.coerceIn(least, most), least..most)
    }
    if (aria.has("aria-disabled")) return disabled()
    if (aria.isAdjustable) {
        setProgress {
            // TalkBack only goes up or down by a step.
            item.press(if (it > (now ?: 0f)) "ArrowUp" else "ArrowDown")
            true
        }
    } else if (aria.isPressed) {
        val press = {
            item.click()
            true
        }
        onClick(action = press)
        // TalkBack says by itself what that means.
        aria.all["aria-expanded"]?.let { if (it == "true") collapse(action = press) else expand(action = press) }
    }
}

/** `role` and the others, in the words of the W3C */
internal class Aria(val all: Map<String, String>) {
    val role get() = all["role"].orEmpty()
    val label get() = all["aria-label"].orEmpty()
    val isHidden get() = has("aria-hidden")
    val isPressed get() = role in pressed
    val isAdjustable get() = role == "slider" || role == "spinbutton"

    /** What is in it is only what it looks like. Others are groups. */
    val isOne get() = isPressed || isAdjustable || role in others

    fun has(name: String) = all[name] == "true"

    fun number(name: String) = all[name]?.toFloatOrNull()?.takeIf { it.isFinite() }

    val value get() = all["aria-valuetext"].orEmpty()

    private companion object {
        val pressed = setOf(
            "button", "checkbox", "combobox", "link", "menuitem", "menuitemcheckbox", "menuitemradio",
            "option", "radio", "switch", "tab",
        )
        val others = setOf("heading", "img", "meter", "progressbar", "scrollbar", "separator")
    }
}
