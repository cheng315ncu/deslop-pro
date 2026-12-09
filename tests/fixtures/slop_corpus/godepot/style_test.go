package godepot

import (
	"slices"
	"testing"
)

// expect: hollow-test
func TestBuildsAnExportJob(t *testing.T) {
	_ = NewExportJob("daily", true, false, false)
}

// expect: hollow-test
func TestPrintsThePlannedExport(t *testing.T) {
	t.Log(PlanExport("daily", ExportFlags{DryRun: true}))
}

// clean: hollow-test
func TestPlansEachFlagCombination(t *testing.T) {
	cases := []struct {
		flags ExportFlags
		want  string
	}{
		{ExportFlags{}, "daily"},
		{ExportFlags{DryRun: true}, "daily (dry run)"},
	}
	for _, tc := range cases {
		if got := PlanExport("daily", tc.flags); got != tc.want {
			t.Errorf("PlanExport(%+v) = %q; want %q", tc.flags, got, tc.want)
		}
	}
}

// clean: hollow-test
func TestQueuesLargeOrdersWithoutReview(t *testing.T) {
	queue, due := QueueOrder(nil, 7, 900)
	if due != 0 || !slices.Equal(queue, []int{7}) {
		t.Fatalf("QueueOrder() = %v, %d; want [7], 0", queue, due)
	}
}
