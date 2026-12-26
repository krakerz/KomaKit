package android.content

/** Never thrown here; extensions name it where they catch a failed `startActivity`. */
open class ActivityNotFoundException : RuntimeException {
    constructor() : super()
    constructor(name: String?) : super(name)
}
