mod army_size;
pub mod common;
mod factories;
pub mod history;
mod options;
pub mod series;
pub mod window;

use std::fmt;

use dataset::{Descriptor, Instance, ParamError, State};
use widget_bars::{BarsModel, Bind};
use widget_core::model::Valid;

pub use dataset;
pub use options::{OptionError, OptionKind, OptionSpec, OptionValue, Options};
pub use window::{Base, Gain, Scope, Slice, Window};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Bars,
    Table,
    Meter,
    Breakdown,
    Card,
    Flow,
    HeatMatrix,
    TimeChart,
    Timeline,
    HeatLanes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    Fixed(&'static str),
    Option(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct Read {
    pub dataset: &'static Descriptor,
    pub params: &'static [(&'static str, Param)],
}

pub use dataset::rows::Population;

pub type PerHour<M> = fn(&Options, &State, &Population, i32) -> Result<Valid<M>, String>;

pub struct Stepping<M> {
    pub project: fn(&Options, &Slice, i32) -> Result<Valid<M>, String>,
    pub step: fn(&Options, &mut Valid<M>, &[(i32, Gain)], i32) -> Result<(), String>,
    pub trailing: fn(&Options) -> Option<u32>,
}

impl<M> Clone for Stepping<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for Stepping<M> {}

#[derive(Clone, Copy)]
pub enum Program {
    Bars(fn(&Options) -> Bind),
    BarsAt(PerHour<BarsModel>),
    Table(PerHour<widget_table::TableModel>),
    Meter(PerHour<widget_meter::MeterModel>),
    Breakdown(PerHour<widget_breakdown::BreakdownModel>),
    Card(PerHour<widget_card::CardModel>),
    Flow(PerHour<widget_flow::FlowModel>),
    HeatMatrix(PerHour<widget_heat::MatrixModel>),
    TimeChart(Stepping<widget_time_chart::TimeChartModel>),
    Timeline(Stepping<widget_timeline::TimelineModel>),
    HeatLanes(Stepping<widget_heat::LanesModel>),
}

impl Program {
    pub fn trailing(&self, options: &Options) -> Option<Option<u32>> {
        match self {
            Program::TimeChart(s) => Some((s.trailing)(options)),
            Program::Timeline(s) => Some((s.trailing)(options)),
            Program::HeatLanes(s) => Some((s.trailing)(options)),
            Program::Bars(_) | Program::BarsAt(_) | Program::Table(_) | Program::Meter(_) | Program::Breakdown(_) | Program::Card(_) | Program::Flow(_) | Program::HeatMatrix(_) => None,
        }
    }
}

impl fmt::Debug for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Program::Bars(_) => "Bars",
            Program::BarsAt(_) => "BarsAt",
            Program::Table(_) => "Table",
            Program::Meter(_) => "Meter",
            Program::Breakdown(_) => "Breakdown",
            Program::Card(_) => "Card",
            Program::Flow(_) => "Flow",
            Program::HeatMatrix(_) => "HeatMatrix",
            Program::TimeChart(_) => "TimeChart",
            Program::Timeline(_) => "Timeline",
            Program::HeatLanes(_) => "HeatLanes",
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
    Reads { view: String, datasets: Vec<&'static str> },
}

impl fmt::Display for ViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ViewError::Dataset(name) => write!(f, "no dataset is named {name}"),
            ViewError::Param(e) => e.fmt(f),
            ViewError::Option(e) => e.fmt(f),
            ViewError::Reads { view, datasets } => write!(f, "{view} reads {} datasets ({}), and a view is hosted on exactly one until a projection can take several", datasets.len(), datasets.join(", ")),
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
                let descriptor = read.dataset;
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

pub static VIEWS: &[&View] = &[&army_size::RACE, &army_size::MIX, &army_size::TABLE, &factories::RACE, &factories::MIX, &factories::COUNTRY_VIEW];

#[cfg(test)]
mod tests;
