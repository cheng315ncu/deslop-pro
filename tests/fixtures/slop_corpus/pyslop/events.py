from . import drawer, reports


def event(day: int, row: int, label: str) -> tuple[bool, int, str]:
    return drawer.is_weekend(day), drawer.mask_seat(row, 2), drawer.first_word(label)


def event_budget(prices: list[int]) -> tuple[int, int]:
    return reports.discount(reports.subtotal(prices)), reports.average(prices)
