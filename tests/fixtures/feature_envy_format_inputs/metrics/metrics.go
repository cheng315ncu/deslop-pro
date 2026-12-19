package metrics

func Small(v int) int { return v + 1 }
func Medium(v int) int { return Small(v) * 2 }
func Large(v int) int { return Medium(v) * 3 }
func Extra(v int) int { return Large(v) * 4 }
