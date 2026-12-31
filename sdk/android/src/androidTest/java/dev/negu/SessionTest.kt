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
}
