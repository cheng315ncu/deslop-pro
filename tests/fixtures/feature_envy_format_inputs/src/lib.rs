mod metrics;
mod reading;

pub fn same_line(value: u32) -> String {
    reading::label(value); format!("{} {} {} {}", metrics::small(value), metrics::medium(value), metrics::large(value), metrics::extra(value))
}

pub fn mixed_sources(value: u32) -> String {
    format!("{} {} {} {} {}", reading::label(value), metrics::small(value), metrics::medium(value), metrics::large(value), metrics::extra(value))
}
