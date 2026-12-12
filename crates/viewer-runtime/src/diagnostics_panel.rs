use std::collections::BTreeMap;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    pub fn assert_diagnostics(collect: impl FnOnce() -> Vec<String>, expected: &[String]) {
        let warnings = collect();
        for line in expected {
            assert!(warnings.contains(line), "missing reported warning: {line}");
        }
    }
}

pub fn tooltip_warning_lines(
    refused: &BTreeMap<String, usize>,
) -> impl Iterator<Item = String> + '_ {
    refused
        .iter()
        .map(|(reason, count)| format!("Tooltip: {count} × {reason}"))
}
