package org.byo.host.widgets

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.webkit.MimeTypeMap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import org.byo.host.engine.DialogState
import org.byo.host.engine.Input
import org.byo.host.engine.MenuEntry
import org.byo.host.engine.NodeID
import org.byo.host.engine.Session
import org.byo.host.system.LocalSymbols
import org.byo.host.system.Picked
import kotlin.concurrent.thread

/** Questions and dialogs for files, one after the other, on top of all windows */
internal class Dialogs(private val session: Session, private val picked: Picked?) {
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

    /** Files that someone has chosen. They may still have to come from elsewhere. */
    fun take(state: DialogState, files: List<Uri>) {
        if (files.isEmpty()) return answer(state, null, emptyList())
        waiting.removeAll { it.id == state.id }
        thread(name = "chosen") {
            val paths = files.mapNotNull {
                val file = if (state.has("photos")) picked?.photo(it) else picked?.take(it, state.text("mode") == "save")
                file?.path
            }
            val props = listOfNotNull("paths" to paths.joinToString("\n"), FileFilter.of(state)?.let { "filter" to it.name })
            val input = if (paths.isEmpty()) Input.widget(state.id, "close") else Input.widget(state.id, "select", props)
            Handler(Looper.getMainLooper()).post { session.send(input) }
        }
    }
}

/** Which files can be chosen, such as `Images:*.png *.jpg`, as in services/files/src/dialog.rs */
internal class FileFilter(val name: String, private val patterns: List<String>) {
    /** What Android calls these. Without a name for one of them, people can choose all files. */
    val types: List<String>
        get() {
            val all = patterns.map { pattern ->
                val ending = pattern.removePrefix("*.").takeIf { it != pattern }?.substringAfterLast('.')?.lowercase()
                ending?.let(MimeTypeMap.getSingleton()::getMimeTypeFromExtension)
            }
            return if (all.isEmpty() || null in all) listOf("*/*") else all.filterNotNull().distinct()
        }

    companion object {
        /** The one that is chosen in a dialog. Those of Android have no place for others. */
        fun of(state: DialogState): FileFilter? {
            val all = state.text("filters").split(';').filter { ':' in it }.map { part ->
                val patterns = part.substringAfter(':').split(' ', ',').filter { it.isNotEmpty() }
                FileFilter(part.substringBefore(':').trim(), patterns)
            }
            return all.firstOrNull { it.name == state.text("filter") } ?: all.firstOrNull()
        }
    }
}

/** What opens the picker for photos. Older versions have one from Google Play, or only that for files. */
internal fun photoIntent(context: Context, state: DialogState): Intent {
    val isOnlyImages = FileFilter.of(state)?.types.orEmpty().let { all -> all.isNotEmpty() && all.all { it.startsWith("image/") } }
    val kind = if (isOnlyImages) PickVisualMedia.ImageOnly else PickVisualMedia.ImageAndVideo
    val request = PickVisualMediaRequest.Builder().setMediaType(kind).build()
    return if (state.has("multiple")) {
        ActivityResultContracts.PickMultipleVisualMedia().createIntent(context, request)
    } else {
        PickVisualMedia().createIntent(context, request)
    }
}

/** What opens the dialog of Android for it */
internal fun fileIntent(state: DialogState): Intent {
    val isSave = state.text("mode") == "save"
    val intent = Intent(if (isSave) Intent.ACTION_CREATE_DOCUMENT else Intent.ACTION_OPEN_DOCUMENT)
        .addCategory(Intent.CATEGORY_OPENABLE)
    if (isSave) {
        val name = state.text("name")
        val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())
        return intent.setType(type ?: "application/octet-stream").putExtra(Intent.EXTRA_TITLE, name)
    }
    val types = FileFilter.of(state)?.types ?: listOf("*/*")
    return intent.setType(types.singleOrNull() ?: "*/*").putExtra(Intent.EXTRA_MIME_TYPES, types.toTypedArray())
        .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, state.has("multiple"))
}

/** All that were chosen, also if it is only one */
internal fun filesIn(answer: Intent?): List<Uri> {
    val several = answer?.clipData?.let { clip -> List(clip.itemCount) { clip.getItemAt(it).uri } }.orEmpty().filterNotNull()
    return several.ifEmpty { listOfNotNull(answer?.data) }
}

@Composable
private fun Files(state: DialogState, done: (List<Uri>) -> Unit) {
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { done(filesIn(it.data)) }
    val context = LocalContext.current
    // The activity can be made again while it is open.
    var isOpen by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        if (isOpen) return@LaunchedEffect
        isOpen = true
        try {
            launcher.launch(if (state.has("photos")) photoIntent(context, state) else fileIntent(state))
        } catch (_: ActivityNotFoundException) {
            done(emptyList())
        }
    }
}

@Composable
internal fun DialogView(dialogs: Dialogs) {
    val state = dialogs.front ?: return
    key(state.id) {
        if (state.kind == "files") {
            Files(state) { dialogs.take(state, it) }
        } else {
            Question(state) { button, props -> dialogs.answer(state, button, props) }
        }
    }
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
