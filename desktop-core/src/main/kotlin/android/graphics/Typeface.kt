@file:Suppress("unused")

package android.graphics

import java.awt.Font
import java.io.File

/** A font family plus style; the style bits equal [java.awt.Font]'s. */
class Typeface private constructor(internal val font: Font, val style: Int) {
    fun isBold(): Boolean = style and BOLD != 0
    fun isItalic(): Boolean = style and ITALIC != 0

    companion object {
        const val NORMAL = 0
        const val BOLD = 1
        const val ITALIC = 2
        const val BOLD_ITALIC = 3

        @JvmField val DEFAULT = Typeface(Font(Font.SANS_SERIF, Font.PLAIN, 1), NORMAL)

        @JvmField val DEFAULT_BOLD = Typeface(Font(Font.SANS_SERIF, Font.PLAIN, 1), BOLD)

        @JvmField val SANS_SERIF = Typeface(Font(Font.SANS_SERIF, Font.PLAIN, 1), NORMAL)

        @JvmField val SERIF = Typeface(Font(Font.SERIF, Font.PLAIN, 1), NORMAL)

        @JvmField val MONOSPACE = Typeface(Font(Font.MONOSPACED, Font.PLAIN, 1), NORMAL)

        @JvmStatic
        fun create(family: Typeface?, style: Int): Typeface = Typeface((family ?: DEFAULT).font, style and BOLD_ITALIC)

        @JvmStatic
        fun create(familyName: String?, style: Int): Typeface {
            val family = when {
                familyName == null -> DEFAULT
                "mono" in familyName -> MONOSPACE
                "serif" in familyName && "sans" !in familyName -> SERIF
                else -> SANS_SERIF
            }
            return create(family, style)
        }

        @JvmStatic
        fun defaultFromStyle(style: Int): Typeface = create(DEFAULT, style)

        /** Throws on an unreadable font file, as on Android. */
        @JvmStatic
        fun createFromFile(file: File): Typeface = runCatching { Font.createFont(Font.TRUETYPE_FONT, file) }
            .map { Typeface(it, NORMAL) }
            .getOrElse { throw RuntimeException("Font asset not found ${file.path}", it) }

        @JvmStatic
        fun createFromFile(path: String): Typeface = createFromFile(File(path))
    }
}
