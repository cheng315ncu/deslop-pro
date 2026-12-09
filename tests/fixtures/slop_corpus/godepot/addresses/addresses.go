package addresses

import (
	"fmt"
	"strings"
)

type Address struct {
	street   string
	city     string
	postcode string
	country  string
}

func New(street, city, postcode, country string) Address {
	return Address{
		street:   strings.TrimSpace(street),
		city:     strings.TrimSpace(city),
		postcode: strings.TrimSpace(postcode),
		country:  strings.TrimSpace(country),
	}
}

func (a Address) StreetLine() string {
	return strings.Join(strings.Fields(a.street), " ")
}

func (a Address) CityLine() string {
	return fmt.Sprintf("%s %s", strings.ToUpper(a.postcode), a.city)
}

func (a Address) CountryCode() string {
	code := a.country
	if len(code) > 2 {
		code = code[:2]
	}
	return strings.ToUpper(code)
}

func (a Address) IsDomestic(home string) bool {
	return a.CountryCode() == home
}
