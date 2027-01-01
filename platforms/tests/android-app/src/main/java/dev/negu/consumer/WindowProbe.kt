package dev.negu.consumer

import android.app.Activity
import android.graphics.Rect
import android.os.Bundle
import android.util.Log
import android.widget.TextView
import dev.negu.NeguCallback
import dev.negu.NeguSession
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

/** Dos tareas del mismo proceso. El registro sólo se consulta en el hilo UI. */
class WindowProbe : Activity() {
    private lateinit var session: NeguSession
    private lateinit var view: TextView
    private var paired = false
    private var survivor: WindowProbe? = null
    private val slot get() = intent.getIntExtra("slot", 0)
    private val value get() = 20 + slot

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        view = TextView(this).also { it.text = "Negu $slot" }
        setContentView(view)
        session = NeguSession(assets.open("control.nbc").use { it.readBytes() },
            mapOf("hostValue" to NeguCallback { value }))
    }

    override fun onStart() {
        super.onStart()
        visible.add(this)
        view.postDelayed(::pair, 500)
    }

    private fun pair() {
        if (paired || this !in visible || visible.size != 2) return
        val other = visible.single { it !== this }
        if (other.paired || other.slot == slot || taskId == other.taskId) return
        if (!visible.all { it.isInMultiWindowMode && it.view.getGlobalVisibleRect(Rect()) }) {
            view.postDelayed(::pair, 250)
            return
        }
        paired = true
        other.paired = true
        Log.i(TAG, "VISIBLE $taskId ${other.taskId}")
        val victim = if (slot == intent.getIntExtra("close", 1)) this else other
        val remaining = if (victim === this) other else this
        val bytes = assets.open("number.nbc").use { it.readBytes() }
        Thread {
            val native = CompletableFuture.supplyAsync {
                NativeConsumers.run(bytes, BuildConfig.FLAVOR == "compiler")
            }
            val a = session.invoke()
            val b = other.session.invoke()
            val gc = session.collect()
            val jobs = other.session.pollJobs(16)
            check(a.await() == value.toDouble() && b.await() == other.value.toDouble())
            gc.await()
            check(jobs.await() > 0 && native.await())
            runOnUiThread {
                check(visible.containsAll(listOf(this, other)))
                victim.survivor = remaining
                victim.finishAndRemoveTask()
            }
        }.start()
    }

    override fun onStop() {
        visible.remove(this)
        super.onStop()
    }

    override fun onDestroy() {
        val closed = session.closeAsync()
        survivor?.let { remaining ->
            Thread {
                closed.await()
                check(remaining.session.invoke().await() == 2.0 * remaining.value)
                runOnUiThread {
                    check(remaining in visible && !remaining.isDestroyed)
                    Log.i(TAG, "SURVIVED ${remaining.slot} CLOSED $slot")
                    remaining.finishAndRemoveTask()
                }
            }.start()
        }
        super.onDestroy()
    }

    private fun <T> CompletableFuture<T>.await(): T = get(15, TimeUnit.SECONDS)

    companion object {
        private const val TAG = "NeguPortable"
        private val visible = mutableSetOf<WindowProbe>()
    }
}
