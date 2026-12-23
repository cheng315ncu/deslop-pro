import { defaultCurrency } from "../checkout/currency";

export function priceOf(itemId: string): { amount: number; currency: string } {
  return { amount: itemId.length * 100, currency: defaultCurrency() };
}
