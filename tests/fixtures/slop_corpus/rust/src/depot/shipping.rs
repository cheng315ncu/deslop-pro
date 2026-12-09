use super::addresses::Address;
use super::{common, geometry};

pub(crate) struct Courier {
    name: String,
    base_fee: u32,
}

impl Courier {
    pub(crate) fn fee(&self, domestic: bool) -> u32 {
        if domestic {
            self.base_fee
        } else {
            self.base_fee * 3
        }
    }

    // expect: feature-envy
    pub(crate) fn customs_form(&self, address: &Address) -> String {
        let street = address.street_line();
        let city = address.city_line();
        let country = address.country_code();
        let domestic = address.is_domestic("TW");
        format!("{street} / {city} / {country} / domestic={domestic}")
    }
}

// expect: feature-envy
pub(crate) fn mailing_label(address: &Address) -> String {
    let street = address.street_line();
    let city = address.city_line();
    if address.is_domestic("TW") {
        format!("{street}\n{city}")
    } else {
        format!("{street}\n{city}\n{}", address.country_code())
    }
}

// clean: feature-envy
pub(crate) fn delivery_quote(courier: &Courier, address: &Address) -> String {
    let fee = courier.fee(address.is_domestic("TW"));
    format!("{}: {fee}", courier.name)
}

// clean: feature-envy
pub(crate) fn dispatch_note(
    courier: &Courier,
    address: &Address,
    stops: usize,
    route: &[(i32, i32)],
) -> String {
    let points: Vec<_> = route.iter().map(|&(x, y)| geometry::point(x, y)).collect();
    let span = geometry::bounding_width(&points);
    format!(
        "{} to {} via {} ({span}) {}",
        courier.name,
        address.city_line(),
        common::plural(stops, "stop"),
        common::slugify(&courier.name),
    )
}
