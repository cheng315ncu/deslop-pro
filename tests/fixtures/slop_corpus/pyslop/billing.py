from . import drawer, reports


# expect: tramp-data param=prices
def bill(aisle: int, weight: int, prices: list[int]) -> tuple[str, int, int]:
    shelf = drawer.format_shelf(aisle, 1)
    fee = drawer.parcel_fee(weight)
    return shelf, fee, reports.taxable_amount(prices)


# expect: feature-envy
def bill_limit(prices: list[int]) -> bool:
    estimate = reports.discounted_total(prices) + reports.tax(reports.subtotal(prices))
    return reports.over_limit(prices, estimate + 100)
