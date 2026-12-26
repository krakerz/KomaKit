package rie_zel.komakit.desktop.browser

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.put
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import rie_zel.komakit.desktop.network.StoredCookie

/** OkHttp's "never expires": what a session cookie has in the store. */
private const val SESSION_EXPIRY = 253402300799999L
private val SAME_SITE = listOf("Strict", "Lax", "None")

/** The registrable domain of [url], or its host for IP addresses and local names. */
fun siteOf(url: HttpUrl): String = url.topPrivateDomain() ?: url.host

fun StoredCookie.belongsTo(site: String): Boolean =
    domain.equals(site, ignoreCase = true) || domain.endsWith(".$site", ignoreCase = true)

/** This cookie as a CDP `CookieParam` for `Storage.setCookies`. */
fun StoredCookie.toCdp(): JsonObject = buildJsonObject {
    put("name", name)
    put("value", value)
    put("domain", if (hostOnly) domain else ".$domain")
    put("path", path)
    put("secure", secure)
    put("httpOnly", httpOnly)
    if (expiresAt < SESSION_EXPIRY) put("expires", expiresAt / 1000.0)
    val policy = SAME_SITE.firstOrNull { it.equals(sameSite, ignoreCase = true) }
    if (policy != null && (policy != "None" || secure)) put("sameSite", policy)
}

/** A CDP cookie, or null when OkHttp can't hold or send it. */
fun cdpToStored(cookie: JsonObject): StoredCookie? {
    fun text(key: String) = (cookie[key] as? JsonPrimitive)?.contentOrNull
    fun flag(key: String) = (cookie[key] as? JsonPrimitive)?.booleanOrNull == true

    val name = text("name") ?: return null
    val value = text("value") ?: return null
    val domain = text("domain") ?: return null
    // OkHttp refuses the whole request if its Cookie header has other characters.
    if (!(name + value).all { it == '\t' || it in ' '..'~' }) return null
    val expires = (cookie["expires"] as? JsonPrimitive)?.doubleOrNull
    val expiresAt = if (flag("session") || expires == null || expires < 0) {
        SESSION_EXPIRY
    } else {
        (expires * 1000).toLong()
    }
    val stored = StoredCookie(
        name = name,
        value = value,
        domain = domain.removePrefix("."),
        path = text("path") ?: "/",
        expiresAt = expiresAt,
        secure = flag("secure"),
        httpOnly = flag("httpOnly"),
        hostOnly = !domain.startsWith("."),
        sameSite = text("sameSite"),
    )
    // Through OkHttp's builder, which validates and writes the domain the way the store compares it.
    return runCatching { StoredCookie.fromOkHttpCookie(stored.toOkHttpCookie()) }.getOrNull()
}

/**
 * The cookies of [site] in a `Storage.getCookies` result. Of partitioned cookies with the same name, domain
 * and path, the site's own partition wins over the unpartitioned cookie; other partitions are ignored.
 */
fun siteCookies(cdpCookies: List<JsonObject>, site: String): List<StoredCookie> =
    cdpCookies
        .mapNotNull { raw ->
            val rank = partitionRank(raw, site) ?: return@mapNotNull null
            cdpToStored(raw)?.takeIf { it.belongsTo(site) }?.let { rank to it }
        }
        .sortedBy { it.first }
        .map { it.second }
        .distinctBy { Triple(it.name, it.domain, it.path) to it.hostOnly }

/** 0 for the site's own partition, 1 for no partition, null for another site's. */
private fun partitionRank(cookie: JsonObject, site: String): Int? {
    val key = cookie["partitionKey"] ?: return 1
    // A string before Chrome 130, an object since.
    val topLevel = when (key) {
        is JsonObject -> (key["topLevelSite"] as? JsonPrimitive)?.contentOrNull
        is JsonPrimitive -> key.contentOrNull
        else -> null
    } ?: return 1
    val host = topLevel.toHttpUrlOrNull()?.host ?: return null
    return if (host.equals(site, ignoreCase = true)) 0 else null
}

/**
 * The `Storage.setCookies` entry that deletes a cookie as `Storage.getCookies` returned it. Taken from the raw
 * cookie because a partitioned one is only deleted with its `partitionKey`.
 */
fun cdpDeletion(cookie: JsonObject): JsonObject = JsonObject(
    cookie.filterKeys { it in setOf("name", "value", "domain", "path", "secure", "httpOnly", "partitionKey") } +
        ("expires" to JsonPrimitive(1)),
)
