package dev.negu

import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutionException
import java.util.concurrent.TimeUnit
import org.junit.Assert.*
import org.junit.Test

class SessionTest {
    private fun image(name: String) = InstrumentationRegistry.getInstrumentation().context.assets
        .open("$name.nbc").use { it.readBytes() }

    private fun <T> CompletableFuture<T>.await(): T = get(10, TimeUnit.SECONDS)

    private fun failure(future: CompletableFuture<*>): Throwable {
        try {
            future.await()
        } catch (error: ExecutionException) {
            return checkNotNull(error.cause)
        }
        throw AssertionError("Se esperaba un fallo")
    }

    private fun status(code: Int, future: CompletableFuture<*>) {
        assertEquals(code, (failure(future) as NeguException).status)
    }

    @Test fun contextsAndJobs() {
        val main = Thread.currentThread()
        val callbacks = mapOf("hostValue" to NeguCallback {
            assertNotSame(main, Thread.currentThread())
            21
        })
        val bytes = image("control")
        val a = NeguSession(bytes, callbacks)
        val b = NeguSession(bytes, callbacks)
        bytes.fill(0)
        try {
            assertEquals(21.0, a.invoke().await(), 0.0)
            assertEquals("A\u0000😀", a.readGlobal("text").await())
            assertEquals("0", a.readGlobal("settled").await())
            assertTrue(a.pendingJobs().await() > 0)
            assertTrue(a.collect().await() >= 0)
            assertTrue(a.pollJobs(16).await() > 0)
            assertEquals("21", a.readGlobal("settled").await())
            assertEquals(0L, a.pendingJobs().await())
            assertEquals(42.0, a.invoke().await(), 0.0)
            assertEquals(21.0, b.invoke().await(), 0.0)
        } finally {
            a.closeAsync().await()
            b.closeAsync().await()
        }
        assertTrue(failure(a.invoke()) is IllegalStateException)
    }

    @Test fun callbackErrorAndText() {
        val problem = IllegalArgumentException("error del host")
        var calls = 0
        val session = NeguSession(image("session"), mapOf(
            "echo" to NeguCallback { args ->
                assertEquals(listOf("A\u0000😀", "42"), args)
                if (calls++ == 0) throw problem
                args.first() + "ñ"
            },
            "value" to NeguCallback { 42 }
        ))
        try {
            assertSame(problem, failure(session.invoke()))
            assertEquals(42.0, session.invoke().await(), 0.0)
            assertEquals("A\u0000😀ñ", session.readGlobal("echoed").await())
        } finally {
            session.closeAsync().await()
        }
    }

    @Test fun interruptAndReuse() {
        val started = CountDownLatch(1)
        val session = NeguSession(image("interrupt"), mapOf(
            "started" to NeguCallback { started.countDown(); null }
        ), 500_000_000)
        try {
            val execution = session.invoke()
            assertTrue(started.await(10, TimeUnit.SECONDS))
            assertTrue(session.cancel())
            status(NeguException.INTERRUPTED, execution)
            assertFalse(session.cancel())
            assertEquals(0L, session.pendingJobs().await())
        } finally {
            session.closeAsync().await()
        }
    }

    @Test fun typedCancellation() {
        val started = CountDownLatch(1)
        val session = NeguSession(
            image("interrupt"),
            instructionBudget = 500_000_000,
            typedCallbacks = mapOf("started" to NeguTypedCallback {
                started.countDown()
                NeguUndefined
            })
        )
        try {
            val execution = session.invokeTyped()
            assertTrue(started.await(10, TimeUnit.SECONDS))
            assertTrue(session.cancel())
            status(NeguException.INTERRUPTED, execution)
            assertFalse(session.cancel())
            assertEquals(0L, session.pendingJobs().await())
        } finally {
            session.closeAsync().await()
        }
    }

    @Test fun closeWhileCallbackActive() {
        val started = CountDownLatch(1)
        val resume = CountDownLatch(1)
        val session = NeguSession(image("interrupt"), mapOf(
            "started" to NeguCallback {
                started.countDown()
                check(resume.await(10, TimeUnit.SECONDS))
                null
            }
        ), 500_000_000)
        try {
            val execution = session.invoke()
            assertTrue(started.await(10, TimeUnit.SECONDS))
            val queued = session.invoke()
            val closed = session.closeAsync()
            assertFalse(closed.isDone)
            resume.countDown()
            status(NeguException.INTERRUPTED, execution)
            assertTrue(failure(queued) is IllegalStateException)
            closed.await()
        } finally {
            resume.countDown()
            session.closeAsync().await()
        }
    }

