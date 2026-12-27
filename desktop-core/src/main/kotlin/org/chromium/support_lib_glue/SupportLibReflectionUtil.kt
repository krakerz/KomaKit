@file:Suppress("unused", "UNCHECKED_CAST")

package org.chromium.support_lib_glue

import android.net.Uri
import android.webkit.WebSettings
import android.webkit.WebView
import java.lang.reflect.InvocationHandler
import java.lang.reflect.Method
import java.lang.reflect.Proxy
import java.util.Collections
import java.util.concurrent.ConcurrentHashMap

/** Origin-matched request header registered on a [WebView] profile. */
data class OriginMatchedHeader(val name: String, val value: String, val originRules: Set<String>)

/** Thread-safe store backing `ProfileStoreBoundaryInterface` and `ProfileBoundaryInterface`. */
object WebViewProfiles {
    const val DEFAULT_PROFILE = "Default"
    private val profiles = ConcurrentHashMap<String, MutableList<OriginMatchedHeader>>()

    init {
        profiles.computeIfAbsent(DEFAULT_PROFILE) { Collections.synchronizedList(mutableListOf()) }
    }

    private fun rulesOf(name: String): MutableList<OriginMatchedHeader> =
        profiles.computeIfAbsent(name) { Collections.synchronizedList(mutableListOf()) }

    fun ensure(name: String) {
        rulesOf(name)
    }

    fun getOrNull(name: String): Boolean = profiles.containsKey(name)

    fun allNames(): List<String> = profiles.keys.sorted()

    fun delete(name: String): Boolean = if (name == DEFAULT_PROFILE) false else profiles.remove(name) != null

    fun addOriginMatchedHeader(profileName: String, name: String, value: String, originRules: Set<String>) {
        if (name.isBlank()) return
        val list = rulesOf(profileName)
        synchronized(list) {
            list.removeAll { it.name.equals(name, ignoreCase = true) && it.value == value }
            list.add(OriginMatchedHeader(name, value, originRules.toSet()))
        }
    }

    fun clearOriginMatchedHeader(profileName: String, name: String, value: String?) {
        val list = profiles[profileName] ?: return
        synchronized(list) {
            list.removeAll {
                it.name.equals(name, ignoreCase = true) && (value == null || it.value == value)
            }
        }
    }

    fun clearAllOriginMatchedHeaders(profileName: String) {
        val list = profiles[profileName] ?: return
        synchronized(list) { list.clear() }
    }

    fun headersFor(profileName: String): List<OriginMatchedHeader> {
        val list = profiles[profileName] ?: return emptyList()
        return synchronized(list) { list.toList() }
    }

    internal fun clearAllForTesting() {
        profiles.clear()
        profiles.computeIfAbsent(DEFAULT_PROFILE) { Collections.synchronizedList(mutableListOf()) }
    }
}

/**
 * Pure-[InvocationHandler] implementation of the Chromium WebView support library glue.
 * Extensions resolve this class through [WebView.getWebViewClassLoader] and wrap returned
 * handlers in `Proxy.newProxyInstance` against their own `org.chromium.support_lib_boundary.*`
 * interfaces.
 */
object SupportLibReflectionUtil {
    private val SUPPORTED_FEATURES = arrayOf(
        "USER_AGENT_METADATA",
        "MUTE_AUDIO",
        "MULTI_PROFILE",
        "CUSTOM_REQUEST_HEADERS",
        "WEB_MESSAGE_LISTENER",
        "WEB_MESSAGE_ARRAY_BUFFER",
        "JS_INJECTION_IN_FRAME_AND_WORLD",
    )

    private const val TYPE_STRING = 0
    private const val TYPE_ARRAY_BUFFER = 1

    private interface WebMessageListenerShim {
        fun onPostMessage(
            view: WebView,
            message: InvocationHandler,
            sourceOrigin: Uri,
            isMainFrame: Boolean,
            replyProxy: InvocationHandler,
        )
    }

    private interface ExecuteJavaScriptCallbackShim {
        fun onSuccess(result: String?)
        fun onFailure(error: String?)
    }

    private val dummyListenerProxy: Any = Proxy.newProxyInstance(
        SupportLibReflectionUtil::class.java.classLoader,
        arrayOf(WebMessageListenerShim::class.java),
    ) { _, _, _ -> null }

    private val dummyCallbackProxy: Any = Proxy.newProxyInstance(
        SupportLibReflectionUtil::class.java.classLoader,
        arrayOf(ExecuteJavaScriptCallbackShim::class.java),
    ) { _, _, _ -> null }

