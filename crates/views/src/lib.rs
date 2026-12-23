pub mod army_size;
pub mod breakdown;
pub mod chart;
pub mod choices;
pub mod common;
pub mod compare;
pub mod flow;
pub mod factories;
pub mod history;
mod labels;
pub mod lanes;
mod lines;
pub mod log;
pub mod matrix;
pub mod months;
mod options;
pub mod pairs;
pub mod registry;
pub mod series;
pub mod stamp;
pub mod table;
pub mod totals;
pub mod window;

use std::fmt;
use std::sync::Arc;

use dataset::{Descriptor, Instance, ParamError, State};
use widget_models::bars::{BarsModel, Bind};
use widget_data::frame::FrameControl;
use widget_data::model::Valid;

pub use dataset;
pub use options::{Choices, CountryColours, CountryScope, Drilled, Follow, Followed, Is, Lead, Look, OptionKind, OptionSpec, OptionValue, Options, Plain, Scoped, Unset, When};
pub(crate) use options::OptionError;
pub use window::{Base, Gain, LogAsk, Scope, Slice, Window};

pub const MEASURE: &str = "Measure";
pub const NO_PARTS: &str = "No Parts";

pub const AIR_WITH_PARTS: &[&str] = &["planes", "wings", "equipment"];

const PARTS_ONLY: &[(&str, &str, &[&str])] = &[("air-force-size", "mix", AIR_WITH_PARTS)];

