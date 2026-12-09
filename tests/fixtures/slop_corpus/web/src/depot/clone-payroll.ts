// expect: structural-clone group=ts-ledger
export function settlePayroll(entries: [number, number][], limit: number): [number, number][] {
  const settled: [number, number][] = [];
  let balance = 0;
  let index = 0;
  while (index < entries.length) {
    const [employee, amount] = entries[index];
    index += 1;
    if (amount === 0) {
      continue;
    } else if (amount < 0) {
      balance -= amount;
      if (balance > limit) {
        break;
      }
    } else {
      const net = amount - Math.trunc(amount / 5);
      balance += net;
      settled.push([employee, net]);
    }
    if (settled.length >= 12) {
      break;
    }
  }
  if (balance === 0) {
    return [];
  }
  return settled;
}

// clean: structural-clone
export function payrollCap(amount: number): number {
  return amount > 900 ? 900 : Math.max(amount, 0);
}
