@file:Suppress("unused")

package android.media

import rie_zel.komakit.desktop.compat.compatUnsupported
import java.util.UUID

open class MediaDrm(uuid: UUID) {
    init {
        compatUnsupported("MediaDrm", "<init>")
    }

    open fun release(): Unit = compatUnsupported("MediaDrm", "release")
}
