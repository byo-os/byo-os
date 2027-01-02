package org.byo.host.system

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.FileObserver
import android.os.Handler
import android.os.Looper
import android.provider.DocumentsContract
import android.util.Log
import org.byo.host.engine.TAG
import java.io.File
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap

/**
 * Files of people that they have chosen for this app, which can be from any other app. Our programs want paths, so each has a copy of ours in a folder
 * of its own. If a program changes that, the real one gets it, too.
 */
internal class Picked(private val context: Context, private val folders: Folders) {
    private val known = context.getSharedPreferences("picked", Context.MODE_PRIVATE)
    private val resolver = context.contentResolver

    /** They only watch for as long as there is something that has them. */
    private val watching = mutableMapOf<String, FileObserver>()
    private val handler = Handler(Looper.getMainLooper())

    /** When our copies were the same as the real ones */
    private val same = ConcurrentHashMap<String, Long>()

    /** What programs remember from before is still there, with what others have changed since. */
    fun begin() {
        val all = known.all.keys.sortedBy { it.toLongOrNull() ?: 0 }
        for (number in all.dropLast(MOST)) forget(number)
        for (number in all.takeLast(MOST)) {
            val from = known.getString(number, null)?.let(Uri::parse) ?: continue
            val to = folder(number).listFiles()?.firstOrNull()
            if (to == null) {
                forget(number)
                continue
            }
            val time = modified(from)
            if (time != null && time > to.lastModified()) get(from, to)
            watch(number, from, to)
        }
    }

    /** A copy of a photo, which only stays until the app ends, as the program makes its own of it. */
    fun photo(from: Uri): File? = Given(context, folders).photo(from)

    /** Not on the main thread, as others may have to get it first. A new one isn't there yet, as the program has to write it. */
    fun take(from: Uri, isNew: Boolean): File? {
        val rights = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        // Not everyone lets us write to it, or come back later.
        for (flags in listOf(rights, Intent.FLAG_GRANT_READ_URI_PERMISSION)) {
            if (runCatching { resolver.takePersistableUriPermission(from, flags) }.isSuccess) break
        }
        val old = known.all.entries.firstOrNull { it.value == from.toString() }?.key
        val number = old ?: nextNumber()
        val folder = folder(number)
        folder.mkdirs()
        val to = folder.listFiles()?.firstOrNull() ?: File(folder, nameOf(resolver, from))
        if (isNew) to.delete() else if (!get(from, to)) return null
        known.edit().putString(number, from.toString()).apply()
        watch(number, from, to)
        return to
    }

    @Synchronized
    private fun nextNumber(): String {
        val last = maxOf(known.all.keys.maxOfOrNull { it.toLongOrNull() ?: 0 } ?: 0, latest)
        latest = last + 1
        return "$latest"
    }

    private var latest = 0L

    private fun folder(number: String) = File(folders.picked, number)

    private fun forget(number: String) {
        val from = known.getString(number, null)?.let(Uri::parse)
        for (flag in listOf(Intent.FLAG_GRANT_READ_URI_PERMISSION, Intent.FLAG_GRANT_WRITE_URI_PERMISSION)) {
            try {
                if (from != null) resolver.releasePersistableUriPermission(from, flag)
            } catch (_: SecurityException) {
                // We didn't have that one.
            }
        }
        known.edit().remove(number).apply()
        folder(number).deleteRecursively()
    }

    private fun modified(of: Uri): Long? = runCatching {
        val columns = arrayOf(DocumentsContract.Document.COLUMN_LAST_MODIFIED)
        resolver.query(of, columns, null, null, null)?.use { if (it.moveToFirst() && !it.isNull(0)) it.getLong(0) else null }
    }.getOrNull()

    /** Without touching what is there, if it doesn't work */
    private fun get(from: Uri, to: File): Boolean {
        val new = File(folders.picked, "new-${to.parentFile?.name}")
        val isThere = attempt("read", from) {
            val input = resolver.openInputStream(from) ?: throw IOException("there is nothing")
            input.use { new.outputStream().use(it::copyTo) }
        }
        if (isThere) {
            same[to.path] = new.lastModified()
            new.renameTo(to)
        } else {
            new.delete()
        }
        return isThere
    }

    private fun watch(number: String, from: Uri, to: File) {
        val folder = to.parentFile ?: return
        // Most programs make a new file and give it the name, and others write into this one.
        val observer = object : FileObserver(folder, CLOSE_WRITE or MOVED_TO) {
            override fun onEvent(event: Int, path: String?) {
                if (path == to.name) changed(from, to)
            }
        }
        observer.startWatching()
        // All of them are made in different threads.
        handler.post { watching.put(number, observer)?.stopWatching() }
    }

    /** A program has written our copy. */
    fun changed(from: Uri, to: File) {
        if (same[to.path] == to.lastModified()) return
        attempt("write", from) {
            // Without `t`, the end of a longer one would stay.
            val output = resolver.openOutputStream(from, "wt") ?: throw IOException("there is nothing")
            output.use { out -> to.inputStream().use { it.copyTo(out) } }
        }
    }

    private fun attempt(what: String, file: Uri, run: () -> Unit): Boolean = try {
        run()
        true
    } catch (e: IOException) {
        Log.w(TAG, "can't $what $file", e)
        false
    } catch (e: RuntimeException) {
        // Whoever has the file can answer anything, such as that we may not have it.
        Log.w(TAG, "can't $what $file", e)
        false
    }

    private companion object {
        /** How many are kept, as Android only remembers some of them for an app */
        const val MOST = 100
    }
}
