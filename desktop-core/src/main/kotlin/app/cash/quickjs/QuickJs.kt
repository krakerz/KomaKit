package app.cash.quickjs

import com.dokar.quickjs.QuickJsInterruptedException
import com.dokar.quickjs.binding.FunctionBinding
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import java.io.Closeable
import java.lang.ref.Cleaner
import java.lang.reflect.InvocationTargetException
import java.lang.reflect.Method
import java.lang.reflect.Proxy
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import com.dokar.quickjs.QuickJs as Engine
import com.dokar.quickjs.QuickJsException as EngineException

/**
 * The API of the Android library `app.cash.quickjs` 0.9.2 on top of quickjs-kt.
 *
 * Scripts come from websites. Two rules keep one from taking the JVM down, because quickjs-kt converts results in
 * native code without a depth check: every call runs on a [JsThread] whose stack is far larger than the JavaScript
 * stack limit, and [PRELUDE] flattens a script's result before native code sees it.
 */
class QuickJs private constructor(private val engine: Engine, private val host: Host) : Closeable {
    private val lock = ReentrantLock()
    private val cleanable = CLEANER.register(this, CloseEngine(engine))

    /** Evaluates [script] in the global scope; `const`, `let` and `class` stay visible to later calls. */
    @JvmOverloads
    fun evaluate(script: String, fileName: String = "?"): Any? =
        run { toJava(unflatten(engine.evaluate<Any?>(script + EPILOGUE, fileName, false))) }

    fun compile(sourceCode: String, fileName: String): ByteArray =
        run { engine.compile(sourceCode + EPILOGUE, fileName, false) }

    fun execute(bytecode: ByteArray): Any? = run { toJava(unflatten(engine.evaluate<Any?>(bytecode))) }

    /** Exposes the methods of the interface [type] on [instance] to JavaScript as the global [name]. */
    fun <T : Any> set(name: String, type: Class<T>, instance: T) {
        val methods = methodsOf(type, "bound")
        require(type.isInstance(instance)) { "${instance.javaClass} is not an instance of $type" }
        methods.forEach { method -> (method.parameterTypes + method.returnType).forEach(::checkSupported) }
        val id = host.add(instance, methods)
        val specs = methods.joinToString(",", "[", "]") {
            "[${literal(it.name)},${it.parameterCount},${it.isVarArgs}]"
        }
        val added = evaluate("__quickjs.bind(${literal(name)},$id,$specs)")
        require(added == true) { "A global object called $name already exists" }
    }

    /** Returns an implementation of the interface [type] that calls the global JavaScript object [name]. */
    fun <T : Any> get(name: String, type: Class<T>): T {
        val methods = methodsOf(type, "proxied")
        methods.forEach { method -> (method.parameterTypes + method.returnType).forEach(::checkSupported) }
        val names = methods.joinToString(",", "[", "]") { literal(it.name) }
        val problem = evaluate("__quickjs.check(${literal(name)},$names)") as String?
        require(problem == null || !problem.startsWith("!")) { problem!!.drop(1) }
        if (problem != null) throw QuickJsException(problem)
        val proxy = Proxy.newProxyInstance(type.classLoader, arrayOf(type)) { self, method, args ->
            when {
                method.declaringClass != Any::class.java -> call(name, method, args.orEmpty())
                method.name == "equals" -> self === args[0]
                method.name == "hashCode" -> System.identityHashCode(self)
                else -> "QuickJsProxy{name=$name, type=${type.name}}"
            }
        }
        return type.cast(proxy)
    }

    override fun close() {
        check(!lock.isHeldByCurrentThread) { "Cannot close QuickJs from a method that a script is calling" }
        lock.withLock { cleanable.clean() }
    }

    private fun call(name: String, method: Method, args: Array<out Any?>): Any? {
        val flatArgs = if (method.isVarArgs) args.dropLast(1) + elements(args.last()) else args.toList()
        val source = "__quickjs.call(${literal(name)},${literal(method.name)},${literal(flatArgs)})"
        return run {
            val result = unflatten(engine.evaluate<Any?>(source + EPILOGUE, "?", false)) as Array<*>
            fromJs(result[0], method.returnType.kotlin.javaObjectType)
        }
    }

