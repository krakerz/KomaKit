package tachiyomi.data.release

import eu.kanade.tachiyomi.network.NetworkHelper
import io.kotest.matchers.collections.shouldBeEmpty
import io.kotest.matchers.collections.shouldContainExactly
import io.kotest.matchers.nulls.shouldBeNull
import io.kotest.matchers.shouldBe
import io.mockk.every
import io.mockk.mockk
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.junit.jupiter.api.Test
import tachiyomi.domain.release.interactor.GetApplicationRelease

class ReleaseServiceImplTest {

    private val json = Json { ignoreUnknownKeys = true }

    private fun createService(responseBody: String, onRequestUrl: (String) -> Unit = {}): ReleaseServiceImpl {
        val client = OkHttpClient.Builder()
            .addInterceptor { chain ->
                val request = chain.request()
                onRequestUrl(request.url.toString())
                Response.Builder()
                    .request(request)
                    .protocol(Protocol.HTTP_1_1)
                    .code(200)
                    .message("OK")
                    .body(responseBody.toResponseBody("application/json".toMediaType()))
                    .build()
            }
            .build()
        val networkHelper = mockk<NetworkHelper> {
            every { this@mockk.client } returns client
        }
        return ReleaseServiceImpl(networkHelper, json)
    }

    private fun arguments() = GetApplicationRelease.Arguments(
        isFoss = true,
        isPreview = false,
        commitCount = 0,
        versionName = "v1.0.0",
        repository = "krakerz/KomaKit",
    )

    @Test
    fun `latest skips plugin releases, drafts, and prereleases`() = runTest {
        var requestedUrl = ""
        val payload = """
            [
              {
                "tag_name": "plugin-mal-v1.0.1",
                "body": "Plugin update",
                "html_url": "https://example.com/plugin-mal-v1.0.1",
                "prerelease": false,
                "draft": false,
                "assets": [
                  {"name": "komakit-mal-v1.0.1-release.apk", "browser_download_url": "https://example.com/mal.apk"}
                ]
              },
              {
                "tag_name": "v2.1.0-draft",
                "body": "Draft",
                "html_url": "https://example.com/v2.1.0-draft",
                "prerelease": false,
                "draft": true,
                "assets": [
                  {"name": "KomaKit-v2.1.0-foss.apk", "browser_download_url": "https://example.com/draft-foss.apk"}
                ]
              },
              {
                "tag_name": "v2.1.0-rc1",
                "body": "RC",
                "html_url": "https://example.com/v2.1.0-rc1",
                "prerelease": true,
                "draft": false,
                "assets": [
                  {"name": "KomaKit-v2.1.0-rc1-foss.apk", "browser_download_url": "https://example.com/rc1-foss.apk"}
                ]
              },
              {
                "tag_name": "v2.0.0",
                "body": "Stable release",
                "html_url": "https://example.com/v2.0.0",
                "prerelease": false,
                "draft": false,
                "assets": [
                  {"name": "KomaKit-v2.0.0-foss.apk", "browser_download_url": "https://example.com/v2.0.0-foss.apk"}
                ]
              }
            ]
        """.trimIndent()

        val service = createService(payload) { requestedUrl = it }
        val latest = service.latest(arguments())

        requestedUrl shouldBe "https://api.github.com/repos/krakerz/KomaKit/releases?per_page=100"
        latest?.version shouldBe "v2.0.0"
        latest?.downloadLink shouldBe "https://example.com/v2.0.0-foss.apk"
    }

    @Test
    fun `latest returns null when only plugin releases exist`() = runTest {
        val payload = """
            [
              {
                "tag_name": "plugin-anilist-v1.0.0",
                "body": "Plugin release",
                "html_url": "https://example.com/plugin-anilist-v1.0.0",
                "prerelease": false,
                "draft": false,
                "assets": [
                  {"name": "komakit-anilist-v1.0.0-release.apk", "browser_download_url": "https://example.com/anilist.apk"}
                ]
              }
            ]
        """.trimIndent()

        val service = createService(payload)
        service.latest(arguments()).shouldBeNull()
    }

    @Test
    fun `releaseNotes filters out plugin releases`() = runTest {
        val payload = """
            [
              {
                "tag_name": "plugin-mal-v1.0.0",
                "body": "Plugin",
                "html_url": "https://example.com/plugin-mal-v1.0.0",
                "prerelease": false,
                "draft": false,
                "assets": [
                  {"name": "KomaKit-plugin-foss.apk", "browser_download_url": "https://example.com/plugin-foss.apk"}
                ]
              },
              {
                "tag_name": "v2.0.0",
                "body": "App 2.0",
                "html_url": "https://example.com/v2.0.0",
                "prerelease": false,
                "draft": false,
                "assets": [
                  {"name": "KomaKit-v2.0.0-foss.apk", "browser_download_url": "https://example.com/v2.0.0-foss.apk"}
                ]
              },
              {
                "tag_name": "v1.9.0",
                "body": "App 1.9",
                "html_url": "https://example.com/v1.9.0",
                "prerelease": true,
                "draft": false,
                "assets": [
                  {"name": "KomaKit-v1.9.0-foss.apk", "browser_download_url": "https://example.com/v1.9.0-foss.apk"}
                ]
              }
            ]
        """.trimIndent()

        val service = createService(payload)
        val notes = service.releaseNotes(arguments())

        notes.map { it.version } shouldContainExactly listOf("v2.0.0", "v1.9.0")
    }

    @Test
    fun `releaseNotes returns empty when only plugin releases exist`() = runTest {
        val payload = """
            [
              {
                "tag_name": "plugin-anilist-v1.0.0",
                "body": "Plugin",
                "html_url": "https://example.com/plugin-anilist-v1.0.0",
                "prerelease": false,
                "draft": false,
                "assets": [
                  {"name": "KomaKit-plugin-foss.apk", "browser_download_url": "https://example.com/plugin-foss.apk"}
                ]
              }
            ]
        """.trimIndent()

        val service = createService(payload)
        service.releaseNotes(arguments()).shouldBeEmpty()
    }

    @Test
    fun `only the Android app's own tags are used`() = runTest {
        fun entry(tag: String) = """
            {
              "tag_name": "$tag", "body": "notes", "html_url": "https://example.com/$tag",
              "prerelease": false, "draft": false,
              "assets": [{"name": "$tag-foss.apk", "browser_download_url": "https://example.com/$tag.apk"}]
            }
        """.trimIndent()
        val tags = listOf("desktop-v3.0.0", "plugin-mal-v4.0.0", "vnext", "v2.0.0", "v1.10.1", "r1234")
        val service = createService(tags.joinToString(",", "[", "]") { entry(it) })

        service.latest(arguments())?.version shouldBe "v2.0.0"
        service.releaseNotes(arguments()).map { it.version } shouldContainExactly listOf("v2.0.0", "v1.10.1", "r1234")
    }
}
