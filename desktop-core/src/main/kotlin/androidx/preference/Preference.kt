@file:Suppress("unused")

package androidx.preference

import android.content.Context
import android.content.SharedPreferences

abstract class PreferenceDataStore {
    open fun putString(key: String, value: String?) {}
    open fun putStringSet(key: String, values: Set<String>?) {}
    open fun putInt(key: String, value: Int) {}
    open fun putLong(key: String, value: Long) {}
    open fun putFloat(key: String, value: Float) {}
    open fun putBoolean(key: String, value: Boolean) {}
    open fun getString(key: String, defValue: String?): String? = defValue
    open fun getStringSet(key: String, defValues: Set<String>?): Set<String>? = defValues
    open fun getInt(key: String, defValue: Int): Int = defValue
    open fun getLong(key: String, defValue: Long): Long = defValue
    open fun getFloat(key: String, defValue: Float): Float = defValue
    open fun getBoolean(key: String, defValue: Boolean): Boolean = defValue
}

open class Preference(val context: Context) {
    var key: String = ""
    var title: CharSequence? = null
    var summary: CharSequence? = null
    var isEnabled: Boolean = true
    var isVisible: Boolean = true
    var isPersistent: Boolean = true
    var defaultValue: Any? = null
    var onPreferenceChangeListener: OnPreferenceChangeListener? = null
    var onPreferenceClickListener: OnPreferenceClickListener? = null
    var sharedPreferences: SharedPreferences? = null

    fun getPersistedString(defaultReturnValue: String?): String? =
        if (isPersistent && sharedPreferences != null) sharedPreferences!!.getString(key, defaultReturnValue) else defaultReturnValue

    fun persistString(value: String?): Boolean {
        val sp = sharedPreferences ?: return false
        sp.edit().putString(key, value).apply()
        return true
    }

    fun getPersistedBoolean(defaultReturnValue: Boolean): Boolean =
        if (isPersistent && sharedPreferences != null) sharedPreferences!!.getBoolean(key, defaultReturnValue) else defaultReturnValue

    fun persistBoolean(value: Boolean): Boolean {
        val sp = sharedPreferences ?: return false
        sp.edit().putBoolean(key, value).apply()
        return true
    }

    fun getPersistedStringSet(defaultReturnValue: Set<String>?): Set<String>? =
        if (isPersistent && sharedPreferences != null) sharedPreferences!!.getStringSet(key, defaultReturnValue) else defaultReturnValue

    fun persistStringSet(values: Set<String>?): Boolean {
        val sp = sharedPreferences ?: return false
        sp.edit().putStringSet(key, values).apply()
        return true
    }

    fun callChangeListener(newValue: Any?): Boolean =
        onPreferenceChangeListener?.onPreferenceChange(this, newValue) ?: true

    fun interface OnPreferenceChangeListener {
        fun onPreferenceChange(preference: Preference, newValue: Any?): Boolean
    }

    fun interface OnPreferenceClickListener {
        fun onPreferenceClick(preference: Preference): Boolean
    }
}

open class PreferenceGroup(context: Context) : Preference(context) {
    private val children = mutableListOf<Preference>()
    val preferenceCount: Int get() = children.size
    fun getPreference(index: Int): Preference = children[index]
    fun addPreference(preference: Preference): Boolean {
        preference.sharedPreferences = preference.sharedPreferences ?: sharedPreferences
        return children.add(preference)
    }
    fun removePreference(preference: Preference): Boolean = children.remove(preference)
    fun removeAll() = children.clear()
    fun findPreference(key: CharSequence): Preference? {
        val k = key.toString()
        for (c in children) {
            if (c.key == k) return c
            if (c is PreferenceGroup) c.findPreference(key)?.let { return it }
        }
        return null
    }
}

open class PreferenceCategory(context: Context) : PreferenceGroup(context)
open class PreferenceScreen(context: Context) : PreferenceGroup(context)

open class DialogPreference(context: Context) : Preference(context) {
    var dialogTitle: CharSequence? = null
    var dialogMessage: CharSequence? = null
    var positiveButtonText: CharSequence? = null
    var negativeButtonText: CharSequence? = null
}

open class EditTextPreference(context: Context) : DialogPreference(context) {
    var text: String? = null
        set(value) {
            field = value
            persistString(value)
        }
    var summaryProvider: Any? = null
    private var onBindEditTextListener: OnBindEditTextListener? = null

    fun setOnBindEditTextListener(listener: OnBindEditTextListener?) {
        onBindEditTextListener = listener
    }

    fun getOnBindEditTextListener(): OnBindEditTextListener? = onBindEditTextListener

    fun interface OnBindEditTextListener {
        fun onBindEditText(editText: Any)
    }
}

open class ListPreference(context: Context) : DialogPreference(context) {
    var entries: Array<out CharSequence>? = null
    var entryValues: Array<out CharSequence>? = null
    var value: String? = null
        set(v) {
            field = v
            persistString(v)
        }
    val entry: CharSequence?
        get() {
            val idx = entryValues?.indexOfFirst { it.toString() == value } ?: -1
            return if (idx >= 0) entries?.getOrNull(idx) else null
        }

    open fun findIndexOfValue(value: String?): Int {
        val values = entryValues ?: return -1
        if (value == null) return -1
        for (i in values.indices.reversed()) {
            if (values[i].toString() == value) return i
        }
        return -1
    }
}

open class MultiSelectListPreference(context: Context) : DialogPreference(context) {
    var entries: Array<out CharSequence>? = null
    var entryValues: Array<out CharSequence>? = null
    var values: Set<String> = emptySet()
        set(v) {
            field = v
            persistStringSet(v)
        }
}

open class TwoStatePreference(context: Context) : Preference(context) {
    var isChecked: Boolean = false
        set(value) {
            field = value
            persistBoolean(value)
        }
    var summaryOn: CharSequence? = null
    var summaryOff: CharSequence? = null
}

open class SwitchPreferenceCompat(context: Context) : TwoStatePreference(context)
open class CheckBoxPreference(context: Context) : TwoStatePreference(context)

object PreferenceManager {
    @JvmStatic
    fun getDefaultSharedPreferences(context: Context): SharedPreferences =
        context.getSharedPreferences("${context.getPackageName()}_preferences", Context.MODE_PRIVATE)
}
