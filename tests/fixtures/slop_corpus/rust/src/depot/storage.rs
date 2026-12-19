use std::collections::HashMap;

use super::{common, geometry};

// expect: speculative-abstraction
trait Repository<T> {
    fn find(&self, id: u32) -> Option<&T>;
    fn insert(&mut self, id: u32, value: T);
}

#[derive(Default)]
struct MemoryRepository<T> {
    rows: HashMap<u32, T>,
}

impl<T> Repository<T> for MemoryRepository<T> {
    fn find(&self, id: u32) -> Option<&T> {
        self.rows.get(&id)
    }

    fn insert(&mut self, id: u32, value: T) {
        self.rows.insert(id, value);
    }
}

fn remember_name<R: Repository<String>>(repository: &mut R, id: u32, name: &str) -> bool {
    repository.insert(id, name.trim().to_owned());
    repository.find(id).is_some()
}

pub(crate) fn remember_guest(id: u32, name: &str) -> bool {
    remember_name(&mut MemoryRepository::default(), id, name)
}

// clean: speculative-abstraction
trait Weighted {
    fn weight(&self) -> u32;
}

struct Parcel {
    grams: u32,
}

struct Pallet {
    parcels: Vec<Parcel>,
    frame_grams: u32,
}

impl Weighted for Parcel {
    fn weight(&self) -> u32 {
        self.grams
    }
}

impl Weighted for Pallet {
    fn weight(&self) -> u32 {
        self.frame_grams + self.parcels.iter().map(Weighted::weight).sum::<u32>()
    }
}

fn heaviest(items: &[&dyn Weighted]) -> u32 {
    items.iter().map(|item| item.weight()).max().unwrap_or(0)
}

pub(crate) fn heaviest_load(parcel_grams: u32, frame_grams: u32) -> u32 {
    let parcel = Parcel {
        grams: parcel_grams,
    };
    let pallet = Pallet {
        parcels: vec![Parcel {
            grams: parcel_grams,
        }],
        frame_grams,
    };
    heaviest(&[&parcel, &pallet])
}

pub(crate) fn february_slots(year: u32) -> (bool, u32) {
    (common::is_leap_year(year), common::days_in_february(year))
}

// expect: feature-envy
pub(crate) fn shifted_bay(x: i32, y: i32) -> u8 {
    let moved = geometry::translate(geometry::point(x, y), 2, -1);
    geometry::quadrant(geometry::mirror_x(moved))
}
