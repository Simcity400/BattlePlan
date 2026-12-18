use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use recording_line::{At, Generation};
use dataset::tenures::{Tenure, Tenures};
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
    pub leaders: Vec<Run>,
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
    overlaps: HashMap<Arc<str>, Vec<(Hour, Hour)>>,
    why: Option<Arc<str>>,
}

type Holders = HashMap<u32, Vec<Tenure>>;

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
    holders.get(&slot).into_iter().flatten().filter_map(move |holder| {
        let (a, b) = (first.max(holder.first), last.min(holder.last));
        (a <= b).then(|| Run { slot, tag: Arc::clone(&holder.tag), first: a, last: b })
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
        let mut out = Memberships::default();
        let mut holders = Holders::new();
        let mut furthest = HashMap::new();
        for tenure in tenures.list() {
            let previous = furthest.entry(tenure.tag.as_ref()).or_insert(tenure);
            if previous.slot != tenure.slot && previous.last >= tenure.first {
                out.overlaps.entry(Arc::clone(&tenure.tag)).or_default().push((tenure.first, previous.last.min(tenure.last)));
            }
            if tenure.last > previous.last {
                *previous = tenure;
            }
            holders.entry(tenure.slot).or_default().push(tenure.clone());
        }
        for spans in out.overlaps.values_mut() {
            settle(spans);
        }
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

    pub fn record_leaders(&mut self, history: &[dataset::stream_replay::Run]) {
        for run in history.iter().filter(|run| run.id == 1) {
            let Some(faction) = self.factions.get_mut(&run.lane) else { continue };
            let Ok(slot) = u32::try_from(run.key) else { continue };
            faction.leaders.extend(held(&self.holders, slot, run.start, run.end.unwrap_or(Hour::MAX)));
        }
    }

    pub fn faction_leader(&self, id: u64, hour: Hour) -> Option<String> {
        let faction = self.factions.get(&id)?;
        let mut leaders = faction.leaders.iter().filter(|run| run.first <= hour && hour <= run.last);
        let leader = leaders.next()?;
        if leaders.any(|other| other.slot != leader.slot || other.tag != leader.tag) {
            return None;
        }
        Some(if self.qualified(&leader.tag, Counted::AtHour, hour) {
            format!("{}#{}", leader.tag, leader.slot)
        } else {
            leader.tag.to_string()
        })
    }

    pub fn faction_name(&self, id: u64, hour: Hour) -> String {
        let Some(faction) = self.factions.get(&id) else { return UNNAMED_FACTION.to_owned() };
        let named = |named: &&Named| named.name.is_some();
        let at = faction.names.iter().filter(named).find(|named| named.first <= hour && hour <= named.last);
        let before = faction.names.iter().filter(named).rev().find(|named| named.first <= hour);
        at.or(before).or_else(|| faction.names.iter().find(named)).and_then(|named| named.name.clone()).unwrap_or_else(|| UNNAMED_FACTION.to_owned())
    }

    pub fn valid_range(&self, hour: Hour) -> (Hour, Hour) {
        let (mut lo, mut hi) = (Hour::MIN, Hour::MAX);
        let mut clamp = |first: Hour, last: Hour| {
            if hour < first {
                hi = hi.min(first.saturating_sub(1));
            } else if hour > last {
                lo = lo.max(last.saturating_add(1));
            } else {
                lo = lo.max(first);
                hi = hi.min(last);
            }
        };
        for run in &self.humans {
            clamp(run.first, run.last);
        }
        for faction in self.factions.values() {
            for named in &faction.names {
                clamp(named.first, named.last);
            }
            for run in faction.members.iter().chain(&faction.leaders) {
                clamp(run.first, run.last);
            }
            for &(first, last) in &faction.incomplete {
                clamp(first, last);
            }
        }
        for war in &self.wars {
            clamp(war.one.first, war.one.last);
            clamp(war.other.first, war.other.last);
        }
        for &(first, last) in self.unobserved.humans.iter().chain(&self.unobserved.factions).chain(&self.unobserved.wars) {
            clamp(first, last);
        }
        for tenures in self.holders.values() {
            for tenure in tenures {
                clamp(tenure.first, tenure.last);
            }
        }
        for spans in self.overlaps.values() {
            for &(first, last) in spans {
                clamp(first, last);
            }
        }
        (lo, hi)
    }

    fn qualified(&self, tag: &str, counted: Counted, hour: Hour) -> bool {
        let Some(spans) = self.overlaps.get(tag) else { return false };
        match counted {
            Counted::AtHour => covers(spans, hour),
            Counted::Ever => spans.first().is_some_and(|&(first, _)| first <= hour),
        }
    }

    fn war_choice<'a>(&self, key: &'a str, hour: Hour) -> Result<(&'a str, Option<u32>), String> {
        if let Some((tag, slot)) = key.rsplit_once('#') {
            let slot = slot.parse().map_err(|_| UNAVAILABLE.to_owned())?;
            return Ok((tag, Some(slot)));
        }
        if !self.qualified(key, Counted::Ever, hour) {
            return Ok((key, None));
        }
        let mut active = self.holders.values().flatten().filter(|held| held.tag.as_ref() == key && held.covers(hour));
        match (active.next(), active.next()) {
            (Some(held), None) => Ok((key, Some(held.slot))),
            _ => Err(format!("Several countries have held {key}. Choose a country by its slot.")),
        }
    }

    fn runs(&self, of: Of<'_>, hour: Hour) -> Result<(Cow<'_, [Run]>, Cow<'_, [(Hour, Hour)]>), String> {
        match of {
            Of::Humans => Ok((Cow::Borrowed(&self.humans), Cow::Borrowed(&self.unobserved.humans))),
            Of::Faction(id) => {
                let faction = self.factions.get(&id).ok_or_else(|| UNAVAILABLE.to_owned())?;
                let unobserved = if faction.incomplete.is_empty() {
                    Cow::Borrowed(self.unobserved.factions.as_slice())
                } else {
                    let mut unobserved = [self.unobserved.factions.as_slice(), faction.incomplete.as_slice()].concat();
                    settle(&mut unobserved);
                    Cow::Owned(unobserved)
                };
                Ok((Cow::Borrowed(faction.members.as_slice()), unobserved))
            }
            Of::War(key) => {
                let (tag, slot) = self.war_choice(key, hour)?;
                let matches = |held: &Run| held.tag.as_ref() == tag && slot.is_none_or(|slot| held.slot == slot);
                let enemies = self
                    .wars
                    .iter()
                    .filter_map(|war| match (matches(&war.one), matches(&war.other)) {
                        (true, _) => Some(war.other.clone()),
                        (false, true) => Some(war.one.clone()),
                        (false, false) => None,
                    })
                    .collect();
                Ok((Cow::Owned(joined(enemies)), Cow::Borrowed(self.unobserved.wars.as_slice())))
            }
        }
    }

    fn member_tag<'a>(&'a self, run: &'a Run, hour: Hour) -> &'a Arc<str> {
        if hour <= run.last {
            return &run.tag;
        }
        let mut through = run.last;
        let mut current = None;
        for held in &self.holders[&run.slot] {
            if held.first > hour || held.first > through.saturating_add(1) {
                break;
            }
            through = through.max(held.last);
            if held.covers(hour) {
                if current.is_some() {
                    return &run.tag;
                }
                current = Some(&held.tag);
            }
        }
        current.unwrap_or(&run.tag)
    }

    pub fn members(&self, of: Of<'_>, counted: Counted, hour: Hour) -> Result<Vec<Arc<str>>, String> {
        if let Some(why) = &self.why {
            return Err(why.to_string());
        }
        let (runs, unobserved) = self.runs(of, hour)?;
        match counted {
            Counted::AtHour if covers(&unobserved, hour) => return Err(UNRECORDED_HOUR.to_owned()),
            Counted::Ever if unobserved.iter().any(|&(first, _)| first <= hour) => return Err(UNRECORDED_EVER.to_owned()),
            _ => {}
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for run in runs.iter().filter(|run| run.first <= hour && (counted == Counted::Ever || hour <= run.last)) {
            let tag = self.member_tag(run, hour);
            let slot = self.qualified(tag, counted, hour).then_some(run.slot);
            if seen.insert((tag, slot)) {
                out.push(match slot {
                    Some(slot) => Arc::from(format!("{tag}#{slot}")),
                    None => Arc::clone(tag),
                });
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
