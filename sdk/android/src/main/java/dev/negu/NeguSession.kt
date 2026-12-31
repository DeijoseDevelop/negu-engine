package dev.negu

import android.os.Handler
import android.os.HandlerThread
import java.util.concurrent.CompletableFuture

/** El código corresponde a NeguStatus en negu.h. */
class NeguException(val status: Int) : IllegalStateException("Negu falló con código $status") {
    companion object {
        const val VERIFY = 4
        const val EXCEPTION = 5
        const val BUDGET_EXCEEDED = 7
        const val INTERRUPTED = 9
        const val TYPE = 13
        const val NON_RESUMABLE = 15
    }
}

/** Argumentos formateados por Negu. Devuelve Number, String o null (undefined). */
fun interface NeguCallback {
    fun call(arguments: List<String>): Any?
}

internal class Binding(private val callback: NeguCallback) {
    fun dispatch(args: Array<ByteArray>): Any? {
        return when (val result = callback.call(args.map { it.toString(Charsets.UTF_8) })) {
            is String -> result.toByteArray(Charsets.UTF_8)
            is Number -> result.toDouble()
            null -> null
            else -> throw IllegalArgumentException("Resultado de callback no admitido")
        }
    }
}

internal object SessionApi {
    init { System.loadLibrary("negu_jni") }

    external fun open(image: ByteArray, budget: Int): Long
    external fun bind(id: Long, name: String, callback: Binding)
    external fun invoke(id: Long): Double
    external fun read(id: Long, name: String): ByteArray
    external fun jobs(id: Long, limit: Int): Long
    external fun signal(id: Long, interrupt: Boolean)
    external fun drop(id: Long)
    external fun collect(id: Long): Long
    external fun liveHandles(): Long
}

/**
 * Una imagen instalada por sesión. Los callbacks y las continuaciones síncronas
 * corren en el hilo propietario. Nunca esperar allí un futuro de la misma sesión.
 * close() solicita el cierre. closeAsync() indica cuándo se liberó el contexto.
 */
class NeguSession(
    image: ByteArray,
    callbacks: Map<String, NeguCallback> = emptyMap(),
    instructionBudget: Int = 10_000_000
) : AutoCloseable {
    private val gate = Any()
    private val thread = HandlerThread("NeguSession")
    private val handler: Handler
    private val closed = CompletableFuture<Unit>()
    private var id = 0L
    private var closing = false
    private var running = false
    private var openFailure: Throwable? = null

    init {
        require(instructionBudget > 0) { "Presupuesto inválido" }
        val bindings = callbacks.toMap()
        bindings.keys.forEach(::validateName)
        val bytes = image.copyOf()
        thread.start()
        handler = Handler(thread.looper)
        handler.post {
            try {
                id = SessionApi.open(bytes, instructionBudget)
                bindings.forEach { (key, callback) -> SessionApi.bind(id, key, Binding(callback)) }
            } catch (failure: Throwable) {
                openFailure = failure
                close()
            }
        }
    }

    private fun validateName(name: String) {
        require(name.matches(Regex("[a-zA-Z_$][a-zA-Z0-9_$]*"))) { "Se requiere un identificador ASCII" }
    }

    private fun <T> submit(block: (Long) -> T): CompletableFuture<T> {
        val future = CompletableFuture<T>()
        synchronized(gate) {
            if (closing) {
                future.completeExceptionally(openFailure ?: IllegalStateException("Sesión cerrada"))
                return future
            }
            handler.post {
                val start = synchronized(gate) {
                    running = !closing && !future.isCancelled
                    running
                }
                if (!start) {
                    future.completeExceptionally(openFailure ?: IllegalStateException("Sesión cerrada"))
                    return@post
                }
                val result = runCatching { block(id) }
                val discarded = synchronized(gate) {
                    running = false
                    SessionApi.signal(id, false)
                    closing
                }
                val error = result.exceptionOrNull()
                if (error is NeguException && error.status == NeguException.NON_RESUMABLE) close()
                when {
                    error != null -> future.completeExceptionally(error)
                    discarded -> future.completeExceptionally(IllegalStateException("Sesión cerrada"))
                    else -> future.complete(result.getOrThrow())
                }
            }
        }
        return future
    }

    fun invoke(): CompletableFuture<Double> = submit { SessionApi.invoke(it) }

    fun readGlobal(name: String): CompletableFuture<String> {
        validateName(name)
        return submit { SessionApi.read(it, name).toString(Charsets.UTF_8) }
    }

    fun collect(): CompletableFuture<Long> = submit { SessionApi.collect(it) }

    fun pendingJobs(): CompletableFuture<Long> = submit { SessionApi.jobs(it, 0) }

    fun pollJobs(limit: Int): CompletableFuture<Long> {
        require(limit > 0) { "Límite de trabajos inválido" }
        return submit { SessionApi.jobs(it, limit) }
    }

    /** Interrumpe solo la operación activa. El código del host debe retornar por sí mismo. */
    fun cancel(): Boolean = synchronized(gate) {
        if (!running || closing) return false
        SessionApi.signal(id, true)
        true
    }

    fun closeAsync(): CompletableFuture<Unit> = synchronized(gate) {
        if (!closing) {
            closing = true
            if (running) SessionApi.signal(id, true)
            handler.post {
                try {
                    if (id != 0L) SessionApi.drop(id)
                    closed.complete(Unit)
                } catch (failure: Throwable) {
                    closed.completeExceptionally(failure)
                } finally {
                    thread.quitSafely()
                }
            }
        }
        // Cancelar el futuro entregado no puede cancelar el cierre de otro observador.
        closed.thenApply { Unit }
    }

    override fun close() { closeAsync() }
}
