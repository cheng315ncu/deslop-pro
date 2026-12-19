package godepot

import "example.com/slop-corpus/godepot/common"

type orderRepository struct {
	rows map[int]int
}

func (r *orderRepository) loadUnits(id int) (int, bool) {
	units, ok := r.rows[id]
	return units, ok
}

func (r *orderRepository) saveUnits(id, units int) {
	r.rows[id] = max(units, 1)
}

type orderManager struct {
	repository *orderRepository
}

func (m *orderManager) loadUnits(id int) (int, bool) {
	return m.repository.loadUnits(id)
}

// clean: pass-through-chain
func (m *orderManager) saveUnits(id, units int) {
	m.repository.saveUnits(id, units)
}

type orderService struct {
	manager *orderManager
}

// expect: pass-through-chain
func (s *orderService) loadUnits(id int) (int, bool) {
	return s.manager.loadUnits(id)
}

type OrderController struct {
	service *orderService
}

// expect: pass-through-chain
// expect: tramp-data param=id
func (c *OrderController) LoadUnits(id int) (int, bool) {
	return c.service.loadUnits(id)
}

type receiptService struct{}

func (receiptService) receiptTotal(units int) int {
	return units*3 + 1
}

type ReceiptController struct {
	service receiptService
}

// clean: pass-through-chain
func (c ReceiptController) ReceiptTotal(units int) int {
	if units == 0 {
		return 0
	}
	return c.service.receiptTotal(units)
}

type inventory struct {
	counts map[string]int
}

func (i *inventory) count(sku string) int {
	return i.counts[sku]
}

func (i *inventory) add(sku string, units int) {
	i.counts[sku] += units
}

func (i *inventory) remove(sku string, units int) bool {
	if i.counts[sku] < units {
		return false
	}
	i.counts[sku] -= units
	return true
}

func (i *inventory) fillPercent(capacity int) int {
	total := 0
	for _, count := range i.counts {
		total += count
	}
	return common.ClampPercent(total * 100 / max(capacity, 1))
}

func (i *inventory) medianCount() (int, bool) {
	counts := make([]int, 0, len(i.counts))
	for _, count := range i.counts {
		counts = append(counts, count)
	}
	return common.Median(counts)
}

// expect: thin-wrapper
type InventoryFacade struct {
	inventory *inventory
}

func (f InventoryFacade) Count(sku string) int {
	return f.inventory.count(sku)
}

func (f InventoryFacade) Add(sku string, units int) {
	f.inventory.add(sku, units)
}

func (f InventoryFacade) Remove(sku string, units int) bool {
	return f.inventory.remove(sku, units)
}

func (f InventoryFacade) FillPercent(capacity int) int {
	return f.inventory.fillPercent(capacity)
}

// clean: thin-wrapper
type Shelf struct {
	label    string
	capacity int
	stored   int
}

func (s Shelf) Label() string {
	return s.label
}

func (s Shelf) Capacity() int {
	return s.capacity
}

func (s Shelf) Stored() int {
	return s.stored
}

func (s *Shelf) Store(units int) int {
	accepted := min(units, s.capacity-s.stored)
	s.stored += accepted
	return accepted
}

func (s Shelf) FreeSpace() int {
	return max(s.capacity-s.stored, 0)
}

// clean: thin-wrapper
type Badge struct {
	name   string
	level  int
	active bool
}

func (b Badge) Name() string {
	return b.name
}

func (b Badge) Level() int {
	return b.level
}

func (b Badge) IsActive() bool {
	return b.active
}
