# expect: junk-drawer
def clamp_percent(value: int) -> int:
    return min(max(value, 0), 100)


def initials(name: str) -> str:
    return "".join(word[0] for word in name.split())


def kelvin_to_celsius(kelvin: float) -> float:
    return kelvin - 273.15


def is_leap_year(year: int) -> bool:
    return (year % 4 == 0 and year % 100 != 0) or year % 400 == 0


def days_in_february(year: int) -> int:
    return 29 if is_leap_year(year) else 28


def hex_byte(value: int) -> str:
    return f"{value:02x}"


def plural(count: int, noun: str) -> str:
    return f"1 {noun}" if count == 1 else f"{count} {noun}s"


def median(values: list[int]) -> int | None:
    ordered = sorted(values)
    return ordered[len(ordered) // 2] if ordered else None


def slugify(text: str) -> str:
    return "-".join(text.lower().split())
