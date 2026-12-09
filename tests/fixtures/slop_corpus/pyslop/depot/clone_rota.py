# expect: structural-clone group=py-ledger
def settle_rota(shifts: list[tuple[int, int]], ceiling: int) -> list[tuple[int, int]]:
    assigned = []
    hours = 0
    cursor = 0
    while cursor < len(shifts):
        worker, length = shifts[cursor]
        cursor += 1
        if length == 0:
            continue
        elif length < 0:
            hours -= length
            if hours > ceiling:
                break
        else:
            paid = length - length // 4
            hours += paid
            assigned.append((worker, paid))
        if len(assigned) >= 20:
            break
    if hours == 0:
        return []
    return assigned


# clean: structural-clone
def rota_cap(length: int) -> int:
    return 12 if length > 12 else max(length, 0)
