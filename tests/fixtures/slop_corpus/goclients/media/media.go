package media

import (
	"fmt"

	"example.com/slop-corpus/godrawer"
	"example.com/slop-corpus/goreports"
)

func MediaSummary(samples []int, width, height int) (int, bool, int, rune) {
	return godrawer.SilenceCount(samples), godrawer.IsPortrait(width, height),
		godrawer.TrayCapacity(3, 12), godrawer.LetterGrade(95)
}

// expect: feature-envy
func RatingBudget(prices []int) string {
	total := goreports.Subtotal(prices)
	savings := goreports.Discount(total)
	levy := goreports.Tax(total)
	details := goreports.Summary(prices)
	return fmt.Sprintf("%d (%s)", total-savings+levy, details)
}

// clean: feature-envy
// expect: tramp-data param=prices
func DisplayBudget(prices []int, frames int) string {
	size := displaySize(frames)
	return fmt.Sprintf("%s: %d", size, goreports.RoundForDisplay(prices))
}

func displaySize(frames int) string {
	if frames > 50 {
		return "long"
	}
	return "short"
}