    @Test fun generationsAndWrongThread() {
        val bytes = image("number")
        val old = SessionApi.open(bytes, 100_000)
        SessionApi.drop(old)
        val current = SessionApi.open(bytes, 100_000)
        try {
            assertNotEquals(old, current)
            SessionApi.signal(old, true)
            status(2, CompletableFuture.supplyAsync { SessionApi.invoke(current) })
            try {
                SessionApi.invoke(old)
                fail("Se reutilizó una generación")
            } catch (error: NeguException) {
                assertEquals(1, error.status)
            }
            assertEquals(42.0, SessionApi.invoke(current), 0.0)
        } finally {
            SessionApi.drop(current)
        }
    }

    @Test fun hostPropertiesAndBinaryCopy() {
        val before = SessionApi.liveHandles()
        val session = NeguSession(image("edges"))
        try {
            session.invokeTyped().await()
            var value: NeguValue = NeguNumber(0.0)
            val host = session.hostObject(mapOf(
                "answer" to NeguHostProperty({ value }, { value = it }),
                "fixed" to NeguHostProperty({ NeguNumber(1.0) })
            )).await()
            val use = session.readGlobalTyped("useHost").await() as NeguFunction
            assertEquals(NeguNumber(12.0), use.call(args = listOf(host)).await())
            assertEquals(NeguNumber(12.0), value)
            assertTrue(host.has("fixed").await())
            status(NeguException.WRITE_REJECTED, host.set("fixed", NeguNumber(2.0)))
            val bytes = session.arrayBufferNew(4).await()
            bytes.write(1, byteArrayOf(21, 42)).await()
            assertArrayEquals(byteArrayOf(0, 21, 42, 0), bytes.read(0, 4).await())
            status(NeguException.OUT_OF_BOUNDS, bytes.read(1, Int.MAX_VALUE))
            host.release().await()
            session.collect().await()
        } finally { session.closeAsync().await() }
        assertEquals(before, SessionApi.liveHandles())
    }

    @Test fun recycledSlotsAndCallbackScope() {
        val held = arrayOfNulls<NeguObject>(1)
        val session = NeguSession(image("edges"), typedCallbacks = mapOf(
            "typedEcho" to NeguTypedCallback { args ->
                val obj = args.first() as NeguObject
                assertEquals(NeguNumber(5.0), obj.getNow("x"))
                held[0] = obj.retainNow() as NeguObject
                obj
            }
        ))
        try {
            session.invokeTyped().await()
            val call = session.readGlobalTyped("callTyped").await() as NeguFunction
            val subject = session.readGlobalTyped("typedSubject").await() as NeguObject
            (call.call(args = listOf(subject)).await() as NeguObject).release().await()
            session.collect().await()
            assertEquals(NeguNumber(5.0), held[0]!!.get("x").await())
            held[0]!!.release().await()
            val before = SessionApi.liveHandles()
            val stale = session.objectNew().await()
            stale.release().await()
            repeat(256) {
                (session.readGlobalTyped("bigValue").await() as NeguBigInt).release().await()
                (session.readGlobalTyped("symValue").await() as NeguSymbol).release().await()
                session.objectNew().await().release().await()
            }
            val fresh = session.objectNew().await()
            status(NeguException.STALE_REFERENCE, stale.get("x"))
            fresh.release().await()
            assertEquals(before, SessionApi.liveHandles())
            assertTrue(session.referenceSlots().await() < 16)
        } finally { session.closeAsync().await() }
    }

