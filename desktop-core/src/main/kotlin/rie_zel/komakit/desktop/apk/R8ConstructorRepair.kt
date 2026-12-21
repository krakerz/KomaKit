package rie_zel.komakit.desktop.apk

import org.objectweb.asm.ClassReader
import org.objectweb.asm.ClassWriter
import org.objectweb.asm.Opcodes
import org.objectweb.asm.Type
import org.objectweb.asm.tree.ClassNode
import org.objectweb.asm.tree.InsnList
import org.objectweb.asm.tree.InsnNode
import org.objectweb.asm.tree.MethodInsnNode
import org.objectweb.asm.tree.MethodNode
import org.objectweb.asm.tree.TypeInsnNode
import org.objectweb.asm.tree.VarInsnNode
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream

/**
 * Repairs Dalvik->JVM constructor/NEW mismatches and recomputes `StackMapTable` frames
 * using a classpath-aware `ClassWriter.COMPUTE_FRAMES` so converted extension JARs pass
 * strict HotSpot verification without `-Xverify:none`.
 */
internal object R8ConstructorRepair {
    private data class ForwardInit(val target: String, val superOwner: String, val desc: String)

    fun repairJar(inputJar: File, outputJar: File) {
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

        val neededInits = LinkedHashSet<ForwardInit>()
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

    private fun repairMethod(
        owner: ClassNode,
        mn: MethodNode,
        classes: Map<String, ClassNode>,
        neededInits: MutableSet<ForwardInit>,
    ) {
        val insns = mn.instructions ?: return

        // Pass 0: In an enum's <clinit>, any `new java/lang/Enum` + `Enum.<init>(String, int)V`
        // is always the enum class itself (even when only stored in `$VALUES[]`).
        if (mn.name == "<clinit>" && owner.superName == "java/lang/Enum") {
            var newEnum: TypeInsnNode? = null
            var cur = insns.first
            while (cur != null) {
                when (cur) {
                    is TypeInsnNode -> if (cur.opcode == Opcodes.NEW && cur.desc == "java/lang/Enum") {
                        newEnum = cur
                    }
                    is MethodInsnNode -> if (
                        cur.opcode == Opcodes.INVOKESPECIAL &&
                        cur.owner == "java/lang/Enum" &&
                        cur.name == "<init>" &&
                        newEnum != null
                    ) {
                        newEnum.desc = owner.name
                        cur.owner = owner.name
                        neededInits.add(ForwardInit(owner.name, "java/lang/Enum", cur.desc))
                        newEnum = null
                    }
                }
                cur = cur.next
            }
        }

        // Pass 0b: Inside Sub.<init>, rewrite R8-inlined `aload_0; invokespecial Ancestor.<init>(...)`
        // to `aload_0; invokespecial DirectSuper.<init>(...)` (required by HotSpot JVMS §4.10.2.4).
        val directSuper = owner.superName
        if (mn.name == "<init>" && directSuper != null && directSuper != "java/lang/Object") {
            var cur = insns.first
            while (cur != null) {
                if (
                    cur is MethodInsnNode &&
                    cur.opcode == Opcodes.INVOKESPECIAL &&
                    cur.name == "<init>" &&
                    cur.owner != owner.name &&
                    cur.owner != directSuper &&
                    isSubclassOf(owner.name, cur.owner, classes)
                ) {
                    var prev = cur.previous
                    while (prev is org.objectweb.asm.tree.LabelNode || prev is org.objectweb.asm.tree.LineNumberNode || prev is org.objectweb.asm.tree.FrameNode) {
                        prev = prev.previous
                    }
                    if (prev is VarInsnNode && prev.opcode == Opcodes.ALOAD && prev.`var` == 0) {
                        val origOwner = cur.owner
                        cur.owner = directSuper
                        neededInits.add(ForwardInit(directSuper, origOwner, cur.desc))
                    }
                }
                cur = cur.next
            }
        }

        // Pass 1: Repair `new Super(); dup; <args>; Super.<init>(desc); astore v; ... putfield/getfield/putstatic Sub.x`
        // emitted when R8 strips an empty subclass constructor to Super.<init>() (e.g. Object, Enum).
        val superNewSites = HashMap<Int, Pair<TypeInsnNode, MethodInsnNode>>()
        var pendingNew: TypeInsnNode? = null
        var pendingInit: Pair<TypeInsnNode, MethodInsnNode>? = null
        var insn = insns.first
        while (insn != null) {
            when (insn) {
                is TypeInsnNode -> if (insn.opcode == Opcodes.NEW) {
                    pendingNew = insn
                    pendingInit = null
                }
                is MethodInsnNode -> if (
                    insn.opcode == Opcodes.INVOKESPECIAL &&
                    insn.name == "<init>" &&
                    pendingNew != null &&
                    pendingNew.desc == insn.owner
                ) {
                    pendingInit = pendingNew to insn
                    pendingNew = null
                }
                is VarInsnNode -> when (insn.opcode) {
                    Opcodes.ASTORE -> {
                        if (pendingInit != null) {
                            superNewSites[insn.`var`] = pendingInit
                            pendingInit = null
                        } else {
                            superNewSites.remove(insn.`var`)
                        }
                    }
                    Opcodes.ALOAD -> {
                        val site = superNewSites[insn.`var`]
                        if (site != null) {
                            val targetOwner = findImmediateFieldOwner(insn.next)
                            val targetNode = targetOwner?.let { classes[it] }
                            val superOwner = site.second.owner
                            if (
                                targetOwner != null &&
                                targetOwner != superOwner &&
                                targetNode != null &&
                                (targetNode.access and Opcodes.ACC_INTERFACE) == 0 &&
                                isSubclassOf(targetOwner, superOwner, classes)
                            ) {
                                site.first.desc = targetOwner
                                site.second.owner = targetOwner
                                neededInits.add(ForwardInit(targetOwner, superOwner, site.second.desc))
                                superNewSites.remove(insn.`var`)
                            }
                        }
                    }
                }
            }
            insn = insn.next
        }

        // Pass 2: Repair `new Sub(); Super.<init>(...)` where Sub omits a forwarding constructor.
        val localNewType = HashMap<Int, String>()
        var lastNewType: String? = null
        insn = insns.first
        while (insn != null) {
            when (insn) {
                is TypeInsnNode -> if (insn.opcode == Opcodes.NEW) {
                    lastNewType = insn.desc
                }
                is VarInsnNode -> when (insn.opcode) {
                    Opcodes.ASTORE -> {
                        if (lastNewType != null) {
                            localNewType[insn.`var`] = lastNewType
                            lastNewType = null
                        } else {
                            localNewType.remove(insn.`var`)
                        }
                    }
                    Opcodes.ALOAD -> {
                        val t = localNewType[insn.`var`]
                        if (t != null) lastNewType = t
                    }
                }
                is MethodInsnNode -> if (
                    insn.opcode == Opcodes.INVOKESPECIAL &&
                    insn.name == "<init>"
                ) {
                    val target = lastNewType
                    if (target != null && target != insn.owner) {
                        val targetNode = classes[target]
                        if (targetNode != null && isSubclassOf(target, insn.owner, classes)) {
                            neededInits.add(ForwardInit(target, insn.owner, insn.desc))
                            insn.owner = target
                        }
                    }
                    lastNewType = null
                }
            }
            insn = insn.next
        }
    }

    private fun findImmediateFieldOwner(afterAload: org.objectweb.asm.tree.AbstractInsnNode?): String? {
        var cur = afterAload
        var pushedValue = false
        var steps = 0
        while (cur != null && steps < 4) {
            when (cur) {
                is org.objectweb.asm.tree.FieldInsnNode -> return when (cur.opcode) {
                    Opcodes.GETFIELD -> if (!pushedValue) cur.owner else null
                    Opcodes.PUTFIELD -> {
                        if (pushedValue) {
                            cur.owner
                        } else {
                            val t = Type.getType(cur.desc)
                            if (t.sort == Type.OBJECT) t.internalName else null
                        }
                    }
                    Opcodes.PUTSTATIC -> {
                        if (!pushedValue) {
                            val t = Type.getType(cur.desc)
                            if (t.sort == Type.OBJECT) t.internalName else null
                        } else {
                            null
                        }
                    }
                    else -> null
                }
                is org.objectweb.asm.tree.LineNumberNode,
                is org.objectweb.asm.tree.LabelNode,
                is org.objectweb.asm.tree.FrameNode,
                -> Unit
                is org.objectweb.asm.tree.InsnNode -> {
                    if (cur.opcode in Opcodes.ICONST_M1..Opcodes.DCONST_1 || cur.opcode == Opcodes.ACONST_NULL) {
                        pushedValue = true
                    } else {
                        return null
                    }
                }
                is org.objectweb.asm.tree.IntInsnNode,
                is org.objectweb.asm.tree.LdcInsnNode,
                -> pushedValue = true
                else -> return null
            }
            cur = cur.next
            steps++
        }
        return null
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
