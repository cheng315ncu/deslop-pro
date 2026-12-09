use crate::{drawer, reports};

pub(crate) fn bill(aisle: u32, weight: u32, prices: &[u32]) -> (String, u32, u32) {
    let shelf = drawer::format_shelf(aisle, 1);
    let fee = drawer::parcel_fee(weight);
    (shelf, fee, reports::taxable_amount(prices))
}

pub(crate) fn bill_limit(prices: &[u32]) -> bool {
    let estimate = reports::discounted_total(prices) + reports::tax(reports::subtotal(prices));
    reports::over_limit(prices, estimate + 100)
}
