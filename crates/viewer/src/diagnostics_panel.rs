use std::collections::BTreeMap;


pub(crate) fn tooltip_warning_lines(
    refused: &BTreeMap<String, usize>,
) -> impl Iterator<Item = String> + '_ {
    refused
        .iter()
        .map(|(reason, count)| format!("Tooltip: {count} × {reason}"))
}
