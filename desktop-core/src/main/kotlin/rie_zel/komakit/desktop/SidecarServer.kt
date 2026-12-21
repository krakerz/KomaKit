package rie_zel.komakit.desktop

import androidx.preference.CheckBoxPreference
import androidx.preference.EditTextPreference
import androidx.preference.ListPreference
import androidx.preference.MultiSelectListPreference
import androidx.preference.Preference
import androidx.preference.PreferenceGroup
import androidx.preference.PreferenceScreen
import androidx.preference.SwitchPreferenceCompat
import eu.kanade.tachiyomi.source.CatalogueSource
import eu.kanade.tachiyomi.source.ConfigurableSource
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.model.Filter
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.online.HttpSource
import eu.kanade.tachiyomi.source.sourcePreferences
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import okhttp3.Request
import rie_zel.komakit.desktop.extension.LoadedExtension
import java.io.BufferedReader
import java.io.File
import java.io.InputStreamReader
import java.io.PrintStream
import kotlin.system.exitProcess

/**
 * Headless newline-delimited JSON-RPC server over stdin/stdout for the Rust GTK4 frontend.
 * All log/println noise from extensions is redirected to stderr so stdout carries only JSON frames.
 */
object SidecarServer {
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
        explicitNulls = false
    }

    fun run(homeDir: File = DesktopRuntime.defaultHomeDir()) {
        val protocolOut = System.out
        // Extensions and compat shims may write to stdout; keep the RPC pipe clean.
        System.setOut(System.err)

        val runtime = DesktopRuntime(homeDir)
        val loadedByPkg = LinkedHashMap<String, LoadedExtension>()
        val apkByPkg = LinkedHashMap<String, File>()

        // Pre-index already-installed APKs without loading dex yet (fast startup).
        for (meta in runtime.installer.listInstalled()) {
            runtime.installer.getInstalledApkFile(meta.packageName)?.let { apkByPkg[meta.packageName] = it }
        }

        val reader = BufferedReader(InputStreamReader(System.`in`, Charsets.UTF_8))
        while (true) {
            val line = reader.readLine() ?: break
            if (line.isBlank()) continue
            val req = runCatching { json.parseToJsonElement(line).jsonObject }.getOrNull() ?: continue
            val id = req["id"] ?: JsonNull
            val method = req["method"]?.jsonPrimitive?.content.orEmpty()
            val params = req["params"] as? JsonObject ?: JsonObject(emptyMap())

            val response = try {
                val result = runBlocking {
                    dispatch(runtime, loadedByPkg, apkByPkg, method, params)
                }
                buildJsonObject {
                    put("id", id)
                    put("ok", true)
                    put("result", result)
                }
            } catch (e: Throwable) {
                val msg = generateSequence(e) { it.cause }
                    .mapNotNull { it.message?.takeIf(String::isNotBlank) }
                    .firstOrNull()
                    ?: e.javaClass.simpleName
                buildJsonObject {
                    put("id", id)
                    put("ok", false)
                    put("error", "${e.javaClass.simpleName}: $msg")
                }
            }

            synchronized(protocolOut) {
                protocolOut.println(json.encodeToString(response))
                protocolOut.flush()
            }
        }

        runtime.close()
        exitProcess(0)
    }

    private suspend fun dispatch(
        runtime: DesktopRuntime,
        loadedByPkg: MutableMap<String, LoadedExtension>,
        apkByPkg: MutableMap<String, File>,
        method: String,
        params: JsonObject,
    ): JsonElement = when (method) {
        "ping" -> buildJsonObject {
            put("version", "0.2.0")
            put("homeDir", runtime.homeDir.absolutePath)
            put("loadedCount", loadedByPkg.size)
            put("javaVersion", System.getProperty("java.version").orEmpty())
        }

        "ext.list" -> buildJsonArray {
            val installed = runtime.installer.listInstalled()
            val seen = HashSet<String>()
            for (meta in installed) {
                seen += meta.packageName
                val apkFile = runtime.installer.getInstalledApkFile(meta.packageName)
                if (apkFile != null) apkByPkg[meta.packageName] = apkFile
                val loaded = loadedByPkg[meta.packageName]
                add(extensionJson(meta.packageName, meta.label, meta.versionName, meta.versionCode, apkFile?.absolutePath, loaded))
            }
            // Also include any APKs loaded directly from disk without installing.
            for ((pkg, loaded) in loadedByPkg) {
                if (pkg !in seen) {
                    val m = loaded.metadata
                    add(extensionJson(m.packageName, m.label, m.versionName, m.versionCode, apkByPkg[pkg]?.absolutePath, loaded))
                }
            }
        }

        "ext.install" -> {
            val apkPath = params.reqStr("apkPath")
            val apkFile = File(apkPath)
            val meta = runtime.installer.install(apkFile)
            val installedFile = runtime.installer.getInstalledApkFile(meta.packageName) ?: apkFile
            apkByPkg[meta.packageName] = installedFile
            runtime.invalidateExtension(installedFile)
            loadedByPkg.remove(meta.packageName)
            buildJsonObject {
                put("packageName", meta.packageName)
                put("label", meta.label)
                put("versionName", meta.versionName)
                put("versionCode", meta.versionCode)
                put("apkPath", installedFile.absolutePath)
                put("isPlugin", meta.reqFeatures.none { it == "tachiyomi.extension" })
            }
        }

        "ext.install_url" -> {
            val url = params.reqStr("url")
            val fileName = params.optStr("fileName") ?: "extension.apk"
            val tmpDir = File(runtime.homeDir, "downloads").apply { mkdirs() }
            val tmpFile = File(tmpDir, fileName.replace(Regex("[^a-zA-Z0-9._-]"), "_"))
            val req = Request.Builder().url(url).build()
            runtime.networkHelper.client.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) error("Download failed: HTTP ${resp.code} for $url")
                tmpFile.writeBytes(resp.body.bytes())
            }
            try {
                val meta = runtime.installer.install(tmpFile)
                val installedFile = runtime.installer.getInstalledApkFile(meta.packageName) ?: tmpFile
                apkByPkg[meta.packageName] = installedFile
                runtime.invalidateExtension(installedFile)
                loadedByPkg.remove(meta.packageName)
                buildJsonObject {
                    put("packageName", meta.packageName)
                    put("label", meta.label)
                    put("versionName", meta.versionName)
                    put("versionCode", meta.versionCode)
                    put("apkPath", installedFile.absolutePath)
                }
            } finally {
                tmpFile.delete()
            }
        }

        "ext.uninstall" -> {
            val pkg = params.reqStr("packageName")
            apkByPkg.remove(pkg)?.let { runtime.invalidateExtension(it) }
            loadedByPkg.remove(pkg)
            val ok = runtime.installer.uninstall(pkg)
            buildJsonObject { put("removed", ok) }
        }

        "ext.load" -> {
            val apkPath = params.optStr("apkPath")
            val pkg = params.optStr("packageName")
            val file = when {
                apkPath != null -> File(apkPath)
                pkg != null -> apkByPkg[pkg] ?: runtime.installer.getInstalledApkFile(pkg)
                    ?: error("Extension not installed: $pkg")
                else -> error("apkPath or packageName required")
            }
            val loaded = runtime.getOrLoadExtension(file)
            loadedByPkg[loaded.metadata.packageName] = loaded
            apkByPkg[loaded.metadata.packageName] = file
            val m = loaded.metadata
            extensionJson(m.packageName, m.label, m.versionName, m.versionCode, file.absolutePath, loaded)
        }

        "ext.load_dir" -> {
            val dir = File(params.reqStr("dirPath"))
            if (!dir.isDirectory) error("Directory not found: ${dir.absolutePath}")
            val loadedArr = buildJsonArray {
                var okCount = 0
                var failCount = 0
                dir.listFiles { f -> f.isFile && f.extension == "apk" }
                    ?.sortedBy { it.name }
                    ?.forEach { apk ->
                        runCatching {
                            val loaded = runtime.getOrLoadExtension(apk)
                            loadedByPkg[loaded.metadata.packageName] = loaded
                            apkByPkg[loaded.metadata.packageName] = apk
                            val m = loaded.metadata
                            add(extensionJson(m.packageName, m.label, m.versionName, m.versionCode, apk.absolutePath, loaded))
                            okCount++
                        }.onFailure { failCount++ }
                    }
            }
            loadedArr
        }

        "ext.popular" -> {
            val (pkg, source) = resolveCatalogueSource(runtime, loadedByPkg, apkByPkg, params)
            val page = params.optInt("page") ?: 1
            val res = source.getPopularManga(page)
            mangasPageJson(pkg, source, res.mangas, res.hasNextPage)
        }

        "ext.latest" -> {
            val (pkg, source) = resolveCatalogueSource(runtime, loadedByPkg, apkByPkg, params)
            val page = params.optInt("page") ?: 1
            val res = source.getLatestUpdates(page)
            mangasPageJson(pkg, source, res.mangas, res.hasNextPage)
        }

        "ext.search" -> {
            val (pkg, source) = resolveCatalogueSource(runtime, loadedByPkg, apkByPkg, params)
            val query = params.optStr("query").orEmpty()
            val page = params.optInt("page") ?: 1
            val filtersArr = params["filters"] as? JsonArray
            val filters = if (filtersArr != null && filtersArr.isNotEmpty()) {
                val list = runCatching { source.getFilterList() }.getOrElse { FilterList() }
                applyFiltersJson(list, filtersArr)
                list
            } else {
                FilterList()
            }
            val res = source.getSearchManga(page, query, filters)
            mangasPageJson(pkg, source, res.mangas, res.hasNextPage)
        }

        "ext.filters" -> {
            val (_, source) = resolveCatalogueSource(runtime, loadedByPkg, apkByPkg, params)
            val list = runCatching { source.getFilterList() }.getOrElse { FilterList() }
            buildJsonArray {
                list.forEachIndexed { idx, filter ->
                    filterToJson(idx, filter)?.let { add(it) }
                }
            }
        }

        "ext.prefs" -> {
            val (_, source) = resolveSource(runtime, loadedByPkg, apkByPkg, params)
            val cfg = source as? ConfigurableSource
            if (cfg == null) {
                buildJsonObject {
                    put("configurable", false)
                    put("prefs", buildJsonArray {})
                }
            } else {
                val sp = cfg.sourcePreferences()
                val screen = PreferenceScreen(runtime.hostContext).apply {
                    sharedPreferences = sp
                }
                val err = runCatching { cfg.setupPreferenceScreen(screen) }.exceptionOrNull()
                buildJsonObject {
                    put("configurable", true)
                    if (err != null) {
                        put("error", err.message ?: err.javaClass.simpleName)
                    }
                    put("prefs", serializePreferenceGroup(screen, sp))
                }
            }
        }

        "ext.set_pref" -> {
            val (_, source) = resolveSource(runtime, loadedByPkg, apkByPkg, params)
            val cfg = source as? ConfigurableSource ?: error("${source.name} has no settings")
            val key = params.reqStr("key")
            val kind = params.reqStr("kind")
            val sp = cfg.sourcePreferences()
            val screen = PreferenceScreen(runtime.hostContext).apply {
                sharedPreferences = sp
            }
            runCatching { cfg.setupPreferenceScreen(screen) }
            val pref = screen.findPreference(key)
            val editor = sp.edit()
            when (kind) {
                "BOOL" -> {
                    val v = params["value"]?.jsonPrimitive?.booleanOrNull ?: false
                    pref?.callChangeListener(v)
                    editor.putBoolean(key, v)
                }
                "STRING" -> {
                    val v = params.optStr("value").orEmpty()
                    pref?.callChangeListener(v)
                    editor.putString(key, v)
                }
                "STRING_SET" -> {
                    val v = (params["values"] as? JsonArray)
                        ?.mapNotNull { it.jsonPrimitive.content.takeIf(String::isNotEmpty) }
                        ?.toSet()
                        ?: emptySet()
                    pref?.callChangeListener(v)
                    editor.putStringSet(key, v)
                }
                else -> error("Unsupported pref kind: $kind")
            }
            editor.apply()
            buildJsonObject { put("saved", true) }
        }

        "ext.details" -> {
            val (pkg, source) = resolveSource(runtime, loadedByPkg, apkByPkg, params)
            val url = params.reqStr("mangaUrl")
            val req = SManga.create().apply {
                this.url = url
                title = params.optStr("title").orEmpty()
            }
            val update = source.getMangaUpdate(req, emptyList(), fetchDetails = true, fetchChapters = false)
            mangaJson(pkg, source, update.manga ?: req)
        }

        "ext.chapters" -> {
            val (_, source) = resolveSource(runtime, loadedByPkg, apkByPkg, params)
            val url = params.reqStr("mangaUrl")
            val req = SManga.create().apply {
                this.url = url
                title = params.optStr("title").orEmpty()
            }
            val update = source.getMangaUpdate(req, emptyList(), fetchDetails = false, fetchChapters = true)
            val chapters = update.chapters.orEmpty()
            buildJsonArray {
                chapters.forEach { add(chapterJson(it)) }
            }
        }

        "ext.pages" -> {
            val (_, source) = resolveSource(runtime, loadedByPkg, apkByPkg, params)
            val chapterUrl = params.reqStr("chapterUrl")
            val memoObj = params["memo"] as? JsonObject
            val ch = SChapter.create().apply {
                url = chapterUrl
                if (memoObj != null) memo = memoObj
            }
            val pages = source.getPageList(ch)
            buildJsonArray {
                pages.forEach { page ->
                    val resolved = if (page.imageUrl.isNullOrBlank() && source is HttpSource) {
                        runCatching { source.getImageUrl(page) }.getOrNull() ?: page.url
                    } else {
                        page.imageUrl ?: page.url
                    }
                    add(
                        buildJsonObject {
                            put("index", page.index)
                            put("url", page.url)
                            put("imageUrl", resolved)
                        },
                    )
                }
            }
        }

        "ext.fetch_image" -> {
            val url = params.reqStr("url")
            val cacheKey = params.optStr("cacheKey") ?: url.hashCode().toString()
            val pkg = params.optStr("packageName")
            val sourceId = params.optLong("sourceId")
            val source = if (pkg != null && sourceId != null) {
                loadedByPkg[pkg]?.sources?.firstOrNull { it.id == sourceId }
            } else {
                null
            }
            val bytes = runtime.fetchImageBytes(url, source = source, cacheKey = cacheKey)
            val safeName = cacheKey.replace(Regex("[^a-zA-Z0-9._-]"), "_")
            val file = File(runtime.coverCacheDir, safeName)
            if (!file.isFile || file.length() == 0L) file.writeBytes(bytes)
            buildJsonObject {
                put("path", file.absolutePath)
                put("size", file.length())
            }
        }

        "plugin.describe" -> {
            val apkPath = params.reqStr("apkPath")
            val plugin = runtime.pluginLoader.load(File(apkPath))
            try {
                buildJsonObject {
                    put("packageName", plugin.metadata.packageName)
                    put("apiVersion", plugin.apiVersion())
                    put("cacheHit", plugin.dexCacheHit)
                    put("loadTimeMs", plugin.loadTimeMs)
                    put("describeJson", plugin.describeJson())
                }
            } finally {
                plugin.close()
            }
        }

        "plugin.call" -> {
            val apkPath = params.reqStr("apkPath")
            val callMethod = params.reqStr("method")
            val argsJson = params.optStr("argsJson") ?: "{}"
            val imgFile = params.optStr("imagePath")?.let(::File)
            val plugin = runtime.pluginLoader.load(File(apkPath))
            try {
                val res = plugin.call(callMethod, argsJson, imgFile)
                buildJsonObject {
                    put("resultJson", res.resultJson)
                }
            } finally {
                plugin.close()
            }
        }

        "cache.clear" -> {
            val removed = runtime.clearCoverCache()
            buildJsonObject { put("removedBytes", removed) }
        }

        else -> error("Unknown sidecar method: $method")
    }

    private fun resolveSource(
        runtime: DesktopRuntime,
        loadedByPkg: MutableMap<String, LoadedExtension>,
        apkByPkg: MutableMap<String, File>,
        params: JsonObject,
    ): Pair<String, Source> {
        val pkg = params.reqStr("packageName")
        val sourceId = params.optLong("sourceId")
        val loaded = loadedByPkg[pkg] ?: run {
            val file = apkByPkg[pkg] ?: runtime.installer.getInstalledApkFile(pkg)
                ?: error("Extension not loaded or installed: $pkg")
            runtime.getOrLoadExtension(file).also {
                loadedByPkg[pkg] = it
                apkByPkg[pkg] = file
            }
        }
        val source = if (sourceId != null) {
            loaded.sources.firstOrNull { it.id == sourceId }
        } else {
            loaded.sources.firstOrNull()
        } ?: error("Source $sourceId not found in $pkg")
        return pkg to source
    }

    private fun resolveCatalogueSource(
        runtime: DesktopRuntime,
        loadedByPkg: MutableMap<String, LoadedExtension>,
        apkByPkg: MutableMap<String, File>,
        params: JsonObject,
    ): Pair<String, CatalogueSource> {
        val (pkg, source) = resolveSource(runtime, loadedByPkg, apkByPkg, params)
        val cat = source as? CatalogueSource ?: error("${source.name} is not a CatalogueSource")
        return pkg to cat
    }

    private fun extensionJson(
        packageName: String,
        label: String,
        versionName: String,
        versionCode: Long,
        apkPath: String?,
        loaded: LoadedExtension?,
    ): JsonObject = buildJsonObject {
        put("packageName", packageName)
        put("label", label)
        put("versionName", versionName)
        put("versionCode", versionCode)
        if (apkPath != null) put("apkPath", apkPath)
        put("loaded", loaded != null)
        put("isNsfw", loaded?.isNsfw ?: false)
        put(
            "sources",
            buildJsonArray {
                loaded?.sources?.forEach { src ->
                    add(
                        buildJsonObject {
                            put("id", src.id.toString())
                            put("name", src.name)
                            put("lang", src.lang)
                            put("supportsLatest", (src as? CatalogueSource)?.supportsLatest ?: false)
                            put("isConfigurable", src is ConfigurableSource)
                        },
                    )
                }
            },
        )
    }

    private fun mangasPageJson(pkg: String, source: Source, mangas: List<SManga>, hasNextPage: Boolean): JsonObject =
        buildJsonObject {
            put("hasNextPage", hasNextPage)
            put(
                "mangas",
                buildJsonArray {
                    mangas.forEach { add(mangaJson(pkg, source, it)) }
                },
            )
        }

    private fun mangaJson(pkg: String, source: Source, m: SManga): JsonObject = buildJsonObject {
        put("packageName", pkg)
        put("sourceId", source.id.toString())
        put("sourceName", source.name)
        put("url", m.url)
        put("title", m.title)
        m.thumbnail_url?.let { put("thumbnailUrl", it) }
        m.author?.let { put("author", it) }
        m.artist?.let { put("artist", it) }
        m.description?.let { put("description", it) }
        m.genre?.let { put("genre", it) }
        put("status", m.status)
    }

    private fun chapterJson(c: SChapter): JsonObject = buildJsonObject {
        put("url", c.url)
        put("name", c.name)
        put("dateUpload", c.date_upload)
        put("chapterNumber", c.chapter_number.toDouble())
        c.scanlator?.let { put("scanlator", it) }
        if (c.memo.isNotEmpty()) put("memo", c.memo)
    }

    private fun filterToJson(index: Int, filter: Filter<*>): JsonObject? = when (filter) {
        is Filter.Header -> buildJsonObject {
            put("index", index)
            put("type", "HEADER")
            put("name", filter.name)
        }
        is Filter.Separator -> buildJsonObject {
            put("index", index)
            put("type", "SEPARATOR")
            put("name", filter.name)
        }
        is Filter.Text -> buildJsonObject {
            put("index", index)
            put("type", "TEXT")
            put("name", filter.name)
            put("text", filter.state)
        }
        is Filter.CheckBox -> buildJsonObject {
            put("index", index)
            put("type", "CHECKBOX")
            put("name", filter.name)
            put("checked", filter.state)
        }
        is Filter.TriState -> buildJsonObject {
            put("index", index)
            put("type", "TRISTATE")
            put("name", filter.name)
            put("triState", filter.state)
        }
        is Filter.Select<*> -> buildJsonObject {
            put("index", index)
            put("type", "SELECT")
            put("name", filter.name)
            put("selected", filter.state)
            put("values", buildJsonArray { filter.values.forEach { add(JsonPrimitive(it.toString())) } })
        }
        is Filter.Sort -> buildJsonObject {
            put("index", index)
            put("type", "SORT")
            put("name", filter.name)
            put("values", buildJsonArray { filter.values.forEach { add(JsonPrimitive(it)) } })
            filter.state?.let { sel ->
                put("sortIndex", sel.index)
                put("sortAsc", sel.ascending)
            }
        }
        is Filter.Group<*> -> buildJsonObject {
            put("index", index)
            put("type", "GROUP")
            put("name", filter.name)
            put(
                "children",
                buildJsonArray {
                    filter.state.forEachIndexed { childIdx, child ->
                        if (child is Filter<*>) {
                            filterToJson(childIdx, child)?.let { add(it) }
                        }
                    }
                },
            )
        }
        is Filter.AutoComplete -> buildJsonObject {
            put("index", index)
            put("type", "AUTOCOMPLETE")
            put("name", filter.name)
            put("values", buildJsonArray { filter.values.forEach { add(JsonPrimitive(it)) } })
            put("selectedValues", buildJsonArray { filter.state.forEach { add(JsonPrimitive(it)) } })
        }
    }

    private fun applyFiltersJson(filters: List<Filter<*>>, patches: JsonArray) {
        for (el in patches) {
            val obj = el as? JsonObject ?: continue
            val idx = obj.optInt("index") ?: continue
            val filter = filters.getOrNull(idx) ?: continue
            when (filter) {
                is Filter.Text -> obj.optStr("text")?.let { filter.state = it }
                is Filter.CheckBox -> obj["checked"]?.jsonPrimitive?.booleanOrNull?.let { filter.state = it }
                is Filter.TriState -> obj.optInt("triState")?.let { filter.state = it.coerceIn(0, 2) }
                is Filter.Select<*> -> obj.optInt("selected")?.let {
                    if (it in filter.values.indices) filter.state = it
                }
                is Filter.Sort -> {
                    val sIdx = obj.optInt("sortIndex")
                    val sAsc = obj["sortAsc"]?.jsonPrimitive?.booleanOrNull
                    filter.state = if (sIdx != null && sAsc != null && sIdx in filter.values.indices) {
                        Filter.Sort.Selection(sIdx, sAsc)
                    } else {
                        null
                    }
                }
                is Filter.Group<*> -> {
                    val children = obj["children"] as? JsonArray ?: continue
                    val childFilters = filter.state.filterIsInstance<Filter<*>>()
                    applyFiltersJson(childFilters, children)
                }
                is Filter.AutoComplete -> {
                    val vals = obj["selectedValues"] as? JsonArray ?: continue
                    filter.state = vals.mapNotNull { it.jsonPrimitive.content.takeIf(String::isNotEmpty) }
                }
                else -> {}
            }
        }
    }

    private fun serializePreferenceGroup(
        group: PreferenceGroup,
        sp: android.content.SharedPreferences,
    ): JsonArray = buildJsonArray {
        for (i in 0 until group.preferenceCount) {
            val p = group.getPreference(i)
            if (!p.isVisible) continue
            if (p is PreferenceGroup) {
                add(
                    buildJsonObject {
                        put("key", p.key)
                        put("type", "CATEGORY")
                        put("title", p.title?.toString().orEmpty())
                        p.summary?.let { put("summary", it.toString()) }
                        put("enabled", p.isEnabled)
                    },
                )
                val nested = serializePreferenceGroup(p, sp)
                for (child in nested) add(child)
                continue
            }
            add(serializePreference(p, sp))
        }
    }

    private fun serializePreference(p: Preference, sp: android.content.SharedPreferences): JsonObject =
        buildJsonObject {
            put("key", p.key)
            put("title", p.title?.toString().orEmpty())
            p.summary?.let { put("summary", it.toString()) }
            put("enabled", p.isEnabled)
            when (p) {
                is SwitchPreferenceCompat -> {
                    put("type", "SWITCH")
                    val def = p.defaultValue as? Boolean ?: p.isChecked
                    put("boolValue", sp.getBoolean(p.key, def))
                }
                is CheckBoxPreference -> {
                    put("type", "CHECKBOX")
                    val def = p.defaultValue as? Boolean ?: p.isChecked
                    put("boolValue", sp.getBoolean(p.key, def))
                }
                is ListPreference -> {
                    put("type", "LIST")
                    val def = p.defaultValue as? String ?: p.value
                    put("stringValue", sp.getString(p.key, def).orEmpty())
                    put("entries", buildJsonArray { p.entries?.forEach { add(JsonPrimitive(it.toString())) } })
                    put("entryValues", buildJsonArray { p.entryValues?.forEach { add(JsonPrimitive(it.toString())) } })
                }
                is MultiSelectListPreference -> {
                    put("type", "MULTI_SELECT")
                    val def = (p.defaultValue as? Set<*>)?.map { it.toString() }?.toSet() ?: p.values
                    val cur = sp.getStringSet(p.key, def).orEmpty()
                    put("stringSet", buildJsonArray { cur.forEach { add(JsonPrimitive(it)) } })
                    put("entries", buildJsonArray { p.entries?.forEach { add(JsonPrimitive(it.toString())) } })
                    put("entryValues", buildJsonArray { p.entryValues?.forEach { add(JsonPrimitive(it.toString())) } })
                }
                is EditTextPreference -> {
                    put("type", "EDIT_TEXT")
                    val def = p.defaultValue as? String ?: p.text
                    put("stringValue", sp.getString(p.key, def).orEmpty())
                }
                else -> put("type", "INFO")
            }
        }

    private fun JsonObject.reqStr(key: String): String =
        this[key]?.jsonPrimitive?.content ?: error("Missing parameter '$key'")

    private fun JsonObject.optStr(key: String): String? =
        this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.content

    private fun JsonObject.optInt(key: String): Int? =
        this[key]?.takeUnless { it is JsonNull }?.jsonPrimitive?.intOrNull

    private fun JsonObject.optLong(key: String): Long? =
        this[key]?.takeUnless { it is JsonNull }?.let { el ->
            el.jsonPrimitive.longOrNull ?: el.jsonPrimitive.content.toLongOrNull()
        }
}
