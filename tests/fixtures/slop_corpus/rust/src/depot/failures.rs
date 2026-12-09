use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;

// expect: swallowed-error
pub(crate) fn save_snapshot(path: &Path, body: &str) {
    let _ = fs::write(path, body);
}

// expect: swallowed-error
pub(crate) fn drop_snapshot(path: &Path) {
    fs::remove_file(path).ok();
}

// expect: swallowed-error
pub(crate) fn log_snapshot(path: &Path, body: &str) {
    if let Err(error) = fs::write(path, body) {
        eprintln!("snapshot failed: {error}");
    }
}

// clean: swallowed-error
pub(crate) fn store_snapshot(path: &Path, body: &str) -> io::Result<()> {
    fs::write(path, body).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("snapshot {}: {error}", path.display()),
        )
    })
}

// expect: silent-fallback
pub(crate) fn snapshot_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_else(|_| Vec::new())
}

// expect: silent-fallback
pub(crate) fn snapshot_size(path: &Path) -> u64 {
    match fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(_) => 0,
    }
}

// expect: silent-fallback
pub(crate) fn snapshot_version(text: &str) -> u32 {
    text.trim().parse().ok().unwrap_or(1)
}

// clean: silent-fallback
pub(crate) fn shelf_stock(stock: &HashMap<String, u32>, sku: &str) -> u32 {
    stock.get(sku).copied().unwrap_or(0)
}

// clean: swallowed-error
// clean: silent-fallback
pub(crate) fn snapshot_exists(path: &Path) -> io::Result<bool> {
    match fs::metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{snapshot_exists, snapshot_size, snapshot_version};

    const MISSING: &str = "/nonexistent/slop-corpus/snapshot";

    fn assert_missing(path: &Path) {
        let exists = snapshot_exists(path).expect("metadata lookup should succeed");
        assert!(!exists, "{} should be missing", path.display());
    }

    // expect: hollow-test
    #[test]
    fn parses_a_snapshot_version() {
        snapshot_version("7");
        assert!(true);
    }

    // expect: hollow-test
    #[test]
    fn counts_lines_of_a_local_vector() {
        let lines = vec!["alpha", "beta"];
        assert_eq!(lines.len(), 2);
    }

    // clean: hollow-test
    #[test]
    fn reports_a_missing_snapshot_as_absent() {
        assert_missing(Path::new(MISSING));
    }

    // clean: hollow-test
    #[test]
    fn treats_an_unparsable_version_as_the_first() {
        assert_eq!(snapshot_version("draft"), 1);
        assert_eq!(snapshot_size(Path::new(MISSING)), 0);
    }
}
