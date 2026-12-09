# expect: junk-drawer
def format_shelf(aisle: int, level: int) -> str:
    return f"{aisle:02}-{level}"


def is_weekend(day: int) -> bool:
    return day in (6, 7)


def parcel_fee(weight: int) -> int:
    return 5 + weight // 10


def letter_grade(points: int) -> str:
    return "A" if points >= 90 else "B"


def silence_count(samples: list[int]) -> int:
    return samples.count(0)


def is_portrait(width: int, height: int) -> bool:
    return height > width


def mask_seat(row: int, column: int) -> int:
    return (row << 8) | column


def first_word(text: str) -> str:
    return text.split(maxsplit=1)[0] if text.strip() else ""


def tray_capacity(trays: int, slots: int) -> int:
    return trays * slots
