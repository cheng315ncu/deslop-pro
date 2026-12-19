import metrics
import reading


def same_line(v):
    reading.label(v); return f"{metrics.small(v)} {metrics.medium(v)} {metrics.large(v)} {metrics.extra(v)}"


def mixed_sources(v):
    return f"{reading.label(v)} {metrics.small(v)} {metrics.medium(v)} {metrics.large(v)} {metrics.extra(v)}"
