use std::sync::Arc;

use dataset::keyed::{NameKey, Named};
use dataset::{CellKind, Descriptor, Facts, Identities, Identity};
use widget_data::TextValue;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};

pub use catalogue::registry::{Country, Finish, Label, Naming, Part, Row, When, UNRESOLVED};
use catalogue::registry::{COUNTRY_UNNAMED, UNPLACED};

pub fn label_of(name: &str) -> Option<Label> {
    catalogue::registry().labels.iter().find(|(dataset, _)| *dataset == name).map(|&(_, label)| label)
}

pub(crate) fn labels_bytes(labels: &[(Arc<str>, NameKey)]) -> Vec<u8> {
    let mut w = Writer::default();
    w.list(labels, |w, (column, key)| {
        w.str(column);
        key.put(w);
    });
    w.bytes
}

pub fn labels_of(bytes: &[u8]) -> Result<Vec<(Arc<str>, NameKey)>, CodecError> {
    Reader::new(bytes).list(|r| Ok((r.str()?, NameKey::take(r)?)))
}

pub fn labelled(dataset: &'static str, mut columns: Vec<Column>, stored: &[u8], facts: &Facts) -> Result<Vec<Column>, String> {
    let held = labels_of(stored).map_err(|why| format!("column label keys that do not read: {why:?}"))?;
    if held.is_empty() {
        return Ok(columns);
    }
    let label = label_of(dataset).ok_or_else(|| "column label keys for a dataset whose labels are not named".to_owned())?;
    for (key, named) in held {
        let column = columns.iter_mut().find(|column| column.key == key).ok_or_else(|| format!("a label key for column {key}, which the form does not hold"))?;
        let resolved = facts.resolved.cells(dataset, &named, || label(facts, &named).map(|text| vec![Cell::Key(RowKey::new(text))]));
        let Some([Cell::Key(text)]) = resolved.as_deref() else { return Err(format!("a label key for column {key} that names nothing")) };
        column.label = Arc::from(text.as_str());
    }
    Ok(columns)
}

pub(crate) fn finish_of(name: &str) -> Option<Finish> {
    catalogue::registry().finishes.iter().find(|(dataset, _)| *dataset == name).map(|&(_, finish)| finish)
}

pub(crate) fn naming_of(name: &str) -> Option<&'static Naming> {
    catalogue::registry().namings.iter().find(|naming| naming.dataset == name)
}

pub(crate) fn refused_cell(kind: CellKind, why: &str) -> Cell {
    let why = dataset::fold::reason(if why.is_empty() { UNRESOLVED } else { why });
    match kind {
        CellKind::Text => Cell::Text(TextValue::NotRecorded(why)),
        CellKind::Value => Cell::Value(widget_data::Value::NotRecorded(why)),
        CellKind::List => Cell::List(std::sync::Arc::from([TextValue::NotRecorded(why)])),
        CellKind::Paint | CellKind::Art => Cell::Empty,
    }
}

fn unnamed(tag: &str) -> [Cell; 3] {
    Identity::unknown(tag, COUNTRY_UNNAMED).cells()
}

pub fn unresolved(reason: &str) -> bool {
    catalogue::registry().unnamed.contains(&reason)
}

fn hour_of(cell: &Cell) -> Option<i32> {
    let Cell::Value(value) = cell else { return None };
    let exact = value.exact()?;
    (exact.scale() == 0).then(|| i32::try_from(exact.units()).ok()).flatten()
}

fn text_of(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(text)) => Some(text.as_str()),
        _ => None,
    }
}

pub trait Shared {
    fn cells(&self, key: &str) -> Option<[Cell; 3]>;
}

pub struct Columns {
    name: Option<usize>,
    paint: Option<usize>,
    art: Option<usize>,
    part: Option<usize>,
    hour: Option<usize>,
    refused: Vec<(usize, Cell)>,
    row_refused: Cell,
    resolved: Vec<Option<usize>>,
}

