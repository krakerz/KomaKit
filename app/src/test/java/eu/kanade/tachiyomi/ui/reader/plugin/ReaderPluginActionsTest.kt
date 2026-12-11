package eu.kanade.tachiyomi.ui.reader.plugin

import io.kotest.matchers.shouldBe
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.plus
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.capability.ReaderActionPlugin
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.api.model.ReaderAction
import rie_zel.komakit.plugin.api.model.ReaderActionKind
import rie_zel.komakit.plugin.api.model.SessionContext
import rie_zel.komakit.plugin.host.PluginHandle

@OptIn(ExperimentalCoroutinesApi::class)
class ReaderPluginActionsTest {

    private class FakeActions : ReaderActionPlugin {
        val calls = mutableListOf<Pair<String, Boolean?>>()

        override suspend fun actions(contentType: ContentType) = listOf(
            ReaderAction("toggle", "Toggle", kind = ReaderActionKind.TOGGLE, initialState = false),
            ReaderAction("button", "Button", kind = ReaderActionKind.BUTTON),
        )

        override suspend fun onAction(actionId: String, state: Boolean?, session: SessionContext) {
            calls += actionId to state
        }
    }

    private val session = SessionContext(ContentType.MANGA, 1, 2, 3, "Title", "Chapter 1")

    private fun handle(plugin: ReaderActionPlugin) = PluginHandle("p", PluginDescriptor(id = "p", name = "p"), plugin)

    @Test
    fun `toggle flips its state and passes it on`() = runTest {
        val plugin = FakeActions()
        val actions = ReaderPluginActions({ flowOf(listOf(handle(plugin))) }, backgroundScope + UnconfinedTestDispatcher(testScheduler))
        advanceUntilIdle()

        actions.onAction("p", "toggle", session)
        advanceUntilIdle()

        plugin.calls shouldBe listOf("toggle" to true)
        actions.actions.value.first { it.action.id == "toggle" }.checked shouldBe true

        actions.onAction("p", "toggle", session)
        advanceUntilIdle()
        plugin.calls.last() shouldBe ("toggle" to false)
    }

    @Test
    fun `reports the plugin id after an action was handled`() = runTest {
        val plugin = FakeActions()
        val handled = mutableListOf<String>()
        val actions = ReaderPluginActions(
            { flowOf(listOf(handle(plugin))) },
            backgroundScope + UnconfinedTestDispatcher(testScheduler),
            handled::add,
        )
        advanceUntilIdle()

        actions.onAction("p", "toggle", session)
        advanceUntilIdle()

        handled shouldBe listOf("p")
    }

    @Test
    fun `button passes no state`() = runTest {
        val plugin = FakeActions()
        val actions = ReaderPluginActions({ flowOf(listOf(handle(plugin))) }, backgroundScope + UnconfinedTestDispatcher(testScheduler))
        advanceUntilIdle()

        actions.onAction("p", "button", session)
        advanceUntilIdle()

        plugin.calls shouldBe listOf("button" to null)
    }

    @Test
    fun `nothing is called without a session`() = runTest {
        val plugin = FakeActions()
        val actions = ReaderPluginActions({ flowOf(listOf(handle(plugin))) }, backgroundScope + UnconfinedTestDispatcher(testScheduler))
        advanceUntilIdle()

        actions.onAction("p", "button", null)
        advanceUntilIdle()

        plugin.calls shouldBe emptyList()
    }

    @Test
    fun `checked state survives a reload`() = runTest {
        val plugin = FakeActions()
        val handles = MutableStateFlow(listOf(handle(plugin)))
        val actions = ReaderPluginActions({ handles }, backgroundScope + UnconfinedTestDispatcher(testScheduler))
        advanceUntilIdle()
        actions.onAction("p", "toggle", session)
        advanceUntilIdle()

        handles.value = listOf(handle(plugin))
        actions.setContentType(ContentType.WEBTOON)
        advanceUntilIdle()

        actions.actions.value.first { it.action.id == "toggle" }.checked shouldBe true
    }
}
