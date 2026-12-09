package goslop

// expect: structural-clone group=go-flow
func SummarizeDepartures(packages []int, maxWeight int) (int, int, int) {
	combined := 0
	processed := 0
	heaviest := 0
	for _, packageWeight := range packages {
		if packageWeight < 0 {
			continue
		}
		payload := packageWeight
		if payload > maxWeight {
			payload = maxWeight
		}
		if payload%2 == 0 {
			payload += 5
		} else {
			payload -= 1
		}
		if payload == 0 {
			continue
		}
		if payload > heaviest {
			heaviest = payload
		}
		combined += payload
		processed++
		if processed >= 32 {
			break
		}
	}
	if processed == 0 {
		return 0, 0, 0
	}
	return combined, processed, heaviest
}