pub fn unoffered(view: &View, choice: &str) -> Option<&'static str> {
    let (.., with) = PARTS_ONLY.iter().find(|(kind, name, _)| *kind == view.kind && *name == view.view)?;
    (!with.contains(&choice)).then_some(NO_PARTS)
}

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
    Upgrades,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    Fixed(&'static str),
    Option(&'static str),
    Rows(&'static str),
    Toggle { option: &'static str, on: &'static str, off: &'static str },
    Choice { option: &'static str, map: &'static [(&'static str, &'static str)], otherwise: &'static str },
    RangeStart,
    Campaign,
    Owned(&'static str),
}

pub(crate) fn rows_param(keys: &[Arc<str>]) -> String {
    let mut keys: Vec<&str> = keys.iter().map(|key| &**key).collect();
    keys.sort_unstable_by(|a, b| (a.len(), a).cmp(&(b.len(), b)));
    keys.dedup();
    keys.join(",")
}

#[derive(Clone, Copy, Debug)]
pub struct Read {
    pub dataset: &'static Descriptor,
    pub params: &'static [(&'static str, Param)],
}

pub use dataset::rows::Population;

pub(crate) const HEADER_ROWS: &[(&str, &str)] = &[("categories", "Categories"), ("leader", "Commanders"), ("faction", "Factions"), ("designs", "Designs"), ("templates", "Templates")];
pub(crate) const COUNTRY_FOLLOWING_ROWS: &[&str] = &["faction"];
pub(crate) const LANE_ROWS: &str = "Regions";

#[derive(Clone, Debug, PartialEq)]
pub enum Side {
    Read(Arc<State>),
    Without(widget_data::missing::Missing),
}

impl Side {
    pub fn same(&self, other: &Side) -> bool {
        match (self, other) {
            (Side::Read(a), Side::Read(b)) => Arc::ptr_eq(a, b) || a == b,
            (Side::Without(a), Side::Without(b)) => a == b,
            _ => false,
        }
    }

    pub fn same_ptr(&self, other: &Side) -> bool {
        match (self, other) {
            (Side::Read(a), Side::Read(b)) => Arc::ptr_eq(a, b),
            (Side::Without(a), Side::Without(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub enum WindowSide {
    Read(Slice),
    Without(widget_data::missing::Missing),
}

impl WindowSide {
    pub fn same(&self, other: &WindowSide) -> bool {
        match (self, other) {
            (WindowSide::Read(a), WindowSide::Read(b)) => a.same(b),
            (WindowSide::Without(a), WindowSide::Without(b)) => a == b,
            _ => false,
        }
    }

    pub fn follows(&self, earlier: &WindowSide) -> bool {
        match (self, earlier) {
            (WindowSide::Read(a), WindowSide::Read(b)) => a.follows(b),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Beside<'a> {
    country_colours: Option<&'a CountryColours>,
    reads: &'a [Read],
    sides: &'a [Side],
    window_reads: &'a [Read],
    windows: &'a [WindowSide],
}

impl<'a> Beside<'a> {
    pub const NONE: Beside<'static> = Beside { country_colours: None, reads: &[], sides: &[], window_reads: &[], windows: &[] };

    pub fn new(reads: &'a [Read], sides: &'a [Side]) -> Self {
        Beside { reads, sides, ..Self::NONE }
    }

    pub fn with_windows(reads: &'a [Read], sides: &'a [Side], window_reads: &'a [Read], windows: &'a [WindowSide]) -> Self {
        Beside { reads, sides, window_reads, windows, country_colours: None }
    }

    pub fn for_options(mut self, options: &'a Options) -> Self {
        self.country_colours = options.country_colours();
        self
    }

    pub fn of(&self, dataset: &Descriptor) -> Option<&'a Side> {
        self.reads.iter().zip(self.sides).find(|(read, _)| read.dataset.name == dataset.name).map(|(_, side)| side)
    }

    pub fn started(&self, dataset: &Descriptor) -> Vec<&'a Side> {
        self.reads.iter().zip(self.sides).filter(|(read, _)| read.dataset.name == dataset.name && read.params.iter().any(|(_, param)| matches!(param, Param::RangeStart))).map(|(_, side)| side).collect()
    }

    pub fn every(&self, dataset: &Descriptor) -> Vec<&'a Side> {
        self.reads.iter().zip(self.sides).filter(|(read, _)| read.dataset.name == dataset.name).map(|(_, side)| side).collect()
    }

    pub fn window(&self, dataset: &Descriptor) -> Option<&'a WindowSide> {
        self.window_reads.iter().zip(self.windows).find(|(read, _)| read.dataset.name == dataset.name).map(|(_, side)| side)
    }

    pub fn reads(&self) -> &'a [Read] {
        self.reads
    }
}

pub use widget_data::body::{Ask, Blocked};

pub fn not_recorded(reason: impl Into<widget_data::missing::Missing>) -> Blocked {
    Blocked::NotRecorded(reason.into())
}

pub fn recorded(state: &State) -> Result<(), Blocked> {
    match &state.missing {
        Some(why) => Err(not_recorded(why)),
        None => Ok(()),
    }
}

pub fn not_built(why: impl fmt::Display) -> Blocked {
    Blocked::NotRecorded(why.to_string().into())
}

pub type PerHour<M> = fn(&Options, &State, &Population, &Beside<'_>, i32) -> Result<Valid<M>, Blocked>;

pub struct Stepping<M> {
    pub project: fn(&Options, &Slice, &Beside<'_>, i32) -> Result<Valid<M>, Blocked>,
    pub step: fn(&Options, &Slice, &Beside<'_>, &mut Valid<M>, &[(i32, Gain)], i32) -> Result<(), Blocked>,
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
    Table(PerHour<widget_models::table::TableModel>),
    Meter(PerHour<widget_models::meter::MeterModel>),
    Breakdown(PerHour<widget_models::breakdown::BreakdownModel>),
    Card(PerHour<widget_models::card::CardModel>),
    Flow(PerHour<widget_models::flow::FlowModel>),
    HeatMatrix(PerHour<widget_models::heat::MatrixModel>),
    Upgrades(PerHour<widget_models::upgrades::UpgradesModel>),
    TimeChart(Stepping<widget_models::time_chart::TimeChartModel>),
    Timeline(Stepping<widget_models::timeline::TimelineModel>),
    HistoryTable(Stepping<widget_models::table::TableModel>),
    HeatLanes(Stepping<widget_models::heat::LanesModel>),
    Log(log::LogProgram),
    Stamped(Stamped),
}

#[derive(Clone, Copy)]
pub enum Stamped {
    Bars(PerHour<BarsModel>),
    Table(PerHour<widget_models::table::TableModel>),
    Meter(PerHour<widget_models::meter::MeterModel>),
    Breakdown(PerHour<widget_models::breakdown::BreakdownModel>),
    Card(PerHour<widget_models::card::CardModel>),
    Flow(PerHour<widget_models::flow::FlowModel>),
    HeatMatrix(PerHour<widget_models::heat::MatrixModel>),
    Upgrades(PerHour<widget_models::upgrades::UpgradesModel>),
    Log(log::LogProgram),
}

impl Program {
    pub fn log(&self) -> Option<log::LogProgram> {
        match self {
            Program::Log(program) | Program::Stamped(Stamped::Log(program)) => Some(*program),
            _ => None,
        }
    }

    pub fn trailing(&self, options: &Options) -> Option<Option<u32>> {
        match self {
            Program::TimeChart(s) => Some((s.trailing)(options)),
            Program::Timeline(s) => Some((s.trailing)(options)),
            Program::HistoryTable(s) => Some((s.trailing)(options)),
            Program::HeatLanes(s) => Some((s.trailing)(options)),
            Program::Log(_) | Program::Stamped(Stamped::Log(_)) => Some(None),
            Program::Bars(_) | Program::BarsAt(_) | Program::Table(_) | Program::Meter(_) | Program::Breakdown(_) | Program::Card(_) | Program::Flow(_) | Program::HeatMatrix(_) | Program::Upgrades(_) | Program::Stamped(_) => None,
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
            Program::Upgrades(_) => "Upgrades",
            Program::TimeChart(_) => "TimeChart",
            Program::Timeline(_) => "Timeline",
            Program::HistoryTable(_) => "HistoryTable",
            Program::HeatLanes(_) => "HeatLanes",
            Program::Log(_) => "Log",
            Program::Stamped(Stamped::Bars(_)) => "Stamped(Bars)",
            Program::Stamped(Stamped::Table(_)) => "Stamped(Table)",
            Program::Stamped(Stamped::Meter(_)) => "Stamped(Meter)",
            Program::Stamped(Stamped::Breakdown(_)) => "Stamped(Breakdown)",
            Program::Stamped(Stamped::Card(_)) => "Stamped(Card)",
            Program::Stamped(Stamped::Flow(_)) => "Stamped(Flow)",
            Program::Stamped(Stamped::HeatMatrix(_)) => "Stamped(HeatMatrix)",
            Program::Stamped(Stamped::Upgrades(_)) => "Stamped(Upgrades)",
            Program::Stamped(Stamped::Log(_)) => "Stamped(Log)",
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
    Beside { view: String, dataset: &'static str },
    Choices { view: String, option: &'static str, why: &'static str },
    Shown { view: String, option: &'static str, why: &'static str },
}

impl fmt::Display for ViewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ViewError::Dataset(name) => write!(f, "no dataset is named {name}"),
            ViewError::Param(e) => e.fmt(f),
            ViewError::Option(e) => e.fmt(f),
            ViewError::Beside { view, dataset } => write!(f, "{view} reads {dataset} beside its first read, and a read beside the first is hosted as a table at the playhead or a window of a log or history: {dataset} is a series, or the view's program takes nothing beside its first read"),
            ViewError::Choices { view, option, why } => write!(f, "{view} offers the option {option} from the recording's rows, and {why}"),
            ViewError::Shown { view, option, why } => write!(f, "{view} shows the option {option} only while another option holds a value, and {why}"),
        }
    }
}

impl std::error::Error for ViewError {}

impl View {
    pub fn id(&self) -> String {
        format!("{}/{}", self.kind, self.view)
    }

    pub fn measure(&self) -> Option<&'static OptionSpec> {
        self.options.iter().find(|spec| matches!(spec.kind, OptionKind::Measure { .. }))
    }

    pub fn header_rows(&self) -> Option<(&'static OptionSpec, &'static str)> {
        let listed = self.options.iter().find_map(|spec| HEADER_ROWS.iter().find(|(name, _)| *name == spec.name && matches!(spec.kind, OptionKind::Rows(_) | OptionKind::Row(_))).map(|(_, many)| (spec, *many)));
        let regions = || (self.family == Family::HeatLanes).then(|| self.options.iter().find(|spec| spec.name == widget_models::heat::PICKS && matches!(spec.kind, OptionKind::Rows(_))).map(|spec| (spec, LANE_ROWS))).flatten();
        listed.or_else(regions)
    }

    pub fn header_replaces_country(&self) -> bool {
        self.header_rows().is_some_and(|(spec, _)| COUNTRY_FOLLOWING_ROWS.contains(&spec.name))
    }

    pub fn control_of(&self, option: &str) -> Option<FrameControl> {
        let is = |spec: &OptionSpec| spec.name == option;
        let kind = self.options.iter().find(|spec| is(spec)).map(|spec| spec.kind.plain());
        let country = option == common::TOP.name || matches!(kind, Some(OptionKind::Country | OptionKind::Countries));
        let rows = matches!(kind, Some(OptionKind::Row(_) | OptionKind::Rows(_))) && ![lanes::ORDER, widget_models::heat::MATRIX_ORDER].contains(&option);
        let measure = self.measure().is_some_and(is) || self.header_rows().is_some_and(|(spec, _)| is(spec)) || country && self.header_replaces_country();
        let time = [chart::WINDOW.name, flow::PERIOD.name, flow::SINCE.name, flow::UNTIL.name].contains(&option);
        let control = if measure {
            FrameControl::Measure
        } else if country || rows {
            FrameControl::Country
        } else if time {
            FrameControl::Time
        } else {
            FrameControl::Menu
        };
        (option != chart::HIDDEN.name).then_some(control)
    }

    pub fn changed(&self, options: &Options, (next, chosen): (&View, &Options)) -> Vec<&'static OptionSpec> {
        let offered = |view: &View, held: &Options| view.options.iter().zip(held.shown(view.options)).filter_map(|(spec, shown)| shown.then_some(spec)).chain(view.looks()).collect::<Vec<_>>();
        let kept = offered(next, chosen);
        let known = |spec: &OptionSpec| kept.iter().find(|other| other.name == spec.name).zip(options.value(spec.name)).is_some_and(|(other, value)| other.check(value).is_ok());
        offered(self, options).into_iter().filter(|spec| known(spec) && options.differs(chosen, spec.name)).collect()
    }

    pub fn ranked(&self) -> bool {
        self.family == Family::Bars && matches!(self.view, "race" | "mix")
    }

    pub fn looks(&self) -> Vec<&'static OptionSpec> {
        let mut looks = Vec::new();
        let banded = matches!(self.family, Family::Bars | Family::Table | Family::TimeChart);
        if banded && self.options.iter().any(|spec| spec.name == common::FOLLOW.name) {
            looks.push(&common::HIGHLIGHT);
        }
        if self.family == Family::Bars && self.view == "race" {
            looks.push(&common::RANK_CHANGES);
        }
        let countries = |kind: &OptionKind| matches!(kind, OptionKind::Country | OptionKind::Countries | OptionKind::Shown { kind: options::Plain::Country | options::Plain::Countries, .. });
        if self.family != Family::Upgrades && self.options.iter().any(|spec| countries(&spec.kind)) {
            looks.push(&common::NAMES);
        }
        looks
    }

    pub fn options(&'static self, given: impl IntoIterator<Item = (String, OptionValue)>) -> Result<Options, ViewError> {
        let looks = self.looks();
        let mut look = Look::default();
        let mut rest = Vec::new();
        for (name, value) in given {
            match (looks.iter().find(|spec| spec.name == name), value) {
                (Some(spec), OptionValue::Toggle(on)) if spec.name == common::HIGHLIGHT.name => look.emphasis = on,
                (Some(spec), OptionValue::Toggle(on)) if spec.name == common::NAMES.name => look.names = on,
                (Some(_), OptionValue::Toggle(on)) => look.cues = on,
                (Some(spec), _) => return Err(ViewError::Option(OptionError::Invalid { option: spec.name, why: "a value of another kind" })),
                (None, value) => rest.push((name, value)),
            }
        }
        Options::of(self.options, rest).map(|options| options.looking(look)).map_err(ViewError::Option)
    }

    pub fn unbound(&self, options: &Options) -> Option<Choose> {
        let choose = self.choose?;
        let set = |spec: &OptionSpec| options.row(spec.name).is_some() || !options.rows(spec.name).is_empty();
        let follows = |spec: &OptionSpec| spec.kind.choices().is_some_and(|choices| choices.unset.follows());
        let leads = |spec: &OptionSpec| spec.kind.choices().is_some_and(|choices| matches!(choices.unset, Unset::Lead(_))) && options.country(common::COUNTRY.name).is_some();
        let open = match self.options.iter().find(|spec| spec.name == choose.option) {
            Some(spec) if spec.kind.choices().is_some() => !set(spec) && !leads(spec),
            _ => options.country(choose.option).is_none() && !self.options.iter().any(|spec| follows(spec) && set(spec)),
        };
        open.then_some(choose)
    }

    pub fn prompt(&self, options: &Options) -> Option<widget_data::body::Choice> {
        let choose = self.unbound(options)?;
        let choices = self.options.iter().find(|spec| spec.name == choose.option).and_then(|spec| spec.kind.choices());
        Some(match choices {
            Some(choices) => widget_data::body::Choice::Row { prompt: None, action: choices.choose },
            None => widget_data::body::Choice::Country { prompt: Some(choose.prompt.to_owned()) },
        })
    }

    pub fn beside(&self) -> &[Read] {
        self.reads.get(1..).unwrap_or(&[])
    }

    pub fn sides(&self) -> Vec<Read> {
        let mut sides = self.beside().to_vec();
        let chooses_countries = self.options.iter().any(|o| matches!(o.kind.plain(), OptionKind::Country | OptionKind::Countries));
        let names_followed = self.family == Family::Bars && self.options.iter().any(|o| o.name == common::FOLLOW.name);
        if ((self.program.log().is_some() && chooses_countries) || names_followed) && !sides.iter().any(|read| read.dataset.name == dataset::holders::HOLDERS.name) {
            sides.push(series::HOLDERS);
        }
        sides
    }

    pub fn starts(&self) -> Vec<bool> {
        self.sides().iter().map(|read| read.params.iter().any(|(_, param)| matches!(param, Param::RangeStart))).collect()
    }

    pub fn campaigns(&self) -> Vec<bool> {
        self.sides().iter().map(|read| read.params.iter().any(|(_, param)| matches!(param, Param::Campaign))).collect()
    }

    pub fn hosted(&self) -> Result<(), ViewError> {
        let primary_series = self.reads.first().is_some_and(|read| read.dataset.shape == dataset::Shape::Series);
        let max_beside = match self.program {
            Program::Bars(_) if primary_series => 1,
            Program::Bars(_) => 0,
            _ => usize::MAX,
        };
        if let Some(read) = self.beside().get(max_beside) {
            return Err(ViewError::Beside { view: self.id(), dataset: read.dataset.name });
        }
        if let Some(read) = self.beside().iter().find(|read| read.dataset.shape == dataset::Shape::Series) {
            return Err(ViewError::Beside { view: self.id(), dataset: read.dataset.name });
        }
        for option in self.options {
            choices::hosted(self, option).map_err(|why| ViewError::Choices { view: self.id(), option: option.name, why })?;
        }
        if let Some((option, why)) = options::refused(self.options) {
            return Err(ViewError::Shown { view: self.id(), option, why });
        }
        Ok(())
    }

    pub fn sources(&self, options: &Options) -> Result<Vec<Instance>, ViewError> {
        self.reads
            .first()
            .into_iter()
            .copied()
            .chain(self.sides())
            .map(|read| {
                let descriptor = read.dataset;
                let values: Vec<(&str, std::borrow::Cow<'_, str>)> = read
                    .params
                    .iter()
                    .filter(|(_, param)| !matches!(param, Param::RangeStart | Param::Campaign | Param::Owned(_)))
                    .map(|(name, param)| {
                        let value = match param {
                            Param::RangeStart | Param::Campaign | Param::Owned(_) => unreachable!("a time mark or the rows asked for is no dataset parameter"),
                            Param::Fixed(v) => std::borrow::Cow::Borrowed(*v),
                            Param::Option(o) => std::borrow::Cow::Borrowed(options.choice(o)),
                            Param::Rows(o) => std::borrow::Cow::Owned(rows_param(options.rows(o))),
                            Param::Toggle { option, on, off } => std::borrow::Cow::Borrowed(if options.toggle(option) { *on } else { *off }),
                            Param::Choice { option, map, otherwise } => std::borrow::Cow::Borrowed(map.iter().find(|(from, _)| *from == options.choice(option)).map_or(*otherwise, |(_, to)| *to)),
                        };
                        (*name, value)
                    })
                    .collect();
                let owned = read.params.iter().find_map(|(_, param)| match param {
                    Param::Owned(option) => options.country(option),
                    _ => None,
                });
                let instance = descriptor.params(values.iter().map(|(name, value)| (*name, &**value))).map(|p| descriptor.instance(p)).map_err(ViewError::Param)?;
                Ok(match owned {
                    Some(tag) => instance.only(&format!("{tag}#")),
                    None => instance,
                })
            })
            .collect()
    }
}

pub static VIEWS: &[&View] = &[&army_size::RACE, &army_size::MIX, &army_size::TABLE, &lines::ARMY_LINES, &factories::RACE, &factories::MIX, &factories::COUNTRY_VIEW, &factories::SOURCES_OVER_TIME, &lines::FACTORY_LINES];
