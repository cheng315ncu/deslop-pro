// expect: structural-clone group=rs-ledger
pub(crate) fn settle_rota(shifts: &[(u32, i64)], ceiling: i64) -> Vec<(u32, i64)> {
    let mut assigned = Vec::new();
    let mut hours = 0;
    let mut cursor = 0;
    while cursor < shifts.len() {
        let (worker, length) = shifts[cursor];
        cursor += 1;
        match length {
            0 => continue,
            span if span < 0 => {
                hours -= span;
                if hours > ceiling {
                    break;
                }
            }
            span => {
                let paid = span - span / 4;
                hours += paid;
                assigned.push((worker, paid));
            }
        }
        if assigned.len() >= 20 {
            break;
        }
    }
    if hours == 0 {
        return Vec::new();
    }
    assigned
}

// clean: structural-clone
pub(crate) fn rota_cap(length: i64) -> i64 {
    if length > 12 { 12 } else { length.max(0) }
}
