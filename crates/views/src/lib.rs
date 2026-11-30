mod army_size;
pub mod common;
mod factories;
mod options;

use std::fmt;

use dataset::{Instance, ParamError, State};
use widget_bars::{BarsModel, Bind};
use widget_core::model::Valid;

pub use dataset;
pub use linkme;
pub use options::{OptionError, OptionKind, OptionSpec, OptionValue, Options};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Bars,
    Table,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    Fixed(&'static str),
    Option(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct Read {
    pub dataset: &'static str,
    pub params: &'static [(&'static str, Param)],
}

pub use dataset::rows::Population;

pub type PerHour = fn(&Options, &State, &Population, i32) -> Result<Valid<BarsModel>, String>;

pub type TableAt = fn(&Options, &State, &Population, i32) -> Result<Valid<widget_table::TableModel>, String>;

#[derive(Clone, Copy)]
pub enum Program {
    Bars(fn(&Options) -> Bind),
    BarsAt(PerHour),
    Table(TableAt),
}

impl fmt::Debug for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Program::Bars(_) => "Bars",
            Program::BarsAt(_) => "BarsAt",
            Program::Table(_) => "Table",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choose {
    pub option: &'static str,
    pub prompt: &'static str,
}

#[derive(Debug)]
pub struct View {
    pub kind: &'static str,
    pub view: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub family: Family,
    pub reads: &'static [Read],
    pub options: &'static [OptionSpec],
    pub program: Program,
    pub choose: Option<Choose>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewError {
    Dataset(&'static str),
    Param(ParamError),
    Option(OptionError),
}

impl fmt::Display for ViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ViewError::Dataset(name) => write!(f, "no dataset is named {name}"),
            ViewError::Param(e) => e.fmt(f),
            ViewError::Option(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ViewError {}

impl View {
    pub fn id(&self) -> String {
        format!("{}/{}", self.kind, self.view)
    }

    pub fn options(&'static self, given: impl IntoIterator<Item = (String, OptionValue)>) -> Result<Options, ViewError> {
        Options::of(self.options, given).map_err(ViewError::Option)
    }

    pub fn unbound(&self, options: &Options) -> Option<Choose> {
        self.choose.filter(|choose| options.country(choose.option).is_none())
    }

    pub fn sources(&self, options: &Options) -> Result<Vec<Instance>, ViewError> {
        self.reads
            .iter()
            .map(|read| {
                let descriptor = dataset::find(read.dataset).ok_or(ViewError::Dataset(read.dataset))?;
                let given = read.params.iter().map(|(name, param)| {
                    let value = match param {
                        Param::Fixed(v) => *v,
                        Param::Option(o) => options.choice(o),
                    };
                    (*name, value)
                });
                descriptor.params(given).map(|p| descriptor.instance(p)).map_err(ViewError::Param)
            })
            .collect()
    }
}

#[linkme::distributed_slice]
pub static VIEWS: [&'static View];

#[macro_export]
macro_rules! register {
    ($view:path) => {
        const _: () = {
            #[$crate::linkme::distributed_slice($crate::VIEWS)]
            #[linkme(crate = $crate::linkme)]
            static REGISTERED: &'static $crate::View = &$view;
        };
    };
}

pub fn all() -> impl Iterator<Item = &'static View> {
    let mut all: Vec<&'static View> = VIEWS.iter().copied().collect();
    all.sort_by_key(|v| (v.kind, v.view));
    all.into_iter()
}

pub fn find(kind: &str, view: &str) -> Option<&'static View> {
    VIEWS.iter().copied().find(|v| v.kind == kind && v.view == view)
}

#[cfg(test)]
mod tests;
