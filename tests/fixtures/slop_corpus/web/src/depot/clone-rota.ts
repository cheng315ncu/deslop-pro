// expect: structural-clone group=ts-ledger
export function settleRota(shifts: [number, number][], ceiling: number): [number, number][] {
  const assigned: [number, number][] = [];
  let hours = 0;
  let cursor = 0;
  while (cursor < shifts.length) {
    const [worker, length] = shifts[cursor];
    cursor += 1;
    if (length === 0) {
      continue;
    } else if (length < 0) {
      hours -= length;
      if (hours > ceiling) {
        break;
      }
    } else {
      const paid = length - Math.trunc(length / 4);
      hours += paid;
      assigned.push([worker, paid]);
    }
    if (assigned.length >= 20) {
      break;
    }
  }
  if (hours === 0) {
    return [];
  }
  return assigned;
}

// clean: structural-clone
export function rotaCap(length: number): number {
  return length > 12 ? 12 : Math.max(length, 0);
}
