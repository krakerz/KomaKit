package rie_zel.komakit.desktop.extension

import java.net.URL
import java.net.URLClassLoader

/**
 * Child-first URLClassLoader that loads classes from the converted APK JAR before the parent,
 * except for shared host ABI / JDK / compat prefixes.
 */
class ChildFirstUrlClassLoader(
    urls: Array<URL>,
    parent: ClassLoader,
    private val parentFirstPrefixes: List<String> = DEFAULT_PARENT_FIRST_PREFIXES,
) : URLClassLoader(urls, parent) {

    override fun loadClass(name: String, resolve: Boolean): Class<*> {
        synchronized(getClassLoadingLock(name)) {
            val loaded = findLoadedClass(name)
            if (loaded != null) {
                if (resolve) resolveClass(loaded)
                return loaded
            }

            if (parentFirstPrefixes.any { name.startsWith(it) }) {
                return super.loadClass(name, resolve)
            }

            return try {
                findClass(name).also { if (resolve) resolveClass(it) }
            } catch (_: ClassNotFoundException) {
                super.loadClass(name, resolve)
            }
        }
    }

    companion object {
        val DEFAULT_PARENT_FIRST_PREFIXES = listOf(
            "java.",
            "javax.",
            "jdk.",
            "sun.",
            "kotlin.",
            "kotlinx.",
            "android.",
            "androidx.",
            "eu.kanade.tachiyomi.source.",
            "eu.kanade.tachiyomi.network.",
            "eu.kanade.tachiyomi.util.",
            "okhttp3.",
            "okio.",
            "org.jsoup.",
            "rx.",
            "uy.kohesive.injekt.",
            "logcat.",
            "tachiyomi.core.common.",
            "app.cash.quickjs.",
            "tachiyomi.decoder.",
            "ca.mpreg.",
        )

        val PLUGIN_PARENT_FIRST_PREFIXES = listOf(
            "java.",
            "javax.",
            "jdk.",
            "sun.",
            "kotlin.",
            "kotlinx.",
            "android.",
            "androidx.",
            "okhttp3.",
            "okio.",
        )
    }
}
