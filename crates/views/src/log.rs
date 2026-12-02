use dataset::Descriptor;
use dataset::log::Filter;
use dataset::log_read::Page;
use widget_core::model::Valid;
use widget_table::TableModel;

use crate::window::{Base, Gain, Slice};
use crate::{Beside, Options};

pub const ROWS: u32 = 256;

const NOT_LOG: &str = "This table reads a log window, and its source answered another kind";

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
    Ok(slice.window.gains(None, through, entries))
}

pub fn project(program: &LogProgram, options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    (program.project)(options, &page(slice, hour)?, beside, hour)
}

pub fn column(descriptor: &Descriptor, key: &str) -> Option<u8> {
    descriptor.columns.iter().position(|c| c.key == key && c.indexed).and_then(|at| u8::try_from(at).ok())
}

pub fn country(descriptor: &Descriptor, key: &str, options: &Options, option: &str) -> Option<Filter> {
    let column = column(descriptor, key)?;
    let slot = options.country(option)?.rsplit_once('#')?.1.parse().ok()?;
    Some(Filter { column, value: slot })
}
