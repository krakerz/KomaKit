package rie_zel.komakit.desktop.compat

fun compatUnsupported(className: String, method: String): Nothing =
    throw UnsupportedOperationException("Android compat: $className.$method is not supported on desktop")