    private val onPostMessageMethod: Method = WebMessageListenerShim::class.java.getMethod(
        "onPostMessage",
        WebView::class.java,
        InvocationHandler::class.java,
        Uri::class.java,
        Boolean::class.javaPrimitiveType,
        InvocationHandler::class.java,
    )

    private val onSuccessMethod: Method = ExecuteJavaScriptCallbackShim::class.java.getMethod(
        "onSuccess",
        String::class.java,
    )

    private val onFailureMethod: Method = ExecuteJavaScriptCallbackShim::class.java.getMethod(
        "onFailure",
        String::class.java,
    )

    @JvmStatic
    fun createWebViewProviderFactory(): InvocationHandler = handler("WebViewProviderFactory") { method, args ->
        when (method.name) {
            "getSupportedFeatures" -> SUPPORTED_FEATURES.clone()
            "createWebView" -> createWebViewProvider(args?.getOrNull(0) as WebView)
            "getWebkitToCompatConverter" -> createConverter()
            "getProfileStore" -> createProfileStore()
            else -> null
        }
    }

    private fun createConverter(): InvocationHandler = handler("WebkitToCompatConverter") { method, args ->
        when (method.name) {
            "convertSettings" -> createWebSettings(args?.getOrNull(0) as WebSettings)
            else -> null
        }
    }

    private fun createWebSettings(settings: WebSettings): InvocationHandler =
        handler("WebSettingsBoundary") { method, args ->
            when (method.name) {
                "getUserAgentMetadataMap" -> settings.getUserAgentMetadataInternal()
                "setUserAgentMetadataFromMap" -> {
                    val map = args?.getOrNull(0) as? Map<String, Any>
                    settings.setUserAgentMetadataInternal(map)
                    null
                }
                else -> null
            }
        }

    private fun createProfileStore(): InvocationHandler = handler("ProfileStoreBoundary") { method, args ->
        when (method.name) {
            "getOrCreateProfile" -> {
                val name = args?.getOrNull(0) as? String ?: WebViewProfiles.DEFAULT_PROFILE
                WebViewProfiles.ensure(name)
                createProfile(name)
            }
            "getProfile" -> {
                val name = args?.getOrNull(0) as? String ?: return@handler null
                if (WebViewProfiles.getOrNull(name)) createProfile(name) else null
            }
            "getAllProfileNames" -> WebViewProfiles.allNames()
            "deleteProfile" -> {
                val name = args?.getOrNull(0) as? String ?: return@handler false
                WebViewProfiles.delete(name)
            }
            else -> null
        }
    }

    private fun createProfile(name: String): InvocationHandler = handler("ProfileBoundary($name)") { method, args ->
        when (method.name) {
            "getName" -> name
            "addOriginMatchedHeader" -> {
                val headerName = args?.getOrNull(0) as? String ?: return@handler null
                val headerValue = args.getOrNull(1) as? String ?: ""
                val originRules = (args.getOrNull(2) as? Set<*>)
                    ?.mapNotNull { it as? String }?.toSet() ?: emptySet()
                WebViewProfiles.addOriginMatchedHeader(name, headerName, headerValue, originRules)
                null
            }
            "clearOriginMatchedHeader" -> {
                val headerName = args?.getOrNull(0) as? String ?: return@handler null
                val headerValue = if (args.size >= 2) args[1] as? String else null
                WebViewProfiles.clearOriginMatchedHeader(name, headerName, headerValue)
                null
            }
            "clearAllOriginMatchedHeaders" -> {
                WebViewProfiles.clearAllOriginMatchedHeaders(name)
                null
            }
            else -> null
        }
    }

