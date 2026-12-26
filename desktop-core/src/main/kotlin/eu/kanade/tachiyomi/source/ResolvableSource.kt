@file:Suppress("ktlint:standard:class-naming", "unused")

package eu.kanade.tachiyomi.source

import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga

interface ResolvableSource {
    fun isResolvable(url: String): Boolean

    suspend fun resolve(url: String): `ResolvableSource$Resource`
}

sealed interface `ResolvableSource$Resource`

class `ResolvableSource$Resource$Manga`(
    val manga: SManga,
    val chapter: SChapter? = null,
) : `ResolvableSource$Resource`
