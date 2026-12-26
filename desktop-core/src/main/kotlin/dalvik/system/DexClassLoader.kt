@file:Suppress("unused", "UNUSED_PARAMETER")

package dalvik.system

/**
 * Only has to exist: the JVM verifier loads it to check extension classes that mention it, and a missing one fails the
 * whole class, while the code that would load a dex file with it runs on Android only.
 */
class DexClassLoader(
    dexPath: String,
    optimizedDirectory: String?,
    librarySearchPath: String?,
    parent: ClassLoader?,
) : ClassLoader(parent)
