package androidx.test.platform.app

import java.io.File

object InstrumentationRegistry {
    fun getInstrumentation() = this
    val context get() = this
    val assets get() = this
    fun open(name: String) = File("target/portable/fixtures", name).inputStream()
}
