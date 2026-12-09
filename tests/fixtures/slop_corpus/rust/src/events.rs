use crate::{drawer, reports};

pub(crate) fn event(day: u8, row: u32, label: &str) -> (bool, u32, Option<&str>) {
    (
        drawer::is_weekend(day),
        drawer::mask_seat(row, 2),
        drawer::first_word(label),
    )
}

pub(crate) fn event_budget(prices: &[u32]) -> (u32, u32) {
    (
        reports::discount(reports::subtotal(prices)),
        reports::average(prices),
    )
}
