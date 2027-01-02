package dev.negu.consumer

import android.app.Activity
import android.content.res.Configuration
import android.os.Bundle
import android.util.Log
import android.widget.TextView
import dev.negu.Negu
import dev.negu.NeguArray
import dev.negu.NeguArrayBuffer
import dev.negu.NeguCallback
import dev.negu.NeguFunction
import dev.negu.NeguNumber
import dev.negu.NeguObject
import dev.negu.NeguSession
import java.util.concurrent.TimeUnit

class MainActivity : Activity() {
    private lateinit var output: TextView
    private var active: Run? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        output = TextView(this)
        setContentView(output)
    }

    override fun onStart() {
        super.onStart()
        val run = Run()
        active = run
        val orientation = if (resources.configuration.orientation ==
            Configuration.ORIENTATION_LANDSCAPE) "landscape" else "portrait"
        val prefs = getSharedPreferences("control", MODE_PRIVATE)
        val previous = prefs.getInt("answer", 0)
        Thread {
            val variant = BuildConfig.FLAVOR
            try {
                val control = assets.open("control.nbc").use { it.readBytes() }
                val number = assets.open("number.nbc").use { it.readBytes() }
                check(NativeConsumers.peer() == 42)
                check(NativeConsumers.run(number, variant == "compiler"))
                repeat(100) {
                    if (run.stopped) return@Thread
                    check(Negu.check(control, variant == "compiler") == 0)
                }
                val rejected = try {
                    Negu.runNumber(number.copyOf(1))
                    false
                } catch (_: IllegalStateException) {
                    true
                }
                check(rejected && Negu.runNumber(number) == 42.0)
                check(NativeConsumers.peer() == 42)
                val session = NeguSession(control, mapOf("hostValue" to NeguCallback { 21 }))
                if (!run.attach(session)) return@Thread
                check(session.invoke().get(10, TimeUnit.SECONDS) == 21.0)
                check(session.pollJobs(16).get(10, TimeUnit.SECONDS) > 0)
                check(session.readGlobal("settled").get(10, TimeUnit.SECONDS) == "21")
                check(session.invoke().get(10, TimeUnit.SECONDS) == 42.0)
                // Dejar una promesa pendiente durante la retirada de la ventana.
                check(session.pendingJobs().get(10, TimeUnit.SECONDS) > 0)
                // Ruta tipada ABI 1.3 bajo R8 y minificación.
                val interop = assets.open("interop.nbc").use { it.readBytes() }
                val typed = NeguSession(interop, instructionBudget = 50_000_000)
                try {
                    val surface = typed.invokeTyped().get(10, TimeUnit.SECONDS) as NeguObject
                    val nested = surface.get("nested").get(10, TimeUnit.SECONDS) as NeguObject
                    nested.set("value", NeguNumber(41.0)).get(10, TimeUnit.SECONDS)
                    val list = surface.get("list").get(10, TimeUnit.SECONDS) as NeguArray
                    check(list.push(NeguNumber(40.0)).get(10, TimeUnit.SECONDS) == 4)
                    val buffer = surface.get("buffer").get(10, TimeUnit.SECONDS) as NeguArrayBuffer
                    val bytes = byteArrayOf(0x11, 0x22, 0x33)
                    buffer.write(6, bytes).get(10, TimeUnit.SECONDS)
                    check(buffer.read(6, 3).get(10, TimeUnit.SECONDS).contentEquals(bytes))
                    val bump = surface.get("bump").get(10, TimeUnit.SECONDS) as NeguFunction
                    typed.collect().get(10, TimeUnit.SECONDS)
                    check((bump.call(surface, listOf(NeguNumber(1.0)))
                        .get(10, TimeUnit.SECONDS) as NeguNumber).value == 42.0)
                    check((surface.callMethod("selfCheck")
                        .get(10, TimeUnit.SECONDS) as NeguNumber).value == 1.0)
                } finally {
                    typed.closeAsync().get(10, TimeUnit.SECONDS)
                }
                check(prefs.edit().putInt("answer", 42).commit())
                if (BuildConfig.VERSION_CODE == 2 && android.os.Build.VERSION.SDK_INT >= 26) {
                    val storage = getSystemService(android.app.usage.StorageStatsManager::class.java)
                    val stats = storage.queryStatsForUid(android.os.storage.StorageManager.UUID_DEFAULT,
                        android.os.Process.myUid())
                    Log.i(TAG, "STORAGE app=${stats.appBytes} data=${stats.dataBytes} cache=${stats.cacheBytes}")
                }
                runOnUiThread {
                    if (active !== run) return@runOnUiThread
                    Log.i(TAG, "READY $orientation previous=$previous")
                    val result = "OK $variant 100/100 42"
                    Log.i(TAG, result)
                    output.text = result
                }
            } catch (error: Exception) {
                if (!run.stopped) Log.e(TAG, "Fallo del consumidor", error)
                run.stop()
            }
        }.start()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        Log.i(TAG, "TRIM $level")
        active?.collect()
    }

    override fun onStop() {
        active?.stop()
        active = null
        super.onStop()
    }

    override fun onDestroy() {
        active?.stop()
        super.onDestroy()
    }

    // Un propietario por ventana. La carga de assets puede terminar después de onStop.
    private class Run {
        @Volatile var stopped = false
            private set
        private var session: NeguSession? = null

        @Synchronized fun attach(next: NeguSession): Boolean {
            if (stopped) next.close() else session = next
            return !stopped
        }

        @Synchronized fun collect() {
            session?.collect()?.thenRun { Log.i(TAG, "COLLECTED") }
        }

        @Synchronized fun stop() {
            stopped = true
            session?.closeAsync()?.thenRun { Log.i(TAG, "CLOSED") }
            session = null
        }
    }

    companion object { private const val TAG = "NeguPortable" }
}
