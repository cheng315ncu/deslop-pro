package example.screen
import example.theme.color

fun draw(depth: Int): Int = if (depth <= 0) 0 else color(depth - 1)
