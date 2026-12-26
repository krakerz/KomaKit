@file:Suppress("ktlint:standard:class-naming", "unused")

package eu.kanade.tachiyomi.source

import eu.kanade.tachiyomi.source.model.SManga

interface SourceMigrator {
    val version: Int
    val sourceId: Long
    val fromSourceIds: Set<Long> get() = emptySet()

    suspend fun migrate(entries: List<`SourceMigrator$Entry`>): List<SManga?>
}

class `SourceMigrator$Entry`(val sourceId: Long, val manga: SManga)

interface SourceMigrators {
    operator fun invoke(): List<SourceMigrator>
}
