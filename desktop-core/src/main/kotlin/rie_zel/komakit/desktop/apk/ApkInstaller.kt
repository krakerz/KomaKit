package rie_zel.komakit.desktop.apk

import com.android.apksig.ApkVerifier
import kotlinx.serialization.Serializable
import net.dongliu.apk.parser.ApkFile
import org.w3c.dom.Element
import java.io.File
import java.security.MessageDigest
import java.util.Properties
import java.util.zip.ZipFile
import javax.xml.parsers.DocumentBuilderFactory

@Serializable
data class ApkMetadata(
    val packageName: String,
    val label: String,
    val versionName: String,
    val versionCode: Long,
    val sha256: String,
    val signerSha256: List<String>,
    val reqFeatures: List<String>,
    val metaData: Map<String, String>,
    val services: List<ServiceMetadata>,
)

@Serializable
data class ServiceMetadata(
    val name: String,
    val exported: Boolean,
    val intentActions: List<String>,
    val metaData: Map<String, String>,
)

class ApkValidationException(message: String, cause: Throwable? = null) : RuntimeException(message, cause)

/**
 * Parses and validates Android APKs (extensions and plugins) using pure JVM tools.
 */
object ApkParser {
    private const val ANDROID_NS = "http://schemas.android.com/apk/res/android"

    fun sha256Hex(bytes: ByteArray): String =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

    fun sha256File(file: File): String {
        val md = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buf = ByteArray(8192)
            while (true) {
                val n = input.read(buf)
                if (n <= 0) break
                md.update(buf, 0, n)
            }
        }
        return md.digest().joinToString("") { "%02x".format(it) }
    }

    fun parse(apkFile: File): ApkMetadata {
        if (!apkFile.isFile) throw ApkValidationException("APK file not found: ${apkFile.absolutePath}")
        val sha256 = sha256File(apkFile)

        return try {
            ApkFile(apkFile).use { apk ->
                val meta = apk.apkMeta
                val pkgName = meta.packageName
                    ?: throw ApkValidationException("Missing package name in ${apkFile.name}")
                val versionName = meta.versionName.orEmpty()
                val versionCode = meta.versionCode ?: 0L
                val label = meta.label ?: pkgName

                val certs = verifySignerSha256(apkFile).ifEmpty {
                    runCatching { apk.apkSingers }.getOrNull().orEmpty()
                        .flatMap { it.certificateMetas }
                        .map { sha256Hex(it.data) }
                        .distinct()
                }

                val xml = apk.manifestXml
                val manifestInfo = parseManifestXml(xml, pkgName)

                ApkMetadata(
                    packageName = pkgName,
                    label = label,
                    versionName = versionName,
                    versionCode = versionCode,
                    sha256 = sha256,
                    signerSha256 = certs,
                    reqFeatures = manifestInfo.reqFeatures,
                    metaData = manifestInfo.metaData,
                    services = manifestInfo.services,
                )
            }
        } catch (e: ApkValidationException) {
            throw e
        } catch (e: Exception) {
            throw ApkValidationException("Failed to parse APK ${apkFile.name}: ${e.message}", e)
        }
    }

    private fun verifySignerSha256(apkFile: File): List<String> = try {
        val result = ApkVerifier.Builder(apkFile)
            .setMinCheckedPlatformVersion(28)
            .build()
            .verify()
        if (!result.isVerified) {
            System.err.println("[apksig] ${apkFile.name} not verified: ${result.errors.joinToString { it.toString() }}")
            emptyList()
        } else {
            result.signerCertificates.map { sha256Hex(it.encoded) }.distinct()
        }
    } catch (t: Throwable) {
        System.err.println("[apksig] ${apkFile.name} error: ${t::class.java.simpleName}: ${t.message}")
        emptyList()
    }

    private data class ManifestInfo(
        val reqFeatures: List<String>,
        val metaData: Map<String, String>,
        val services: List<ServiceMetadata>,
    )

    private fun parseManifestXml(xml: String, packageName: String): ManifestInfo {
        val factory = DocumentBuilderFactory.newInstance().apply {
            isNamespaceAware = true
        }
        val doc = factory.newDocumentBuilder().parse(xml.byteInputStream(Charsets.UTF_8))
        val root = doc.documentElement

        val features = mutableListOf<String>()
        val featureNodes = root.getElementsByTagName("uses-feature")
        for (i in 0 until featureNodes.length) {
            val el = featureNodes.item(i) as? Element ?: continue
            el.androidAttr("name")?.let { features.add(it) }
        }

        val appMeta = linkedMapOf<String, String>()
        val services = mutableListOf<ServiceMetadata>()

        val appNode = root.getElementsByTagName("application").item(0) as? Element
        if (appNode != null) {
            val children = appNode.childNodes
            for (i in 0 until children.length) {
                val el = children.item(i) as? Element ?: continue
                when (el.tagName) {
                    "meta-data" -> {
                        val name = el.androidAttr("name") ?: continue
                        val value = el.androidAttr("value") ?: el.androidAttr("resource") ?: ""
                        appMeta[name] = value
                    }
                    "service" -> {
                        val rawName = el.androidAttr("name") ?: continue
                        val fullName = if (rawName.startsWith(".")) packageName + rawName else rawName
                        val exported = el.androidAttr("exported")?.toBoolean() ?: false
                        val actions = mutableListOf<String>()
                        val svcMeta = linkedMapOf<String, String>()
                        val sChildren = el.childNodes
                        for (j in 0 until sChildren.length) {
                            val sel = sChildren.item(j) as? Element ?: continue
                            when (sel.tagName) {
                                "meta-data" -> {
                                    val k = sel.androidAttr("name") ?: continue
                                    val v = sel.androidAttr("value") ?: sel.androidAttr("resource") ?: ""
                                    svcMeta[k] = v
                                }
                                "intent-filter" -> {
                                    val actionNodes = sel.getElementsByTagName("action")
                                    for (k in 0 until actionNodes.length) {
                                        val ael = actionNodes.item(k) as? Element ?: continue
                                        ael.androidAttr("name")?.let { actions.add(it) }
                                    }
                                }
                            }
                        }
                        services.add(ServiceMetadata(fullName, exported, actions, svcMeta))
                    }
                }
            }
        }

        return ManifestInfo(features, appMeta, services)
    }

    private fun Element.androidAttr(name: String): String? =
        getAttributeNS(ANDROID_NS, name).takeIf { it.isNotEmpty() }
            ?: getAttribute("android:$name").takeIf { it.isNotEmpty() }
            ?: getAttribute(name).takeIf { it.isNotEmpty() }
}

