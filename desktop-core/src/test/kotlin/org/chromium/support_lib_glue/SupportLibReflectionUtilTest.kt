package org.chromium.support_lib_glue

import android.content.DesktopContext
import android.webkit.WebSettings
import android.webkit.WebView
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.lang.reflect.InvocationHandler
import java.lang.reflect.Proxy
import java.nio.file.Files

class SupportLibReflectionUtilTest {
    private interface TestFactory {
        fun getSupportedFeatures(): Array<String>
        fun createWebView(webView: WebView): InvocationHandler
        fun getWebkitToCompatConverter(): InvocationHandler
    }

    private interface TestConverter {
        fun convertSettings(settings: WebSettings): InvocationHandler
    }

    private interface TestSettings {
        fun getUserAgentMetadataMap(): Map<String, Any>
        fun setUserAgentMetadataFromMap(map: Map<String, Any>)
    }

    private interface TestProvider {
        fun setAudioMuted(muted: Boolean)
        fun isAudioMuted(): Boolean
        fun getProfile(): InvocationHandler
        fun getJavaScriptWorld(worldName: String): Int
        fun addJavaScriptOnEvent(
            script: String,
            allowedOriginRules: Array<String>,
            event: Int,
            worldName: String,
        ): InvocationHandler
    }

    private interface TestProfile {
        fun getName(): String
        fun addOriginMatchedHeader(headerName: String, headerValue: String, originRules: Set<String>)
        fun clearOriginMatchedHeader(headerName: String, headerValue: String?)
    }

    private interface TestScriptHandler {
        fun remove()
    }

    private inline fun <reified T> proxy(handler: InvocationHandler): T =
        Proxy.newProxyInstance(T::class.java.classLoader, arrayOf(T::class.java), handler) as T

    @AfterEach
    fun tearDown() {
        WebViewProfiles.clearAllForTesting()
    }

    @Test
    fun `reflection bootstrap and proxy round trip across all boundary interfaces`() {
        val factoryClass = Class.forName(
            "org.chromium.support_lib_glue.SupportLibReflectionUtil",
            false,
            WebView.getWebViewClassLoader(),
        )
        val factoryHandler = factoryClass.getDeclaredMethod("createWebViewProviderFactory")
            .invoke(null) as InvocationHandler
        val factory = proxy<TestFactory>(factoryHandler)

        val features = factory.getSupportedFeatures().toSet()
        assertTrue(
            features.containsAll(
                listOf(
                    "USER_AGENT_METADATA",
                    "MUTE_AUDIO",
                    "MULTI_PROFILE",
                    "CUSTOM_REQUEST_HEADERS",
                    "WEB_MESSAGE_LISTENER",
                    "WEB_MESSAGE_ARRAY_BUFFER",
                    "JS_INJECTION_IN_FRAME_AND_WORLD",
                ),
            ),
        )

        val tempDir = Files.createTempDirectory("komakit-glue-unit-").toFile()
        try {
            val webView = WebView(DesktopContext(baseDir = tempDir))
            val converter = proxy<TestConverter>(factory.getWebkitToCompatConverter())
            val settings = proxy<TestSettings>(converter.convertSettings(webView.settings))

            val brands = arrayOf(arrayOf("Chromium", "146", "146.0.0.1"))
            val input = mapOf<String, Any>(
                "BRAND_VERSION_LIST" to brands,
                "FULL_VERSION" to "146.0.0.1",
                "PLATFORM" to "Linux",
                "PLATFORM_VERSION" to "6.12.0",
                "ARCHITECTURE" to "x86",
                "MODEL" to "",
                "BITNESS" to 64,
                "MOBILE" to false,
            )
            settings.setUserAgentMetadataFromMap(input)
            // Mutate caller's array to verify defensive copy.
            brands[0][0] = "Mutated"
            val stored = settings.getUserAgentMetadataMap()
            assertEquals("146.0.0.1", stored["FULL_VERSION"])
            assertEquals("Linux", stored["PLATFORM"])
            @Suppress("UNCHECKED_CAST")
            val storedBrands = stored["BRAND_VERSION_LIST"] as Array<Array<String>>
            assertEquals("Chromium", storedBrands[0][0])

            val provider = proxy<TestProvider>(factory.createWebView(webView))
            provider.setAudioMuted(true)
            assertTrue(provider.isAudioMuted())

            assertEquals(0, provider.getJavaScriptWorld(""))
            val w1 = provider.getJavaScriptWorld("procomic")
            val w2 = provider.getJavaScriptWorld("procomic")
            val w3 = provider.getJavaScriptWorld("other")
            assertTrue(w1 > 0)
            assertEquals(w1, w2)
            assertNotEquals(w1, w3)

            val scriptHandler = proxy<TestScriptHandler>(
                provider.addJavaScriptOnEvent("void 0;", arrayOf("*"), 0, "procomic"),
            )
            scriptHandler.remove()

            val profile = proxy<TestProfile>(provider.getProfile())
            assertEquals("Default", profile.getName())
            profile.addOriginMatchedHeader("X-Requested-With", "XMLHttpRequest", setOf("https://example.com"))
            assertEquals(1, WebViewProfiles.headersFor("Default").size)
            profile.clearOriginMatchedHeader("X-Requested-With", "XMLHttpRequest")
            assertTrue(WebViewProfiles.headersFor("Default").isEmpty())

            webView.destroy()
        } finally {
            tempDir.deleteRecursively()
        }
    }
}
