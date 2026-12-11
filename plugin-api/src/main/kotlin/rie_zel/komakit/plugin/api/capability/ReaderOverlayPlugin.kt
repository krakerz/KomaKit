
package rie_zel.komakit.plugin.api.capability

import rie_zel.komakit.plugin.api.model.OverlayBox
import rie_zel.komakit.plugin.api.model.OverlayResult
import rie_zel.komakit.plugin.api.model.PageContext
import rie_zel.komakit.plugin.api.model.PageImage

interface ReaderOverlayPlugin {
    suspend fun processPage(page: PageContext, image: PageImage): OverlayResult

    /** Hint only; the host decides whether to call [processPage] early. */
    suspend fun onPagePrefetch(pages: List<PageContext>) {}

    /** Returns a replacement for [box] (e.g. re-translated), or null to keep it. */
    suspend fun onBoxTapped(page: PageContext, box: OverlayBox): OverlayBox? = null
}
