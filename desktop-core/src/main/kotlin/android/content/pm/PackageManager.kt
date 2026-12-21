@file:Suppress("unused")

package android.content.pm

import android.os.Bundle

open class ApplicationInfo {
    @JvmField var packageName: String = ""

    @JvmField var sourceDir: String? = null

    @JvmField var publicSourceDir: String? = null

    @JvmField var nativeLibraryDir: String? = null

    @JvmField var dataDir: String? = null

    @JvmField var metaData: Bundle = Bundle()

    @JvmField var flags: Int = 0
}

open class PackageInfo {
    @JvmField var packageName: String = ""

    @JvmField var versionName: String? = null

    @JvmField var versionCode: Int = 0

    @JvmField var longVersionCode: Long = 0L

    @JvmField var applicationInfo: ApplicationInfo? = null
}

open class PackageManager(
    private val uidPackages: Map<Int, Array<String>> = mapOf(10000 to arrayOf("rie_zel.komakit")),
) {
    open fun getPackagesForUid(uid: Int): Array<String>? = uidPackages[uid]

    open fun getPackageInfo(packageName: String, flags: Int): PackageInfo =
        throw NameNotFoundException(packageName)

    open fun getApplicationInfo(packageName: String, flags: Int): ApplicationInfo =
        throw NameNotFoundException(packageName)

    open fun getApplicationLabel(info: ApplicationInfo): CharSequence = info.packageName

    class NameNotFoundException(message: String? = null) : Exception(message)

    companion object {
        const val GET_META_DATA = 0x00000080
        const val GET_CONFIGURATIONS = 0x00004000
        const val GET_SIGNATURES = 0x00000040
        const val GET_SIGNING_CERTIFICATES = 0x08000000
        const val PERMISSION_GRANTED = 0
        const val PERMISSION_DENIED = -1
    }
}
