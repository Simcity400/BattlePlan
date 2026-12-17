use super::Report;
use content_reader_save::ShipName;
use replay_data::rows::{Recorded, ShipNamingOperands};

pub(super) fn compare(
    label: &str,
    actual: &Recorded<Option<ShipNamingOperands>>,
    expected: Option<&ShipName>,
    report: &mut Report,
) {
    report.compared("Ships.naming", 1);
    let Some(expected) = expected else {
        report.difference(
            format!("{label}.ship_name"),
            "naming operands expected",
            "missing wrapper",
        );
        return;
    };
    let Ok(Some(actual)) = actual.require("Ships.naming") else {
        report.difference(
            format!("{label}.ship_name"),
            "naming operands not recorded",
            expected,
        );
        return;
    };
    macro_rules! field {
        ($name:literal, $actual:expr, $expected:expr) => {{
            report.compared(concat!("Ships.naming.", $name), 1);
            let (actual, expected) = ($actual, $expected);
            if actual != expected {
                report.difference(format!("{label}.ship_name.{}", $name), actual, expected);
            }
        }};
    }
    field!("type", actual.kind, expected.kind);
    field!(
        "name_order",
        (actual.order != 0).then_some(actual.order),
        expected.name_order
    );
    field!(
        "is_name_ordered",
        (actual.ordered == 0).then_some(false),
        expected.is_name_ordered
    );
    let text = recorder_oracle_support::support::serialized_text(
        report,
        &format!("{label}.ship_name.override"),
        &actual.override_name,
    );
    field!(
        "override",
        (!actual.override_name.is_empty()).then_some(text),
        expected.override_name.as_deref()
    );
    field!(
        "override_set_programmatically",
        (actual.programmatic != 0).then_some(true),
        expected.override_set_programmatically
    );
    field!("equipment", actual.equipment, expected.equipment);
}
