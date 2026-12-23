import metrics
import reading
from metrics import small, medium, large, extra
from reading import label


def commented(v):
    return (
        # Shown in the status bar.
        f"{label(v)} {small(v)} {medium(v)} {large(v)} {extra(v)}"
    )


def stored(v):
    label = reading.label(v)
    small = metrics.small(v)
    medium = metrics.medium(v)
    large = metrics.large(v)
    extra = metrics.extra(v)
    return f"{label} {small} {medium} {large} {extra}"


def decided(v):
    a = label(v)
    s = small(v)
    m = medium(v)
    g = large(v)
    e = extra(v)
    if s + m > g + e:
        return ""
    return f"{a} {s} {m} {g} {e}"
