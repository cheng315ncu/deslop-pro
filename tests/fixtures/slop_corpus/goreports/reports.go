package goreports

import "fmt"

// clean: junk-drawer
func Subtotal(prices []int) int {
	amount := 0
	for _, price := range prices {
		amount += price
	}
	return amount
}

func Discount(total int) int {
	return total / 5
}

func Tax(total int) int {
	return total / 10
}

func DiscountedTotal(prices []int) int {
	amount := Subtotal(prices)
	return amount - Discount(amount)
}

func TaxableAmount(prices []int) int {
	amount := DiscountedTotal(prices)
	return amount + Tax(amount)
}

func Average(prices []int) int {
	if len(prices) == 0 {
		return 0
	}
	return Subtotal(prices) / len(prices)
}

// expect: tramp-data param=prices
func OverLimit(prices []int, limit int) bool {
	return TaxableAmount(prices) > limit
}

func RoundForDisplay(prices []int) int {
	return (TaxableAmount(prices) + 9) / 10 * 10
}

func Summary(prices []int) string {
	return fmt.Sprintf("average %d total %d", Average(prices), RoundForDisplay(prices))
}
