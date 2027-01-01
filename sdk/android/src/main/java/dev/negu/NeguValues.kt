package dev.negu

import java.util.concurrent.CompletableFuture

internal const val WIRE_UNDEFINED = 0
internal const val WIRE_NULL = 1
internal const val WIRE_BOOL = 2
internal const val WIRE_NUMBER = 3
internal const val WIRE_STRING = 4
internal const val WIRE_OBJECT = 5
internal const val WIRE_SYMBOL = 6
internal const val WIRE_BIGINT = 7

internal const val SUBTYPE_OBJECT = 0
internal const val SUBTYPE_ARRAY = 1
internal const val SUBTYPE_FUNCTION = 2
internal const val SUBTYPE_ARRAYBUFFER = 3
internal const val SUBTYPE_HOSTOBJECT = 4

/** Representación interna que cruza JNI sin exponer bits del heap. */
internal class WireValue(
    @JvmField var kind: Int,
    @JvmField var subtype: Int,
    @JvmField var bool: Boolean,
    @JvmField var number: Double,
    @JvmField var bytes: ByteArray?,
    @JvmField var handle: Long,
    @JvmField var text: String?
)

/** Valor ECMAScript con variantes explícitas, sin conversiones silenciosas. */
sealed class NeguValue

object NeguUndefined : NeguValue() {
    override fun toString(): String = "undefined"
}

object NeguNull : NeguValue() {
    override fun toString(): String = "null"
}

data class NeguBoolean(val value: Boolean) : NeguValue()
data class NeguNumber(val value: Double) : NeguValue()
data class NeguString(val value: String) : NeguValue()

sealed class NeguReference protected constructor(
    internal val session: NeguSession,
    internal val handle: Long
) : NeguValue() {
    fun release(): CompletableFuture<Unit> = session.releaseHandle(this)
    /** Promueve un préstamo del callback a una referencia que debe liberarse. */
    fun retainNow(): NeguReference = session.retainNow(this)
}

class NeguBigInt internal constructor(session: NeguSession, handle: Long, val text: String) :
    NeguReference(session, handle) {
    override fun toString(): String = text
}

class NeguSymbol internal constructor(session: NeguSession, handle: Long, val text: String?) :
    NeguReference(session, handle) {
    override fun toString(): String = text ?: "Symbol()"
}

open class NeguObject internal constructor(session: NeguSession, handle: Long) :
    NeguReference(session, handle) {
    /** Solo durante un callback tipado. Las referencias devueltas son propias. */
    fun getNow(name: String): NeguValue = session.getNow(this, NeguString(name))
    fun setNow(name: String, value: NeguValue) = session.setNow(this, NeguString(name), value)
    fun get(key: NeguValue): CompletableFuture<NeguValue> = session.objectGet(this, key)
    fun get(name: String): CompletableFuture<NeguValue> = get(NeguString(name))
    fun set(key: NeguValue, value: NeguValue): CompletableFuture<Unit> =
        session.objectSet(this, key, value)
    fun set(name: String, value: NeguValue): CompletableFuture<Unit> =
        set(NeguString(name), value)
    fun has(key: NeguValue, ownOnly: Boolean = false): CompletableFuture<Boolean> =
        session.objectHas(this, key, ownOnly)
    fun has(name: String, ownOnly: Boolean = false): CompletableFuture<Boolean> =
        has(NeguString(name), ownOnly)
    fun delete(key: NeguValue): CompletableFuture<Boolean> = session.objectDelete(this, key)
    fun delete(name: String): CompletableFuture<Boolean> = delete(NeguString(name))
    fun keys(): CompletableFuture<NeguArray> = session.objectKeys(this)
    fun prototype(): CompletableFuture<NeguValue> = session.objectGetPrototype(this)
    fun setPrototype(proto: NeguValue): CompletableFuture<Unit> =
        session.objectSetPrototype(this, proto)
    fun callMethod(key: NeguValue, args: List<NeguValue> = emptyList()): CompletableFuture<NeguValue> =
        session.callMethod(this, key, args)
    fun callMethod(name: String, args: List<NeguValue> = emptyList()): CompletableFuture<NeguValue> =
        callMethod(NeguString(name), args)
}

class NeguArray internal constructor(session: NeguSession, handle: Long) :
    NeguObject(session, handle) {
    fun length(): CompletableFuture<Int> = session.arrayLength(this)
    fun get(index: Int): CompletableFuture<NeguValue> = session.arrayGet(this, index)
    fun set(index: Int, value: NeguValue): CompletableFuture<Unit> =
        session.arraySet(this, index, value)
    fun push(value: NeguValue): CompletableFuture<Int> = session.arrayPush(this, value)
}

class NeguFunction internal constructor(session: NeguSession, handle: Long) :
    NeguObject(session, handle) {
    fun call(
        receiver: NeguValue = NeguUndefined,
        args: List<NeguValue> = emptyList()
    ): CompletableFuture<NeguValue> = session.callFunction(this, receiver, args)

    fun construct(args: List<NeguValue> = emptyList()): CompletableFuture<NeguValue> =
        session.construct(this, args)
}

class NeguArrayBuffer internal constructor(session: NeguSession, handle: Long) :
    NeguObject(session, handle) {
    fun size(): CompletableFuture<Int> = session.arrayBufferSize(this)
    fun read(offset: Int, length: Int): CompletableFuture<ByteArray> =
        session.arrayBufferRead(this, offset, length)
    fun write(offset: Int, data: ByteArray): CompletableFuture<Unit> =
        session.arrayBufferWrite(this, offset, data)
}

class NeguHostObject internal constructor(session: NeguSession, handle: Long) :
    NeguObject(session, handle)

fun interface NeguTypedCallback {
    fun call(arguments: List<NeguValue>): NeguValue
}

/** Una propiedad virtual del host. Sin setter, la escritura se rechaza. */
class NeguHostProperty(val read: () -> NeguValue, val write: ((NeguValue) -> Unit)? = null)

internal class TypedBinding(
    private val session: NeguSession,
    private val callback: NeguTypedCallback? = null,
    private val properties: Map<String, NeguHostProperty> = emptyMap()
) {
    private val names = properties.keys.toList()

    @Suppress("unused")
    fun dispatch(op: Int, args: Array<WireValue>): WireValue? = session.inCallback {
        val values = args.map { session.decodeWire(it) }
        if (op == 0) return@inCallback session.encodeValue(checkNotNull(callback).call(values))
        if (op == 4) {
            val index = (values.first() as NeguNumber).value.toInt()
            val name = names.getOrNull(index) ?: return@inCallback null
            return@inCallback session.encodeValue(NeguString(name))
        }
        val name = (values.first() as? NeguString)?.value ?: return@inCallback null
        val property = properties[name] ?: return@inCallback null
        val result = when (op) {
            1 -> property.read()
            2 -> {
                property.write?.invoke(values[1])
                NeguBoolean(property.write != null)
            }
            3 -> NeguBoolean(true)
            else -> error("Operación del host desconocida")
        }
        session.encodeValue(result)
    }
}
