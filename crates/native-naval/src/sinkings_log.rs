use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon};
use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named, Spelled};
use dataset::log::{Birth, LogOut, Occurrence};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use game_model::battle_link::{NO_BATTLE_FOR_SINKING, NavalCombatRef, OCCURRENCE_KEY_MISSING};
use replay_data::rows::{SunkShipEntry, TableId};
use widget_data::model::{Cell, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Text, TextValue};

pub const COL_DATE: usize = 0;
pub(crate) const COL_SHIP: usize = 1;
pub(crate) const COL_CLASS: usize = 2;
pub const COL_ART: usize = 3;
pub(crate) const COL_VICTIM: usize = 4;
pub(crate) const COL_ATTACKER: usize = 5;
pub(crate) const COL_SEA_ZONE: usize = 6;
pub(crate) const COL_CAUSE: usize = 7;
pub const COL_COUNTRY: usize = 8;
pub(crate) const COL_BATTLE: usize = 9;

pub fn combat_ref(occurrence: &Occurrence) -> Result<NavalCombatRef, String> {
    match occurrence.cells.get(COL_BATTLE) {
        Some(Cell::Key(key)) => NavalCombatRef::parse(key.as_str()).ok_or_else(|| OCCURRENCE_KEY_MISSING.to_owned()),
        Some(Cell::Text(TextValue::NotRecorded(why))) => Err(why.as_str().to_owned()),
        _ => Err(NO_BATTLE_FOR_SINKING.to_owned()),
    }
}

pub fn sink_hour(occurrence: &Occurrence) -> Option<i32> {
    match occurrence.cells.get(COL_DATE) {
        Some(Cell::Int(hour)) => i32::try_from(*hour).ok(),
        _ => None,
    }
}

pub(crate) const KEY_COUNTRY: &str = "country";
pub(crate) const SHIP_NAME_MISSING: &str = "Ship name was not recorded";
pub(crate) const CLASS_MISSING: &str = "Ship class was not recorded";
pub(crate) const VICTIM_MISSING: &str = "Victim country was not recorded";
pub(crate) const ATTACKER_MISSING: &str = "Killer country was not recorded";
pub(crate) const SEA_ZONE_MISSING: &str = "Sea zone was not recorded";
pub(crate) const CAUSE_MISSING: &str = "Sinking cause was not recorded";
pub(crate) const SUB_UNIT_FALLBACK: &str = "Recorded definitions do not carry sub-unit canonicalisation yet; showing recorded class name";

pub static SINKINGS_LOG: Descriptor = Descriptor {
    name: "naval.sinkings-log",
    version: 4,
    title: "Ships sunk",
    shape: Shape::Log,
    key: "One occurrence for every ship sinking first witnessed in SunkShips on the branch, ordered by observation hour and entry order",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the ship was sunk").label("Date"),
        ColumnSpec::new("ship", CellKind::Text, "The sunk ship's recorded name, localised when it names a localisation key; not recorded when blank or invalid text").label("Ship"),
        ColumnSpec::new("class", CellKind::Text, "The sunk ship's class from LexicalTokens and recording localisation; where the localisation has no entry for the class token, the recorded class name as partial, else the token as the game spells it; partial with the recorded class name when the localisation is not recorded").label("Class"),
        ColumnSpec::new("art", CellKind::Art, "The ship class icon sprite handle (GFX_unit_<class>_icon_medium) when present in the recording's sprite catalogue").label("Class Icon"),
        ColumnSpec::new("victim", CellKind::Value, "The victim country's canonical holder slot at the hour the sinking was witnessed; not recorded with the reason when unlinked").label("Victim"),
        ColumnSpec::new("attacker", CellKind::Value, "The credited killer country's canonical holder slot at the hour the sinking was witnessed; empty on non-country causes, or not recorded when unlinked").label("Killer"),
        ColumnSpec::new("sea_zone", CellKind::Text, "Sea zone where the ship sank, resolved from the recording's strategic regions and localisation; partial with the recorded province id and reason when unavailable").label("Sea Zone"),
        ColumnSpec::new("cause", CellKind::Text, "What sank the ship: named killer ship, aircraft/carrier, or recorded cause text; not recorded when absent").label("Cause"),
        ColumnSpec::new(KEY_COUNTRY, CellKind::Value, "Every country involved in the sinking (victim and killer) by canonical holder slot: the column a view filters on").indexed(),
        ColumnSpec::new("battle", CellKind::Text, "Recorded naval combat handle from SunkShips.battle when non-zero; not recorded with its reason when the recording names no battle for this sinking"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose SunkShips table is not complete or fails to decode is marked dark and placed as a gap; missing CountryLinks or LexicalTokens withhold affected country slots or class names by name while keeping the sinking; unmapped sea zones and sub-unit canonicalisation fall back honestly as partial with their reasons; the witnessed set carries across gaps and joined sessions, so a sinking the game still lists after a load is not listed again",
};

const SUNK_AT: usize = 0;
const LINKS_AT: usize = 1;
const LEXICON_AT: usize = 2;

const INPUTS: [Input; 3] = [
    Input { table: TableId::SunkShips, columns: &["entries"], keyed: false },
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    LEXICON,
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &SINKINGS_LOG,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::BranchStart,
    open,
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Log, dataset::form::Carry::None, dataset::form::Served::Hours).display(&["ship", "class", "sea_zone", "cause"])),
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(SinkingsFold::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)))
}

