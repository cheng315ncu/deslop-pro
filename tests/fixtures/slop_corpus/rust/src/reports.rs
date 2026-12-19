// clean: junk-drawer
pub(crate) fn subtotal(prices: &[u32]) -> u32 {
    prices.iter().sum()
}

pub(crate) fn discount(total: u32) -> u32 {
    total / 5
}

pub(crate) fn tax(total: u32) -> u32 {
    total / 10
}

pub(crate) fn discounted_total(prices: &[u32]) -> u32 {
    let amount = subtotal(prices);
    amount - discount(amount)
}

pub(crate) fn taxable_amount(prices: &[u32]) -> u32 {
    let amount = discounted_total(prices);
    amount + tax(amount)
}

pub(crate) fn average(prices: &[u32]) -> u32 {
    subtotal(prices)
        .checked_div(prices.len() as u32)
        .unwrap_or(0)
}

// expect: tramp-data param=prices
pub(crate) fn over_limit(prices: &[u32], limit: u32) -> bool {
    taxable_amount(prices) > limit
}

pub(crate) fn round_for_display(prices: &[u32]) -> u32 {
    taxable_amount(prices).div_ceil(10) * 10
}

pub(crate) fn summary(prices: &[u32]) -> String {
    format!(
        "average {} total {}",
        average(prices),
        round_for_display(prices)
    )
}
