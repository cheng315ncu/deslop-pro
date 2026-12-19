// clean: junk-drawer
export function subtotal(prices: number[]): number {
  return prices.reduce((sum, price) => sum + price, 0);
}

export function discount(total: number): number {
  return Math.floor(total / 5);
}

export function tax(total: number): number {
  return Math.floor(total / 10);
}

export function discountedTotal(prices: number[]): number {
  const amount = subtotal(prices);
  return amount - discount(amount);
}

export function taxableAmount(prices: number[]): number {
  const amount = discountedTotal(prices);
  return amount + tax(amount);
}

export function average(prices: number[]): number {
  return prices.length === 0 ? 0 : subtotal(prices) / prices.length;
}

// expect: tramp-data param=prices
export function overLimit(prices: number[], limit: number): boolean {
  return taxableAmount(prices) > limit;
}

export function roundForDisplay(prices: number[]): number {
  return Math.ceil(taxableAmount(prices) / 10) * 10;
}

export function summary(prices: number[]): string {
  return `average ${average(prices)} total ${roundForDisplay(prices)}`;
}