    /** Runs [block] on a [JsThread], or in place when a bound method calls back into JavaScript. */
    private fun <T> run(block: suspend () -> T): T {
        check(!engine.isClosed) { "QuickJs instance is closed" }
        val outcome = if (Thread.currentThread() is JsThread) attempt(block) else onJsThread { attempt(block) }
        return outcome.getOrElse { throw translate(it) }
    }

    private fun <T> attempt(block: suspend () -> T): Result<T> =
        lock.withLock { runCatching { runBlocking { block() } } }

    private fun <T> onJsThread(block: () -> Result<T>): Result<T> {
        var result: Result<T>? = null
        val thread = JsThread { result = block() }.apply { start() }
        var interrupted = false
        while (thread.isAlive) {
            try {
                thread.join()
            } catch (_: InterruptedException) {
                interrupted = true
                engine.interruptEvaluation()
            }
        }
        if (interrupted) Thread.currentThread().interrupt()
        return checkNotNull(result) { "The JavaScript thread died" }
    }

    /** Turns an engine failure into what the Android library throws. Called on the caller's thread. */
    private fun translate(failure: Throwable): Throwable {
        if (failure !is EngineException) return failure
        val stack = failure.stack.orEmpty()
        val text = failure.message.orEmpty().removeSuffix(stack).trimEnd()
        val javaFailure = host.takeFailure()
        return when {
            failure is QuickJsInterruptedException -> QuickJsException("Script stopped: it ran too long", stack)
            javaFailure != null && JAVA_EXCEPTION in text ->
                javaFailure.also { QuickJsException.addJavaScriptStack(it, stack) }
            stack.isEmpty() -> QuickJsException(text)
            else -> QuickJsException(text.replaceFirst(ERROR_NAME, ""), stack)
        }
    }

    /** Java objects bound with [set]. Holds no [QuickJs], so that a forgotten one can be collected and closed. */
    private class Host : FunctionBinding<Any?> {
        private class Bound(val instance: Any, val methods: List<Method>)

        private val bound = mutableListOf<Bound>()
        private var failure: Throwable? = null

        fun add(instance: Any, methods: List<Method>): Int {
            bound += Bound(instance, methods.onEach { it.isAccessible = true })
            return bound.lastIndex
        }

        fun takeFailure(): Throwable? = failure.also { failure = null }

        /** `[object id, method index, flattened arguments]` -> `[ok, flattened [result]]`. */
        override fun invoke(args: Array<Any?>): Any? = try {
            val target = bound[(args[0] as Long).toInt()]
            val method = target.methods[(args[1] as Long).toInt()]
            val values = (unflatten(args[2]) as Array<*>).toList()
            val types = method.parameterTypes
            val fixed = if (method.isVarArgs) types.size - 1 else types.size
            val converted = MutableList(fixed) { fromJs(values[it], types[it]) }
            if (method.isVarArgs) converted += fromJs(values.drop(fixed).toTypedArray(), types.last())
            val result = method.invoke(target.instance, *converted.toTypedArray())
            if (method.returnType == Void.TYPE) listOf(true) else listOf(true, literal(result))
        } catch (e: InvocationTargetException) {
            failure = e.targetException
            listOf(false)
        } catch (e: Exception) {
            failure = e
            listOf(false)
        }
    }

    private class JsThread(block: Runnable) : Thread(null, block, "quickjs", THREAD_STACK_BYTES) {
        init {
            isDaemon = true
        }
    }

    private class CloseEngine(private val engine: Engine) : Runnable {
        override fun run() = engine.close()
    }

