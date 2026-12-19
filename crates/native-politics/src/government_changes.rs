use std::sync::Arc;

use dataset::definitions::{LEXICON, Lexicon};
use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::handover::{self, Kept};
use dataset::log::{Birth, LogOut};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Shape, Stream, StreamDataset};
use replay_data::rows::{PoliticsCaptureCoverageRow, TableId};
use widget_data::model::{Cell, CodecError, Reader, Writer};
use widget_data::{Text, TextValue};

pub const COL_DATE: usize = 0;
pub const COL_COUNTRY: usize = 1;
pub const COL_IDEOLOGY: usize = 2;

pub const NO_COUNTRY: &str = "The government change names no country the recording links to a holder slot";
pub const NO_IDEOLOGY: &str = "The new ruling ideology was not recorded";
const PARTIAL: &str = "Some government changes may be missing because the recorder could only observe part of this hour";

pub static GOVERNMENT_CHANGES: Descriptor = Descriptor {
    name: "politics.government-changes",
    version: 4,
    title: "Government changes",
    shape: Shape::Log,
    key: "One occurrence for each government change the recording keeps in GovernmentChanges (each country's change sequence in each epoch), first witnessed in the stretch",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the new government took power").label("Date"),
        ColumnSpec::new("country", CellKind::Value, "The country's canonical holder slot at the hour the change was witnessed; not recorded with the reason when CountryLinks does not link it").label("Country").indexed(),
        ColumnSpec::new("ideology", CellKind::Text, "The new ruling ideology's token as the game spells it (LexicalTokens); not recorded with the reason when absent").label("Ruling Party"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A gap marks each hour with incomplete government history. If PoliticsCaptureCoverage reports a gap, the log still shows the changes observed in that hour. Each change keeps its date even when the recording lacks the country link or the name of the new ideology.",
};

const CHANGES_AT: usize = 0;
const LINKS_AT: usize = 1;
const LEXICON_AT: usize = 2;
const COVERAGE_AT: usize = 3;

const INPUTS: [Input; 4] = [
    Input { table: TableId::GovernmentChanges, columns: &["epoch", "hour", "after_ideology"], keyed: false },
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    LEXICON,
    Input { table: TableId::PoliticsCaptureCoverage, columns: &["streams"], keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &GOVERNMENT_CHANGES,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::RunStart,
    open,
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Log, dataset::form::Carry::Local, dataset::form::Served::Hours)),
};

fn open(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(GovernmentChanges::new())
}

const SCALARS: u8 = handover::OWN;
const SEEN: u8 = handover::OWN + 1;

struct GovernmentChanges {
    out: LogOut,
    lexicon: Lexicon,
    seen: Kept<u128, Vec<u64>>,
    next_id: u64,
    told: handover::Scalars,
    epoch: usize,
    hour: usize,
    ideology: usize,
    slot: usize,
    streams: usize,
    covered: Option<bool>,
}

fn put_epochs(epochs: &Vec<u64>, w: &mut Writer) {
    w.list(epochs, |w, &epoch| w.u64(epoch));
}

fn epochs_of(r: &mut Reader<'_>) -> Result<Vec<u64>, CodecError> {
    r.list(|r| r.u64())
}

impl GovernmentChanges {
    fn new() -> Self {
        Self {
            out: LogOut::new(&GOVERNMENT_CHANGES),
            lexicon: Lexicon::default(),
            seen: Kept::new(),
            next_id: 0,
            told: handover::Scalars::default(),
            epoch: fold::column(TableId::GovernmentChanges, "epoch"),
            hour: fold::column(TableId::GovernmentChanges, "hour"),
            ideology: fold::column(TableId::GovernmentChanges, "after_ideology"),
            slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            streams: fold::column(TableId::PoliticsCaptureCoverage, "streams"),
            covered: None,
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.u64(self.next_id))
    }

