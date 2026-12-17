
use engine_executable::executable_tables::{RuntimeTable, view};

pub static GLOBAL: RuntimeTable<&'static [&'static str]> =
    RuntimeTable::new(|| view(|tables| &tables.variables, |table| &table.global[..]));

pub static COUNTRY: RuntimeTable<&'static [&'static str]> =
    RuntimeTable::new(|| view(|tables| &tables.variables, |table| &table.country[..]));

pub static STATE: RuntimeTable<&'static [&'static str]> =
    RuntimeTable::new(|| view(|tables| &tables.variables, |table| &table.state[..]));

pub static CHARACTER: RuntimeTable<&'static [&'static str]> =
    RuntimeTable::new(|| view(|tables| &tables.variables, |table| &table.unit_leader[..]));

pub static ORGANISATION: RuntimeTable<&'static [&'static str]> = RuntimeTable::new(|| {
    view(
        |tables| &tables.variables,
        |table| &table.industrial_organisation[..],
    )
});

pub static PROJECT: RuntimeTable<&'static [&'static str]> =
    RuntimeTable::new(|| view(|tables| &tables.variables, |table| &table.project[..]));

pub fn contains(table: &'static RuntimeTable<&'static [&'static str]>, name: &[u8]) -> Result<bool, String> {
    let table = *table.get().map_err(ToString::to_string)?;
    Ok(table
        .binary_search_by(|entry| entry.as_bytes().cmp(name))
        .is_ok())
}

