
package rie_zel.komakit.plugin.api.model

import java.io.InputStream

/** The page image handed to a plugin; the stream is opened (and closed) by the plugin. */
interface PageImage {
    val mimeType: String?

    fun open(): InputStream
}
