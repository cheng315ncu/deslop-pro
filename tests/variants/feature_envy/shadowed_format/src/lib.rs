mod metrics;

mod reading {
    pub fn label(value: u32) -> u32 {
        value % 10
    }
}

pub fn measure(value: u32) -> u32 {
    macro_rules! format {
        ($a:expr, $b:expr, $c:expr, $d:expr, $label:expr) => {{
            let _ = $label;
            $a + $b + $c + $d
        }};
    }
    format!(
        metrics::small(value),
        metrics::medium(value),
        metrics::large(value),
        metrics::extra(value),
        reading::label(value)
    )
}

pub fn unshadowed(value: u32) -> String {
    format!(
        "{} {} {} {} {}",
        metrics::small(value),
        metrics::medium(value),
        metrics::large(value),
        metrics::extra(value),
        reading::label(value)
    )
}
