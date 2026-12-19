package goslop

import "strings"

// expect: pass-through-chain
// expect: tramp-data param=units
func OrderPrice(units int) int {
	return priceService(units)
}

// expect: pass-through-chain
func priceService(units int) int {
	return priceManager(units)
}

func priceManager(units int) int {
	return currentPrice(units)
}

// clean: pass-through-chain
func SmallOrderPrice(units int) int {
	return min(max(units, 1), 5) * 4
}

type ticket struct {
	labelText string
}

func (t ticket) label() string {
	return strings.ToUpper(t.labelText)
}

// expect: thin-wrapper
type TicketView struct {
	ticket ticket
	number int
	owner  string
	open   bool
}

func (v TicketView) Number() int {
	return v.number
}

func (v TicketView) Owner() string {
	return v.owner
}

func (v TicketView) IsOpen() bool {
	return v.open
}

func (v TicketView) Label() string {
	return v.ticket.label()
}

// clean: thin-wrapper
type TimeBudget struct {
	balance int
	cap     int
}

func (b TimeBudget) Remaining() int {
	return b.balance
}

func (b TimeBudget) Cap() int {
	return b.cap
}

func (b *TimeBudget) Reserve(minutes int) bool {
	if minutes > b.balance {
		return false
	}
	b.balance -= minutes
	return true
}

func (b *TimeBudget) Restore(minutes int) {
	b.balance = min(b.balance+minutes, b.cap)
}

type PrintOptions struct {
	Copies    int
	PageCount int
}

// expect: tramp-data param=options
func PrintDraft(options PrintOptions, title string) int {
	subject := strings.TrimSpace(title)
	return draftService(subject, options)
}

func draftService(title string, options PrintOptions) int {
	label := strings.ToUpper(title)
	return enqueueDraft(options, label)
}

func enqueueDraft(options PrintOptions, label string) int {
	hasLabel := len(label) > 0
	return countSheets(hasLabel, options)
}

func countSheets(hasLabel bool, options PrintOptions) int {
	if !hasLabel {
		return 0
	}
	return options.Copies * options.PageCount
}

// clean: tramp-data
func PrintProof(options PrintOptions) int {
	duplex := options.PageCount > 1
	return countSheets(duplex, options)
}
