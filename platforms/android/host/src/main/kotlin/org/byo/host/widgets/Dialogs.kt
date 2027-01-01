package org.byo.host.widgets

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import org.byo.host.engine.DialogState
import org.byo.host.engine.Input
import org.byo.host.engine.MenuEntry
import org.byo.host.engine.NodeID
import org.byo.host.engine.Session
import org.byo.host.system.LocalSymbols

/** Questions, one after the other, on top of all windows */
internal class Dialogs(private val session: Session) {
    /** In the order in which they have come */
    private val waiting = mutableStateListOf<DialogState>()

    /** The one that people see */
    val front: DialogState? get() = waiting.firstOrNull()

    fun take(new: List<DialogState>, gone: List<NodeID>) {
        waiting.removeAll { it.id in gone }
        for (state in new) {
            val index = waiting.indexOfFirst { it.id == state.id }
            if (index >= 0) waiting[index] = state else waiting += state
        }
    }

    fun windowCloses(id: NodeID) {
        waiting.removeAll { it.window == id }
    }

    /** If it is still there afterwards, such as with a wrong password, the engine says so. */
    fun answer(state: DialogState, button: MenuEntry?, props: List<Pair<String, String>>) {
        waiting.removeAll { it.id == state.id }
        val input = if (button != null) Input.widget(button.id, "press", props) else Input.widget(state.id, "close")
        session.send(input)
    }
}

@Composable
internal fun DialogView(dialogs: Dialogs) {
    val state = dialogs.front ?: return
    key(state.id) { Question(state) { button, props -> dialogs.answer(state, button, props) } }
}

@Composable
private fun Question(state: DialogState, answer: (MenuEntry?, List<Pair<String, String>>) -> Unit) {
    val start = state.props["field"]
    val field = remember(start) { TextFieldState(start.orEmpty()) }
    val text = field.text.toString()
    var isChecked by remember(state.has("checked")) { mutableStateOf(state.has("checked")) }
    val isReady = !state.has("required") || text.isNotEmpty()
    fun press(entry: MenuEntry) = answer(
        entry,
        buildList {
            if (start != null) add("text" to text)
            if ("check" in state.props) add("checked" to "$isChecked")
        },
    )
    // The one that does what is asked for is at the end.
    val others = state.items.filter { !it.has("cancel") }
    val main = others.firstOrNull { it.has("default") } ?: others.firstOrNull() ?: state.items.firstOrNull()
    val icon = LocalSymbols.current.find(state.text("icon"))
    val title = state.text("title")
    AlertDialog(
        onDismissRequest = { answer(null, emptyList()) },
        confirmButton = {
            if (main != null) Answer(main, isReady) { press(main) } else TextButton({ answer(null, emptyList()) }) { Text("OK") }
        },
        dismissButton = {
            for (entry in state.items.sortedBy { it.has("cancel") }) {
                if (entry.id != main?.id) Answer(entry, true) { press(entry) }
            }
        },
        icon = icon?.let { { Icon(it, null) } },
        title = title.takeIf { it.isNotEmpty() }?.let { { Text(it) } },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(16.dp)) {
                if (state.text("text").isNotEmpty()) Text(state.text("text"))
                if (start != null) {
                    val focus = remember { FocusRequester() }
                    val modifier = Modifier.fillMaxWidth().focusRequester(focus)
                    val placeholder = @Composable { Text(state.text("placeholder")) }
                    val onDone = KeyboardActionHandler { if (main != null && isReady) press(main) }
                    if (state.text("purpose") == "password") {
                        OutlinedSecureTextField(field, modifier, placeholder = { placeholder() }, onKeyboardAction = onDone)
                    } else {
                        OutlinedTextField(
                            field, modifier, placeholder = { placeholder() }, onKeyboardAction = onDone,
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                            lineLimits = TextFieldLineLimits.SingleLine,
                        )
                    }
                    LaunchedEffect(Unit) { focus.requestFocus() }
                }
                state.props["check"]?.let { label ->
                    Row(
                        Modifier.toggleable(isChecked, role = Role.Checkbox) { isChecked = it }.heightIn(min = 48.dp),
                        Arrangement.spacedBy(12.dp),
                        Alignment.CenterVertically,
                    ) {
                        Checkbox(isChecked, null)
                        Text(label)
                    }
                }
            }
        },
    )
}

@Composable
private fun Answer(entry: MenuEntry, isReady: Boolean, press: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val color = if (entry.has("danger")) scheme.error else scheme.primary
    TextButton(press, enabled = isReady && !entry.has("disabled"), colors = ButtonDefaults.textButtonColors(contentColor = color)) {
        Text(entry.text("label"))
    }
}
