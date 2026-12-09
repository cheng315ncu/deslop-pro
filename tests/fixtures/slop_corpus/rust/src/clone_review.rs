// clean: structural-clone
pub(crate) fn summarize_reviews(scores: &[i32], maximum: i32) -> (i32, usize, i32) {
    let mut points = 0;
    let mut rated = 0;
    let mut highest = 0;
    for &score in scores {
        if score < 0 {
            continue;
        }
        let mut capped = score;
        if capped > maximum {
            capped = maximum;
        }
        if capped % 2 == 0 {
            capped += 3;
        } else {
            capped -= 1;
        }
        highest = highest.max(capped);
        points += capped;
        rated += 1;
        if rated >= 40 {
            return (points, rated, highest);
        }
    }
    if rated == 0 {
        return (0, 0, 0);
    }
    (points, rated, highest)
}
