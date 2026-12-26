package rie_zel.komakit.desktop

import android.content.DesktopContext
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.source.CatalogueSource
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.online.HttpSource
import kotlinx.coroutines.runBlocking
import rie_zel.komakit.desktop.apk.ApkInstaller
import rie_zel.komakit.desktop.apk.DexConverter
import rie_zel.komakit.desktop.extension.DesktopExtensionLoader
import rie_zel.komakit.desktop.plugin.DesktopPluginLoader
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.addSingleton
import java.io.File

private fun defaultHomeDir(): File =
    File(System.getProperty("user.home"), ".komakit-desktop").apply { mkdirs() }

fun main(args: Array<String>) {
    // Before any AWT class loads: with a display that can't be reached, measuring text would throw an AWTError.
    System.setProperty("java.awt.headless", "true")
    if (args.isEmpty()) {
        printUsage()
        return
    }
    if (args[0] == "sidecar") {
        SidecarServer.run()
        return
    }

    val home = defaultHomeDir()
    val installer = ApkInstaller(home)
    val dexConverter = DexConverter(File(home, "dex-cache"))
    val hostContext = DesktopContext(baseDir = File(home, "host"))
    val networkHelper = NetworkHelper(hostContext)
    Injekt.addSingleton<android.app.Application>(android.app.Application().apply { attachForDesktop(hostContext) })
    Injekt.addSingleton<exh.pref.DelegateSourcePreferences>(exh.pref.DelegateSourcePreferences())
    Injekt.addSingleton<rie_zel.komakit.desktop.network.SharedCookieStore>(networkHelper.cookieStore)
    Injekt.addSingleton<NetworkHelper>(networkHelper)
    Injekt.addSingleton<kotlinx.serialization.json.Json>(
        kotlinx.serialization.json.Json {
            ignoreUnknownKeys = true
            explicitNulls = false
        },
    )

    val extLoader = DesktopExtensionLoader(dexConverter, allowNsfw = true)
    val pluginLoader = DesktopPluginLoader(dexConverter, File(home, "plugins"))

    runBlocking {
        when (args[0]) {
            "install" -> {
                val apk = File(args.getOrNull(1) ?: error("Usage: install <apk>"))
                val meta = installer.install(apk)
                println("Installed ${meta.packageName} ${meta.versionName} (${meta.versionCode}) sha256=${meta.sha256.take(12)}")
            }
            "list" -> {
                val items = installer.listInstalled()
                if (items.isEmpty()) {
                    println("No APKs installed.")
                } else {
                    items.forEach { println("${it.packageName}\t${it.versionName}\t(${it.versionCode})\t${it.label}") }
                }
            }
            "load-ext" -> {
                val apk = File(args.getOrNull(1) ?: error("Usage: load-ext <apk>"))
                val loaded = extLoader.load(apk)
                println("Loaded ${loaded.name} (${loaded.metadata.packageName}) lib=${loaded.libVersion} sources=${loaded.sources.size} cacheHit=${loaded.dexCacheHit} time=${loaded.loadTimeMs}ms")
                loaded.sources.forEach { println("  - ${it.id}: ${it.name} [${it.lang}]") }
            }
            "popular" -> {
                val apkOrPkg = args.getOrNull(1) ?: error("Usage: popular <apk-or-pkg>")
                val apk = resolveApk(installer, apkOrPkg)
                val loaded = extLoader.load(apk)
                val src = loaded.sources.filterIsInstance<CatalogueSource>().firstOrNull()
                    ?: error("No CatalogueSource in ${apk.name}")
                val page = src.getPopularManga(1)
                println("${src.name}: ${page.mangas.size} popular items (hasNext=${page.hasNextPage})")
                page.mangas.take(10).forEach { println("  - ${it.title} | ${it.url}") }
            }
            "search" -> {
                val apkOrPkg = args.getOrNull(1) ?: error("Usage: search <apk-or-pkg> <query>")
                val query = args.drop(2).joinToString(" ").ifBlank { error("Query required") }
                val apk = resolveApk(installer, apkOrPkg)
                val loaded = extLoader.load(apk)
                val src = loaded.sources.filterIsInstance<CatalogueSource>().firstOrNull()
                    ?: error("No CatalogueSource in ${apk.name}")
                val page = src.getSearchManga(1, query, FilterList())
                println("${src.name} search '$query': ${page.mangas.size} items")
                page.mangas.take(10).forEach { println("  - ${it.title} | ${it.url}") }
            }
            "chapters" -> {
                val apkOrPkg = args.getOrNull(1) ?: error("Usage: chapters <apk-or-pkg> <manga-url>")
                val mangaUrl = args.getOrNull(2) ?: error("Manga URL required")
                val apk = resolveApk(installer, apkOrPkg)
                val loaded = extLoader.load(apk)
                val src = loaded.sources.firstOrNull() ?: error("No Source in ${apk.name}")
                val manga = SManga.create().apply { url = mangaUrl }
                val update = src.getMangaUpdate(manga, emptyList(), fetchDetails = false, fetchChapters = true)
                val chapters = update.chapters.orEmpty()
                println("${src.name}: ${chapters.size} chapters")
                chapters.take(10).forEach { println("  - ${it.name} | ${it.url}") }
            }
            "pages" -> {
                val apkOrPkg = args.getOrNull(1) ?: error("Usage: pages <apk-or-pkg> <chapter-url> --out <dir>")
                val chapterUrl = args.getOrNull(2) ?: error("Chapter URL required")
                val outIdx = args.indexOf("--out")
                val outDir = if (outIdx >= 0 && outIdx + 1 < args.size) File(args[outIdx + 1]) else null
                val apk = resolveApk(installer, apkOrPkg)
                val loaded = extLoader.load(apk)
                val src = loaded.sources.firstOrNull() ?: error("No Source in ${apk.name}")
                val chapter = SChapter.create().apply {
                    url = chapterUrl
                    name = ""
                }
                val pages = src.getPageList(chapter)
                println("${src.name}: ${pages.size} pages")
                if (outDir != null && src is HttpSource) {
                    outDir.mkdirs()
                    pages.forEachIndexed { idx, page ->
                        val resp = src.getImage(page)
                        resp.use { r ->
                            val ext = when {
                                r.header("Content-Type")?.contains("png") == true -> "png"
                                r.header("Content-Type")?.contains("webp") == true -> "webp"
                                else -> "jpg"
                            }
                            val file = File(outDir, "%03d.%s".format(idx + 1, ext))
                            file.writeBytes(r.body.bytes())
                            println("  saved ${file.name} (${file.length()} bytes)")
                        }
                    }
                } else {
                    pages.take(10).forEach { println("  - #${it.index}: ${it.imageUrl ?: it.url}") }
                }
            }
            "plugin" -> {
                val sub = args.getOrNull(1) ?: error("Usage: plugin <describe|translate> ...")
                val apkOrPkg = args.getOrNull(2) ?: error("Plugin APK required")
                val apk = resolveApk(installer, apkOrPkg)
                val plugin = pluginLoader.load(apk)
                try {
                    when (sub) {
                        "describe" -> {
                            println("Plugin ${plugin.metadata.packageName} api=${plugin.apiVersion()} cacheHit=${plugin.dexCacheHit} time=${plugin.loadTimeMs}ms")
                            println(plugin.describeJson())
                        }
                        "translate" -> {
                            val imgPath = args.getOrNull(3) ?: error("Usage: plugin translate <apk> <image> [--out <json>]")
                            val imgFile = File(imgPath)
                            val argsJson = """{"page":{"contentType":"webtoon","mangaId":1,"chapterId":1,"sourceId":1,"pageIndex":0,"pageCount":1,"imageUrl":"${imgFile.name}"}}"""
                            val res = plugin.call("reader_overlay.processPage", argsJson, imgFile)
                            val outIdx = args.indexOf("--out")
                            if (outIdx >= 0 && outIdx + 1 < args.size) {
                                File(args[outIdx + 1]).writeText(res.resultJson)
                                println("Wrote ${args[outIdx + 1]} (${res.resultJson.length} chars)")
                            } else {
                                println(res.resultJson)
                            }
                        }
                        else -> error("Unknown plugin subcommand: $sub")
                    }
                } finally {
                    plugin.close()
                }
            }
            else -> printUsage()
        }
    }
    networkHelper.client.dispatcher.executorService.shutdown()
    networkHelper.client.connectionPool.evictAll()
    kotlin.system.exitProcess(0)
}

private fun resolveApk(installer: ApkInstaller, apkOrPkg: String): File {
    val direct = File(apkOrPkg)
    if (direct.isFile) return direct
    return installer.getInstalledApkFile(apkOrPkg)
        ?: error("APK not found: $apkOrPkg")
}

private fun printUsage() {
    println(
        """
        KomaKit Desktop CLI Spike
        Commands:
          install <apk>
          list
          load-ext <apk>
          popular <apk-or-pkg>
          search <apk-or-pkg> <query>
          chapters <apk-or-pkg> <manga-url>
          pages <apk-or-pkg> <chapter-url> [--out <dir>]
          plugin describe <apk-or-pkg>
          plugin translate <apk-or-pkg> <image> [--out <json>]
        """.trimIndent(),
    )
}
