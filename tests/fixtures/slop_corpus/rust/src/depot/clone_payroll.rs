// expect: structural-clone group=rs-ledger
pub(crate) fn settle_payroll(entries: &[(u32, i64)], limit: i64) -> Vec<(u32, i64)> {
    let mut settled = Vec::new();
    let mut balance = 0;
    let mut index = 0;
    while index < entries.len() {
        let (employee, amount) = entries[index];
        index += 1;
        match amount {
            0 => continue,
            value if value < 0 => {
                balance -= value;
                if balance > limit {
                    break;
                }
            }
            value => {
                let net = value - value / 5;
                balance += net;
                settled.push((employee, net));
            }
        }
        if settled.len() >= 12 {
            break;
        }
    }
    if balance == 0 {
        return Vec::new();
    }
    settled
}

// clean: structural-clone
pub(crate) fn payroll_cap(amount: i64) -> i64 {
    if amount > 900 { 900 } else { amount.max(0) }
}
