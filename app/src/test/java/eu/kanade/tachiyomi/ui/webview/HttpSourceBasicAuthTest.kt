package eu.kanade.tachiyomi.ui.webview

import eu.kanade.tachiyomi.source.online.HttpSource
import io.kotest.matchers.shouldBe
import io.mockk.every
import io.mockk.mockk
import okhttp3.Authenticator
import okhttp3.Credentials
import okhttp3.Headers
import okhttp3.Headers.Companion.headersOf
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import org.junit.jupiter.api.Test

class HttpSourceBasicAuthTest {

    @Test
    fun `parseBasicAuthHeader parses valid Basic header`() {
        val header = Credentials.basic("alice", "s3cr3t")
        HttpSourceBasicAuth.parseBasicAuthHeader(header) shouldBe HttpBasicCredentials("alice", "s3cr3t")
    }

    @Test
    fun `parseBasicAuthHeader preserves colons in password`() {
        val header = Credentials.basic("alice", "p@ss:word:123")
        HttpSourceBasicAuth.parseBasicAuthHeader(header) shouldBe HttpBasicCredentials("alice", "p@ss:word:123")
    }

    @Test
    fun `parseBasicAuthHeader accepts case-insensitive basic prefix`() {
        val token = Credentials.basic("bob", "hunter2").removePrefix("Basic ")
        HttpSourceBasicAuth.parseBasicAuthHeader("basic  $token ") shouldBe HttpBasicCredentials("bob", "hunter2")
    }

    @Test
    fun `parseBasicAuthHeader rejects missing colon, non-Basic schemes, invalid base64, and empty credentials`() {
        HttpSourceBasicAuth.parseBasicAuthHeader("Basic YWxpY2U=") shouldBe null // "alice" without ':'
        HttpSourceBasicAuth.parseBasicAuthHeader("Bearer some.jwt.token") shouldBe null
        HttpSourceBasicAuth.parseBasicAuthHeader("Basic !!!not-base64!!!") shouldBe null
        HttpSourceBasicAuth.parseBasicAuthHeader("Basic Og==") shouldBe null // ":" (both empty)
        HttpSourceBasicAuth.parseBasicAuthHeader(null) shouldBe null
        HttpSourceBasicAuth.parseBasicAuthHeader("") shouldBe null
    }

    @Test
    fun `normalizeHost strips ports and handles IPv6 and scheme`() {
        HttpSourceBasicAuth.normalizeHost("Example.COM") shouldBe "example.com"
        HttpSourceBasicAuth.normalizeHost("192.168.1.50:4567") shouldBe "192.168.1.50"
        HttpSourceBasicAuth.normalizeHost("[::1]:4567") shouldBe "::1"
        HttpSourceBasicAuth.normalizeHost("https://Sub.Example.com:8443/path") shouldBe "sub.example.com"
        HttpSourceBasicAuth.normalizeHost("   ") shouldBe null
        HttpSourceBasicAuth.normalizeHost(null) shouldBe null
    }

    @Test
    fun `isHostAllowed compares normalized hosts case-insensitively and rejects others`() {
        val allowed = setOf("suwayomi.local", "::1")
        HttpSourceBasicAuth.isHostAllowed("SUWAYOMI.LOCAL:4567", allowed) shouldBe true
        HttpSourceBasicAuth.isHostAllowed("[::1]:8080", allowed) shouldBe true
        HttpSourceBasicAuth.isHostAllowed("evil.com", allowed) shouldBe false
        HttpSourceBasicAuth.isHostAllowed("", allowed) shouldBe false
        HttpSourceBasicAuth.isHostAllowed(null, allowed) shouldBe false
    }

    @Test
    fun `resolveFromSource extracts credentials from source headers`() {
        val source = mockSource(
            headers = headersOf("Authorization", Credentials.basic("reader", "pass:1")),
        )

        HttpSourceBasicAuth.resolveFromSource(
            source = source,
            requestUrl = "$BASE_URL/api/v1",
            challengeHost = "example.com:4567",
            realm = "Suwayomi",
        ) shouldBe HttpBasicCredentials("reader", "pass:1")
    }

