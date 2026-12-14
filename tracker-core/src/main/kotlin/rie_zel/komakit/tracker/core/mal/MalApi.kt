package rie_zel.komakit.tracker.core.mal

import android.net.Uri
import androidx.core.net.toUri
import kotlinx.serialization.json.Json
import okhttp3.FormBody
import okhttp3.Headers
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import rie_zel.komakit.tracker.core.HttpException
import rie_zel.komakit.tracker.core.await
import rie_zel.komakit.tracker.core.awaitSuccess
import rie_zel.komakit.tracker.core.httpDelete
import rie_zel.komakit.tracker.core.httpGet
import rie_zel.komakit.tracker.core.httpPost
import rie_zel.komakit.tracker.core.model.CoreTrack
import rie_zel.komakit.tracker.core.model.CoreTrackMangaMetadata
import rie_zel.komakit.tracker.core.model.CoreTrackSearch
import rie_zel.komakit.tracker.core.parseAs
import tachiyomi.core.common.util.lang.withIOContext
import java.text.SimpleDateFormat
import java.util.Locale

class MalApi(
    private val client: OkHttpClient,
    private val json: Json,
    private val clientIdProvider: () -> String,
    interceptor: MalInterceptor,
) {
    private val authClient = client.newBuilder().addInterceptor(interceptor).build()

    suspend fun getAccessToken(
        authCode: String,
        codeVerifier: String,
    ): MALOAuth = withIOContext {
        val formBody: RequestBody = FormBody.Builder()
            .add("client_id", clientIdProvider())
            .add("code", authCode)
            .add("code_verifier", codeVerifier)
            .add("grant_type", "authorization_code")
            .build()
        with(json) {
            client.newCall(httpPost("$BASE_OAUTH_URL/token", body = formBody))
                .awaitSuccess()
                .parseAs()
        }
    }

    suspend fun getCurrentUser(): String = withIOContext {
        val request = Request.Builder()
            .url("$BASE_API_URL/users/@me")
            .get()
            .build()
        with(json) {
            authClient.newCall(request)
                .awaitSuccess()
                .parseAs<MALUser>()
                .name
        }
    }

    suspend fun search(query: String): List<CoreTrackSearch> = withIOContext {
        val url = "$BASE_API_URL/manga".toUri().buildUpon()
            // MAL API throws a 400 when the query is over 64 characters...
            .appendQueryParameter("q", query.take(64))
            .appendQueryParameter("nsfw", "true")
            .appendQueryParameter("fields", SEARCH_FIELDS)
            .build()
        with(json) {
            authClient.newCall(httpGet(url.toString()))
                .awaitSuccess()
                .parseAs<MALSearchResult>()
                .data
                .filter { !(it.node.mediaType.contains("novel")) }
                .map { parseSearchItem(it.node) }
        }
    }

    suspend fun getMangaDetails(id: Int): CoreTrackSearch = withIOContext {
        val url = "$BASE_API_URL/manga".toUri().buildUpon()
            .appendPath(id.toString())
            .appendQueryParameter("fields", SEARCH_FIELDS)
            .build()
        with(json) {
            authClient.newCall(httpGet(url.toString()))
                .awaitSuccess()
                .parseAs<MALManga>()
                .let { parseSearchItem(it) }
        }
    }

    suspend fun updateItem(track: CoreTrack): CoreTrack = withIOContext {
        val formBodyBuilder = FormBody.Builder()
            .add("status", MalConstants.toApiStatus(track.status) ?: "reading")
            .add("is_rereading", (track.status == MalConstants.REREADING).toString())
            .add("score", track.score.toInt().toString())
            .add("num_chapters_read", track.lastChapterRead.toInt().toString())
        convertToIsoDate(track.startedReadingDate)?.let {
            formBodyBuilder.add("start_date", it)
        }
        convertToIsoDate(track.finishedReadingDate)?.let {
            formBodyBuilder.add("finish_date", it)
        }

        val request = Request.Builder()
            .url(mangaUrl(track.remoteId).toString())
            .put(formBodyBuilder.build())
            .build()
        with(json) {
            val response = authClient
                .newCall(request)
                .await()

            if (!response.isSuccessful) {
                if (response.body.string().contains("invalid_content")) {
                    throw MALTitleNotApproved()
                } else {
                    throw HttpException(response.code)
                }
            }

            response
                .parseAs<MALListItemStatus>()
                .let { parseMangaItem(it, track) }
        }
    }

    suspend fun deleteItem(remoteId: Long) {
        withIOContext {
            authClient
                .newCall(httpDelete(mangaUrl(remoteId).toString()))
                .awaitSuccess()
        }
    }

    suspend fun findListItem(track: CoreTrack): CoreTrack? = withIOContext {
        val uri = "$BASE_API_URL/manga".toUri().buildUpon()
            .appendPath(track.remoteId.toString())
            .appendQueryParameter("fields", "num_chapters,my_list_status{start_date,finish_date}")
            .build()
        with(json) {
            authClient.newCall(httpGet(uri.toString()))
                .awaitSuccess()
                .parseAs<MALListItem>()
                .let { item ->
                    track.totalChapters = item.numChapters
                    item.myListStatus?.let { parseMangaItem(it, track) }
                }
        }
    }

    suspend fun findListItems(query: String, offset: Int = 0): List<CoreTrackSearch> = withIOContext {
        val myListSearchResult = getListPage(offset)

        val matches = myListSearchResult.data
            .filter { it.node.title.contains(query, ignoreCase = true) }
            .map { parseSearchItem(it.node) }

        if (!myListSearchResult.paging.next.isNullOrBlank()) {
            matches + findListItems(query, offset + LIST_PAGINATION_AMOUNT)
        } else {
            matches
        }
    }

    suspend fun getMangaMetadata(remoteId: Long): CoreTrackMangaMetadata = withIOContext {
        val url = "$BASE_API_URL/manga".toUri().buildUpon()
            .appendPath(remoteId.toString())
            .appendQueryParameter(
                "fields",
                "id,title,synopsis,main_picture,authors{first_name,last_name}",
            )
            .build()
        with(json) {
            authClient.newCall(httpGet(url.toString()))
                .awaitSuccess()
                .parseAs<MALMangaMetadata>()
                .let { metadata ->
                    CoreTrackMangaMetadata(
                        remoteId = metadata.id,
                        title = metadata.title,
                        thumbnailUrl = metadata.covers.large?.ifEmpty { null } ?: metadata.covers.medium,
                        description = metadata.synopsis,
                        artists = metadata.authors
                            .filter { authorNode -> authorNode.role == "Art" }
                            .mapNotNull { authorNode -> authorNode.node.getFullName() }
                            .joinToString()
                            .ifEmpty { null },
                        authors = metadata.authors
                            .filter { authorNode -> authorNode.role.contains("Story") }
                            .mapNotNull { authorNode -> authorNode.node.getFullName() }
                            .joinToString()
                            .ifEmpty { null },
                    )
                }
        }
    }

    private suspend fun getListPage(offset: Int): MALSearchResult = withIOContext {
        val urlBuilder = "$BASE_API_URL/users/@me/mangalist".toUri().buildUpon()
            .appendQueryParameter("fields", SEARCH_FIELDS)
            .appendQueryParameter("limit", LIST_PAGINATION_AMOUNT.toString())
        if (offset > 0) {
            urlBuilder.appendQueryParameter("offset", offset.toString())
        }

        val request = Request.Builder()
            .url(urlBuilder.build().toString())
            .get()
            .build()
        with(json) {
            authClient.newCall(request)
                .awaitSuccess()
                .parseAs()
        }
    }

    private fun parseMangaItem(listStatus: MALListItemStatus, track: CoreTrack): CoreTrack {
        return track.apply {
            status = if (listStatus.isRereading) {
                MalConstants.REREADING
            } else {
                MalConstants.fromApiStatus(listStatus.status)
            }
            lastChapterRead = listStatus.numChaptersRead
            score = listStatus.score.toDouble()
            listStatus.startDate?.let { startedReadingDate = parseDate(it) }
            listStatus.finishDate?.let { finishedReadingDate = parseDate(it) }
        }
    }

    private fun parseSearchItem(searchItem: MALManga): CoreTrackSearch = CoreTrackSearch(
        remoteId = searchItem.id,
        title = searchItem.title,
        summary = searchItem.synopsis,
        totalChapters = searchItem.numChapters,
        score = searchItem.mean,
        coverUrl = (searchItem.covers?.large ?: searchItem.covers?.medium).orEmpty(),
        trackingUrl = "https://myanimelist.net/manga/${searchItem.id}",
        publishingStatus = searchItem.status.replace("_", " "),
        publishingType = searchItem.mediaType.replace("_", " "),
        startDate = searchItem.startDate ?: "",
        artists = searchItem.authors
            .filter { authorNode -> authorNode.role == "Art" }
            .mapNotNull { authorNode -> authorNode.node.getFullName() },
        authors = searchItem.authors
            .filter { authorNode -> authorNode.role.contains("Story") }
            .mapNotNull { authorNode -> authorNode.node.getFullName() },
    )

    private fun parseDate(isoDate: String): Long {
        val pattern = when (isoDate.length) {
            10 -> "yyyy-MM-dd"
            7 -> "yyyy-MM"
            4 -> "yyyy"
            else -> throw IllegalArgumentException("Unsupported date format: \"$isoDate\"")
        }
        return SimpleDateFormat(pattern, Locale.US).parse(isoDate)?.time ?: 0L
    }

    private fun convertToIsoDate(epochTime: Long): String? {
        if (epochTime == 0L) {
            return ""
        }
        return try {
            val outputDf = SimpleDateFormat("yyyy-MM-dd", Locale.US)
            outputDf.format(epochTime)
        } catch (_: Exception) {
            null
        }
    }

    companion object {
        private const val BASE_OAUTH_URL = "https://myanimelist.net/v1/oauth2"
        private const val BASE_API_URL = "https://api.myanimelist.net/v2"

        private const val SEARCH_FIELDS =
            "id,title,synopsis,num_chapters,mean,main_picture,status,media_type,start_date,authors{first_name,last_name}"

        private const val LIST_PAGINATION_AMOUNT = 250

        fun authUrl(clientId: String, codeChallenge: String): Uri =
            "$BASE_OAUTH_URL/authorize".toUri().buildUpon()
                .appendQueryParameter("client_id", clientId)
                .appendQueryParameter("code_challenge", codeChallenge)
                .appendQueryParameter("response_type", "code")
                .build()

        fun mangaUrl(id: Long): Uri = "$BASE_API_URL/manga".toUri().buildUpon()
            .appendPath(id.toString())
            .appendPath("my_list_status")
            .build()

        fun refreshTokenRequest(clientId: String, oauth: MALOAuth): Request {
            val formBody: RequestBody = FormBody.Builder()
                .add("client_id", clientId)
                .add("refresh_token", oauth.refreshToken)
                .add("grant_type", "refresh_token")
                .build()

            val headers = Headers.Builder()
                .add("Authorization", "Bearer ${oauth.accessToken}")
                .build()

            return httpPost("$BASE_OAUTH_URL/token", body = formBody, headers = headers)
        }
    }
}
