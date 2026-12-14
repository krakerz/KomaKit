package rie_zel.komakit.tracker.core.anilist

import android.net.Uri
import androidx.core.net.toUri
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import rie_zel.komakit.tracker.core.HttpException
import rie_zel.komakit.tracker.core.await
import rie_zel.komakit.tracker.core.htmlDecode
import rie_zel.komakit.tracker.core.httpPost
import rie_zel.komakit.tracker.core.jsonMime
import rie_zel.komakit.tracker.core.model.CoreTrack
import rie_zel.komakit.tracker.core.model.CoreTrackMangaMetadata
import rie_zel.komakit.tracker.core.model.CoreTrackSearch
import rie_zel.komakit.tracker.core.parseAs
import rie_zel.komakit.tracker.core.rateLimit
import tachiyomi.core.common.util.lang.withIOContext
import java.time.Instant
import java.time.ZoneId
import java.time.ZonedDateTime
import kotlin.time.Duration.Companion.minutes

class AlApi(
    client: OkHttpClient,
    private val json: Json,
    interceptor: AlInterceptor,
) {
    private val authClient = client.newBuilder()
        .addInterceptor(interceptor)
        .rateLimit(permits = 85, period = 1.minutes)
        .build()

    private suspend fun Call.awaitALSuccess(): Response {
        val callStack = Exception().stackTrace.run { copyOfRange(1, size) }
        val response = try {
            await()
        } catch (e: java.io.IOException) {
            e.stackTrace = callStack
            throw e
        }
        try {
            response.parseALError()
        } catch (e: Exception) {
            response.close()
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

    private fun Response.parseALError() {
        val bodyString = try {
            peekBody(1024 * 1024).string()
        } catch (_: Exception) {
            return
        }
        val errorObj = try {
            json.decodeFromString<ALError>(bodyString)
        } catch (_: Exception) {
            null
        }

        errorObj?.errors?.firstOrNull()?.let {
            val msg = it.message
            if (msg.contains("Invalid token") || it.status == 401) {
                throw Exception("AniList token expired, please login again")
            }
            throw Exception(msg)
        }
    }

    suspend fun addLibManga(track: CoreTrack): CoreTrack = withIOContext {
        val query = $$"""
        |mutation AddManga($mangaId: Int, $progress: Int, $status: MediaListStatus, $private: Boolean) {
            |SaveMediaListEntry (mediaId: $mangaId, progress: $progress, status: $status, private: $private) {
            |   id
            |   status
            |}
        |}
        |
        """.trimMargin()
        val payload = buildJsonObject {
            put("query", query)
            putJsonObject("variables") {
                put("mangaId", track.remoteId)
                put("progress", track.lastChapterRead.toInt())
                put("status", AlConstants.toApiStatus(track.status))
                put("private", track.privateTrack)
            }
        }
        with(json) {
            authClient.newCall(
                httpPost(
                    API_URL,
                    body = payload.toString().toRequestBody(jsonMime),
                ),
            )
                .awaitALSuccess()
                .parseAs<ALAddMangaResult>()
                .let {
                    track.libraryId = it.data.entry.id
                    track
                }
        }
    }

    suspend fun updateLibManga(track: CoreTrack): CoreTrack = withIOContext {
        val query = $$"""
        |mutation UpdateManga(
            |$listId: Int, $progress: Int, $status: MediaListStatus, $private: Boolean,
            |$score: Int, $startedAt: FuzzyDateInput, $completedAt: FuzzyDateInput
        ) {
            |SaveMediaListEntry(
                |id: $listId, progress: $progress, status: $status, private: $private,
                |scoreRaw: $score, startedAt: $startedAt, completedAt: $completedAt
            ) {
                |id
                |status
                |progress
            |}
        |}
        |
        """.trimMargin()
        val payload = buildJsonObject {
            put("query", query)
            putJsonObject("variables") {
                put("listId", track.libraryId)
                put("progress", track.lastChapterRead.toInt())
                put("status", AlConstants.toApiStatus(track.status))
                put("score", track.score.toInt())
                put("startedAt", createDate(track.startedReadingDate))
                put("completedAt", createDate(track.finishedReadingDate))
                put("private", track.privateTrack)
            }
        }
        authClient.newCall(httpPost(API_URL, body = payload.toString().toRequestBody(jsonMime)))
            .awaitALSuccess()
            .close()
        track
    }

    suspend fun deleteLibManga(libraryId: Long?) {
        withIOContext {
            val query = $$"""
            |mutation DeleteManga($listId: Int) {
                |DeleteMediaListEntry(id: $listId) {
                    |deleted
                |}
            |}
            |
            """.trimMargin()
            val payload = buildJsonObject {
                put("query", query)
                putJsonObject("variables") {
                    put("listId", libraryId)
                }
            }
            authClient.newCall(httpPost(API_URL, body = payload.toString().toRequestBody(jsonMime)))
                .awaitALSuccess()
                .close()
        }
    }

    suspend fun search(search: String): List<CoreTrackSearch> = withIOContext {
        val query = $$"""
        |query Search($query: String) {
            |Page (perPage: 50) {
                |media(search: $query, type: MANGA, format_not_in: [NOVEL]) {
                    |id
                    |staff {
                        |edges {
                            |role
                            |id
                            |node {
                                |name {
                                    |full
                                    |userPreferred
                                    |native
                                |}
                            |}
                        |}
                    |}
                    |title {
                        |userPreferred
                    |}
                    |coverImage {
                        |large
                    |}
                    |format
                    |status
                    |chapters
                    |description
                    |startDate {
                        |year
                        |month
                        |day
                    |}
                    |averageScore
                |}
            |}
        |}
        |
        """.trimMargin()
        val payload = buildJsonObject {
            put("query", query)
            putJsonObject("variables") {
                put("query", search)
            }
        }
        with(json) {
            authClient.newCall(
                httpPost(
                    API_URL,
                    body = payload.toString().toRequestBody(jsonMime),
                ),
            )
                .awaitALSuccess()
                .parseAs<ALSearchResult>()
                .data.page.media
                .map { it.toALManga().toCoreTrackSearch() }
        }
    }

    suspend fun findLibManga(remoteId: Long, userid: Int): CoreTrack? = withIOContext {
        val query = $$"""
        |query ($id: Int!, $manga_id: Int!) {
            |Page {
                |mediaList(userId: $id, type: MANGA, mediaId: $manga_id) {
                    |id
                    |status
                    |scoreRaw: score(format: POINT_100)
                    |progress
                    |private
                    |startedAt {
                        |year
                        |month
                        |day
                    |}
                    |completedAt {
                        |year
                        |month
                        |day
                    |}
                    |media {
                        |id
                        |title {
                            |userPreferred
                        |}
                        |coverImage {
                            |large
                        |}
                        |format
                        |status
                        |chapters
                        |description
                        |startDate {
                            |year
                            |month
                            |day
                        |}
                        |staff {
                            |edges {
                                |role
                                |id
                                |node {
                                    |name {
                                        |full
                                        |userPreferred
                                        |native
                                    |}
                                }
                            |}
                        |}
                    |}
                |}
            |}
        |}
        |
        """.trimMargin()
        val payload = buildJsonObject {
            put("query", query)
            putJsonObject("variables") {
                put("id", userid)
                put("manga_id", remoteId)
            }
        }
        with(json) {
            authClient.newCall(
                httpPost(
                    API_URL,
                    body = payload.toString().toRequestBody(jsonMime),
                ),
            )
                .awaitALSuccess()
                .parseAs<ALUserListMangaQueryResult>()
                .data.page.mediaList
                .map { it.toALUserManga() }
                .firstOrNull()
                ?.toCoreTrack()
        }
    }

    suspend fun getLibManga(remoteId: Long, userId: Int): CoreTrack {
        return findLibManga(remoteId, userId) ?: throw Exception("Could not find manga")
    }

    fun createOAuth(token: String): ALOAuth {
        return ALOAuth(token, "Bearer", System.currentTimeMillis() + 31536000000, 31536000000)
    }

    suspend fun getCurrentUser(): Pair<Int, String> = withIOContext {
        val query = """
        |query User {
            |Viewer {
                |id
                |mediaListOptions {
                    |scoreFormat
                |}
            |}
        |}
        |
        """.trimMargin()
        val payload = buildJsonObject {
            put("query", query)
        }
        with(json) {
            authClient.newCall(
                httpPost(
                    API_URL,
                    body = payload.toString().toRequestBody(jsonMime),
                ),
            )
                .awaitALSuccess()
                .parseAs<ALCurrentUserResult>()
                .let {
                    val viewer = it.data.viewer
                    Pair(viewer.id, viewer.mediaListOptions.scoreFormat)
                }
        }
    }

    suspend fun getMangaMetadata(remoteId: Long): CoreTrackMangaMetadata = withIOContext {
        val query = $$"""
        |query ($mangaId: Int!) {
            |Media (id: $mangaId) {
                |id
                |title {
                    |userPreferred
                |}
                |coverImage {
                    |large
                |}
                |description
                |staff {
                    |edges {
                        |role
                        |id
                        |node {
                            |name {
                                |full
                                |userPreferred
                                |native
                            |}
                        |}
                    |}
                |}
            |}
        |}
        |
        """.trimMargin()
        val payload = buildJsonObject {
            put("query", query)
            putJsonObject("variables") {
                put("mangaId", remoteId)
            }
        }
        with(json) {
            authClient.newCall(
                httpPost(
                    API_URL,
                    body = payload.toString().toRequestBody(jsonMime),
                ),
            )
                .awaitALSuccess()
                .parseAs<ALMangaMetadata>()
                .let { metadata ->
                    val media = metadata.data.media
                    CoreTrackMangaMetadata(
                        remoteId = media.id,
                        title = media.title.userPreferred,
                        thumbnailUrl = media.coverImage.large,
                        description = media.description?.htmlDecode()?.ifEmpty { null },
                        authors = media.staff.edges
                            .filter { "Story" in it.role }
                            .mapNotNull { it.node.name() }
                            .joinToString(", ")
                            .ifEmpty { null },
                        artists = media.staff.edges
                            .filter { "Art" in it.role }
                            .mapNotNull { it.node.name() }
                            .joinToString(", ")
                            .ifEmpty { null },
                    )
                }
        }
    }

    suspend fun searchById(id: String): CoreTrackSearch = withIOContext {
        val query = $$"""
        |query ($mangaId: Int!) {
            |Media (id: $mangaId) {
                |id
                |title {
                    |userPreferred
                |}
                |coverImage {
                    |large
                |}
                |format
                |status
                |chapters
                |description
                |startDate {
                    |year
                    |month
                    |day
                |}
                |averageScore
            |}
        |}
        |
        """.trimMargin()
        val payload = buildJsonObject {
            put("query", query)
            putJsonObject("variables") {
                put("mangaId", id)
            }
        }
        with(json) {
            authClient.newCall(
                httpPost(
                    API_URL,
                    body = payload.toString().toRequestBody(jsonMime),
                ),
            )
                .awaitALSuccess()
                .parseAs<ALIdSearchResult>()
                .data.media
                .toALManga()
                .toCoreTrackSearch()
        }
    }

    private fun createDate(dateValue: Long): JsonObject {
        if (dateValue == 0L) {
            return buildJsonObject {
                put("year", JsonNull)
                put("month", JsonNull)
                put("day", JsonNull)
            }
        }

        val dateTime = ZonedDateTime.ofInstant(Instant.ofEpochMilli(dateValue), ZoneId.systemDefault())
        return buildJsonObject {
            put("year", dateTime.year)
            put("month", dateTime.monthValue)
            put("day", dateTime.dayOfMonth)
        }
    }

    companion object {
        private const val API_URL = "https://graphql.anilist.co/"
        private const val BASE_URL = "https://anilist.co/api/v2/"
        private const val BASE_MANGA_URL = "https://anilist.co/manga/"

        fun mangaUrl(mediaId: Long): String = BASE_MANGA_URL + mediaId

        fun authUrl(clientId: String): Uri = "${BASE_URL}oauth/authorize".toUri().buildUpon()
            .appendQueryParameter("client_id", clientId)
            .appendQueryParameter("response_type", "token")
            .build()
    }
}
