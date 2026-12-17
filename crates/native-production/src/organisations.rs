use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use engine_reference_values::fixed_tokens::FixedToken;
use dataset::definitions::Definitions;
use dataset::keyed::NameKey;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holder, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, label, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Scope, Scripted, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey, Table};
use widget_data::{Art, Fixed, Format, Text, TextValue, Value};

const FIXED5: i64 = 100_000;
const HOURS_A_DAY: i32 = 24;

pub const SIZE: ColumnSpec = ColumnSpec::new("size", CellKind::Value, "The industrial organisation's current size level (IndustrialOrganisationDetails.state.size)").label("Size");
pub const FUNDS: ColumnSpec = ColumnSpec::new("funds", CellKind::Value, "The industrial organisation's funds, truncated to whole units from hundred-thousandths (IndustrialOrganisationDetails.state.funds_raw)").label("Funds");
pub const TRAITS: ColumnSpec = ColumnSpec::new("traits", CellKind::Value, "Count of unlocked traits (IndustrialOrganisationDetails.unlocked)").label("Traits");
pub const POLICY: ColumnSpec = ColumnSpec::new("policy", CellKind::Text, "The selected policy's localised name from LexicalTokens and recorded localisation, or None when no policy is selected").label("Policy");
pub const POINTS: ColumnSpec = ColumnSpec::new("points", CellKind::Value, "Unspent trait points (IndustrialOrganisationDetails.state.points)").label("Unspent Points");
pub const COOLDOWN: ColumnSpec = ColumnSpec::new("cooldown", CellKind::Value, "Whole days remaining before the policy may change again (IndustrialOrganisationDetails.state.cooldown_hour)").label("Cooldown").unit("Days");

const COLUMNS: [ColumnSpec; 8] = [NAME, ART, SIZE, FUNDS, TRAITS, POLICY, POINTS, COOLDOWN];

pub static ORGANISATIONS: Descriptor = Descriptor {
    name: "production.organisations",
    version: 3,
    title: "Industrial organisations",
    shape: Shape::Table,
    key: "Owner tag, holder slot and organisation id (TAG#slot/id); one row for every industrial organisation held by a country at the hour",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming the table, while who holds each tag, CountryLinks or IndustrialOrganisations is not complete. An organisation whose country has no recorded link or held tag is left out and counted in the population refusal. When IndustrialOrganisationDetails is incomplete or lacks an organisation's row, its size, funds, traits, policy, unspent points and cooldown are not recorded with that reason. Organisation and policy names come from LexicalTokens and the recording's localisation; icons come from the recorded sprite catalogue",
};

const ORG_FIELDS: [&str; 5] = ["country", "owner", "token", "name", "icon"];
const DETAIL_FIELDS: [&str; 6] = ["state.size", "state.funds_raw", "state.points", "state.policy", "state.cooldown_hour", "unlocked"];

const LINKS: usize = HOLDER_TABLES.len();
const LEXICAL: usize = LINKS + 1;
const ORGS: usize = LINKS + 2;
const DETAILS: usize = LINKS + 3;

const INPUTS: [Input; 6] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    Input { table: TableId::IndustrialOrganisations, columns: &ORG_FIELDS, keyed: false },
    Input { table: TableId::IndustrialOrganisationDetails, columns: &DETAIL_FIELDS, keyed: true },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &ORGANISATIONS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(Organisations::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), Arc::clone(&facts.scripted)), facts, DATASET.inputs),
};

const DETAILS_ABSENT: &str = "The organisation's size, funds and policy are not recorded at this hour";
const NO_COOLDOWN: &str = "No policy cooldown";
const POLICY_TOKEN_MISSING: &str = "The selected policy's name was not recorded";
const ORG_UNPLACED: &str = "Some industrial organisations could not be placed on a country at this hour";
const OWNER_MISSING: &str = "The organisation's owner is not recorded at this hour";
const ORG_KEY_MISSING: &str = "This organisation's name was not recorded";
const ORG_NOT_FOUND: &str = "The organisation is not recorded at this hour";
const BLANK_TEXT: &str = "This text is blank in the recording";
const TOO_LARGE: &str = "The figure is too large to show";

pub(crate) fn stirred(input: &In<'_>) -> bool {
    input.whole || input.moved || !input.quiet()
}

