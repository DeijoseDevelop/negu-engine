package dev.negu.diagnostics

import android.app.Instrumentation
import android.os.Bundle
import android.os.Debug
import androidx.test.platform.app.InstrumentationRegistry
import dev.negu.SessionApi
import dev.negu.SessionTest
import org.junit.Assert.assertEquals
import org.junit.Test

class MemoryTest {
    @Test fun repeatedSessions() {
        val batches = if (InstrumentationRegistry.getArguments().getString("neguStress") == "1") 10 else 1
        val tests = SessionTest()
        val runtime = Runtime.getRuntime()
        fun sample(row: String) {
            val data = Bundle().apply { putString(Instrumentation.REPORT_KEY_STREAMRESULT, "\nPM2,$row\n") }
            InstrumentationRegistry.getInstrumentation().sendStatus(0, data)
        }
        sample("batch,handles,workers,java_used_bytes,native_allocated_bytes,pss_kib")
        for (batch in 0..batches) {
            if (batch > 0) {
                tests.persistentReferencesAcrossCycles()
                tests.shutdownUnderLoad()
            }
            val workers = Thread.getAllStackTraces().keys.filter { it.name == "NeguSession" }
            workers.forEach { it.join(5000) }
            val alive = workers.count { it.isAlive }
            val handles = SessionApi.liveHandles()
            System.gc()
            val javaUsed = runtime.totalMemory() - runtime.freeMemory()
            val nativeUsed = Debug.getNativeHeapAllocatedSize()
            sample("$batch,$handles,$alive,$javaUsed,$nativeUsed,${Debug.getPss()}")
            assertEquals(0, alive)
            assertEquals(0L, handles)
        }
    }
}
