package dev.negu

import android.os.Handler
import android.os.HandlerThread
import java.util.concurrent.CompletableFuture

/** El código corresponde a NeguStatus en negu.h. */
class NeguException(val status: Int) : IllegalStateException("Negu falló con código $status") {
    companion object {
        const val WRONG_THREAD = 2
        const val VERIFY = 4
        const val EXCEPTION = 5
        const val BUDGET_EXCEEDED = 7
        const val INTERRUPTED = 9
        const val TYPE = 13
        const val NON_RESUMABLE = 15
        const val NOT_FOUND = 17
        const val OUT_OF_BOUNDS = 18
        const val CONTEXT_MISMATCH = 19
        const val STALE_REFERENCE = 20
        const val CONTEXT_DESTROYED = 21
        const val NOT_CONSTRUCTABLE = 22
        const val WRITE_REJECTED = 23
        const val NOT_CALLABLE = 24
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

    external fun invokeValue(id: Long): WireValue
    external fun getGlobalValue(id: Long, name: String): WireValue
    external fun setGlobalValue(id: Long, name: String, value: WireValue)
    external fun objectNew(id: Long): WireValue
    external fun objectGet(id: Long, handle: Long, key: WireValue): WireValue
    external fun objectSet(id: Long, handle: Long, key: WireValue, value: WireValue)
    external fun objectHas(id: Long, handle: Long, key: WireValue, own: Boolean): Boolean
    external fun objectDelete(id: Long, handle: Long, key: WireValue): Boolean
    external fun objectKeys(id: Long, handle: Long): WireValue
    external fun objectGetPrototype(id: Long, handle: Long): WireValue
    external fun objectSetPrototype(id: Long, handle: Long, proto: WireValue)
    external fun arrayNew(id: Long, length: Int): WireValue
    external fun arrayLength(id: Long, handle: Long): Int
    external fun arrayGet(id: Long, handle: Long, index: Int): WireValue
    external fun arraySet(id: Long, handle: Long, index: Int, value: WireValue)
    external fun arrayPush(id: Long, handle: Long, value: WireValue): Int
    external fun callFunction(id: Long, handle: Long, thisWire: WireValue, args: Array<WireValue>): WireValue
    external fun callMethod(id: Long, handle: Long, key: WireValue, args: Array<WireValue>): WireValue
    external fun construct(id: Long, handle: Long, args: Array<WireValue>): WireValue
    external fun arrayBufferSize(id: Long, handle: Long): Int
    external fun arrayBufferRead(id: Long, handle: Long, offset: Int, length: Int): ByteArray
    external fun arrayBufferWrite(id: Long, handle: Long, offset: Int, bytes: ByteArray)
    external fun referenceSlots(id: Long): Int
    external fun retain(id: Long, handle: Long): WireValue
    external fun hostNew(id: Long, binding: TypedBinding): WireValue
    external fun bufferNew(id: Long, size: Int): WireValue
    external fun releaseHandle(id: Long, handle: Long)
    external fun bindTyped(id: Long, name: String, callback: TypedBinding)
}

/**
 * Una imagen instalada por sesión. Los callbacks y las continuaciones síncronas
 * corren en el hilo propietario. Nunca esperar allí un futuro de la misma sesión.
 * close() solicita el cierre. closeAsync() indica cuándo se liberó el contexto.
 */
class NeguSession(
    image: ByteArray,
    callbacks: Map<String, NeguCallback> = emptyMap(),
    instructionBudget: Int = 10_000_000,
    typedCallbacks: Map<String, NeguTypedCallback>
) : AutoCloseable {
    // Mantener los descriptores JVM anteriores, incluido el constructor con máscara.
    constructor(
        image: ByteArray,
        callbacks: Map<String, NeguCallback> = emptyMap(),
        instructionBudget: Int = 10_000_000
    ) : this(image, callbacks, instructionBudget, emptyMap())

    private val gate = Any()
    private var callbackDepth = 0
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
        val typed = typedCallbacks.toMap()
        bindings.keys.forEach(::validateName)
        typed.keys.forEach(::validateName)
        require(bindings.keys.intersect(typed.keys).isEmpty()) { "Callback duplicado" }
        val bytes = image.copyOf()
        thread.start()
        handler = Handler(thread.looper)
        handler.post {
            try {
                id = SessionApi.open(bytes, instructionBudget)
                bindings.forEach { (key, callback) -> SessionApi.bind(id, key, Binding(callback)) }
                typed.forEach { (key, callback) ->
                    SessionApi.bindTyped(id, key, TypedBinding(this@NeguSession, callback))
                }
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
                    else -> {
                        val value = result.getOrThrow()
                        if (!future.complete(value) && value is NeguReference) {
                            SessionApi.releaseHandle(id, value.handle)
                        }
                    }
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

    // --- Ruta tipada (ABI 1.3) ---
    internal fun <T> inCallback(block: () -> T): T {
        check(Thread.currentThread() === thread)
        callbackDepth++
        return try { block() } finally { callbackDepth-- }
    }

    private fun callbackId(value: NeguReference): Long {
        check(Thread.currentThread() === thread && callbackDepth > 0) {
            "Se requiere un callback tipado activo de la sesión"
        }
        ensureSameSession(value)
        return id
    }

    internal fun retainNow(value: NeguReference): NeguReference =
        decodeWire(SessionApi.retain(callbackId(value), value.handle)) as NeguReference

    internal fun getNow(obj: NeguObject, key: NeguValue): NeguValue =
        decodeWire(SessionApi.objectGet(callbackId(obj), obj.handle, encodeValue(key)))

    internal fun setNow(obj: NeguObject, key: NeguValue, value: NeguValue) =
        SessionApi.objectSet(callbackId(obj), obj.handle, encodeValue(key), encodeValue(value))

    internal fun referenceSlots(): CompletableFuture<Int> = submit { SessionApi.referenceSlots(it) }

    fun hostObject(properties: Map<String, NeguHostProperty>): CompletableFuture<NeguHostObject> {
        val binding = TypedBinding(this, properties = properties.toMap())
        return submit { decodeWire(SessionApi.hostNew(it, binding)) as NeguHostObject }
    }

    fun arrayBufferNew(size: Int): CompletableFuture<NeguArrayBuffer> {
        require(size >= 0)
        return submit { decodeWire(SessionApi.bufferNew(it, size)) as NeguArrayBuffer }
    }

    internal fun encodeValue(value: NeguValue): WireValue = when (value) {
        NeguUndefined -> WireValue(WIRE_UNDEFINED, 0, false, 0.0, null, 0, null)
        NeguNull -> WireValue(WIRE_NULL, 0, false, 0.0, null, 0, null)
        is NeguBoolean -> WireValue(WIRE_BOOL, 0, value.value, 0.0, null, 0, null)
        is NeguNumber -> WireValue(WIRE_NUMBER, 0, false, value.value, null, 0, null)
        is NeguString -> WireValue(
            WIRE_STRING, 0, false, 0.0, value.value.toByteArray(Charsets.UTF_8), 0, null
        )
        is NeguObject -> {
            if (value.session !== this) throw NeguException(NeguException.CONTEXT_MISMATCH)
            WireValue(WIRE_OBJECT, 0, false, 0.0, null, value.handle, null)
        }
        is NeguBigInt -> {
            if (value.session !== this)
                throw NeguException(NeguException.CONTEXT_MISMATCH)
            WireValue(WIRE_BIGINT, 0, false, 0.0, null, value.handle, value.text)
        }
        is NeguSymbol -> {
            if (value.session !== this)
                throw NeguException(NeguException.CONTEXT_MISMATCH)
            WireValue(WIRE_SYMBOL, 0, false, 0.0, null, value.handle, value.text)
        }
    }

    internal fun decodeWire(wire: WireValue): NeguValue = when (wire.kind) {
        WIRE_UNDEFINED -> NeguUndefined
        WIRE_NULL -> NeguNull
        WIRE_BOOL -> NeguBoolean(wire.bool)
        WIRE_NUMBER -> NeguNumber(wire.number)
        WIRE_STRING -> NeguString((wire.bytes ?: ByteArray(0)).toString(Charsets.UTF_8))
        WIRE_OBJECT -> when (wire.subtype) {
            SUBTYPE_ARRAY -> NeguArray(this, wire.handle)
            SUBTYPE_FUNCTION -> NeguFunction(this, wire.handle)
            SUBTYPE_ARRAYBUFFER -> NeguArrayBuffer(this, wire.handle)
            SUBTYPE_HOSTOBJECT -> NeguHostObject(this, wire.handle)
            else -> NeguObject(this, wire.handle)
        }
        WIRE_SYMBOL -> NeguSymbol(this, wire.handle, wire.bytes?.toString(Charsets.UTF_8))
        WIRE_BIGINT -> NeguBigInt(this, wire.handle, checkNotNull(wire.bytes).toString(Charsets.UTF_8))
        else -> throw NeguException(NeguException.TYPE)
    }

    private fun typed(lookup: (Long) -> WireValue): CompletableFuture<NeguValue> =
        submit { id -> decodeWire(lookup(id)) }

    private fun ensureSameSession(obj: NeguReference) {
        if (obj.session !== this) throw NeguException(NeguException.CONTEXT_MISMATCH)
    }

    fun invokeTyped(): CompletableFuture<NeguValue> = typed { SessionApi.invokeValue(it) }

    fun readGlobalTyped(name: String): CompletableFuture<NeguValue> {
        validateName(name)
        return typed { SessionApi.getGlobalValue(it, name) }
    }

    fun writeGlobalTyped(name: String, value: NeguValue): CompletableFuture<Unit> {
        validateName(name)
        return submit { id ->
            validateName(name)
            SessionApi.setGlobalValue(id, name, encodeValue(value))
        }
    }

    fun objectNew(): CompletableFuture<NeguObject> = submit { id ->
        decodeWire(SessionApi.objectNew(id)) as NeguObject
    }

    fun arrayNew(length: Int = 0): CompletableFuture<NeguArray> {
        require(length >= 0) { "Longitud inválida" }
        return submit { id -> decodeWire(SessionApi.arrayNew(id, length)) as NeguArray }
    }

    internal fun objectGet(obj: NeguObject, key: NeguValue): CompletableFuture<NeguValue> =
        submit { id ->
            ensureSameSession(obj)
            decodeWire(SessionApi.objectGet(id, obj.handle, encodeValue(key)))
        }

    internal fun objectSet(obj: NeguObject, key: NeguValue, value: NeguValue): CompletableFuture<Unit> =
        submit { id ->
            ensureSameSession(obj)
            SessionApi.objectSet(id, obj.handle, encodeValue(key), encodeValue(value))
        }

    internal fun objectHas(
        obj: NeguObject,
        key: NeguValue,
        ownOnly: Boolean
    ): CompletableFuture<Boolean> = submit { id ->
        ensureSameSession(obj)
        SessionApi.objectHas(id, obj.handle, encodeValue(key), ownOnly)
    }

    internal fun objectDelete(obj: NeguObject, key: NeguValue): CompletableFuture<Boolean> =
        submit { id ->
            ensureSameSession(obj)
            SessionApi.objectDelete(id, obj.handle, encodeValue(key))
        }

    internal fun objectKeys(obj: NeguObject): CompletableFuture<NeguArray> = submit { id ->
        ensureSameSession(obj)
        decodeWire(SessionApi.objectKeys(id, obj.handle)) as NeguArray
    }

    internal fun objectGetPrototype(obj: NeguObject): CompletableFuture<NeguValue> = submit { id ->
        ensureSameSession(obj)
        decodeWire(SessionApi.objectGetPrototype(id, obj.handle))
    }

    internal fun objectSetPrototype(obj: NeguObject, proto: NeguValue): CompletableFuture<Unit> =
        submit { id ->
            ensureSameSession(obj)
            SessionApi.objectSetPrototype(id, obj.handle, encodeValue(proto))
        }

    internal fun arrayLength(array: NeguArray): CompletableFuture<Int> = submit { id ->
        ensureSameSession(array)
        SessionApi.arrayLength(id, array.handle)
    }

    internal fun arrayGet(array: NeguArray, index: Int): CompletableFuture<NeguValue> = submit { id ->
        ensureSameSession(array)
        decodeWire(SessionApi.arrayGet(id, array.handle, index))
    }

    internal fun arraySet(array: NeguArray, index: Int, value: NeguValue): CompletableFuture<Unit> =
        submit { id ->
            ensureSameSession(array)
            SessionApi.arraySet(id, array.handle, index, encodeValue(value))
        }

    internal fun arrayPush(array: NeguArray, value: NeguValue): CompletableFuture<Int> =
        submit { id ->
            ensureSameSession(array)
            SessionApi.arrayPush(id, array.handle, encodeValue(value))
        }

    internal fun callFunction(
        fn: NeguFunction,
        receiver: NeguValue,
        args: List<NeguValue>
    ): CompletableFuture<NeguValue> = submit { id ->
        ensureSameSession(fn)
        val wires = args.map { encodeValue(it) }.toTypedArray()
        decodeWire(SessionApi.callFunction(id, fn.handle, encodeValue(receiver), wires))
    }

    internal fun callMethod(
        receiver: NeguObject,
        key: NeguValue,
        args: List<NeguValue>
    ): CompletableFuture<NeguValue> = submit { id ->
        ensureSameSession(receiver)
        val wires = args.map { encodeValue(it) }.toTypedArray()
        decodeWire(SessionApi.callMethod(id, receiver.handle, encodeValue(key), wires))
    }

    internal fun construct(fn: NeguFunction, args: List<NeguValue>): CompletableFuture<NeguValue> =
        submit { id ->
            ensureSameSession(fn)
            val wires = args.map { encodeValue(it) }.toTypedArray()
            decodeWire(SessionApi.construct(id, fn.handle, wires))
        }

    internal fun arrayBufferSize(buffer: NeguArrayBuffer): CompletableFuture<Int> = submit { id ->
        ensureSameSession(buffer)
        SessionApi.arrayBufferSize(id, buffer.handle)
    }

    internal fun arrayBufferRead(
        buffer: NeguArrayBuffer,
        offset: Int,
        length: Int
    ): CompletableFuture<ByteArray> = submit { id ->
        ensureSameSession(buffer)
        SessionApi.arrayBufferRead(id, buffer.handle, offset, length)
    }

    internal fun arrayBufferWrite(
        buffer: NeguArrayBuffer,
        offset: Int,
        data: ByteArray
    ): CompletableFuture<Unit> = submit { id ->
        ensureSameSession(buffer)
        SessionApi.arrayBufferWrite(id, buffer.handle, offset, data)
    }

    internal fun releaseHandle(obj: NeguReference): CompletableFuture<Unit> = submit { id ->
        ensureSameSession(obj)
        SessionApi.releaseHandle(id, obj.handle)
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
