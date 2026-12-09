package godepot

type Entry struct {
	ID     int
	Amount int
}

// expect: structural-clone group=go-ledger
func SettlePayroll(entries []Entry, limit int) []Entry {
	settled := []Entry{}
	balance := 0
	index := 0
	for index < len(entries) {
		entry := entries[index]
		index++
		switch {
		case entry.Amount == 0:
			continue
		case entry.Amount < 0:
			balance -= entry.Amount
			if balance > limit {
				return settled
			}
		default:
			net := entry.Amount - entry.Amount/5
			balance += net
			settled = append(settled, Entry{entry.ID, net})
		}
		if len(settled) >= 12 {
			break
		}
	}
	if balance == 0 {
		return nil
	}
	return settled
}

// clean: structural-clone
func PayrollCap(amount int) int {
	if amount > 900 {
		return 900
	}
	return max(amount, 0)
}
