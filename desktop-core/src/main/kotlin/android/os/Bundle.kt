@file:Suppress("unused")

package android.os

class Bundle() {
    private val map = linkedMapOf<String, Any?>()

    constructor(other: Bundle?) : this() {
        if (other != null) {
            map.putAll(other.map)
        }
    }

    fun isEmpty(): Boolean = map.isEmpty()
    fun size(): Int = map.size
    fun clear() = map.clear()
    fun containsKey(key: String): Boolean = map.containsKey(key)
    fun keySet(): Set<String> = map.keys
    fun remove(key: String) {
        map.remove(key)
    }

    fun get(key: String): Any? = map[key]
    fun putString(key: String, value: String?) {
        map[key] = value
    }
    fun getString(key: String): String? = map[key] as? String
    fun getString(key: String, defaultValue: String?): String? = (map[key] as? String) ?: defaultValue

    fun putInt(key: String, value: Int) {
        map[key] = value
    }
    fun getInt(key: String): Int = (map[key] as? Number)?.toInt() ?: 0
    fun getInt(key: String, defaultValue: Int): Int = (map[key] as? Number)?.toInt() ?: defaultValue

    fun putLong(key: String, value: Long) {
        map[key] = value
    }
    fun getLong(key: String): Long = (map[key] as? Number)?.toLong() ?: 0L
    fun getLong(key: String, defaultValue: Long): Long = (map[key] as? Number)?.toLong() ?: defaultValue

    fun putFloat(key: String, value: Float) {
        map[key] = value
    }
    fun getFloat(key: String): Float = (map[key] as? Number)?.toFloat() ?: 0f
    fun getFloat(key: String, defaultValue: Float): Float = (map[key] as? Number)?.toFloat() ?: defaultValue

    fun putDouble(key: String, value: Double) {
        map[key] = value
    }
    fun getDouble(key: String): Double = (map[key] as? Number)?.toDouble() ?: 0.0
    fun getDouble(key: String, defaultValue: Double): Double = (map[key] as? Number)?.toDouble() ?: defaultValue

    fun putBoolean(key: String, value: Boolean) {
        map[key] = value
    }
    fun getBoolean(key: String): Boolean = (map[key] as? Boolean) ?: false
    fun getBoolean(key: String, defaultValue: Boolean): Boolean = (map[key] as? Boolean) ?: defaultValue

    fun putAll(other: Bundle) {
        map.putAll(other.map)
    }

    companion object {
        @JvmField
        val EMPTY: Bundle = Bundle()
    }
}
