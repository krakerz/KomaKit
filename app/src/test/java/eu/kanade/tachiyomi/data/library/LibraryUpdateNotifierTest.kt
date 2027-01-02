package eu.kanade.tachiyomi.data.library

import io.kotest.matchers.collections.shouldBeEmpty
import io.kotest.matchers.collections.shouldContainExactly
import io.kotest.matchers.collections.shouldHaveSize
import io.kotest.matchers.shouldBe
import org.junit.jupiter.api.Test

class LibraryUpdateNotifierTest {

    @Test
    fun `shouldPostIndividualNotifications returns false for zero updates`() {
        shouldPostIndividualNotifications(updateCount = 0, hideContent = false) shouldBe false
        shouldPostIndividualNotifications(updateCount = 0, hideContent = true) shouldBe false
    }

    @Test
    fun `shouldPostIndividualNotifications returns true for 1 to 5 updates when content visible`() {
        for (count in 1..MAX_INDIVIDUAL_NOTIFICATIONS) {
            shouldPostIndividualNotifications(updateCount = count, hideContent = false) shouldBe true
        }
    }

    @Test
    fun `shouldPostIndividualNotifications returns false above threshold`() {
        shouldPostIndividualNotifications(updateCount = 6, hideContent = false) shouldBe false
        shouldPostIndividualNotifications(updateCount = 34, hideContent = false) shouldBe false
    }

    @Test
    fun `shouldPostIndividualNotifications returns false when content is hidden`() {
        shouldPostIndividualNotifications(updateCount = 1, hideContent = true) shouldBe false
        shouldPostIndividualNotifications(updateCount = 3, hideContent = true) shouldBe false
    }

    @Test
    fun `staleChildNotificationIdsToCancel cancels all active children when collapsing`() {
        val active = listOf(
            ActiveGroupNotification(id = 1, postTime = 100L),
            ActiveGroupNotification(id = 2, postTime = 200L),
            ActiveGroupNotification(id = 3, postTime = 300L),
        )

        val toCancel = staleChildNotificationIdsToCancel(
            activeChildren = active,
            incomingChildIds = setOf(2, 4, 5, 6, 7, 8),
            postIndividual = false,
        )

        toCancel shouldContainExactly listOf(1, 2, 3)
    }

    @Test
    fun `staleChildNotificationIdsToCancel cancels nothing when total fits within max`() {
        val active = listOf(
            ActiveGroupNotification(id = 1, postTime = 100L),
            ActiveGroupNotification(id = 2, postTime = 200L),
        )

        val toCancel = staleChildNotificationIdsToCancel(
            activeChildren = active,
            incomingChildIds = setOf(3, 4, 5),
            postIndividual = true,
        )

        toCancel.shouldBeEmpty()
    }

    @Test
    fun `staleChildNotificationIdsToCancel cancels oldest excess excluding incoming IDs`() {
        val active = listOf(
            ActiveGroupNotification(id = 10, postTime = 50L), // incoming, updated in place
            ActiveGroupNotification(id = 20, postTime = 100L), // oldest non-incoming -> cancel
            ActiveGroupNotification(id = 30, postTime = 300L), // newest non-incoming -> keep
            ActiveGroupNotification(id = 40, postTime = 200L), // second oldest non-incoming -> cancel
        )

        val toCancel = staleChildNotificationIdsToCancel(
            activeChildren = active,
            incomingChildIds = setOf(10, 50, 60, 70),
            postIndividual = true,
        )

        // keptOthers = [20(100), 30(300), 40(200)] (size 3) + incoming (size 4) = 7 > 5 => cancel 2 oldest
        toCancel shouldContainExactly listOf(20, 40)
    }

    @Test
    fun `formatSummaryLines formats, truncates titles, and caps line count`() {
        val items = (1..15).map { index ->
            val title = if (index == 1) {
                "Short Title"
            } else {
                "A Very Long Manga Title That Exceeds Limit $index"
            }
            title to "Chapter $index"
        }

        val lines = formatSummaryLines(items, maxLines = 6, titleMaxLen = 20)

        lines shouldHaveSize 6
        lines[0] shouldBe "Short Title — Chapter 1"
        lines[1] shouldBe "A Very Long Manga T… — Chapter 2"
        lines[5] shouldBe "A Very Long Manga T… — Chapter 6"
    }
}
