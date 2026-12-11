// AM (DISCORD) -->

// Taken from Animiru. Thank you Quickdev for permission!
// Original library from https://github.com/dead8309/KizzyRPC (Thank you)
// Thank you to the 最高 man for the refactored and simplified code
// https://github.com/saikou-app/saikou
package eu.kanade.tachiyomi.data.connections.discord

import dev.icerock.moko.resources.StringResource
import eu.kanade.tachiyomi.BuildConfig
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import tachiyomi.i18n.MR
import tachiyomi.i18n.kmk.KMR

// Constant for logging tag
const val RICH_PRESENCE_TAG = "discord_rpc"

// Application id from the build config (komakit.discord.appId); blank hides Discord and keeps the RPC service off
internal val RICH_PRESENCE_APPLICATION_ID: String = BuildConfig.DISCORD_APP_ID

// KMK -->
val DOWNLOAD_BUTTON_LABEL_RES = KMR.strings.discord_download_button
// KMK <--
const val DOWNLOAD_BUTTON_URL = "https://github.com/krakerz/KomaKit/releases"

@Serializable
data class Activity(
    @SerialName("application_id")
    val applicationId: String? = RICH_PRESENCE_APPLICATION_ID,
    val name: String? = null,
    val details: String? = null,
    val state: String? = null,
    val type: Int? = null,
    val timestamps: Timestamps? = null,
    val assets: Assets? = null,
    val buttons: List<String>? = null,
    val metadata: Metadata? = null,
) {
    @Serializable
    data class Assets(
        @SerialName("large_image")
        val largeImage: String? = null,
        @SerialName("large_text")
        val largeText: String? = null,
        @SerialName("small_image")
        val smallImage: String? = null,
        @SerialName("small_text")
        val smallText: String? = null,
    )

    @Serializable
    data class Metadata(
        @SerialName("button_urls")
        val buttonUrls: List<String>,
    )

    @Serializable
    data class Timestamps(
        val start: Long? = null,
        val end: Long? = null,
        val stop: Long? = null,
    )
}

@Serializable
data class Presence(
    val status: String? = null,
    val afk: Boolean = true,
    val activities: List<Activity> = listOf(),
    val since: Long? = null,
) {
    @Serializable
    data class Response(
        val op: Long,
        val d: Presence,
    )
}

@Serializable
data class Identity(
    val token: String,
    val properties: Properties,
    val compress: Boolean,
    val intents: Long,
) {

    @Serializable
    data class Response(
        val op: Long,
        val d: Identity,
    )

    @Serializable
    data class Properties(
        @SerialName("\$os")
        val os: String,

        @SerialName("\$browser")
        val browser: String,

        @SerialName("\$device")
        val device: String,
    )
}

@Serializable
data class Res(
    val t: String?,
    val s: Int?,
    val op: Int,
    val d: JsonElement,
)

enum class ActivityType(val value: Int) {
    /** Playing a game. */
    PLAYING(0),

    /** Streaming a game. */
    STREAMING(1),

    /** Listening to music. */
    LISTENING(2),

    /** Watching a video. */
    WATCHING(3),

    /** Competing in a game. */
    COMPETING(5),

    /** Custom activity type, not defined by Discord. */
    CUSTOM(4),
}

@Suppress("MagicNumber")
enum class OpCode(val value: Int) {
    /** An event was dispatched. */
    DISPATCH(0),

    /** Fired periodically by the client to keep the connection alive. */
    HEARTBEAT(1),

    /** Starts a new session during the initial handshake. */
    IDENTIFY(2),

    /** Update the client's presence. */
    PRESENCE_UPDATE(3),

    /** Joins/leaves or moves between voice channels. */
    VOICE_STATE(4),

    /** Resume a previous session that was disconnected. */
    RESUME(6),

    /** You should attempt to reconnect and resume immediately. */
    RECONNECT(7),

    /** Request information about offline guild members in a large guild. */
    REQUEST_GUILD_MEMBERS(8),

    /** The session has been invalidated. You should reconnect and identify/resume accordingly */
    INVALID_SESSION(9),

    /** Sent immediately after connecting, contains the heartbeat_interval to use. */
    HELLO(10),

    /** Sent in response to receiving a heartbeat to acknowledge that it has been received. */
    HEARTBEAT_ACK(11),

    /** For future use or unknown opcodes. */
    UNKNOWN(-1),
}

data class ReaderData(
    val incognitoMode: Boolean = false,
    val mangaId: Long? = null,
    val mangaTitle: String? = null,
    val chapterNumber: String? = null,
    val thumbnailUrl: String? = null,
    val startTimestamp: Long? = null,
)

// Enum class for standard Rich Presence in-app screens
enum class DiscordScreen(
    // KMK -->
    val text: StringResource,
    val details: StringResource,
    // KMK <--
    // Discord asset path (`emojis/<id>.webp?...`) in the app's own Discord application; null until KomaKit has one
    val imageUrl: String? = null,
) {
    // KMK -->
    APP(MR.strings.app_name, KMR.strings.discord_status_using),
    LIBRARY(MR.strings.label_library, KMR.strings.discord_status_browsing),
    UPDATES(MR.strings.label_recent_updates, KMR.strings.discord_status_scrolling),
    HISTORY(MR.strings.label_recent_manga, KMR.strings.discord_status_scrolling),
    BROWSE(MR.strings.label_sources, KMR.strings.discord_status_browsing),
    MORE(MR.strings.label_settings, KMR.strings.discord_status_messing),
    WEBVIEW(MR.strings.action_web_view, KMR.strings.discord_status_browsing),
    MANGA(MR.strings.manga, MR.strings.reading),
    // KMK <--
}
// <-- AM (DISCORD)
