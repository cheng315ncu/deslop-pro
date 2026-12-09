import { firstWord, isWeekend, maskSeat } from "./drawer.ts";
import { average, discount, subtotal } from "./reports.ts";

export function event(day: number, row: number, label: string) {
  return { weekend: isWeekend(day), seat: maskSeat(row, 2), title: firstWord(label) };
}

export function eventBudget(prices: number[]) {
  return { savings: discount(subtotal(prices)), typical: average(prices) };
}
