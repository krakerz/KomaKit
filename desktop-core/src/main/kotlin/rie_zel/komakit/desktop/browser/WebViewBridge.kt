package rie_zel.komakit.desktop.browser

import android.webkit.JavascriptInterface
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import java.lang.reflect.InvocationTargetException
import java.lang.reflect.Method
import java.security.SecureRandom

/** The JavaScript side of one object an extension gave its page. */
data class PageInterface(val name: String, val methods: Set<String>)

/** Unknown to the page's server and different for every page. */
internal fun newBridgePath(): String {
    val bytes = ByteArray(8).also(SecureRandom()::nextBytes)
    return "/__kk_" + bytes.joinToString("") { "%02x".format(it) }
}

/**
 * Defines [interfaces] in every new document. A call is a synchronous request to [path], which never leaves the
 * browser. The built-ins are taken before the page's own scripts can replace them.
 */
internal fun bridgeScript(interfaces: List<PageInterface>, path: String): String {
    val objects = interfaces.joinToString(",", "[", "]") { item ->
        JsonArray(listOf(JsonPrimitive(item.name), JsonArray(item.methods.map(::JsonPrimitive)))).toString()
    }
    return """
        (() => {
          const X = XMLHttpRequest, apply = Reflect.apply, write = JSON.stringify, read = JSON.parse, E = Error;
          const open = X.prototype.open, send = X.prototype.send;
          const text = Object.getOwnPropertyDescriptor(X.prototype, 'responseText').get;
          const web = location.protocol === 'http:' || location.protocol === 'https:';
          const url = (web ? location.origin : 'https://kk-bridge.invalid') + '$path';
          const call = (o, m, list) => {
            const a = [];
            for (let i = 0; i < list.length; i++) {
              const type = typeof list[i];
              a[i] = type === 'string' || type === 'number' || type === 'boolean' ? list[i] : null;
            }
            let answer;
            try {
              const x = new X();
              apply(open, x, ['POST', url, false]);
              apply(send, x, [write({ o, m, a })]);
              answer = read(apply(text, x, []));
            } catch (_) {
              answer = { e: 1 };
            }
            if (answer.e) throw new E('Java exception was raised during method invocation');
            return answer.v;
          };
          for (const [name, methods] of $objects) {
            const target = {};
            for (const method of methods) target[method] = function () { return call(name, method, arguments); };
            window[name] = target;
          }
        })();
    """.trimIndent()
}

/** The methods of [target] a page may call. */
internal fun interfaceMethods(target: Any): List<Method> =
    target.javaClass.methods.filter { it.isAnnotationPresent(JavascriptInterface::class.java) }

/** Calls an annotated method the way Android does. Null for a `void` method, which gives `undefined`. */
internal fun invokeInterface(target: Any, name: String, args: JsonArray): JsonElement? {
    val method = interfaceMethods(target).firstOrNull { it.name == name && it.parameterCount == args.size }
        ?: throw NoSuchMethodException("$name with ${args.size} arguments")
    // An obfuscated class is often not public.
    method.isAccessible = true
    val values = method.parameterTypes.mapIndexed { index, type -> argument(args[index], type) }
    val result = try {
        method.invoke(target, *values.toTypedArray())
    } catch (e: InvocationTargetException) {
        throw e.targetException
    }
    return when {
        method.returnType == Void.TYPE -> null
        result is String -> JsonPrimitive(result)
        result is Char -> JsonPrimitive(result.code)
        result is Boolean -> JsonPrimitive(result)
        result is Number && result.toDouble().isFinite() -> JsonPrimitive(result)
        else -> JsonNull
    }
}

private fun argument(value: JsonElement, type: Class<*>): Any? {
    val primitive = (value as? JsonPrimitive)?.takeIf { it !is JsonNull }
    val number = primitive?.takeIf { !it.isString }?.doubleOrNull ?: 0.0
    return when (type) {
        String::class.java, CharSequence::class.java -> primitive?.content
        Boolean::class.javaPrimitiveType -> primitive?.takeIf { !it.isString }?.booleanOrNull ?: false
        Int::class.javaPrimitiveType -> number.toInt()
        Long::class.javaPrimitiveType -> number.toLong()
        Double::class.javaPrimitiveType -> number
        Float::class.javaPrimitiveType -> number.toFloat()
        Short::class.javaPrimitiveType -> number.toInt().toShort()
        Byte::class.javaPrimitiveType -> number.toInt().toByte()
        Char::class.javaPrimitiveType -> number.toInt().toChar()
        else -> null
    }
}
