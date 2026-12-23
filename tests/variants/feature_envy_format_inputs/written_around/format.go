package inputs

import (
	"fmt"

	"example.com/format-inputs/metrics"
	"example.com/format-inputs/reading"
)

func Commented(v int) string {
	return ( // Shown in the status bar.
		fmt.Sprintf("%d %d %d %d %d", reading.Label(v), metrics.Small(v), metrics.Medium(v), metrics.Large(v), metrics.Extra(v)))
}

func Stored(v int) string {
	label := reading.Label(v)
	small := metrics.Small(v)
	medium := metrics.Medium(v)
	large := metrics.Large(v)
	extra := metrics.Extra(v)
	return fmt.Sprintf("%d %d %d %d %d", label, small, medium, large, extra)
}

func Decided(v int) string {
	label := reading.Label(v)
	small := metrics.Small(v)
	medium := metrics.Medium(v)
	large := metrics.Large(v)
	extra := metrics.Extra(v)
	if small+medium > large+extra {
		return ""
	}
	return fmt.Sprintf("%d %d %d %d %d", label, small, medium, large, extra)
}