impl Columns {
    pub fn of(naming: &Naming, descriptor: &Descriptor, columns: &[&str], dropped: impl Fn(&str) -> bool) -> Columns {
        let at = |key: &str| (!key.is_empty()).then(|| columns.iter().position(|column| *column == key)).flatten();
        let (name, paint, art, part, hour) = match naming.country {
            Some(country) => (
                at(country.name),
                at(country.paint),
                at(country.art),
                match country.part {
                    Part::Cell(key) => at(key),
                    Part::Key | Part::Last | Part::AfterColon => None,
                },
                match country.hour {
                    When::Cell(key) | When::AtMost(key) => at(key),
                    When::Asked => None,
                },
            ),
            None => (None, None, None, None, None),
        };
        let refused = columns
            .iter()
            .enumerate()
            .filter(|&(_, &key)| !naming.country_cell(key) && dropped(key))
            .map(|(at, &key)| (at, refused_cell(descriptor.column(key).map_or(CellKind::Text, |spec| spec.kind), naming.rest)))
            .collect();
        let row_refused = refused_cell(CellKind::Text, naming.country.map_or("", |country| country.refused));
        let resolved = naming.resolver.map_or_else(Vec::new, |resolver| resolver.columns.iter().map(|&key| at(key)).collect());
        Columns { name, paint, art, part, hour, refused, row_refused, resolved }
    }

    #[expect(clippy::too_many_arguments, reason = "a row is filled from its key, its cached cells, its mutable cells, the hour asked, the recording's facts and the countries held at that hour together")]
    pub(crate) fn fill_pure_cached(&self, naming: &Naming, key: &str, found: Option<&[Cell]>, cells: &mut [Cell], asked: i32, facts: &Facts, shared: Option<&dyn Shared>) {
        for (at, cell) in &self.refused {
            cells[*at] = cell.clone();
        }
        let row = naming.country.map(|country| (country.row)(key));
        if matches!(row, Some(Row::Country | Row::Empty | Row::Refused)) {
            let country = [self.name, self.paint, self.art];
            for at in self.resolved.iter().flatten().filter(|at| !country.contains(&Some(**at))) {
                cells[*at] = Cell::Empty;
            }
        }
        if matches!(row, None | Some(Row::Resolved | Row::Both)) {
            if let Some(found) = found {
                for (at, cell) in self.resolved.iter().zip(found.iter()) {
                    if let Some(at) = at {
                        cells[*at] = cell.clone();
                    }
                }
                if row != Some(Row::Both) {
                    return;
                }
            }
            let Some(country) = naming.country else { return };
            let named = match (country.row)(key) {
                Row::Empty => [Cell::Empty, Cell::Empty, Cell::Empty],
                Row::Refused | Row::Resolved => [self.row_refused.clone(), Cell::Empty, Cell::Empty],
                Row::Country | Row::Both => self.country(country, key, cells, asked, &facts.identities, shared),
            };
            for (at, cell) in [self.name, self.paint, self.art].into_iter().zip(named) {
                if let Some(at) = at {
                    cells[at] = cell;
                }
            }
            return;
        }
        let Some(country) = naming.country else { return };
        let named = match (country.row)(key) {
            Row::Empty => [Cell::Empty, Cell::Empty, Cell::Empty],
            Row::Refused | Row::Resolved => [self.row_refused.clone(), Cell::Empty, Cell::Empty],
            Row::Country | Row::Both => self.country(country, key, cells, asked, &facts.identities, shared),
        };
        for (at, cell) in [self.name, self.paint, self.art].into_iter().zip(named) {
            if let Some(at) = at {
                cells[at] = cell;
            }
        }
    }

