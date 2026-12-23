import { quote } from "../pricing/quote";

export interface Order {
  itemId: string;
  quantity: number;
}

export function submit(order: Order): string {
  return `${order.quantity} x ${order.itemId}: ${quote(order.itemId, order.quantity)}`;
}
