package mihon.core.archive

import android.os.ParcelFileDescriptor
import android.system.Os
import android.system.OsConstants
import me.zhanghai.android.libarchive.ArchiveException
import java.io.Closeable
import java.io.InputStream

class ArchiveReader(pfd: ParcelFileDescriptor) : Closeable {
    private val mmapLock = Any()
    private var openStreams = 0
    private var isClosed = false
    private var isUnmapped = false

    val size = pfd.statSize
    val address = Os.mmap(0, size, OsConstants.PROT_READ, OsConstants.MAP_PRIVATE, pfd.fileDescriptor, 0)

    // SY -->
    var encrypted: Boolean = false
        private set
    var wrongPassword: Boolean? = null
        private set
    val archiveHashCode = pfd.hashCode()

    init {
        checkEncryptionStatus()
    }
    // SY <--

    inline fun <T> useEntries(block: (Sequence<ArchiveEntry>) -> T): T {
        val stream = openArchiveStream(encrypted) ?: return block(emptySequence())
        return stream.use { block(generateSequence { it.getNextEntry() }) }
    }

    fun getInputStream(entryName: String): InputStream? {
        val archive = openArchiveStream(encrypted) ?: return null
        try {
            while (true) {
                val entry = archive.getNextEntry() ?: break
                if (entry.name == entryName) {
                    return archive
                }
            }
        } catch (e: ArchiveException) {
            archive.close()
            throw e
        }
        archive.close()
        return null
    }

    @PublishedApi
    internal fun openArchiveStream(useEncryption: Boolean): ArchiveInputStream? {
        synchronized(mmapLock) {
            if (isClosed) return null
            openStreams++
        }
        return try {
            ArchiveInputStream(address, size, useEncryption, ::releaseStream)
        } catch (t: Throwable) {
            releaseStream()
            throw t
        }
    }

    private fun releaseStream() {
        synchronized(mmapLock) {
            openStreams--
            maybeUnmapLocked()
        }
    }

    private fun maybeUnmapLocked() {
        if (isClosed && openStreams <= 0 && !isUnmapped) {
            isUnmapped = true
            Os.munmap(address, size)
        }
    }

    // SY -->
    private fun checkEncryptionStatus() {
        val archive = ArchiveInputStream(address, size, false)
        try {
            while (true) {
                val entry = archive.getNextEntry() ?: break
                if (entry.isEncrypted) {
                    encrypted = true
                    isPasswordIncorrect(entry.name)
                    break
                }
            }
        } catch (e: ArchiveException) {
            archive.close()
            throw e
        }
        archive.close()
    }

    private fun isPasswordIncorrect(entryName: String) {
        try {
            getInputStream(entryName).use { stream ->
                stream!!.read()
            }
        } catch (e: ArchiveException) {
            if (e.message == "Incorrect passphrase") {
                wrongPassword = true
                return
            }
            throw e
        }
        wrongPassword = false
    }
    // SY <--

    override fun close() {
        synchronized(mmapLock) {
            isClosed = true
            maybeUnmapLocked()
        }
    }
}
