mod metrics;

pub fn measure(value: u32) -> String {
    format!(
        "{} / {} / {} / {}",
        metrics::small(value),
        metrics::medium(value),
        metrics::large(value),
        metrics::extra(value)
    )
}
