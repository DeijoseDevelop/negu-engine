package dev.negu

import org.junit.Assert.*
import org.junit.Test
import androidx.test.platform.app.InstrumentationRegistry
class NeguTest {
    @Test fun testPortable() {
        val assets = InstrumentationRegistry.getInstrumentation().context.assets
        val control = assets.open("control.nbc").use { it.readBytes() }
        repeat(100) { assertEquals(0, Negu.check(control, BuildConfig.HAS_COMPILER)) }
        val number = assets.open("number.nbc").use { it.readBytes() }
        assertEquals(42.0, Negu.runNumber(number), 0.0)
        try {
            Negu.runNumber(number.copyOf(1))
            fail("Se aceptó una imagen truncada")
        } catch (_: IllegalStateException) {
            assertEquals(42.0, Negu.runNumber(number), 0.0)
        }
    }
}
