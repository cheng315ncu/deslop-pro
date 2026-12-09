// clean: junk-drawer
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Point {
    x: i32,
    y: i32,
}

pub(crate) fn point(x: i32, y: i32) -> Point {
    Point { x, y }
}

pub(crate) fn origin() -> Point {
    point(0, 0)
}

pub(crate) fn translate(at: Point, dx: i32, dy: i32) -> Point {
    point(at.x + dx, at.y + dy)
}

pub(crate) fn manhattan(from: Point, to: Point) -> i32 {
    (from.x - to.x).abs() + (from.y - to.y).abs()
}

pub(crate) fn midpoint(from: Point, to: Point) -> Point {
    point((from.x + to.x) / 2, (from.y + to.y) / 2)
}

pub(crate) fn mirror_x(at: Point) -> Point {
    point(-at.x, at.y)
}

pub(crate) fn quadrant(at: Point) -> u8 {
    match (at.x >= 0, at.y >= 0) {
        (true, true) => 1,
        (false, true) => 2,
        (false, false) => 3,
        (true, false) => 4,
    }
}

pub(crate) fn bounding_width(points: &[Point]) -> i32 {
    let xs = points.iter().map(|at| at.x);
    xs.clone().max().unwrap_or(0) - xs.min().unwrap_or(0)
}

pub(crate) fn is_inside(at: Point, corner: Point) -> bool {
    let from = origin();
    (from.x..=corner.x).contains(&at.x) && (from.y..=corner.y).contains(&at.y)
}