    @Test
    fun `resolveFromSource extracts credentials from client authenticator`() {
        val authenticator = Authenticator { _, response ->
            response.request.newBuilder()
                .header("Authorization", Credentials.basic("authUser", "authPass"))
                .build()
        }
        val source = mockSource(
            client = OkHttpClient.Builder()
                .authenticator(authenticator)
                .build(),
        )

        HttpSourceBasicAuth.resolveFromSource(
            source = source,
            requestUrl = "$BASE_URL/manga/1",
            challengeHost = "example.com",
            realm = "Protected",
        ) shouldBe HttpBasicCredentials("authUser", "authPass")
    }

    @Test
    fun `resolveFromSource extracts credentials from preemptive application interceptor without network`() {
        val preemptive = Interceptor { chain ->
            val req = chain.request().newBuilder()
                .header("Authorization", Credentials.basic("pre", "emptive"))
                .build()
            chain.proceed(req)
        }
        val source = mockSource(
            client = OkHttpClient.Builder()
                .addInterceptor(preemptive)
                .build(),
        )

        HttpSourceBasicAuth.resolveFromSource(
            source = source,
            requestUrl = "$BASE_URL/manga/2",
            challengeHost = "example.com",
            realm = null,
        ) shouldBe HttpBasicCredentials("pre", "emptive")
    }

    @Test
    fun `resolveFromSource extracts credentials from reactive 401-retrying interceptor without looping`() {
        var calls = 0
        val reactive = Interceptor { chain ->
            calls++
            val response = chain.proceed(chain.request())
            if (response.code == 401 && calls < 5) {
                response.close()
                chain.proceed(
                    chain.request().newBuilder()
                        .header("Authorization", Credentials.basic("retryUser", "retryPass"))
                        .build(),
                )
            } else {
                response
            }
        }
        val source = mockSource(
            client = OkHttpClient.Builder()
                .addInterceptor(reactive)
                .build(),
        )

        HttpSourceBasicAuth.resolveFromSource(
            source = source,
            requestUrl = "$BASE_URL/manga/3",
            challengeHost = "example.com",
            realm = "Realm",
        ) shouldBe HttpBasicCredentials("retryUser", "retryPass")
        calls shouldBe 1
    }

    @Test
    fun `resolveFromSource extracts credentials from network interceptor`() {
        val networkAuth = Interceptor { chain ->
            chain.proceed(
                chain.request().newBuilder()
                    .header("Authorization", Credentials.basic("netUser", "netPass"))
                    .build(),
            )
        }
        val source = mockSource(
            client = OkHttpClient.Builder()
                .addNetworkInterceptor(networkAuth)
                .build(),
        )

        HttpSourceBasicAuth.resolveFromSource(
            source = source,
            requestUrl = "$BASE_URL/manga/4",
            challengeHost = "example.com",
            realm = null,
        ) shouldBe HttpBasicCredentials("netUser", "netPass")
    }

    @Test
    fun `resolveFromSource extracts URL-embedded credentials`() {
        val source = mockSource(baseUrl = "https://urlUser:urlPass@example.com")

        HttpSourceBasicAuth.resolveFromSource(
            source = source,
            requestUrl = "https://example.com/library",
            challengeHost = "example.com",
            realm = null,
        ) shouldBe HttpBasicCredentials("urlUser", "urlPass")
    }

    @Test
    fun `resolveFromSource returns null for mismatched challengeHost`() {
        val source = mockSource(
            headers = headersOf("Authorization", Credentials.basic("secret", "password")),
        )

        HttpSourceBasicAuth.resolveFromSource(
            source = source,
            requestUrl = "$BASE_URL/manga/5",
            challengeHost = "evil.com",
            realm = "Phish",
        ) shouldBe null
    }

    @Test
    fun `resolveFromSource returns null without throwing when headers or client throw`() {
        val throwingSource = mockk<HttpSource> {
            every { baseUrl } returns BASE_URL
            every { headers } throws NotImplementedError("headers boom")
            every { client } throws RuntimeException("client boom")
        }

        HttpSourceBasicAuth.resolveFromSource(
            source = throwingSource,
            requestUrl = "$BASE_URL/manga/6",
            challengeHost = "example.com",
            realm = "Test",
        ) shouldBe null
    }

    private fun mockSource(
        baseUrl: String = BASE_URL,
        headers: Headers = Headers.Builder().build(),
        client: OkHttpClient = OkHttpClient(),
    ): HttpSource = mockk {
        every { this@mockk.baseUrl } returns baseUrl
        every { this@mockk.headers } returns headers
        every { this@mockk.client } returns client
    }

    private companion object {
        const val BASE_URL = "https://example.com"
    }
}
