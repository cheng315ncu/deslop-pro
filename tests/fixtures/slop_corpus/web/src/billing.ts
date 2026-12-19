import { formatShelf, parcelFee } from "./drawer.ts";
import { discountedTotal, overLimit, subtotal, tax, taxableAmount } from "./reports.ts";

// expect: tramp-data param=prices
export function bill(aisle: number, weight: number, prices: number[]) {
  return { shelf: formatShelf(aisle, 1), fee: parcelFee(weight), amount: taxableAmount(prices) };
}

// expect: feature-envy
export function billLimit(prices: number[]): boolean {
  const estimate = discountedTotal(prices) + tax(subtotal(prices));
  return overLimit(prices, estimate + 100);
}
