use std::collections::HashMap;

use super::common;

struct OrderRepository {
    rows: HashMap<u32, u32>,
}

impl OrderRepository {
    fn load_units(&self, id: u32) -> Option<u32> {
        self.rows.get(&id).copied()
    }

    fn save_units(&mut self, id: u32, units: u32) {
        self.rows.insert(id, units.max(1));
    }
}

struct OrderManager {
    repository: OrderRepository,
}

impl OrderManager {
    fn load_units(&self, id: u32) -> Option<u32> {
        self.repository.load_units(id)
    }

    // clean: pass-through-chain
    fn save_units(&mut self, id: u32, units: u32) {
        self.repository.save_units(id, units)
    }
}

struct OrderService {
    manager: OrderManager,
}

impl OrderService {
    // expect: pass-through-chain
    fn load_units(&self, id: u32) -> Option<u32> {
        self.manager.load_units(id)
    }
}

pub(crate) struct OrderController {
    service: OrderService,
}

impl OrderController {
    // expect: pass-through-chain
    // expect: tramp-data param=id
    pub(crate) fn load_units(&self, id: u32) -> Option<u32> {
        self.service.load_units(id)
    }
}

struct ReceiptService;

impl ReceiptService {
    fn receipt_total(&self, units: u32) -> u32 {
        units * 3 + 1
    }
}

pub(crate) struct ReceiptController {
    service: ReceiptService,
}

impl ReceiptController {
    // clean: pass-through-chain
    pub(crate) fn receipt_total(&self, units: u32) -> u32 {
        if units == 0 {
            return 0;
        }
        self.service.receipt_total(units)
    }
}

struct Inventory {
    counts: HashMap<String, u32>,
}

impl Inventory {
    fn count(&self, sku: &str) -> u32 {
        self.counts.get(sku).copied().unwrap_or(0)
    }

    fn add(&mut self, sku: &str, units: u32) {
        *self.counts.entry(sku.to_owned()).or_default() += units;
    }

    fn remove(&mut self, sku: &str, units: u32) -> bool {
        match self.counts.get_mut(sku) {
            Some(count) if *count >= units => {
                *count -= units;
                true
            }
            _ => false,
        }
    }

    fn fill_percent(&self, capacity: u32) -> i32 {
        let total: u32 = self.counts.values().sum();
        common::clamp_percent((total * 100 / capacity.max(1)) as i32)
    }

    fn median_count(&self) -> Option<i32> {
        let mut counts: Vec<i32> = self.counts.values().map(|&count| count as i32).collect();
        common::median(&mut counts)
    }
}

// expect: thin-wrapper
pub(crate) struct InventoryFacade {
    inventory: Inventory,
}

impl InventoryFacade {
    pub fn count(&self, sku: &str) -> u32 {
        self.inventory.count(sku)
    }

    pub fn add(&mut self, sku: &str, units: u32) {
        self.inventory.add(sku, units)
    }

    pub fn remove(&mut self, sku: &str, units: u32) -> bool {
        self.inventory.remove(sku, units)
    }

    pub fn fill_percent(&self, capacity: u32) -> i32 {
        self.inventory.fill_percent(capacity)
    }
}

// clean: thin-wrapper
pub(crate) struct Shelf {
    label: String,
    capacity: u32,
    stored: u32,
}

impl Shelf {
    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    pub fn stored(&self) -> u32 {
        self.stored
    }

    pub fn store(&mut self, units: u32) -> u32 {
        let accepted = units.min(self.capacity - self.stored);
        self.stored += accepted;
        accepted
    }

    pub fn free_space(&self) -> u32 {
        self.capacity.saturating_sub(self.stored)
    }
}

// clean: thin-wrapper
pub(crate) struct Badge {
    name: String,
    level: u8,
    active: bool,
}

impl Badge {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn level(&self) -> u8 {
        self.level
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}
