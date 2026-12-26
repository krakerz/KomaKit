package rie_zel.komakit.desktop.apk

import org.objectweb.asm.ClassReader
import org.objectweb.asm.ClassWriter
import org.objectweb.asm.Opcodes
import org.objectweb.asm.Type
import org.objectweb.asm.tree.AbstractInsnNode
import org.objectweb.asm.tree.ClassNode
import org.objectweb.asm.tree.InsnList
import org.objectweb.asm.tree.InsnNode
import org.objectweb.asm.tree.MethodInsnNode
import org.objectweb.asm.tree.MethodNode
import org.objectweb.asm.tree.TypeInsnNode
import org.objectweb.asm.tree.VarInsnNode
import org.objectweb.asm.tree.analysis.Analyzer
import org.objectweb.asm.tree.analysis.AnalyzerException
import org.objectweb.asm.tree.analysis.SourceInterpreter
import org.objectweb.asm.tree.analysis.SourceValue
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream

/**
 * Repairs Dalvik->JVM constructor/NEW mismatches, marks calls into interfaces, and recomputes `StackMapTable` frames
 * using a classpath-aware `ClassWriter.COMPUTE_FRAMES` so converted extension JARs pass
 * strict HotSpot verification without `-Xverify:none`.
 */
internal object R8ConstructorRepair {
    fun repairJar(inputJar: File, outputJar: File, forwardInits: Set<ForwardInit> = emptySet()) {
        val classes = LinkedHashMap<String, ClassNode>()
        val otherEntries = ArrayList<Pair<String, ByteArray>>()

        ZipFile(inputJar).use { zip ->
            val entries = zip.entries()
            while (entries.hasMoreElements()) {
                val entry = entries.nextElement()
                val bytes = zip.getInputStream(entry).use { it.readBytes() }
                if (entry.name.endsWith(".class") && bytes.size >= 8) {
                    val cn = ClassNode()
                    runCatching {
                        ClassReader(bytes).accept(cn, ClassReader.SKIP_FRAMES)
                        classes[cn.name] = cn
                    }.onFailure {
                        otherEntries.add(entry.name to bytes)
                    }
                } else {
                    otherEntries.add(entry.name to bytes)
                }
            }
        }

        val neededInits = LinkedHashSet(forwardInits)
        for (cn in classes.values) {
            for (mn in cn.methods) {
                repairMethod(cn, mn, classes, neededInits)
            }
        }

        val queue = ArrayDeque(neededInits)
        val processed = HashSet<ForwardInit>()
        while (queue.isNotEmpty()) {
            val req = queue.removeFirst()
            if (!processed.add(req)) continue
            val cn = classes[req.target] ?: continue
            if ((cn.access and Opcodes.ACC_INTERFACE) != 0) continue
            val actualSuper = cn.superName ?: req.superOwner
            if (actualSuper != req.superOwner && actualSuper in classes) {
                val superHasInit = classes[actualSuper]?.methods?.any { it.name == "<init>" && it.desc == req.desc } == true
                if (!superHasInit) {
                    queue.add(ForwardInit(actualSuper, req.superOwner, req.desc))
                }
            }
            val exists = cn.methods.any { it.name == "<init>" && it.desc == req.desc }
            if (!exists) {
                val init = MethodNode(Opcodes.ACC_PUBLIC, "<init>", req.desc, null, null)
                val il = InsnList()
                il.add(VarInsnNode(Opcodes.ALOAD, 0))
                var slot = 1
                for (arg in Type.getArgumentTypes(req.desc)) {
                    il.add(VarInsnNode(arg.getOpcode(Opcodes.ILOAD), slot))
                    slot += arg.size
                }
                il.add(MethodInsnNode(Opcodes.INVOKESPECIAL, actualSuper, "<init>", req.desc, false))
                il.add(InsnNode(Opcodes.RETURN))
                init.instructions = il
                init.maxStack = slot
                init.maxLocals = slot
                cn.methods.add(init)
            }
        }

        val hostLoader = R8ConstructorRepair::class.java.classLoader
        markInterfaceCalls(classes, hostLoader)
        ZipOutputStream(outputJar.outputStream().buffered()).use { zos ->
            for ((name, cn) in classes) {
                // Ensure classfile version supports StackMapTable (Java 7 / V1_7 = 51 minimum).
                if (cn.version < Opcodes.V1_7) {
                    cn.version = Opcodes.V1_7
                }
                val bytes = try {
                    val cw = HierarchyClassWriter(classes, hostLoader, ClassWriter.COMPUTE_FRAMES)
                    cn.accept(cw)
                    cw.toByteArray()
                } catch (e: Throwable) {
                    System.err.println("DexRepair: COMPUTE_FRAMES fallback for $name: ${e.message}")
                    val cw = ClassWriter(ClassWriter.COMPUTE_MAXS)
                    cn.accept(cw)
                    cw.toByteArray()
                }
                zos.putNextEntry(ZipEntry("$name.class"))
                zos.write(bytes)
                zos.closeEntry()
            }
            for ((name, bytes) in otherEntries) {
                zos.putNextEntry(ZipEntry(name))
                zos.write(bytes)
                zos.closeEntry()
            }
        }
    }

    /**
     * DEX doesn't say whether a static or super call goes to an interface, so dex2jar writes all of them as calls to a
     * class. The JVM refuses that when the call runs, not when it verifies the class.
     */
    private fun markInterfaceCalls(classes: Map<String, ClassNode>, hostLoader: ClassLoader) {
        val known = HashMap<String, Boolean>()
        fun isInterface(name: String) = known.getOrPut(name) {
            classes[name]?.let { (it.access and Opcodes.ACC_INTERFACE) != 0 }
                ?: runCatching { Class.forName(name.replace('/', '.'), false, hostLoader).isInterface }.getOrDefault(false)
        }
        val calls = classes.values.asSequence().flatMap { it.methods }.flatMap { it.instructions }.filterIsInstance<MethodInsnNode>()
        for (call in calls) {
            if (call.opcode == Opcodes.INVOKESTATIC || call.opcode == Opcodes.INVOKESPECIAL) call.itf = isInterface(call.owner)
        }
    }

