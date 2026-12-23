mod metrics;
mod reading;

pub fn commented(value: u32) -> String {
    ( // Shown in the status bar.
        format!("{} {} {} {} {}", reading::label(value), metrics::small(value), metrics::medium(value), metrics::large(value), metrics::extra(value))
    )
}

pub fn stored(value: u32) -> String {
    let label = reading::label(value);
    let small = metrics::small(value);
    let medium = metrics::medium(value);
    let large = metrics::large(value);
    let extra = metrics::extra(value);
    format!("{label} {small:>4} {} {} {}", medium, large, extra)
}

pub fn decided(value: u32) -> String {
    let label = reading::label(value);
    let small = metrics::small(value);
    let medium = metrics::medium(value);
    let large = metrics::large(value);
    let extra = metrics::extra(value);
    if small + medium > large + extra {
        return String::new();
    }
    format!("{label} {small} {medium} {large} {extra}")
}
