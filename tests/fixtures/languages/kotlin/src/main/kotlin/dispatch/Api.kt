package example.dispatch
import example.queue.enqueue

fun dispatch(depth: Int): Int = if (depth <= 0) 0 else enqueue(depth - 1)
