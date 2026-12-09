// expect: junk-drawer
export function clampPercent(value: number): number {
  return Math.min(Math.max(value, 0), 100);
}

export function initials(name: string): string {
  return name.split(/\s+/).filter(Boolean).map((word) => word[0]).join("");
}

export function kelvinToCelsius(kelvin: number): number {
  return kelvin - 273.15;
}

export function isLeapYear(year: number): boolean {
  return (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
}

export function daysInFebruary(year: number): number {
  return isLeapYear(year) ? 29 : 28;
}

export function hexByte(value: number): string {
  return value.toString(16).padStart(2, "0");
}

export function plural(count: number, noun: string): string {
  return count === 1 ? `1 ${noun}` : `${count} ${noun}s`;
}

export function median(values: number[]): number | undefined {
  const ordered = [...values].sort((left, right) => left - right);
  return ordered[Math.floor(ordered.length / 2)];
}

export function slugify(text: string): string {
  return text.toLowerCase().split(/\s+/).filter(Boolean).join("-");
}
