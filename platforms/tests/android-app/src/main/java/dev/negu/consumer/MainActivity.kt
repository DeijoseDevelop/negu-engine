package dev.negu.consumer

import android.app.Activity
import android.os.Bundle
import android.util.Log
import android.widget.TextView
import dev.negu.Negu

class MainActivity : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val output = TextView(this)
        setContentView(output)
        val variant = BuildConfig.FLAVOR
        Thread {
            val control = assets.open("control.nbc").use { it.readBytes() }
            val number = assets.open("number.nbc").use { it.readBytes() }
            check(NativeConsumers.peer() == 42)
            check(NativeConsumers.run(number, variant == "compiler"))
            repeat(100) {
                check(Negu.check(control, variant == "compiler") == 0)
            }
            val rejected = try {
                Negu.runNumber(number.copyOf(1))
                false
            } catch (_: IllegalStateException) {
                true
            }
            check(rejected && Negu.runNumber(number) == 42.0)
            check(NativeConsumers.peer() == 42)
            val result = "OK $variant 100/100 42"
            Log.i("NeguPortable", result)
            runOnUiThread { output.text = result }
        }.start()
    }
}
