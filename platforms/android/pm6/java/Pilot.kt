package dev.negu.diagnostics

import android.app.Instrumentation
import android.os.Bundle
import android.os.Debug
import androidx.test.platform.app.InstrumentationRegistry
import dev.negu.*
import java.lang.ref.WeakReference
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import org.junit.Test

class Pilot {
    private val runner = InstrumentationRegistry.getInstrumentation()
    private fun image(name: String) = runner.context.assets.open("$name.nbc").use { it.readBytes() }
    private fun <T> CompletableFuture<T>.await() = get(15, TimeUnit.SECONDS)
    private external fun nativeSample(image: ByteArray): LongArray
    private fun emit(row: String) {
        runner.sendStatus(0, Bundle().apply {
            putString(Instrumentation.REPORT_KEY_STREAMRESULT, "\nPM6,$row\n")
        })
    }

    private fun snapshot(): String {
        val runtime = Runtime.getRuntime()
        return "${runtime.totalMemory()-runtime.freeMemory()},${Debug.getNativeHeapAllocatedSize()},${Debug.getPss()}"
    }

    private fun settle() {
        Thread.getAllStackTraces().keys.filter { it.name == "NeguSession" }.forEach {
            it.join(5000)
            check(!it.isAlive)
        }
        check(SessionApi.liveHandles() == 0L)
        repeat(3) {
            Runtime.getRuntime().gc()
            System.runFinalization()
            Thread.sleep(100)
        }
    }

    @Test fun timings() {
        val number = image("number")
        val control = image("control")
        emit("before,${snapshot()}")
        val start = System.nanoTime()
        check(Negu.runNumber(number) == 42.0)
        val first = System.nanoTime() - start
        emit("first,$first,${snapshot()}")
        System.loadLibrary("negu_probe")
        var calls = 0
        val binding = Binding(NeguCallback { calls++; 21 })
        val rows = mutableListOf<String>()
        repeat(110) { index ->
            val sample = nativeSample(number)
            val id = SessionApi.open(number, 10000000)
            val jni = try {
                val t = System.nanoTime()
                repeat(100) { check(SessionApi.invoke(id) == 42.0) }
                System.nanoTime() - t
            } finally { SessionApi.drop(id) }
            val host = SessionApi.open(control, 10000000)
            calls = 0
            val callback = try {
                SessionApi.bind(host, "hostValue", binding)
                val t = System.nanoTime()
                val result = SessionApi.invoke(host)
                val elapsed = System.nanoTime() - t
                check(result == 21.0 && calls == 2)
                elapsed
            } finally { SessionApi.drop(host) }
            val t = System.nanoTime()
            val session = NeguSession(number)
            val response = try {
                check(session.invoke().await() == 42.0)
                System.nanoTime() - t
            } finally { session.closeAsync().await() }
            if (index >= 10) rows.add("time,${index-10},${sample.joinToString(",")},$jni,$callback,$response")
        }
        settle()
        rows.forEach(::emit)
    }

    private fun cycle(control: ByteArray, index: Int, refs: MutableList<WeakReference<Any>>) {
        val callback = NeguCallback { index }
        val session = NeguSession(control, mapOf("hostValue" to callback))
        try {
            val buffer = session.arrayBufferNew(65536).await()
            buffer.write(0, byteArrayOf(index.toByte())).await()
            check(session.invoke().await() == index.toDouble())
            check(session.pendingJobs().await() > 0)
            session.collect().await()
            check(buffer.read(0, 1).await().single() == index.toByte())
            for (obj in listOf(session, callback, buffer)) refs.add(WeakReference<Any>(obj))
        } finally { session.closeAsync().await() }
    }

    @Test fun memory() {
        val number = image("number")
        val control = image("control")
        val orders = listOf(listOf(1,2,10), listOf(2,10,1), listOf(10,1,2))
        repeat(6) { round ->
            for (count in orders[round % 3]) {
                settle()
                val before = snapshot()
                val sessions = mutableListOf<NeguSession>()
                try {
                    repeat(count) {
                        val session = NeguSession(number)
                        sessions.add(session)
                        check(session.invoke().await() == 42.0)
                    }
                    check(SessionApi.liveHandles() == count.toLong())
                    emit("contexts,$round,$count,$before,${snapshot()}")
                } finally { sessions.forEach { it.closeAsync().await() } }
            }
        }
        settle()
        emit("batch,0,0,0,0,${snapshot()}")
        val refs = mutableListOf<WeakReference<Any>>()
        repeat(10) { batch ->
            repeat(100) { cycle(control, it + 1, refs) }
            settle()
            val alive = List(3) { kind -> (kind until refs.size step 3).count { refs[it].get() != null } }
            emit("batch,${batch+1},${alive.joinToString(",")},${snapshot()}")
            refs.clear()
            check(alive.all { it == 0 })
        }
    }
}