    #[expect(clippy::too_many_arguments, reason = "a shallow row fill checks the shallow resolver before falling back to full naming")]
    pub(crate) fn fill_shallow(&self, naming: &Naming, key: &str, name_key: Option<&NameKey>, cells: &mut [Cell], asked: i32, facts: &Facts, shared: Option<&dyn Shared>) {
        if let Some(shallow) = naming.shallow
            && let Some(found) = shallow(facts, cells, name_key)
        {
            for (at, cell) in &self.refused {
                cells[*at] = cell.clone();
            }
            for (at, cell) in self.resolved.iter().zip(found) {
                if let Some(at) = at {
                    cells[*at] = cell;
                }
            }
            return;
        }
        self.fill(naming, key, name_key, cells, asked, facts, shared);
    }

    #[expect(clippy::too_many_arguments, reason = "a row is filled from its key, its kept name key, its cells, the hour asked, the recording's facts and the countries held at that hour together")]
    pub fn fill(&self, naming: &Naming, key: &str, name_key: Option<&NameKey>, cells: &mut [Cell], asked: i32, facts: &Facts, shared: Option<&dyn Shared>) {
        for (at, cell) in &self.refused {
            cells[*at] = cell.clone();
        }
        let row = naming.country.map(|country| (country.row)(key));
        if matches!(row, Some(Row::Country | Row::Empty | Row::Refused)) {
            let country = [self.name, self.paint, self.art];
            for at in self.resolved.iter().flatten().filter(|at| !country.contains(&Some(**at))) {
                cells[*at] = Cell::Empty;
            }
        }
        if matches!(row, None | Some(Row::Resolved | Row::Both))
            && let Some(resolver) = naming.resolver.filter(|resolver| resolver.pure)
            && let Some(name_key) = name_key
        {
            if let Some(found) = facts.resolved.cells(naming.dataset, name_key, || match (resolver.resolve)(facts, key, Some(name_key), asked) {
                Some(Named::Cells(found)) => Some(found),
                _ => None,
            }) {
                for (at, cell) in self.resolved.iter().zip(found.iter()) {
                    if let Some(at) = at {
                        cells[*at] = cell.clone();
                    }
                }
                if row != Some(Row::Both) {
                    return;
                }
            }
            let Some(country) = naming.country else { return };
            let named = match (country.row)(key) {
                Row::Empty => [Cell::Empty, Cell::Empty, Cell::Empty],
                Row::Refused | Row::Resolved => [self.row_refused.clone(), Cell::Empty, Cell::Empty],
                Row::Country | Row::Both => self.country(country, key, cells, asked, &facts.identities, shared),
            };
            for (at, cell) in [self.name, self.paint, self.art].into_iter().zip(named) {
                if let Some(at) = at {
                    cells[at] = cell;
                }
            }
            return;
        }
        let answer = naming.resolver.filter(|_| matches!(row, None | Some(Row::Resolved | Row::Both))).and_then(|resolver| (resolver.resolve)(facts, key, name_key, asked));
        let by_country = match answer {
            Some(Named::Cells(found)) => {
                for (at, cell) in self.resolved.iter().zip(found) {
                    if let Some(at) = at {
                        cells[*at] = cell;
                    }
                }
                if row != Some(Row::Both) {
                    return;
                }
                false
            }
            Some(Named::Country) => true,
            Some(Named::CountryAt { part, hour, cells: found }) => {
                for (at, cell) in self.resolved.iter().zip(found) {
                    if let Some(at) = at {
                        cells[*at] = cell;
                    }
                }
                let tag = part.split_once('#').map_or("", |(tag, _)| tag);
                let named = named(&part, hour, asked, naming.needs_countries(), &facts.identities, shared).unwrap_or_else(|_| unnamed(tag));
                for (at, cell) in [self.name, self.paint, self.art].into_iter().zip(named) {
                    if let Some(at) = at {
                        cells[at] = cell;
                    }
                }
                return;
            }
            None => false,
        };
        let Some(country) = naming.country else { return };
        let named = match (country.row)(key) {
            Row::Empty => [Cell::Empty, Cell::Empty, Cell::Empty],
            Row::Resolved if by_country => self.country(country, key, cells, asked, &facts.identities, shared),
            Row::Refused | Row::Resolved => [self.row_refused.clone(), Cell::Empty, Cell::Empty],
            Row::Country | Row::Both => self.country(country, key, cells, asked, &facts.identities, shared),
        };
        for (at, cell) in [self.name, self.paint, self.art].into_iter().zip(named) {
            if let Some(at) = at {
                cells[at] = cell;
            }
        }
    }

