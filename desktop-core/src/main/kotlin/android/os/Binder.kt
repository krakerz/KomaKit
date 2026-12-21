@file:Suppress("unused")

package android.os

import java.io.FileDescriptor

interface IBinder {
    val interfaceDescriptor: String?
    fun pingBinder(): Boolean = true
    fun isBinderAlive(): Boolean = true
    fun queryLocalInterface(descriptor: String): IInterface? = null
    fun dump(fd: FileDescriptor, args: Array<out String>?) {}
    fun dumpAsync(fd: FileDescriptor, args: Array<out String>?) {}
    fun transact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean
    fun linkToDeath(recipient: DeathRecipient, flags: Int) {}
    fun unlinkToDeath(recipient: DeathRecipient, flags: Int): Boolean = false

    interface DeathRecipient {
        fun binderDied()
    }

    companion object {
        const val FIRST_CALL_TRANSACTION: Int = 0x00000001
        const val LAST_CALL_TRANSACTION: Int = 0x00ffffff
        const val PING_TRANSACTION: Int = 0x5f504e47
        const val DUMP_TRANSACTION: Int = 0x5f444d50
        const val INTERFACE_TRANSACTION: Int = 0x5f4e5446
        const val FLAG_ONEWAY: Int = 0x00000001
    }
}

interface IInterface {
    fun asBinder(): IBinder
}

open class Binder() : IBinder {
    private var descriptor: String? = null
    private var owner: IInterface? = null

    constructor(descriptor: String?) : this() {
        this.descriptor = descriptor
    }

    override val interfaceDescriptor: String?
        get() = descriptor

    fun attachInterface(owner: IInterface?, descriptor: String?) {
        this.owner = owner
        this.descriptor = descriptor
    }

    override fun queryLocalInterface(descriptor: String): IInterface? =
        if (this.descriptor == descriptor) owner else null

    override fun transact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
        if (code == IBinder.INTERFACE_TRANSACTION) {
            reply?.writeString(descriptor)
            return true
        }
        if (code == IBinder.PING_TRANSACTION) {
            return true
        }
        val origPos = data.dataPosition()
        return try {
            data.setDataPosition(0)
            val ok = onTransact(code, data, reply, flags)
            reply?.setDataPosition(0)
            ok
        } finally {
            data.setDataPosition(origPos)
        }
    }

    protected open fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean = false

    companion object {
        @JvmStatic
        fun getCallingUid(): Int = Process.myUid()

        @JvmStatic
        fun getCallingPid(): Int = Process.myPid()

        @JvmStatic
        fun clearCallingIdentity(): Long = 0L

        @JvmStatic
        fun restoreCallingIdentity(token: Long) {}
    }
}
