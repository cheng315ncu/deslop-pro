// expect: structural-clone group=rs-flow
pub(crate) fn summarize_arrivals(samples: &[i32], ceiling: i32) -> (i32, usize, i32) {
    let mut total = 0;
    let mut accepted = 0;
    let mut peak = 0;
    for &sample in samples {
        if sample < 0 {
            continue;
        }
        let mut adjusted = sample;
        if adjusted > ceiling {
            adjusted = ceiling;
        }
        if adjusted % 2 == 0 {
            adjusted += 3;
        } else {
            adjusted -= 1;
        }
        if adjusted == 0 {
            continue;
        }
        if adjusted > peak {
            peak = adjusted;
        }
        total += adjusted;
        accepted += 1;
        if accepted >= 40 {
            break;
        }
    }
    if accepted == 0 {
        return (0, 0, 0);
    }
    (total, accepted, peak)
}
