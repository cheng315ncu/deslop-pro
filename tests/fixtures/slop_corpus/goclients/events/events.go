package events

import (
	"example.com/slop-corpus/godrawer"
	"example.com/slop-corpus/goreports"
)

func Event(day, row int, label string) (bool, int, string) {
	return godrawer.IsWeekend(day), godrawer.MaskSeat(row, 2), godrawer.FirstWord(label)
}

func EventBudget(prices []int) (int, int) {
	return goreports.Discount(goreports.Subtotal(prices)), goreports.Average(prices)
}
