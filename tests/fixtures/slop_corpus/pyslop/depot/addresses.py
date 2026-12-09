class Address:
    def __init__(self, street: str, city: str, postcode: str, country: str) -> None:
        self._street = street.strip()
        self._city = city.strip()
        self._postcode = postcode.strip()
        self._country = country.strip()

    def street_line(self) -> str:
        return " ".join(self._street.split())

    def city_line(self) -> str:
        return f"{self._postcode.upper()} {self._city}"

    def country_code(self) -> str:
        return self._country[:2].upper()

    def is_domestic(self, home: str) -> bool:
        return self.country_code() == home
