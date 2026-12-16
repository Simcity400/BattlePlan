use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, Hour, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::Facts;
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use game_model::leader_career::{COMMAND_ARMY, COMMAND_ARMY_GROUP, COMMAND_NAVY, GAIN_GAINED};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Codec, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Text, TextValue};

pub static LEADER_COMMANDS: Descriptor = Descriptor {
    name: "land.leader-commands",
    version: 2,
    title: "Commander command and trait history",
    shape: Shape::History,
    key: "Each run's lane is the commander's 64-bit leader reference; bit 63 of key is 0 for a command span (bits 62..61 = kind, bit 60 = source, id = formation) and 1 for a trait milestone (id = class << 32 | token_id)",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers while LeaderCommandSpans or LeaderTraitGains is not complete, ends every open run unseen and is a gap in the history",
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &LEADER_COMMANDS,
    inputs: &[
        Input { table: TableId::LeaderCommandSpans, columns: &["leader", "first_hour", "kind"], keyed: false },
        Input { table: TableId::LeaderTraitGains, columns: &["class"], keyed: false },
    ],
    kind: Kind::History,
    seed: Seed::BranchStart,
    open: |_, _| Box::new(LeaderCommandsFold::new()),
};

pub const KIND_COL: ColumnSpec = ColumnSpec::new("kind", CellKind::Text, "army, army-group, fleet, or trait").label("Kind");
pub const NAME_COLUMNS: [ColumnSpec; 3] = [NAME, KIND_COL, ART];

pub static LEADER_COMMAND_NAMES: Descriptor = Descriptor {
    name: "land.leader-command-names",
    version: 2,
    title: "Commander formation and trait names",
    shape: Shape::Table,
    key: "One row per formation ever commanded on the branch (c:<source>:<formation>) and per trait token ever gained (t:<token_id>)",
    columns: &NAME_COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A formation whose stored name was not recorded carries a NotRecorded reason; the hour is refused while both LeaderCommandSpans and LeaderTraitGains are not complete",
};

