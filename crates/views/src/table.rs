use std::sync::Arc;

use dataset::State;
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Direction, Fixed, Format, Reason, TextValue, Value};
use widget_models::table::{BarsMode, Col, ColumnMut, Figure, Kind, Status, StatusMark, TableBuilder, TableModel, TipLine, Tone, Who, kind};

use crate::common::{COUNTRIES, FOLLOW, TOP, contenders};
use crate::{Beside, Options, Population};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Figure(&'static str),
    Plain(&'static str),
    Measured { key: &'static str, unit: Option<&'static str>, short: Option<&'static str> },
    Percent { key: &'static str, decimals: u8 },
    Fixed { key: &'static str, decimals: u8 },
    OutOf { value: &'static str, of: &'static str, label: Option<&'static str>, tips: &'static [&'static str] },
    Family(&'static str),
    Text(&'static str),
    Identity(&'static Shown),
    Status { key: &'static str, running: &'static str },
    Date(&'static str),
    Track(&'static str),
    Who { name: &'static str, art: &'static str },
    Sorted { shown: &'static Shown, by: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub struct TableLook {
    pub who: &'static str,
    pub countries: bool,
    pub shown: &'static [Shown],
    pub sort: Option<(&'static str, Direction)>,
    pub ranked: bool,
    pub absent: &'static str,
    pub missing: &'static str,
    pub empty: &'static str,
    pub noun: Option<(&'static str, &'static str)>,
    pub words: &'static [(&'static str, &'static str)],
    pub tones: &'static [(&'static str, Tone)],
    pub every_bar: bool,
}

impl TableLook {
    fn word(&self, key: &str) -> Option<&'static str> {
        self.words.iter().find(|(column, _)| *column == key).map(|(_, word)| *word)
    }

    fn tone(&self, key: &str) -> Option<Tone> {
        self.tones.iter().find(|(column, _)| *column == key).map(|(_, tone)| *tone)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Subject {
    Key(fn(&str) -> Option<String>),
}

#[derive(Clone, Copy, Debug)]
pub struct Link {
    pub detail: &'static str,
    pub name: &'static str,
    pub subject: Subject,
}

pub const EFFICIENCY_BAR: &str = "efficiencyBar";
pub const LOOK: &[&str] = &[EFFICIENCY_BAR];
pub mod kinds {
    pub const COUNTRY_EVENTS: &str = "countryEvents";
    pub const WORLD_NEWS: &str = "worldNews";
    pub const AIR_ACE_EVENTS: &str = "airAceEvents";
    pub const WAR_DECLARED: &str = "warDeclared";
    pub const WAR_STARTED: &str = "warStarted";
    pub const JOINED_WAR: &str = "joinedWar";
    pub const CAPITULATED: &str = "capitulated";
    pub const ANNEXED: &str = "annexed";
    pub const CEASED_TO_EXIST: &str = "ceasedToExist";
    pub const PEACE: &str = "peace";
    pub const PEACE_CONFERENCE: &str = "peaceConference";
    pub const STATE_TRANSFERRED: &str = "stateTransferred";
    pub const RELEASED: &str = "released";
    pub const CIVIL_WAR: &str = "civilWar";
    pub const NUCLEAR_STRIKE: &str = "nuclearStrike";
    pub const JOINED_FACTION: &str = "joinedFaction";
    pub const LEFT_FACTION: &str = "leftFaction";
    pub const BECAME_SUBJECT: &str = "becameSubject";
    pub const GUARANTEED: &str = "guaranteed";
    pub const ACTIVE: &str = "active";
    pub const AVAILABLE: &str = "available";
    pub const COMPLETED: &str = "completed";
    pub const FAILED: &str = "failed";
    pub const CANCELLED: &str = "cancelled";
    pub const TIMED_OUT: &str = "timedOut";
    pub const REMOVED: &str = "removed";

    pub const SECTIONS: &[(&str, &[&str])] = &[
        ("Status", &[ACTIVE, AVAILABLE, COMPLETED, FAILED, CANCELLED, TIMED_OUT, REMOVED]),
        ("Events", &[COUNTRY_EVENTS, WORLD_NEWS, AIR_ACE_EVENTS]),
        ("War And Peace", &[WAR_DECLARED, WAR_STARTED, JOINED_WAR, CAPITULATED, ANNEXED, CEASED_TO_EXIST, PEACE, PEACE_CONFERENCE, STATE_TRANSFERRED, RELEASED, CIVIL_WAR, NUCLEAR_STRIKE]),
        ("Diplomacy And Factions", &[JOINED_FACTION, LEFT_FACTION, BECAME_SUBJECT, GUARANTEED]),
    ];

    pub fn section(option: &str) -> Option<&'static str> {
        SECTIONS.iter().find(|(_, names)| names.contains(&option)).map(|(caption, _)| *caption)
    }
}

const NO_NAME: &str = "The recording holds no name for this country.";

enum Column {
    Figure(usize, Col<kind::Figure>),
    OutOf { value: usize, of: usize, tips: Vec<usize>, id: Col<kind::Figure> },
    Text(usize, Col<kind::Text>),
    Status { at: usize, running: &'static str, id: Col<kind::Status> },
    Date(usize, Col<kind::Date>),
    Track(usize, Col<kind::Figure>),
    Who(usize, Option<usize>, Col<kind::Who>),
    Key(usize, Col<kind::Figure>),
}

impl Column {
    fn key(&self, t: &Table) -> String {
        let at = match self {
            Column::Figure(c, _) | Column::OutOf { value: c, .. } | Column::Status { at: c, .. } | Column::Text(c, _) | Column::Date(c, _) | Column::Track(c, _) | Column::Who(c, _, _) | Column::Key(c, _) => *c,
        };
        t.columns()[at].key.to_string()
    }
}

fn keyed<K>(column: ColumnMut<'_, K>, (key, identity): (Option<Col<kind::Figure>>, bool), look: &TableLook, spec: &str) -> Col<K> {
    let column = if identity { column.keep() } else { column };
    let column = match look.word(spec) {
        Some(word) => column.inapplicable(word),
        None => column,
    };
    let column = match look.tone(spec) {
        Some(tone) => column.tone(tone),
        None => column,
    };
    match key {
        Some(key) => column.sort_by(key).id(),
        None => column.id(),
    }
}

pub fn withheld(population: &Population) -> Option<String> {
    match (&population.refused, population.unplaced) {
        (Some(why), _) => Some(why.as_str().to_owned()),
        (None, 0) => None,
        (None, 1) => Some("The ranking is incomplete: 1 contender is not placed.".to_owned()),
        (None, n) => Some(format!("The ranking is incomplete: {n} contenders are not placed.")),
    }
}

fn filled(value: &Value) -> Figure {
    let bar = value.measured().and_then(|points| Fixed::new(points.units(), points.scale().checked_add(2)?).ok()).map(|fraction| {
        if fraction.is_negative() {
            Fixed::integer(0)
        } else if fraction > Fixed::integer(1) {
            Fixed::integer(1)
        } else {
            fraction
        }
    });
    let figure = Figure::of(value.clone());
    match bar {
        Some(fraction) => figure.bar(Value::known(fraction)),
        None => figure,
    }
}

fn reason(text: &str) -> Reason {
    dataset::rows::reason(text)
}

pub fn text(t: &Table, row: usize, column: Option<usize>) -> Option<TextValue> {
    match column.map(|c| t.cell(row, c)) {
        Some(Cell::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

pub fn row_who(t: &Table, row: usize, name: Option<usize>, paint: Option<usize>, art: Option<usize>, colours: Option<&crate::CountryColours>) -> Who {
    let mut who = Who::new(text(t, row, name).unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME))));
    who.paint = widget_data::series::country_paint(colours, t.rows()[row].key.as_str()).or_else(|| paint.and_then(|c| t.cell(row, c).paint()));
    if let Some(Cell::Art(a)) = art.map(|c| t.cell(row, c)) {
        who = who.art(a.clone());
    }
    who
}

const UNSUMMED: &str = "The rows' figures are too large to add together.";
const NO_COLUMN: &str = "Nothing here can be added up";
const NO_FIGURE: &str = "A figure to add up was not recorded";

pub fn column_total(state: &State, key: &str, format: Format, unit: &str) -> widget_data::frame::Total {
    let t = &state.table;
    let value = match t.column(key) {
        Some(c) => {
            let values: Vec<Value> = (0..t.len()).map(|row| t.cell(row, c).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_FIGURE)))).collect();
            Value::sum(values.iter()).unwrap_or_else(|_| Value::NotRecorded(reason(UNSUMMED)))
        }
        None => Value::NotRecorded(reason(NO_COLUMN)),
    };
    widget_data::frame::Total { value, format, unit: Some(Arc::from(unit)), out: None }
}

pub fn table(look: &TableLook, options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, crate::Blocked> {
    built(look, Adds::Plain, options, state, population, beside, hour)
}

pub fn linked(look: &TableLook, link: &Link, options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, crate::Blocked> {
    built(look, Adds::Linked(link), options, state, population, beside, hour)
}

pub fn tipped(look: &TableLook, tips: &[&str], options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, crate::Blocked> {
    built(look, Adds::Tipped(tips), options, state, population, beside, hour)
}

#[derive(Clone, Copy, Debug)]
pub struct Said<'a> {
    pub basis: &'a str,
    pub labels: &'a [(&'a str, &'a str)],
}

pub fn said(look: &TableLook, said: Said<'_>, options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, crate::Blocked> {
    built(look, Adds::Said(said), options, state, population, beside, hour)
}

fn tip(t: &Table, row: usize, column: usize, absent: &Reason) -> Option<TipLine> {
    let spec = &t.columns()[column];
    Some(match t.cell(row, column) {
        Cell::Empty => return None,
        Cell::Text(text) => TipLine::text(Arc::clone(&spec.label), text.clone()),
        cell => TipLine::value(Arc::clone(&spec.label), cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone())), spec.format.clone()),
    })
}

#[derive(Clone, Copy)]
enum Adds<'a> {
    Plain,
    Linked(&'a Link),
    Tipped(&'a [&'a str]),
    Said(Said<'a>),
}

fn built(look: &TableLook, adds: Adds<'_>, options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, crate::Blocked> {
    let (link, tips): (Option<&Link>, &[&str]) = match adds {
        Adds::Plain => (None, &[]),
        Adds::Linked(link) => (Some(link), &[]),
        Adds::Tipped(tips) => (None, tips),
        Adds::Said(_) => (None, &[]),
    };
    let said = match adds {
        Adds::Said(said) => Some(said),
        _ => None,
    };
    let label_of = |spec: &widget_data::model::Column| -> std::sync::Arc<str> {
        said.and_then(|s| s.labels.iter().find(|(key, _)| *key == &*spec.key)).map_or_else(|| std::sync::Arc::clone(&spec.label), |(_, label)| std::sync::Arc::from(*label))
    };
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or_else(|| look.missing.to_owned());
    let absent = reason(look.absent);
    let tipping = tips.iter().map(|key| column(key)).collect::<Result<Vec<usize>, String>>().map_err(crate::not_recorded)?;
    let mut b = TableBuilder::new(hour);
    let first = b.who(if look.countries { "country" } else { "item" }, look.who).pinned().id();
    let mut columns: Vec<Column> = Vec::new();
    for shown in look.shown {
        let (shown, identity) = match *shown {
            Shown::Identity(Shown::Family(_) | Shown::Identity(_)) => return Err(crate::not_recorded(format!("{}: only a single shown column names the row", look.missing))),
            Shown::Identity(inner) => (inner, true),
            _ => (shown, false),
        };
        let (shown, key) = match *shown {
            Shown::Sorted { shown: Shown::Family(_) | Shown::Sorted { .. } | Shown::Identity(_), .. } => return Err(crate::not_recorded(format!("{}: only a single shown column takes a sort key", look.missing))),
            Shown::Sorted { shown, by } => {
                let c = column(by).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                let id = b.figure(&format!("sort:{}", spec.key), &spec.label, spec.format.clone()).hidden().keep().unsortable().absent(absent.clone()).id();
                columns.push(Column::Key(c, id));
                (*shown, Some(id))
            }
            shown => (shown, None),
        };
        match shown {
            Shown::Figure(key_column) => {
                let c = column(key_column).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                columns.push(Column::Figure(c, keyed(b.figure(&spec.key, &label_of(spec), spec.format.clone()).bars().absent(absent.clone()), (key, identity), look, &spec.key)));
            }
            Shown::Plain(key_column) => {
                let c = column(key_column).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                columns.push(Column::Figure(c, keyed(b.figure(&spec.key, &label_of(spec), spec.format.clone()).absent(absent.clone()), (key, identity), look, &spec.key)));
            }
            Shown::Measured { key: key_column, unit, short } => {
                let c = column(key_column).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                let mut col = b.figure(&spec.key, &label_of(spec), spec.format.clone()).bars().absent(absent.clone());
                if let Some(unit) = unit {
                    col = col.unit(unit);
                }
                if let Some(short) = short {
                    col = col.short(short);
                }
                columns.push(Column::Figure(c, keyed(col, (key, identity), look, &spec.key)));
            }
            Shown::Percent { key: key_column, decimals } => {
                let c = column(key_column).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                columns.push(Column::Figure(c, keyed(b.figure(&spec.key, &spec.label, Format::RecordedPercent(decimals)).bars().absent(absent.clone()), (key, identity), look, &spec.key)));
            }
            Shown::Fixed { key: key_column, decimals } => {
                let c = column(key_column).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                let format = Format::Number(widget_data::format::NumberFormat::new(decimals).fixed());
                columns.push(Column::Figure(c, keyed(b.figure(&spec.key, &spec.label, format).bars().absent(absent.clone()), (key, identity), look, &spec.key)));
            }
            Shown::OutOf { value, of, label, tips } => {
                let c = column(value).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                let id = keyed(b.figure_as(&spec.key, label.unwrap_or(&spec.label), spec.format.clone(), Kind::OutOf).absent(absent.clone()), (key, identity), look, &spec.key);
                let tips = tips.iter().map(|tip| column(tip)).collect::<Result<_, _>>().map_err(crate::not_recorded)?;
                columns.push(Column::OutOf { value: c, of: column(of).map_err(crate::not_recorded)?, tips, id });
            }
            Shown::Family(prefix) => {
                for (c, spec) in t.columns().iter().enumerate().filter(|(_, spec)| spec.key.starts_with(prefix)) {
                    columns.push(Column::Figure(c, keyed(b.figure(&spec.key, &spec.label, spec.format.clone()).bars().absent(absent.clone()), (None, identity), look, &spec.key)));
                }
            }
            Shown::Text(key_column) => {
                let c = column(key_column).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                columns.push(Column::Text(c, keyed(b.text(&spec.key, &spec.label), (key, identity), look, &spec.key)));
            }
            Shown::Status { key: key_column, running } => {
                let c = column(key_column).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                columns.push(Column::Status { at: c, running, id: keyed(b.status(&spec.key, &spec.label), (key, identity), look, &spec.key) });
            }
            Shown::Date(key_column) => {
                let c = column(key_column).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                columns.push(Column::Date(c, keyed(b.date(&spec.key, &spec.label), (key, identity), look, &spec.key)));
            }
            Shown::Track(key_column) => {
                let c = column(key_column).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                columns.push(Column::Track(c, keyed(b.figure_as(&spec.key, &spec.label, spec.format.clone(), Kind::Track).absent(absent.clone()), (key, identity), look, &spec.key)));
            }
            Shown::Who { name, art } => {
                let c = column(name).map_err(crate::not_recorded)?;
                let spec = &t.columns()[c];
                columns.push(Column::Who(c, t.column(art), keyed(b.who(&spec.key, &spec.label), (key, identity), look, &spec.key)));
            }
            Shown::Sorted { .. } | Shown::Identity(_) => return Err(crate::not_recorded(format!("{}: only a single shown column takes a sort key", look.missing))),
        }
    }
    if let Some((key, direction)) = look.sort {
        match columns.iter().find(|c| !matches!(c, Column::Key(..)) && c.key(t) == key) {
            Some(Column::Figure(_, id) | Column::OutOf { id, .. }) => b.sort(*id, direction),
            Some(Column::Text(_, id)) => b.sort(*id, direction),
            Some(Column::Status { id, .. }) => b.sort(*id, direction),
            Some(Column::Date(_, id)) => b.sort(*id, direction),
            Some(Column::Track(_, id)) => b.sort(*id, direction),
            Some(Column::Who(_, _, id)) => b.sort(*id, direction),
            Some(Column::Key(..)) | None => return Err(crate::not_recorded(look.missing)),
        };
    }
    match withheld(population) {
        Some(why) => {
            b.warn(&why);
        }
        None if look.ranked => {
            b.ranked();
        }
        None => {}
    }
    let (rows, missing) = if look.countries {
        if options.countries(COUNTRIES.name).is_empty()
            && let Some(top) = options.count(TOP.name)
        {
            b.top(top);
        }
        if let Some(follow) = options.country(FOLLOW.name) {
            let held: Vec<_> = dataset::rows::holders(t, follow).collect();
            b.follow(match held[..] {
                [one] => one.as_str(),
                _ => follow,
            });
        }
        b.emphasis(options.emphasis());
        let figures: Option<Vec<usize>> = columns.iter().filter(|c| !matches!(c, Column::Key(..))).map(|c| match c {
            Column::Figure(at, _) | Column::Track(at, _) | Column::OutOf { value: at, .. } => Some(*at),
            _ => None,
        }).collect();
        let found = contenders(options, t, &figures.unwrap_or_default());
        (found.rows, found.missing)
    } else {
        ((0..t.len()).collect(), Vec::new())
    };
    let (name, paint, art) = (t.column(dataset::NAME.key), t.column(dataset::PAINT.key), t.column(dataset::ART.key));
    let subject_of = |key: &str| match link?.subject {
        Subject::Key(of) => of(key),
    };
    let colours = if look.countries { options.country_colours() } else { None };
    for &i in &rows {
        let key = t.rows()[i].key.as_str();
        let mut r = b.row(key).who(first, row_who(t, i, name, paint, art, colours));
        for c in &columns {
            r = match c {
                Column::Figure(at, id) | Column::Key(at, id) => r.value(*id, t.cell(i, *at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()))),
                Column::OutOf { value, of, tips, id } => {
                    let read = |at: usize| t.cell(i, at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()));
                    let tips = tips.iter().map(|&at| TipLine::value(t.columns()[at].label.clone(), read(at), t.columns()[at].format.clone()).of_column(t.columns()[at].key.clone())).collect();
                    let value = read(*value);
                    let of = (!matches!(value, Value::NotApplicable(_))).then(|| read(*of));
                    r.figure(*id, Figure { of, tips, ..Figure::of(value) })
                }
                Column::Text(at, id) => r.text(*id, text(t, i, Some(*at)).unwrap_or_else(|| TextValue::NotRecorded(absent.clone()))),
                Column::Status { at, running, id } => {
                    let word = text(t, i, Some(*at)).unwrap_or_else(|| TextValue::NotRecorded(absent.clone()));
                    let tone = if word.text().is_some_and(|w| w.as_str() == *running) { Tone::Positive } else { Tone::Muted };
                    r.status(*id, Status { word, mark: StatusMark::Dot, tone })
                }
                Column::Date(at, id) => r.date(*id, t.cell(i, *at).value().cloned().unwrap_or_else(|| Value::NotRecorded(absent.clone()))),
                Column::Track(at, id) => r.figure(*id, filled(t.cell(i, *at).value().unwrap_or(&Value::NotRecorded(absent.clone())))),
                Column::Who(at, art, id) => r.who(*id, row_who(t, i, Some(*at), None, *art, None)),
            };
        }
        if let Some((link, subject)) = link.zip(subject_of(key)) {
            r = r.detail(link.detail, link.name, &subject);
        }
        if !tipping.is_empty() {
            r = r.tips(tipping.iter().filter_map(|&c| tip(t, i, c, &absent)).collect());
        }
        if look.countries {
            r.country(key.split_once('#').map_or(key, |(tag, _)| tag));
        }
    }
    for tag in &missing {
        let none = reason(&format!("More than one country is listed for {tag} at this hour."));
        let mut r = b.row(tag).who(first, crate::common::unheld_who(beside, tag, &none));
        for c in &columns {
            r = match c {
                Column::Figure(_, id) | Column::Key(_, id) | Column::Track(_, id) | Column::OutOf { id, .. } => r.value(*id, Value::NotRecorded(none.clone())),
                Column::Text(_, id) => r.text(*id, TextValue::NotRecorded(none.clone())),
                Column::Status { id, .. } => r.status(*id, Status { word: TextValue::NotRecorded(none.clone()), mark: StatusMark::Dot, tone: Tone::Muted }),
                Column::Date(_, id) => r.date(*id, Value::NotRecorded(none.clone())),
                Column::Who(_, _, id) => r.who(*id, Who::new(TextValue::NotRecorded(none.clone()))),
            };
        }
        r.country(tag);
    }
    if rows.is_empty() && missing.is_empty() {
        b.empty(look.empty);
    }
    if let Some((one, many)) = look.noun {
        b.noun(one, many);
    }
    if look.every_bar {
        b.bars(BarsMode::All);
    }
    if let Some(said) = said {
        b.foot_unit(said.basis);
    }
    b.build().map_err(crate::not_built)
}
