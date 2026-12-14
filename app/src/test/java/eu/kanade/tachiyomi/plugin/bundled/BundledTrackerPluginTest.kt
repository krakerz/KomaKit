package eu.kanade.tachiyomi.plugin.bundled

import android.net.Uri
import eu.kanade.domain.track.service.TrackPreferences
import eu.kanade.tachiyomi.BuildConfig
import eu.kanade.tachiyomi.data.track.Tracker
import eu.kanade.tachiyomi.data.track.TrackerManager
import eu.kanade.tachiyomi.data.track.anilist.AnilistApi
import eu.kanade.tachiyomi.data.track.myanimelist.MyAnimeListApi
import io.kotest.matchers.collections.shouldContain
import io.kotest.matchers.collections.shouldNotContain
import io.kotest.matchers.shouldBe
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.BeforeEach
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingValue
import tachiyomi.core.common.preference.InMemoryPreferenceStore
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.addFactory

class BundledTrackerPluginTest {

    @BeforeEach
    fun setUp() {
        val trackPreferences = TrackPreferences(InMemoryPreferenceStore())
        Injekt.addFactory { trackPreferences }
    }

    @AfterEach
    fun tearDown() {
        MyAnimeListApi.customClientId = ""
        AnilistApi.customClientId = ""
    }

    @Test
    fun `settingsSchema has client_id and onSettingsChanged trims and forwards value`() = runTest {
        var receivedClientId: String? = null
        val tracker = mockk<Tracker>(relaxed = true)
        val plugin = BundledTrackerPlugin(
            id = BundledTrackerPlugins.MYANIMELIST_ID,
            name = "MyAnimeList",
            description = "Track manga progress with MyAnimeList.",
            redirectUri = "komakit://myanimelist-auth",
            authParamKey = "code",
            trackerProvider = { tracker },
            authUrlProvider = { mockk<Uri>() },
            onClientIdChanged = { receivedClientId = it },
            version = "1.0.0",
        )

        val schema = plugin.settingsSchema()
        val clientIdItem = schema.items.filterIsInstance<SettingItem.Text>()
            .single { it.key == BundledTrackerPlugin.CLIENT_ID_KEY }
        clientIdItem.title shouldBe "Client ID"

        plugin.onSettingsChanged(mapOf(BundledTrackerPlugin.CLIENT_ID_KEY to SettingValue.Str("  custom-id-123  ")))
        receivedClientId shouldBe "custom-id-123"
    }

    @Test
    fun `clearCache does not log out tracker`() = runTest {
        val tracker = mockk<Tracker>(relaxed = true)
        val plugin = BundledTrackerPlugin(
            id = BundledTrackerPlugins.ANILIST_ID,
            name = "AniList",
            description = "Track manga progress with AniList.",
            redirectUri = "komakit://anilist-auth",
            authParamKey = "access_token",
            trackerProvider = { tracker },
            authUrlProvider = { mockk<Uri>() },
            onClientIdChanged = {},
            version = "1.0.0",
        )

        plugin.clearCache()

        verify(exactly = 0) { tracker.logout() }
    }

    @Test
    fun `MyAnimeListApi and AnilistApi customClientId overrides BuildConfig when non-blank`() {
        MyAnimeListApi.customClientId = ""
        MyAnimeListApi.hasClientId() shouldBe BuildConfig.MAL_CLIENT_ID.isNotBlank()

        MyAnimeListApi.customClientId = "mal-custom"
        MyAnimeListApi.hasClientId() shouldBe true

        MyAnimeListApi.customClientId = "   "
        MyAnimeListApi.hasClientId() shouldBe BuildConfig.MAL_CLIENT_ID.isNotBlank()

        AnilistApi.customClientId = ""
        AnilistApi.hasClientId() shouldBe BuildConfig.ANILIST_CLIENT_ID.isNotBlank()

        AnilistApi.customClientId = "al-custom"
        AnilistApi.hasClientId() shouldBe true

        AnilistApi.customClientId = "   "
        AnilistApi.hasClientId() shouldBe BuildConfig.ANILIST_CLIENT_ID.isNotBlank()
    }

    @Test
    fun `TrackerManager respects isPluginActive and hasClientId for bundled trackers`() {
        MyAnimeListApi.customClientId = "mal-custom"
        AnilistApi.customClientId = "al-custom"

        val activeIds = mutableSetOf(
            BundledTrackerPlugins.MYANIMELIST_ID,
            BundledTrackerPlugins.ANILIST_ID,
        )
        val manager = TrackerManager { it in activeIds }

        manager.trackers shouldContain manager.myAnimeList
        manager.trackers shouldContain manager.aniList

        activeIds.remove(BundledTrackerPlugins.MYANIMELIST_ID)
        manager.trackers shouldNotContain manager.myAnimeList
        manager.trackers shouldContain manager.aniList

        activeIds.remove(BundledTrackerPlugins.ANILIST_ID)
        manager.trackers shouldNotContain manager.myAnimeList
        manager.trackers shouldNotContain manager.aniList
    }
}
