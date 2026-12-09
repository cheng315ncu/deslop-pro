// clean: structural-clone
export function summarizeReviews(scores: number[], maximum: number): [number, number, number] {
  let points = 0;
  let rated = 0;
  let highest = 0;
  for (const score of scores) {
    if (score < 0) {
      continue;
    }
    let capped = score;
    if (capped > maximum) {
      capped = maximum;
    }
    if (capped % 2 === 0) {
      capped += 3;
    } else {
      capped -= 1;
    }
    highest = Math.max(highest, capped);
    points += capped;
    rated += 1;
    if (rated >= 40) {
      return [points, rated, highest];
    }
  }
  if (rated === 0) {
    return [0, 0, 0];
  }
  return [points, rated, highest];
}
