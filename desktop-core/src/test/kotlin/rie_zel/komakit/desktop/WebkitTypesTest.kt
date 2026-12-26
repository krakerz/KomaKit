package rie_zel.komakit.desktop

import android.content.DesktopContext
import android.graphics.Bitmap
import android.net.Uri
import android.webkit.ConsoleMessage
import android.webkit.ConsoleMessage.MessageLevel
import android.webkit.JavascriptInterface
import android.webkit.URLUtil
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import eu.kanade.tachiyomi.network.NetworkHelper
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotSame
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.io.File
import java.lang.invoke.MethodType
import java.lang.reflect.Modifier

class WebkitTypesTest {

    @TempDir
    lateinit var tempDir: File

    /** `owner name descriptor`, as extension bytecode refers to them. */
    private val usedByExtensions =
        """
            ConsoleMessage lineNumber ()I
            ConsoleMessage message ()Ljava/lang/String;
            ConsoleMessage messageLevel ()Landroid/webkit/ConsoleMessage${'$'}MessageLevel;
            ConsoleMessage sourceId ()Ljava/lang/String;
            ConsoleMessage${'$'}MessageLevel DEBUG Landroid/webkit/ConsoleMessage${'$'}MessageLevel;
            ConsoleMessage${'$'}MessageLevel ERROR Landroid/webkit/ConsoleMessage${'$'}MessageLevel;
            ConsoleMessage${'$'}MessageLevel WARNING Landroid/webkit/ConsoleMessage${'$'}MessageLevel;
            ConsoleMessage${'$'}MessageLevel values ()[Landroid/webkit/ConsoleMessage${'$'}MessageLevel;
            RenderProcessGoneDetail didCrash ()Z
            URLUtil isValidUrl (Ljava/lang/String;)Z
            WebResourceError getDescription ()Ljava/lang/CharSequence;
            WebResourceError getErrorCode ()I
            WebResourceRequest getMethod ()Ljava/lang/String;
            WebResourceRequest getRequestHeaders ()Ljava/util/Map;
            WebResourceRequest getUrl ()Landroid/net/Uri;
            WebResourceRequest isForMainFrame ()Z
            WebResourceResponse <init> (Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;Ljava/util/Map;Ljava/io/InputStream;)V
            WebResourceResponse <init> (Ljava/lang/String;Ljava/lang/String;Ljava/io/InputStream;)V
            WebResourceResponse getData ()Ljava/io/InputStream;
            WebResourceResponse getStatusCode ()I
            WebResourceResponse setData (Ljava/io/InputStream;)V
            WebSettings getBlockNetworkImage ()Z
            WebSettings getLoadWithOverviewMode ()Z
            WebSettings getUseWideViewPort ()Z
            WebSettings setBlockNetworkImage (Z)V
            WebSettings setJavaScriptCanOpenWindowsAutomatically (Z)V
            WebSettings setLoadWithOverviewMode (Z)V
            WebSettings setMixedContentMode (I)V
            WebSettings setSupportMultipleWindows (Z)V
            WebSettings setUseWideViewPort (Z)V
            WebView <init> (Landroid/content/Context;)V
            WebView addJavascriptInterface (Ljava/lang/Object;Ljava/lang/String;)V
            WebView destroy ()V
            WebView evaluateJavascript (Ljava/lang/String;Landroid/webkit/ValueCallback;)V
            WebView getCurrentWebViewPackage ()Landroid/content/pm/PackageInfo;
            WebView getWebViewClassLoader ()Ljava/lang/ClassLoader;
            WebView loadDataWithBaseURL (Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V
            WebView loadUrl (Ljava/lang/String;Ljava/util/Map;)V
            WebView postVisualStateCallback (JLandroid/webkit/WebView${'$'}VisualStateCallback;)V
            WebView setBackgroundColor (I)V
            WebView setLayoutParams (Landroid/view/ViewGroup${'$'}LayoutParams;)V
            WebView setWebChromeClient (Landroid/webkit/WebChromeClient;)V
            WebView setWebViewClient (Landroid/webkit/WebViewClient;)V
            WebView stopLoading ()V
            WebView${'$'}VisualStateCallback <init> ()V
        """.trimIndent().lines()