pub(crate) fn clean_text(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let raw = std::str::from_utf8(bytes).ok()?;
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn stored_text(bytes: &[u8], names: &Names) -> Option<String> {
    let raw = clean_text(bytes)?;
    if names.is_withheld(&raw) {
        return Some(dataset::WITHHELD_LABEL.to_owned());
    }
    if let Ok(Some(localised)) = names.get(&raw)
        && let Some(clean) = clean_text(localised.as_bytes())
    {
        return Some(clean);
    }
    Some(raw)
}

fn known_text(text: &str, missing: &str) -> TextValue {
    match Text::new(text) {
        Ok(known) => TextValue::Known(known),
        Err(_) => TextValue::NotRecorded(reason(missing)),
    }
}

pub(crate) fn capitalised(text: TextValue) -> TextValue {
    let TextValue::Known(known) = &text else { return text };
    let mut letters = known.as_str().chars();
    let started: String = letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect();
    Text::new(started).map_or(text, TextValue::Known)
}

fn partial_text(text: &str, why: &str) -> TextValue {
    match Text::new(text) {
        Ok(t) => TextValue::Partial { text: t, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

const NONE: u8 = 0;

fn class_of(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<(TextValue, Cell)> {
    let [NameKey::Id(token), NameKey::Bytes(recorded_bytes), spelled] = key.list() else { return None };
    let token = u32::try_from(*token).ok()?;
    let recorded = clean_text(recorded_bytes);
    if token == 0 {
        let label = match recorded {
            Some(text) => partial_text(&text, SUB_UNIT_FALLBACK),
            None => TextValue::NotRecorded(reason(CLASS_MISSING)),
        };
        return Some((label, Cell::Empty));
    }
    Some(match spelled.spelled()? {
        Spelled::Spelling(spelling) if !spelling.is_empty() => {
            let art = {
                let sprite = format!("GFX_unit_{spelling}_icon_medium");
                match definitions.sprite(&sprite) {
                    Ok(Some(_)) => Cell::Art(dataset::art::sprite(&sprite, spelling)),
                    _ => Cell::Empty,
                }
            };
            let label = match names.get(spelling) {
                Ok(Some(localised)) => known_text(&localised, CLASS_MISSING),
                Ok(None) => match recorded {
                    Some(text) => partial_text(&text, SUB_UNIT_FALLBACK),
                    None => known_text(spelling, CLASS_MISSING),
                },
                Err(why) => match recorded {
                    Some(text) => partial_text(&text, &why),
                    None => TextValue::NotRecorded(reason(&why)),
                },
            };
            (label, art)
        }
        Spelled::Spelling(_) | Spelled::Unspelled(_) => {
            let why = "This ship class's name was not recorded".to_owned();
            let label = match recorded {
                Some(text) => partial_text(&text, &why),
                None => TextValue::NotRecorded(reason(&why)),
            };
            (label, Cell::Empty)
        }
        Spelled::Unread(why) => {
            let label = match recorded {
                Some(text) => partial_text(&text, why),
                None => TextValue::NotRecorded(reason(why)),
            };
            (label, Cell::Empty)
        }
    })
}

fn cause_of(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<TextValue> {
    let [NameKey::Bytes(attribution), NameKey::Code(cause_record), killer, NameKey::Code(damage)] = key.list() else { return None };
    let attr_text = stored_text(attribution, names);
    if *cause_record != 0 {
        return Some(match attr_text {
            Some(text) => known_text(&text, CAUSE_MISSING),
            None => TextValue::NotRecorded(reason(CAUSE_MISSING)),
        });
    }
    let killer_class = match killer {
        NameKey::Code(NONE) => None,
        class => class_of(names, definitions, class)?.0.text().map(|t| t.as_str().to_owned()),
    };
    if *damage != 0 {
        let text = match (attr_text, killer_class) {
            (Some(carrier), Some(class)) => format!("Aircraft from {carrier} ({class})"),
            (Some(carrier), None) => format!("Aircraft from {carrier}"),
            (None, _) => "Air attack".to_owned(),
        };
        return Some(known_text(&text, CAUSE_MISSING));
    }
    Some(match attr_text {
        Some(ship) => {
            let text = match killer_class {
                Some(class) => format!("Sunk by {ship} ({class})"),
                None => format!("Sunk by {ship}"),
            };
            known_text(&text, CAUSE_MISSING)
        }
        None => TextValue::NotRecorded(reason(CAUSE_MISSING)),
    })
}

fn sea_zone_of(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<TextValue> {
    Some(match key {
        NameKey::Code(NONE) => TextValue::NotRecorded(reason(SEA_ZONE_MISSING)),
        NameKey::Id(province) => dataset::definitions::sea_zone_name(u32::try_from(*province).ok()?, names, definitions),
        _ => return None,
    })
}

fn ship_of(names: &Names, key: &NameKey) -> Option<TextValue> {
    let NameKey::Bytes(ship) = key else { return None };
    Some(match stored_text(ship, names) {
        Some(name) => known_text(&name, SHIP_NAME_MISSING),
        None => TextValue::NotRecorded(reason(SHIP_NAME_MISSING)),
    })
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let (names, definitions) = (&*facts.names, &*facts.definitions);
    let [ship, class, sea, cause] = key?.list() else { return None };
    let (class, art) = class_of(names, definitions, class)?;
    Some(Named::Cells(vec![
        Cell::Text(ship_of(names, ship)?),
        Cell::Text(class),
        art,
        Cell::Text(sea_zone_of(names, definitions, sea)?),
        Cell::Text(cause_of(names, definitions, cause)?),
    ]))
}

struct SinkingsFold {
    out: LogOut,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    lexicon: Lexicon,
    seen: Kept<i32, Vec<(SunkShipEntry, usize)>>,
    next_id: u64,
    col_entries: usize,
    col_link_slot: usize,
    lit: bool,
    told: handover::Scalars,
    keyed: Keyed,
}

const SCALARS: u8 = handover::OWN;
const SEEN: u8 = handover::OWN + 1;

fn put_copies(copies: &Vec<(SunkShipEntry, usize)>, w: &mut Writer) {
    w.list(copies, |w, (entry, count)| {
        crate::sunk_classes::put_sunk(w, entry);
        w.usize(*count);
    });
}

fn copies_of(r: &mut Reader<'_>) -> Result<Vec<(SunkShipEntry, usize)>, CodecError> {
    r.list(|r| Ok((crate::sunk_classes::sunk_of(r)?, r.usize()?)))
}

impl SinkingsFold {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            out: LogOut::new(&SINKINGS_LOG),
            names,
            definitions,
            lexicon: Lexicon::default(),
            seen: Kept::new(),
            next_id: 0,
            col_entries: fold::column(TableId::SunkShips, "entries"),
            col_link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            lit: false,
            told: handover::Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.u64(self.next_id);
            w.bool(self.lit);
        })
    }

    fn forget_world(&mut self) {
        self.lexicon.forget();
        self.lit = false;
    }

    fn resolve_country(&self, links: &In<'_>, raw: u32, missing: &str) -> (Cell, Option<u64>) {
        if raw == 0 {
            return (Cell::Text(TextValue::NotRecorded(reason(missing))), None);
        }
        if !links.complete() {
            return (Cell::Text(TextValue::NotRecorded(reason(&links.refusal()))), None);
        }
        let Some(row_slot) = links.find(u128::from(raw)) else {
            return (Cell::Text(TextValue::NotRecorded(reason("This country is not known"))), None);
        };
        match links.number(self.col_link_slot, row_slot).and_then(|v| u32::try_from(v).ok()) {
            Some(canonical) => (Cell::Int(i64::from(canonical)), Some(u64::from(canonical))),
            None => (Cell::Text(TextValue::NotRecorded(reason("This country is not known"))), None),
        }
    }

    fn class_key(&self, tokens: &In<'_>, token: u32, recorded_bytes: &[u8]) -> NameKey {
        let spelled = if token == 0 {
            NameKey::Code(NONE)
        } else {
            let found = self.lexicon.spelling(tokens, token);
            Spelled::of(&found, token).key()
        };
        NameKey::List(vec![NameKey::Id(u64::from(token)), NameKey::Bytes(recorded_bytes.into()), spelled])
    }

    fn cause_key(&self, tokens: &In<'_>, entry: &SunkShipEntry) -> NameKey {
        let killer = if entry.cause_record == 0 && entry.attribution_class_present != 0 {
            self.class_key(tokens, entry.attribution_class_token, &entry.attribution_class_name)
        } else {
            NameKey::Code(NONE)
        };
        NameKey::List(vec![
            NameKey::Bytes(entry.attribution_name.as_slice().into()),
            NameKey::Code(u8::from(entry.cause_record != 0)),
            killer,
            NameKey::Code(u8::from(entry.damage_source_reference != 0)),
        ])
    }

    fn build_birth(&mut self, links: &In<'_>, tokens: &In<'_>, entry: &SunkShipEntry) -> Birth {
        let id = self.next_id;
        self.next_id += 1;
        let (names, definitions) = (Arc::clone(&self.names), Arc::clone(&self.definitions));
        let ship_key = NameKey::Bytes(entry.ship_name.as_slice().into());
        let class_key = self.class_key(tokens, entry.class_token, &entry.class_name);
        let sea_key = if entry.province_present != 0 { NameKey::Id(u64::from(entry.province)) } else { NameKey::Code(NONE) };
        let cause_key = self.cause_key(tokens, entry);
        let ship = ship_of(&names, &ship_key).unwrap_or_else(|| TextValue::NotRecorded(reason(SHIP_NAME_MISSING)));
        let (class_text, art) = class_of(&names, &definitions, &class_key).unwrap_or_else(|| (TextValue::NotRecorded(reason(CLASS_MISSING)), Cell::Empty));
        let (victim_cell, victim_slot) = self.resolve_country(links, entry.victim_country, VICTIM_MISSING);
        let (attacker_cell, attacker_slot) = if entry.attacker_country == 0 && entry.cause_record != 0 {
            (Cell::Empty, None)
        } else {
            self.resolve_country(links, entry.attacker_country, ATTACKER_MISSING)
        };
        let sea_zone = sea_zone_of(&names, &definitions, &sea_key).unwrap_or_else(|| TextValue::NotRecorded(reason(SEA_ZONE_MISSING)));
        let cause = cause_of(&names, &definitions, &cause_key).unwrap_or_else(|| TextValue::NotRecorded(reason(CAUSE_MISSING)));
        self.keyed.set(&RowKey::new(id.to_string()), NameKey::List(vec![ship_key, class_key, sea_key, cause_key]));

        let mut indexed_slots = BTreeSet::new();
        if let Some(s) = victim_slot {
            indexed_slots.insert(s);
        }
        if let Some(s) = attacker_slot {
            indexed_slots.insert(s);
        }
        let index: Vec<(u8, u64)> = indexed_slots.into_iter().map(|slot| (COL_COUNTRY as u8, slot)).collect();

        let battle = if entry.battle != 0 {
            Cell::Key(RowKey::new(NavalCombatRef(entry.battle).encode()))
        } else {
            Cell::Text(TextValue::NotRecorded(reason(NO_BATTLE_FOR_SINKING)))
        };

        let cells = vec![
            Cell::Int(i64::from(entry.sink_hour)),
            Cell::Text(ship),
            Cell::Text(class_text),
            art,
            victim_cell,
            attacker_cell,
            Cell::Text(sea_zone),
            Cell::Text(cause),
            Cell::Empty,
            battle,
        ];
        Birth { id, index, cells, children: Vec::new() }
    }
}

impl Stream for SinkingsFold {
    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.keyed.clear();
        self.out.begin(at.hour);
        if at.fresh {
            self.forget_world();
        }
        let sunk = at.input(SUNK_AT);
        let links = at.input(LINKS_AT);
        let tokens = at.input(LEXICON_AT);
        self.lexicon.hour(&tokens);

        if !sunk.complete() {
            self.lit = false;
            let why = sunk.refused("Ships sunk are");
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }

        if self.lit && sunk.quiet() && !sunk.moved {
            self.out.lit();
            return;
        }

        let entries = match sunk.rows().first() {
            None => Vec::new(),
            Some(&(slot, _)) => match sunk.opaque::<Vec<SunkShipEntry>>(self.col_entries, slot) {
                Some(Ok(list)) => list,
                Some(Err(_)) => {
                    self.lit = false;
                    self.out.dark(Dark::Blind(Arc::from("Sunk ships could not be read from the recording".to_owned())));
                    return;
                }
                None => Vec::new(),
            },
        };

        self.out.lit();
        self.lit = true;

        let mut in_read: HashMap<(i32, usize), usize> = HashMap::new();
        let mut births = Vec::new();
        for entry in entries {
            let found = self
                .seen
                .get(&entry.sink_hour)
                .and_then(|copies| copies.iter().enumerate().find(|(_, (held, _))| *held == entry).map(|(idx, (_, count))| (idx, *count)));
            if let Some((idx, count)) = found {
                let current = in_read.entry((entry.sink_hour, idx)).or_default();
                *current += 1;
                if *current <= count {
                    continue;
                }
                let current = *current;
                if let Some(copies) = self.seen.get_mut(&entry.sink_hour) {
                    copies[idx].1 = current;
                }
            } else {
                let copies = self.seen.get_or_insert_with(entry.sink_hour, Vec::new);
                let idx = copies.len();
                copies.push((entry.clone(), 1));
                in_read.insert((entry.sink_hour, idx), 1);
            }
            births.push(entry);
        }

        for entry in births {
            let birth = self.build_birth(&links, &tokens, &entry);
            self.out.born_closed(birth);
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.out.begin(hour);
        self.forget_world();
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
        self.out.export(handover::LOG, out) && self.seen.export(SEEN, out, put_copies)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, SEEN])?;
        let bytes = handover::scalars(records, SCALARS, "the sinkings log's loose fields are not one record")?;
        let (next_id, lit) = handover::read("sinkings log's fields", bytes, |r| Ok((r.u64()?, r.bool()?)))?;
        self.next_id = next_id;
        self.lit = lit;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.seen.import(SEEN, records, copies_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let seen = self.seen.changed(SEEN, out, put_copies);
        scalars && log && seen
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }
}