pub(crate) fn known_text(value: &str) -> TextValue {
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason(BLANK_TEXT)), TextValue::Known)
}

pub(crate) fn linked_slot(links: &In<'_>, col: usize, raw: u32) -> Option<u32> {
    if !links.complete() {
        return None;
    }
    links.find(u128::from(raw)).and_then(|slot| links.number(col, slot)).and_then(|s| u32::try_from(s).ok())
}

pub(crate) fn holder_tag<'a>(holders: &'a Holders, slot: u32) -> Option<&'a str> {
    match holders.holding().holder(slot) {
        Some(Holder::One { tag, .. }) => Some(tag),
        _ => None,
    }
}

pub(crate) fn spell_token(lexical: &In<'_>, col: usize, token: u32) -> Result<Option<String>, String> {
    if !lexical.complete() {
        return Err(lexical.refusal().to_string());
    }
    let Some(slot) = lexical.find(u128::from(token)) else {
        return Ok(None);
    };
    let Some(bytes) = lexical.text(col, slot).filter(|b| !b.is_empty()) else {
        return Ok(None);
    };
    std::str::from_utf8(bytes).map(|s| Some(s.to_owned())).map_err(|_| "This name could not be read from the recording".to_owned())
}

pub(crate) fn localise_for(names: &Names, held: (&Scripted, i32), owner: Option<&str>, key: &str) -> (TextValue, bool) {
    let (scripted, hour) = held;
    let Some(tag) = owner else { return (names.text(key), false) };
    let own = format!("{tag}_{key}");
    if names.holds(&own) || names.is_scripted(&own) {
        return (names.text_in(&own, scripted, Scope::Tag(tag), hour), names.is_scripted(&own));
    }
    (names.text_in(key, scripted, Scope::Tag(tag), hour), names.is_scripted(key))
}

pub(crate) struct OrgColumns {
    pub owner: usize,
    pub token: usize,
    pub name: usize,
    pub icon: usize,
}

impl OrgColumns {
    pub(crate) fn new() -> Self {
        Self {
            owner: fold::column(TableId::IndustrialOrganisations, "owner"),
            token: fold::column(TableId::IndustrialOrganisations, "token"),
            name: fold::column(TableId::IndustrialOrganisations, "name"),
            icon: fold::column(TableId::IndustrialOrganisations, "icon"),
        }
    }
}

pub(crate) struct OrgIdentity {
    pub name: TextValue,
    pub art: Option<Art>,
    pub key: NameKey,
    pub scripted: bool,
}

const ORG_ART: u8 = 0;
const NO_ORG: u8 = 1;
const ORG_NAMED: u8 = 2;
const ORG_UNREAD: u8 = 3;
const NAME_KEYED: u8 = 0;
const NAME_UNREAD: u8 = 1;

type NameSource<'a> = Result<(&'a str, Option<&'a str>), String>;

fn recorded(text: &str) -> NameKey {
    NameKey::Recorded(Arc::from(text))
}

fn org_key(name: &NameSource<'_>, explicit: Option<&str>, candidates: &[String]) -> NameKey {
    let name = match name {
        Ok((key, owner)) => NameKey::List(vec![NameKey::Code(NAME_KEYED), recorded(key), NameKey::List(owner.map(recorded).into_iter().collect())]),
        Err(why) => NameKey::List(vec![NameKey::Code(NAME_UNREAD), recorded(why)]),
    };
    NameKey::List(vec![NameKey::Code(ORG_NAMED), name, NameKey::List(explicit.map(recorded).into_iter().collect()), NameKey::List(candidates.iter().map(|c| recorded(c)).collect())])
}

fn unread_org_key(why: &str) -> NameKey {
    NameKey::List(vec![NameKey::Code(ORG_UNREAD), recorded(why)])
}

pub(crate) fn no_org_key() -> NameKey {
    NameKey::Code(NO_ORG)
}

pub(crate) struct OrgOfKey {
    pub name: Option<TextValue>,
    pub art: Option<Art>,
    pub scripted: bool,
}

fn single(list: &[NameKey]) -> Option<Option<&str>> {
    match list {
        [] => Some(None),
        [one] => one.text().map(Some),
        _ => None,
    }
}

