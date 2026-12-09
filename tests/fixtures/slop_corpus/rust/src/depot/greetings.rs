use super::{common, geometry};

pub(crate) struct RequestContext {
    locale: String,
    user_id: u32,
}

pub(crate) struct Greeter;

impl Greeter {
    // expect: tramp-data param=context
    pub(crate) fn greet(&self, context: &RequestContext, name: &str) -> String {
        let name = name.trim();
        self.compose(context, name)
    }

    fn compose(&self, context: &RequestContext, name: &str) -> String {
        let title = format!("Dear {}", common::initials(name));
        self.localize(context, &title)
    }

    fn localize(&self, context: &RequestContext, text: &str) -> String {
        let text = text.replace("  ", " ");
        self.render(context, &text)
    }

    fn render(&self, context: &RequestContext, text: &str) -> String {
        format!("[{}#{}] {text}", context.locale, context.user_id)
    }

    // clean: tramp-data
    pub(crate) fn farewell(&self, context: &RequestContext, name: &str) -> String {
        self.sign_off(context, name.trim())
    }

    fn sign_off(&self, context: &RequestContext, name: &str) -> String {
        if context.locale.is_empty() {
            return format!("Bye {name}");
        }
        self.render(context, name)
    }
}

// clean: tramp-data
pub(crate) fn short_greeting(context: &RequestContext, name: &str) -> String {
    let name = name.to_uppercase();
    Greeter.localize(context, &name)
}

pub(crate) fn seat_quadrant(x: i32, y: i32) -> u8 {
    geometry::quadrant(geometry::point(x, y))
}
