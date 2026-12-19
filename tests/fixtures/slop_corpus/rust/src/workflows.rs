use crate::abstractions;

// expect: pass-through-chain
// expect: tramp-data param=units
pub(crate) fn order_price(units: u32) -> u32 {
    price_service(units)
}

// expect: pass-through-chain
fn price_service(units: u32) -> u32 {
    price_manager(units)
}

fn price_manager(units: u32) -> u32 {
    abstractions::current_price(units)
}

// clean: pass-through-chain
pub(crate) fn small_order_price(units: u32) -> u32 {
    units.clamp(1, 5) * 4
}

struct Ticket {
    number: u32,
    owner: String,
}

impl Ticket {
    fn label(&self) -> String {
        format!("{}-{}", self.owner, self.number)
    }
}

// expect: thin-wrapper
pub(crate) struct TicketView {
    ticket: Ticket,
    number: u32,
    owner: String,
    open: bool,
}

impl TicketView {
    pub fn number(&self) -> u32 {
        self.number
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn label(&self) -> String {
        self.ticket.label()
    }
}

// clean: thin-wrapper
pub(crate) struct TimeBudget {
    remaining: u32,
    cap: u32,
}

impl TimeBudget {
    pub fn remaining(&self) -> u32 {
        self.remaining
    }

    pub fn cap(&self) -> u32 {
        self.cap
    }

    pub fn reserve(&mut self, minutes: u32) -> bool {
        if minutes > self.remaining {
            return false;
        }
        self.remaining -= minutes;
        true
    }

    pub fn restore(&mut self, minutes: u32) {
        self.remaining = self.remaining.saturating_add(minutes).min(self.cap);
    }
}

pub(crate) struct PrintOptions {
    copies: u32,
    page_count: u32,
}

// expect: tramp-data param=options
pub(crate) fn print_draft(options: &PrintOptions, title: &str) -> u32 {
    let title = title.trim();
    draft_service(title, options)
}

fn draft_service(title: &str, options: &PrintOptions) -> u32 {
    let label = title.to_uppercase();
    enqueue_draft(options, &label)
}

fn enqueue_draft(options: &PrintOptions, label: &str) -> u32 {
    let has_label = !label.is_empty();
    count_sheets(has_label, options)
}

fn count_sheets(has_label: bool, options: &PrintOptions) -> u32 {
    u32::from(has_label) * options.copies * options.page_count
}

// clean: tramp-data
pub(crate) fn print_proof(options: &PrintOptions) -> u32 {
    let duplex = options.page_count > 1;
    count_sheets(duplex, options)
}
