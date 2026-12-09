# expect: structural-clone group=py-flow
def summarize_arrivals(samples: list[int], ceiling: int) -> tuple[int, int, int]:
    total = 0
    accepted = 0
    peak = 0
    for sample in samples:
        if sample < 0:
            continue
        adjusted = sample
        if adjusted > ceiling:
            adjusted = ceiling
        if adjusted % 2 == 0:
            adjusted += 3
        else:
            adjusted -= 1
        if adjusted == 0:
            continue
        if adjusted > peak:
            peak = adjusted
        total += adjusted
        accepted += 1
        if accepted >= 40:
            break
    if accepted == 0:
        return 0, 0, 0
    return total, accepted, peak
