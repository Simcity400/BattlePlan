use widget_data::tooltip::TipValue;

pub const BLANK_VALUE: &str = widget_data::missing::BLANK_VALUE;
pub const BUSY: &str = viewer::battle::BUSY;
pub const RECORDING_GAP: &str = "Recording Gap";

pub fn met(data: &str, reason: &str, hour: Option<i32>) {
    unheld::report(data, reason, None, hour);
}

pub fn met_value(data: &str, value: &TipValue, hour: Option<i32>) {
    match value {
        TipValue::NotRecorded(reason) | TipValue::Partial { reason, .. } => widget_data::missing::met_as(data, reason, reason.cause(), hour),
        TipValue::Figure(_) | TipValue::Text(_) | TipValue::List(_) | TipValue::Pair(_) | TipValue::NotApplicable(_) | TipValue::Pending(_) => {}
    }
}

pub fn log_changed(what: &str, before: &[String], after: &[String]) {
    if before != after {
        for line in after.iter().filter(|line| !before.contains(line)) {
            eprintln!("battleplan: {what}: {line}");
        }
    }
}
