# clean: junk-drawer
def subtotal(prices: list[int]) -> int:
    return sum(prices)


def discount(total: int) -> int:
    return total // 5


def tax(total: int) -> int:
    return total // 10


def discounted_total(prices: list[int]) -> int:
    amount = subtotal(prices)
    return amount - discount(amount)


def taxable_amount(prices: list[int]) -> int:
    amount = discounted_total(prices)
    return amount + tax(amount)


def average(prices: list[int]) -> int:
    return subtotal(prices) // len(prices) if prices else 0


# expect: tramp-data param=prices
def over_limit(prices: list[int], limit: int) -> bool:
    return taxable_amount(prices) > limit


def round_for_display(prices: list[int]) -> int:
    return (taxable_amount(prices) + 9) // 10 * 10


def summary(prices: list[int]) -> str:
    return f"average {average(prices)} total {round_for_display(prices)}"
