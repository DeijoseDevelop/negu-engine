package dev.negu.consumer

object NativeConsumers {
    init {
        System.loadLibrary("negu_peer")
        System.loadLibrary("negu_consumer")
    }
    external fun peer(): Int
    external fun run(bytes: ByteArray, compiler: Boolean): Boolean
}
