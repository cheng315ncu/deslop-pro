package godepot

import (
	"fmt"

	"example.com/slop-corpus/godepot/common"
	"example.com/slop-corpus/godepot/geometry"
)

type ExportJob struct {
	name    string
	dryRun  bool
	force   bool
	verbose bool
	origin  [3]int
}

// expect: boolean-trap
func NewExportJob(name string, dryRun bool, force bool, verbose bool) *ExportJob {
	return &ExportJob{name: name, dryRun: dryRun, force: force, verbose: verbose}
}

// clean: boolean-trap
func (j *ExportJob) Place(x, y, z, w, h, d, scale int) {
	j.origin = [3]int{x*scale + w, y*scale + h, z*scale + d}
}

func (j *ExportJob) Describe() string {
	text := common.Slugify(j.name)
	if j.dryRun {
		text += " (dry run)"
	}
	if j.force {
		text += " (forced)"
	}
	if j.verbose {
		text += " (verbose)"
	}
	return text
}

type ExportFlags struct {
	DryRun bool
	Force  bool
}

// clean: boolean-trap
func PlanExport(name string, flags ExportFlags) string {
	switch {
	case flags.DryRun:
		return name + " (dry run)"
	case flags.Force:
		return name + " (forced)"
	default:
		return name
	}
}

func QueueOrder(queue []int, order, totalPrice int) ([]int, int) {
	// expect: parrot-comment
	// Append order to queue.
	queue = append(queue, order)
	// clean: parrot-comment
	// Orders above 500 skip review because finance settles them by hand.
	if totalPrice > 500 {
		return queue, 0
	}
	// expect: parrot-comment
	// Return the queue and total price.
	return queue, totalPrice
}

func HoldOrder(queue []int, order int, fileHandle []byte) ([]int, []byte) {
	// clean: parrot-comment
	// Queue order before charging so a declined card can be retried.
	queue = append(queue, order)
	// expect: parrot-comment
	// Clear the file handle.
	clear(fileHandle)
	return queue, fileHandle
}

// clean: feature-envy
func SensorReadout(kelvin float64, channel byte, cornerX, cornerY int) string {
	start := geometry.Origin()
	far := geometry.At(cornerX, cornerY)
	centre := geometry.Midpoint(start, far)
	return fmt.Sprintf("%.1fC ch%s d=%d inside=%t",
		common.KelvinToCelsius(kelvin), common.HexByte(channel),
		geometry.Manhattan(start, far), geometry.IsInside(centre, far))
}
