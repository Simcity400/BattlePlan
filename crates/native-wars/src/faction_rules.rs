use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::{self, Definitions, Lexicon, NOT_OPENED};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars, StateKey};
use dataset::keyed::{Keyed, NameKey, Named, Spelled};
use dataset::rows::reason;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Reason, Text, TextValue, Value};

use crate::casualty_totals::{hour_of, number_of, one_record};
use crate::faction_pools::reject_scripted;
use crate::factions::{FACTION, columns, key, link, text};

pub const SECTION: ColumnSpec = ColumnSpec::new("section", CellKind::Text, "Which section of the card the row belongs to: rule or upgrade");
pub const SUBTITLE: ColumnSpec = ColumnSpec::new("subtitle", CellKind::List, "Where the upgrade comes from, in parts: Shared doctrine, Shared programme, Faction minimum and its upgrade group, or the member and its upgrade group");
pub const SINCE: ColumnSpec = ColumnSpec::new("since", CellKind::Value, "The game hour when the rule or upgrade began, or why when it began is not recorded").label("Since");
pub const HELD_BEFORE: ColumnSpec = ColumnSpec::new("held-before", CellKind::Value, "1 where the rule or upgrade's start was not seen, because it was already held when the branch's tables were first read or was first seen after hours they were not, so its since hour is not when it began; else 0").label("Held Before");

pub const RULE_SECTION: &str = "rule";
pub const UPGRADE_SECTION: &str = "upgrade";
pub const RULES_STATUS_KEY: &str = "status/rules";
pub const UPGRADES_STATUS_KEY: &str = "status/upgrades";

pub const SINCE_UNRECORDED: &str = "It began in hours that were not recorded, so when is not recorded";

pub static FACTION_RULES: Descriptor = Descriptor {
    name: "wars.faction-rules",
    version: 5,
    title: "Faction upgrades and rules",
    shape: Shape::Table,
    key: "faction#id/rule#ordinal, faction#id/doctrine#ordinal, faction#id/programme#ordinal, faction#id/minimum#<group>, faction#id/member#<account>#<slot>#<group>; status/rules and status/upgrades carry table refusals when incomplete",
    columns: &[FACTION, SECTION, NAME, SUBTITLE, SINCE, HELD_BEFORE],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A rule or upgrade's start date is carried across a load that missed no hours and across a gap it is held on both sides of; one held when the branch's tables are first read is held since that hour, the campaign's start or the recording's; one first seen after a gap or an unrecorded stretch holds no start date, with why; if FactionRules is not complete status/rules carries its refusal, and if any upgrade table is not complete status/upgrades carries its refusal while complete upgrade tables still show",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &FACTION_RULES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::FactionRules, columns: &["token"], keyed: false },
        Input { table: TableId::FactionDoctrine, columns: &["token"], keyed: false },
        Input { table: TableId::FactionPrograms, columns: &["reference"], keyed: false },
        Input { table: TableId::FactionMinimumUpgrades, columns: &["group", "token"], keyed: false },
        Input { table: TableId::FactionAccounts, columns: &["upgrade_groups", "upgrade_tokens"], keyed: true },
        Input { table: TableId::FactionAccountOwners, columns: &["faction", "slot", "member"], keyed: false },
        Input { table: TableId::ProjectPrograms, columns: &["owner", "active_project"], keyed: true },
        Input { table: TableId::Projects, columns: &["definition_id", "program_reference"], keyed: true },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        definitions::LEXICON,
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(FactionRules::new(facts), facts, DATASET.inputs),
};

const RULES_AT: usize = 2;
const DOCTRINE_AT: usize = 3;
const PROGRAMS_AT: usize = 4;
const MINIMUMS_AT: usize = 5;
const ACCOUNTS_AT: usize = 6;
const OWNERS_AT: usize = 7;
const PROJ_PROGRAMS_AT: usize = 8;
const PROJECTS_AT: usize = 9;
const LINKS_AT: usize = 10;
const LEXICON_AT: usize = 11;

type KeyId = (u8, u64, u32, u32, u32);

