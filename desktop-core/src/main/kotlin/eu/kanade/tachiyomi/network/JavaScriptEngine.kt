package eu.kanade.tachiyomi.network

import android.content.Context

/** There is no JavaScript engine on desktop; present so extensions that mention it still link. */
@Suppress("unused", "UNUSED_PARAMETER")
class JavaScriptEngine(context: Context) {
    @Suppress("RedundantSuspendModifier")
    suspend fun <T> evaluate(script: String): T =
        throw UnsupportedOperationException("JavaScript is not supported on desktop")
}