pub static NAMES_DATASET: Dataset = Dataset {
    descriptor: &LEADER_COMMAND_NAMES,
    inputs: &[
        Input { table: TableId::LeaderCommandSpans, columns: &["kind", "name"], keyed: false },
        Input { table: TableId::LeaderTraitGains, columns: &["spelling"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| Box::new(LeaderCommandNamesFold::new(Arc::clone(&facts.names))),
};

pub const SHARED_LANE: &str = "Two formations are drawn together here, so which commander led each at this hour is not recorded";

pub fn is_trait_key(key: u64) -> bool {
    (key >> 63) != 0
}

pub fn command_kind_of(key: u64) -> u8 {
    ((key >> 61) & 0b11) as u8
}

pub fn command_source_of(key: u64) -> u8 {
    ((key >> 60) & 1) as u8
}

pub fn command_key(source: u8, kind: u8, formation: u64) -> u64 {
    let low_mask = (1u64 << 60) - 1;
    let folded = if formation <= low_mask { formation } else { (formation ^ (formation >> 60).wrapping_mul(0x9e37_79b9_7f4a_7c15)) & low_mask };
    (u64::from(kind & 0b11) << 61) | (u64::from(source & 1) << 60) | folded
}

pub fn trait_key(leader: u64, token_id: u32, class: u8) -> u64 {
    let mut x = leader ^ (u64::from(token_id).wrapping_mul(0x9e37_79b9_7f4a_7c15)) ^ (u64::from(class).wrapping_mul(0xbf58_476d_1ce4_e5b9));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (1u64 << 63) | (x & ((1u64 << 63) - 1))
}

pub fn trait_id(token_id: u32, class: u8) -> i64 {
    ((u64::from(class) << 32) | u64::from(token_id)) as i64
}

pub fn trait_token_of(id: i64) -> u32 {
    (id as u64 & 0xFFFF_FFFF) as u32
}

pub fn trait_class_of(id: i64) -> u8 {
    ((id as u64 >> 32) & 0xFF) as u8
}

pub fn formation_row_key(source: u8, formation: u64) -> String {
    format!("c:{source}:{formation}")
}

pub fn trait_row_key(token_id: u32) -> String {
    format!("t:{token_id}")
}

pub struct LeaderCommandsFold {
    out: HistoryOut,
    leader_col: usize,
    first_col: usize,
    kind_col: usize,
    class_col: usize,
    commands: Kept<u64, (u64, i64, i32)>,
    prev_traits: Kept<u64, ()>,
    seen_traits: Kept<(u64, u32), ()>,
}

const COMMANDS: u8 = handover::OWN;
const PREV_TRAITS: u8 = handover::OWN + 1;
const SEEN_TRAITS: u8 = handover::OWN + 2;

fn put_command(command: &(u64, i64, i32), w: &mut Writer) {
    w.u64(command.0);
    w.i64(command.1);
    w.i64(i64::from(command.2));
}

fn command_of(r: &mut Reader<'_>) -> Result<(u64, i64, i32), CodecError> {
    let leader = r.u64()?;
    let formation = r.i64()?;
    let first_hour = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
    Ok((leader, formation, first_hour))
}

fn put_unit(_: &(), _: &mut Writer) {}

fn unit_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
    Ok(())
}

impl Default for LeaderCommandsFold {
    fn default() -> Self {
        Self::new()
    }
}

impl LeaderCommandsFold {
    pub fn new() -> Self {
        Self {
            out: HistoryOut::new(),
            leader_col: fold::column(TableId::LeaderCommandSpans, "leader"),
            first_col: fold::column(TableId::LeaderCommandSpans, "first_hour"),
            kind_col: fold::column(TableId::LeaderCommandSpans, "kind"),
            class_col: fold::column(TableId::LeaderTraitGains, "class"),
            commands: Kept::new(),
            prev_traits: Kept::new(),
            seen_traits: Kept::new(),
        }
    }

    fn dark(&mut self, dark: Dark) {
        self.commands.clear();
        self.prev_traits.clear();
        self.out.dark(dark);
    }
}

impl Stream for LeaderCommandsFold {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let (spans, gains) = (at.input(0), at.input(1));
        if !spans.complete() {
            self.dark(Dark::Blind(Arc::from(spans.refusal())));
            return;
        }
        if !gains.complete() {
            self.dark(Dark::Blind(Arc::from(gains.refusal())));
            return;
        }
        let was_dark = self.out.lit();
        if !was_dark && spans.quiet() && !spans.moved && gains.quiet() && !gains.moved && self.prev_traits.is_empty() {
            return;
        }

        let mut next_commands: BTreeMap<u64, (u64, i64, i32)> = BTreeMap::new();
        let mut shared = false;
        for (slot, raw_key) in spans.rows() {
            let Some(leader) = spans.number(self.leader_col, slot).map(|v| v as u64).filter(|&id| id != 0) else {
                continue;
            };
            let source = (raw_key >> 64) as u8;
            let formation = raw_key as u64;
            let first_hour = spans.number(self.first_col, slot).map_or(at.hour, |v| v as i32);
            let kind = spans.number(self.kind_col, slot).map_or(COMMAND_ARMY, |v| v as u8);
            let key = command_key(source, kind, formation);
            if let Some(held) = next_commands.insert(key, (leader, formation as i64, first_hour)) {
                shared |= held.1 != formation as i64;
            }
        }
        if shared {
            self.dark(Dark::Blind(Arc::from(SHARED_LANE)));
            return;
        }
        for &gone in self.commands.keys().filter(|k| !next_commands.contains_key(k)) {
            self.out.absent(gone);
        }
        for (&key, &(leader, formation_id, first_hour)) in &next_commands {
            let began = !was_dark && self.commands.get(&key) != Some(&(leader, formation_id, first_hour));
            self.out.present(key, leader, formation_id, began);
        }
        self.commands.retain(|key, _| next_commands.contains_key(key));
        for (key, command) in next_commands {
            if self.commands.get(&key) != Some(&command) {
                self.commands.insert(key, command);
            }
        }

        let mut next_traits: BTreeMap<u64, (u64, i64)> = BTreeMap::new();
        for (slot, raw_key) in gains.rows() {
            let gain_hour = (raw_key >> 32) as u32 as i32;
            if gain_hour != at.hour {
                continue;
            }
            let leader = (raw_key >> 64) as u64;
            let token_id = raw_key as u32;
            let Some(class) = gains.number(self.class_col, slot).map(|v| v as u8) else {
                continue;
            };
            let fresh = !self.seen_traits.contains_key(&(leader, token_id));
            if fresh {
                self.seen_traits.insert((leader, token_id), ());
            }
            if class == GAIN_GAINED || fresh {
                let key = trait_key(leader, token_id, class);
                next_traits.insert(key, (leader, trait_id(token_id, class)));
            }
        }
        for &old in self.prev_traits.keys() {
            if !next_traits.contains_key(&old) {
                self.out.absent(old);
            }
        }
        self.prev_traits.retain(|key, _| next_traits.contains_key(key));
        for (key, (leader, id)) in next_traits {
            self.out.present(key, leader, id, true);
            if !self.prev_traits.contains_key(&key) {
                self.prev_traits.insert(key, ());
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.commands.settle();
        self.prev_traits.settle();
        self.seen_traits.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::HISTORY, out)
            && self.commands.export(COMMANDS, out, put_command)
            && self.prev_traits.export(PREV_TRAITS, out, put_unit)
            && self.seen_traits.export(SEEN_TRAITS, out, put_unit)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::HISTORY, COMMANDS, PREV_TRAITS, SEEN_TRAITS])?;
        self.out.import(handover::HISTORY, records)?;
        self.commands.import(COMMANDS, records, command_of)?;
        self.prev_traits.import(PREV_TRAITS, records, unit_of)?;
        self.seen_traits.import(SEEN_TRAITS, records, unit_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let history = self.out.changed(handover::HISTORY, out);
        let commands = self.commands.changed(COMMANDS, out, put_command);
        let prev_traits = self.prev_traits.changed(PREV_TRAITS, out, put_unit);
        let seen_traits = self.seen_traits.changed(SEEN_TRAITS, out, put_unit);
        history && commands && prev_traits && seen_traits
    }
}

const UNNAMED_FORMATION: &str = "The formation's name was not recorded";
const BAD_FORMATION_NAME: &str = "The formation's recorded name is not text";
const BAD_TRAIT_TOKEN: &str = "This trait's name could not be read from the recording";

fn kind_word(kind: u8) -> &'static str {
    match kind {
        COMMAND_ARMY_GROUP => "army-group",
        COMMAND_NAVY => "fleet",
        _ => "army",
    }
}

