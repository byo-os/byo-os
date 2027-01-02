package org.byo.host.system

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Log
import android.webkit.MimeTypeMap
import androidx.core.content.IntentCompat
import org.byo.host.engine.Input
import org.byo.host.engine.TAG
import java.io.File
import java.io.IOException

/**
 * What other apps give to this one. Our programs want files, but others only let us read what is in theirs, so these are copied. Any app can send
 * these, so names and addresses can be anything.
 */
internal class Given(private val context: Context, private val folders: Folders) {
    /** Not on the main thread, as others may have to get the files first */
    fun read(intent: Intent): Input? = when (intent.action) {
        Intent.ACTION_VIEW -> view(intent.data ?: return null)
        Intent.ACTION_SEND -> share(
            intent, listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)),
        )
        Intent.ACTION_SEND_MULTIPLE -> share(
            intent, IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty(),
        )
        else -> null
    }

    private fun view(address: Uri): Input? = when (address.scheme) {
        // What someone changes in it is only in our copy, so that has to stay.
        ContentResolver.SCHEME_CONTENT -> copy(address, folders.home)?.let { Input.open(listOf(it.path), emptyList()) }
        // It would be a path that we can read, but whoever sends it maybe can't.
        ContentResolver.SCHEME_FILE, null -> null
        else -> Input.open(emptyList(), listOf(address.toString()))
    }

    private fun share(intent: Intent, files: List<Uri>): Input {
        // The app takes what it wants from these.
        val paths = files.filter { it.scheme == ContentResolver.SCHEME_CONTENT }.mapNotNull { copy(it, folders.given) }
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.trim()
        val isLink = text != null && LINK.matches(text)
        return Input.share(
            text.takeIf { !isLink }, text.takeIf { isLink }, intent.getStringExtra(Intent.EXTRA_SUBJECT),
            paths.map(File::getPath),
        )
    }

    /** Photos that someone has chosen. Not on the main thread either */
    fun photo(from: Uri): File? = copy(from, folders.given)

    private fun copy(from: Uri, folder: File): File? {
        folder.mkdirs()
        val to = free(folder, nameOf(context.contentResolver, from))
        return try {
            val input = context.contentResolver.openInputStream(from) ?: return null
            input.use { to.outputStream().use(it::copyTo) }
            to
        } catch (e: IOException) {
            failed(from, to, e)
        } catch (e: SecurityException) {
            failed(from, to, e)
        }
    }

    private fun failed(from: Uri, to: File, e: Exception): File? {
        Log.w(TAG, "can't read $from", e)
        to.delete()
        return null
    }

    internal companion object {
        private val LINK = Regex("https?://\\S+", RegexOption.IGNORE_CASE)
        private const val LONGEST = 100

        /** One that stays in its folder, and isn't hidden */
        fun safeName(name: String): String {
            val kept = name.filter { !it.isISOControl() && it != '/' && it != '\\' }.trim().trimStart('.')
            val dot = kept.lastIndexOf('.').takeIf { it > 0 && kept.length - it <= 12 } ?: kept.length
            return (kept.take(minOf(dot, LONGEST)).trimEnd() + kept.substring(dot)).ifEmpty { "Document" }
        }

        /** “Plan.md”, or “Plan 2.md” if that is there already */
        fun free(folder: File, name: String): File {
            val first = File(folder, name)
            if (!first.exists()) return first
            val ending = first.extension.let { if (it.isEmpty()) "" else ".$it" }
            return generateSequence(2) { it + 1 }
                .map { File(folder, "${first.nameWithoutExtension} $it$ending") }
                .first { !it.exists() }
        }
    }
}

/** What people call it */
internal fun nameOf(resolver: ContentResolver, of: Uri): String {
    val columns = arrayOf(OpenableColumns.DISPLAY_NAME)
    // Whoever has the file answers this, in whatever way.
    val said = runCatching {
        resolver.query(of, columns, null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
    }.getOrNull()
    val name = Given.safeName(said.orEmpty())
    if (name.contains('.')) return name
    val ending = resolver.getType(of)?.let(MimeTypeMap.getSingleton()::getExtensionFromMimeType)
    return if (ending == null) name else "$name.$ending"
}
