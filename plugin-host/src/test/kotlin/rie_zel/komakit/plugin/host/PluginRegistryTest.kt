package rie_zel.komakit.plugin.host

import io.kotest.matchers.collections.shouldBeEmpty
import io.kotest.matchers.collections.shouldContain
import io.kotest.matchers.shouldBe
import io.kotest.matchers.types.shouldBeInstanceOf
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Test
import rie_zel.komakit.plugin.api.Capability
import rie_zel.komakit.plugin.api.KomaKitPlugin
import rie_zel.komakit.plugin.api.PluginCapabilities
import rie_zel.komakit.plugin.api.PluginContract
import rie_zel.komakit.plugin.api.PluginDescriptor
import rie_zel.komakit.plugin.api.model.ContentType
import rie_zel.komakit.plugin.host.external.ExternalCandidate
import rie_zel.komakit.plugin.host.external.PluginPackageScanner

class PluginRegistryTest {

    private val scanner = FakeScanner()
    private val store = FakeStateStore()

    private fun TestScope.registry() = PluginRegistry(scanner, store, backgroundScope, StandardTestDispatcher(testScheduler))

    private fun PluginRegistry.current(scope: TestScope): List<PluginEntry> {
        scope.runCurrent()
        return entries.value
    }

    private suspend fun TestScope.scanned(registry: PluginRegistry, vararg candidates: ExternalCandidate): List<PluginEntry> {
        scanner.result = candidates.toList()
        registry.rescan()
        return registry.current(this)
    }

    @Test
    fun `bundled plugin follows enabledByDefault until the user decides`() = runTest {
        val registry = registry()
        registry.registerBundled(bundled("on", enabledByDefault = true))
        registry.registerBundled(bundled("off", enabledByDefault = false))

        val entries = registry.current(this).associateBy { it.id }
        entries.getValue(bundledId("on")).enabled shouldBe true
        entries.getValue(bundledId("off")).enabled shouldBe false
        entries.getValue(bundledId("on")).trust shouldBe TrustState.NOT_REQUIRED

        registry.setEnabled(bundledId("on"), false)
        registry.setEnabled(bundledId("off"), true)

        val after = registry.current(this).associateBy { it.id }
        after.getValue(bundledId("on")).enabled shouldBe false
        after.getValue(bundledId("off")).enabled shouldBe true
        store.disabledIds.value shouldBe setOf(bundledId("on"))
        store.enabledIds.value shouldBe setOf(bundledId("off"))
    }

    @Test
    fun `duplicate bundled id is ignored`() = runTest {
        val registry = registry()
        registry.registerBundled(bundled("a", title = "First"))
        registry.registerBundled(bundled("a", title = "Second"))

        registry.current(this).map { it.descriptor.name } shouldBe listOf("First")
    }

    @Test
    fun `bundled entries come first, then external by name`() = runTest {
        val registry = registry()
        registry.registerBundled(bundled("z", title = "Zed"))
        val entries = scanned(registry, candidate("pkg.b", label = "Beta"), candidate("pkg.a", label = "alpha"))

        entries.map { it.descriptor.name } shouldBe listOf("Zed", "alpha", "Beta")
    }

    @Test
    fun `external plugin is untrusted until trusted, then needs enabling`() = runTest {
        val registry = registry()
        val entry = scanned(registry, candidate("pkg.a")).single()

        entry.trust shouldBe TrustState.UNTRUSTED
        entry.status shouldBe PluginStatus.Ready
        entry.enabled shouldBe false
        entry.origin.shouldBeInstanceOf<PluginOrigin.External>()

        registry.trust("pkg.a")
        val trusted = registry.current(this).single()
        trusted.trust shouldBe TrustState.TRUSTED
        trusted.isActive shouldBe false

        registry.setEnabled("pkg.a", true)
        registry.current(this).single().isActive shouldBe true
        store.trustedKeys.value shouldBe setOf("pkg.a:sha1")
    }