    @Test fun typedInteropAndReferences() {
        val before = SessionApi.liveHandles()
        val session = NeguSession(image("interop"), instructionBudget = 50_000_000)
        try {
            val surface = session.invokeTyped().await() as NeguObject
            val nested = surface.get("nested").await() as NeguObject
            assertEquals(1.0, (nested.get("value").await() as NeguNumber).value, 0.0)
            nested.set("value", NeguNumber(41.0)).await()
            assertEquals(41.0, (nested.get("value").await() as NeguNumber).value, 0.0)
            val list = surface.get("list").await() as NeguArray
            assertEquals(3, list.length().await())
            assertEquals(4, list.push(NeguNumber(40.0)).await())
            assertEquals(40.0, (list.get(3).await() as NeguNumber).value, 0.0)
            val buffer = surface.get("buffer").await() as NeguArrayBuffer
            assertEquals(24, buffer.size().await())
            buffer.write(6, byteArrayOf(0x11, 0x22, 0x33)).await()
            assertArrayEquals(byteArrayOf(0x11, 0x22, 0x33), buffer.read(6, 3).await())
            status(NeguException.OUT_OF_BOUNDS, buffer.read(22, 4))
            val view = surface.get("view").await() as NeguObject
            val bump = surface.get("bump").await() as NeguFunction
            assertTrue(session.collect().await() >= 0)
            val byFunction = bump.call(surface, listOf(NeguNumber(1.0))).await() as NeguNumber
            assertEquals(42.0, byFunction.value, 0.0)
            val byMethod = surface.callMethod("bump", listOf(NeguNumber(1.0))).await() as NeguNumber
            assertEquals(42.0, byMethod.value, 0.0)
            val check = surface.callMethod("selfCheck").await() as NeguNumber
            assertEquals(1.0, check.value, 0.0)
            val viewAgain = surface.get("view").await() as NeguObject
            assertTrue(viewAgain.has("length").await())
            assertTrue(nested.has("value").await())
            assertFalse(nested.has("missing").await())
            status(NeguException.NOT_FOUND, nested.get("missing"))
            surface.release().await()
            status(NeguException.STALE_REFERENCE, surface.get("nested"))
        } finally {
            session.closeAsync().await()
        }
        assertEquals(before, SessionApi.liveHandles())
    }

    @Test fun typedCallbacksAndExplicitValues() {
        val seen = arrayOfNulls<NeguValue>(1)
        val problem = IllegalStateException("fallo tipado")
        val callbacks = mapOf("hostCollect" to NeguCallback { null })
        val typed = mapOf("typedEcho" to NeguTypedCallback { args ->
            if (args.size == 1 && args[0] is NeguString && (args[0] as NeguString).value == "throw") {
                throw problem
            }
            if (args.size == 1 && args[0] is NeguObject) seen[0] = args[0]
            args[0]
        })
        val session = NeguSession(
            image("edges"), callbacks = callbacks,
            instructionBudget = 50_000_000, typedCallbacks = typed
        )
        try {
            assertEquals(1.0, (session.invokeTyped().await() as NeguNumber).value, 0.0)
            val callTyped = session.readGlobalTyped("callTyped").await() as NeguFunction
            val subject = session.readGlobalTyped("typedSubject").await() as NeguObject
            val returned = callTyped.call(NeguUndefined, listOf(subject)).await() as NeguObject
            assertEquals(5.0, (returned.get("x").await() as NeguNumber).value, 0.0)
            val borrowed = seen[0] as NeguObject
            status(NeguException.STALE_REFERENCE, borrowed.get("x"))
            val text = "A\u0000😀ñ"
            val echoed = callTyped.call(NeguUndefined, listOf(NeguString(text))).await() as NeguString
            assertEquals(text, echoed.value)
            assertSame(problem, failure(callTyped.call(NeguUndefined, listOf(NeguString("throw")))))
            val nulObj = session.readGlobalTyped("nulObj").await() as NeguObject
            assertEquals(5.0, (nulObj.get("a\u0000b").await() as NeguNumber).value, 0.0)
            val symbol = session.readGlobalTyped("symValue").await()
            assertTrue(symbol is NeguSymbol)
            val symObj = session.readGlobalTyped("symObj").await() as NeguObject
            assertEquals(9.0, (symObj.get(symbol).await() as NeguNumber).value, 0.0)
            val big = session.readGlobalTyped("bigValue").await()
            assertTrue(big is NeguBigInt)
            assertEquals("123456789012345678901234567890", (big as NeguBigInt).text)
            val throwObj = session.readGlobalTyped("throwObj").await() as NeguObject
            status(NeguException.EXCEPTION, throwObj.get("boom"))
            val frozen = session.readGlobalTyped("frozenObj").await() as NeguObject
            status(NeguException.WRITE_REJECTED, frozen.set("x", NeguNumber(2.0)))
            val arrow = session.readGlobalTyped("arrowFn").await() as NeguFunction
            status(NeguException.NOT_CONSTRUCTABLE, arrow.construct())
            val ctor = session.readGlobalTyped("Ctor").await() as NeguFunction
            val instance = ctor.construct(listOf(NeguNumber(21.0))).await() as NeguObject
            assertEquals(21.0, (instance.get("value").await() as NeguNumber).value, 0.0)
            val reentry = session.readGlobalTyped("reentryObj").await() as NeguObject
            assertEquals(7.0, (reentry.get("trigger").await() as NeguNumber).value, 0.0)
        } finally {
            session.closeAsync().await()
        }
    }

