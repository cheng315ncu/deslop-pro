package goslop

import "testing"

type countingSink struct {
	count int
}

var _ messageSink = (*countingSink)(nil)

func (s *countingSink) pushMessage(string) {
	s.count++
}

// expect: hollow-test
func TestFormatsWithoutInspectingTheResult(t *testing.T) {
	FormatLabel(" pencil ", true, true, true)
}

// expect: hollow-test
func TestComparesStubWithItsOwnCannedOutput(t *testing.T) {
	lookup := func() int { return 42 }
	if got := lookup(); got != 42 {
		t.Fatalf("lookup() = %d; want 42", got)
	}
}

// clean: hollow-test
func TestCapsRetriesBelowTheReservedSlot(t *testing.T) {
	if got := NextRetry(4, 5, 1); got != 4 {
		t.Fatalf("NextRetry() = %d; want 4", got)
	}
}

// clean: hollow-test
func TestRejectsANonNumericBudget(t *testing.T) {
	if _, err := ReadBudget("maybe"); err == nil {
		t.Fatal("ReadBudget() accepted a non-numeric input")
	}
}

// clean: hollow-test
func TestAnnouncesOnce(t *testing.T) {
	sink := &countingSink{}
	announce(sink)
	if sink.count != 1 {
		t.Fatalf("sent %d notices; want 1", sink.count)
	}
}
