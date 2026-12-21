@file:Suppress("unused")

package android.os

import java.io.Closeable
import java.io.File
import java.io.FileDescriptor
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.io.PipedInputStream
import java.io.PipedOutputStream

/**
 * In-process ParcelFileDescriptor shim supporting file-backed descriptors and createPipe().
 */
class ParcelFileDescriptor private constructor(
    private val file: File?,
    private val inputStream: InputStream?,
    private val outputStream: OutputStream?,
    val statSize: Long,
) : Parcelable, Closeable {

    val fileDescriptor: FileDescriptor = FileDescriptor()

    fun openInputStream(): InputStream = when {
        inputStream != null -> inputStream
        file != null -> FileInputStream(file)
        else -> throw IllegalStateException("ParcelFileDescriptor has no readable source")
    }

    fun openOutputStream(): OutputStream = when {
        outputStream != null -> outputStream
        file != null -> FileOutputStream(file)
        else -> throw IllegalStateException("ParcelFileDescriptor has no writable sink")
    }

    override fun close() {
        runCatching { inputStream?.close() }
        runCatching { outputStream?.close() }
    }

    override fun describeContents(): Int = Parcelable.CONTENTS_FILE_DESCRIPTOR

    override fun writeToParcel(dest: Parcel, flags: Int) {
        dest.writeParcelFileDescriptor(this)
    }

    class AutoCloseInputStream(private val pfd: ParcelFileDescriptor) : java.io.FilterInputStream(pfd.openInputStream()) {
        override fun close() {
            super.close()
            pfd.close()
        }
    }

    class AutoCloseOutputStream(private val pfd: ParcelFileDescriptor) : java.io.FilterOutputStream(pfd.openOutputStream()) {
        override fun write(b: ByteArray, off: Int, len: Int) {
            out.write(b, off, len)
        }

        override fun close() {
            super.close()
            pfd.close()
        }
    }

    companion object {
        const val MODE_READ_ONLY = 0x10000000
        const val MODE_WRITE_ONLY = 0x20000000
        const val MODE_READ_WRITE = 0x30000000
        const val MODE_CREATE = 0x08000000
        const val MODE_TRUNCATE = 0x04000000

        @JvmStatic
        fun open(file: File, mode: Int): ParcelFileDescriptor =
            ParcelFileDescriptor(file, null, null, if (file.exists()) file.length() else -1L)

        @JvmStatic
        fun createPipe(): Array<ParcelFileDescriptor> {
            val pin = PipedInputStream(65536)
            val pout = PipedOutputStream(pin)
            return arrayOf(
                ParcelFileDescriptor(null, pin, null, -1L),
                ParcelFileDescriptor(null, null, pout, -1L),
            )
        }

        @JvmField
        val CREATOR: Parcelable.Creator<ParcelFileDescriptor> = object : Parcelable.Creator<ParcelFileDescriptor> {
            override fun createFromParcel(source: Parcel): ParcelFileDescriptor =
                source.readParcelFileDescriptor()
                    ?: throw IllegalStateException("Expected non-null ParcelFileDescriptor")

            override fun newArray(size: Int): Array<ParcelFileDescriptor?> = arrayOfNulls(size)
        }
    }
}
