@file:Suppress("unused")

package android.content

import java.io.File
import java.util.Properties
import java.util.concurrent.CopyOnWriteArraySet

interface SharedPreferences {
    fun getAll(): Map<String, *>
    fun getString(key: String, defValue: String?): String?
    fun getStringSet(key: String, defValues: Set<String>?): Set<String>?
    fun getInt(key: String, defValue: Int): Int
    fun getLong(key: String, defValue: Long): Long
    fun getFloat(key: String, defValue: Float): Float
    fun getBoolean(key: String, defValue: Boolean): Boolean
    fun contains(key: String): Boolean
    fun edit(): Editor
    fun registerOnSharedPreferenceChangeListener(listener: OnSharedPreferenceChangeListener)
    fun unregisterOnSharedPreferenceChangeListener(listener: OnSharedPreferenceChangeListener)

    interface Editor {
        fun putString(key: String, value: String?): Editor
        fun putStringSet(key: String, values: Set<String>?): Editor
        fun putInt(key: String, value: Int): Editor
        fun putLong(key: String, value: Long): Editor
        fun putFloat(key: String, value: Float): Editor
        fun putBoolean(key: String, value: Boolean): Editor
        fun remove(key: String): Editor
        fun clear(): Editor
        fun commit(): Boolean
        fun apply()
    }

    fun interface OnSharedPreferenceChangeListener {
        fun onSharedPreferenceChanged(sharedPreferences: SharedPreferences, key: String?)
    }
}

/**
 * File-backed SharedPreferences storing typed entries in a java.util.Properties file.
 */
class DesktopSharedPreferences(private val file: File? = null) : SharedPreferences {
    private val data = linkedMapOf<String, Any>()
    private val listeners = CopyOnWriteArraySet<SharedPreferences.OnSharedPreferenceChangeListener>()

    init {
        load()
    }

    @Synchronized
    private fun load() {
        val f = file ?: return
        if (!f.isFile) return
        val props = Properties()
        f.inputStream().use { props.load(it) }
        for ((k, v) in props) {
            val key = k as String
            val raw = v as String
            val sep = raw.indexOf(':')
            if (sep <= 0) {
                data[key] = raw
                continue
            }
            val type = raw.substring(0, sep)
            val payload = raw.substring(sep + 1)
            when (type) {
                "S" -> data[key] = payload
                "I" -> payload.toIntOrNull()?.let { data[key] = it }
                "L" -> payload.toLongOrNull()?.let { data[key] = it }
                "F" -> payload.toFloatOrNull()?.let { data[key] = it }
                "B" -> data[key] = payload.toBoolean()
                "SS" -> data[key] = if (payload.isEmpty()) emptySet<String>() else payload.split('\u001F').toSet()
                else -> data[key] = raw
            }
        }
    }

    @Synchronized
    private fun persist() {
        val f = file ?: return
        f.parentFile?.mkdirs()
        val props = Properties()
        for ((k, v) in data) {
            val encoded = when (v) {
                is String -> "S:$v"
                is Int -> "I:$v"
                is Long -> "L:$v"
                is Float -> "F:$v"
                is Boolean -> "B:$v"
                is Set<*> -> "SS:${v.joinToString("\u001F")}"
                else -> "S:$v"
            }
            props.setProperty(k, encoded)
        }
        val tmp = File(f.parentFile, "${f.name}.tmp")
        tmp.outputStream().use { props.store(it, "KomaKit Desktop SharedPreferences") }
        if (!tmp.renameTo(f)) {
            tmp.copyTo(f, overwrite = true)
            tmp.delete()
        }
    }

    @Synchronized override fun getAll(): Map<String, *> = HashMap(data)

    @Synchronized override fun getString(key: String, defValue: String?): String? = data[key] as? String ?: defValue

    @Suppress("UNCHECKED_CAST")
    @Synchronized
    override fun getStringSet(key: String, defValues: Set<String>?): Set<String>? =
        (data[key] as? Set<String>)?.toSet() ?: defValues

    @Synchronized override fun getInt(key: String, defValue: Int): Int = (data[key] as? Number)?.toInt() ?: defValue

    @Synchronized override fun getLong(key: String, defValue: Long): Long = (data[key] as? Number)?.toLong() ?: defValue

    @Synchronized override fun getFloat(key: String, defValue: Float): Float = (data[key] as? Number)?.toFloat() ?: defValue

    @Synchronized override fun getBoolean(key: String, defValue: Boolean): Boolean = data[key] as? Boolean ?: defValue

    @Synchronized override fun contains(key: String): Boolean = data.containsKey(key)

    override fun registerOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener) {
        listeners.add(listener)
    }

    override fun unregisterOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener) {
        listeners.remove(listener)
    }

    override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
        private val pending = linkedMapOf<String, Any?>()
        private var clearAll = false

        override fun putString(key: String, value: String?) = apply { pending[key] = value }
        override fun putStringSet(key: String, values: Set<String>?) = apply { pending[key] = values?.toSet() }
        override fun putInt(key: String, value: Int) = apply { pending[key] = value }
        override fun putLong(key: String, value: Long) = apply { pending[key] = value }
        override fun putFloat(key: String, value: Float) = apply { pending[key] = value }
        override fun putBoolean(key: String, value: Boolean) = apply { pending[key] = value }
        override fun remove(key: String) = apply { pending[key] = null }
        override fun clear() = apply { clearAll = true }

        override fun commit(): Boolean {
            val changed = mutableListOf<String>()
            synchronized(this@DesktopSharedPreferences) {
                if (clearAll) {
                    changed.addAll(data.keys)
                    data.clear()
                }
                for ((k, v) in pending) {
                    if (v == null) {
                        if (data.remove(k) != null) changed.add(k)
                    } else {
                        if (data.put(k, v) != v) changed.add(k)
                    }
                }
                persist()
            }
            for (key in changed) {
                listeners.forEach { it.onSharedPreferenceChanged(this@DesktopSharedPreferences, key) }
            }
            return true
        }

        override fun apply() {
            commit()
        }
    }
}
