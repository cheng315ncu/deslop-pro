// expect: junk-drawer
pub(crate) fn format_shelf(aisle: u32, level: u32) -> String {
    format!("{aisle:02}-{level}")
}

pub(crate) fn is_weekend(day: u8) -> bool {
    matches!(day, 6 | 7)
}

pub(crate) fn parcel_fee(weight: u32) -> u32 {
    5 + weight / 10
}

pub(crate) fn letter_grade(points: u32) -> char {
    if points >= 90 { 'A' } else { 'B' }
}

pub(crate) fn silence_count(samples: &[i16]) -> usize {
    samples.iter().filter(|&&sample| sample == 0).count()
}

pub(crate) fn is_portrait(width: u32, height: u32) -> bool {
    height > width
}

pub(crate) fn mask_seat(row: u32, column: u32) -> u32 {
    (row << 8) | column
}

pub(crate) fn first_word(text: &str) -> Option<&str> {
    text.split_whitespace().next()
}

pub(crate) fn tray_capacity(trays: usize, slots: usize) -> usize {
    trays * slots
}
