package rie_zel.komakit.desktop.apk

import com.googlecode.d2j.DexLabel
import com.googlecode.d2j.Method
import com.googlecode.d2j.node.DexCodeNode
import com.googlecode.d2j.node.DexFileNode
import com.googlecode.d2j.node.insn.BaseSwitchStmtNode
import com.googlecode.d2j.node.insn.DexLabelStmtNode
import com.googlecode.d2j.node.insn.DexStmtNode
import com.googlecode.d2j.node.insn.JumpStmtNode
import com.googlecode.d2j.node.insn.MethodStmtNode
import com.googlecode.d2j.node.insn.Stmt2RNode
import com.googlecode.d2j.node.insn.TypeStmtNode
import com.googlecode.d2j.reader.BaseDexFileReader
import com.googlecode.d2j.reader.Op
import com.googlecode.d2j.visitors.DexFileVisitor

/** New objects before their constructor call, by register. */
private typealias Fresh = Map<Int, TypeStmtNode>

/** A constructor [target] lacks: it only calls the one with the same [desc] of its superclass. */
internal data class ForwardInit(val target: String, val superOwner: String, val desc: String)

/**
 * R8 drops a constructor that only calls the superclass's, and calls that one on the new object instead:
 * `new-instance v0, LFoo;` + `invoke-direct {v0}, Ljava/lang/Object;-><init>()V`. dex2jar types a new object by the
 * owner of this call, so it would create a plain Object. This reader names the real class there before dex2jar
 * translates the code, and collects the constructors which that needs in [forwardInits].
 */
internal class InitOwnerFixingReader(private val reader: BaseDexFileReader) : BaseDexFileReader by reader {
    val forwardInits = LinkedHashSet<ForwardInit>()

    override fun accept(visitor: DexFileVisitor, config: Int) {
        reader.accept(visitor, config)
        check(visitor is DexFileNode) { "dex2jar reads into a ${visitor.javaClass.name}" }
        val superClasses = visitor.clzs.associate { it.className to it.superClass }
        for (cls in visitor.clzs) {
            cls.methods?.forEach { method -> method.codeNode?.let { fix(it, superClasses) } }
        }
    }

    private fun fix(code: DexCodeNode, superClasses: Map<String, String?>) {
        if (code.stmts.none { it.op == Op.NEW_INSTANCE }) return
        val fresh = freshObjects(code)
        for ((index, stmt) in code.stmts.withIndex()) {
            if (!isConstructorCall(stmt)) continue
            val call = (stmt as MethodStmtNode).method
            val type = fresh[index]?.get(stmt.args[0])?.type ?: continue
            if (!isSuperclass(call.owner, type, superClasses)) continue
            code.stmts[index] = MethodStmtNode(stmt.op, stmt.args, Method(type, call.name, call.proto))
            forwardInits += ForwardInit(internalName(type), internalName(call.owner), call.desc)
        }
    }

    /**
     * For each statement the registers with an object whose constructor has not run yet, null if it is never reached.
     * Follows the jumps, because a path that leaves the method may use the same register for something else.
     */
    private fun freshObjects(code: DexCodeNode): Array<Fresh?> {
        val stmts = code.stmts
        val positions = HashMap<DexLabel, Int>()
        stmts.forEachIndexed { index, stmt -> if (stmt is DexLabelStmtNode) positions[stmt.label] = index }
        val tries = code.tryStmts.orEmpty().map { block ->
            (positions.getValue(block.start) until positions.getValue(block.end)) to block.handler.map(positions::getValue)
        }
        val before = arrayOfNulls<Fresh>(stmts.size)
        val open = ArrayDeque(listOf<Pair<Int, Fresh>>(0 to emptyMap()))
        while (open.isNotEmpty()) {
            var (index, state) = open.removeLast()
            while (index < stmts.size) {
                val known = before[index]
                if (known != null) {
                    // Where paths meet, only what they agree on counts.
                    state = known.filter { (register, created) -> state[register] === created }
                    if (state.size == known.size) break
                }
                before[index] = state
                for ((range, handlers) in tries) if (index in range) handlers.forEach { open += it to state }
                val stmt = stmts[index]
                state = after(stmt, state)
                if (stmt is JumpStmtNode) open += positions.getValue(stmt.label) to state
                if (stmt is BaseSwitchStmtNode) stmt.labels.forEach { open += positions.getValue(it) to state }
                // A label has no op.
                if (stmt.op?.canContinue() == false) break
                index++
            }
        }
        return before
    }

    private fun after(stmt: DexStmtNode, state: Fresh): Fresh = when {
        stmt is TypeStmtNode && stmt.op == Op.NEW_INSTANCE -> state + (stmt.a to stmt)
        stmt is Stmt2RNode && stmt.op in OBJECT_MOVES -> state[stmt.b]?.let { state + (stmt.a to it) } ?: (state - stmt.a)
        // The object may be in several registers.
        isConstructorCall(stmt) -> state[(stmt as MethodStmtNode).args[0]]?.let { made -> state.filterValues { it !== made } } ?: state
        else -> state
    }

    private fun isConstructorCall(stmt: DexStmtNode) =
        stmt is MethodStmtNode && stmt.op in DIRECT_CALLS && stmt.method.name == "<init>"

    /** Only for a [type] of the APK itself; a class of the host has all its constructors. */
    private fun isSuperclass(owner: String, type: String, superClasses: Map<String, String?>): Boolean =
        type in superClasses && generateSequence(superClasses[type]) { superClasses[it] }.any { it == owner }

    private fun internalName(descriptor: String) = descriptor.removeSurrounding("L", ";")

    private companion object {
        val OBJECT_MOVES = setOf(Op.MOVE_OBJECT, Op.MOVE_OBJECT_FROM16, Op.MOVE_OBJECT_16)
        val DIRECT_CALLS = setOf(Op.INVOKE_DIRECT, Op.INVOKE_DIRECT_RANGE)
    }
}
