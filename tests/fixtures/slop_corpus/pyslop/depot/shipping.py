from . import common, geometry
from .addresses import Address


class Courier:
    def __init__(self, name: str, base_fee: int) -> None:
        self.name = name
        self._base_fee = base_fee

    def fee(self, domestic: bool) -> int:
        return self._base_fee if domestic else self._base_fee * 3

    # expect: feature-envy
    def customs_form(self, address: Address) -> str:
        street = address.street_line()
        city = address.city_line()
        country = address.country_code()
        domestic = address.is_domestic("TW")
        return f"{street} / {city} / {country} / domestic={domestic}"


# expect: feature-envy
def mailing_label(address: Address) -> str:
    street = address.street_line()
    city = address.city_line()
    if address.is_domestic("TW"):
        return f"{street}\n{city}"
    return f"{street}\n{city}\n{address.country_code()}"


# clean: feature-envy
def delivery_quote(courier: Courier, address: Address) -> str:
    fee = courier.fee(address.is_domestic("TW"))
    return f"{courier.name}: {fee}"


# clean: feature-envy
def dispatch_note(courier: Courier, address: Address, stops: int, route: list[tuple[int, int]]) -> str:
    points = [geometry.Point(x, y) for x, y in route]
    span = geometry.bounding_width(points)
    return (
        f"{courier.name} to {address.city_line()} via {common.plural(stops, 'stop')} "
        f"({span}) {common.slugify(courier.name)}"
    )
