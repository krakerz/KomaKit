package rie_zel.komakit.plugin.host

import io.kotest.matchers.shouldBe
import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.PluginCapabilities
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.PluginException
import rie_zel.komakit.plugin.api.ipc.PluginErrors
import rie_zel.komakit.plugin.api.ipc.PluginMethods
import rie_zel.komakit.plugin.api.ipc.PluginTransport
import rie_zel.komakit.plugin.api.ipc.WireResult
import rie_zel.komakit.plugin.api.model.PageImage

class PluginHostCacheTest {

    @Test
    fun `bundled active plugin clears cache`() = runTest {
        var cleared = 0
        val plugin = object : KomaKitPlugin {
            override val descriptor = PluginDescriptor("bundled.demo", "Demo")
            override val capabilities = PluginCapabilities()
            override suspend fun clearCache() {
                cleared++
            }
        }
        val entry = PluginEntry(
            descriptor = plugin.descriptor,
            origin = PluginOrigin.Bundled,
            enabled = true,
            trust = TrustState.NOT_REQUIRED,
            status = PluginStatus.Ready,
        )

        val result = clearPluginCache(
            entry = entry,
            bundledPlugin = { plugin },
            transportFor = { error("Should not bind external transport") },
        )

        result shouldBe ClearCacheResult.Cleared
        cleared shouldBe 1
    }

    @Test
    fun `inactive plugin returns Unavailable without calling plugin`() = runTest {
        var called = false
        val entry = PluginEntry(
            descriptor = PluginDescriptor("ext.disabled", "Disabled"),
            origin = PluginOrigin.External("pkg.ext", "svc", 1, "sha1"),
            enabled = false,
            trust = TrustState.TRUSTED,
            status = PluginStatus.Ready,
        )

        val result = clearPluginCache(
            entry = entry,
            bundledPlugin = { null },
            transportFor = {
                called = true
                error("Should not bind")
            },
        )

        result shouldBe ClearCacheResult.Unavailable
        called shouldBe false
    }

    @Test
    fun `external active plugin calls CLEAR_CACHE method`() = runTest {
        var calledMethod: String? = null
        var calledArgs: String? = null
        val transport = object : PluginTransport {
            override suspend fun call(method: String, argsJson: String, input: PageImage?): WireResult {
                calledMethod = method
                calledArgs = argsJson
                return WireResult(PluginMethods.EMPTY_JSON)
            }
        }

        val result = clearPluginCache(
            entry = externalEntry("ext.ok"),
            bundledPlugin = { null },
            transportFor = { transport },
        )

        result shouldBe ClearCacheResult.Cleared
        calledMethod shouldBe PluginMethods.CLEAR_CACHE
        calledArgs shouldBe PluginMethods.EMPTY_JSON
    }

    @Test
    fun `external plugin returning NOT_SUPPORTED yields NotSupported gracefully`() = runTest {
        val remoteNotSupported = object : PluginTransport {
            override suspend fun call(method: String, argsJson: String, input: PageImage?): WireResult {
                throw PluginException.Remote(PluginErrors.NOT_SUPPORTED, "Unknown method")
            }
        }
        val localNotSupported = object : PluginTransport {
            override suspend fun call(method: String, argsJson: String, input: PageImage?): WireResult {
                throw PluginException.NotSupported(method)
            }
        }

        clearPluginCache(externalEntry("ext.old"), { null }, { remoteNotSupported }) shouldBe ClearCacheResult.NotSupported
        clearPluginCache(externalEntry("ext.old2"), { null }, { localNotSupported }) shouldBe ClearCacheResult.NotSupported
    }

    @Test
    fun `external plugin failing with other error yields Failed`() = runTest {
        val failing = object : PluginTransport {
            override suspend fun call(method: String, argsJson: String, input: PageImage?): WireResult {
                throw PluginException.Disconnected()
            }
        }

        clearPluginCache(externalEntry("ext.err"), { null }, { failing }) shouldBe ClearCacheResult.Failed
    }

    private fun externalEntry(id: String) = PluginEntry(
        descriptor = PluginDescriptor(id, id),
        origin = PluginOrigin.External("pkg.$id", "svc", 1, "sha1"),
        enabled = true,
        trust = TrustState.TRUSTED,
        status = PluginStatus.Ready,
    )
}
