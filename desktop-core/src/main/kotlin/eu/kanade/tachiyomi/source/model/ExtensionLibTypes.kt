@file:Suppress("ktlint:standard:class-naming", "unused")

package eu.kanade.tachiyomi.source.model

import kotlin.time.Instant

// Types of the current extensions-lib that source-api lacks. Extensions only use them behind a check for the
// matching SManga/SChapter member, but HotSpot still loads them while verifying the whole class. The backticked
// names give them the binary names of upstream's nested classes without touching the interfaces themselves.

class `SManga$Rating`(
    val score: Int,
    val votes: Int? = null,
)

class `SManga$ExternalLink`(
    val label: String,
    val url: String,
    val language: String? = null,
)

class `SManga$ExtraInfo`(
    val label: String,
    val value: String,
)

enum class `SManga$Tracker` {
    AniList,
    Bangumi,
    Comick,
    Hikka,
    Kitsu,
    MangaBaka,
    MangaUpdates,
    MyAnimeList,
    Shikimori,
    AnimePlanet,
    NovelUpdates,
}

data class `SManga$Stats`(
    val views: Long? = null,
    val likes: Long? = null,
    val followers: Long? = null,
)

enum class `SManga$ContentRating` {
    Everyone,
    Teen,
    Mature,
    Adults,
}

enum class `SManga$ReadingMode` {
    RightToLeft,
    LeftToRight,
    LongStrip,
}

class `SChapter$Thumbnail`(
    val url: String,
    val aspectRatio: Double = 1.0,
)

data class `SChapter$Stats`(
    val views: Long? = null,
    val likes: Long? = null,
)

sealed interface `SChapter$ContentAccess`

data object `SChapter$ContentAccess$Open` : `SChapter$ContentAccess`

data object `SChapter$ContentAccess$Unlocked` : `SChapter$ContentAccess`

data object `SChapter$ContentAccess$Locked` : `SChapter$ContentAccess`

data class `SChapter$ContentAccess$Scheduled`(val unlockAt: Instant) : `SChapter$ContentAccess`