fn known_cell(s: &str) -> Cell {
    Cell::Text(TextValue::from_option(Some(s), reason("The recording gives no text")))
}

const FORMATION: u8 = 0;
const TRAIT: u8 = 1;
const NO_TEXT: u8 = 0;

fn formation_key(decoded: Option<std::io::Result<Option<Vec<u8>>>>) -> NameKey {
    match decoded {
        Some(Ok(Some(bytes))) => NameKey::Bytes(bytes.into()),
        Some(Ok(None)) | None => NameKey::Code(NO_TEXT),
        Some(Err(err)) => NameKey::Recorded(Arc::from(err.to_string().as_str())),
    }
}

fn formation_name(key: &NameKey) -> Option<TextValue> {
    Some(match key {
        NameKey::Bytes(bytes) if !bytes.is_empty() => match std::str::from_utf8(bytes) {
            Ok(text) => match Text::new(text.trim()) {
                Ok(t) => TextValue::Known(t),
                Err(_) => TextValue::NotRecorded(reason(UNNAMED_FORMATION)),
            },
            Err(_) => TextValue::NotRecorded(reason(BAD_FORMATION_NAME)),
        },
        NameKey::Bytes(_) | NameKey::Code(NO_TEXT) => TextValue::NotRecorded(reason(UNNAMED_FORMATION)),
        NameKey::Recorded(_) => TextValue::NotRecorded(reason("This formation's name could not be read from the recording")),
        _ => return None,
    })
}

fn trait_cells(names: &Names, spelling: &NameKey) -> Option<(TextValue, Cell)> {
    Some(match spelling {
        NameKey::Bytes(bytes) => match std::str::from_utf8(bytes).ok().filter(|s| !s.is_empty()) {
            Some(spelling) => (names.text(spelling), Cell::Art(dataset::art::leader_trait(spelling))),
            None => (TextValue::NotRecorded(reason(BAD_TRAIT_TOKEN)), Cell::Empty),
        },
        NameKey::Code(NO_TEXT) => (TextValue::NotRecorded(reason(BAD_TRAIT_TOKEN)), Cell::Empty),
        _ => return None,
    })
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let cells = match key?.list() {
        [NameKey::Code(FORMATION), name] => vec![Cell::Text(formation_name(name)?), Cell::Empty],
        [NameKey::Code(TRAIT), spelling] => {
            let (name, art) = trait_cells(&facts.names, spelling)?;
            vec![Cell::Text(name), art]
        }
        _ => return None,
    };
    Some(Named::Cells(cells))
}

pub struct LeaderCommandNamesFold {
    names: Arc<Names>,
    shown: Shown<(u8, u8, u64)>,
    remembered: Kept<(u8, u8, u64), (String, Vec<Cell>)>,
    kind_col: usize,
    name_col: usize,
    spelling_col: usize,
    refused: bool,
    told: handover::Scalars,
    keyed: Keyed,
}

const NAMES_SCALARS: u8 = handover::OWN;
const NAMES_REMEMBERED: u8 = handover::OWN + 1;

