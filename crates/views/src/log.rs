use dataset::Descriptor;
use dataset::log::Filter;
use dataset::log_read::Page;
use widget_core::model::Valid;
use widget_table::TableModel;

use crate::window::{Base, Gain, Slice};
use crate::{Beside, Options};

pub const ROWS: u32 = 256;

const NOT_LOG: &str = "This table reads a log window, and its source answered another kind";
const PROMOTED_STEP: &str = "This log window gained a newly matching row on step and must be read again from the store";

pub type Project = fn(&Options, &Page, &Beside<'_>, i32) -> Result<Valid<TableModel>, String>;

#[derive(Clone, Copy)]
pub struct LogProgram {
    pub project: Project,
    pub filter: fn(&Options) -> Option<Filter>,
}

pub fn page(slice: &Slice, hour: i32) -> Result<Page, String> {
    let Base::Log(base) = &slice.window.base else { return Err(NOT_LOG.to_owned()) };
    let through = hour.min(slice.through);
    let entries = |gains: &[(i32, Gain)]| {
        let logged = gains.iter().filter_map(|(_, gain)| match gain {
            Gain::Log { hour, entries } => Some((*hour, entries.as_slice())),
            Gain::Series(_) | Gain::History { .. } => None,
        });
        base.stepped(logged, through)
    };
    slice.window.gains(None, through, entries).ok_or_else(|| PROMOTED_STEP.to_owned())
}

pub fn project(program: &LogProgram, options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    (program.project)(options, &page(slice, hour)?, beside, hour)
}

pub fn column(descriptor: &Descriptor, key: &str) -> Option<u8> {
    descriptor.columns.iter().position(|c| c.key == key && c.indexed).and_then(|at| u8::try_from(at).ok())
}

fn slot_of(tag: &str) -> Option<u64> {
    tag.rsplit_once('#')?.1.parse().ok()
}

pub fn country(descriptor: &Descriptor, key: &str, options: &Options, option: &str) -> Option<Filter> {
    let column = column(descriptor, key)?;
    let slot = slot_of(options.country(option)?)?;
    Some(Filter::one(column, slot))
}

pub fn countries(descriptor: &Descriptor, key: &str, options: &Options, option: &str) -> Option<Filter> {
    let column = column(descriptor, key)?;
    let chosen = options.countries(option);
    if chosen.is_empty() {
        return None;
    }
    let slots: Vec<u64> = chosen.iter().filter_map(|tag| slot_of(tag)).collect();
    if slots.is_empty() {
        return None;
    }
    Some(Filter::new(column, slots))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
    use dataset::log::Filter;

    use super::{countries, country};
    use crate::common::{COUNTRIES, COUNTRY};
    use crate::{OptionValue, Options};

    static LOG: Descriptor = Descriptor {
        name: "test.log",
        version: 1,
        title: "Test log",
        shape: Shape::Log,
        key: "row",
        columns: &[ColumnSpec::new("what", CellKind::Value, "What"), ColumnSpec::new("country", CellKind::Value, "Country").indexed()],
        cadence: Cadence::Hourly,
        content: false,
        params: &[],
        missing: "",
    };

    #[test]
    fn countries_builds_a_canonical_multi_value_filter_and_empty_is_unfiltered() {
        let schema = &[COUNTRIES];
        let empty = Options::defaults(schema);
        assert_eq!(countries(&LOG, "country", &empty, COUNTRIES.name), None);

        let several = Options::of(schema, [(COUNTRIES.name.to_owned(), OptionValue::Countries(vec![Arc::from("MNN#4"), Arc::from("KRR#1"), Arc::from("MNN#4")]))]).unwrap();
        assert_eq!(countries(&LOG, "country", &several, COUNTRIES.name), Some(Filter::new(1, [1, 4])));
        assert_eq!(countries(&LOG, "what", &several, COUNTRIES.name), None);

        let single = Options::of(&[COUNTRY], [(COUNTRY.name.to_owned(), OptionValue::Country(Some(Arc::from("KRR#2"))))]).unwrap();
        assert_eq!(country(&LOG, "country", &single, COUNTRY.name), Some(Filter::one(1, 2)));
    }
}
