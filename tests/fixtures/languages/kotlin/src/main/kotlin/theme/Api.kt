package example.theme
import example.screen.draw

fun color(depth: Int): Int = if (depth <= 0) 0 else 1