    private fun createWebViewProvider(webView: WebView): InvocationHandler =
        handler("WebViewProviderBoundary") { method, args ->
            when (method.name) {
                "setAudioMuted" -> {
                    webView.audioMuted = args?.getOrNull(0) as? Boolean ?: false
                    null
                }
                "isAudioMuted" -> webView.audioMuted
                "getProfile" -> {
                    WebViewProfiles.ensure(webView.profileName)
                    createProfile(webView.profileName)
                }
                "setProfile" -> {
                    val name = args?.getOrNull(0) as? String ?: WebViewProfiles.DEFAULT_PROFILE
                    WebViewProfiles.ensure(name)
                    webView.profileName = name
                    null
                }
                "getJavaScriptWorld" -> {
                    val worldName = args?.getOrNull(0) as? String ?: ""
                    webView.getJavaScriptWorldId(worldName)
                }
                "addJavaScriptOnEvent" -> {
                    val script = args?.getOrNull(0) as? String ?: ""
                    val rules = (args?.getOrNull(1) as? Array<*>)
                        ?.mapNotNull { it as? String }?.toTypedArray() ?: emptyArray()
                    val event = args?.getOrNull(2) as? Int ?: 0
                    val worldName = if (args != null && args.size >= 4) args[3] as? String ?: "" else ""
                    val id = webView.addEventScript(script, rules, event, worldName)
                    createScriptHandler(webView, id)
                }
                "addWebMessageListener" -> {
                    val jsObjectName = args?.getOrNull(0) as? String ?: return@handler null
                    val rules = (args.getOrNull(1) as? Array<*>)
                        ?.mapNotNull { it as? String }?.toTypedArray() ?: emptyArray()
                    val listener = args.getOrNull(2) as? InvocationHandler ?: return@handler null
                    val worldName = if (args.size >= 4) args[3] as? String ?: "" else ""
                    webView.addWebMessageListener(jsObjectName, rules, listener, worldName)
                    null
                }
                "removeWebMessageListener" -> {
                    val jsObjectName = args?.getOrNull(0) as? String ?: return@handler null
                    webView.removeWebMessageListener(jsObjectName)
                    null
                }
                else -> null
            }
        }

    private fun createScriptHandler(webView: WebView, id: Long): InvocationHandler =
        handler("ScriptHandlerBoundary($id)") { method, _ ->
            if (method.name == "remove") webView.removeEventScript(id)
            null
        }

    internal fun createWebMessage(data: String?, arrayBuffer: ByteArray?): InvocationHandler {
        val payload = createWebMessagePayload(data, arrayBuffer)
        return handler("WebMessageBoundary") { method, _ ->
            when (method.name) {
                "getMessagePayload" -> payload
                "getData" -> data ?: arrayBuffer?.decodeToString()
                "getPorts" -> null
                else -> null
            }
        }
    }

    private fun createWebMessagePayload(data: String?, arrayBuffer: ByteArray?): InvocationHandler =
        handler("WebMessagePayloadBoundary") { method, _ ->
            when (method.name) {
                "getType" -> if (arrayBuffer != null) TYPE_ARRAY_BUFFER else TYPE_STRING
                "getAsString" -> data ?: arrayBuffer?.decodeToString() ?: ""
                "getAsArrayBuffer" -> arrayBuffer?.clone() ?: (data ?: "").encodeToByteArray()
                else -> null
            }
        }

    internal fun createJsReplyProxy(
        deliver: (() -> Unit) -> Unit,
        execute: (script: String, onComplete: (result: String?, error: String?) -> Unit) -> Unit,
    ): InvocationHandler = handler("JsReplyProxyBoundary") { method, args ->
        when (method.name) {
            "executeJavaScript" -> {
                val script = args?.getOrNull(0) as? String ?: ""
                val callback = args?.getOrNull(1) as? InvocationHandler
                execute(script) { result, error ->
                    if (callback != null) {
                        deliver {
                            if (error != null) {
                                callback.invoke(dummyCallbackProxy, onFailureMethod, arrayOf(error))
                            } else {
                                callback.invoke(dummyCallbackProxy, onSuccessMethod, arrayOf(result))
                            }
                        }
                    }
                }
                null
            }
            "postMessage", "postMessageWithPayload" -> null
            else -> null
        }
    }

    internal fun invokeOnPostMessage(
        listener: InvocationHandler,
        view: WebView,
        data: String?,
        arrayBuffer: ByteArray?,
        sourceOrigin: Uri,
        isMainFrame: Boolean,
        replyProxy: InvocationHandler,
    ) {
        val message = createWebMessage(data, arrayBuffer)
        listener.invoke(
            dummyListenerProxy,
            onPostMessageMethod,
            arrayOf(view, message, sourceOrigin, isMainFrame, replyProxy),
        )
    }

    private fun handler(
        label: String,
        dispatch: (method: Method, args: Array<out Any?>?) -> Any?,
    ): InvocationHandler = InvocationHandler { proxy, method, args ->
        when (method.name) {
            "equals" -> proxy === args?.getOrNull(0)
            "hashCode" -> System.identityHashCode(proxy)
            "toString" -> label
            else -> dispatch(method, args)
        }
    }
}
