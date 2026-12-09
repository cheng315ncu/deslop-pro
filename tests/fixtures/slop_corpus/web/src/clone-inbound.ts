// expect: structural-clone group=ts-flow
export function summarizeArrivals(samples: number[], ceiling: number): [number, number, number] {
  let total = 0;
  let accepted = 0;
  let peak = 0;
  for (const sample of samples) {
    if (sample < 0) {
      continue;
    }
    let adjusted = sample;
    if (adjusted > ceiling) {
      adjusted = ceiling;
    }
    if (adjusted % 2 === 0) {
      adjusted += 3;
    } else {
      adjusted -= 1;
    }
    if (adjusted === 0) {
      continue;
    }
    if (adjusted > peak) {
      peak = adjusted;
    }
    total += adjusted;
    accepted += 1;
    if (accepted >= 40) {
      break;
    }
  }
  if (accepted === 0) {
    return [0, 0, 0];
  }
  return [total, accepted, peak];
}
