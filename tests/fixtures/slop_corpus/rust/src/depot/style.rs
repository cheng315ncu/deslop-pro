use super::{common, geometry};

pub(crate) struct ExportJob {
    name: String,
    dry_run: bool,
    force: bool,
    verbose: bool,
    origin: (i32, i32, i32),
}

impl ExportJob {
    // expect: boolean-trap
    pub(crate) fn new(name: &str, dry_run: bool, force: bool, verbose: bool) -> Self {
        Self {
            name: name.to_owned(),
            dry_run,
            force,
            verbose,
            origin: (0, 0, 0),
        }
    }

    // clean: boolean-trap
    pub(crate) fn place(&mut self, x: i32, y: i32, z: i32, w: i32, h: i32, d: i32, scale: i32) {
        self.origin = (x * scale + w, y * scale + h, z * scale + d);
    }

    pub(crate) fn describe(&self) -> String {
        let mut text = common::slugify(&self.name);
        if self.dry_run {
            text.push_str(" (dry run)");
        }
        if self.force {
            text.push_str(" (forced)");
        }
        if self.verbose {
            text.push_str(" (verbose)");
        }
        text
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ExportFlags {
    dry_run: bool,
    force: bool,
}

impl ExportFlags {
    pub(crate) fn dry_run() -> Self {
        Self {
            dry_run: true,
            ..Self::default()
        }
    }
}

// clean: boolean-trap
pub(crate) fn plan_export(name: &str, flags: ExportFlags) -> String {
    match (flags.dry_run, flags.force) {
        (true, _) => format!("{name} (dry run)"),
        (false, true) => format!("{name} (forced)"),
        (false, false) => name.to_owned(),
    }
}

pub(crate) fn queue_order(queue: &mut Vec<u32>, order: u32, total_price: u32) -> u32 {
    // expect: parrot-comment
    // Push order to queue.
    queue.push(order);
    // clean: parrot-comment
    // Orders above 500 skip review because finance settles them by hand.
    if total_price > 500 {
        return 0;
    }
    // expect: parrot-comment
    // Return the total price.
    total_price
}

pub(crate) fn hold_order(queue: &mut Vec<u32>, order: u32, file_handle: &mut Vec<u8>) {
    // clean: parrot-comment
    // Queue order before charging so a declined card can be retried.
    queue.push(order);
    // expect: parrot-comment
    // Clear the file handle.
    file_handle.clear();
}

// clean: feature-envy
pub(crate) fn sensor_readout(kelvin: f64, channel: u8, corner: (i32, i32)) -> String {
    let start = geometry::origin();
    let far = geometry::point(corner.0, corner.1);
    let centre = geometry::midpoint(start, far);
    format!(
        "{:.1}C ch{} d={} inside={}",
        common::kelvin_to_celsius(kelvin),
        common::hex_byte(channel),
        geometry::manhattan(start, far),
        geometry::is_inside(centre, far),
    )
}

#[cfg(test)]
mod tests {
    use super::{ExportFlags, ExportJob, plan_export, queue_order};

    // expect: hollow-test
    #[test]
    fn builds_an_export_job() {
        let _job = ExportJob::new("daily", true, false, false);
    }

    // expect: hollow-test
    #[test]
    fn prints_the_planned_export() {
        println!("{}", plan_export("daily", ExportFlags::dry_run()));
    }

    // clean: hollow-test
    #[test]
    fn plans_each_flag_combination() {
        let cases = [
            (ExportFlags::default(), "daily"),
            (ExportFlags::dry_run(), "daily (dry run)"),
        ];
        for (flags, expected) in cases {
            assert_eq!(plan_export("daily", flags), expected);
        }
    }

    // clean: hollow-test
    #[test]
    fn queues_large_orders_without_review() {
        let mut queue = Vec::new();
        assert_eq!(queue_order(&mut queue, 7, 900), 0);
        assert_eq!(queue, [7]);
    }
}
