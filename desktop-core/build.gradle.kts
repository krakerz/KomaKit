plugins {
    id("org.jetbrains.kotlin.jvm")
    alias(libs.plugins.kotlin.serialization)
    alias(mihonx.plugins.spotless)
    application
}

application {
    mainClass.set("rie_zel.komakit.desktop.MainKt")
}

kotlin {
    jvmToolchain(25)
    compilerOptions {
        freeCompilerArgs.addAll(
            "-Xexpect-actual-classes",
            "-opt-in=kotlinx.coroutines.ExperimentalCoroutinesApi",
            "-opt-in=kotlinx.serialization.ExperimentalSerializationApi",
        )
    }
}

sourceSets {
    main {
        kotlin {
            srcDir("../source-api/src/commonMain/kotlin")
            // Exclude SY-only metadata files that pull in i18n/moko resources not needed by the spike
            exclude("exh/metadata/**")
            exclude("exh/md/**")
            exclude("eu/kanade/tachiyomi/source/online/all/**")
            exclude("eu/kanade/tachiyomi/source/online/FollowsSource.kt")
            exclude("eu/kanade/tachiyomi/source/online/LoginSource.kt")
            exclude("eu/kanade/tachiyomi/source/online/MetadataSource.kt")
            exclude("eu/kanade/tachiyomi/source/online/NamespaceSource.kt")
            exclude("eu/kanade/tachiyomi/source/online/RandomMangaSource.kt")
            exclude("eu/kanade/tachiyomi/source/online/ResolvableSource.kt")
            exclude("eu/kanade/tachiyomi/source/online/UrlImportableSource.kt")
            exclude("eu/kanade/tachiyomi/source/PagePreviewSource.kt")
            exclude("eu/kanade/tachiyomi/source/PreferenceScreen.kt")
            exclude("eu/kanade/tachiyomi/util/RxExtension.kt")
            exclude("exh/source/DelegatedHttpSource.kt")
            exclude("exh/source/EnhancedHttpSource.kt")
            exclude("xyz/nulldev/ts/api/http/serializer/FilterSerializer.kt")
            exclude("xyz/nulldev/ts/api/http/serializer/FilterSerializerModels.kt")
        }
    }
}

dependencies {
    implementation(libs.kotlinx.coroutines.core)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.kotlinx.serialization.jsonOkio)
    implementation(libs.kotlinx.serialization.protobuf)
    implementation(libs.okhttp.core)
    implementation(libs.okhttp.logging)
    implementation(libs.okhttp.brotli)
    implementation(libs.okhttp.zstd)
    implementation(libs.okhttp.dnsOverHttps)
    implementation(libs.okio)
    implementation(libs.jsoup)
    implementation(libs.rxJava)
    implementation(libs.injekt)
    implementation(libs.kotlin.reflect)

    // APK manifest / resource parsing (pure JVM)
    implementation("net.dongliu:apk-parser:2.6.10")
    // Official Google pure-JVM APK v1/v2/v3/v4 signature verifier
    implementation("com.android.tools.build:apksig:8.7.3")
    // DEX -> JAR bytecode translation (preserves exact DEX try/catch boundaries for strict JVM verification)
    implementation("de.femtopedia.dex2jar:dex-translator:2.4.39")
    // ASM 9.11.1 supports JDK 25 (major 69) and classpath-aware COMPUTE_FRAMES repair
    implementation("org.ow2.asm:asm:9.11.1")
    implementation("org.ow2.asm:asm-tree:9.11.1")
    implementation("org.ow2.asm:asm-analysis:9.11.1")
    implementation("org.ow2.asm:asm-util:9.11.1")
    implementation("org.ow2.asm:asm-commons:9.11.1")

    // Compose runtime annotations (e.g. @Immutable/@Stable) used by source-api
    implementation("org.jetbrains.compose.runtime:runtime-desktop:1.7.3")

    testImplementation(libs.bundles.test)
    testRuntimeOnly(libs.junit.platform.launcher)
}

tasks.test {
    useJUnitPlatform()
}