    private val typesUsedByExtensions =
        """
            ConsoleMessage
            ConsoleMessage${'$'}MessageLevel
            RenderProcessGoneDetail
            URLUtil
            WebResourceError
            WebResourceRequest
            WebResourceResponse
            WebView${'$'}VisualStateCallback
        """.trimIndent().lines()

    private val staticMethods = setOf(
        "ConsoleMessage${'$'}MessageLevel values",
        "URLUtil isValidUrl",
        "WebSettings getDefaultUserAgent",
        "WebView getCurrentWebViewPackage",
        "WebView getWebViewClassLoader",
    )

    private fun webkitClass(name: String): Class<*> = Class.forName("android.webkit.$name")

    /** Null when the member exists as a public one, else what is wrong with it. */
    private fun problemWith(reference: String): String? {
        val (owner, name, descriptor) = reference.split(" ")
        val type = webkitClass(owner)
        if (!descriptor.startsWith("(")) {
            val field = type.fields.find { it.name == name && it.type.descriptorString() == descriptor }
            return if (field != null && Modifier.isStatic(field.modifiers)) null else "$reference: missing field"
        }
        if (name == "<init>") {
            val found = type.constructors.any {
                MethodType.methodType(Void.TYPE, it.parameterTypes).toMethodDescriptorString() == descriptor
            }
            return if (found) null else "$reference: missing constructor"
        }
        val method = type.methods.find {
            it.name == name &&
                MethodType.methodType(it.returnType, it.parameterTypes).toMethodDescriptorString() == descriptor
        } ?: return "$reference: missing method"
        val static = Modifier.isStatic(method.modifiers)
        return when {
            static != ("$owner $name" in staticMethods) -> "$reference: static is $static"
            !static && Modifier.isFinal(method.modifiers) -> "$reference: is final"
            else -> null
        }
    }

    @Test
    fun `all members that extensions refer to exist`() {
        val more = """
            WebSettings getDefaultUserAgent (Landroid/content/Context;)Ljava/lang/String;
            WebSettings getUserAgentString ()Ljava/lang/String;
            WebSettings setUserAgentString (Ljava/lang/String;)V
            WebSettings setJavaScriptEnabled (Z)V
            WebSettings setDomStorageEnabled (Z)V
            WebView getSettings ()Landroid/webkit/WebSettings;
            WebView loadUrl (Ljava/lang/String;)V
            WebViewClient <init> ()V
            WebViewClient onPageStarted (Landroid/webkit/WebView;Ljava/lang/String;Landroid/graphics/Bitmap;)V
            WebViewClient onPageFinished (Landroid/webkit/WebView;Ljava/lang/String;)V
            WebViewClient onLoadResource (Landroid/webkit/WebView;Ljava/lang/String;)V
            WebViewClient shouldInterceptRequest (Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;)Landroid/webkit/WebResourceResponse;
            WebViewClient shouldOverrideUrlLoading (Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;)Z
            WebViewClient shouldOverrideUrlLoading (Landroid/webkit/WebView;Ljava/lang/String;)Z
            WebViewClient onReceivedError (Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;Landroid/webkit/WebResourceError;)V
            WebViewClient onReceivedHttpError (Landroid/webkit/WebView;Landroid/webkit/WebResourceRequest;Landroid/webkit/WebResourceResponse;)V
            WebViewClient onRenderProcessGone (Landroid/webkit/WebView;Landroid/webkit/RenderProcessGoneDetail;)Z
            WebChromeClient <init> ()V
            WebChromeClient onConsoleMessage (Landroid/webkit/ConsoleMessage;)Z
            WebChromeClient onProgressChanged (Landroid/webkit/WebView;I)V
            ValueCallback onReceiveValue (Ljava/lang/Object;)V
        """.trimIndent().lines()

        assertEquals(emptyList<String>(), (usedByExtensions + more).mapNotNull(::problemWith))
    }

    @Test
    fun `types have the kind extensions were compiled against`() {
        typesUsedByExtensions.forEach { assertTrue(Modifier.isPublic(webkitClass(it).modifiers), it) }
        assertTrue(WebResourceRequest::class.java.isInterface)
        assertTrue(ValueCallback::class.java.isInterface)
        assertTrue(JavascriptInterface::class.java.isAnnotation)
        assertEquals(listOf("TIP", "LOG", "WARNING", "ERROR", "DEBUG"), MessageLevel.entries.map { it.name })
        assertFalse(Modifier.isFinal(WebView::class.java.modifiers))

        class Bridge {
            @JavascriptInterface
            fun call() = Unit
        }
        assertTrue(Bridge::class.java.getMethod("call").isAnnotationPresent(JavascriptInterface::class.java))
    }

