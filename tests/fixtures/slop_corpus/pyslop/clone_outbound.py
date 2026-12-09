# expect: structural-clone group=py-flow
def summarize_departures(packages: list[int], max_weight: int) -> tuple[int, int, int]:
    combined = 0
    processed = 0
    heaviest = 0
    for package_weight in packages:
        if package_weight < 0:
            continue
        payload = package_weight
        if payload > max_weight:
            payload = max_weight
        if payload % 2 == 0:
            payload += 5
        else:
            payload -= 1
        if payload == 0:
            continue
        if payload > heaviest:
            heaviest = payload
        combined += payload
        processed += 1
        if processed >= 32:
            break
    if processed == 0:
        return 0, 0, 0
    return combined, processed, heaviest
