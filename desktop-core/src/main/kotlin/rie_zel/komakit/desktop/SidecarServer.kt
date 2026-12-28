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
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.online.HttpSource
import eu.kanade.tachiyomi.source.sourcePreferences
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.builtins.ListSerializer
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
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Request
import rie_zel.komakit.desktop.browser.SessionInfo
import rie_zel.komakit.desktop.browser.SessionPurpose
import rie_zel.komakit.desktop.extension.LoadedExtension
import rie_zel.komakit.desktop.local.LocalSource
import rie_zel.komakit.desktop.network.Challenge
import rie_zel.komakit.desktop.network.ChallengeKind
import rie_zel.komakit.desktop.network.ChallengeRequiredException
import rie_zel.komakit.desktop.network.saveTo
import rie_zel.komakit.desktop.plugin.DesktopPluginInfo
import rie_zel.komakit.desktop.plugin.DesktopPluginReleaseCheck
import rie_zel.komakit.desktop.plugin.PluginCallException
import rie_zel.komakit.plugin.api.ipc.PluginJson
import rie_zel.komakit.plugin.api.model.SettingValue
import java.io.BufferedReader
import java.io.File
import java.io.FileDescriptor
import java.io.FileOutputStream
import java.io.InputStreamReader
import java.io.PrintStream
import java.util.concurrent.ConcurrentHashMap
import kotlin.system.exitProcess

/**
 * Headless newline-delimited JSON-RPC server over stdin/stdout for the Rust GTK4 frontend.
 * All log/println noise from extensions is redirected to stderr so stdout carries only JSON frames.
 */
