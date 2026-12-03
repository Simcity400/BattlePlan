pub const DASH: &str = widget_core::format::NOT_APPLICABLE_LABEL;
pub const BUSY: &str = "\u{2026}";
pub const DATA_MISSING: &str = "Data missing";
pub const RECORDING_GAP: &str = "Recording gap";
pub const HOUR_MISSING: &str = viewer::battle::HOUR_MISSING;
pub const RESULT_UNKNOWN: &str = "Result unknown";
pub const LOCATION_UNKNOWN: &str = "Battle location unknown";

pub fn log_changed(what: &str, before: &[String], after: &[String]) {
    if before != after {
        for line in after.iter().filter(|line| !before.contains(line)) {
            eprintln!("battleplan: {what}: {line}");
        }
    }
}
