package android.graphics.pdf

import org.apache.pdfbox.io.RandomAccessRead
import org.apache.pdfbox.io.RandomAccessReadView
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.channels.FileChannel

/** Reads a PDF in blocks from an open file: the descriptor has no path that PDFBox could open itself. */
internal class ChannelRead(private val channel: FileChannel) : RandomAccessRead {
    private val size = channel.size()
    private val block: ByteBuffer by lazy(LazyThreadSafetyMode.NONE) { ByteBuffer.allocate(BLOCK_SIZE) }
    private var blockStart = -1L
    private var position = 0L

    override fun read(): Int {
        if (!loadBlock()) return -1
        position++
        return block.get().toInt() and 0xFF
    }

    override fun read(b: ByteArray, offset: Int, length: Int): Int {
        if (length == 0) return 0
        if (!loadBlock()) return -1
        val count = minOf(length, block.remaining())
        block.get(b, offset, count)
        position += count
        return count
    }

    /** Puts [block] at the current position; false at the end of the file. */
    private fun loadBlock(): Boolean {
        if (isClosed) throw IOException("PDF already closed")
        if (position >= size) return false
        val start = position - position % BLOCK_SIZE
        if (start != blockStart) {
            blockStart = -1L
            block.clear()
            while (block.hasRemaining() && channel.read(block, start + block.position()) >= 0) {
                // The loop condition reads.
            }
            block.flip()
            blockStart = start
        }
        val offset = (position - start).toInt()
        if (offset >= block.limit()) return false
        block.position(offset)
        return true
    }

    override fun getPosition(): Long = position

    override fun seek(position: Long) {
        if (position < 0) throw IOException("Invalid position $position")
        this.position = minOf(position, size)
    }

    override fun length(): Long = size
    override fun isClosed(): Boolean = !channel.isOpen
    override fun isEOF(): Boolean = position >= size

    /** Has a position of its own, because PDFBox reads views and the file in turns. */
    override fun createView(startPosition: Long, streamLength: Long): RandomAccessReadView =
        RandomAccessReadView(ChannelRead(channel), startPosition, streamLength)

    override fun close() = channel.close()

    private companion object {
        const val BLOCK_SIZE = 4096
    }
}
