// AM (CONNECTIONS) -->
package eu.kanade.tachiyomi.data.connections

import eu.kanade.tachiyomi.BuildConfig
import eu.kanade.tachiyomi.data.connections.discord.Discord

class ConnectionsManager {

    companion object {
        const val DISCORD = 201L
    }

    val discord = Discord(DISCORD)

    // Discord needs the app's own application id (komakit.discord.appId); hidden and never started without it
    val isDiscordAvailable = BuildConfig.DISCORD_APP_ID.isNotBlank()

    private val services = listOf(discord)

    fun getService(id: Long) = services.find { it.id == id }
}
// <-- AM (CONNECTIONS)
