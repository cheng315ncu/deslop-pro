package godrawer

import (
	"fmt"
	"strings"
)

// expect: junk-drawer
func FormatShelf(aisle, level int) string {
	return fmt.Sprintf("%02d-%d", aisle, level)
}

func IsWeekend(day int) bool {
	return day == 6 || day == 7
}

func ParcelFee(weight int) int {
	return 5 + weight/10
}

func LetterGrade(points int) rune {
	if points >= 90 {
		return 'A'
	}
	return 'B'
}

func SilenceCount(samples []int) int {
	count := 0
	for _, sample := range samples {
		if sample == 0 {
			count++
		}
	}
	return count
}

func IsPortrait(width, height int) bool {
	return height > width
}

func MaskSeat(row, column int) int {
	return row<<8 | column
}

func FirstWord(text string) string {
	words := strings.Fields(text)
	if len(words) == 0 {
		return ""
	}
	return words[0]
}

func TrayCapacity(trays, slots int) int {
	return trays * slots
}
