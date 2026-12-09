# expect: structural-clone group=py-ledger
def settle_payroll(entries: list[tuple[int, int]], limit: int) -> list[tuple[int, int]]:
    settled = []
    balance = 0
    index = 0
    while index < len(entries):
        employee, amount = entries[index]
        index += 1
        if amount == 0:
            continue
        elif amount < 0:
            balance -= amount
            if balance > limit:
                break
        else:
            net = amount - amount // 5
            balance += net
            settled.append((employee, net))
        if len(settled) >= 12:
            break
    if balance == 0:
        return []
    return settled


# clean: structural-clone
def payroll_cap(amount: int) -> int:
    return 900 if amount > 900 else max(amount, 0)
