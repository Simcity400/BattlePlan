use std::sync::Arc;

use dataset::definitions::{LEXICON, Lexicon};
use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::handover::{self, Kept};
use dataset::log::{Birth, LogOut};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Shape, Stream, StreamDataset};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Reader, Writer};
use widget_data::{Text, TextValue};

pub const COL_DATE: usize = 0;
pub const COL_COUNTRY: usize = 1;
pub const COL_IDEOLOGY: usize = 2;

pub const NO_COUNTRY: &str = "The government change names no country the recording links to a holder slot";
pub const NO_IDEOLOGY: &str = "The new ruling ideology was not recorded";

pub static GOVERNMENT_CHANGES: Descriptor = Descriptor {
    name: "politics.government-changes",
    version: 3,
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
    missing: "An hour whose GovernmentChanges table is not complete is dark and placed as a gap, so a recording without the table holds no change and says why; a country CountryLinks does not link, or a token LexicalTokens does not spell, is not recorded with its reason while the change is kept",
};

const CHANGES_AT: usize = 0;
const LINKS_AT: usize = 1;
const LEXICON_AT: usize = 2;

const INPUTS: [Input; 3] = [
    Input { table: TableId::GovernmentChanges, columns: &["epoch", "hour", "after_ideology"], keyed: false },
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    LEXICON,
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &GOVERNMENT_CHANGES,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::RunStart,
    open,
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
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.u64(self.next_id))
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
        self.lexicon.hour(&tokens);
        if !changes.complete() {
            self.out.dark(Dark::Blind(Arc::from(changes.refusal())));
            return;
        }
        self.out.lit();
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
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the government changes log's loose fields are not one record".to_owned());
        };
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use dataset::Registration;
    use dataset::log::Filter;
    use dataset::log_read::Ask;
    use dataset::testing::{Campaign, recording, snapshot};
    use replay_data::rows::{CountryLinkRow, GovernmentChangeRow, LexicalTokenRow};
    use timeline::Span;

    use super::*;

    fn change(country: u32, sequence: u64, hour: i32, after: Option<u32>) -> GovernmentChangeRow {
        GovernmentChangeRow { country, sequence, epoch: 1, hour, after_ideology: after, ..GovernmentChangeRow::default() }
    }

    fn campaign() -> Campaign {
        let recording = recording(1, |s, h| {
            if h > 9 {
                return;
            }
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 1 }, CountryLinkRow { id: 200, canonical_slot: 2 }]);
            snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zz_fascism".to_vec() }, LexicalTokenRow { token: 8, literal: b"zz_democratic".to_vec() }]);
            match h {
                0 | 1 => snapshot(s, TableId::GovernmentChanges, &[change(100, 1, -40, Some(8))]),
                2..=4 => snapshot(s, TableId::GovernmentChanges, &[change(100, 1, -40, Some(8)), change(100, 2, 2, Some(7))]),
                5 => {}
                _ => snapshot(s, TableId::GovernmentChanges, &[change(100, 1, -40, Some(8)), change(100, 2, 2, Some(7)), change(200, 1, 7, None), change(300, 1, 8, Some(8))]),
            }
        });
        Campaign { facts: Facts::default(), recording, stretches: vec![(0, 0, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() }
    }

    fn text(value: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(value).unwrap()))
    }

    #[test]
    fn government_changes_log_each_change_once_with_its_hour_holder_slot_and_new_ideology() {
        let campaign = campaign();
        let reg = Registration::Stream(&DATASET);
        let instance = GOVERNMENT_CHANGES.instance(GOVERNMENT_CHANGES.defaults());
        let mut baked = dataset_fixtures::log(&campaign, reg, &instance);

        let at4 = baked.page(4, Ask { offset: 0, limit: 10, filter: None, sift: Default::default() });
        assert_eq!(at4.total, 2, "a change listed again on later hours is one occurrence");
        let cells = |page: &dataset::log_read::Page, at: usize| page.rows[at].occurrence.cells.clone();
        assert_eq!(cells(&at4, 0)[COL_DATE], Cell::Int(2));
        assert_eq!(cells(&at4, 0)[COL_COUNTRY], Cell::Int(1));
        assert_eq!(cells(&at4, 0)[COL_IDEOLOGY], text("zz_fascism"));
        assert_eq!(cells(&at4, 1)[COL_DATE], Cell::Int(-40), "a change from before the recording keeps its own date");
        assert_eq!(cells(&at4, 1)[COL_IDEOLOGY], text("zz_democratic"));

        let at9 = baked.page(9, Ask { offset: 0, limit: 10, filter: None, sift: Default::default() });
        assert_eq!(at9.total, 4);
        assert_eq!((at9.gaps.len(), at9.gaps.first().map(|g| (g.first, g.last))), (1, Some((5, 5))), "an hour without the table is dark");
        let unnamed = at9.rows.iter().map(|row| &row.occurrence.cells).find(|cells| cells[COL_DATE] == Cell::Int(7)).unwrap();
        assert!(matches!(&unnamed[COL_IDEOLOGY], Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == NO_IDEOLOGY));
        let unlinked = at9.rows.iter().map(|row| &row.occurrence.cells).find(|cells| cells[COL_DATE] == Cell::Int(8)).unwrap();
        assert!(matches!(&unlinked[COL_COUNTRY], Cell::Text(TextValue::NotRecorded(_))));

        let first = baked.page(9, Ask { offset: 0, limit: 10, filter: Some(Filter::one(COL_COUNTRY as u8, 1)), sift: Default::default() });
        assert_eq!(first.total, 2);
        let second = baked.page(9, Ask { offset: 0, limit: 10, filter: Some(Filter::one(COL_COUNTRY as u8, 2)), sift: Default::default() });
        assert_eq!(second.total, 1);
    }
}
