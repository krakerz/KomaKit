package rie_zel.komakit.desktop.apk

import com.googlecode.d2j.dex.Dex2jar
import com.googlecode.d2j.dex.DexExceptionHandler
import org.objectweb.asm.MethodVisitor
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.zip.ZipFile

/**
 * Converts APK classes*.dex to a cached JVM JAR keyed by APK sha256 + converter version.
 * Uses `de.femtopedia.dex2jar:dex-translator` (which preserves exact DEX try_item boundaries)
 * followed by generalized constructor/NEW repair and classpath-aware `COMPUTE_FRAMES` so the
 * resulting JAR passes strict JVM verification without `-Xverify:none`.
 */
class DexConverter(
    private val cacheDir: File,
    private val converterVersion: String = "d2j-2.4.39-v10",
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
        if (target.isFile && target.length() > 0L) {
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
            Dex2jar.from(apkFile)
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

            if (errors.isNotEmpty()) {
                System.err.println(
                    "DexConverter: ${apkFile.name} had ${errors.size} translation warning(s). First: ${errors.first()}",
                )
            }

            if (!rawJar.isFile || rawJar.length() == 0L) {
                throw ApkValidationException("DEX conversion produced empty output for ${apkFile.name}")
            }

            R8ConstructorRepair.repairJar(rawJar, staged)
            rawJar.delete()

            Files.move(staged.toPath(), target.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
            return target to false
        } catch (e: Throwable) {
            rawJar.delete()
            staged.delete()
            if (target.exists() && target.length() == 0L) target.delete()
            throw ApkValidationException("Failed to convert DEX for ${apkFile.name}: ${e.message}", e)
        }
    }

    private companion object {
        val DEX_ENTRY_REGEX = Regex("^classes\\d*\\.dex$")
    }
}