pub(crate) fn warm_org_name(names: &Names, held: (&Scripted, i32), key: &NameKey) {
    if let [NameKey::Code(ORG_NAMED), name, _, _] = key.list()
        && let [NameKey::Code(NAME_KEYED), key, NameKey::List(owner)] = name.list()
        && let (Some(Some(tag)), Some(key_str)) = (single(owner), key.text())
    {
        let own = format!("{tag}_{key_str}");
        if names.is_scripted(&own) {
            let _ = names.text_in(&own, held.0, Scope::Tag(tag), held.1);
        } else if names.is_scripted(key_str) && !names.get(&own).is_ok_and(|text| text.is_some()) {
            let _ = names.text_in(key_str, held.0, Scope::Tag(tag), held.1);
        }
    }
}

pub(crate) fn org_of_key(names: &Names, definitions: &Definitions, held: (&Scripted, i32), key: &NameKey) -> Option<OrgOfKey> {
    if *key == NameKey::Code(NO_ORG) {
        return Some(OrgOfKey { name: None, art: None, scripted: false });
    }
    let candidates_of = |candidates: &[NameKey]| candidates.iter().map(|c| c.text().map(str::to_owned)).collect::<Option<Vec<String>>>();
    match key.list() {
        [NameKey::Code(ORG_ART), short, NameKey::List(explicit), NameKey::List(candidates)] => Some(OrgOfKey { name: None, art: org_art(definitions, short.text()?, single(explicit)?, &candidates_of(candidates)?), scripted: false }),
        [NameKey::Code(ORG_UNREAD), why] => Some(OrgOfKey { name: Some(TextValue::NotRecorded(reason(why.text()?))), art: None, scripted: false }),
        [NameKey::Code(ORG_NAMED), name, NameKey::List(explicit), NameKey::List(candidates)] => {
            let (name, scripted) = match name.list() {
                [NameKey::Code(NAME_KEYED), key, NameKey::List(owner)] => localise_for(names, held, single(owner)?, key.text()?),
                [NameKey::Code(NAME_UNREAD), why] => (TextValue::NotRecorded(reason(why.text()?)), false),
                _ => return None,
            };
            let art = org_art(definitions, name.text().map_or("MIO", |t| t.as_str()), single(explicit)?, &candidates_of(candidates)?);
            Some(OrgOfKey { name: Some(name), art, scripted })
        }
        _ => None,
    }
}

fn org_art(definitions: &Definitions, short: &str, explicit: Option<&str>, candidates: &[String]) -> Option<Art> {
    let mut art = None;
    let mut definitions_err = false;
    for candidate in candidates {
        match definitions.sprite_declared(candidate) {
            Ok(true) => {
                art = Some(dataset::art::sprite(candidate, short));
                break;
            }
            Ok(false) => {}
            Err(_) => {
                definitions_err = true;
                break;
            }
        }
    }
    if art.is_none()
        && definitions_err
        && let Some(explicit) = explicit
    {
        art = Some(dataset::art::sprite(explicit, short));
    }
    match art {
        Some(art) => Some(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, art)),
        None => (!definitions_err).then(|| dataset::art::sprite(dataset::art::IDEA_UNKNOWN, short)),
    }
}

pub(crate) fn organisation_identity(
    names: &Names,
    definitions: &Definitions,
    held: (&Scripted, i32),
    holders: &Holders,
    links: &In<'_>,
    link_col: usize,
    lexical: &In<'_>,
    literal_col: usize,
    orgs: &In<'_>,
    cols: &OrgColumns,
    slot: u32,
) -> OrgIdentity {
    let owner_raw = orgs.number(cols.owner, slot).unwrap_or(0) as u32;
    let owner_tag = if (owner_raw as i32) > 0 {
        linked_slot(links, link_col, owner_raw).and_then(|s| holder_tag(holders, s))
    } else {
        None
    };
    let owner_unknown = (owner_raw as i32) > 0 && owner_tag.is_none();
    let token_id = orgs.number(cols.token, slot).unwrap_or(0) as u32;
    let token = spell_token(lexical, literal_col, token_id);
    let raw_name = orgs.text(cols.name, slot).unwrap_or_default();
    let source: NameSource<'_> = if owner_unknown {
        Err(OWNER_MISSING.to_owned())
    } else if !raw_name.is_empty() {
        std::str::from_utf8(raw_name).map(|key| (key, owner_tag)).map_err(|_| "This organisation's name could not be read from the recording".to_owned())
    } else {
        match &token {
            Ok(Some(key)) => Ok((key.as_str(), owner_tag)),
            Ok(None) => Err(ORG_KEY_MISSING.to_owned()),
            Err(why) => Err(why.clone()),
        }
    };
    let (name, scripted) = match &source {
        Ok((key, owner)) => localise_for(names, held, *owner, key),
        Err(why) => (TextValue::NotRecorded(reason(why)), false),
    };
    let short = name.text().map_or("MIO", |t| t.as_str()).to_owned();
    let icon_name = orgs.text(cols.icon, slot).and_then(|b| std::str::from_utf8(b).ok()).filter(|s| !s.is_empty());
    let mut candidates: Vec<String> = Vec::new();
    if let Some(explicit) = icon_name {
        candidates.push(explicit.to_owned());
    }
    if !owner_unknown
        && let Ok(Some(spelled)) = &token
    {
        if let Some(tag) = owner_tag {
            candidates.push(format!("GFX_{tag}_{spelled}"));
        }
        candidates.push(format!("GFX_{spelled}"));
    }
    let art = org_art(definitions, &short, icon_name, &candidates);
    OrgIdentity { name, art, key: org_key(&source, icon_name, &candidates), scripted }
}

