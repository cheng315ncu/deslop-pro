from . import drawer, reports


def media_summary(samples: list[int], width: int, height: int) -> tuple[int, bool, int, str]:
    return (
        drawer.silence_count(samples),
        drawer.is_portrait(width, height),
        drawer.tray_capacity(3, 12),
        drawer.letter_grade(95),
    )


# expect: feature-envy
def rating_budget(prices: list[int]) -> str:
    total = reports.subtotal(prices)
    savings = reports.discount(total)
    levy = reports.tax(total)
    details = reports.summary(prices)
    return f"{total - savings + levy} ({details})"


# clean: feature-envy
# expect: tramp-data param=prices
def display_budget(prices: list[int], frames: int) -> str:
    size = _display_size(frames)
    return f"{size}: {reports.round_for_display(prices)}"


def _display_size(frames: int) -> str:
    return "long" if frames > 50 else "short"
