// expect: speculative-abstraction
pub(crate) trait PriceSource {
    fn price(&self, units: u32) -> u32;
}

struct FixedPrice;

impl PriceSource for FixedPrice {
    fn price(&self, units: u32) -> u32 {
        units * 4
    }
}

pub(crate) fn current_price(units: u32) -> u32 {
    quote(&FixedPrice, units)
}

fn quote(source: &impl PriceSource, units: u32) -> u32 {
    source.price(units)
}

// expect: speculative-abstraction
trait CatalogRefresh {
    fn refresh(&self);
}

// clean: speculative-abstraction
trait MessageSink {
    fn push(&mut self, message: &str);
}

#[derive(Default)]
struct NoticeBoard(Vec<String>);

impl MessageSink for NoticeBoard {
    fn push(&mut self, message: &str) {
        self.0.push(message.into());
    }
}

fn announce(sink: &mut impl MessageSink) {
    sink.push("ready");
}

#[cfg(test)]
mod tests {
    use super::{MessageSink, announce};

    #[derive(Default)]
    struct CountingSink(usize);

    impl MessageSink for CountingSink {
        fn push(&mut self, _: &str) {
            self.0 += 1;
        }
    }

    #[test]
    fn announces_once() {
        let mut sink = CountingSink::default();
        announce(&mut sink);
        assert_eq!(sink.0, 1);
    }
}