pub(crate) fn lookup_organisation(
    names: &Names,
    definitions: &Definitions,
    held: (&Scripted, i32),
    holders: &Holders,
    links: &In<'_>,
    link_col: usize,
    lexical: &In<'_>,
    literal_col: usize,
    orgs: &In<'_>,
    cols: &OrgColumns,
    id: u64,
) -> OrgIdentity {
    if !orgs.complete() {
        let why = orgs.refusal();
        return OrgIdentity { name: TextValue::NotRecorded(reason(&why)), art: None, key: unread_org_key(&why), scripted: false };
    }
    let Some(slot) = orgs.find(u128::from(id)) else {
        return OrgIdentity { name: TextValue::NotRecorded(reason(ORG_NOT_FOUND)), art: None, key: unread_org_key(ORG_NOT_FOUND), scripted: false };
    };
    organisation_identity(names, definitions, held, holders, links, link_col, lexical, literal_col, orgs, cols, slot)
}

pub(crate) fn id_after_slot(key: &str) -> Option<u64> {
    key.split_once('/').and_then(|(_, id)| id.parse().ok())
}

pub(crate) fn filter_country_rows(state: &State, tag: &str) -> Result<State, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    fn owner_of(key: &str) -> &str {
        key.split_once('/').map_or(key, |(owner, _)| owner)
    }
    fn tag_of(owner: &str) -> &str {
        owner.split_once('#').map_or(owner, |(t, _)| t)
    }
    let rows: Vec<usize> = (0..t.len()).filter(|&i| tag_of(owner_of(t.rows()[i].key.as_str())) == tag).collect();
    let mut owners: Vec<&str> = rows.iter().map(|&i| owner_of(t.rows()[i].key.as_str())).collect();
    owners.sort_unstable();
    owners.dedup();
    if owners.len() > 1 {
        return Err(views::common::shared_tag());
    }
    let mut kept = Table::new(t.columns().to_vec());
    for i in rows {
        let row = &t.rows()[i];
        kept.push(row.key.clone(), row.cells.clone()).map_err(|e| format!("{e:?}")).map_err(views::not_recorded)?;
    }
    Ok(State { table: kept, missing: None, population: state.population.clone() })
}

fn table_columns() -> Vec<Column> {
    COLUMNS
        .iter()
        .map(|spec| {
            let col = Column::new(spec.key, spec.label);
            match spec.kind {
                CellKind::Value => col.format(Format::Integer),
                _ => col,
            }
        })
        .collect()
}

struct DetailColumns {
    size: usize,
    funds: usize,
    points: usize,
    policy: usize,
    cooldown: usize,
    unlocked: usize,
}

impl DetailColumns {
    fn new() -> Self {
        let c = fold::column;
        Self {
            size: c(TableId::IndustrialOrganisationDetails, "state.size"),
            funds: c(TableId::IndustrialOrganisationDetails, "state.funds_raw"),
            points: c(TableId::IndustrialOrganisationDetails, "state.points"),
            policy: c(TableId::IndustrialOrganisationDetails, "state.policy"),
            cooldown: c(TableId::IndustrialOrganisationDetails, "state.cooldown_hour"),
            unlocked: c(TableId::IndustrialOrganisationDetails, "unlocked"),
        }
    }
}

