package billing

import (
	"example.com/slop-corpus/godrawer"
	"example.com/slop-corpus/goreports"
)

func Bill(aisle, weight int, prices []int) (string, int, int) {
	shelf := godrawer.FormatShelf(aisle, 1)
	fee := godrawer.ParcelFee(weight)
	return shelf, fee, goreports.TaxableAmount(prices)
}

func BillLimit(prices []int) bool {
	estimate := goreports.DiscountedTotal(prices) + goreports.Tax(goreports.Subtotal(prices))
	return goreports.OverLimit(prices, estimate+100)
}
