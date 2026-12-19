package inputs

import (
	"fmt"

	"example.com/format-inputs/metrics"
	"example.com/format-inputs/reading"
)

func SameLine(v int) string {
	reading.Label(v); return fmt.Sprintf("%d %d %d %d", metrics.Small(v), metrics.Medium(v), metrics.Large(v), metrics.Extra(v))
}

func MixedSources(v int) string {
	return fmt.Sprintf("%d %d %d %d %d", reading.Label(v), metrics.Small(v), metrics.Medium(v), metrics.Large(v), metrics.Extra(v))
}
