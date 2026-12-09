// expect: junk-drawer
pub(crate) fn clamp_percent(value: i32) -> i32 {
    value.clamp(0, 100)
}

pub(crate) fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().next())
        .collect()
}

pub(crate) fn kelvin_to_celsius(kelvin: f64) -> f64 {
    kelvin - 273.15
}

pub(crate) fn is_leap_year(year: u32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub(crate) fn days_in_february(year: u32) -> u32 {
    if is_leap_year(year) { 29 } else { 28 }
}

pub(crate) fn hex_byte(byte: u8) -> String {
    format!("{byte:02x}")
}

pub(crate) fn plural(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

pub(crate) fn median(values: &mut [i32]) -> Option<i32> {
    values.sort_unstable();
    values.get(values.len() / 2).copied()
}

pub(crate) fn slugify(text: &str) -> String {
    text.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join("-")
}