    @Test
    fun `signature change makes a trusted plugin untrusted again`() = runTest {
        val registry = registry()
        scanned(registry, candidate("pkg.a", sha = "sha1"))
        registry.trust("pkg.a")
        registry.setEnabled("pkg.a", true)
        registry.current(this).single().isActive shouldBe true

        val updated = scanned(registry, candidate("pkg.a", sha = "sha2", versionCode = 2)).single()

        updated.trust shouldBe TrustState.UNTRUSTED
        updated.isActive shouldBe false
        registry.trust("pkg.a")
        store.trustedKeys.value shouldBe setOf("pkg.a:sha2")
    }

    @Test
    fun `revoking trust makes the plugin inactive`() = runTest {
        val registry = registry()
        scanned(registry, candidate("pkg.a"))
        registry.trust("pkg.a")
        registry.setEnabled("pkg.a", true)
        registry.revokeTrust("pkg.a")

        registry.current(this).single().trust shouldBe TrustState.UNTRUSTED
        store.trustedKeys.value.shouldBeEmpty()
    }

    @Test
    fun `unsigned plugin is untrusted with an error`() = runTest {
        val registry = registry()
        val entry = scanned(registry, candidate("pkg.a", sha = null)).single()

        entry.trust shouldBe TrustState.UNTRUSTED
        entry.status shouldBe PluginStatus.Error("unsigned")
        registry.trust("pkg.a")
        store.trustedKeys.value.shouldBeEmpty()
    }

    @Test
    fun `api version outside the supported range is incompatible`() = runTest {
        val registry = registry()
        val entries = scanned(
            registry,
            candidate("pkg.null", apiVersion = null),
            candidate("pkg.zero", apiVersion = 0),
            candidate("pkg.next", apiVersion = PluginContract.API_VERSION + 1),
            candidate("pkg.ok", apiVersion = PluginContract.API_VERSION),
        ).associateBy { it.id }

        entries.getValue("pkg.null").status.shouldBeInstanceOf<PluginStatus.Incompatible>()
        entries.getValue("pkg.zero").status.shouldBeInstanceOf<PluginStatus.Incompatible>()
        entries.getValue("pkg.next").status.shouldBeInstanceOf<PluginStatus.Incompatible>()
        entries.getValue("pkg.ok").status shouldBe PluginStatus.Ready
    }

    @Test
    fun `service that is not exported is incompatible`() = runTest {
        val registry = registry()
        val entry = scanned(registry, candidate("pkg.a", exported = false)).single()

        entry.status.shouldBeInstanceOf<PluginStatus.Incompatible>()
    }

    @Test
    fun `crashed plugin is an error until it is removed`() = runTest {
        val registry = registry()
        scanned(registry, candidate("pkg.a"))
        registry.markCrashed("pkg.a")

        registry.current(this).single().status shouldBe PluginStatus.Error("crashed")

        scanned(registry)
        scanned(registry, candidate("pkg.a")).single().status shouldBe PluginStatus.Ready
    }

    @Test
    fun `scans emit added, updated and removed and removal keeps preferences`() = runTest {
        val registry = registry()
        val changes = mutableListOf<PluginChange>()
        backgroundScope.launch { registry.changes.toList(changes) }
        runCurrent()

        scanned(registry, candidate("pkg.a"))
        registry.trust("pkg.a")
        registry.setEnabled("pkg.a", true)
        scanned(registry, candidate("pkg.a", versionCode = 2))
        scanned(registry, candidate("pkg.a", versionCode = 2))
        val afterRemoval = scanned(registry)
        runCurrent()

        changes shouldBe listOf(
            PluginChange.Added("pkg.a"),
            PluginChange.Updated("pkg.a"),
            PluginChange.Removed("pkg.a"),
        )
        afterRemoval.shouldBeEmpty()
        store.trustedKeys.value shouldContain "pkg.a:sha1"
        store.enabledIds.value shouldContain "pkg.a"
    }

    @Test
    fun `isActive needs enabled, not untrusted and ready`() {
        for (enabled in listOf(true, false)) {
            for (trust in TrustState.entries) {
                for (status in listOf(PluginStatus.Ready, PluginStatus.Incompatible("x"), PluginStatus.Error("x"))) {
                    val entry = PluginEntry(descriptor("a"), PluginOrigin.Bundled, enabled, trust, status)
                    entry.isActive shouldBe (enabled && trust != TrustState.UNTRUSTED && status == PluginStatus.Ready)
                }
            }
        }
    }