/**
 * Installs APKs into a desktop store directory, enforcing signature, downgrade, and signer-change checks.
 */
class ApkInstaller(private val storeDir: File) {
    private val apksDir = File(storeDir, "apks").apply { mkdirs() }
    private val metaDir = File(storeDir, "meta").apply { mkdirs() }

    fun install(apkFile: File): ApkMetadata {
        val meta = ApkParser.parse(apkFile)
        if (meta.signerSha256.isEmpty()) {
            throw ApkValidationException("APK is unsigned: ${meta.packageName}")
        }

        val existing = getInstalled(meta.packageName)
        if (existing != null) {
            if (meta.versionCode < existing.versionCode) {
                throw ApkValidationException(
                    "Downgrade not allowed for ${meta.packageName}: installed ${existing.versionCode} > new ${meta.versionCode}",
                )
            }
            if (!meta.signerSha256.containsAll(existing.signerSha256)) {
                throw ApkValidationException(
                    "Signer mismatch for ${meta.packageName}: existing=${existing.signerSha256}, new=${meta.signerSha256}",
                )
            }
        }

        val target = File(apksDir, "${meta.packageName}.apk")
        val staged = File(apksDir, "${meta.packageName}.apk.part")
        try {
            apkFile.copyTo(staged, overwrite = true)
            if (!staged.renameTo(target)) {
                staged.copyTo(target, overwrite = true)
                staged.delete()
            }
            saveMetadata(meta)
            return meta
        } finally {
            if (staged.exists()) staged.delete()
        }
    }

    fun getInstalledApkFile(packageName: String): File? =
        File(apksDir, "$packageName.apk").takeIf { it.isFile }

    fun uninstall(packageName: String): Boolean {
        val apkDeleted = File(apksDir, "$packageName.apk").delete()
        val metaDeleted = File(metaDir, "$packageName.properties").delete()
        return apkDeleted || metaDeleted
    }

    fun getInstalled(packageName: String): ApkMetadata? {
        val f = File(metaDir, "$packageName.properties")
        if (!f.isFile) return null
        val props = Properties()
        f.inputStream().use { props.load(it) }
        val apkFile = File(apksDir, "$packageName.apk")
        if (!apkFile.isFile) return null
        return ApkParser.parse(apkFile)
    }

    fun listInstalled(): List<ApkMetadata> =
        apksDir.listFiles { f -> f.isFile && f.extension == "apk" }
            ?.sortedBy { it.name }
            ?.mapNotNull { runCatching { ApkParser.parse(it) }.getOrNull() }
            .orEmpty()

    fun hasDex(apkFile: File): Boolean = runCatching {
        ZipFile(apkFile).use { zip ->
            zip.entries().asSequence().any { it.name.endsWith(".dex") }
        }
    }.getOrDefault(false)

    private fun saveMetadata(meta: ApkMetadata) {
        val f = File(metaDir, "${meta.packageName}.properties")
        val props = Properties().apply {
            setProperty("packageName", meta.packageName)
            setProperty("versionName", meta.versionName)
            setProperty("versionCode", meta.versionCode.toString())
            setProperty("sha256", meta.sha256)
            setProperty("signerSha256", meta.signerSha256.joinToString(","))
        }
        f.outputStream().use { props.store(it, "KomaKit Desktop APK metadata") }
    }
}
