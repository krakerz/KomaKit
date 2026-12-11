package eu.kanade.tachiyomi.data.track

import eu.kanade.tachiyomi.BuildConfig
import eu.kanade.tachiyomi.data.track.anilist.Anilist
import eu.kanade.tachiyomi.data.track.bangumi.Bangumi
import eu.kanade.tachiyomi.data.track.kavita.Kavita
import eu.kanade.tachiyomi.data.track.kitsu.Kitsu
import eu.kanade.tachiyomi.data.track.komga.Komga
import eu.kanade.tachiyomi.data.track.mangaupdates.MangaUpdates
import eu.kanade.tachiyomi.data.track.mdlist.MdList
import eu.kanade.tachiyomi.data.track.myanimelist.MyAnimeList
import eu.kanade.tachiyomi.data.track.shikimori.Shikimori
import eu.kanade.tachiyomi.data.track.suwayomi.Suwayomi
import kotlinx.coroutines.flow.combine

class TrackerManager {

    companion object {
        const val ANILIST = 2L
        const val KITSU = 3L
        const val KAVITA = 8L

        // SY --> Mangadex from Neko
        const val MDLIST = 60L
        // SY <--
    }

    val mdList = MdList(MDLIST)

    val myAnimeList = MyAnimeList(1L)
    val aniList = Anilist(ANILIST)
    val kitsu = Kitsu(KITSU)
    val shikimori = Shikimori(4L)
    val bangumi = Bangumi(5L)
    val komga = Komga(6L)
    val mangaUpdates = MangaUpdates(7L)
    val kavita = Kavita(KAVITA)
    val suwayomi = Suwayomi(9L)

    /**
     * Trackers that need an app registration are only offered when their keys were set at build time
     * (see "App keys" in the README); the rest are always available.
     */
    val trackers = listOf(
        mdList,
        myAnimeList.takeIf { BuildConfig.MAL_CLIENT_ID.isNotBlank() },
        aniList.takeIf { BuildConfig.ANILIST_CLIENT_ID.isNotBlank() },
        kitsu.takeIf { BuildConfig.KITSU_CLIENT_ID.isNotBlank() && BuildConfig.KITSU_CLIENT_SECRET.isNotBlank() },
        shikimori.takeIf {
            BuildConfig.SHIKIMORI_CLIENT_ID.isNotBlank() && BuildConfig.SHIKIMORI_CLIENT_SECRET.isNotBlank()
        },
        bangumi.takeIf { BuildConfig.BANGUMI_CLIENT_ID.isNotBlank() && BuildConfig.BANGUMI_CLIENT_SECRET.isNotBlank() },
        komga,
        mangaUpdates,
        kavita,
        suwayomi,
    ).filterNotNull()

    fun isAvailable(tracker: Tracker) = tracker in trackers

    fun loggedInTrackers() = trackers.filter { it.isLoggedIn }

    fun loggedInTrackersFlow() = combine(trackers.map { it.isLoggedInFlow }) {
        it.mapIndexedNotNull { index, isLoggedIn ->
            if (isLoggedIn) trackers[index] else null
        }
    }

    fun get(id: Long) = trackers.find { it.id == id }

    fun getAll(ids: Set<Long>) = trackers.filter { it.id in ids }
}
