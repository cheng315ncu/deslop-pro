package godepot

import (
	"errors"
	"fmt"
	"io/fs"
	"log"
	"os"
	"strconv"
	"strings"
)

func SaveSnapshot(path, body string) {
	// expect: swallowed-error
	_ = os.WriteFile(path, []byte(body), 0o644)
}

func LogSnapshot(path, body string) {
	err := os.WriteFile(path, []byte(body), 0o644)
	// expect: swallowed-error
	if err != nil {
		log.Printf("snapshot failed: %v", err)
	}
}

func SnapshotVersionOrZero(text string) int {
	// expect: swallowed-error
	version, _ := strconv.Atoi(strings.TrimSpace(text))
	return version
}

func StoreSnapshot(path, body string) error {
	err := os.WriteFile(path, []byte(body), 0o644)
	// clean: swallowed-error
	if err != nil {
		return fmt.Errorf("snapshot %s: %w", path, err)
	}
	return nil
}

func SnapshotLines(path string) []string {
	data, err := os.ReadFile(path)
	// expect: silent-fallback
	if err != nil {
		return []string{}
	}
	return strings.Split(string(data), "\n")
}

func SnapshotOwners(path string) map[string]int {
	data, err := os.ReadFile(path)
	// expect: silent-fallback
	if err != nil {
		return map[string]int{}
	}
	return map[string]int{string(data): 1}
}

func SnapshotTitle(path string) string {
	data, err := os.ReadFile(path)
	// expect: silent-fallback
	if err != nil {
		return ""
	}
	return strings.TrimSpace(string(data))
}

func ShelfStock(stock map[string]int, sku string) int {
	count, ok := stock[sku]
	// clean: silent-fallback
	if !ok {
		return 0
	}
	return count
}

func SnapshotExists(path string) (bool, error) {
	_, err := os.Stat(path)
	// clean: swallowed-error
	// clean: silent-fallback
	if errors.Is(err, fs.ErrNotExist) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	return true, nil
}
