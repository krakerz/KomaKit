@file:Suppress("unused", "ktlint:standard:filename")

package exh.source

import eu.kanade.tachiyomi.source.online.HttpSource

open class DelegatedHttpSource(val delegate: HttpSource) : HttpSource() {
    open val networkHttpClient: okhttp3.OkHttpClient get() = delegate.client
    open val baseHttpClient: okhttp3.OkHttpClient get() = delegate.client
    override val name: String get() = delegate.name
    override val lang: String get() = delegate.lang
    override val baseUrl: String get() = delegate.baseUrl
    override val supportsLatest: Boolean get() = delegate.supportsLatest
    override fun popularMangaRequest(page: Int) = error("Stub")
    override fun popularMangaParse(response: okhttp3.Response) = error("Stub")
    override fun latestUpdatesRequest(page: Int) = error("Stub")
    override fun latestUpdatesParse(response: okhttp3.Response) = error("Stub")
    override fun searchMangaRequest(page: Int, query: String, filters: eu.kanade.tachiyomi.source.model.FilterList) = error("Stub")
    override fun searchMangaParse(response: okhttp3.Response) = error("Stub")
    override fun mangaDetailsParse(response: okhttp3.Response) = error("Stub")
    override fun chapterListParse(response: okhttp3.Response) = error("Stub")
    override fun pageListParse(response: okhttp3.Response) = error("Stub")
    override fun imageUrlParse(response: okhttp3.Response) = error("Stub")
}