    @Test fun closeCyclesAndBadImage() {
        val before = SessionApi.liveHandles()
        val invalid = NeguSession(image("number").copyOf(1))
        status(NeguException.VERIFY, invalid.invoke())
        invalid.closeAsync().await()
        val bytes = image("control")
        repeat(100) {
            val session = NeguSession(bytes, mapOf("hostValue" to NeguCallback { 21 }))
            try {
                assertEquals(21.0, session.invoke().await(), 0.0)
                assertTrue(session.pendingJobs().await() > 0)
            } finally {
                session.close()
                session.closeAsync().await()
            }
        }
        assertEquals(before, SessionApi.liveHandles())
    }

    @Test fun independentQueuesDuringShutdown() {
        val before = SessionApi.liveHandles()
        for (cancelFirst in listOf(false, true)) {
            val entered = CountDownLatch(1)
            val resume = CountDownLatch(1)
            val blocked = NeguSession(image("interrupt"), mapOf("started" to NeguCallback {
                entered.countDown()
                check(resume.await(10, TimeUnit.SECONDS))
                null
            }), 500_000_000)
            val other = NeguSession(image("control"), mapOf("hostValue" to NeguCallback { 21 }))
            try {
                val running = blocked.invoke()
                assertTrue(entered.await(10, TimeUnit.SECONDS))
                val queued = blocked.collect()
                val first = other.invoke()
                val gc = other.collect()
                assertEquals(21.0, first.await(), 0.0)
                gc.await()
                if (cancelFirst) assertTrue(blocked.cancel())
                val closed = blocked.closeAsync()
                resume.countDown()
                status(NeguException.INTERRUPTED, running)
                assertTrue(failure(queued) is IllegalStateException)
                closed.await()
                assertTrue(other.pollJobs(16).await() > 0)
                assertEquals("21", other.readGlobal("settled").await())
                assertEquals(42.0, other.invoke().await(), 0.0)
            } finally {
                resume.countDown()
                blocked.closeAsync().await()
                other.closeAsync().await()
            }
            assertEquals(before, SessionApi.liveHandles())
        }
    }

    @Test fun exhaustedBudgetIsLocal() {
        val limited = NeguSession(image("interrupt"), mapOf("started" to NeguCallback { null }), 10000)
        val other = NeguSession(image("number"))
        try {
            status(NeguException.BUDGET_EXCEEDED, limited.invoke())
            assertEquals(42.0, other.invoke().await(), 0.0)
        } finally {
            limited.closeAsync().await()
            other.closeAsync().await()
        }
    }

    @Test fun shutdownUnderLoad() {
        val before = SessionApi.liveHandles()
        repeat(100) {
            closeWhileCallbackActive()
            assertEquals(before, SessionApi.liveHandles())
        }
    }

    @Test fun persistentReferencesAcrossCycles() {
        val before = SessionApi.liveHandles()
        val bytes = image("control")
        val survivor = NeguSession(image("number"))
        try {
            repeat(100) { cycle ->
                val owner = CompletableFuture<Thread>()
                val session = NeguSession(bytes, mapOf("hostValue" to NeguCallback {
                    owner.complete(Thread.currentThread())
                    21
                }))
                try {
                    val host = session.hostObject(mapOf(
                        "cycle" to NeguHostProperty({ NeguNumber(cycle.toDouble()) })
                    )).await()
                    val buffer = session.arrayBufferNew(65536).await()
                    buffer.write(0, byteArrayOf(cycle.toByte())).await()
                    assertEquals(21.0, session.invoke().await(), 0.0)
                    session.collect().await()
                    assertEquals(NeguNumber(cycle.toDouble()), host.get("cycle").await())
                    assertArrayEquals(byteArrayOf(cycle.toByte()), buffer.read(0, 1).await())
                    assertTrue(session.pendingJobs().await() > 0)
                    // El cierre debe retirar también las referencias que el host conserva.
                } finally { session.closeAsync().await() }
                // closeAsync libera el contexto antes de que termine el HandlerThread.
                val worker = owner.await()
                worker.join(5000)
                assertFalse("Hilo retenido en ciclo $cycle", worker.isAlive)
                assertEquals(42.0, survivor.invoke().await(), 0.0)
                assertEquals(before + 1, SessionApi.liveHandles())
            }
        } finally { survivor.closeAsync().await() }
        assertEquals(before, SessionApi.liveHandles())
    }
}
