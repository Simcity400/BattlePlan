use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::live::{At, Generation};
use dataset::tenures::Tenures;
use recording::{Cell, ColumnId, Field, Hour, Key, Keys, Line, Reader, Scalar, TableId};
use replay_data::rows::{GroupSpanRow as Span, TableId as Recorded};

pub const UNAVAILABLE: &str = "This group is unavailable in this campaign.";
pub const UNRECORDED_HOUR: &str = "Group membership is unavailable at this time.";
pub const UNRECORDED_EVER: &str = "Group membership was not recorded at this time.";
pub const NO_MEMBERS_HOUR: &str = "This group has no members at this moment.";
pub const NO_MEMBERS_YET: &str = "This group has no members yet.";
pub const UNNAMED_FACTION: &str = "Unnamed faction";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of<'a> {
    Humans,
    Faction(u64),
    War(&'a str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    AtHour,
    Ever,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub slot: u32,
    pub tag: Arc<str>,
    pub first: Hour,
    pub last: Hour,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub first: Hour,
    pub last: Hour,
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Faction {
    pub names: Vec<Named>,
    pub members: Vec<Run>,
    pub incomplete: Vec<(Hour, Hour)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WarRun {
    one: Run,
    other: Run,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unobserved {
    pub humans: Vec<(Hour, Hour)>,
    pub factions: Vec<(Hour, Hour)>,
    pub wars: Vec<(Hour, Hour)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memberships {
    humans: Vec<Run>,
    factions: BTreeMap<u64, Faction>,
    wars: Vec<WarRun>,
    unobserved: Unobserved,
    holders: Holders,
    why: Option<Arc<str>>,
}

type Holders = HashMap<u32, Vec<(Arc<str>, Hour, Hour)>>;

#[derive(Clone, Debug, Default)]
pub struct RunSpans {
    pub first: Hour,
    pub last: Hour,
    pub spans: Vec<(Key, Hour, Hour)>,
    pub factions: HashMap<u32, u64>,
    pub names: HashMap<u32, Option<String>>,
}

fn covers(spans: &[(Hour, Hour)], hour: Hour) -> bool {
    spans.iter().any(|&(first, last)| first <= hour && hour <= last)
}

fn settle(spans: &mut Vec<(Hour, Hour)>) {
    spans.sort_unstable();
    let mut out: Vec<(Hour, Hour)> = Vec::with_capacity(spans.len());
    for (first, last) in spans.drain(..) {
        match out.last_mut() {
            Some(held) if i64::from(held.1) + 1 >= i64::from(first) => held.1 = held.1.max(last),
            _ => out.push((first, last)),
        }
    }
    *spans = out;
}

fn held(holders: &Holders, slot: u32, first: Hour, last: Hour) -> impl Iterator<Item = Run> + '_ {
    holders.get(&slot).into_iter().flatten().filter_map(move |(tag, held_first, held_last)| {
        let (a, b) = (first.max(*held_first), last.min(*held_last));
        (a <= b).then(|| Run { slot, tag: Arc::clone(tag), first: a, last: b })
    })
}

fn joined(mut runs: Vec<Run>) -> Vec<Run> {
    runs.sort_by(|a, b| (&a.tag, a.slot, a.first).cmp(&(&b.tag, b.slot, b.first)));
    let mut out: Vec<Run> = Vec::with_capacity(runs.len());
    for run in runs {
        match out.last_mut() {
            Some(held) if held.tag == run.tag && held.slot == run.slot && i64::from(held.last) + 1 >= i64::from(run.first) => held.last = held.last.max(run.last),
            _ => out.push(run),
        }
    }
    out.sort_by(|a, b| (a.first, &a.tag).cmp(&(b.first, &b.tag)));
    out
}

impl Memberships {
    pub fn unavailable(why: impl Into<Arc<str>>) -> Self {
        Self { why: Some(why.into()), ..Self::default() }
    }

    pub fn assemble(runs: &[RunSpans], tenures: &Tenures) -> Self {
        if let Some(why) = tenures.why() {
            return Self::unavailable(format!("Country groups are not known: {why}"));
        }
        let mut holders: Holders = HashMap::new();
        for tenure in tenures.list() {
            holders.entry(tenure.slot).or_default().push((Arc::clone(&tenure.tag), tenure.first, tenure.last));
        }
        let mut out = Memberships::default();
        let mut humans = Vec::new();
        let mut members: BTreeMap<u64, Vec<Run>> = BTreeMap::new();
        for (at, run) in runs.iter().enumerate() {
            if let Some(next) = runs.get(at + 1)
                && i64::from(run.last) + 1 < i64::from(next.first)
            {
                for spans in [&mut out.unobserved.humans, &mut out.unobserved.factions, &mut out.unobserved.wars] {
                    spans.push((run.last + 1, next.first - 1));
                }
            }
            for &(key, first, last) in &run.spans {
                let (kind, group, value) = ((key >> 96) as u8, (key >> 64) as u32, (key >> 32) as u32);
                let (first, last) = (first.max(run.first), last.min(run.last));
                if first > last {
                    continue;
                }
                let faction = run.factions.get(&group).copied();
                match kind {
                    Span::MEMBER | Span::LEADER if group == Span::HUMANS => humans.extend(held(&holders, value, first, last)),
                    Span::MEMBER => {
                        if let Some(id) = faction {
                            members.entry(id).or_default().extend(held(&holders, value, first, last));
                        }
                    }
                    Span::PRESENT => {
                        if let Some(id) = faction {
                            out.factions.entry(id).or_default();
                        }
                    }
                    Span::NAME => {
                        if let Some(id) = faction {
                            let name = run.names.get(&value).cloned().flatten();
                            out.factions.entry(id).or_default().names.push(Named { first, last, name });
                        }
                    }
                    Span::INCOMPLETE => {
                        if let Some(id) = faction {
                            out.factions.entry(id).or_default().incomplete.push((first, last));
                        }
                    }
                    Span::WAR => {
                        for one in held(&holders, group, first, last) {
                            for other in held(&holders, value, one.first, one.last) {
                                let (a, b) = (one.first.max(other.first), one.last.min(other.last));
                                out.wars.push(WarRun { one: Run { first: a, last: b, ..one.clone() }, other: Run { first: a, last: b, ..other } });
                            }
                        }
                    }
                    Span::UNOBSERVED => match group {
                        Span::HUMANS => out.unobserved.humans.push((first, last)),
                        Span::FACTIONS => out.unobserved.factions.push((first, last)),
                        _ => out.unobserved.wars.push((first, last)),
                    },
                    _ => {}
                }
            }
        }
        out.holders = holders;
        out.humans = joined(humans);
        for (id, runs) in members {
            out.factions.entry(id).or_default().members = joined(runs);
        }
        for faction in out.factions.values_mut() {
            faction.names.sort_by_key(|named| named.first);
            settle(&mut faction.incomplete);
        }
        for spans in [&mut out.unobserved.humans, &mut out.unobserved.factions, &mut out.unobserved.wars] {
            settle(spans);
        }
        out
    }

    pub fn why(&self) -> Option<&Arc<str>> {
        self.why.as_ref()
    }

    pub fn factions(&self) -> impl Iterator<Item = u64> + '_ {
        self.factions.keys().copied()
    }

    pub fn has_faction(&self, id: u64) -> bool {
        self.factions.contains_key(&id)
    }

    pub fn faction_name(&self, id: u64, hour: Hour) -> String {
        let Some(faction) = self.factions.get(&id) else { return UNNAMED_FACTION.to_owned() };
        let named = |named: &&Named| named.name.is_some();
        let at = faction.names.iter().filter(named).find(|named| named.first <= hour && hour <= named.last);
        let before = faction.names.iter().filter(named).rev().find(|named| named.first <= hour);
        at.or(before).or_else(|| faction.names.iter().find(named)).and_then(|named| named.name.clone()).unwrap_or_else(|| UNNAMED_FACTION.to_owned())
    }

    fn runs(&self, of: Of<'_>) -> Option<(Cow<'_, [Run]>, Cow<'_, [(Hour, Hour)]>)> {
        match of {
            Of::Humans => Some((Cow::Borrowed(&self.humans), Cow::Borrowed(&self.unobserved.humans))),
            Of::Faction(id) => self.factions.get(&id).map(|faction| {
                let unobserved = if faction.incomplete.is_empty() {
                    Cow::Borrowed(self.unobserved.factions.as_slice())
                } else {
                    let mut unobserved = [self.unobserved.factions.as_slice(), faction.incomplete.as_slice()].concat();
                    settle(&mut unobserved);
                    Cow::Owned(unobserved)
                };
                (Cow::Borrowed(faction.members.as_slice()), unobserved)
            }),
            Of::War(tag) => {
                let enemies = self
                    .wars
                    .iter()
                    .filter_map(|war| match (&*war.one.tag == tag, &*war.other.tag == tag) {
                        (true, _) => Some(war.other.clone()),
                        (false, true) => Some(war.one.clone()),
                        (false, false) => None,
                    })
                    .collect();
                Some((Cow::Owned(joined(enemies)), Cow::Borrowed(self.unobserved.wars.as_slice())))
            }
        }
    }

    fn tag_at(&self, slot: u32, hour: Hour) -> Option<&Arc<str>> {
        self.holders.get(&slot)?.iter().find(|(_, first, last)| *first <= hour && hour <= *last).map(|(tag, _, _)| tag)
    }

    pub fn members(&self, of: Of<'_>, counted: Counted, hour: Hour) -> Result<Vec<Arc<str>>, String> {
        if let Some(why) = &self.why {
            return Err(why.to_string());
        }
        let Some((runs, unobserved)) = self.runs(of) else { return Err(UNAVAILABLE.to_owned()) };
        let mut out: Vec<Arc<str>> = Vec::new();
        match counted {
            Counted::AtHour => {
                if covers(&unobserved, hour) {
                    return Err(UNRECORDED_HOUR.to_owned());
                }
                for run in runs.iter().filter(|run| run.first <= hour && hour <= run.last) {
                    if !out.contains(&run.tag) {
                        out.push(Arc::clone(&run.tag));
                    }
                }
            }
            Counted::Ever => {
                if unobserved.iter().any(|&(first, _)| first <= hour) {
                    return Err(UNRECORDED_EVER.to_owned());
                }
                for run in runs.iter().filter(|run| run.first <= hour) {
                    let tag = self.tag_at(run.slot, hour).unwrap_or(&run.tag);
                    if !out.contains(tag) {
                        out.push(Arc::clone(tag));
                    }
                }
            }
        }
        if out.is_empty() {
            return Err(match counted {
                Counted::AtHour => NO_MEMBERS_HOUR,
                Counted::Ever => NO_MEMBERS_YET,
            }
            .to_owned());
        }
        Ok(out)
    }
}

fn column(table: Recorded, name: &str) -> Result<ColumnId, String> {
    let at = u16::try_from(dataset::fold::column(table, name)).map_err(|_| format!("{table:?} has no {name} column this build reads"))?;
    Ok(ColumnId { table: TableId::from(table), field: Field::Value(at) })
}

fn bytes(cell: Cell<'_>) -> Option<Vec<u8>> {
    match cell {
        Cell::Value(Scalar::Bytes(bytes)) => Some(bytes.into_owned()),
        _ => None,
    }
}

fn number(cell: Cell<'_>) -> Option<u64> {
    match cell {
        Cell::Value(Scalar::Uint(value)) => Some(value),
        Cell::Value(Scalar::Int(value)) => u64::try_from(value).ok(),
        _ => None,
    }
}

fn named(literal: &[u8], spelling: &[u8], definitions: &Definitions, tokens: &HashMap<Vec<u8>, u32>) -> Option<String> {
    if !literal.is_empty() {
        return std::str::from_utf8(literal).ok().map(str::to_owned);
    }
    let spelling = std::str::from_utf8(spelling).ok().filter(|spelling| !spelling.is_empty())?;
    definitions.faction_template_with(spelling, &mut |name: &[u8]| Ok(tokens.get(name).copied())).ok().flatten()
}

fn read(reader: &Reader, line: &Line, definitions: &Definitions) -> Result<Vec<RunSpans>, String> {
    let (Some(head), Some(tail)) = (line.stretches.first(), line.stretches.last()) else { return Ok(Vec::new()) };
    let generation = Generation::new(0);
    let mut batch = reader.batch(&generation);
    let asked = batch.lifetimes(line, TableId::from(Recorded::GroupSpans), head.first..=tail.last);
    let lives = batch.run(None).take(asked).map_err(crate::refused)?;
    let mut runs: Vec<RunSpans> = Vec::with_capacity(lives.stretches.len());
    for lived in lives.stretches {
        let mut run = RunSpans { first: lived.stretch.first, last: lived.stretch.last, ..RunSpans::default() };
        for (key, spans) in lived.keys {
            run.spans.extend(spans.into_iter().map(|(first, last)| (key, first, last)));
        }
        runs.push(run);
    }
    let (faction, literal, spelling, token) = (column(Recorded::Groups, "faction")?, column(Recorded::GroupNames, "literal")?, column(Recorded::GroupNames, "spelling")?, column(Recorded::LexicalTokens, "literal")?);
    let at = |hour: Hour| At { revision: reader.revision(), line: line.id, hour };
    let mut batch = reader.batch(&generation);
    let asked: Vec<_> = runs.iter().map(|run| [faction, literal, spelling, token].map(|column| batch.column(&at(run.last), column, Keys::All))).collect();
    let mut answers = batch.run(None);
    for (run, [factions, literals, spellings, tokens]) in runs.iter_mut().zip(asked) {
        let read = answers.take(factions).map_err(crate::refused)?;
        run.factions = read.values.iter().filter_map(|(key, cell)| number(cell).map(|id| (key as u32, id))).collect();
        drop(read);
        let read = answers.take(literals).map_err(crate::refused)?;
        let literals: HashMap<u32, Vec<u8>> = read.values.iter().filter_map(|(key, cell)| bytes(cell).map(|text| (key as u32, text))).collect();
        drop(read);
        let read = answers.take(spellings).map_err(crate::refused)?;
        let spellings: HashMap<u32, Vec<u8>> = read.values.iter().filter_map(|(key, cell)| bytes(cell).map(|text| (key as u32, text))).collect();
        drop(read);
        let read = answers.take(tokens).map_err(crate::refused)?;
        let tokens: HashMap<Vec<u8>, u32> = read.values.iter().filter_map(|(key, cell)| bytes(cell).map(|text| (text, key as u32))).collect();
        drop(read);
        let numbers: Vec<u32> = literals.keys().chain(spellings.keys()).copied().collect();
        for number in numbers {
            let (literal, spelling) = (literals.get(&number).map_or(&[][..], Vec::as_slice), spellings.get(&number).map_or(&[][..], Vec::as_slice));
            run.names.insert(number, named(literal, spelling, definitions, &tokens));
        }
    }
    Ok(runs)
}

pub fn memberships(reader: &Reader, line: &Line, tenures: &Tenures, definitions: &Definitions) -> Memberships {
    match read(reader, line, definitions) {
        Ok(runs) => Memberships::assemble(&runs, tenures),
        Err(why) => Memberships::unavailable(format!("Country groups could not be read: {why}")),
    }
}
