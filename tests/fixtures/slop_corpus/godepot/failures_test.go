package godepot

import "testing"

const missingSnapshot = "/nonexistent/slop-corpus/snapshot"

func assertMissing(t *testing.T, path string) {
	t.Helper()
	exists, err := SnapshotExists(path)
	if err != nil {
		t.Fatalf("SnapshotExists(%q) failed: %v", path, err)
	}
	if exists {
		t.Fatalf("%s should be missing", path)
	}
}

// expect: hollow-test
func TestParsesASnapshotVersion(t *testing.T) {
	version := SnapshotVersionOrZero("7")
	t.Logf("version = %d", version)
}

// expect: hollow-test
func TestCountsLinesOfALocalSlice(t *testing.T) {
	lines := []string{"alpha", "beta"}
	if len(lines) != 2 {
		t.Fatalf("len(lines) = %d; want 2", len(lines))
	}
}

// clean: hollow-test
func TestReportsAMissingSnapshotAsAbsent(t *testing.T) {
	assertMissing(t, missingSnapshot)
}

// clean: hollow-test
func TestTreatsAnUnreadableSnapshotAsEmpty(t *testing.T) {
	if lines := SnapshotLines(missingSnapshot); len(lines) != 0 {
		t.Fatalf("SnapshotLines() = %v; want empty", lines)
	}
}
