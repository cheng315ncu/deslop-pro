use crate::{drawer, reports};

pub(crate) fn media_summary(
    samples: &[i16],
    width: u32,
    height: u32,
) -> (usize, bool, usize, char) {
    (
        drawer::silence_count(samples),
        drawer::is_portrait(width, height),
        drawer::tray_capacity(3, 12),
        drawer::letter_grade(95),
    )
}

// expect: feature-envy
pub(crate) fn rating_budget(prices: &[u32]) -> String {
    let total = reports::subtotal(prices);
    let discount = reports::discount(total);
    let tax = reports::tax(total);
    let summary = reports::summary(prices);
    format!("{} ({summary})", total - discount + tax)
}

// clean: feature-envy
// expect: tramp-data param=prices
pub(crate) fn display_budget(prices: &[u32], frames: usize) -> String {
    let size = display_size(frames);
    let rounded = reports::round_for_display(prices);
    format!("{size}: {rounded}")
}

fn display_size(frames: usize) -> &'static str {
    if frames > 50 { "long" } else { "short" }
}
