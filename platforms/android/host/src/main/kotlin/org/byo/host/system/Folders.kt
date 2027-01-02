package org.byo.host.system

import android.content.Context
import android.os.LocaleList
import android.system.Os
import android.util.Log
import org.byo.host.engine.TAG
import java.io.File
import java.io.FileNotFoundException
import java.util.Locale

/** Where the files of our programs are. They find them as everywhere else, by variables. */
internal class Folders(context: Context) {
    private val files = context.filesDir
    private val cache = context.cacheDir

    /** What comes with the app would take the space that Android has for backups of what people have made. */
    private val unpacked = context.noBackupFilesDir
    private val assets = context.assets

    /** What comes with the app, as ordinary files. There is none of it in tests. */
    private var share = File(unpacked, "share")
    val symbols get() = File(share, "symbols/Material/symbolic")

    /** Unpack what comes with the app, if this version hasn't done so yet. That takes a while, so not on the main thread. */
    fun unpack() {
        val lines = try {
            assets.open("share.txt").bufferedReader().use { it.readLines() }
        } catch (_: FileNotFoundException) {
            return
        }
        val hash = lines.first()
        share = File(unpacked, "$PREFIX$hash")
        if (!share.isDirectory) {
            // It only gets its name once it is complete.
            val unfinished = File(unpacked, "unpacking")
            unfinished.deleteRecursively()
            for (line in lines.drop(1)) {
                if (line.isEmpty()) continue
                val to = File(unfinished, line)
                to.parentFile?.mkdirs()
                assets.open("share/$line").use { from -> to.outputStream().use(from::copyTo) }
            }
            unfinished.mkdirs()
            if (!unfinished.renameTo(share)) Log.e(TAG, "can't rename $unfinished to $share")
        }
        unpacked.listFiles { file -> file.name.startsWith(PREFIX) && file != share }?.forEach { it.deleteRecursively() }
    }

    /** What people have made */
    val home get() = File(files, "home")

    /** Our copies of files that people have chosen. Android would delete those in the cache. */
    val picked get() = File(unpacked, "picked")

    /** Files that others share with this app, until it ends */
    val given get() = File(cache, "tmp/given")

    /** Before anything of ours has started, as others read them in their threads */
    fun setVariables(look: String) {
        val own = mapOf(
            "HOME" to home,
            "XDG_CONFIG_HOME" to File(files, "config"),
            "XDG_DATA_HOME" to File(files, "data"),
            "XDG_STATE_HOME" to File(files, "state"),
            "XDG_CACHE_HOME" to File(cache, "byo"),
            "TMPDIR" to File(cache, "tmp"),
            "XDG_RUNTIME_DIR" to File(cache, "run"),
        )
        // Nothing in these is needed after the app has ended.
        for (name in listOf("TMPDIR", "XDG_RUNTIME_DIR")) own[name]?.deleteRecursively()
        for ((name, folder) in own) {
            folder.mkdirs()
            Os.chmod(folder.path, 0b111_000_000)
            Os.setenv(name, folder.path, true)
        }
        Os.setenv("XDG_DATA_DIRS", share.path, true)
        Os.setenv("BYO_ASSETS", File(share, "byo-os/assets").path, true)
        Os.setenv("BYO_LOOK", look, true)
        Os.setenv("BYO_DEVICE", "auto", true)
        // People can have several, in the order of how much they like them.
        Os.setenv("LANGUAGE", LocaleList.getDefault().toLanguageTags().replace(',', ':'), true)
        val locale = Locale.getDefault()
        Os.setenv("LANG", "${locale.language}_${locale.country}.UTF-8", true)
    }

    private companion object {
        const val PREFIX = "share-"
    }
}
