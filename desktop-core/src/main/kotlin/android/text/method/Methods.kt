@file:Suppress("unused")

package android.text.method

interface TransformationMethod

open class PasswordTransformationMethod : TransformationMethod {
    companion object {
        private val instance = PasswordTransformationMethod()

        @JvmStatic
        fun getInstance(): PasswordTransformationMethod = instance
    }
}

interface MovementMethod

open class LinkMovementMethod : MovementMethod {
    companion object {
        private val instance = LinkMovementMethod()

        @JvmStatic
        fun getInstance(): MovementMethod = instance
    }
}
