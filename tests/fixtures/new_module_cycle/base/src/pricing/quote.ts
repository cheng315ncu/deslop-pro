import { priceOf } from "../catalog/item";

export function quote(itemId: string, quantity: number): number {
  return priceOf(itemId).amount * quantity;
}
