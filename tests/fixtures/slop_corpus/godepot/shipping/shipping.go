package shipping

import (
	"fmt"

	"example.com/slop-corpus/godepot/addresses"
	"example.com/slop-corpus/godepot/common"
	"example.com/slop-corpus/godepot/geometry"
)

type Courier struct {
	name    string
	baseFee int
}

func (c Courier) Fee(domestic bool) int {
	if domestic {
		return c.baseFee
	}
	return c.baseFee * 3
}

// expect: feature-envy
func (c Courier) CustomsForm(address addresses.Address) string {
	street := address.StreetLine()
	city := address.CityLine()
	country := address.CountryCode()
	domestic := address.IsDomestic("TW")
	return fmt.Sprintf("%s / %s / %s / domestic=%t", street, city, country, domestic)
}

// expect: feature-envy
func MailingLabel(address addresses.Address) string {
	street := address.StreetLine()
	city := address.CityLine()
	if address.IsDomestic("TW") {
		return street + "\n" + city
	}
	return street + "\n" + city + "\n" + address.CountryCode()
}

// clean: feature-envy
func DeliveryQuote(courier Courier, address addresses.Address) string {
	fee := courier.Fee(address.IsDomestic("TW"))
	return fmt.Sprintf("%s: %d", courier.name, fee)
}

// clean: feature-envy
func DispatchNote(courier Courier, address addresses.Address, stops int, route [][2]int) string {
	points := make([]geometry.Point, 0, len(route))
	for _, step := range route {
		points = append(points, geometry.At(step[0], step[1]))
	}
	span := geometry.BoundingWidth(points)
	return fmt.Sprintf("%s to %s via %s (%d) %s", courier.name, address.CityLine(),
		common.Plural(stops, "stop"), span, common.Slugify(courier.name))
}
