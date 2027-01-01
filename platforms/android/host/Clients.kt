package dev.negu

import dev.negu.consumer.NativeConsumers
import java.io.File
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Test

object BuildConfig {
    val HAS_COMPILER = System.getProperty("variant") == "compiler"
}

class Clients {
    @Test fun nativeClientsDuringCallback() {
        val before = SessionApi.liveHandles()
        val control = File("target/portable/fixtures/control.nbc").readBytes()
        val number = File("target/portable/fixtures/number.nbc").readBytes()
        val entered = CountDownLatch(1)
        val resume = CountDownLatch(1)
        val session = NeguSession(control, mapOf("hostValue" to NeguCallback {
            entered.countDown()
            check(resume.await(15, TimeUnit.SECONDS))
            21
        }))
        try {
            val first = session.invoke()
            check(entered.await(10, TimeUnit.SECONDS))
            val queued = session.invoke()
            val native = CompletableFuture.runAsync {
                repeat(100) { check(NativeConsumers.run(number, BuildConfig.HAS_COMPILER)) }
            }
            repeat(100) { check(Negu.check(control, BuildConfig.HAS_COMPILER) == 0) }
            native.get(10, TimeUnit.SECONDS)
            resume.countDown()
            check(first.get(10, TimeUnit.SECONDS) == 21.0)
            check(queued.get(10, TimeUnit.SECONDS) == 42.0)
        } finally {
            resume.countDown()
            session.closeAsync().get(10, TimeUnit.SECONDS)
        }
        check(SessionApi.liveHandles() == before)
    }
}

/** Serie diagnóstica en un único proceso. RSS incluye la JVM y sus cachés. */
fun main() {
    val runtime = Runtime.getRuntime()
    val tests = SessionTest()
    println("batch,handles,workers,java_used_bytes,rss_kib,swap_kib")
    for (batch in 0..10) {
        if (batch > 0) {
            tests.persistentReferencesAcrossCycles()
            tests.shutdownUnderLoad()
            Clients().nativeClientsDuringCallback()
        }
        val workers = Thread.getAllStackTraces().keys.filter { it.name == "NeguSession" }
        workers.forEach { it.join(5000) }
        val alive = workers.count { it.isAlive }
        val handles = SessionApi.liveHandles()
        System.gc()
        val used = runtime.totalMemory() - runtime.freeMemory()
        val status = File("/proc/self/status").readLines()
        fun kib(field: String) = status.first { it.startsWith("$field:") }
            .substringAfter(':').trim().substringBefore(' ').toLong()
        println("$batch,$handles,$alive,$used,${kib("VmRSS")},${kib("VmSwap")}")
        check(handles == 0L && alive == 0)
    }
}
