package rie_zel.komakit.desktop.browser

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class OriginRulesTest {
    @Test
    fun `wildcard matches all origins including opaque and blank`() {
        val rules = listOf("*")
        assertTrue(OriginRules.matches(rules, "https://example.com"))
        assertTrue(OriginRules.matches(rules, "http://127.0.0.1:8080"))
        assertTrue(OriginRules.matches(rules, "about:blank"))
        assertTrue(OriginRules.matches(rules, "data:text/html,hi"))
        assertTrue(OriginRules.matches(rules, "null"))
        assertTrue(OriginRules.matches(rules, ""))
    }

    @Test
    fun `exact origin matches case-insensitively and normalizes default ports`() {
        assertTrue(OriginRules.matches(listOf("https://example.com"), "https://EXAMPLE.COM:443/path?a=1"))
        assertTrue(OriginRules.matches(listOf("https://example.com:443"), "https://example.com"))
        assertTrue(OriginRules.matches(listOf("http://example.com"), "http://example.com:80/foo"))
        assertTrue(OriginRules.matches(listOf("http://127.0.0.1:8080"), "http://127.0.0.1:8080/page"))

        assertFalse(OriginRules.matches(listOf("https://example.com"), "http://example.com"))
        assertFalse(OriginRules.matches(listOf("https://example.com"), "https://example.com:8443"))
        assertFalse(OriginRules.matches(listOf("http://127.0.0.1:8080"), "http://127.0.0.1:9090"))
        assertFalse(OriginRules.matches(listOf("https://example.com"), "https://sub.example.com"))
    }

    @Test
    fun `subdomain wildcard matches strict subdomains and rejects apex`() {
        val rules = listOf("https://*.example.com")
        assertTrue(OriginRules.matches(rules, "https://a.example.com"))
        assertTrue(OriginRules.matches(rules, "https://a.b.example.com:443/x"))
        assertFalse(OriginRules.matches(rules, "https://example.com"))
        assertFalse(OriginRules.matches(rules, "https://notexample.com"))
        assertFalse(OriginRules.matches(rules, "http://a.example.com"))
        assertFalse(OriginRules.matches(rules, "https://a.example.com:8443"))
    }

    @Test
    fun `invalid and opaque origins fail non-wildcard rules`() {
        val rules = listOf("https://example.com", "http://127.0.0.1:8080")
        assertFalse(OriginRules.matches(rules, "about:blank"))
        assertFalse(OriginRules.matches(rules, "null"))
        assertFalse(OriginRules.matches(rules, ""))
        assertFalse(OriginRules.matches(rules, "data:text/html,ok"))
        assertFalse(OriginRules.matches(emptyList(), "https://example.com"))
    }

    @Test
    fun `originStringOf normalizes urls`() {
        assertEquals("https://example.com", OriginRules.originStringOf("https://EXAMPLE.COM:443/foo"))
        assertEquals("http://127.0.0.1:8080", OriginRules.originStringOf("http://127.0.0.1:8080/bar?x=1"))
        assertEquals("", OriginRules.originStringOf("about:blank"))
        assertEquals("", OriginRules.originStringOf("null"))
    }
}
