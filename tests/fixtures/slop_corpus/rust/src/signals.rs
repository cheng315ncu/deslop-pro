use std::num::ParseIntError;

// expect: swallowed-error
pub(crate) fn discard_budget(input: &str) {
    match input.parse::<u32>() {
        Ok(value) => std::hint::black_box(value),
        Err(_) => return,
    };
}

// expect: silent-fallback
pub(crate) fn default_budget(input: &str) -> u32 {
    input.parse::<u32>().unwrap_or_default()
}

// clean: swallowed-error
// clean: silent-fallback
pub(crate) fn read_budget(input: &str) -> Result<u32, ParseIntError> {
    Ok(input.trim().parse::<u32>()?)
}

// expect: boolean-trap
pub(crate) fn format_label(text: &str, uppercase: bool, trim: bool, bracket: bool) -> String {
    let text = if trim { text.trim() } else { text };
    let text = if uppercase {
        text.to_uppercase()
    } else {
        text.to_owned()
    };
    if bracket { format!("[{text}]") } else { text }
}

// expect: boolean-trap arity=8
pub(crate) fn row_total(a: u32, b: u32, c: u32, d: u32, e: u32, f: u32, g: u32, h: u32) -> u32 {
    a + b + c + d + e + f + g + h
}

// clean: boolean-trap
pub(crate) fn short_label(text: &str, trim: bool, uppercase: bool) -> String {
    let text = if trim { text.trim() } else { text };
    if uppercase {
        text.to_uppercase()
    } else {
        text.to_owned()
    }
}

pub(crate) fn next_retry(mut retry_count: u32, limit: u32, increment: u32) -> u32 {
    // expect: parrot-comment
    // Increment retry count.
    retry_count += increment;
    // clean: parrot-comment
    // The scheduler keeps one slot reserved for recovery.
    retry_count.min(limit.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::{format_label, next_retry, read_budget};

    // expect: hollow-test
    #[test]
    fn formats_without_inspecting_the_result() {
        format_label(" pencil ", true, true, true);
    }

    // expect: hollow-test
    #[test]
    fn compares_a_stub_with_its_own_canned_output() {
        let lookup = || 42;
        assert_eq!(lookup(), 42);
    }

    // clean: hollow-test
    #[test]
    fn caps_retries_below_the_reserved_slot() {
        assert_eq!(next_retry(4, 5, 1), 4);
    }

    // clean: hollow-test
    #[test]
    #[should_panic(expected = "budget must be numeric")]
    fn rejects_a_non_numeric_budget() {
        read_budget("maybe").expect("budget must be numeric");
    }
}
