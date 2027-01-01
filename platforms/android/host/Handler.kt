// Sólo para la JVM de Linux. Ofrece una cola FIFO por hilo, sin simular el ciclo Android.
package android.os

import java.util.concurrent.LinkedBlockingQueue

class HandlerThread(name: String) : Thread(name) {
    val looper = LinkedBlockingQueue<Runnable>()
    private val stopTask = Runnable {}

    override fun run() {
        while (true) {
            val task = looper.take()
            if (task === stopTask) return
            task.run()
        }
    }

    fun quitSafely() = looper.add(stopTask)
}

class Handler(private val queue: LinkedBlockingQueue<Runnable>) {
    fun post(task: Runnable) = queue.add(task)
}
