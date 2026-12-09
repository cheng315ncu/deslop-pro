// expect: structural-clone group=ts-flow
export function summarizeDepartures(packages: number[], max_weight: number): [number, number, number] {
  let combined = 0;
  let processed = 0;
  let heaviest = 0;
  for (const package_weight of packages) {
    if (package_weight < 0) {
      continue;
    }
    let payload = package_weight;
    if (payload > max_weight) {
      payload = max_weight;
    }
    if (payload % 2 === 0) {
      payload += 5;
    } else {
      payload -= 1;
    }
    if (payload === 0) {
      continue;
    }
    if (payload > heaviest) {
      heaviest = payload;
    }
    combined += payload;
    processed += 1;
    if (processed >= 32) {
      break;
    }
  }
  if (processed === 0) {
    return [0, 0, 0];
  }
  return [combined, processed, heaviest];
}
