// clean: junk-drawer
export class Point {
  readonly x: number;
  readonly y: number;

  constructor(x: number, y: number) {
    this.x = x;
    this.y = y;
  }
}

export function origin(): Point {
  return new Point(0, 0);
}

export function translate(at: Point, dx: number, dy: number): Point {
  return new Point(at.x + dx, at.y + dy);
}

export function manhattan(start: Point, end: Point): number {
  return Math.abs(start.x - end.x) + Math.abs(start.y - end.y);
}

export function midpoint(start: Point, end: Point): Point {
  return new Point(Math.trunc((start.x + end.x) / 2), Math.trunc((start.y + end.y) / 2));
}

export function mirrorX(at: Point): Point {
  return new Point(-at.x, at.y);
}

export function quadrant(at: Point): number {
  if (at.x >= 0 && at.y >= 0) return 1;
  if (at.y >= 0) return 2;
  return at.x < 0 ? 3 : 4;
}

export function boundingWidth(points: Point[]): number {
  if (points.length === 0) return 0;
  const xs = points.map((at) => at.x);
  return Math.max(...xs) - Math.min(...xs);
}

export function isInside(at: Point, corner: Point): boolean {
  const start = origin();
  return start.x <= at.x && at.x <= corner.x && start.y <= at.y && at.y <= corner.y;
}
