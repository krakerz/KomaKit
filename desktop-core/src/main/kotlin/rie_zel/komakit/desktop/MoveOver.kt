package rie_zel.komakit.desktop

import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption

/** Puts this file in the place of [target] in one step. On Windows `renameTo` fails when [target] exists. */
internal fun File.moveOver(target: File) {
    Files.move(toPath(), target.toPath(), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE)
}
