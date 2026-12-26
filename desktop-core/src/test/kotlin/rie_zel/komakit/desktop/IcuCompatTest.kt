package rie_zel.komakit.desktop

import android.icu.text.Collator
import android.icu.text.RuleBasedCollator
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.util.Locale

class IcuCompatTest {
    private fun plain() = Collator.getInstance(Locale.ENGLISH) as RuleBasedCollator

    private fun numeric() = plain().apply { setNumericCollation(true) }

    private fun assertOrder(vararg sorted: String) {
        val collator = numeric()
        for ((i, a) in sorted.withIndex()) {
            for ((j, b) in sorted.withIndex()) {
                assertEquals(i.compareTo(j), Integer.signum(collator.compare(a, b)), "'$a' and '$b'")
            }
        }
    }

    @Test
    fun `numeric collation orders numbers by value`() {
        assertOrder("Chapter", "Chapter 0", "Chapter 2", "Chapter 2 b", "Chapter 10", "Chapter 10.2", "Chapter 10.10", "Chapter x")
        assertOrder("", "0", "1", "9", "10", "123456789", "1234567890", "1" + "0".repeat(98), "9".repeat(99), "1" + "0".repeat(99), "a")
        assertOrder("v1c9", "v1c10", "v2c1", "v10c1")
    }

    @Test
    fun `numeric collation ignores leading zeros and the script of digits`() {
        val collator = numeric()
        assertEquals(0, collator.compare("Chapter 002", "Chapter 2"))
        assertEquals(0, collator.compare("000", "0"))
        assertEquals(0, collator.compare("\u0661\u0662", "12"))
        assertTrue(collator.compare("Chapter 0010", "Chapter 9") > 0)
        collator.setStrength(Collator.IDENTICAL)
        assertTrue(collator.compare("Chapter 002", "Chapter 2") != 0)
    }

    @Test
    fun `a number outweighs a case or accent difference before it`() {
        val names = listOf("Chapter", "chapter", "Ch\u00e4pter")
        for (a in names) for (b in names) assertTrue(numeric().compare("$a 2", "$b 10") < 0, "$a $b")
    }

    @Test
    fun `sorting objects is numeric only when asked for`() {
        val chapters = listOf("Chapter 10", "Chapter 2", "Chapter 1")
        assertEquals(listOf("Chapter 1", "Chapter 2", "Chapter 10"), chapters.sortedWith(numeric()))
        assertEquals(listOf("Chapter 1", "Chapter 10", "Chapter 2"), chapters.sortedWith(plain()))
    }
}
