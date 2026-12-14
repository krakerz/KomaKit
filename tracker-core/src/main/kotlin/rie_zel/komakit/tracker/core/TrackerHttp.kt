package rie_zel.komakit.tracker.core

import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.delay
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.json.Json
import kotlinx.serialization.serializer
import okhttp3.Call
import okhttp3.Callback
import okhttp3.Headers
import okhttp3.Interceptor
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.Response
import org.jsoup.parser.Parser
import java.io.IOException
import java.security.SecureRandom
import java.util.Base64
import kotlin.coroutines.resumeWithException
import kotlin.time.Duration

val jsonMime = "application/json; charset=utf-8".toMediaType()

private val DEFAULT_HEADERS = Headers.Builder().build()
private val DEFAULT_BODY = RequestBody.create(null, ByteArray(0))

fun httpGet(
    url: String,
    headers: Headers = DEFAULT_HEADERS,
): Request = Request.Builder()
    .url(url)
    .headers(headers)
    .get()
    .build()

fun httpPost(
    url: String,
    headers: Headers = DEFAULT_HEADERS,
    body: RequestBody = DEFAULT_BODY,
): Request = Request.Builder()
    .url(url)
    .headers(headers)
    .post(body)
    .build()

fun httpDelete(
    url: String,
    headers: Headers = DEFAULT_HEADERS,
    body: RequestBody = DEFAULT_BODY,
): Request = Request.Builder()
    .url(url)
    .headers(headers)
    .delete(body)
    .build()

class HttpException(val code: Int) : IllegalStateException("HTTP error $code")

suspend fun Call.await(): Response = suspendCancellableCoroutine { continuation ->
    val callback = ContinuationCallback(this, continuation)
    enqueue(callback)
    continuation.invokeOnCancellation(callback)
}

suspend fun Call.awaitSuccess(): Response {
    val callStack = Exception().stackTrace.run { copyOfRange(1, size) }
    val response = try {
        await()
    } catch (e: IOException) {
        e.stackTrace = callStack
        throw e
    }
    if (!response.isSuccessful) {
        val code = response.code
        response.close()
        throw HttpException(code).apply { stackTrace = callStack }
    }
    return response
}

private class ContinuationCallback(
    private val call: Call,
    private val continuation: CancellableContinuation<Response>,
) : Callback, (Throwable?) -> Unit {
    override fun onResponse(call: Call, response: Response) {
        continuation.resume(response) { _, value, _ ->
            value.close()
        }
    }

    override fun onFailure(call: Call, e: IOException) {
        if (!call.isCanceled()) {
            continuation.resumeWithException(e)
        }
    }

    override fun invoke(cause: Throwable?) {
        try {
            call.cancel()
        } catch (_: Throwable) {
        }
    }
}

context(json: Json)
inline fun <reified T> Response.parseAs(): T = decodeFromJsonResponse(serializer(), this)

context(json: Json)
fun <T> decodeFromJsonResponse(deserializer: DeserializationStrategy<T>, response: Response): T {
    return response.body.use { body ->
        json.decodeFromString(deserializer, body.string())
    }
}

fun OkHttpClient.Builder.rateLimit(
    permits: Int,
    period: Duration,
): OkHttpClient.Builder = addInterceptor(RateLimitInterceptor(permits, period.inWholeMilliseconds))

private class RateLimitInterceptor(
    private val permits: Int,
    private val periodMillis: Long,
) : Interceptor {
    private val timestamps = ArrayDeque<Long>(permits)

    override fun intercept(chain: Interceptor.Chain): Response {
        val waitMillis = synchronized(timestamps) {
            val now = System.currentTimeMillis()
            while (timestamps.isNotEmpty() && now - timestamps.first() >= periodMillis) {
                timestamps.removeFirst()
            }
            val delayMs = if (timestamps.size >= permits) {
                (timestamps.first() + periodMillis - now).coerceAtLeast(0L)
            } else {
                0L
            }
            timestamps.addLast(now + delayMs)
            delayMs
        }
        if (waitMillis > 0L) {
            Thread.sleep(waitMillis)
        }
        return chain.proceed(chain.request())
    }
}

object PkceUtil {
    fun generateCodeVerifier(): String {
        val codeVerifier = ByteArray(50)
        SecureRandom().nextBytes(codeVerifier)
        return Base64.getUrlEncoder()
            .withoutPadding()
            .encodeToString(codeVerifier)
    }
}

fun String.htmlDecode(): String = Parser.unescapeEntities(this, false)