    /**
     * `Ancestor.<init>(...)` on `this`, where HotSpot only accepts the direct superclass (JVMS §4.10.2.4). Also on a new
     * object, should [InitOwnerFixingReader] have missed it.
     */
    private fun repairMethod(
        owner: ClassNode,
        mn: MethodNode,
        classes: Map<String, ClassNode>,
        neededInits: MutableSet<ForwardInit>,
    ) {
        for ((call, target) in initTargets(owner, mn)) {
            if (target != call.owner && isSubclassOf(target, call.owner, classes)) {
                neededInits.add(ForwardInit(target, call.owner, call.desc))
                call.owner = target
            }
        }
    }

    /** Every `<init>` call with the class it has to name: the type of the NEW, or the direct superclass for `this`. */
    private fun initTargets(owner: ClassNode, mn: MethodNode): List<Pair<MethodInsnNode, String>> {
        val calls = mn.instructions.filterIsInstance<MethodInsnNode>()
            .filter { it.opcode == Opcodes.INVOKESPECIAL && it.name == "<init>" }
        if (calls.isEmpty()) return emptyList()

        val frames = try {
            Analyzer(OriginInterpreter).analyzeAndComputeMaxs(owner.name, mn)
        } catch (e: AnalyzerException) {
            System.err.println("DexRepair: no data flow for ${owner.name}.${mn.name}${mn.desc}: ${e.message}")
            return emptyList()
        }
        return calls.mapNotNull { call ->
            // Null for unreachable code.
            val frame = frames[mn.instructions.indexOf(call)] ?: return@mapNotNull null
            val receiver = frame.getStack(frame.stackSize - 1 - Type.getArgumentCount(call.desc))
            val target = receiver.insns.map { origin ->
                when {
                    origin === OriginInterpreter.THIS -> owner.superName.takeIf { call.owner != owner.name }
                    origin is TypeInsnNode && origin.opcode == Opcodes.NEW -> origin.desc
                    else -> null
                }
            }.distinct().singleOrNull()
            target?.let { call to it }
        }
    }

    /** Tracks each value back to the instruction that created it, through locals and stack copies. */
    private object OriginInterpreter : SourceInterpreter(Opcodes.ASM9) {
        val THIS = InsnNode(Opcodes.NOP)

        override fun newParameterValue(isInstanceMethod: Boolean, local: Int, type: Type): SourceValue =
            if (isInstanceMethod && local == 0) SourceValue(1, THIS) else super.newParameterValue(isInstanceMethod, local, type)

        override fun copyOperation(insn: AbstractInsnNode, value: SourceValue): SourceValue = value
    }

    private fun isSubclassOf(
        sub: String,
        sup: String,
        classes: Map<String, ClassNode>,
    ): Boolean {
        if (sup == "java/lang/Object") return sub != "java/lang/Object"
        var cur: String? = classes[sub]?.superName
        var depth = 0
        while (cur != null && depth++ < 64) {
            if (cur == sup) return true
            cur = classes[cur]?.superName
        }
        return false
    }

    private class HierarchyClassWriter(
        private val classes: Map<String, ClassNode>,
        private val hostLoader: ClassLoader,
        flags: Int,
    ) : ClassWriter(flags) {
        override fun getCommonSuperClass(type1: String, type2: String): String {
            if (type1 == type2) return type1
            if (type1 == OBJECT || type2 == OBJECT) return OBJECT

            val chain1 = superChain(type1)
            val chain2 = superChain(type2)
            for (c in chain1) {
                if (c in chain2) return c
            }

            // If both are interfaces or unrelated in local metadata, fall back to Object.
            return try {
                val c1 = Class.forName(type1.replace('/', '.'), false, hostLoader)
                val c2 = Class.forName(type2.replace('/', '.'), false, hostLoader)
                when {
                    c1.isAssignableFrom(c2) -> type1
                    c2.isAssignableFrom(c1) -> type2
                    c1.isInterface || c2.isInterface -> OBJECT
                    else -> {
                        var cur: Class<*>? = c1.superclass
                        while (cur != null && !cur.isAssignableFrom(c2)) {
                            cur = cur.superclass
                        }
                        cur?.name?.replace('.', '/') ?: OBJECT
                    }
                }
            } catch (_: Throwable) {
                OBJECT
            }
        }

        private fun superChain(internalName: String): LinkedHashSet<String> {
            val set = LinkedHashSet<String>()
            var cur: String? = internalName
            var depth = 0
            while (cur != null && depth++ < 64) {
                if (!set.add(cur)) break
                val local = classes[cur]
                if (local != null) {
                    if ((local.access and Opcodes.ACC_INTERFACE) != 0) {
                        set.add(OBJECT)
                        break
                    }
                    cur = local.superName
                } else {
                    cur = try {
                        val cls = Class.forName(cur.replace('/', '.'), false, hostLoader)
                        if (cls.isInterface) {
                            set.add(OBJECT)
                            null
                        } else {
                            cls.superclass?.name?.replace('.', '/')
                        }
                    } catch (_: Throwable) {
                        null
                    }
                }
            }
            set.add(OBJECT)
            return set
        }

        private companion object {
            const val OBJECT = "java/lang/Object"
        }
    }
}
