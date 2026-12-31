package dev.negu

object Negu {
    init { System.loadLibrary("negu_jni") }

    /** Ejecuta una imagen síncrona en un contexto nuevo. Llamar fuera del hilo UI. */
    external fun runNumber(image: ByteArray): Double

    external fun check(image: ByteArray, compiler: Boolean): Int
}
