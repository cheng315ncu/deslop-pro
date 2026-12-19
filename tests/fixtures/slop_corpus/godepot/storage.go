package godepot

import (
	"strings"

	"example.com/slop-corpus/godepot/common"
	"example.com/slop-corpus/godepot/geometry"
)

// expect: speculative-abstraction
type repository[T any] interface {
	find(id int) (T, bool)
	insert(id int, value T)
}

type memoryRepository[T any] struct {
	rows map[int]T
}

var _ repository[string] = (*memoryRepository[string])(nil)

func (r *memoryRepository[T]) find(id int) (T, bool) {
	value, ok := r.rows[id]
	return value, ok
}

func (r *memoryRepository[T]) insert(id int, value T) {
	r.rows[id] = value
}

func rememberName(store repository[string], id int, name string) bool {
	store.insert(id, strings.TrimSpace(name))
	_, ok := store.find(id)
	return ok
}

func RememberGuest(id int, name string) bool {
	return rememberName(&memoryRepository[string]{rows: map[int]string{}}, id, name)
}

// clean: speculative-abstraction
type weighted interface {
	weight() int
}

type parcel struct {
	grams int
}

type pallet struct {
	parcels    []parcel
	frameGrams int
}

func (p parcel) weight() int {
	return p.grams
}

func (p pallet) weight() int {
	total := p.frameGrams
	for _, item := range p.parcels {
		total += item.weight()
	}
	return total
}

func heaviest(items ...weighted) int {
	best := 0
	for _, item := range items {
		best = max(best, item.weight())
	}
	return best
}

func HeaviestLoad(parcelGrams, frameGrams int) int {
	box := parcel{grams: parcelGrams}
	return heaviest(box, pallet{parcels: []parcel{box}, frameGrams: frameGrams})
}

// clean: speculative-abstraction
type Clock interface {
	Now() int
}

type fixedClock struct {
	at int
}

func (c fixedClock) Now() int {
	return c.at
}

func StartingClock() Clock {
	return fixedClock{at: 9}
}

func FebruarySlots(year int) (bool, int) {
	return common.IsLeapYear(year), common.DaysInFebruary(year)
}

// expect: feature-envy
func ShiftedBay(x, y int) int {
	moved := geometry.Translate(geometry.At(x, y), 2, -1)
	return geometry.Quadrant(geometry.MirrorX(moved))
}
