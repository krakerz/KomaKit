package rie_zel.komakit.desktop.plugin

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import okhttp3.OkHttpClient
import okhttp3.Request
import rie_zel.komakit.desktop.apk.ApkInstaller
import rie_zel.komakit.desktop.apk.ApkMetadata
import rie_zel.komakit.desktop.apk.ApkParser
import rie_zel.komakit.desktop.apk.ApkValidationException
import rie_zel.komakit.desktop.apk.ServiceMetadata
import rie_zel.komakit.desktop.moveOver
import rie_zel.komakit.desktop.network.saveTo
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.PluginContract
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.PluginPlatform
import rie_zel.komakit.plugin.api.ipc.PluginErrors
import rie_zel.komakit.plugin.api.ipc.PluginJson
import rie_zel.komakit.plugin.api.ipc.PluginMethods
import rie_zel.komakit.plugin.api.ipc.SettingsChangedArgs
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingValue
import rie_zel.komakit.plugin.api.model.SettingsSchema
import java.io.File
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

@Serializable
data class CachedPluginDescriptor(
    val apkSha256: String,
    val descriptor: PluginDescriptor,
)

@Serializable
data class PluginHostState(
    val trustedSigners: Map<String, String> = emptyMap(),
    val enabled: Set<String> = emptySet(),
    val descriptors: Map<String, CachedPluginDescriptor> = emptyMap(),
    val settings: Map<String, Map<String, SettingValue>> = emptyMap(),
)

@Serializable
data class DesktopPluginInfo(
    val packageName: String,
    val id: String,
    val name: String,
    val versionName: String,
    val versionCode: Long,
    val description: String,
    val serviceName: String,
    val apiVersion: Int?,
    val apiCompatible: Boolean,
    val capabilities: List<String>,
    val contentTypes: List<String>,
    val platforms: List<String>,
    val prefetchChapterPages: Boolean,
    val signerSha256: String,
    val trusted: Boolean,
    val enabled: Boolean,
    val active: Boolean,
    val updatable: Boolean,
    val loadError: String? = null,
)

data class ManagedCallResult(
    val resultJson: String,
    val payloadPath: String?,
)

