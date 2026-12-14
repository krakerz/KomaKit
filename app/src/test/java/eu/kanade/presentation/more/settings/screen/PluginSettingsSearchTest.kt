package eu.kanade.presentation.more.settings.screen

import eu.kanade.presentation.more.settings.Preference
import io.kotest.matchers.collections.shouldHaveSize
import io.kotest.matchers.shouldBe
import io.kotest.matchers.types.shouldBeInstanceOf
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.model.SettingItem
import rie_zel.komakit.plugin.api.model.SettingOption
import rie_zel.komakit.plugin.api.model.SettingsSchema

class PluginSettingsSearchTest {

    @Test
    fun `empty schema produces empty preferences`() {
        SettingsSchema(emptyList()).toSearchPreferences() shouldBe emptyList()
    }

    @Test
    fun `ungrouped and header-grouped items map to top-level and PreferenceGroup items`() {
        val schema = SettingsSchema(
            items = listOf(
                SettingItem.Toggle(
                    key = "enabled",
                    title = "Enable overlay",
                    summary = "Show translated bubbles",
                    default = true,
                ),
                SettingItem.Header(title = "OAuth"),
                SettingItem.Text(
                    key = "client_id",
                    title = "Client ID",
                    summary = "Custom OAuth app",
                    default = "",
                ),
                SettingItem.Choice(
                    key = "mode",
                    title = "Mode",
                    options = listOf(SettingOption("fast", "Fast")),
                    default = "fast",
                ),
                SettingItem.Header(title = "Empty header"),
                SettingItem.Header(title = "Performance"),
                SettingItem.Slider(
                    key = "threads",
                    title = "Threads",
                    min = 1f,
                    max = 4f,
                    step = 1f,
                    default = 2f,
                ),
            ),
        )

        val prefs = schema.toSearchPreferences()
        prefs shouldHaveSize 3

        val first = prefs[0].shouldBeInstanceOf<Preference.PreferenceItem.TextPreference>()
        first.title shouldBe "Enable overlay"
        first.subtitle shouldBe "Show translated bubbles"

        val oauthGroup = prefs[1].shouldBeInstanceOf<Preference.PreferenceGroup>()
        oauthGroup.title shouldBe "OAuth"
        oauthGroup.preferenceItems shouldHaveSize 2
        oauthGroup.preferenceItems[0].title shouldBe "Client ID"
        oauthGroup.preferenceItems[1].title shouldBe "Mode"

        val perfGroup = prefs[2].shouldBeInstanceOf<Preference.PreferenceGroup>()
        perfGroup.title shouldBe "Performance"
        perfGroup.preferenceItems shouldHaveSize 1
        perfGroup.preferenceItems[0].title shouldBe "Threads"
    }
}