pub struct Organisations {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    scripted: Arc<Scripted>,
    hour: i32,
    link_col: usize,
    literal_col: usize,
    country_col: usize,
    org_cols: OrgColumns,
    detail_cols: DetailColumns,
    shown: Shown<(u32, u64)>,
    refused: bool,
    has_cooldown: bool,
    has_scripted: bool,
    last_day: Option<i32>,
    last_hour: Option<i32>,
}

impl Organisations {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>, scripted: Arc<Scripted>) -> Self {
        Self {
            names,
            definitions,
            scripted,
            hour: 0,
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            literal_col: fold::column(TableId::LexicalTokens, "literal"),
            country_col: fold::column(TableId::IndustrialOrganisations, "country"),
            org_cols: OrgColumns::new(),
            detail_cols: DetailColumns::new(),
            shown: Shown::new(table_columns()),
            refused: true,
            has_cooldown: false,
            has_scripted: false,
            last_day: None,
            last_hour: None,
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
        self.has_cooldown = false;
        self.has_scripted = false;
        self.last_day = None;
        self.last_hour = None;
    }

    fn rebuild(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let (links, lexical, orgs, details) = (at.input(LINKS), at.input(LEXICAL), at.input(ORGS), at.input(DETAILS));
        let details_refusal = (!details.complete()).then(|| details.refused("Organisation sizes, funds and policies are"));
        let mut by_key: BTreeMap<(u32, u64), (RowKey, Vec<Cell>)> = BTreeMap::new();
        let mut unplaced: BTreeSet<u64> = BTreeSet::new();
        let mut has_cooldown = false;
        let mut has_scripted = false;
        let today = at.hour.div_euclid(HOURS_A_DAY);
        for (slot_row, key) in orgs.rows() {
            let org_id = key as u64;
            let raw_country = orgs.number(self.country_col, slot_row).unwrap_or(0) as u32;
            let Some(country_slot) = linked_slot(&links, self.link_col, raw_country) else {
                unplaced.insert(org_id);
                continue;
            };
            let Some(country) = holders.country(country_slot) else {
                unplaced.insert(org_id);
                continue;
            };
            let identity = organisation_identity(
                &self.names,
                &self.definitions,
                (&self.scripted, self.hour),
                holders,
                &links,
                self.link_col,
                &lexical,
                self.literal_col,
                &orgs,
                &self.org_cols,
                slot_row,
            );
            has_scripted |= identity.scripted;
            let (size, funds, traits, policy, points, cooldown) = if let Some(why) = details_refusal.as_deref() {
                let missing = || Cell::Value(Value::NotRecorded(reason(why)));
                (missing(), missing(), missing(), Cell::Text(TextValue::NotRecorded(reason(why))), missing(), missing())
            } else if let Some(detail_slot) = details.find(key) {
                let d = &self.detail_cols;
                let size = details
                    .number(d.size, detail_slot)
                    .map_or_else(|| Value::NotRecorded(reason(DETAILS_ABSENT)), |v| Value::known(Fixed::from(v)));
                let funds = details
                    .number(d.funds, detail_slot)
                    .map_or_else(|| Value::NotRecorded(reason(DETAILS_ABSENT)), |v| Value::known(Fixed::from(v / FIXED5)));
                let traits = match details.u32s(d.unlocked, detail_slot) {
                    Some(Ok(list)) => Fixed::new(i128::try_from(list.len()).unwrap_or(i128::MAX), 0)
                        .map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
                    Some(Err(_)) => Value::NotRecorded(reason("Unlocked traits could not be read from the recording")),
                    None => Value::NotRecorded(reason(DETAILS_ABSENT)),
                };
                let unselected = FixedToken::Unselected;
                let proven = spell_token(&lexical, self.literal_col, unselected.id())
                    .map(|spelled| spelled.is_some_and(|spelled| unselected.spells(spelled.as_bytes())));
                let policy = match (details.number(d.policy, detail_slot).map(|p| p as u32), proven) {
                    (None, _) => TextValue::NotRecorded(reason(DETAILS_ABSENT)),
                    (Some(_), Err(why)) => TextValue::NotRecorded(reason(&why)),
                    (Some(_), Ok(false)) => TextValue::NotRecorded(reason(unselected.mismatch())),
                    (Some(p), Ok(true)) if p == unselected.id() => known_text("None"),
                    (Some(p), Ok(true)) => match spell_token(&lexical, self.literal_col, p) {
                        Ok(Some(spelled)) => self.names.text(&spelled),
                        Ok(None) => TextValue::NotRecorded(reason(POLICY_TOKEN_MISSING)),
                        Err(why) => TextValue::NotRecorded(reason(&why)),
                    },
                };
                let points = details
                    .number(d.points, detail_slot)
                    .map_or_else(|| Value::NotRecorded(reason(DETAILS_ABSENT)), |v| Value::known(Fixed::from(v)));
                let cooldown = match details.number(d.cooldown, detail_slot).and_then(|h| i32::try_from(h).ok()) {
                    Some(until) => {
                        has_cooldown = true;
                        let days = until.div_euclid(HOURS_A_DAY) - today;
                        if days > 0 {
                            Value::known(Fixed::from(i64::from(days)))
                        } else {
                            Value::NotApplicable(label(NO_COOLDOWN))
                        }
                    }
                    None => Value::NotApplicable(label(NO_COOLDOWN)),
                };
                (Cell::Value(size), Cell::Value(funds), Cell::Value(traits), Cell::Text(policy), Cell::Value(points), Cell::Value(cooldown))
            } else {
                let missing = || Cell::Value(Value::NotRecorded(reason(DETAILS_ABSENT)));
                (missing(), missing(), missing(), Cell::Text(TextValue::NotRecorded(reason(DETAILS_ABSENT))), missing(), missing())
            };
            let row_key = RowKey::new(format!("{}/{org_id}", country.key.as_str()));
            let cells = vec![Cell::Text(identity.name), identity.art.map_or(Cell::Empty, Cell::Art), size, funds, traits, policy, points, cooldown];
            by_key.insert((country_slot, org_id), (row_key, cells));
        }
        self.shown.clear();
        for (id, (row_key, cells)) in by_key {
            self.shown.set(id, row_key, cells);
        }
        let unplaced = u32::try_from(unplaced.len()).unwrap_or(u32::MAX);
        let refused = (unplaced > 0).then(|| reason(&holders.holding().unresolved().unwrap_or_else(|| ORG_UNPLACED.to_owned())));
        self.shown.populate(Population { unplaced, refused, ..Population::default() });
        self.has_cooldown = has_cooldown;
        self.has_scripted = has_scripted;
        self.last_day = Some(today);
        self.last_hour = Some(at.hour);
    }
}

