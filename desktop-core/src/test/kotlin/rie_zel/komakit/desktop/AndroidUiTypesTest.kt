package rie_zel.komakit.desktop

import android.app.AlertDialog
import android.app.Application
import android.app.Dialog
import android.content.DesktopContext
import android.content.DialogInterface
import android.content.res.Resources
import android.os.Build
import android.text.Editable
import android.text.TextWatcher
import android.util.Log
import android.util.LruCache
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.TextView
import android.widget.Toast
import androidx.preference.ListPreference
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertSame
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class AndroidUiTypesTest {

    @TempDir
    lateinit var tempDir: File

    @Test
    fun `LruCache evicts least recently used entries and respects sizeOf`() {
        val evicted = mutableListOf<String>()
        val cache = object : LruCache<String, Int>(4) {
            override fun sizeOf(key: String, value: Int): Int = value

            override fun entryRemoved(evictedFlag: Boolean, key: String, oldValue: Int, newValue: Int?) {
                if (evictedFlag) {
                    evicted.add("$key=$oldValue")
                }
            }
        }

        cache.put("a", 2)
        cache.put("b", 2)
        assertEquals(4, cache.size())
        assertEquals(4, cache.maxSize())

        // Touch "a" so "b" becomes least recently used.
        assertEquals(2, cache.get("a"))
        cache.put("c", 1)
        assertNull(cache.get("b"))
        assertEquals(2, cache.get("a"))
        assertEquals(1, cache.get("c"))
        assertEquals(3, cache.size())
        assertEquals(listOf("b=2"), evicted)

        val snap = cache.snapshot()
        assertEquals(setOf("a", "c"), snap.keys)

        cache.evictAll()
        assertEquals(0, cache.size())
        assertNull(cache.get("a"))
    }

    @Test
    fun `TextWatcher is called on setText and EditText tracks selection`() {
        val ctx = DesktopContext(baseDir = tempDir)
        val edit = EditText(ctx)
        val events = mutableListOf<String>()

        edit.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence, start: Int, count: Int, after: Int) {
                events.add("before:$s:$count:$after")
            }

            override fun onTextChanged(s: CharSequence, start: Int, before: Int, count: Int) {
                events.add("on:$s:$before:$count")
            }

            override fun afterTextChanged(s: Editable) {
                events.add("after:$s")
            }
        })

        edit.setText("hello")
        assertEquals("hello", edit.getText().toString())
        assertEquals(listOf("before::0:5", "on:hello:0:5", "after:hello"), events)

        edit.selectAll()
        assertEquals(0, edit.getSelectionStart())
        assertEquals(5, edit.getSelectionEnd())

        edit.setSelection(2)
        assertEquals(2, edit.getSelectionStart())
        assertEquals(2, edit.getSelectionEnd())

        edit.setError("bad")
        assertEquals("bad", edit.getError())
    }

    @Test
    fun `View hierarchy findViewById getRootView getParent and post work`() {
        val ctx = DesktopContext(baseDir = tempDir)
        val root = FrameLayout(ctx)
        val child = TextView(ctx).apply { setId(42) }
        root.addView(child, FrameLayout.LayoutParams(10, 20))

        assertSame(root, child.getParent())
        assertSame(root, child.getRootView())
        assertSame(child, root.findViewById(42))
        assertNull(root.findViewById(99))

        child.layout(5, 10, 105, 60)
        assertEquals(100, child.getWidth())
        assertEquals(50, child.getHeight())

        val latch = CountDownLatch(1)
        assertTrue(child.post { latch.countDown() })
        assertTrue(latch.await(2, TimeUnit.SECONDS))

        root.removeView(child)
        assertNull(child.getParent())
        assertEquals(0, root.getChildCount())
    }

    @Test
    fun `Dialog dismiss listener fires and AlertDialog Builder creates dialog`() {
        val ctx = DesktopContext(baseDir = tempDir)
        val dialog = Dialog(ctx)
        var dismissed = false
        dialog.setOnDismissListener { dismissed = true }
        assertNotNull(dialog.getWindow())
        assertFalse(dialog.isShowing())

        dialog.show()
        assertTrue(dialog.isShowing())

        dialog.dismiss()
        assertFalse(dialog.isShowing())
        assertTrue(dismissed)

        var alertDismissed = false
        val alert = AlertDialog.Builder(ctx)
            .setTitle("Title")
            .setMessage("Message")
            .setPositiveButton("OK") { d, which ->
                assertEquals(DialogInterface.BUTTON_POSITIVE, which)
                d.dismiss()
            }
            .setOnDismissListener { alertDismissed = true }
            .show()

        assertTrue(alert.isShowing())
        assertNotNull(alert.getButton(DialogInterface.BUTTON_POSITIVE))
        alert.getButton(DialogInterface.BUTTON_POSITIVE)!!.performClick()
        assertTrue(alertDismissed)
    }

    @Test
    fun `ListPreference findIndexOfValue returns last matching index or -1`() {
        val ctx = DesktopContext(baseDir = tempDir)
        val pref = ListPreference(ctx).apply {
            entries = arrayOf("One", "Two", "Two again")
            entryValues = arrayOf("1", "2", "2")
        }

        assertEquals(0, pref.findIndexOfValue("1"))
        assertEquals(2, pref.findIndexOfValue("2"))
        assertEquals(-1, pref.findIndexOfValue("3"))
        assertEquals(-1, pref.findIndexOfValue(null))
    }

    @Test
    fun `Resources getSystem Context services Application callbacks Toast Build Log do not throw`() {
        val sysRes = Resources.getSystem()
        assertNotNull(sysRes.getDisplayMetrics())
        assertNotNull(sysRes.getConfiguration())

        val ctx = DesktopContext(baseDir = tempDir)
        assertTrue(ctx.getCodeCacheDir().isDirectory)
        assertNull(ctx.getSystemService("unknown"))
        assertNull(ctx.getSystemService(ViewGroup::class.java))
        assertNotNull(Build.ID)

        val app = Application()
        val cb = object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(activity: android.app.Activity, savedInstanceState: android.os.Bundle?) {}
            override fun onActivityStarted(activity: android.app.Activity) {}
            override fun onActivityResumed(activity: android.app.Activity) {}
            override fun onActivityPaused(activity: android.app.Activity) {}
            override fun onActivityStopped(activity: android.app.Activity) {}
            override fun onActivitySaveInstanceState(activity: android.app.Activity, outState: android.os.Bundle) {}
            override fun onActivityDestroyed(activity: android.app.Activity) {}
        }
        app.registerActivityLifecycleCallbacks(cb)
        app.unregisterActivityLifecycleCallbacks(cb)

        Toast.makeText(ctx, "hi", Toast.LENGTH_SHORT).show()
        Log.println(Log.INFO, "Test", "hello")
    }
}
