import { isPortrait, letterGrade, silenceCount, trayCapacity } from "./drawer.ts";
import { discount, roundForDisplay, subtotal, summary, tax } from "./reports.ts";

export function mediaSummary(samples: number[], width: number, height: number) {
  return {
    silence: silenceCount(samples),
    portrait: isPortrait(width, height),
    capacity: trayCapacity(3, 12),
    grade: letterGrade(95),
  };
}

// expect: feature-envy
export function ratingBudget(prices: number[]): string {
  const total = subtotal(prices);
  const savings = discount(total);
  const levy = tax(total);
  const details = summary(prices);
  return `${total - savings + levy} (${details})`;
}

// clean: feature-envy
// expect: tramp-data param=prices
export function displayBudget(prices: number[], frames: number): string {
  const size = displaySize(frames);
  return `${size}: ${roundForDisplay(prices)}`;
}

function displaySize(frames: number): string {
  return frames > 50 ? "long" : "short";
}