impl Fold for Organisations {
    fn hour(&mut self, at: &Hour<'_>) {
        self.hour = at.hour;
        let holders = at.holders();
        let held = holders.whole() || holders.renamed() || !holders.changed().is_empty();
        if let Some(why) = holders.holding().refused() {
            let why = why.to_owned();
            return self.refuse(&why);
        }
        for input in [LINKS, ORGS] {
            let read = at.input(input);
            if !read.complete() {
                let why = read.refusal();
                return self.refuse(&why);
            }
        }
        let today = at.hour.div_euclid(HOURS_A_DAY);
        let day_rolled = self.has_cooldown && self.last_day != Some(today);
        let scripted_step = self.has_scripted && self.last_hour != Some(at.hour);
        let moved = [LINKS, LEXICAL, ORGS, DETAILS].iter().any(|&i| stirred(&at.input(i)));
        if !(self.refused || at.fresh || held || moved || day_rolled || scripted_step) {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.rebuild(at);
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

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

    fn retained_bytes(&self) -> usize {
        self.shown.memory_bytes()
    }

    fn pure_snapshot(&self) -> bool {
        !self.has_scripted && !self.has_cooldown
    }
}

#[cfg(test)]
mod withheld_tests {
    #[test]
    fn a_withheld_owner_specific_organisation_name_is_never_passed_over() {
        let names = dataset::testing::withholding_names(&[("org_token", "Generic Works")], &[("GER_org_token", "the text GER_org_token is withheld: mod Utility defines it")]);
        let (shown, _) = super::localise_for(&names, (&dataset::Scripted::default(), 0), Some("GER"), "org_token");
        assert!(matches!(shown, widget_data::TextValue::NotRecorded(_)), "{shown:?}");
    }
}
