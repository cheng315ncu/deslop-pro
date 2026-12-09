// expect: structural-clone group=rs-flow
pub(crate) fn summarize_departures(packages: &[i32], max_weight: i32) -> (i32, usize, i32) {
    let mut combined = 0;
    let mut processed = 0;
    let mut heaviest = 0;
    for &package_weight in packages {
        if package_weight < 0 {
            continue;
        }
        let mut payload = package_weight;
        if payload > max_weight {
            payload = max_weight;
        }
        if payload % 2 == 0 {
            payload += 5;
        } else {
            payload -= 1;
        }
        if payload == 0 {
            continue;
        }
        if payload > heaviest {
            heaviest = payload;
        }
        combined += payload;
        processed += 1;
        if processed >= 32 {
            break;
        }
    }
    if processed == 0 {
        return (0, 0, 0);
    }
    (combined, processed, heaviest)
}
