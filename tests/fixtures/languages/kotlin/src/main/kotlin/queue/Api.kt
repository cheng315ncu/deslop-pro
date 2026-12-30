package example.queue
import example.dispatch.dispatch

fun enqueue(depth: Int): Int = if (depth <= 0) 0 else dispatch(depth - 1)