object SidecarServer {
    private const val MAX_APK_BYTES = 200L * 1024 * 1024

    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
        explicitNulls = false
    }

    private val extMutex = Mutex()

    fun run(homeDir: File = DesktopRuntime.defaultHomeDir()) {
        // Explicit UTF-8: both streams follow the locale charset, but the Rust client reads UTF-8.
        val protocolOut = PrintStream(FileOutputStream(FileDescriptor.out), false, Charsets.UTF_8)
        System.setErr(PrintStream(FileOutputStream(FileDescriptor.err), true, Charsets.UTF_8))
        // Extensions and compat shims may write to stdout; keep the RPC pipe clean.
        System.setOut(System.err)

        val runtime = DesktopRuntime(homeDir)
        val loadedByPkg = ConcurrentHashMap<String, LoadedExtension>()
        val apkByPkg = ConcurrentHashMap<String, File>()

        // Pre-index already-installed APKs without loading dex yet (fast startup).
        for (meta in runtime.installer.listInstalled()) {
            runtime.installer.getInstalledApkFile(meta.packageName)?.let { apkByPkg[meta.packageName] = it }
        }

        val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        val inFlight = ConcurrentHashMap.newKeySet<Job>()
        val reader = BufferedReader(InputStreamReader(System.`in`, Charsets.UTF_8))
        while (true) {
            val line = reader.readLine() ?: break
            val job = scope.launch {
                val response = respondAsync(runtime, loadedByPkg, apkByPkg, line) ?: return@launch
                synchronized(protocolOut) {
                    protocolOut.println(json.encodeToString(response))
                    protocolOut.flush()
                }
            }
            inFlight.add(job)
            job.invokeOnCompletion { inFlight.remove(job) }
        }

        runBlocking { inFlight.toList().joinAll() }
        scope.cancel()
        runtime.close()
        exitProcess(0)
    }

    /** The reply to one request line, or null for a line that is not a request. */
    internal fun respond(
        runtime: DesktopRuntime,
        loadedByPkg: MutableMap<String, LoadedExtension>,
        apkByPkg: MutableMap<String, File>,
        line: String,
    ): JsonObject? = runBlocking {
        respondAsync(runtime, loadedByPkg, apkByPkg, line)
    }

    /** Async version of [respond] so [run] can dispatch requests concurrently. */
    internal suspend fun respondAsync(
        runtime: DesktopRuntime,
        loadedByPkg: MutableMap<String, LoadedExtension>,
        apkByPkg: MutableMap<String, File>,
        line: String,
    ): JsonObject? {
        if (line.isBlank()) return null
        val req = runCatching { json.parseToJsonElement(line).jsonObject }.getOrNull() ?: return null
        val id = req["id"] ?: JsonNull
        val method = req["method"]?.jsonPrimitive?.content.orEmpty()
        val params = req["params"] as? JsonObject ?: JsonObject(emptyMap())
        val isPluginOrPing = method.startsWith("plugin.") || method == "ping"

        return try {
            val result = if (isPluginOrPing) {
                dispatch(runtime, loadedByPkg, apkByPkg, method, params)
            } else {
                extMutex.withLock {
                    runtime.lastChallenge.set(null)
                    dispatch(runtime, loadedByPkg, apkByPkg, method, params)
                }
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
            val pluginErr = generateSequence(e) { it.cause }.take(50)
                .filterIsInstance<PluginCallException>().firstOrNull()
            // Limited, because an extension's exceptions may cause each other in a circle.
            val challenge = if (isPluginOrPing) {
                null
            } else {
                generateSequence(e) { it.cause }.take(50)
                    .filterIsInstance<ChallengeRequiredException>().firstOrNull()?.challenge
                    ?: runtime.lastChallenge.get()
            }
            buildJsonObject {
                put("id", id)
                put("ok", false)
                if (pluginErr != null) {
                    put("pluginErrorCode", pluginErr.code)
                }
                if (challenge == null) {
                    put("error", "${e.javaClass.simpleName}: $msg")
                } else {
                    put("error", ChallengeRequiredException(challenge).message)
                    put("challenge", challengeJson(challenge))
                }
            }
        }
    }

    internal suspend fun dispatch(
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
            add(localExtensionJson(runtime.localSource))
            val installed = runtime.installer.listInstalled().filter { it.packageName != LocalSource.PACKAGE_NAME }
            val seen = hashSetOf(LocalSource.PACKAGE_NAME)
            for (meta in installed) {
                seen += meta.packageName
                val apkFile = runtime.installer.getInstalledApkFile(meta.packageName)
                if (apkFile != null) apkByPkg[meta.packageName] = apkFile
                val loaded = loadedByPkg[meta.packageName]
                val isNsfw = loaded?.isNsfw ?: runtime.installer.isNsfw(meta)
                add(extensionJson(meta.packageName, meta.label, meta.versionName, meta.versionCode, apkFile?.absolutePath, loaded, isNsfw))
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
            val meta = runtime.installer.install(apkFile) {
                requireNotBuiltIn(it.packageName)
                unload(runtime, loadedByPkg, it.packageName)
            }
            val installedFile = runtime.installer.getInstalledApkFile(meta.packageName) ?: apkFile
            apkByPkg[meta.packageName] = installedFile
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
            requireSecureUrl(url.toHttpUrlOrNull() ?: error("Invalid download URL: $url"))
            val tmpDir = File(runtime.homeDir, "downloads").apply { mkdirs() }
            val tmpFile = File(tmpDir, fileName.replace(Regex("[^a-zA-Z0-9._-]"), "_"))
            val req = Request.Builder().url(url).build()
            runtime.networkHelper.client.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) error("Download failed: HTTP ${resp.code} for $url")
                // A redirect can leave https.
                requireSecureUrl(resp.request.url)
                resp.body.saveTo(tmpFile, MAX_APK_BYTES)
            }
            try {
                val meta = runtime.installer.install(tmpFile) {
                    requireNotBuiltIn(it.packageName)
                    unload(runtime, loadedByPkg, it.packageName)
                }
                val installedFile = runtime.installer.getInstalledApkFile(meta.packageName) ?: tmpFile
                apkByPkg[meta.packageName] = installedFile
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
            requireNotBuiltIn(pkg)
            unload(runtime, loadedByPkg, pkg)
            apkByPkg.remove(pkg)
            val ok = runtime.installer.uninstall(pkg)
            buildJsonObject { put("removed", ok) }
        }

        "ext.load" -> {
            val apkPath = params.optStr("apkPath")
            val pkg = params.optStr("packageName")
            if (apkPath == null && pkg == LocalSource.PACKAGE_NAME) {
                localExtensionJson(runtime.localSource)
            } else {
                val file = when {
                    apkPath != null -> File(apkPath)
                    pkg != null -> apkByPkg[pkg] ?: runtime.installer.getInstalledApkFile(pkg)
                        ?: error("Extension not installed: $pkg")
                    else -> error("apkPath or packageName required")
                }
                val loaded = runtime.getOrLoadExtension(file)
                remember(runtime, loadedByPkg, apkByPkg, loaded, file)
                val m = loaded.metadata
                extensionJson(m.packageName, m.label, m.versionName, m.versionCode, file.absolutePath, loaded)
            }
        }

        "ext.load_dir" -> {
            val dir = File(params.reqStr("dirPath"))
            if (!dir.isDirectory) error("Directory not found: ${dir.absolutePath}")
            val loadedArr = buildJsonArray {
                dir.listFiles { f -> f.isFile && f.extension == "apk" }
                    ?.sortedBy { it.name }
                    ?.forEach { apk ->
                        runCatching {
                            val loaded = runtime.getOrLoadExtension(apk)
                            remember(runtime, loadedByPkg, apkByPkg, loaded, apk)
                            val m = loaded.metadata
                            add(extensionJson(m.packageName, m.label, m.versionName, m.versionCode, apk.absolutePath, loaded))
                        }.onFailure { System.err.println("ext.load_dir: ${apk.name}: $it") }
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
            // Always the source's own list: extensions look up their filters in it.
            val filters = runCatching { source.getFilterList() }.getOrElse { FilterList() }
            (params["filters"] as? JsonArray)?.let { applyFiltersJson(filters, it) }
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
            val ok = when (kind) {
                "BOOL" -> {
                    val v = params["value"]?.jsonPrimitive?.booleanOrNull ?: false
                    val accepted = pref?.callChangeListener(v) ?: true
                    if (accepted) {
                        editor.putBoolean(key, v)
                        editor.apply()
                    }
                    accepted
                }
                "STRING" -> {
                    val v = params.optStr("value").orEmpty()
                    val accepted = pref?.callChangeListener(v) ?: true
                    if (accepted) {
                        editor.putString(key, v)
                        editor.apply()
                    }
                    accepted
                }
                "STRING_SET" -> {
                    val v = (params["values"] as? JsonArray)
                        ?.mapNotNull { it.jsonPrimitive.content.takeIf(String::isNotEmpty) }
                        ?.toSet()
                        ?: emptySet()
                    val accepted = pref?.callChangeListener(v) ?: true
                    if (accepted) {
                        editor.putStringSet(key, v)
                        editor.apply()
                    }
                    accepted
                }
                "CLICK" -> {
                    pref?.let { it.onPreferenceClickListener?.onPreferenceClick(it) } ?: false
                }
                else -> error("Unsupported pref kind: $kind")
            }
            buildJsonObject { put("saved", ok) }
        }

        "ext.details" -> {
            val (pkg, source) = resolveSource(runtime, loadedByPkg, apkByPkg, params)
            val req = mangaRequest(params)
            val update = source.getMangaUpdate(req, emptyList(), fetchDetails = true, fetchChapters = false)
            mangaJson(pkg, source, update.manga ?: req)
        }

        "ext.chapters" -> {
            val (_, source) = resolveSource(runtime, loadedByPkg, apkByPkg, params)
            val req = mangaRequest(params)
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
                // lateinit in SChapterImpl, and some extensions read it
                name = params.optStr("name").orEmpty()
                if (memoObj != null) memo = memoObj
            }
            val pages = source.getPageList(ch)
            buildJsonArray {
                pages.forEach { page ->
                    // Without an address ext.fetch_image looks it up, so the first page needn't wait for all others.
                    val imageUrl = page.imageUrl.orEmpty().ifBlank { if (source is HttpSource) "" else page.url }
                    add(
                        buildJsonObject {
                            put("index", page.index)
                            put("url", page.url)
                            put("imageUrl", imageUrl)
                        },
                    )
                }
            }
        }

        "ext.fetch_image" -> {
            val url = params.optStr("url").orEmpty()
            val cacheKey = params.optStr("cacheKey") ?: url
            val page = (params["page"] as? JsonObject)?.let {
                Page(it.optInt("index") ?: 0, it.optStr("url").orEmpty(), url.ifBlank { null })
            }
            val pkg = params.optStr("packageName")
            val sourceId = params.optLong("sourceId")
            // resolveSource lazy-loads, so a respawned sidecar still sends the source's headers.
            // Failing to resolve must not fail the image.
            val source = if (pkg != null && sourceId != null) {
                runCatching { resolveSource(runtime, loadedByPkg, apkByPkg, params).second }.getOrNull()
            } else {
                null
            }
            val file = if (url.startsWith("file:", ignoreCase = true)) {
                require(pkg == LocalSource.PACKAGE_NAME) { "Refusing file url for $pkg: $url" }
                runtime.localSource.resolveImage(url)
            } else {
                runtime.fetchImage(url, source = source, cacheKey = cacheKey, page = page)
            }
            buildJsonObject {
                put("path", file.absolutePath)
                put("size", file.length())
            }
        }

        "plugin.list" -> json.encodeToJsonElement(
            ListSerializer(DesktopPluginInfo.serializer()),
            runtime.pluginManager.list(),
        )

        "plugin.install" -> {
            val apkPath = params.reqStr("apkPath")
            json.encodeToJsonElement(
                DesktopPluginInfo.serializer(),
                runtime.pluginManager.install(File(apkPath)),
            )
        }

        "plugin.install_url" -> {
            val pkg = params.reqStr("packageName")
            val url = params.reqStr("url")
            json.encodeToJsonElement(
                DesktopPluginInfo.serializer(),
                runtime.pluginManager.installFromUrl(pkg, url),
            )
        }

        "plugin.uninstall" -> {
            val pkg = params.reqStr("packageName")
            buildJsonObject { put("removed", runtime.pluginManager.uninstall(pkg)) }
        }

        "plugin.set_trust" -> {
            val pkg = params.reqStr("packageName")
            val trusted = params["trusted"]?.jsonPrimitive?.booleanOrNull ?: error("Missing parameter 'trusted'")
            json.encodeToJsonElement(
                DesktopPluginInfo.serializer(),
                runtime.pluginManager.setTrust(pkg, trusted),
            )
        }

        "plugin.set_enabled" -> {
            val pkg = params.reqStr("packageName")
            val enabled = params["enabled"]?.jsonPrimitive?.booleanOrNull ?: error("Missing parameter 'enabled'")
            json.encodeToJsonElement(
                DesktopPluginInfo.serializer(),
                runtime.pluginManager.setEnabled(pkg, enabled),
            )
        }

        "plugin.settings_schema" -> {
            val pkg = params.reqStr("packageName")
            runtime.pluginManager.settingsSchema(pkg)
        }

        "plugin.set_setting" -> {
            val pkg = params.reqStr("packageName")
            val key = params.reqStr("key")
            val valueElem = params["value"] ?: error("Missing parameter 'value'")
            val settingVal = PluginJson.decodeFromJsonElement(SettingValue.serializer(), valueElem)
            runtime.pluginManager.setSetting(pkg, key, settingVal)
        }

        "plugin.clear_cache" -> {
            val pkg = params.optStr("packageName")
            runtime.pluginManager.clearCache(pkg)
        }

        "plugin.check_update" -> {
            val pkg = params.reqStr("packageName")
            json.encodeToJsonElement(
                DesktopPluginReleaseCheck.serializer(),
                runtime.pluginManager.checkUpdate(pkg),
            )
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
            val pkg = params.optStr("packageName")
            val callMethod = params.reqStr("method")
            val argsJson = params.optStr("argsJson") ?: "{}"
            val imgPath = params.optStr("imagePath")
            if (pkg != null) {
                val res = runtime.pluginManager.call(pkg, callMethod, argsJson, imgPath, params.optStr("callId"))
                buildJsonObject {
                    put("resultJson", res.resultJson)
                    res.payloadPath?.let { put("payloadPath", it) }
                }
            } else {
                val apkPath = params.reqStr("apkPath")
                val plugin = runtime.pluginLoader.load(File(apkPath))
                try {
                    val res = plugin.call(callMethod, argsJson, imgPath?.let(::File))
                    val payloadPath = res.payloadBytes?.takeIf { it.isNotEmpty() }?.let { bytes ->
                        runtime.pluginManager.writePayload(plugin.metadata.packageName, bytes)
                    }
                    buildJsonObject {
                        put("resultJson", res.resultJson)
                        payloadPath?.let { put("payloadPath", it) }
                    }
                } finally {
                    plugin.close()
                }
            }
        }

        "plugin.cancel" -> {
            val pkg = params.reqStr("packageName")
            val callId = params.reqStr("callId")
            runtime.pluginManager.cancel(pkg, callId)
            buildJsonObject { put("cancelled", true) }
        }

        "local.get_dir" -> localDirJson(runtime.localSource)

        "local.set_dir" -> {
            runtime.localSource.setFolder(params.optStr("path"))
            localDirJson(runtime.localSource)
        }

        "browser.status" -> browserStatusJson(runtime)

        "browser.set_path" -> {
            runtime.browserHost.locator.setConfiguredPath(params.optStr("path"))
            browserStatusJson(runtime)
        }

        "browser.open" -> {
            val url = params.reqStr("url")
            val purpose = params.reqStr("purpose")
            val kind = params.optStr("kind")
            sessionJson(
                runtime.browserSessions.open(
                    // Only parses http and https.
                    url.toHttpUrlOrNull() ?: error("Not a web address: $url"),
                    SessionPurpose.entries.find { it.name.lowercase() == purpose } ?: error("Unknown purpose: $purpose"),
                    kind?.let { name ->
                        ChallengeKind.entries.find { it.name.lowercase() == name } ?: error("Unknown challenge kind: $name")
                    },
                ),
            )
        }

        "browser.finish" -> {
            val id = params.optLong("id") ?: error("Missing parameter 'id'")
            sessionJson(runtime.browserSessions.finish(id) ?: error("No browser session $id"))
        }

        "browser.cancel" -> {
            val id = params.optLong("id") ?: error("Missing parameter 'id'")
            sessionJson(runtime.browserSessions.cancel(id) ?: error("No browser session $id"))
        }

        "cache.clear" -> {
            val removed = runtime.clearCoverCache()
            buildJsonObject { put("removedBytes", removed) }
        }

        else -> error("Unknown sidecar method: $method")
    }

    private fun unload(runtime: DesktopRuntime, loadedByPkg: MutableMap<String, LoadedExtension>, pkg: String) {
        loadedByPkg.remove(pkg)?.let(runtime::dropExtension)
    }

    private fun remember(
        runtime: DesktopRuntime,
        loadedByPkg: MutableMap<String, LoadedExtension>,
        apkByPkg: MutableMap<String, File>,
        loaded: LoadedExtension,
        apk: File,
    ) {
        val pkg = loaded.metadata.packageName
        val old = loadedByPkg.put(pkg, loaded)
        if (old != null && old !== loaded) runtime.dropExtension(old)
        apkByPkg[pkg] = apk
    }

    private fun requireSecureUrl(url: HttpUrl) {
        require(url.isHttps || url.host == "localhost" || url.host == "127.0.0.1") {
            "Refusing to download an extension over plain http, use https: $url"
        }
    }

    private fun resolveSource(
        runtime: DesktopRuntime,
        loadedByPkg: MutableMap<String, LoadedExtension>,
        apkByPkg: MutableMap<String, File>,
        params: JsonObject,
    ): Pair<String, Source> {
        val pkg = params.reqStr("packageName")
        val sourceId = params.optLong("sourceId")
        if (pkg == LocalSource.PACKAGE_NAME) {
            require(sourceId == null || sourceId == LocalSource.ID) { "Source $sourceId not found in $pkg" }
            return pkg to runtime.localSource
        }
        val loaded = loadedByPkg[pkg] ?: run {
            val file = apkByPkg[pkg] ?: runtime.installer.getInstalledApkFile(pkg)
                ?: error("Extension not loaded or installed: $pkg")
            runtime.getOrLoadExtension(file).also { remember(runtime, loadedByPkg, apkByPkg, it, file) }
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

    private fun requireNotBuiltIn(pkg: String) {
        require(pkg != LocalSource.PACKAGE_NAME) { "${LocalSource.NAME} is built in and cannot be changed" }
    }

    private fun localDirJson(local: LocalSource): JsonObject {
        val (dir, isDefault) = local.folder()
        return buildJsonObject {
            put("path", dir.absolutePath)
            put("isDefault", isDefault)
        }
    }

    private fun challengeJson(challenge: Challenge): JsonObject = buildJsonObject {
        put("url", challenge.url.toString())
        put("host", challenge.url.host)
        put("kind", challenge.kind.name.lowercase())
    }

    private fun browserStatusJson(runtime: DesktopRuntime): JsonObject {
        val locator = runtime.browserHost.locator
        val found = runCatching { locator.find() }
        return buildJsonObject {
            put(
                "browser",
                found.getOrNull()?.let { browser ->
                    buildJsonObject {
                        put("name", browser.name)
                        put("path", browser.executable.absolutePath)
                    }
                } ?: JsonNull,
            )
            put("configuredPath", runCatching { locator.configuredPath() }.getOrNull())
            put("error", found.exceptionOrNull()?.let { it.message ?: it.javaClass.simpleName })
            put("session", runtime.browserSessions.current()?.let(::sessionJson) ?: JsonNull)
        }
    }

    private fun sessionJson(session: SessionInfo): JsonObject = buildJsonObject {
        put("id", session.id)
        put("state", session.state.name.lowercase())
        put("url", session.url)
        put("host", session.host)
        put("purpose", session.purpose.name.lowercase())
        put("finishesItself", session.finishesItself)
        put("error", session.error)
    }

    private fun localExtensionJson(local: LocalSource): JsonObject = extensionJson(
        LocalSource.PACKAGE_NAME,
        LocalSource.NAME,
        versionName = "1.0",
        versionCode = 1L,
        apkPath = null,
        loaded = null,
        builtInSources = listOf(local),
    )

    private fun extensionJson(
        packageName: String,
        label: String,
        versionName: String,
        versionCode: Long,
        apkPath: String?,
        loaded: LoadedExtension?,
        isNsfw: Boolean = loaded?.isNsfw ?: false,
        builtInSources: List<Source>? = null,
    ): JsonObject = buildJsonObject {
        put("packageName", packageName)
        put("label", label)
        put("versionName", versionName)
        put("versionCode", versionCode)
        if (apkPath != null) put("apkPath", apkPath)
        put("loaded", loaded != null || builtInSources != null)
        put("builtIn", builtInSources != null)
        put("isNsfw", isNsfw)
        put(
            "sources",
            buildJsonArray {
                (builtInSources ?: loaded?.sources)?.forEach { src ->
                    add(
                        buildJsonObject {
                            put("id", src.id.toString())
                            put("name", src.name)
                            put("lang", src.lang)
                            put("supportsLatest", (src as? CatalogueSource)?.supportsLatest ?: false)
                            put("isConfigurable", src is ConfigurableSource)
                            // An extension's getter may throw.
                            runCatching { (src as? HttpSource)?.baseUrl }.getOrNull()
                                ?.takeIf { it.toHttpUrlOrNull() != null }
                                ?.let { put("homeUrl", it) }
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

    /** The title a request is about, with the memo the source gave it earlier. */
    private fun mangaRequest(params: JsonObject): SManga = SManga.create().apply {
        url = params.reqStr("mangaUrl")
        title = params.optStr("title").orEmpty()
        (params["memo"] as? JsonObject)?.let { memo = it }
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
        if (m.memo.isNotEmpty()) put("memo", m.memo)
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
                        p.summary?.toString()?.takeIf(String::isNotBlank)?.let { put("summary", it) }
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

    private fun formatSummary(raw: String?, value: String?): String? {
        if (raw == null) return null
        return if (raw.contains("%s")) raw.replace("%s", value.orEmpty()) else raw
    }

    private fun serializePreference(p: Preference, sp: android.content.SharedPreferences): JsonObject =
        buildJsonObject {
            put("key", p.key)
            put("title", p.title?.toString().orEmpty())
            put("enabled", p.isEnabled)
            val summary: String? = when (p) {
                is SwitchPreferenceCompat -> {
                    put("type", "SWITCH")
                    val def = p.defaultValue as? Boolean ?: p.isChecked
                    val checked = sp.getBoolean(p.key, def)
                    put("boolValue", checked)
                    p.summary?.toString()?.takeIf(String::isNotBlank)
                        ?: (if (checked) p.summaryOn else p.summaryOff)?.toString()
                }
                is CheckBoxPreference -> {
                    put("type", "CHECKBOX")
                    val def = p.defaultValue as? Boolean ?: p.isChecked
                    val checked = sp.getBoolean(p.key, def)
                    put("boolValue", checked)
                    p.summary?.toString()?.takeIf(String::isNotBlank)
                        ?: (if (checked) p.summaryOn else p.summaryOff)?.toString()
                }
                is ListPreference -> {
                    put("type", "LIST")
                    val def = p.defaultValue as? String ?: p.value
                    val cur = sp.getString(p.key, def).orEmpty()
                    put("stringValue", cur)
                    put("entries", buildJsonArray { p.entries?.forEach { add(JsonPrimitive(it.toString())) } })
                    put("entryValues", buildJsonArray { p.entryValues?.forEach { add(JsonPrimitive(it.toString())) } })
                    val idx = p.entryValues?.indexOfFirst { it.toString() == cur } ?: -1
                    val label = if (idx >= 0) p.entries?.getOrNull(idx)?.toString() else null
                    formatSummary(p.summary?.toString(), label ?: cur)
                }
                is MultiSelectListPreference -> {
                    put("type", "MULTI_SELECT")
                    val def = (p.defaultValue as? Set<*>)?.map { it.toString() }?.toSet() ?: p.values
                    val cur = sp.getStringSet(p.key, def).orEmpty()
                    put("stringSet", buildJsonArray { cur.forEach { add(JsonPrimitive(it)) } })
                    put("entries", buildJsonArray { p.entries?.forEach { add(JsonPrimitive(it.toString())) } })
                    put("entryValues", buildJsonArray { p.entryValues?.forEach { add(JsonPrimitive(it.toString())) } })
                    p.summary?.toString()
                }
                is EditTextPreference -> {
                    put("type", "EDIT_TEXT")
                    val def = p.defaultValue as? String ?: p.text
                    val cur = sp.getString(p.key, def).orEmpty()
                    put("stringValue", cur)
                    p.summary?.toString()?.takeIf(String::isNotBlank)?.let { formatSummary(it, cur) }
                        ?: p.dialogMessage?.toString()
                }
                else -> {
                    put("type", "INFO")
                    put("clickable", p.onPreferenceClickListener != null)
                    p.summary?.toString()
                }
            }
            summary?.takeIf(String::isNotBlank)?.let { put("summary", it) }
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