    companion object {
        private const val JS_STACK_BYTES = 8L shl 20
        private const val THREAD_STACK_BYTES = 64L shl 20
        private const val MEMORY_LIMIT_BYTES = 512L shl 20
        private const val TIMEOUT_MILLIS = 60_000L
        private const val JAVA_EXCEPTION = "Java Exception"
        private val ERROR_NAME = Regex("""^[\w$]+: """)
        private val CLEANER = Cleaner.create()

        /** Runs after the script without changing its result: `var` has no completion value. */
        private const val EPILOGUE = "\n;var __quickjs = __quickjs.arm();"

        /**
         * `arm` hooks the one moment between a script's end and the native conversion of its result: the engine
         * resolves a promise with `{ value: result }`, which looks up `then`. The hook removes itself.
         * Flattened arrays: `0, length` opens an array, `1, x` is a plain value, `2, text` is anything else.
         */
        private val PRELUDE = """
            (function (host) {
              const G = globalThis, P = Object.prototype, define = Object.defineProperty, own = Reflect.has,
                isArray = Array.isArray, text = String, apply = Reflect.apply, Fail = InternalError, Range = RangeError;
              function flatten(array) {
                const out = []; let n = 0;
                (function walk(a, depth) {
                  const length = a.length;
                  if (depth > 200 || n + length > 2000000) throw new Range('Array is too large for Java');
                  out[n++] = 0; out[n++] = length;
                  for (let i = 0; i < length; i++) {
                    const x = a[i], t = typeof x;
                    if (x === null || t === 'undefined') { out[n++] = 1; out[n++] = null; }
                    else if (t === 'string' || t === 'number' || t === 'boolean') { out[n++] = 1; out[n++] = x; }
                    else if (isArray(x)) walk(x, depth + 1);
                    else { out[n++] = 2; out[n++] = text(x); }
                  }
                })(array, 0);
                return out;
              }
              function result(v) {
                const t = typeof v;
                if (v === null || t === 'string' || t === 'number' || t === 'boolean') return v;
                return isArray(v) ? flatten(v) : undefined;
              }
              const api = {
                arm() {
                  define(P, 'then', { configurable: true, get() {
                    delete P.then;
                    const v = this.value;
                    this.value = undefined;
                    this.value = result(v);
                  } });
                  return api;
                },
                bind(name, id, methods) {
                  if (own(G, name)) return false;
                  const object = {};
                  for (const [method, count, varargs] of methods) {
                    const index = methods.findIndex(m => m[0] === method);
                    object[method] = function (...args) {
                      if (varargs ? args.length < count - 1 : args.length !== count) {
                        throw new Range('Wrong number of arguments');
                      }
                      const answer = host(id, index, flatten(args));
                      if (!answer[0]) throw new Fail('$JAVA_EXCEPTION');
                      return answer.length > 1 ? (0, eval)('(' + answer[1] + ')') : undefined;
                    };
                  }
                  G[name] = object;
                  return true;
                },
                check(name, methods) {
                  const object = G[name];
                  if (object === undefined) return '!A global JavaScript object called ' + name + ' was not found';
                  if (object === null || typeof object !== 'object' && typeof object !== 'function') {
                    return '!JavaScript global called ' + name + ' is not an object';
                  }
                  for (const m of methods) {
                    if (object[m] === undefined) return 'JavaScript global ' + name + ' has no method called ' + m;
                    if (typeof object[m] !== 'function') {
                      return 'JavaScript property ' + name + '.' + m + ' not callable';
                    }
                  }
                  return null;
                },
                call(name, method, args) { return [apply(G[name][method], G[name], args)]; },
              };
              delete G.__quickjs_host;
              define(G, '__quickjs', { value: api, writable: true });
            })(__quickjs_host);
        """.trimIndent()

        @JvmStatic
        fun create(): QuickJs {
            val engine = Engine.create(Dispatchers.Unconfined)
            val host = Host()
            engine.maxStackSize = JS_STACK_BYTES
            engine.memoryLimit = MEMORY_LIMIT_BYTES
            engine.evaluationTimeoutMillis = TIMEOUT_MILLIS
            engine.defineBinding("__quickjs_host", host)
            return QuickJs(engine, host).also { js -> js.run { engine.evaluate<Any?>(PRELUDE, "quickjs", false) } }
        }

        private fun methodsOf(type: Class<*>, verb: String): List<Method> {
            if (!type.isInterface) {
                throw UnsupportedOperationException("Only interfaces can be $verb. Received: $type")
            }
            if (type.interfaces.isNotEmpty()) {
                throw UnsupportedOperationException("$type must not extend other interfaces")
            }
            val methods = type.methods.toList()
            methods.groupBy { it.name }.values.firstOrNull { it.size > 1 }?.let {
                throw UnsupportedOperationException("${it[0].name} is overloaded in $type")
            }
            return methods
        }

        private val SCALARS = setOf<Class<*>>(
            Void.TYPE,
            Any::class.java,
            String::class.java,
            Int::class.javaPrimitiveType!!,
            Int::class.javaObjectType,
            Double::class.javaPrimitiveType!!,
            Double::class.javaObjectType,
            Boolean::class.javaPrimitiveType!!,
            Boolean::class.javaObjectType,
        )

        private fun checkSupported(type: Class<*>) {
            var element = type
            while (element.isArray) element = element.componentType
            require(element in SCALARS) { "Unsupported Java type ${type.name}" }
        }

        /** A JavaScript value without a Java counterpart; [text] is its string form. */
        private class Unsupported(val text: String)

        /** Rebuilds nested arrays from the engine's flat list; other values pass through. */
        private fun unflatten(value: Any?): Any? {
            if (value !is List<*>) return value
            var next = 0
            fun read(): Any? = when (value[next++]) {
                0L -> arrayOfNulls<Any?>((value[next++] as Number).toInt()).also { array ->
                    for (i in array.indices) array[i] = read()
                }
                1L -> value[next++]
                else -> Unsupported(value[next++] as String)
            }
            return read()
        }

        /** The Android library's conversion without a target type. */
        private fun toJava(value: Any?): Any? = when (value) {
            is Long -> value.toInt()
            is Array<*> -> Array(value.size) { toJava(value[it]) }
            is Unsupported -> throw QuickJsException("Cannot marshal value ${value.text} to Java")
            else -> value
        }

        /** Converts to the type of a parameter or result; the boxed types convert loosely, as JavaScript does. */
        private fun fromJs(value: Any?, type: Class<*>): Any? = when {
            type == Any::class.java -> toJava(value)
            type == Void.TYPE || type == Void::class.java -> null
            type.isPrimitive -> when {
                type == Int::class.javaPrimitiveType && value is Long -> value.toInt()
                type == Double::class.javaPrimitiveType && value is Number -> value.toDouble()
                type == Boolean::class.javaPrimitiveType && value is Boolean -> value
                else -> cannotConvert(value, type)
            }
            value == null -> null
            type.isArray -> {
                val items = value as? Array<*> ?: cannotConvert(value, type)
                val array = java.lang.reflect.Array.newInstance(type.componentType, items.size)
                items.forEachIndexed { i, item ->
                    java.lang.reflect.Array.set(array, i, fromJs(item, type.componentType))
                }
                array
            }
            type == String::class.java -> value as? String ?: cannotConvert(value, type)
            type == Boolean::class.javaObjectType -> when (value) {
                is Boolean -> value
                is Number -> value.toDouble().let { it != 0.0 && !it.isNaN() }
                is String -> value.isNotEmpty()
                else -> true
            }
            type == Double::class.javaObjectType -> toNumber(value)
            else -> toNumber(value).let { if (it.isFinite()) it.toLong().toInt() else 0 }
        }

        private fun toNumber(value: Any): Double = when (value) {
            is Number -> value.toDouble()
            is Boolean -> if (value) 1.0 else 0.0
            is String -> if (value.isBlank()) 0.0 else value.trim().toDoubleOrNull() ?: Double.NaN
            else -> Double.NaN
        }

        private fun cannotConvert(value: Any?, type: Class<*>): Nothing {
            val shown = if (value is Unsupported) {
                value.text
            } else if (value is Array<*>) {
                "array"
            } else {
                value
            }
            throw IllegalArgumentException("Cannot convert value $shown to ${type.simpleName}")
        }

        private fun elements(array: Any?): List<Any?> =
            if (array == null) {
                emptyList()
            } else {
                List(java.lang.reflect.Array.getLength(array)) { java.lang.reflect.Array.get(array, it) }
            }

        /** JavaScript source text of a Java value. */
        private fun literal(value: Any?): String = when (value) {
            null -> "null"
            is Double -> when {
                value.isNaN() -> "NaN"
                value.isInfinite() -> if (value > 0) "Infinity" else "-Infinity"
                else -> value.toString()
            }
            is Int, is Boolean -> value.toString()
            is List<*> -> value.joinToString(",", "[", "]", transform = ::literal)
            is String -> buildString {
                append('"')
                for (c in value) {
                    if (c in ' '..'~' && c != '"' && c != '\\') append(c) else append("\\u%04x".format(c.code))
                }
                append('"')
            }
            else -> {
                require(value.javaClass.isArray) { "Unsupported Java type ${value.javaClass.name}" }
                literal(elements(value))
            }
        }
    }
}
