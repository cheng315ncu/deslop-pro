package goslop

import (
	"fmt"
	"strconv"
	"strings"
)

func validateBudget(raw string) error {
	_, err := strconv.Atoi(raw)
	return err
}

func DiscardBudget(raw string) {
	// expect: swallowed-error
	_ = validateBudget(raw)
}

func DefaultBudget(raw string) []int {
	amount, err := strconv.Atoi(raw)
	// expect: silent-fallback
	if err != nil {
		return nil
	}
	return []int{amount}
}

func ReadBudget(raw string) (int, error) {
	amount, err := strconv.Atoi(strings.TrimSpace(raw))
	// clean: swallowed-error
	// clean: silent-fallback
	if err != nil {
		return 0, fmt.Errorf("invalid budget: %w", err)
	}
	return amount, nil
}

// expect: boolean-trap
func FormatLabel(text string, uppercase, trim, bracket bool) string {
	if trim {
		text = strings.TrimSpace(text)
	}
	if uppercase {
		text = strings.ToUpper(text)
	}
	if bracket {
		return "[" + text + "]"
	}
	return text
}

// expect: boolean-trap arity=8
func RowTotal(a, b, c, d, e, f, g, h int) int {
	return a + b + c + d + e + f + g + h
}

// clean: boolean-trap
func ShortLabel(text string, trim, uppercase bool) string {
	if trim {
		text = strings.TrimSpace(text)
	}
	if uppercase {
		return strings.ToUpper(text)
	}
	return text
}

func NextRetry(retryCount, limit, increment int) int {
	// expect: parrot-comment
	// Increment retry count.
	retryCount += increment
	// clean: parrot-comment
	// The scheduler keeps one slot reserved for recovery.
	return min(retryCount, limit-1)
}
