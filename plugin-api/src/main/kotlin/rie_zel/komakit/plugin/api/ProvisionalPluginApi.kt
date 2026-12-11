
package rie_zel.komakit.plugin.api

/** Marks API whose shape may still change before it is declared stable. */
@RequiresOptIn(level = RequiresOptIn.Level.WARNING, message = "This plugin API is provisional and may change.")
@Retention(AnnotationRetention.BINARY)
annotation class ProvisionalPluginApi