const STATUS_RULES_ID: KeyId = (0, 0, 1, 0, 0);
const STATUS_UPGRADES_ID: KeyId = (0, 0, 2, 0, 0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SinceState {
    Known(i32),
    Opening(i32),
    UnrecordedStretch,
}

impl SinceState {
    fn cell(self) -> Cell {
        match self {
            Self::Known(hour) | Self::Opening(hour) => Cell::Value(Value::known(Fixed::from(hour))),
            Self::UnrecordedStretch => Cell::Value(Value::NotRecorded(reason(SINCE_UNRECORDED))),
        }
    }

    fn held_before(self) -> Cell {
        Cell::Value(Value::known(Fixed::from(i32::from(!matches!(self, Self::Known(_))))))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TrackKey {
    Rule(u64, u32),
    Doctrine(u64, u32),
    Programme(u64, u32),
    Minimum(u64, u32),
    Member(u64, u32, u32, u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TrackVal {
    Token(u32),
    Programme(Option<u32>, u64),
}

impl StateKey for TrackKey {
    fn put(self, w: &mut Writer) {
        let (tag, faction, rest) = match self {
            TrackKey::Rule(faction, ordinal) => (0, faction, [ordinal, 0, 0]),
            TrackKey::Doctrine(faction, ordinal) => (1, faction, [ordinal, 0, 0]),
            TrackKey::Programme(faction, ordinal) => (2, faction, [ordinal, 0, 0]),
            TrackKey::Minimum(faction, group) => (3, faction, [group, 0, 0]),
            TrackKey::Member(faction, account, slot, group) => (4, faction, [account, slot, group]),
        };
        w.u8(tag);
        w.u64(faction);
        for part in rest {
            w.u64(u64::from(part));
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let tag = r.u8()?;
        let faction = r.u64()?;
        let [first, second, third] = [number_of(r)?, number_of(r)?, number_of(r)?];
        Ok(match tag {
            0 => TrackKey::Rule(faction, first),
            1 => TrackKey::Doctrine(faction, first),
            2 => TrackKey::Programme(faction, first),
            3 => TrackKey::Minimum(faction, first),
            4 => TrackKey::Member(faction, first, second, third),
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

fn put_tracked(tracked: &(TrackVal, SinceState), w: &mut Writer) {
    match &tracked.0 {
        TrackVal::Token(token) => {
            w.u8(0);
            w.u64(u64::from(*token));
        }
        TrackVal::Programme(definition, reference) => {
            w.u8(1);
            w.opt(definition, |w, &definition| w.u64(u64::from(definition)));
            w.u64(*reference);
        }
    }
    match tracked.1 {
        SinceState::Known(hour) => {
            w.u8(0);
            w.i64(i64::from(hour));
        }
        SinceState::Opening(hour) => {
            w.u8(1);
            w.i64(i64::from(hour));
        }
        SinceState::UnrecordedStretch => w.u8(2),
    }
}

fn tracked_of(r: &mut Reader<'_>) -> Result<(TrackVal, SinceState), CodecError> {
    let value = match r.u8()? {
        0 => TrackVal::Token(number_of(r)?),
        1 => TrackVal::Programme(r.opt(number_of)?, r.u64()?),
        tag => return Err(CodecError::BadTag(tag)),
    };
    let since = match r.u8()? {
        0 => SinceState::Known(hour_of(r)?),
        1 => SinceState::Opening(hour_of(r)?),
        2 => SinceState::UnrecordedStretch,
        tag => return Err(CodecError::BadTag(tag)),
    };
    Ok((value, since))
}

const FIELDS_PART: u8 = handover::OWN;
const TRACKED_PART: u8 = handover::OWN + 1;

enum LabelPart {
    Known(String),
    Degraded(String, Reason),
    Pending(Reason),
}

#[derive(Clone, Copy)]
struct Fields {
    rule_token: usize,
    doctrine_token: usize,
    program_ref: usize,
    min_group: usize,
    min_token: usize,
    acc_groups: usize,
    acc_tokens: usize,
    owner_faction: usize,
    owner_slot: usize,
    owner_member: usize,
    pp_owner: usize,
    pp_active: usize,
    proj_def: usize,
    proj_ref: usize,
    canonical: usize,
}

#[derive(Clone, PartialEq, Eq)]
enum AccountUpgrades {
    Absent,
    DecodeErr,
    Lists(Vec<u32>, Vec<u32>),
    Unrecorded,
}

pub struct FactionRules {
    shown: Shown<KeyId>,
    fields: Fields,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    lexicon: Lexicon,
    tracked: Kept<TrackKey, (TrackVal, SinceState)>,
    prev_rules: bool,
    prev_doctrines: bool,
    prev_programmes: bool,
    prev_minimums: bool,
    prev_members: bool,
    refused: bool,
    told: Scalars,
    keyed: Keyed,
    opening: bool,
    used_tokens: HashSet<u32>,
    used_projects: HashSet<u128>,
    used_pp: HashSet<u128>,
    used_links: HashSet<u128>,
    used_accounts: HashMap<u128, AccountUpgrades>,
    used_ready: bool,
}

const STATUS: u8 = 0;
const RULE: u8 = 1;
const DOCTRINE: u8 = 2;
const UPGRADE: u8 = 3;
const PROGRAMME: u8 = 4;

fn spelled_text(spelled: Spelled<'_>, what: &str, named: impl FnOnce(&str) -> TextValue) -> TextValue {
    match spelled {
        Spelled::Spelling(spelling) => named(spelling),
        Spelled::Unspelled(token) => TextValue::NotRecorded(reason(&format!("{what} token {token} has no recorded spelling"))),
        Spelled::Unread(why) => TextValue::NotRecorded(reason(why)),
    }
}

fn kind_text(names: &Names, definitions: &Definitions, kind: u8, spelled: Spelled<'_>) -> TextValue {
    match kind {
        RULE => spelled_text(spelled, "Faction rule", |spelling| reject_scripted(names.text(spelling), &format!("Faction rule {spelling}"))),
        DOCTRINE => spelled_text(spelled, "Shared doctrine", |spelling| {
            let resolved = match definitions.doctrine_folder(spelling) {
                Ok(Some(info)) => match info.name_key {
                    Ok(Some(key)) => names.text(&key),
                    Ok(None) => names.text(spelling),
                    Err(why) => FactionRules::partial_spelling(spelling, &why),
                },
                Ok(None) => names.text(spelling),
                Err(why) if why == NOT_OPENED => names.text(spelling),
                Err(why) => FactionRules::partial_spelling(spelling, &why),
            };
            reject_scripted(resolved, &format!("Shared doctrine {spelling}"))
        }),
        _ => spelled_text(spelled, "Faction upgrade", |spelling| {
            let resolved = match definitions.faction_upgrade_name_key(spelling) {
                Ok(Some(key)) => names.text(&key),
                Ok(None) => FactionRules::partial_spelling(spelling, "This faction upgrade is not in the recording's game content"),
                Err(why) => FactionRules::partial_spelling(spelling, &why),
            };
            reject_scripted(resolved, &format!("Faction upgrade {spelling}"))
        }),
    }
}

fn programme_text(names: &Names, definitions: &Definitions, spelled: Spelled<'_>, country_tag: Option<&str>) -> TextValue {
    spelled_text(spelled, "Shared project", |spelling| {
        let resolved = match definitions.special_project(spelling, country_tag) {
            Ok(Some(info)) => names.text(&info.name_key),
            Ok(None) => FactionRules::partial_spelling(spelling, "This shared project is not in the recording's game content"),
            Err(why) => FactionRules::partial_spelling(spelling, &why),
        };
        reject_scripted(resolved, &format!("Shared project {spelling}"))
    })
}

fn not_recorded(why: &str) -> (TextValue, NameKey) {
    (TextValue::NotRecorded(reason(why)), NameKey::List(vec![NameKey::Code(STATUS), NameKey::Recorded(Arc::from(why))]))
}

const SUB_NONE: u8 = 0;
const SUB_PROGRAMME: u8 = 1;
const SUB_DOCTRINE: u8 = 2;
const SUB_MINIMUM: u8 = 3;
const SUB_MEMBER: u8 = 4;
const MEMBER_TAG: u8 = 0;
const MEMBER_UNREAD: u8 = 1;
const GROUP_UNRECORDED: &str = "Upgrade group not recorded";
const MEMBER_UNRECORDED: &str = "Member name not recorded";

fn sub_key(code: u8, parts: impl IntoIterator<Item = NameKey>) -> NameKey {
    NameKey::List(std::iter::once(NameKey::Code(code)).chain(parts).collect())
}

fn group_label(names: &Names, definitions: &Definitions, spelled: Spelled<'_>) -> LabelPart {
    let spelling = match spelled {
        Spelled::Spelling(spelling) => spelling,
        Spelled::Unspelled(_) => return LabelPart::Degraded(GROUP_UNRECORDED.to_owned(), reason("This faction upgrade group's name was not recorded")),
        Spelled::Unread(why) => return LabelPart::Degraded(GROUP_UNRECORDED.to_owned(), reason(why)),
    };
    let resolved = match definitions.faction_upgrade_group_name_key(spelling) {
        Ok(Some(key)) => reject_scripted(names.text(&key), &format!("Faction upgrade group {spelling}")),
        Ok(None) => FactionRules::partial_spelling(spelling, "This faction upgrade group is not in the recording's game content"),
        Err(why) => FactionRules::partial_spelling(spelling, &why),
    };
    match resolved {
        TextValue::Known(t) => LabelPart::Known(t.as_str().to_owned()),
        TextValue::Partial { text, reason, .. } => LabelPart::Degraded(text.as_str().to_owned(), reason),
        TextValue::Pending(why) => LabelPart::Pending(why),
        TextValue::NotRecorded(why) | TextValue::NotApplicable(why) => LabelPart::Degraded(GROUP_UNRECORDED.to_owned(), why),
    }
}

fn member_key(held: &Holders, slot: u32) -> NameKey {
    let unread = |why: &str| sub_key(MEMBER_UNREAD, [NameKey::Recorded(Arc::from(why))]);
    if let Some(why) = held.holding().refused() {
        return unread(why);
    }
    match held.country(slot) {
        Some(country) => match country.key.as_str().split_once('#') {
            Some((tag, _)) if !tag.is_empty() => sub_key(MEMBER_TAG, [NameKey::Recorded(Arc::from(tag))]),
            _ => match &country.cells[0] {
                Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why)) => unread(why.as_str()),
                _ => unread("No country name recorded"),
            },
        },
        None => unread("This country was not held at this hour"),
    }
}

fn member_label(key: &NameKey, name_of: impl FnOnce(&str) -> TextValue) -> Option<LabelPart> {
    Some(match key.list() {
        [NameKey::Code(MEMBER_UNREAD), NameKey::Recorded(why)] => LabelPart::Degraded(MEMBER_UNRECORDED.to_owned(), reason(why)),
        [NameKey::Code(MEMBER_TAG), NameKey::Recorded(tag)] => match name_of(tag) {
            TextValue::Known(t) => LabelPart::Known(t.as_str().to_owned()),
            TextValue::Partial { text, reason, .. } => LabelPart::Degraded(text.as_str().to_owned(), reason),
            TextValue::Pending(why) => LabelPart::Pending(why),
            TextValue::NotRecorded(why) | TextValue::NotApplicable(why) => LabelPart::Degraded(MEMBER_UNRECORDED.to_owned(), why),
        },
        _ => return None,
    })
}

const SHARED_PROGRAMME: &str = "Shared programme";
const SHARED_DOCTRINE: &str = "Shared doctrine";
const FACTION_MINIMUM: &str = "Faction minimum";
const BLANK_PART: &str = "This part of the subtitle is blank in the recording";

fn parts<const N: usize>(labels: [LabelPart; N]) -> Cell {
    Cell::List(
        labels
            .into_iter()
            .map(|label| match label {
                LabelPart::Known(said) => Text::new(said).map_or_else(|_| TextValue::NotRecorded(reason(BLANK_PART)), TextValue::Known),
                LabelPart::Degraded(said, why) => match Text::new(said) {
                    Ok(text) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
                    Err(_) => TextValue::NotRecorded(why),
                },
                LabelPart::Pending(why) => TextValue::Pending(why),
            })
            .collect(),
    )
}

fn subtitle_cell(names: &Names, definitions: &Definitions, name_of: impl FnOnce(&str) -> TextValue, key: &NameKey) -> Option<Cell> {
    Some(match key.list() {
        [NameKey::Code(SUB_NONE)] => Cell::Empty,
        [NameKey::Code(SUB_PROGRAMME)] => parts([LabelPart::Known(SHARED_PROGRAMME.to_owned())]),
        [NameKey::Code(SUB_DOCTRINE)] => parts([LabelPart::Known(SHARED_DOCTRINE.to_owned())]),
        [NameKey::Code(SUB_MINIMUM), group] => parts([LabelPart::Known(FACTION_MINIMUM.to_owned()), group_label(names, definitions, group.spelled()?)]),
        [NameKey::Code(SUB_MEMBER), member, group] => parts([member_label(member, name_of)?, group_label(names, definitions, group.spelled()?)]),
        _ => return None,
    })
}

pub fn named(facts: &Facts, row: &str, key: Option<&NameKey>, asked: i32) -> Option<Named> {
    let (names, definitions) = (&*facts.names, &*facts.definitions);
    let [name, subtitle] = key?.list() else { return None };
    let text = match name.list() {
        [NameKey::Code(STATUS | PROGRAMME), NameKey::Recorded(why)] => TextValue::NotRecorded(reason(why)),
        [NameKey::Code(kind @ (RULE | DOCTRINE | UPGRADE)), spelled] => kind_text(names, definitions, *kind, spelled.spelled()?),
        [NameKey::Code(PROGRAMME), spelled, tag] => programme_text(names, definitions, spelled.spelled()?, tag.text()),
        _ => return None,
    };
    let member_name = |tag: &str| {
        let slot = row.split_once("/member#").and_then(|(_, fields)| fields.split('#').nth(1)?.parse().ok());
        match slot {
            Some(slot) => facts.identities.at_slot(tag, slot, asked).name,
            None => facts.identities.at(tag, asked).name,
        }
    };
    let subtitle = subtitle_cell(names, definitions, member_name, subtitle)?;
    Some(Named::Cells(vec![Cell::Text(text), subtitle]))
}

impl FactionRules {
    pub fn new(facts: &Facts) -> Self {
        let fields = Fields {
            rule_token: fold::column(TableId::FactionRules, "token"),
            doctrine_token: fold::column(TableId::FactionDoctrine, "token"),
            program_ref: fold::column(TableId::FactionPrograms, "reference"),
            min_group: fold::column(TableId::FactionMinimumUpgrades, "group"),
            min_token: fold::column(TableId::FactionMinimumUpgrades, "token"),
            acc_groups: fold::column(TableId::FactionAccounts, "upgrade_groups"),
            acc_tokens: fold::column(TableId::FactionAccounts, "upgrade_tokens"),
            owner_faction: fold::column(TableId::FactionAccountOwners, "faction"),
            owner_slot: fold::column(TableId::FactionAccountOwners, "slot"),
            owner_member: fold::column(TableId::FactionAccountOwners, "member"),
            pp_owner: fold::column(TableId::ProjectPrograms, "owner"),
            pp_active: fold::column(TableId::ProjectPrograms, "active_project"),
            proj_def: fold::column(TableId::Projects, "definition_id"),
            proj_ref: fold::column(TableId::Projects, "program_reference"),
            canonical: fold::column(TableId::CountryLinks, "canonical_slot"),
        };
        Self {
            shown: Shown::new(columns(&FACTION_RULES)),
            fields,
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            lexicon: Lexicon::default(),
            tracked: Kept::new(),
            prev_rules: false,
            prev_doctrines: false,
            prev_programmes: false,
            prev_minimums: false,
            prev_members: false,
            refused: false,
            told: Scalars::default(),
            keyed: Keyed::default(),
            opening: true,
            used_tokens: HashSet::new(),
            used_projects: HashSet::new(),
            used_pp: HashSet::new(),
            used_links: HashSet::new(),
            used_accounts: HashMap::new(),
            used_ready: false,
        }
    }

    fn flags(&self) -> [bool; 6] {
        [self.prev_rules, self.prev_doctrines, self.prev_programmes, self.prev_minimums, self.prev_members, self.refused]
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            for flag in self.flags() {
                w.bool(flag);
            }
        })
    }

    fn reset(&mut self) {
        self.lexicon.forget();
        self.opening = false;
        self.prev_rules = false;
        self.prev_doctrines = false;
        self.prev_programmes = false;
        self.prev_minimums = false;
        self.prev_members = false;
        self.used_tokens.clear();
        self.used_projects.clear();
        self.used_pp.clear();
        self.used_links.clear();
        self.used_accounts.clear();
        self.used_ready = false;
    }

    fn partial_spelling(spelling: &str, why: &str) -> TextValue {
        match Text::new(spelling) {
            Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
            Err(_) => TextValue::NotRecorded(reason(why)),
        }
    }

    fn spelled_name(&mut self, tokens: &In<'_>, token: u32, kind: u8) -> (TextValue, NameKey) {
        self.used_tokens.insert(token);
        let found = self.lexicon.spelling(tokens, token);
        let spelled = Spelled::of(&found, token);
        (kind_text(&self.names, &self.definitions, kind, spelled), NameKey::List(vec![NameKey::Code(kind), spelled.key()]))
    }

    fn group_key(&mut self, tokens: &In<'_>, group: u32) -> NameKey {
        self.used_tokens.insert(group);
        let found = self.lexicon.spelling(tokens, group);
        Spelled::of(&found, group).key()
    }

    fn programme_name(&mut self, reference: u64, pp: &In<'_>, projects: &In<'_>, links: &In<'_>, tokens: &In<'_>, held: &Holders) -> Option<(Option<u32>, TextValue, NameKey)> {
        let unread = |why: &str| (TextValue::NotRecorded(reason(why)), NameKey::List(vec![NameKey::Code(PROGRAMME), NameKey::Recorded(Arc::from(why))]));
        if !pp.complete() {
            let (name, key) = unread(&pp.refusal());
            return Some((None, name, key));
        }
        let prog_id = (reference >> 32) as u32;
        self.used_pp.insert(u128::from(prog_id));
        let Some(pp_row) = pp.find(u128::from(prog_id)) else {
            let (name, key) = unread("Shared programme is not recorded");
            return Some((None, name, key));
        };
        let active = pp.number(self.fields.pp_active, pp_row).and_then(|v| u32::try_from(v).ok())?;
        let Some(owner) = pp.number(self.fields.pp_owner, pp_row).and_then(|v| u32::try_from(v).ok()) else {
            let (name, key) = unread("Shared programme owner is not recorded");
            return Some((None, name, key));
        };
        if !projects.complete() {
            let (name, key) = unread(&projects.refusal());
            return Some((None, name, key));
        }
        let proj_key = (u128::from(owner) << 32) | u128::from(active);
        self.used_projects.insert(proj_key);
        let Some(proj_row) = projects.find(proj_key) else {
            let (name, key) = unread("Shared programme's active project is not recorded");
            return Some((None, name, key));
        };
        if projects.number(self.fields.proj_ref, proj_row).map(|v| v as u64) != Some(reference) {
            let (name, key) = unread("Shared programme's active project reference does not match");
            return Some((None, name, key));
        }
        let Some(def_id) = projects.number(self.fields.proj_def, proj_row).and_then(|v| u32::try_from(v).ok()) else {
            let (name, key) = unread("This shared programme's project was not recorded");
            return Some((None, name, key));
        };
        self.used_tokens.insert(def_id);
        let found = self.lexicon.spelling(tokens, def_id);
        let spelled = Spelled::of(&found, def_id);
        let country_tag = if matches!(spelled, Spelled::Spelling(_)) && links.complete() && held.holding().refused().is_none() {
            self.used_links.insert(u128::from(owner));
            link(links, self.fields.canonical, owner)
                .and_then(|slot| held.country(slot))
                .and_then(|c| c.cells[3].text().and_then(TextValue::text).map(|t| t.as_str().to_owned()))
        } else {
            None
        };
        let named = programme_text(&self.names, &self.definitions, spelled, country_tag.as_deref());
        let tag = country_tag.map_or(NameKey::Code(0), |tag| NameKey::Recorded(Arc::from(tag)));
        Some((Some(def_id), named, NameKey::List(vec![NameKey::Code(PROGRAMME), spelled.key(), tag])))
    }

    fn since_for(&self, key: &TrackKey, val: &TrackVal, prev_complete: bool, fresh: bool, hour: i32) -> SinceState {
        match self.tracked.get(key) {
            Some((old, since)) if old == val => *since,
            _ if prev_complete => SinceState::Known(hour),
            _ if fresh && self.opening => SinceState::Opening(hour),
            _ => SinceState::UnrecordedStretch,
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for FactionRules {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.lexicon.forget();
        }
        let held = at.holders();
        let rules_in = at.input(RULES_AT);
        let doc_in = at.input(DOCTRINE_AT);
        let prog_in = at.input(PROGRAMS_AT);
        let min_in = at.input(MINIMUMS_AT);
        let acc_in = at.input(ACCOUNTS_AT);
        let owner_in = at.input(OWNERS_AT);
        let pp_in = at.input(PROJ_PROGRAMS_AT);
        let proj_in = at.input(PROJECTS_AT);
        let links_in = at.input(LINKS_AT);
        let tokens_in = at.input(LEXICON_AT);
        self.lexicon.hour(&tokens_in);

        let relevant = |table: &In<'_>, used: &HashSet<u128>| {
            table.whole || table.moved || (!table.quiet() && table.deleted().iter().copied().chain(table.touched()).any(|(_, key)| used.contains(&key)))
        };
        let tokens_dirty = tokens_in.whole
            || tokens_in.moved
            || (!tokens_in.quiet()
                && tokens_in.deleted().iter().copied().chain(tokens_in.touched()).any(|(_, key)| u32::try_from(key).is_ok_and(|tok| self.used_tokens.contains(&tok))));
        let acc_dirty = acc_in.whole
            || acc_in.moved
            || (!acc_in.quiet()
                && (acc_in.deleted().iter().any(|(_, key)| self.used_accounts.contains_key(key))
                    || acc_in.touched().into_iter().any(|(row, key)| {
                        let Some(prev) = self.used_accounts.get(&key) else { return false };
                        if matches!(prev, AccountUpgrades::DecodeErr) {
                            return true;
                        }
                        let curr = match (acc_in.u32s(self.fields.acc_groups, row), acc_in.u32s(self.fields.acc_tokens, row)) {
                            (Some(Ok(g)), Some(Ok(t))) => AccountUpgrades::Lists(g, t),
                            (Some(Err(_)), _) | (_, Some(Err(_))) => AccountUpgrades::DecodeErr,
                            _ => AccountUpgrades::Unrecorded,
                        };
                        prev != &curr
                    })));
        if !at.fresh
            && !self.refused
            && self.used_ready
            && rules_in.complete() == self.prev_rules
            && doc_in.complete() == self.prev_doctrines
            && (prog_in.complete() && pp_in.complete() && proj_in.complete()) == self.prev_programmes
            && min_in.complete() == self.prev_minimums
            && (owner_in.complete() && acc_in.complete()) == self.prev_members
            && [&rules_in, &doc_in, &prog_in, &min_in, &owner_in].iter().all(|t| t.quiet() && !t.moved)
            && !acc_dirty
            && !relevant(&pp_in, &self.used_pp)
            && !relevant(&proj_in, &self.used_projects)
            && !relevant(&links_in, &self.used_links)
            && !tokens_dirty
            && !held.whole()
            && !held.renamed()
            && held.changed().is_empty()
        {
            return;
        }

        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.used_tokens.clear();
        self.used_projects.clear();
        self.used_pp.clear();
        self.used_links.clear();
        self.used_accounts.clear();
        self.used_ready = true;

        let mut rows: BTreeMap<KeyId, (RowKey, Vec<Cell>, NameKey)> = BTreeMap::new();
        let mut next_tracked: BTreeMap<TrackKey, (TrackVal, SinceState)> = BTreeMap::new();

        let rules_ok = rules_in.complete();
        if rules_ok {
            for (row, entry) in rules_in.rows() {
                let (faction, ordinal) = ((entry >> 32) as u64, entry as u32);
                let Some(token) = rules_in.number(self.fields.rule_token, row).and_then(|v| u32::try_from(v).ok()) else { continue };
                let tk = TrackKey::Rule(faction, ordinal);
                let tv = TrackVal::Token(token);
                let since = self.since_for(&tk, &tv, self.prev_rules, at.fresh, at.hour);
                next_tracked.insert(tk, (tv, since));
                let fk = key(faction);
                let (name, name_key) = self.spelled_name(&tokens_in, token, RULE);
                rows.insert(
                    (1, faction, ordinal, 0, 0),
                    (RowKey::new(format!("{fk}/rule#{ordinal}")), vec![text(&fk), text(RULE_SECTION), Cell::Text(name), Cell::Empty, since.cell(), since.held_before()], NameKey::List(vec![name_key, sub_key(SUB_NONE, [])])),
                );
            }
        } else {
            let why = String::from("The faction's rules were not read at this hour");
            let (name, name_key) = not_recorded(&why);
            rows.insert(STATUS_RULES_ID, (RowKey::new(RULES_STATUS_KEY), vec![Cell::Empty, text(RULE_SECTION), Cell::Text(name), Cell::Empty, Cell::Empty, Cell::Empty], NameKey::List(vec![name_key, sub_key(SUB_NONE, [])])));
        }

        let mut upgrade_refusal: Option<String> = None;
        let mut note_unread = |table: &In<'_>| {
            if !table.complete() && upgrade_refusal.is_none() {
                upgrade_refusal = Some(String::from("The faction's upgrades were not read in full at this hour"));
            }
        };
        note_unread(&doc_in);
        note_unread(&prog_in);
        note_unread(&min_in);
        note_unread(&acc_in);
        note_unread(&owner_in);

        let prog_ok = prog_in.complete();
        let prog_full = prog_ok && pp_in.complete() && proj_in.complete();
        if prog_ok {
            for (row, entry) in prog_in.rows() {
                let (faction, ordinal) = ((entry >> 32) as u64, entry as u32);
                let Some(reference) = prog_in.number(self.fields.program_ref, row).map(|v| v as u64) else { continue };
                let Some((def_id, name, name_key)) = self.programme_name(reference, &pp_in, &proj_in, &links_in, &tokens_in, held) else { continue };
                let tk = TrackKey::Programme(faction, ordinal);
                let tv = TrackVal::Programme(def_id, reference);
                let since = self.since_for(&tk, &tv, self.prev_programmes, at.fresh, at.hour);
                next_tracked.insert(tk, (tv, since));
                let fk = key(faction);
                rows.insert(
                    (2, faction, ordinal, 0, 0),
                    (RowKey::new(format!("{fk}/programme#{ordinal}")), vec![text(&fk), text(UPGRADE_SECTION), Cell::Text(name), parts([LabelPart::Known(SHARED_PROGRAMME.to_owned())]), since.cell(), since.held_before()], NameKey::List(vec![name_key, sub_key(SUB_PROGRAMME, [])])),
                );
            }
        }

        let min_ok = min_in.complete();
        if min_ok {
            let mut listed = min_in.rows();
            listed.sort_unstable_by_key(|&(_, entry)| entry);
            for (row, entry) in listed {
                let (faction, _) = ((entry >> 32) as u64, entry as u32);
                let (Some(group), Some(token)) = (
                    min_in.number(self.fields.min_group, row).and_then(|v| u32::try_from(v).ok()),
                    min_in.number(self.fields.min_token, row).and_then(|v| u32::try_from(v).ok()),
                ) else {
                    continue;
                };
                let tk = TrackKey::Minimum(faction, group);
                if next_tracked.contains_key(&tk) {
                    continue;
                }
                let tv = TrackVal::Token(token);
                let since = self.since_for(&tk, &tv, self.prev_minimums, at.fresh, at.hour);
                next_tracked.insert(tk, (tv, since));
                let fk = key(faction);
                let (name, name_key) = self.spelled_name(&tokens_in, token, UPGRADE);
                let subtitle = sub_key(SUB_MINIMUM, [self.group_key(&tokens_in, group)]);
                let sub = subtitle_cell(&self.names, &self.definitions, |_| TextValue::Pending(reason(MEMBER_UNRECORDED)), &subtitle).unwrap_or(Cell::Empty);
                rows.insert(
                    (3, faction, group, 0, 0),
                    (RowKey::new(format!("{fk}/minimum#{group}")), vec![text(&fk), text(UPGRADE_SECTION), Cell::Text(name), sub, since.cell(), since.held_before()], NameKey::List(vec![name_key, subtitle])),
                );
            }
        }

        let members_ok = owner_in.complete() && acc_in.complete();
        if members_ok {
            for (row, account_key) in owner_in.rows() {
                let account = account_key as u32;
                let Some(faction) = owner_in.number(self.fields.owner_faction, row).map(|v| v as u64).filter(|&f| f != 0) else { continue };
                if owner_in.number(self.fields.owner_member, row) != Some(1) {
                    continue;
                }
                let Some(slot) = owner_in.number(self.fields.owner_slot, row).and_then(|v| u32::try_from(v).ok()) else { continue };
                let acc_key = u128::from(account) << 64;
                let Some(acc_row) = acc_in.find(acc_key) else {
                    self.used_accounts.insert(acc_key, AccountUpgrades::Absent);
                    continue;
                };
                let (groups, tokens) = match (acc_in.u32s(self.fields.acc_groups, acc_row), acc_in.u32s(self.fields.acc_tokens, acc_row)) {
                    (Some(Ok(groups)), Some(Ok(tokens))) => {
                        self.used_accounts.insert(acc_key, AccountUpgrades::Lists(groups.clone(), tokens.clone()));
                        (groups, tokens)
                    }
                    (Some(Err(_)), _) | (_, Some(Err(_))) => {
                        self.used_accounts.insert(acc_key, AccountUpgrades::DecodeErr);
                        if upgrade_refusal.is_none() {
                            upgrade_refusal = Some("The faction members' upgrades could not be read from the recording".to_owned());
                        }
                        continue;
                    }
                    _ => {
                        self.used_accounts.insert(acc_key, AccountUpgrades::Unrecorded);
                        continue;
                    }
                };
                let member = member_key(held, slot);
                let member_name = || held.country(slot).and_then(|country| country.cells[0].text().cloned()).unwrap_or_else(|| TextValue::NotRecorded(reason("No country name recorded")));
                let fk = key(faction);
                for (group, token) in groups.into_iter().zip(tokens) {
                    let tk = TrackKey::Member(faction, account, slot, group);
                    let tv = TrackVal::Token(token);
                    let since = self.since_for(&tk, &tv, self.prev_members, at.fresh, at.hour);
                    next_tracked.insert(tk, (tv, since));
                    let (name, name_key) = self.spelled_name(&tokens_in, token, UPGRADE);
                    let subtitle = sub_key(SUB_MEMBER, [member.clone(), self.group_key(&tokens_in, group)]);
                    let sub = subtitle_cell(&self.names, &self.definitions, |_| member_name(), &subtitle).unwrap_or(Cell::Empty);
                    rows.insert(
                        (4, faction, account, slot, group),
                        (RowKey::new(format!("{fk}/member#{account}#{slot}#{group}")), vec![text(&fk), text(UPGRADE_SECTION), Cell::Text(name), sub, since.cell(), since.held_before()], NameKey::List(vec![name_key, subtitle])),
                    );
                }
            }
        }

        let doc_ok = doc_in.complete();
        if doc_ok {
            for (row, entry) in doc_in.rows() {
                let (faction, ordinal) = ((entry >> 32) as u64, entry as u32);
                let Some(token) = doc_in.number(self.fields.doctrine_token, row).and_then(|v| u32::try_from(v).ok()) else { continue };
                let tk = TrackKey::Doctrine(faction, ordinal);
                let tv = TrackVal::Token(token);
                let since = self.since_for(&tk, &tv, self.prev_doctrines, at.fresh, at.hour);
                next_tracked.insert(tk, (tv, since));
                let fk = key(faction);
                let (name, name_key) = self.spelled_name(&tokens_in, token, DOCTRINE);
                rows.insert(
                    (5, faction, ordinal, 0, 0),
                    (RowKey::new(format!("{fk}/doctrine#{ordinal}")), vec![text(&fk), text(UPGRADE_SECTION), Cell::Text(name), parts([LabelPart::Known(SHARED_DOCTRINE.to_owned())]), since.cell(), since.held_before()], NameKey::List(vec![name_key, sub_key(SUB_DOCTRINE, [])])),
                );
            }
        }

        if let Some(why) = upgrade_refusal {
            let (name, name_key) = not_recorded(&why);
            rows.insert(STATUS_UPGRADES_ID, (RowKey::new(UPGRADES_STATUS_KEY), vec![Cell::Empty, text(UPGRADE_SECTION), Cell::Text(name), Cell::Empty, Cell::Empty, Cell::Empty], NameKey::List(vec![name_key, sub_key(SUB_NONE, [])])));
        }

        self.tracked.retain(|key, _| next_tracked.contains_key(key));
        for (key, value) in next_tracked {
            if self.tracked.get(&key) != Some(&value) {
                self.tracked.insert(key, value);
            }
        }
        self.prev_rules = rules_ok;
        self.prev_doctrines = doc_ok;
        self.prev_programmes = prog_full;
        self.prev_minimums = min_ok;
        self.prev_members = members_ok;
        self.opening = false;

        let gone: Vec<KeyId> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        let present: HashSet<&str> = rows.values().map(|(key, ..)| key.as_str()).collect();
        self.keyed.retain(|row| present.contains(row));
        drop(present);
        for (id, (key, cells, name_key)) in rows {
            self.keyed.set(&key, name_key);
            self.shown.set(id, key, cells);
        }
    }

    fn gap(&mut self, why: &str) {
        self.reset();
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.tracked.settle();
        self.keyed.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.tracked.settle();
        self.keyed.settle();
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.tracked.settle();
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
        out(handover::key(FIELDS_PART, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.tracked.export(TRACKED_PART, out, put_tracked) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, FIELDS_PART, TRACKED_PART, handover::KEYS])?;
        let [rules, doctrines, programmes, minimums, members, refused] =
            one_record(records, FIELDS_PART, "faction rules' fields", |r| Ok([r.bool()?, r.bool()?, r.bool()?, r.bool()?, r.bool()?, r.bool()?]))?;
        (self.prev_rules, self.prev_doctrines, self.prev_programmes, self.prev_minimums, self.prev_members, self.refused) = (rules, doctrines, programmes, minimums, members, refused);
        self.used_tokens.clear();
        self.used_projects.clear();
        self.used_pp.clear();
        self.used_links.clear();
        self.used_accounts.clear();
        self.used_ready = false;
        self.opening = false;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.tracked.import(TRACKED_PART, records, tracked_of)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(FIELDS_PART, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let tracked = self.tracked.changed(TRACKED_PART, out, put_tracked);
        let keyed = self.keyed.changed(out);
        scalars && shown && tracked && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
