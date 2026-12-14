import java.util.Properties

plugins {
    alias(mihonx.plugins.android.application)
    alias(mihonx.plugins.spotless)
}

val appKeyProperties = Properties().apply {
    rootProject.file("local.properties").takeIf { it.exists() }?.inputStream()?.use(::load)
}

fun appKey(propName: String, envName: String): String {
    val value = appKeyProperties.getProperty(propName)
        ?: providers.gradleProperty(propName).orNull
        ?: System.getenv(envName)
        ?: ""
    return "\"" + value.replace("\\", "\\\\").replace("\"", "\\\"") + "\""
}

android {
    namespace = "rie_zel.komakit.bundled.myanimelist"

    defaultConfig {
        applicationId = "rie_zel.komakit.bundled.myanimelist"
        versionCode = 100
        versionName = "0.1.0"

        buildConfigField("String", "MAL_CLIENT_ID", appKey("komakit.mal.clientId", "KOMAKIT_MAL_CLIENT_ID"))
    }

    buildFeatures {
        buildConfig = true
    }
}

dependencies {
    implementation(projects.pluginApi)
    implementation(projects.trackerCore)
    implementation(projects.core.common)
    implementation(libs.kotlinx.coroutines.android)
}