fn put_named(named: &(String, Vec<Cell>), w: &mut Writer) {
    w.str(&named.0);
    w.list(&named.1, |w, cell| cell.encode(w));
}

fn named_of(r: &mut Reader<'_>) -> Result<(String, Vec<Cell>), CodecError> {
    let key = r.str()?.to_string();
    let cells = r.list(Cell::decode)?;
    Ok((key, cells))
}

impl LeaderCommandNamesFold {
    pub fn new(names: Arc<Names>) -> Self {
        let columns = NAME_COLUMNS.iter().map(|c| Column::new(c.key, c.label)).collect();
        Self {
            names,
            shown: Shown::compact(columns),
            remembered: Kept::new(),
            kind_col: fold::column(TableId::LeaderCommandSpans, "kind"),
            name_col: fold::column(TableId::LeaderCommandSpans, "name"),
            spelling_col: fold::column(TableId::LeaderTraitGains, "spelling"),
            refused: false,
            told: handover::Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.refused))
    }

    fn set_entry(&mut self, id: (u8, u8, u64), key: String, cells: Vec<Cell>, name_key: NameKey) {
        self.keyed.set(&RowKey::new(key.clone()), name_key);
        if self.remembered.get(&id).is_some_and(|(_, existing)| existing == &cells) {
            return;
        }
        self.shown.set(id, RowKey::new(key.clone()), cells.clone());
        self.remembered.insert(id, (key, cells));
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for LeaderCommandNamesFold {
    fn hour(&mut self, at: &Hour<'_>) {
        let (spans, gains) = (at.input(0), at.input(1));
        if !spans.complete() && !gains.complete() {
            if !self.refused || spans.moved || gains.moved {
                self.refuse(&spans.refusal());
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            for (&id, (key, cells)) in self.remembered.iter() {
                self.shown.set(id, RowKey::new(key.clone()), cells.clone());
            }
        }
        if spans.complete() && (spans.whole || spans.moved || !spans.quiet()) {
            let rows = if spans.whole || spans.moved { spans.rows() } else { spans.touched() };
            for (slot, raw_key) in rows {
                let source = (raw_key >> 64) as u8;
                let formation = raw_key as u64;
                let kind = spans.number(self.kind_col, slot).map_or(COMMAND_ARMY, |v| v as u8);
                let name_key = formation_key(spans.opaque::<Option<Vec<u8>>>(self.name_col, slot));
                let name = formation_name(&name_key).unwrap_or_else(|| TextValue::NotRecorded(reason(UNNAMED_FORMATION)));
                let id = (0, source, formation);
                if matches!(name, TextValue::NotRecorded(_))
                    && self.remembered.get(&id).is_some_and(|(_, cells)| matches!(cells[0], Cell::Text(TextValue::Known(_))))
                {
                    continue;
                }
                let cells = vec![Cell::Text(name), known_cell(kind_word(kind)), Cell::Empty];
                self.set_entry(id, formation_row_key(source, formation), cells, NameKey::List(vec![NameKey::Code(FORMATION), name_key]));
            }
        }
        if gains.complete() && (gains.whole || gains.moved || !gains.quiet()) {
            let rows = if gains.whole || gains.moved { gains.rows() } else { gains.touched() };
            for (slot, raw_key) in rows {
                let token_id = raw_key as u32;
                let spelling = gains.text(self.spelling_col, slot).map_or(NameKey::Code(NO_TEXT), |bytes| NameKey::Bytes(bytes.into()));
                let (tname, art) = trait_cells(&self.names, &spelling).unwrap_or_else(|| (TextValue::NotRecorded(reason(BAD_TRAIT_TOKEN)), Cell::Empty));
                let cells = vec![Cell::Text(tname), known_cell("trait"), art];
                self.set_entry((1, 0, u64::from(token_id)), trait_row_key(token_id), cells, NameKey::List(vec![NameKey::Code(TRAIT), spelling]));
            }
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.remembered.settle();
        self.keyed.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.remembered.settle();
        self.keyed.settle();
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.remembered.settle();
        self.keyed.settle();
        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(NAMES_SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.remembered.export(NAMES_REMEMBERED, out, put_named) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[NAMES_SCALARS, handover::SHOWN, NAMES_REMEMBERED, handover::KEYS])?;
        let mut scalars = handover::of(records, NAMES_SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the commander formation names' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("commander formation names' fields", bytes, |r| r.bool())?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.remembered.import(NAMES_REMEMBERED, records, named_of)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(NAMES_SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let remembered = self.remembered.changed(NAMES_REMEMBERED, out, put_named);
        let keyed = self.keyed.changed(out);
        scalars && shown && remembered && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
