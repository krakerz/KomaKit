package eu.kanade.tachiyomi.data.track

import eu.kanade.tachiyomi.BuildConfig
import eu.kanade.tachiyomi.data.track.anilist.Anilist
import eu.kanade.tachiyomi.data.track.anilist.AnilistApi
import eu.kanade.tachiyomi.data.track.bangumi.Bangumi
import eu.kanade.tachiyomi.data.track.kavita.Kavita
import eu.kanade.tachiyomi.data.track.kitsu.Kitsu
import eu.kanade.tachiyomi.data.track.komga.Komga
import eu.kanade.tachiyomi.data.track.mangaupdates.MangaUpdates
import eu.kanade.tachiyomi.data.track.mdlist.MdList
import eu.kanade.tachiyomi.data.track.myanimelist.MyAnimeList
import eu.kanade.tachiyomi.data.track.myanimelist.MyAnimeListApi
import eu.kanade.tachiyomi.data.track.shikimori.Shikimori
import eu.kanade.tachiyomi.data.track.suwayomi.Suwayomi
import eu.kanade.tachiyomi.plugin.bundled.BundledTrackerPlugins
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import rie_zel.komakit.plugin.api.ProvisionalPluginApi
import rie_zel.komakit.plugin.api.capability.TrackerPlugin
import rie_zel.komakit.plugin.host.PluginHost
import rie_zel.komakit.plugin.host.PluginOrigin

@OptIn(ProvisionalPluginApi::class)
class TrackerManager(
    private val pluginHost: PluginHost? = null,
    private val isPluginActiveFallback: (String) -> Boolean = { true },
) {

    companion object {
        const val ANILIST = 2L
        const val KITSU = 3L
        const val KAVITA = 8L

        // SY --> Mangadex from Neko
        const val MDLIST = 60L
        // SY <--
    }

    @Volatile
    private var externalTrackerPlugins: Map<String, TrackerPlugin> = emptyMap()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    init {
        pluginHost?.let { host ->
            scope.launch {
                host.trackerPlugins().collect { handles ->
                    val externalIds = host.entries.value
                        .filter { it.isActive && it.origin is PluginOrigin.External }
                        .mapTo(HashSet()) { it.id }
                    externalTrackerPlugins = handles
                        .filter { it.id in externalIds }
                        .associate { it.id to it.api }
                }
            }
        }
    }

    private fun isPluginActive(id: String): Boolean {
        val host = pluginHost ?: return isPluginActiveFallback(id)
        return host.entries.value.any { it.id == id && it.isActive }
    }

    val mdList = MdList(MDLIST)

    val myAnimeList = MyAnimeList(1L) { externalTrackerPlugins[BundledTrackerPlugins.MYANIMELIST_ID] }
    val aniList = Anilist(ANILIST) { externalTrackerPlugins[BundledTrackerPlugins.ANILIST_ID] }
    val kitsu = Kitsu(KITSU)
    val shikimori = Shikimori(4L)
    val bangumi = Bangumi(5L)
    val komga = Komga(6L)
    val mangaUpdates = MangaUpdates(7L)
    val kavita = Kavita(KAVITA)
    val suwayomi = Suwayomi(9L)

    /**
     * Trackers that need an app registration are only offered when their keys were set at build time
     * (see "App keys" in the README) or via bundled plugin settings; the rest are always available.
     */
    val trackers: List<Tracker>
        get() = listOfNotNull(
            mdList,
            myAnimeList.takeIf {
                isPluginActive(BundledTrackerPlugins.MYANIMELIST_ID) &&
                    (externalTrackerPlugins.containsKey(BundledTrackerPlugins.MYANIMELIST_ID) || MyAnimeListApi.hasClientId())
            },
            aniList.takeIf {
                isPluginActive(BundledTrackerPlugins.ANILIST_ID) &&
                    (externalTrackerPlugins.containsKey(BundledTrackerPlugins.ANILIST_ID) || AnilistApi.hasClientId())
            },
            kitsu,
            shikimori.takeIf {
                BuildConfig.SHIKIMORI_CLIENT_ID.isNotBlank() && BuildConfig.SHIKIMORI_CLIENT_SECRET.isNotBlank()
            },
            bangumi.takeIf { BuildConfig.BANGUMI_CLIENT_ID.isNotBlank() && BuildConfig.BANGUMI_CLIENT_SECRET.isNotBlank() },
            komga,
            mangaUpdates,
            kavita,
            suwayomi,
        )

    fun isAvailable(tracker: Tracker) = tracker in trackers

    fun loggedInTrackers() = trackers.filter { it.isLoggedIn }

    fun loggedInTrackersFlow(): Flow<List<Tracker>> {
        val current = trackers
        if (current.isEmpty()) return flowOf(emptyList())
        return combine(current.map { it.isLoggedInFlow }) {
            it.mapIndexedNotNull { index, isLoggedIn ->
                if (isLoggedIn) current[index] else null
            }
        }
    }

    fun get(id: Long) = trackers.find { it.id == id }

    fun getAll(ids: Set<Long>) = trackers.filter { it.id in ids }
}