    @Test
    fun `the user agent is the extension's own, else the default`() {
        val settings = WebSettings()
        assertEquals(NetworkHelper.DEFAULT_USER_AGENT, settings.getUserAgentString())

        val previous = WebSettings.defaultUserAgentProvider
        try {
            WebSettings.defaultUserAgentProvider = { "browser" }
            assertEquals("browser", settings.getUserAgentString())
            assertEquals("browser", WebSettings.getDefaultUserAgent(DesktopContext(baseDir = tempDir)))

            settings.setUserAgentString("custom")
            assertEquals("custom", settings.getUserAgentString())
            settings.setUserAgentString("")
            assertEquals("browser", settings.getUserAgentString())
            settings.setUserAgentString("custom")
            settings.setUserAgentString(null)
            assertEquals("browser", settings.getUserAgentString())
        } finally {
            WebSettings.defaultUserAgentProvider = previous
        }
    }

    @Test
    fun `WebView keeps settings, clients and interfaces, and ignores calls after destroy`() {
        val webView = WebView(DesktopContext(baseDir = tempDir))
        val client = object : WebViewClient() {
            override fun onPageStarted(view: WebView?, url: String?, favicon: Bitmap?) =
                super.onPageStarted(view, url, null)
        }
        val chrome = WebChromeClient()
        val bridge = Any()

        webView.settings.javaScriptEnabled = true
        webView.setWebViewClient(client)
        webView.setWebChromeClient(chrome)
        webView.addJavascriptInterface(bridge, "bridge")

        assertTrue(webView.settings.javaScriptEnabled)
        assertSame(client, webView.getWebViewClient())
        assertSame(chrome, webView.getWebChromeClient())
        assertEquals(mapOf("bridge" to bridge), webView.javascriptInterfaces)
        webView.setWebViewClient(null)
        assertNotSame(client, webView.getWebViewClient())
        client.onPageStarted(null, null, null)

        webView.destroy()
        webView.loadUrl("https://example.org")
        webView.loadUrl("https://example.org", emptyMap())
        webView.loadDataWithBaseURL(null, "", null, null, null)
        webView.evaluateJavascript("1", null)
        webView.stopLoading()
        webView.destroy()

        assertSame(WebView::class.java.classLoader, WebView.getWebViewClassLoader())
        assertNull(WebView.getCurrentWebViewPackage())
    }

    @Test
    fun `value types return what they were built with`() {
        val message = ConsoleMessage("text", "https://example.org/a.js", 7, MessageLevel.ERROR)
        assertEquals("text", message.message())
        assertEquals("https://example.org/a.js", message.sourceId())
        assertEquals(7, message.lineNumber())
        assertSame(MessageLevel.ERROR, message.messageLevel())

        val body = "x".byteInputStream()
        val short = WebResourceResponse("text/html", "utf-8", body)
        assertSame(body, short.data)
        assertEquals(0, short.statusCode)
        assertNull(short.responseHeaders)
        val replaced = "y".byteInputStream()
        short.data = replaced
        assertSame(replaced, short.data)
        val full = WebResourceResponse("text/html", "utf-8", 404, "Not Found", mapOf("a" to "b"), null)
        assertEquals(404, full.statusCode)
        assertEquals("Not Found", full.reasonPhrase)
        assertEquals(mapOf("a" to "b"), full.responseHeaders)

        val request = object : WebResourceRequest {
            override val url: Uri = Uri.parse("https://example.org/")
            override val method = "GET"
            override val requestHeaders = emptyMap<String, String>()
            override val isForMainFrame = true
        }
        assertNull(WebViewClient().shouldInterceptRequest(null, request))
    }

    @Test
    fun `URLUtil accepts the schemes Android accepts`() {
        listOf("http://a", "HTTPS://a", "file:///a", "about:blank", "javascript:1", "content://a").forEach {
            assertTrue(URLUtil.isValidUrl(it), it)
        }
        listOf(null, "", "example.org", "ftp://a", "http:/a", " https://a").forEach {
            assertFalse(URLUtil.isValidUrl(it), it)
        }
    }
}
