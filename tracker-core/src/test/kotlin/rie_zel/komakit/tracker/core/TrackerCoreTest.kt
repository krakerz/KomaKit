package rie_zel.komakit.tracker.core

import io.kotest.matchers.shouldBe
import kotlinx.serialization.json.Json
import org.junit.jupiter.api.Test
import rie_zel.komakit.tracker.core.anilist.ALSearchResult
import rie_zel.komakit.tracker.core.anilist.AlConstants
import rie_zel.komakit.tracker.core.mal.MALOAuth
import rie_zel.komakit.tracker.core.mal.MalConstants

class TrackerCoreTest {

    private val json = Json { ignoreUnknownKeys = true }

    @Test
    fun `mal status round-trips`() {
        MalConstants.toApiStatus(MalConstants.READING) shouldBe "reading"
        MalConstants.toApiStatus(MalConstants.COMPLETED) shouldBe "completed"
        MalConstants.toApiStatus(MalConstants.ON_HOLD) shouldBe "on_hold"
        MalConstants.toApiStatus(MalConstants.DROPPED) shouldBe "dropped"
        MalConstants.toApiStatus(MalConstants.PLAN_TO_READ) shouldBe "plan_to_read"
        MalConstants.toApiStatus(MalConstants.REREADING) shouldBe "reading"

        MalConstants.fromApiStatus("reading") shouldBe MalConstants.READING
        MalConstants.fromApiStatus("plan_to_read") shouldBe MalConstants.PLAN_TO_READ
    }

    @Test
    fun `anilist status and score mappings work`() {
        AlConstants.toApiStatus(AlConstants.READING) shouldBe "CURRENT"
        AlConstants.toApiStatus(AlConstants.REREADING) shouldBe "REPEATING"
        AlConstants.fromApiStatus("PLANNING") shouldBe AlConstants.PLAN_TO_READ

        AlConstants.toApiScore(80.0, AlConstants.POINT_10) shouldBe "8"
        AlConstants.toApiScore(85.0, AlConstants.POINT_100) shouldBe "85"
        AlConstants.toApiScore(50.0, AlConstants.POINT_5) shouldBe "3"
        AlConstants.toApiScore(80.0, AlConstants.POINT_3) shouldBe ":)"
        AlConstants.toApiScore(85.0, AlConstants.POINT_10_DECIMAL) shouldBe "8.5"
    }

    @Test
    fun `mal oauth expiry respects 60s buffer`() {
        val nowSec = System.currentTimeMillis() / 1000
        val fresh = MALOAuth("Bearer", "ref", "acc", expiresIn = 3600, createdAt = nowSec)
        val expiring = MALOAuth("Bearer", "ref", "acc", expiresIn = 30, createdAt = nowSec)

        fresh.isExpired() shouldBe false
        expiring.isExpired() shouldBe true
    }

    @Test
    fun `anilist search dto parses and maps to CoreTrackSearch`() {
        val payload = """
            {
              "data": {
                "Page": {
                  "media": [
                    {
                      "id": 30002,
                      "title": { "userPreferred": "Berserk" },
                      "coverImage": { "large": "https://example.com/berserk.jpg" },
                      "description": "Guts &amp; Griffith",
                      "format": "MANGA",
                      "status": "RELEASING",
                      "startDate": { "year": 1989, "month": 8, "day": 25 },
                      "chapters": 376,
                      "averageScore": 93,
                      "staff": {
                        "edges": [
                          {
                            "role": "Story & Art",
                            "node": { "name": { "userPreferred": "Kentaro Miura", "native": null, "full": null } }
                          }
                        ]
                      }
                    }
                  ]
                }
              }
            }
        """.trimIndent()

        val result = json.decodeFromString<ALSearchResult>(payload)
        val track = result.data.page.media.single().toALManga().toCoreTrackSearch()
        track.remoteId shouldBe 30002L
        track.title shouldBe "Berserk"
        track.summary shouldBe "Guts & Griffith"
        track.authors shouldBe listOf("Kentaro Miura")
        track.artists shouldBe listOf("Kentaro Miura")
    }
}
