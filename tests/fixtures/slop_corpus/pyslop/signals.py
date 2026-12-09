def discard_budget(raw: str) -> None:
    try:
        int(raw)
    # expect: swallowed-error
    except Exception:
        pass


def log_budget(raw: str) -> None:
    try:
        int(raw)
    # expect: swallowed-error
    except Exception as error:
        print(error)


def default_budget(raw: str) -> list[int]:
    try:
        return [int(raw)]
    # expect: silent-fallback
    except Exception:
        return []


def default_station(raw: str) -> int | None:
    try:
        return int(raw)
    # expect: silent-fallback
    except:
        return None


def read_budget(raw: str) -> int:
    try:
        return int(raw.strip())
    # clean: swallowed-error
    # clean: silent-fallback
    except ValueError as cause:
        raise ValueError("invalid budget") from cause


def is_numeric(raw: str) -> bool:
    try:
        int(raw)
    # clean: silent-fallback
    except ValueError:
        return False
    return True


# expect: boolean-trap
def format_label(text: str, uppercase: bool, trim: bool, bracket: bool) -> str:
    label = text.strip() if trim else text
    if uppercase:
        label = label.upper()
    return f"[{label}]" if bracket else label


# expect: boolean-trap arity=8
def row_total(a: int, b: int, c: int, d: int, e: int, f: int, g: int, h: int) -> int:
    return a + b + c + d + e + f + g + h


# clean: boolean-trap
def short_label(text: str, trim: bool, uppercase: bool) -> str:
    label = text.strip() if trim else text
    return label.upper() if uppercase else label


def next_retry(retry_count: int, limit: int, increment: int = 1) -> int:
    # expect: parrot-comment
    # Increment retry count.
    retry_count += increment
    # clean: parrot-comment
    # The scheduler keeps one slot reserved for recovery.
    return min(retry_count, limit - 1)
