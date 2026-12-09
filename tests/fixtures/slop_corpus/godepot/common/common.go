package common

import (
	"fmt"
	"slices"
	"strings"
)

// expect: junk-drawer
func ClampPercent(value int) int {
	return min(max(value, 0), 100)
}

func Initials(name string) string {
	var out strings.Builder
	for _, word := range strings.Fields(name) {
		out.WriteByte(word[0])
	}
	return out.String()
}

func KelvinToCelsius(kelvin float64) float64 {
	return kelvin - 273.15
}

func IsLeapYear(year int) bool {
	return (year%4 == 0 && year%100 != 0) || year%400 == 0
}

func DaysInFebruary(year int) int {
	if IsLeapYear(year) {
		return 29
	}
	return 28
}

func HexByte(value byte) string {
	return fmt.Sprintf("%02x", value)
}

func Plural(count int, noun string) string {
	if count == 1 {
		return "1 " + noun
	}
	return fmt.Sprintf("%d %ss", count, noun)
}

func Median(values []int) (int, bool) {
	if len(values) == 0 {
		return 0, false
	}
	sorted := slices.Clone(values)
	slices.Sort(sorted)
	return sorted[len(sorted)/2], true
}

func Slugify(text string) string {
	return strings.ToLower(strings.Join(strings.Fields(text), "-"))
}