class DesktopPluginManager(
    private val homeDir: File,
    private val pluginLoader: DesktopPluginLoader,
    private val networkClient: OkHttpClient,
    private val updateChecker: DesktopPluginUpdateChecker = DesktopPluginUpdateChecker(networkClient),
) {
    private val installer = ApkInstaller(File(homeDir, "plugin-store"))
    private val payloadCacheDir = File(homeDir, "plugin-cache").apply { mkdirs() }
    private val stateFile = File(homeDir, "plugins-state.json")

    private val stateLock = Any()
    private val pkgMutexes = ConcurrentHashMap<String, Mutex>()
    private val activePlugins = ConcurrentHashMap<String, LoadedPlugin>()
    private val loadErrors = ConcurrentHashMap<String, String>()

    @Volatile
    private var state: PluginHostState = loadState()

    private fun pkgMutex(packageName: String): Mutex =
        pkgMutexes.computeIfAbsent(packageName) { Mutex() }

    private fun loadState(): PluginHostState {
        if (!stateFile.isFile) return PluginHostState()
        return runCatching {
            PluginJson.decodeFromString(PluginHostState.serializer(), stateFile.readText(Charsets.UTF_8))
        }.getOrElse { PluginHostState() }
    }

    private fun updateState(transform: (PluginHostState) -> PluginHostState): PluginHostState = synchronized(stateLock) {
        val next = transform(state)
        state = next
        saveStateLocked(next)
        next
    }

    private fun saveStateLocked(next: PluginHostState) {
        stateFile.parentFile?.mkdirs()
        val tmp = File(stateFile.parentFile, "${stateFile.name}.part")
        try {
            tmp.writeText(PluginJson.encodeToString(PluginHostState.serializer(), next), Charsets.UTF_8)
            tmp.moveOver(stateFile)
        } finally {
            if (tmp.exists()) tmp.delete()
        }
    }

    private fun findPluginService(meta: ApkMetadata): ServiceMetadata? =
        meta.services.firstOrNull { it.exported && PluginContract.ACTION_BIND in it.intentActions }

    private fun primarySigner(meta: ApkMetadata): String = meta.signerSha256.lastOrNull().orEmpty()

    private fun splitList(raw: String?): List<String> =
        raw?.split(',')?.map { it.trim() }?.filter { it.isNotEmpty() }.orEmpty()

    private fun parseCapabilities(raw: String?): Set<Capability> =
        splitList(raw).mapNotNull(Capability::fromWire).toSet()

    private fun parseContentTypes(raw: String?): Set<ContentType> =
        splitList(raw).mapNotNull(ContentType::fromWire).toSet()
            .ifEmpty { setOf(ContentType.MANGA, ContentType.WEBTOON) }

    private fun parsePlatforms(raw: String?): Set<PluginPlatform> =
        splitList(raw).mapNotNull(PluginPlatform::fromWire).toSet()
            .ifEmpty { setOf(PluginPlatform.ANDROID) }

    private fun isApiCompatible(apiVersion: Int?): Boolean =
        apiVersion != null && apiVersion in PluginContract.MIN_SUPPORTED_API_VERSION..PluginContract.API_VERSION

    private fun decodeDescriptor(raw: String, manifestPlatforms: Set<PluginPlatform>): PluginDescriptor {
        val decoded = PluginJson.decodeFromString(PluginDescriptor.serializer(), raw)
        val hasPlatforms = runCatching {
            PluginJson.parseToJsonElement(raw).jsonObject.containsKey("platforms")
        }.getOrDefault(false)
        return if (hasPlatforms) decoded else decoded.copy(platforms = manifestPlatforms)
    }

    private fun defaultsFromSchema(schema: SettingsSchema): Map<String, SettingValue> = buildMap {
        for (item in schema.items) {
            when (item) {
                is SettingItem.Toggle -> put(item.key, SettingValue.Bool(item.default))
                is SettingItem.Text -> put(item.key, SettingValue.Str(item.default))
                is SettingItem.Choice -> put(item.key, SettingValue.Str(item.default))
                is SettingItem.Slider -> put(item.key, SettingValue.Num(item.default.toDouble()))
                is SettingItem.Header -> {}
            }
        }
    }

    private suspend fun pushSettingsLocked(loaded: LoadedPlugin, packageName: String) {
        val schemaRaw = loaded.call(PluginMethods.SETTINGS_SCHEMA, PluginMethods.EMPTY_JSON).resultJson
        val schema = PluginJson.decodeFromString(SettingsSchema.serializer(), schemaRaw)
        val overrides = state.settings[packageName].orEmpty()
        val merged = defaultsFromSchema(schema) + overrides
        loaded.call(
            PluginMethods.SETTINGS_CHANGED,
            PluginJson.encodeToString(SettingsChangedArgs.serializer(), SettingsChangedArgs(merged)),
        )
    }

    private suspend fun activateLocked(packageName: String, meta: ApkMetadata): LoadedPlugin {
        activePlugins[packageName]?.let { return it }
        val apkFile = installer.getInstalledApkFile(packageName)
            ?: throw ApkValidationException("Plugin APK not installed: $packageName")
        val service = findPluginService(meta)
            ?: throw ApkValidationException("No exported ${PluginContract.ACTION_BIND} service in $packageName")
        val manifestPlatforms = parsePlatforms(service.metaData[PluginContract.META_PLATFORMS])

        val loaded = withContext(Dispatchers.IO) { pluginLoader.load(apkFile) }
        try {
            val apiVersion = loaded.apiVersion()
            if (!isApiCompatible(apiVersion)) {
                throw ApkValidationException(
                    "Incompatible plugin API version $apiVersion for $packageName " +
                        "(supported ${PluginContract.MIN_SUPPORTED_API_VERSION}..${PluginContract.API_VERSION})",
                )
            }
            val descriptor = decodeDescriptor(loaded.describeJson(), manifestPlatforms)
            updateState { prev ->
                prev.copy(descriptors = prev.descriptors + (packageName to CachedPluginDescriptor(meta.sha256, descriptor)))
            }
            loaded.call(PluginMethods.ON_ENABLE, PluginMethods.EMPTY_JSON)
            if (Capability.SETTINGS in descriptor.capabilities) {
                pushSettingsLocked(loaded, packageName)
            }
            activePlugins[packageName] = loaded
            loadErrors.remove(packageName)
            return loaded
        } catch (t: Throwable) {
            loadErrors[packageName] = t.message ?: t.javaClass.simpleName
            loaded.close()
            throw t
        }
    }

    private suspend fun deactivateLocked(packageName: String) {
        val loaded = activePlugins.remove(packageName) ?: return
        runCatching {
            withTimeoutOrNull(2_000) {
                loaded.call(PluginMethods.ON_DISABLE, PluginMethods.EMPTY_JSON)
            }
        }
        loaded.close()
    }

    private fun buildInfo(meta: ApkMetadata): DesktopPluginInfo {
        val pkg = meta.packageName
        val service = findPluginService(meta)
        val svcMeta = service?.metaData.orEmpty()
        val signer = primarySigner(meta)
        val cur = state
        val trusted = signer.isNotEmpty() && cur.trustedSigners[pkg] == signer
        val enabled = trusted && pkg in cur.enabled
        val cached = cur.descriptors[pkg]?.takeIf { it.apkSha256 == meta.sha256 }?.descriptor

        val apiVersion = cached?.apiVersion ?: svcMeta[PluginContract.META_API_VERSION]?.toIntOrNull()
        val capabilities = cached?.capabilities ?: parseCapabilities(svcMeta[PluginContract.META_CAPABILITIES])
        val contentTypes = cached?.contentTypes ?: parseContentTypes(svcMeta[PluginContract.META_CONTENT_TYPES])
        val platforms = cached?.platforms ?: parsePlatforms(svcMeta[PluginContract.META_PLATFORMS])
        val prefetch = cached?.prefetchChapterPages
            ?: svcMeta[PluginContract.META_PREFETCH_CHAPTER_PAGES].equals("true", ignoreCase = true)

        return DesktopPluginInfo(
            packageName = pkg,
            id = cached?.id ?: pkg,
            name = cached?.name?.ifBlank { meta.label } ?: meta.label,
            versionName = meta.versionName,
            versionCode = meta.versionCode,
            description = cached?.description?.ifBlank { svcMeta[PluginContract.META_DESCRIPTION].orEmpty() }
                ?: svcMeta[PluginContract.META_DESCRIPTION].orEmpty(),
            serviceName = service?.name.orEmpty(),
            apiVersion = apiVersion,
            apiCompatible = isApiCompatible(apiVersion),
            capabilities = capabilities.map(Capability::wireName).sorted(),
            contentTypes = contentTypes.map(ContentType::wireName).sorted(),
            platforms = platforms.map(PluginPlatform::wireName).sorted(),
            prefetchChapterPages = prefetch,
            signerSha256 = signer,
            trusted = trusted,
            enabled = enabled,
            active = activePlugins.containsKey(pkg),
            updatable = updateChecker.isUpdatable(pkg),
            loadError = loadErrors[pkg],
        )
    }

    private fun infoFor(packageName: String): DesktopPluginInfo {
        val meta = installer.getInstalled(packageName)
            ?: throw ApkValidationException("Plugin not installed: $packageName")
        return buildInfo(meta)
    }

    suspend fun list(): List<DesktopPluginInfo> {
        val installed = withContext(Dispatchers.IO) { installer.listInstalled() }
        val results = mutableListOf<DesktopPluginInfo>()
        for (meta in installed) {
            val pkg = meta.packageName
            val service = findPluginService(meta) ?: continue
            val signer = primarySigner(meta)
            val cur = state
            val trusted = signer.isNotEmpty() && cur.trustedSigners[pkg] == signer
            val enabled = trusted && pkg in cur.enabled
            val apiVersion = cur.descriptors[pkg]?.takeIf { it.apkSha256 == meta.sha256 }?.descriptor?.apiVersion
                ?: service.metaData[PluginContract.META_API_VERSION]?.toIntOrNull()
            if (trusted && enabled && isApiCompatible(apiVersion) && !activePlugins.containsKey(pkg) && !loadErrors.containsKey(pkg)) {
                pkgMutex(pkg).withLock {
                    val fresh = state
                    val stillTrusted = signer.isNotEmpty() && fresh.trustedSigners[pkg] == signer
                    if (stillTrusted && pkg in fresh.enabled && !activePlugins.containsKey(pkg) && !loadErrors.containsKey(pkg)) {
                        runCatching { activateLocked(pkg, meta) }
                            .onFailure { loadErrors[pkg] = it.message ?: it.javaClass.simpleName }
                    }
                }
            }
            results.add(buildInfo(meta))
        }
        return results.sortedWith(compareBy({ it.name.lowercase() }, { it.packageName }))
    }

    suspend fun install(apkFile: File): DesktopPluginInfo {
        val parsed = withContext(Dispatchers.IO) { ApkParser.parse(apkFile) }
        if (findPluginService(parsed) == null) {
            throw ApkValidationException(
                "APK ${parsed.packageName} does not declare an exported ${PluginContract.ACTION_BIND} service",
            )
        }
        val pkg = parsed.packageName
        return pkgMutex(pkg).withLock {
            val installedMeta = withContext(Dispatchers.IO) {
                installer.install(apkFile, beforeReplace = { meta ->
                    runBlocking { deactivateLocked(meta.packageName) }
                })
            }
            loadErrors.remove(pkg)
            val signer = primarySigner(installedMeta)
            val cur = state
            val trusted = signer.isNotEmpty() && cur.trustedSigners[pkg] == signer
            if (trusted && pkg in cur.enabled) {
                runCatching { activateLocked(pkg, installedMeta) }
                    .onFailure { loadErrors[pkg] = it.message ?: it.javaClass.simpleName }
            }
            buildInfo(installedMeta)
        }
    }

    suspend fun installFromUrl(
        packageName: String,
        url: String,
        allowHttpForTests: Boolean = false,
    ): DesktopPluginInfo {
        require(url.startsWith("https://", ignoreCase = true) || allowHttpForTests) {
            "Refusing to download a plugin over plain http, use https: $url"
        }
        val tmp = File(payloadCacheDir, "dl-${UUID.randomUUID()}.apk")
        try {
            withContext(Dispatchers.IO) {
                val req = Request.Builder().url(url).build()
                networkClient.newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) error("Download failed: HTTP ${resp.code} for $url")
                    if (!allowHttpForTests) {
                        require(resp.request.url.isHttps) {
                            "Refusing redirect to plain http: ${resp.request.url}"
                        }
                    }
                    resp.body.saveTo(tmp, MAX_APK_BYTES)
                }
            }
            val parsed = withContext(Dispatchers.IO) { ApkParser.parse(tmp) }
            if (parsed.packageName != packageName) {
                throw ApkValidationException(
                    "Downloaded APK package mismatch: expected $packageName, got ${parsed.packageName}",
                )
            }
            return install(tmp)
        } finally {
            if (tmp.exists()) tmp.delete()
        }
    }

    suspend fun uninstall(packageName: String): Boolean = pkgMutex(packageName).withLock {
        deactivateLocked(packageName)
        loadErrors.remove(packageName)
        val removed = withContext(Dispatchers.IO) { installer.uninstall(packageName) }
        updateState { prev ->
            prev.copy(
                trustedSigners = prev.trustedSigners - packageName,
                enabled = prev.enabled - packageName,
                descriptors = prev.descriptors - packageName,
                settings = prev.settings - packageName,
            )
        }
        withContext(Dispatchers.IO) {
            File(payloadCacheDir, packageName).deleteRecursively()
            File(homeDir, "plugins/$packageName").deleteRecursively()
        }
        removed
    }

    suspend fun setTrust(packageName: String, trusted: Boolean): DesktopPluginInfo = pkgMutex(packageName).withLock {
        val meta = withContext(Dispatchers.IO) { installer.getInstalled(packageName) }
            ?: throw ApkValidationException("Plugin not installed: $packageName")
        val signer = primarySigner(meta)
        if (trusted) {
            require(signer.isNotEmpty()) { "Plugin APK has no verified signature: $packageName" }
            updateState { prev ->
                prev.copy(trustedSigners = prev.trustedSigners + (packageName to signer))
            }
            val hasCached = state.descriptors[packageName]?.apkSha256 == meta.sha256
            if (packageName in state.enabled) {
                activateLocked(packageName, meta)
            } else if (!hasCached) {
                val apkFile = installer.getInstalledApkFile(packageName)
                    ?: throw ApkValidationException("Plugin APK not installed: $packageName")
                val service = findPluginService(meta)
                val manifestPlatforms = parsePlatforms(service?.metaData?.get(PluginContract.META_PLATFORMS))
                val temp = withContext(Dispatchers.IO) { pluginLoader.load(apkFile) }
                try {
                    val descriptor = decodeDescriptor(temp.describeJson(), manifestPlatforms)
                    updateState { prev ->
                        prev.copy(
                            descriptors = prev.descriptors + (packageName to CachedPluginDescriptor(meta.sha256, descriptor)),
                        )
                    }
                } finally {
                    temp.close()
                }
            }
        } else {
            deactivateLocked(packageName)
            loadErrors.remove(packageName)
            updateState { prev ->
                prev.copy(
                    trustedSigners = prev.trustedSigners - packageName,
                    enabled = prev.enabled - packageName,
                )
            }
        }
        buildInfo(meta)
    }

    suspend fun setEnabled(packageName: String, enabled: Boolean): DesktopPluginInfo = pkgMutex(packageName).withLock {
        val meta = withContext(Dispatchers.IO) { installer.getInstalled(packageName) }
            ?: throw ApkValidationException("Plugin not installed: $packageName")
        val info = buildInfo(meta)
        if (enabled) {
            require(info.trusted) { "Plugin must be trusted before enabling: $packageName" }
            require(info.apiCompatible) { "Plugin API version is incompatible: $packageName" }
            updateState { prev -> prev.copy(enabled = prev.enabled + packageName) }
            try {
                activateLocked(packageName, meta)
            } catch (t: Throwable) {
                updateState { prev -> prev.copy(enabled = prev.enabled - packageName) }
                throw t
            }
        } else {
            updateState { prev -> prev.copy(enabled = prev.enabled - packageName) }
            loadErrors.remove(packageName)
            deactivateLocked(packageName)
        }
        buildInfo(meta)
    }

    private suspend fun <T> withTrustedPluginLocked(packageName: String, block: suspend (LoadedPlugin) -> T): T {
        val meta = withContext(Dispatchers.IO) { installer.getInstalled(packageName) }
            ?: throw ApkValidationException("Plugin not installed: $packageName")
        val info = buildInfo(meta)
        require(info.trusted) { "Plugin is not trusted: $packageName" }
        val active = activePlugins[packageName]
        if (active != null) return block(active)
        val apkFile = installer.getInstalledApkFile(packageName)
            ?: throw ApkValidationException("Plugin APK not installed: $packageName")
        val temp = withContext(Dispatchers.IO) { pluginLoader.load(apkFile) }
        return try {
            block(temp)
        } finally {
            temp.close()
        }
    }

    suspend fun settingsSchema(packageName: String): JsonObject = pkgMutex(packageName).withLock {
        withTrustedPluginLocked(packageName) { loaded ->
            val raw = loaded.call(PluginMethods.SETTINGS_SCHEMA, PluginMethods.EMPTY_JSON).resultJson
            val schema = PluginJson.decodeFromString(SettingsSchema.serializer(), raw)
            val merged = defaultsFromSchema(schema) + state.settings[packageName].orEmpty()
            buildJsonObject {
                put("schema", PluginJson.encodeToJsonElement(SettingsSchema.serializer(), schema))
                put(
                    "values",
                    PluginJson.encodeToJsonElement(
                        MapSerializer(String.serializer(), SettingValue.serializer()),
                        merged,
                    ),
                )
            }
        }
    }

    suspend fun setSetting(packageName: String, key: String, value: SettingValue): JsonObject =
        pkgMutex(packageName).withLock {
            val updated = updateState { prev ->
                val curMap = prev.settings[packageName].orEmpty()
                prev.copy(settings = prev.settings + (packageName to (curMap + (key to value))))
            }
            val active = activePlugins[packageName]
            val values = if (active != null) {
                val raw = active.call(PluginMethods.SETTINGS_SCHEMA, PluginMethods.EMPTY_JSON).resultJson
                val schema = PluginJson.decodeFromString(SettingsSchema.serializer(), raw)
                val merged = defaultsFromSchema(schema) + updated.settings[packageName].orEmpty()
                active.call(
                    PluginMethods.SETTINGS_CHANGED,
                    PluginJson.encodeToString(SettingsChangedArgs.serializer(), SettingsChangedArgs(merged)),
                )
                merged
            } else {
                updated.settings[packageName].orEmpty()
            }
            buildJsonObject {
                put(
                    "values",
                    PluginJson.encodeToJsonElement(
                        MapSerializer(String.serializer(), SettingValue.serializer()),
                        values,
                    ),
                )
            }
        }

    suspend fun clearCache(packageName: String?): JsonObject {
        if (packageName == null) {
            clearPayloadCacheDir()
            for ((_, loaded) in activePlugins) {
                runCatching { loaded.call(PluginMethods.CLEAR_CACHE, PluginMethods.EMPTY_JSON) }
            }
            return buildJsonObject {
                put("cleared", true)
                put("notSupported", false)
            }
        }
        return pkgMutex(packageName).withLock {
            withContext(Dispatchers.IO) {
                File(payloadCacheDir, packageName).deleteRecursively()
            }
            try {
                withTrustedPluginLocked(packageName) { loaded ->
                    loaded.call(PluginMethods.CLEAR_CACHE, PluginMethods.EMPTY_JSON)
                }
                buildJsonObject {
                    put("cleared", true)
                    put("notSupported", false)
                }
            } catch (e: PluginCallException) {
                if (e.code == PluginErrors.NOT_SUPPORTED) {
                    buildJsonObject {
                        put("cleared", false)
                        put("notSupported", true)
                    }
                } else {
                    throw e
                }
            }
        }
    }

    suspend fun checkUpdate(packageName: String): DesktopPluginReleaseCheck {
        val meta = withContext(Dispatchers.IO) { installer.getInstalled(packageName) }
            ?: return DesktopPluginReleaseCheck(supported = updateChecker.isUpdatable(packageName))
        return updateChecker.checkUpdate(packageName, meta.versionCode)
    }

    suspend fun call(
        packageName: String,
        method: String,
        argsJson: String,
        imagePath: String? = null,
        callId: String? = null,
    ): ManagedCallResult {
        val loaded = activePlugins[packageName] ?: pkgMutex(packageName).withLock {
            activePlugins[packageName]?.let { return@withLock it }
            val meta = withContext(Dispatchers.IO) { installer.getInstalled(packageName) }
                ?: throw ApkValidationException("Plugin not installed: $packageName")
            val info = buildInfo(meta)
            require(info.trusted) { "Plugin is not trusted: $packageName" }
            require(info.enabled) { "Plugin is not enabled: $packageName" }
            activateLocked(packageName, meta)
        }
        val effectiveCallId = callId ?: UUID.randomUUID().toString()
        val res = loaded.call(method, argsJson, imagePath?.let(::File), effectiveCallId)
        val payloadPath = res.payloadBytes?.takeIf { it.isNotEmpty() }?.let { bytes ->
            writePayload(packageName, bytes)
        }
        return ManagedCallResult(res.resultJson, payloadPath)
    }

    fun writePayload(packageName: String, bytes: ByteArray): String {
        val dir = File(payloadCacheDir, packageName).apply { mkdirs() }
        val sha = ApkParser.sha256Hex(bytes)
        val target = File(dir, "$sha.bin")
        if (!target.exists()) {
            val tmp = File(dir, "$sha.bin.part-${UUID.randomUUID()}")
            try {
                tmp.writeBytes(bytes)
                tmp.moveOver(target)
            } finally {
                if (tmp.exists()) tmp.delete()
            }
        }
        return target.absolutePath
    }

    fun cancel(packageName: String, callId: String) {
        activePlugins[packageName]?.cancel(callId)
    }

    fun clearPayloadCacheDir(): Long {
        var removed = 0L
        if (payloadCacheDir.isDirectory) {
            payloadCacheDir.walkBottomUp().forEach { file ->
                if (file != payloadCacheDir) {
                    val size = if (file.isFile) file.length() else 0L
                    if (file.delete()) removed += size
                }
            }
        }
        payloadCacheDir.mkdirs()
        return removed
    }

    fun close() {
        runBlocking {
            val pkgs = activePlugins.keys.toList()
            for (pkg in pkgs) {
                deactivateLocked(pkg)
            }
        }
    }

    companion object {
        private const val MAX_APK_BYTES = 200L * 1024 * 1024
    }
}
