// expect: junk-drawer
export function formatShelf(aisle: number, level: number): string {
  return `${String(aisle).padStart(2, "0")}-${level}`;
}

export function isWeekend(day: number): boolean {
  return day === 6 || day === 7;
}

export function parcelFee(weight: number): number {
  return 5 + Math.floor(weight / 10);
}

export function letterGrade(points: number): string {
  return points >= 90 ? "A" : "B";
}

export function silenceCount(samples: number[]): number {
  return samples.filter((sample) => sample === 0).length;
}

export function isPortrait(width: number, height: number): boolean {
  return height > width;
}

export function maskSeat(row: number, column: number): number {
  return (row << 8) | column;
}

export function firstWord(text: string): string {
  return text.trim().split(/\s+/, 1)[0];
}

export function trayCapacity(trays: number, slots: number): number {
  return trays * slots;
}
