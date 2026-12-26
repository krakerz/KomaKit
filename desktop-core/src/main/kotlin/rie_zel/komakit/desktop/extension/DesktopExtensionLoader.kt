package rie_zel.komakit.desktop.extension

import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.SourceFactory
import rie_zel.komakit.desktop.apk.ApkMetadata
import rie_zel.komakit.desktop.apk.ApkParser
import rie_zel.komakit.desktop.apk.ApkValidationException
import rie_zel.komakit.desktop.apk.DexConverter
import java.io.Closeable
import java.io.File
import java.net.URLClassLoader

data class LoadedExtension(
    val metadata: ApkMetadata,
    val name: String,
    val libVersion: Double,
    val isNsfw: Boolean,
    val sources: List<Source>,
    val classLoader: ClassLoader,
    val dexCacheHit: Boolean,
    val loadTimeMs: Long,
) {
    /** Releases the handles on the jar and APK; already loaded classes keep working. */
    fun close() {
        runCatching { (classLoader as? Closeable)?.close() }
    }
}

/**
 * Loads Mihon/Tachiyomi extension APKs on desktop using the same rules as ExtensionLoader.kt.
 */
class DesktopExtensionLoader(
    private val dexConverter: DexConverter,
    private val allowNsfw: Boolean = true,
) {
    fun load(apkFile: File, parentClassLoader: ClassLoader = javaClass.classLoader): LoadedExtension {
        val startMs = System.currentTimeMillis()
        val meta = ApkParser.parse(apkFile)

        if (!meta.reqFeatures.contains(EXTENSION_FEATURE)) {
            throw ApkValidationException("APK ${meta.packageName} does not declare feature $EXTENSION_FEATURE")
        }
        if (meta.versionName.isBlank()) {
            throw ApkValidationException("Missing versionName for extension ${meta.packageName}")
        }

        val libVersion = meta.metaData[METADATA_EXTENSION_LIB]
            ?.toDoubleOrNull()
            ?.takeUnless { it == 0.0 }
            ?: meta.versionName.substringBeforeLast('.').toDoubleOrNull()

        if (libVersion == null || libVersion !in SUPPORTED_LIB_VERSIONS) {
            throw ApkValidationException(
                "Unsupported lib version $libVersion for ${meta.packageName}; supported: $SUPPORTED_LIB_VERSIONS",
            )
        }

        if (meta.signerSha256.isEmpty()) {
            throw ApkValidationException("Extension ${meta.packageName} is not signed")
        }

        val isNsfw = isNsfw(meta.metaData)
        if (!allowNsfw && isNsfw) {
            throw ApkValidationException("NSFW extension ${meta.packageName} is not allowed")
        }

        val extName = meta.metaData[METADATA_NAME]
            ?: meta.label.substringAfter("Tachiyomi: ")

        val (jarFile, cacheHit) = dexConverter.convert(apkFile, meta.sha256)
        val classLoader = ChildFirstUrlClassLoader(
            urls = arrayOf(jarFile.toURI().toURL(), apkFile.toURI().toURL()),
            parent = parentClassLoader,
        )

        val sources = instantiateSources(classLoader, meta.metaData[METADATA_SOURCE_CLASS], meta.packageName)

        return LoadedExtension(
            metadata = meta,
            name = extName,
            libVersion = libVersion,
            isNsfw = isNsfw,
            sources = sources,
            classLoader = classLoader,
            dexCacheHit = cacheHit,
            loadTimeMs = System.currentTimeMillis() - startMs,
        )
    }

    companion object {
        const val EXTENSION_FEATURE = "tachiyomi.extension"
        const val METADATA_SOURCE_CLASS = "tachiyomi.extension.class"
        const val METADATA_SOURCE_FACTORY = "tachiyomi.extension.factory"
        const val METADATA_NSFW = "tachiyomi.extension.nsfw"
        const val METADATA_NAME = "tachiyomix.name"
        const val METADATA_EXTENSION_LIB = "tachiyomix.extensionLib"
        const val METADATA_CONTENT_WARNING = "tachiyomix.contentWarning"

        val SUPPORTED_LIB_VERSIONS = setOf(1.4, 1.6)

        /** The R18 rule, usable on manifest metadata without loading the extension. */
        fun isNsfw(metaData: Map<String, String>): Boolean =
            (metaData[METADATA_CONTENT_WARNING]?.toIntOrNull() ?: 0) > 0 ||
                metaData[METADATA_NSFW]?.toIntOrNull() == 1

        /** Instantiates the manifest's source classes, closing [classLoader] if that fails. */
        internal fun instantiateSources(
            classLoader: URLClassLoader,
            rawClasses: String?,
            packageName: String,
        ): List<Source> {
            var succeeded = false
            try {
                if (rawClasses == null) {
                    throw ApkValidationException("Missing $METADATA_SOURCE_CLASS for $packageName")
                }
                val sources = rawClasses.split(";")
                    .map { it.trim() }
                    .filter { it.isNotEmpty() }
                    .map { cls -> if (cls.startsWith(".")) packageName + cls else cls }
                    .flatMap { className ->
                        val cls = Class.forName(className, false, classLoader)
                        when (val instance = cls.getDeclaredConstructor().newInstance()) {
                            is Source -> listOf(instance)
                            is SourceFactory -> instance.createSources()
                            else -> throw ApkValidationException("Unknown source class type: ${instance.javaClass.name}")
                        }
                    }
                succeeded = true
                return sources
            } finally {
                if (!succeeded) classLoader.close()
            }
        }
    }
}
