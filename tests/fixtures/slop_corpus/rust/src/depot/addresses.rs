pub(crate) struct Address {
    street: String,
    city: String,
    postcode: String,
    country: String,
}

impl Address {
    pub(crate) fn new(street: &str, city: &str, postcode: &str, country: &str) -> Self {
        Self {
            street: street.trim().to_owned(),
            city: city.trim().to_owned(),
            postcode: postcode.trim().to_owned(),
            country: country.trim().to_owned(),
        }
    }

    pub(crate) fn street_line(&self) -> String {
        self.street.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    pub(crate) fn city_line(&self) -> String {
        format!("{} {}", self.postcode.to_uppercase(), self.city)
    }

    pub(crate) fn country_code(&self) -> String {
        self.country
            .chars()
            .take(2)
            .collect::<String>()
            .to_uppercase()
    }

    pub(crate) fn is_domestic(&self, home: &str) -> bool {
        self.country_code() == home
    }
}
