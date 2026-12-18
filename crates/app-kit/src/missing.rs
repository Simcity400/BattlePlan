pub const BLANK_VALUE: &str = widget_data::missing::BLANK_VALUE;
pub const BUSY: &str = widget_data::missing::BUSY;
pub const RECORDING_GAP: &str = "Recording Gap";

pub fn met(data: &str, reason: &str, hour: Option<i32>) {
    unheld::report(data, reason, None, hour);
}

pub fn log_changed(what: &str, before: &[String], after: &[String]) {
    if before != after {
        for line in after.iter().filter(|line| !before.contains(line)) {
            eprintln!("battleplan: {what}: {line}");
        }
    }
}
