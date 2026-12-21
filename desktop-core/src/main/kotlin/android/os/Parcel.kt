@file:Suppress("unused")

package android.os

import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * In-memory Parcel shim for in-process AIDL calls against loaded plugin APKs.
 */
class Parcel private constructor() {
    private var buf: ByteBuffer = ByteBuffer.allocate(4096).order(ByteOrder.LITTLE_ENDIAN)
    private var dataSize: Int = 0
    private val binders = mutableMapOf<Int, IBinder?>()
    private val fds = mutableMapOf<Int, ParcelFileDescriptor?>()

    private fun ensureCapacity(extra: Int) {
        val needed = buf.position() + extra
        if (needed > buf.capacity()) {
            val newCap = maxOf(buf.capacity() * 2, needed + 1024)
            val next = ByteBuffer.allocate(newCap).order(ByteOrder.LITTLE_ENDIAN)
            val pos = buf.position()
            buf.position(0)
            buf.limit(dataSize)
            next.put(buf)
            next.position(pos)
            buf = next
        }
    }

    private fun updateSize() {
        if (buf.position() > dataSize) dataSize = buf.position()
    }

    fun dataPosition(): Int = buf.position()
    fun dataSize(): Int = dataSize
    fun dataAvail(): Int = (dataSize - buf.position()).coerceAtLeast(0)

    fun setDataPosition(pos: Int) {
        if (pos > buf.capacity()) ensureCapacity(pos - buf.position())
        buf.position(pos)
    }

    fun recycle() {
        buf.clear()
        dataSize = 0
        binders.clear()
        fds.clear()
    }

    fun writeInt(value: Int) {
        ensureCapacity(4)
        buf.putInt(value)
        updateSize()
    }

    fun readInt(): Int = buf.getInt()

    fun writeLong(value: Long) {
        ensureCapacity(8)
        buf.putLong(value)
        updateSize()
    }

    fun readLong(): Long = buf.getLong()

    fun writeFloat(value: Float) {
        ensureCapacity(4)
        buf.putFloat(value)
        updateSize()
    }

    fun readFloat(): Float = buf.getFloat()

    fun writeDouble(value: Double) {
        ensureCapacity(8)
        buf.putDouble(value)
        updateSize()
    }

    fun readDouble(): Double = buf.getDouble()

    fun writeByte(value: Byte) {
        ensureCapacity(1)
        buf.put(value)
        updateSize()
    }

    fun readByte(): Byte = buf.get()

    fun writeBoolean(value: Boolean) {
        writeInt(if (value) 1 else 0)
    }

    fun readBoolean(): Boolean = readInt() != 0

    fun writeString(value: String?) {
        if (value == null) {
            writeInt(-1)
            return
        }
        val bytes = value.toByteArray(Charsets.UTF_8)
        writeInt(bytes.size)
        ensureCapacity(bytes.size)
        buf.put(bytes)
        updateSize()
    }

    fun readString(): String? {
        val len = readInt()
        if (len < 0) return null
        val bytes = ByteArray(len)
        buf.get(bytes)
        return String(bytes, Charsets.UTF_8)
    }

    fun writeByteArray(value: ByteArray?) {
        if (value == null) {
            writeInt(-1)
            return
        }
        writeInt(value.size)
        ensureCapacity(value.size)
        buf.put(value)
        updateSize()
    }

    fun createByteArray(): ByteArray? {
        val len = readInt()
        if (len < 0) return null
        val bytes = ByteArray(len)
        buf.get(bytes)
        return bytes
    }

    fun readByteArray(dst: ByteArray) {
        val len = readInt()
        require(len == dst.size) { "Expected byte array of size ${dst.size}, got $len" }
        buf.get(dst)
    }

    fun writeInterfaceToken(interfaceName: String) {
        writeString(interfaceName)
    }

    fun enforceInterface(interfaceName: String) {
        val actual = readString()
        if (actual != interfaceName) {
            throw SecurityException("Binder invocation to an incorrect interface: expected $interfaceName, got $actual")
        }
    }

    fun writeStrongBinder(binder: IBinder?) {
        val id = if (binder == null) {
            -1
        } else {
            val nextId = binders.size + 1
            binders[nextId] = binder
            nextId
        }
        writeInt(id)
    }

    fun readStrongBinder(): IBinder? {
        val id = readInt()
        return if (id < 0) null else binders[id]
    }

    fun writeParcelFileDescriptor(pfd: ParcelFileDescriptor?) {
        val id = if (pfd == null) {
            -1
        } else {
            val nextId = fds.size + 1
            fds[nextId] = pfd
            nextId
        }
        writeInt(id)
    }

    fun readParcelFileDescriptor(): ParcelFileDescriptor? {
        val id = readInt()
        return if (id < 0) null else fds[id]
    }

    fun writeException(e: Exception) {
        val code = when (e) {
            is SecurityException -> -1
            is IllegalArgumentException -> -3
            is NullPointerException -> -4
            is IllegalStateException -> -5
            is UnsupportedOperationException -> -7
            else -> -8
        }
        writeInt(code)
        writeString(e.message)
    }

    fun writeNoException() {
        writeInt(0)
    }

    fun readException() {
        val code = readInt()
        if (code == 0) return
        val msg = readString()
        when (code) {
            -1 -> throw SecurityException(msg)
            -3 -> throw IllegalArgumentException(msg)
            -4 -> throw NullPointerException(msg)
            -5 -> throw IllegalStateException(msg)
            -7 -> throw UnsupportedOperationException(msg)
            else -> throw RuntimeException(msg ?: "Binder exception code $code")
        }
    }

    fun <T : Parcelable> writeTypedObject(value: T?, parcelableFlags: Int) {
        if (value == null) {
            writeInt(0)
        } else {
            writeInt(1)
            value.writeToParcel(this, parcelableFlags)
        }
    }

    fun <T : Parcelable> readTypedObject(creator: Parcelable.Creator<T>): T? {
        return if (readInt() != 0) creator.createFromParcel(this) else null
    }

    companion object {
        @JvmStatic
        fun obtain(): Parcel = Parcel()
    }
}

interface Parcelable {
    fun describeContents(): Int = 0
    fun writeToParcel(dest: Parcel, flags: Int)

    interface Creator<T> {
        fun createFromParcel(source: Parcel): T
        fun newArray(size: Int): Array<T?>
    }

    companion object {
        const val PARCELABLE_WRITE_RETURN_VALUE = 0x0001
        const val CONTENTS_FILE_DESCRIPTOR = 0x0001
    }
}
