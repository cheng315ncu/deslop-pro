package goslop

// clean: structural-clone
func SummarizeReviews(scores []int, maximum int) (int, int, int) {
	points := 0
	rated := 0
	highest := 0
	for _, score := range scores {
		if score < 0 {
			continue
		}
		capped := score
		if capped > maximum {
			capped = maximum
		}
		if capped%2 == 0 {
			capped += 3
		} else {
			capped -= 1
		}
		highest = max(highest, capped)
		points += capped
		rated++
		if rated >= 40 {
			return points, rated, highest
		}
	}
	if rated == 0 {
		return 0, 0, 0
	}
	return points, rated, highest
}