    pub(crate) fn holds_no_country(&self, naming: &Naming, key: &str, cells: &[Cell], asked: i32, identities: &Identities) -> bool {
        let Some(country) = naming.country.filter(|country| matches!((country.row)(key), Row::Country | Row::Both)) else { return false };
        let part = match country.part {
            Part::Key => Some(key),
            Part::Last => key.rsplit('/').next(),
            Part::AfterColon => key.split_once(':').map(|(_, part)| part),
            Part::Cell(_) => self.part.and_then(|at| text_of(&cells[at])),
        };
        let hour = match country.hour {
            When::Asked => Some(asked),
            When::Cell(_) => self.hour.and_then(|at| hour_of(&cells[at])),
            When::AtMost(_) => self.hour.and_then(|at| hour_of(&cells[at])).map(|hour| hour.min(asked)),
        };
        part.zip(hour).is_some_and(|(part, hour)| vacant(part, hour, identities))
    }

    fn country(&self, country: Country, key: &str, cells: &[Cell], asked: i32, identities: &Identities, shared: Option<&dyn Shared>) -> [Cell; 3] {
        let part = match country.part {
            Part::Key => Some(key),
            Part::Last => key.rsplit('/').next(),
            Part::AfterColon => key.split_once(':').map(|(_, part)| part),
            Part::Cell(_) => self.part.and_then(|at| text_of(&cells[at])),
        };
        let Some(part) = part else { return Identity::unknown("", UNPLACED).cells() };
        let tag = part.split_once('#').map_or("", |(tag, _)| tag);
        let hour = match country.hour {
            When::Asked => Some(asked),
            When::Cell(_) => self.hour.and_then(|at| hour_of(&cells[at])),
            When::AtMost(_) => self.hour.and_then(|at| hour_of(&cells[at])).map(|hour| hour.min(asked)),
        };
        let Some(hour) = hour else { return unnamed(tag) };
        named(part, hour, asked, country.slots, identities, shared).unwrap_or_else(|_| unnamed(tag))
    }
}

pub fn vacant(part: &str, hour: i32, identities: &Identities) -> bool {
    let Some((tag, rest)) = part.split_once('#').filter(|(tag, _)| !tag.is_empty()) else { return false };
    if rest.contains('@') {
        return false;
    }
    match dataset::rows::country_slot(part) {
        Some(slot) => !identities.holds_country_at_slot(tag, slot, hour),
        None => !identities.holds_country(tag, hour),
    }
}

pub fn named(part: &str, hour: i32, asked: i32, slots: bool, identities: &Identities, shared: Option<&dyn Shared>) -> Result<[Cell; 3], String> {
    let Some((tag, rest)) = part.split_once('#') else { return Err(format!("{part} names no country")) };
    if tag.is_empty() && slots {
        if hour != asked {
            return Err(format!("Who held {part} at hour {hour} is not kept in this format"));
        }
        return shared.and_then(|shared| shared.cells(part)).ok_or_else(|| format!("No country holds {part} at this hour, so its name is not known"));
    }
    let at = match rest.split_once('@') {
        Some((_, last)) => last.split_once('.').map_or(last, |(last, _)| last).parse::<i32>().map_err(|_| format!("{part} names no hour"))?,
        None => hour,
    };
    let identity = match dataset::rows::country_slot(part) {
        Some(slot) => identities.at_slot(tag, slot, at),
        None => identities.at(tag, at),
    };
    Ok(identity.cells())
}
