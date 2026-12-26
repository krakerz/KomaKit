package rie_zel.komakit.desktop.apk

import com.googlecode.d2j.dex.Dex2jar
import com.googlecode.d2j.dex.DexExceptionHandler
import com.googlecode.d2j.reader.MultiDexFileReader
import org.objectweb.asm.MethodVisitor
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import java.util.zip.ZipFile

/**
 * Converts APK classes*.dex to a cached JVM JAR keyed by APK sha256 + converter version.
 * Uses `de.femtopedia.dex2jar:dex-translator` (which preserves exact DEX try_item boundaries)
 * followed by generalized constructor/NEW repair and classpath-aware `COMPUTE_FRAMES` so the
 * resulting JAR passes strict JVM verification without `-Xverify:none`.
 */
class DexConverter(
    private val cacheDir: File,
    private val converterVersion: String = derivedVersion,
) {
    init {
        cacheDir.mkdirs()
    }

    fun cacheKey(apkSha256: String): String = "$apkSha256-$converterVersion"

    fun cachedJar(apkSha256: String): File = File(cacheDir, "${cacheKey(apkSha256)}.jar")

    /**
     * Returns (jarFile, cacheHit).
     */
    fun convert(apkFile: File, apkSha256: String = ApkParser.sha256File(apkFile)): Pair<File, Boolean> {
        val target = cachedJar(apkSha256)
        val errorsFile = File(cacheDir, "${cacheKey(apkSha256)}.errors.txt")
        if (target.isFile && target.length() > 0L) {
            if (errorsFile.isFile) logTranslationErrors(apkFile, errorsFile.readLines())
            return target to true
        }

        val rawJar = File(cacheDir, "${cacheKey(apkSha256)}.raw.jar.tmp")
        val staged = File(cacheDir, "${cacheKey(apkSha256)}.jar.tmp")
        rawJar.delete()
        staged.delete()

        try {
            var dexCount = 0
            ZipFile(apkFile).use { zip ->
                val entries = zip.entries()
                while (entries.hasMoreElements()) {
                    val entry = entries.nextElement()
                    if (DEX_ENTRY_REGEX.matches(entry.name)) {
                        dexCount++
                    }
                }
            }
            if (dexCount == 0) {
                throw ApkValidationException("No classes*.dex entries found in ${apkFile.name}")
            }

            val errors = ArrayList<String>()
            val reader = InitOwnerFixingReader(MultiDexFileReader.open(apkFile.readBytes()))
            Dex2jar.from(reader)
                .dontSanitizeNames(true)
                .reUseReg(false)
                .topoLogicalSort(false)
                .skipDebug(false)
                .optimizeSynchronized(false)
                .computeFrames(false)
                .withExceptionHandler(object : DexExceptionHandler {
                    override fun handleFileException(e: Exception) {
                        errors.add("file: ${e.message}")
                    }

                    override fun handleMethodTranslateException(
                        method: com.googlecode.d2j.Method,
                        methodNode: com.googlecode.d2j.node.DexMethodNode,
                        mv: MethodVisitor,
                        e: Exception,
                    ) {
                        errors.add("${method.owner}.${method.name}: ${e.message}")
                    }
                })
                .to(rawJar.toPath())

            if (!rawJar.isFile || rawJar.length() == 0L) {
                throw ApkValidationException("DEX conversion produced empty output for ${apkFile.name}")
            }

            R8ConstructorRepair.repairJar(rawJar, staged, reader.forwardInits)
            rawJar.delete()

            // Written before the jar appears, so a cached jar never lacks its errors.
            if (errors.isEmpty()) {
                errorsFile.delete()
            } else {
                errorsFile.writeText(errors.joinToString("\n") { it.replace('\n', ' ') })
                logTranslationErrors(apkFile, errors)
            }
            Files.move(staged.toPath(), target.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
            removeOtherVersions(apkSha256)
            return target to false
        } catch (e: Throwable) {
            rawJar.delete()
            staged.delete()
            errorsFile.delete()
            if (target.exists() && target.length() == 0L) target.delete()
            throw ApkValidationException("Failed to convert DEX for ${apkFile.name}: ${e.message}", e)
        }
    }

    private fun logTranslationErrors(apkFile: File, errors: List<String>) {
        System.err.println(
            "DexConverter: ${apkFile.name} had ${errors.size} translation warning(s). First: ${errors.firstOrNull()}",
        )
    }

    private fun removeOtherVersions(apkSha256: String) {
        val current = "${cacheKey(apkSha256)}."
        cacheDir.listFiles { f ->
            f.name.startsWith("$apkSha256-") &&
                !f.name.startsWith(current) &&
                (f.name.endsWith(".jar") || f.name.endsWith(".errors.txt"))
        }?.forEach { it.delete() }
    }

    internal companion object {
        private val DEX_ENTRY_REGEX = Regex("^classes\\d*\\.dex$")
        private const val FALLBACK_VERSION = "d2j-2.4.39-unhashed"

        /** Changes whenever the code that shapes the jar, or dex2jar, changes. */
        val derivedVersion: String by lazy {
            runCatching { hashConverter() }.getOrElse {
                System.err.println("DexConverter: cannot hash converter classes: $it")
                FALLBACK_VERSION
            }
        }

        private fun hashConverter(): String {
            val names = listOf(DexConverter::class.java, R8ConstructorRepair::class.java, InitOwnerFixingReader::class.java)
                .map { it.name.replace('.', '/') }

            // Nested and lambda classes are named `Outer$...` and can't all be reached by reflection.
            fun shapesOutput(path: String) =
                path.endsWith(".class") && names.any { path == "$it.class" || path.startsWith("$it$") }

            val source = codeSource(DexConverter::class.java)
            val classes = sortedMapOf<String, ByteArray>()
            if (source.isDirectory) {
                source.walk().filter { it.isFile }.forEach {
                    val path = it.relativeTo(source).invariantSeparatorsPath
                    if (shapesOutput(path)) classes[path] = it.readBytes()
                }
            } else {
                ZipFile(source).use { zip ->
                    zip.entries().asSequence().filter { shapesOutput(it.name) }.forEach { entry ->
                        classes[entry.name] = zip.getInputStream(entry).use { it.readBytes() }
                    }
                }
            }
            check(names.all { "$it.class" in classes }) { "converter classes not found in $source" }

            val digest = MessageDigest.getInstance("SHA-256")
            val dex2jar = Dex2jar::class.java.`package`?.implementationVersion
                ?: codeSource(Dex2jar::class.java).name
            digest.update(dex2jar.toByteArray())
            classes.forEach { (path, bytes) ->
                digest.update(path.toByteArray())
                digest.update(bytes)
            }
            return "d2j-" + digest.digest().take(8).joinToString("") { "%02x".format(it) }
        }

        private fun codeSource(type: Class<*>): File = File(type.protectionDomain.codeSource.location.toURI())
    }
}
