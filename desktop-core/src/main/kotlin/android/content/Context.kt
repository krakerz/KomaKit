@file:Suppress("unused")

package android.content

import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.content.res.Resources
import android.net.Uri
import android.os.Bundle
import android.os.Looper
import rie_zel.komakit.desktop.compat.compatUnsupported
import java.io.File
import java.util.concurrent.ConcurrentHashMap

class ComponentName(val packageName: String, val className: String) {
    fun flattenToString(): String = "$packageName/$className"
    override fun toString(): String = "ComponentName{$packageName/$className}"
}

open class Intent @JvmOverloads constructor(
    var action: String? = null,
    var data: Uri? = null,
) {
    var component: ComponentName? = null
    private val extras = Bundle()

    constructor(other: Intent) : this(other.action, other.data) {
        component = other.component
        extras.putAll(other.extras)
    }

    fun getExtras(): Bundle = extras
    fun setPackage(pkg: String?): Intent = this
    fun addFlags(flags: Int): Intent = this
    fun putExtra(name: String, value: String?): Intent = apply { extras.putString(name, value) }
    fun putExtra(name: String, value: Int): Intent = apply { extras.putInt(name, value) }
    fun putExtra(name: String, value: Long): Intent = apply { extras.putLong(name, value) }
    fun putExtra(name: String, value: Boolean): Intent = apply { extras.putBoolean(name, value) }
    fun getStringExtra(name: String): String? = extras.getString(name)
    fun getIntExtra(name: String, defaultValue: Int): Int = extras.getInt(name, defaultValue)
    fun getLongExtra(name: String, defaultValue: Long): Long = extras.getLong(name, defaultValue)
    fun getBooleanExtra(name: String, defaultValue: Boolean): Boolean = extras.getBoolean(name, defaultValue)

    companion object {
        const val ACTION_VIEW = "android.intent.action.VIEW"
        const val FLAG_ACTIVITY_NEW_TASK = 0x10000000
    }
}

abstract class Context {
    abstract fun getApplicationContext(): Context
    abstract fun getPackageName(): String
    abstract fun getFilesDir(): File
    abstract fun getCacheDir(): File
    abstract fun getSharedPreferences(name: String, mode: Int): SharedPreferences
    abstract fun getPackageManager(): PackageManager
    abstract fun getResources(): Resources
    abstract fun getClassLoader(): ClassLoader
    abstract fun getMainLooper(): Looper
    abstract fun getApplicationInfo(): ApplicationInfo

    open fun getExternalFilesDir(type: String?): File? = File(getFilesDir(), type ?: "external").also { it.mkdirs() }
    open fun getExternalCacheDir(): File? = File(getCacheDir(), "external").also { it.mkdirs() }
    open fun getCodeCacheDir(): File = File(getCacheDir(), "code_cache").also { it.mkdirs() }
    open fun getDir(name: String, mode: Int): File = File(getFilesDir(), "app_$name").also { it.mkdirs() }
    open fun getDatabasePath(name: String): File = File(getFilesDir(), "databases/$name").also { it.parentFile?.mkdirs() }
    open fun getString(resId: Int): String {
        compatUnsupported("Context", "getString($resId)")
    }
    open fun getSystemService(name: String): Any? = null
    open fun <T> getSystemService(serviceClass: Class<T>): T? = null
    open fun startActivity(intent: Intent) {
        compatUnsupported("Context", "startActivity($intent)")
    }

    companion object {
        const val MODE_PRIVATE = 0
    }
}

open class ContextWrapper(private var base: Context?) : Context() {
    open fun attachBaseContext(base: Context) {
        this.base = base
    }

    protected fun baseContext(): Context = base ?: throw IllegalStateException("Context not attached")

    override fun getApplicationContext(): Context = baseContext().getApplicationContext()
    override fun getPackageName(): String = baseContext().getPackageName()
    override fun getFilesDir(): File = baseContext().getFilesDir()
    override fun getCacheDir(): File = baseContext().getCacheDir()
    override fun getSharedPreferences(name: String, mode: Int): SharedPreferences = baseContext().getSharedPreferences(name, mode)
    override fun getPackageManager(): PackageManager = baseContext().getPackageManager()
    override fun getResources(): Resources = baseContext().getResources()
    override fun getClassLoader(): ClassLoader = baseContext().getClassLoader()
    override fun getMainLooper(): Looper = baseContext().getMainLooper()
    override fun getApplicationInfo(): ApplicationInfo = baseContext().getApplicationInfo()
    override fun getCodeCacheDir(): File = baseContext().getCodeCacheDir()
    override fun getSystemService(name: String): Any? = baseContext().getSystemService(name)
    override fun <T> getSystemService(serviceClass: Class<T>): T? = baseContext().getSystemService(serviceClass)
}

open class DesktopContext(
    private val pkgName: String = "rie_zel.komakit",
    private val baseDir: File,
    private val customClassLoader: ClassLoader = DesktopContext::class.java.classLoader,
    private val pkgManager: PackageManager = PackageManager(),
) : Context() {
    private val filesDir = File(baseDir, "files").apply { mkdirs() }
    private val cacheDir = File(baseDir, "cache").apply { mkdirs() }
    private val prefsDir = File(baseDir, "shared_prefs").apply { mkdirs() }
    private val prefsCache = ConcurrentHashMap<String, DesktopSharedPreferences>()
    private val resources = Resources()
    private val appInfo = ApplicationInfo().apply {
        packageName = pkgName
        sourceDir = baseDir.absolutePath
        publicSourceDir = baseDir.absolutePath
    }

    override fun getApplicationContext(): Context = this
    override fun getPackageName(): String = pkgName
    override fun getFilesDir(): File = filesDir
    override fun getCacheDir(): File = cacheDir
    override fun getPackageManager(): PackageManager = pkgManager
    override fun getResources(): Resources = resources
    override fun getClassLoader(): ClassLoader = customClassLoader
    override fun getMainLooper(): Looper = Looper.getMainLooper()
    override fun getApplicationInfo(): ApplicationInfo = appInfo

    override fun getSharedPreferences(name: String, mode: Int): SharedPreferences =
        prefsCache.computeIfAbsent(name) {
            DesktopSharedPreferences(File(prefsDir, "$name.properties"))
        }
}
