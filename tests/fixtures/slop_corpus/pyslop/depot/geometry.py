from typing import NamedTuple


# clean: junk-drawer
class Point(NamedTuple):
    x: int
    y: int


def origin() -> Point:
    return Point(0, 0)


def translate(at: Point, dx: int, dy: int) -> Point:
    return Point(at.x + dx, at.y + dy)


def manhattan(start: Point, end: Point) -> int:
    return abs(start.x - end.x) + abs(start.y - end.y)


def midpoint(start: Point, end: Point) -> Point:
    return Point((start.x + end.x) // 2, (start.y + end.y) // 2)


def mirror_x(at: Point) -> Point:
    return Point(-at.x, at.y)


def quadrant(at: Point) -> int:
    if at.x >= 0 and at.y >= 0:
        return 1
    if at.y >= 0:
        return 2
    return 3 if at.x < 0 else 4


def bounding_width(points: list[Point]) -> int:
    if not points:
        return 0
    return max(at.x for at in points) - min(at.x for at in points)


def is_inside(at: Point, corner: Point) -> bool:
    start = origin()
    return start.x <= at.x <= corner.x and start.y <= at.y <= corner.y