    fn covered(&mut self, coverage: &In<'_>) -> bool {
        if coverage.unrecorded() {
            return true;
        }
        if !coverage.complete() {
            return false;
        }
        if !coverage.quiet() || coverage.moved {
            self.covered = None;
        }
        *self.covered.get_or_insert_with(|| {
            let rows = coverage.rows();
            !rows.is_empty() && rows.into_iter().all(|(slot, _)| {
                coverage.number(self.streams, slot).is_some_and(|bits| bits & i64::from(PoliticsCaptureCoverageRow::GOVERNMENT) != 0)
            })
        })
    }

    fn country(&self, links: &In<'_>, raw: u32) -> (Cell, Option<u64>) {
        if !links.complete() {
            return (Cell::Text(TextValue::NotRecorded(reason(&links.refusal()))), None);
        }
        match links.find(u128::from(raw)).and_then(|row| links.number(self.slot, row)).and_then(|slot| u64::try_from(slot).ok()) {
            Some(slot) => (Cell::Int(i64::try_from(slot).unwrap_or(i64::MAX)), Some(slot)),
            None => (Cell::Text(TextValue::NotRecorded(reason(NO_COUNTRY))), None),
        }
    }

    fn ideology(&self, tokens: &In<'_>, token: Option<i64>) -> Cell {
        let Some(token) = token.and_then(|t| u32::try_from(t).ok()) else { return Cell::Text(TextValue::NotRecorded(reason(NO_IDEOLOGY))) };
        Cell::Text(match self.lexicon.spelling(tokens, token) {
            Ok(Some(spelling)) => known(spelling, NO_IDEOLOGY),
            Ok(None) => TextValue::NotRecorded(reason("This ideology's name was not recorded")),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        })
    }

    fn birth(&mut self, changes: &In<'_>, links: &In<'_>, tokens: &In<'_>, row: u32, key: u128) -> Option<Birth> {
        let epoch = u64::try_from(changes.number(self.epoch, row)?).ok()?;
        let hour = changes.number(self.hour, row)?;
        if self.seen.get(&key).is_some_and(|epochs| epochs.contains(&epoch)) {
            return None;
        }
        self.seen.get_or_insert_with(key, Vec::new).push(epoch);
        let (country, slot) = self.country(links, (key >> 64) as u32);
        let id = self.next_id;
        self.next_id += 1;
        let cells = vec![Cell::Int(hour), country, self.ideology(tokens, changes.number(self.ideology, row))];
        Some(Birth { id, index: slot.map(|slot| (COL_COUNTRY as u8, slot)).into_iter().collect(), cells, children: Vec::new() })
    }
}

impl Stream for GovernmentChanges {
    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let changes = at.input(CHANGES_AT);
        let links = at.input(LINKS_AT);
        let tokens = at.input(LEXICON_AT);
        let covered = self.covered(&at.input(COVERAGE_AT));
        self.lexicon.hour(&tokens);
        if !changes.complete() {
            self.out.dark(Dark::Blind(Arc::from(changes.refusal())));
            return;
        }
        if covered {
            self.out.lit();
        } else {
            self.out.dark(Dark::Blind(Arc::from(PARTIAL)));
        }
        let listed = if changes.whole || changes.moved { changes.rows() } else { changes.touched() };
        for (row, key) in listed {
            if let Some(birth) = self.birth(&changes, &links, &tokens, row, key) {
                self.out.born_closed(birth);
            }
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.out.begin(hour);
        self.lexicon.forget();
        self.out.dark(Dark::Gap(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.seen.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out) && self.seen.export(SEEN, out, put_epochs)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, SEEN])?;
        let bytes = handover::scalars(records, SCALARS, "the government changes log's loose fields are not one record")?;
        self.next_id = handover::read("government changes log's fields", bytes, |r| r.u64())?;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.seen.import(SEEN, records, epochs_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let seen = self.seen.changed(SEEN, out, put_epochs);
        scalars && log && seen
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }
}

pub fn token(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(text)) => Some(text.as_str()),
        _ => None,
    }
}

fn known(text: &str, missing: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(missing)), TextValue::Known)
}