    @Test
    fun `trusted ready external plugin shadows bundled plugin with matching id`() = runTest {
        val registry = registry()
        val id = bundledId("myanimelist")
        registry.registerBundled(bundled("myanimelist", enabledByDefault = true))
        store.trust(id, "sha1")

        val entries = scanned(registry, candidate(id, sha = "sha1"))

        entries.size shouldBe 1
        (entries.single().origin is PluginOrigin.External) shouldBe true
        registry.isBundledActive(id) shouldBe false
    }

    @Test
    fun `untrusted or crashed external plugin does not shadow bundled plugin`() = runTest {
        val registry = registry()
        val id = bundledId("myanimelist")
        registry.registerBundled(bundled("myanimelist", enabledByDefault = true))

        val untrustedEntries = scanned(registry, candidate(id, sha = "sha1"))
        untrustedEntries.count { it.origin is PluginOrigin.Bundled } shouldBe 1
        registry.isBundledActive(id) shouldBe true

        store.trust(id, "sha1")
        registry.markCrashed(id)
        val crashedEntries = registry.current(this)
        crashedEntries.count { it.origin is PluginOrigin.Bundled } shouldBe 1
        registry.isBundledActive(id) shouldBe true
    }
}

internal class FakeScanner : PluginPackageScanner {
    var result: List<ExternalCandidate> = emptyList()

    override fun scan(): List<ExternalCandidate> = result
}

internal class FakeStateStore : PluginStateStore {
    override val enabledIds = MutableStateFlow<Set<String>>(emptySet())
    override val disabledIds = MutableStateFlow<Set<String>>(emptySet())
    override val trustedKeys = MutableStateFlow<Set<String>>(emptySet())

    override fun setEnabled(id: String, enabled: Boolean) {
        if (enabled) {
            enabledIds.value += id
            disabledIds.value -= id
        } else {
            disabledIds.value += id
            enabledIds.value -= id
        }
    }

    override fun trust(packageName: String, signatureSha256: String) {
        trustedKeys.value = trustedKeys.value.filterNot { it.startsWith("$packageName:") }.toSet() +
            "$packageName:$signatureSha256"
    }

    override fun revokeTrust(packageName: String) {
        trustedKeys.value = trustedKeys.value.filterNot { it.startsWith("$packageName:") }.toSet()
    }
}

internal fun bundledId(name: String) = "rie_zel.komakit.bundled.$name"

internal fun descriptor(
    id: String,
    name: String = id,
    capabilities: Set<Capability> = emptySet(),
    contentTypes: Set<ContentType> = setOf(ContentType.MANGA, ContentType.WEBTOON),
    enabledByDefault: Boolean = false,
) = PluginDescriptor(
    id = id,
    name = name,
    capabilities = capabilities,
    contentTypes = contentTypes,
    enabledByDefault = enabledByDefault,
)

internal fun bundled(name: String, enabledByDefault: Boolean = false, title: String = name): BundledPlugin {
    val descriptor = descriptor(bundledId(name), title, enabledByDefault = enabledByDefault)
    return BundledPlugin(descriptor) { StaticPlugin(descriptor, PluginCapabilities()) }
}

internal class StaticPlugin(
    override val descriptor: PluginDescriptor,
    override val capabilities: PluginCapabilities,
) : KomaKitPlugin

internal fun candidate(
    packageName: String,
    label: String = packageName,
    sha: String? = "sha1",
    apiVersion: Int? = PluginContract.API_VERSION,
    exported: Boolean = true,
    versionCode: Long = 1,
    capabilities: Set<Capability> = setOf(Capability.READER_OVERLAY),
) = ExternalCandidate(
    packageName = packageName,
    serviceClass = "$packageName.Service",
    label = label,
    versionCode = versionCode,
    signatureSha256 = sha,
    apiVersion = apiVersion,
    capabilities = capabilities,
    contentTypes = setOf(ContentType.MANGA, ContentType.WEBTOON),
    description = "",
    exported = exported,
)
