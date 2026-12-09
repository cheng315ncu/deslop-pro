package geometry

// clean: junk-drawer
type Point struct {
	x int
	y int
}

func At(x, y int) Point {
	return Point{x: x, y: y}
}

func Origin() Point {
	return At(0, 0)
}

func Translate(at Point, dx, dy int) Point {
	return At(at.x+dx, at.y+dy)
}

func Manhattan(from, to Point) int {
	return abs(from.x-to.x) + abs(from.y-to.y)
}

func Midpoint(from, to Point) Point {
	return At((from.x+to.x)/2, (from.y+to.y)/2)
}

func MirrorX(at Point) Point {
	return At(-at.x, at.y)
}

func Quadrant(at Point) int {
	switch {
	case at.x >= 0 && at.y >= 0:
		return 1
	case at.y >= 0:
		return 2
	case at.x < 0:
		return 3
	default:
		return 4
	}
}

func BoundingWidth(points []Point) int {
	if len(points) == 0 {
		return 0
	}
	low, high := points[0].x, points[0].x
	for _, at := range points[1:] {
		low, high = min(low, at.x), max(high, at.x)
	}
	return high - low
}

func IsInside(at, corner Point) bool {
	from := Origin()
	return from.x <= at.x && at.x <= corner.x && from.y <= at.y && at.y <= corner.y
}

func abs(value int) int {
	if value < 0 {
		return -value
	}
	return value
}
