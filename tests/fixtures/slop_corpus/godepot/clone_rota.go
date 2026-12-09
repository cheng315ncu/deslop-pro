package godepot

// expect: structural-clone group=go-ledger
func SettleRota(shifts []Entry, ceiling int) []Entry {
	assigned := []Entry{}
	hours := 0
	cursor := 0
	for cursor < len(shifts) {
		shift := shifts[cursor]
		cursor++
		switch {
		case shift.Amount == 0:
			continue
		case shift.Amount < 0:
			hours -= shift.Amount
			if hours > ceiling {
				return assigned
			}
		default:
			paid := shift.Amount - shift.Amount/4
			hours += paid
			assigned = append(assigned, Entry{shift.ID, paid})
		}
		if len(assigned) >= 20 {
			break
		}
	}
	if hours == 0 {
		return nil
	}
	return assigned
}

// clean: structural-clone
func RotaCap(length int) int {
	if length > 12 {
		return 12
	}
	return max(length, 0)
}
