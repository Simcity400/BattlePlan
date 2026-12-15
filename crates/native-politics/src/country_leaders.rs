use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::reason;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{Recorded, TableId};
use widget_data::TextValue;
use widget_data::missing::Missing;
use widget_data::model::{Cell, Column, RowKey};

pub const LEADER: &str = "leader";
pub const IDEOLOGY: &str = "ideology";
pub const PARTY: &str = "party";

pub const NO_RULING: &str = "The country's parties mark no single party ruling at this hour";
pub const NO_LEADER: &str = "The ruling party lists no country leader at this hour";
pub const NO_CHARACTER: &str = "The country leader's character was not recorded";
pub const NO_LEADER_IDEOLOGY: &str = "The country leader's ideology was not recorded at this hour";
pub const LEADER_HOLDS_NONE: &str = "The country leader holds no ideology of its own";
pub const IDEOLOGY_UNSPELLED: &str = "The country leader's ideology was not recorded by name";
pub const NO_ORIGINAL: &str = "The country's original tag, which names its party, was not recorded";

pub static COUNTRY_LEADERS: Descriptor = Descriptor {
    name: "politics.country-leaders",
    version: 1,
    title: "Country leaders",
    shape: Shape::Table,
    key: "The holder's TAG#slot; one row for every held country",
    columns: &[
        ColumnSpec::new(LEADER, CellKind::Text, "The country leader: the first leader the ruling party lists, as the game takes it, named by the character's recorded name, else its name in the recording's own content and localisation").label("Leader"),
        ColumnSpec::new(IDEOLOGY, CellKind::Text, "The country leader's own ideology (CountryLeaderRoles.current_ideology), named through the recording's localisation").label("Leader Ideology"),
        ColumnSpec::new(PARTY, CellKind::Text, "The ruling party's name as the game makes it: its own name where the game holds one, else TAG_ideology_party, then the same with the country's original tag, then the ideology's name, in the recording's localisation").label("Ruling Party"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or PoliticalParties is not complete; a country whose parties mark no single party ruling has every cell not recorded; while PartyLeaders, Characters, CountryLeaderRoles, LexicalTokens or CountryAppearance is not complete, the cells that need it are not recorded with the reason",
};

const PARTY_FIELDS: [&str; 4] = ["is_ruling", "token", "name_default", "name"];
const LEADER_FIELDS: [&str; 2] = ["character", "role"];
const CHARACTER_FIELDS: [&str; 2] = ["name", "token"];

const PARTIES: usize = 2;
const LEADERS: usize = 3;
const CHARACTERS: usize = 4;
const ROLES: usize = 5;
const TOKENS: usize = 6;
const APPEARANCE: usize = 7;

pub static DATASET: Dataset = Dataset {
    descriptor: &COUNTRY_LEADERS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::PoliticalParties, columns: &PARTY_FIELDS, keyed: false },
        Input { table: TableId::PartyLeaders, columns: &LEADER_FIELDS, keyed: false },
        Input { table: TableId::Characters, columns: &CHARACTER_FIELDS, keyed: true },
        Input { table: TableId::CountryLeaderRoles, columns: &["current_ideology"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
        Input { table: TableId::CountryAppearance, columns: &["original_tag", "original_tag_reference"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(CountryLeaders::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub fn columns() -> Vec<Column> {
    COUNTRY_LEADERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect()
}

struct Fields {
    party: [usize; 4],
    leader: [usize; 2],
    character: [usize; 2],
    ideology: usize,
    literal: usize,
    original: [usize; 2],
}

struct Ruling {
    party: u32,
    token: String,
    named: Option<String>,
}

pub struct CountryLeaders {
    shown: Shown<u32>,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    fields: Fields,
    keys: BTreeSet<u32>,
    refused: Option<String>,
}

fn utf8(bytes: Option<&[u8]>) -> Option<&str> {
    bytes.and_then(|bytes| std::str::from_utf8(bytes).ok()).filter(|text| !text.is_empty())
}

fn recorded<T>(value: Option<std::io::Result<T>>) -> Recorded<T> {
    value.and_then(Result::ok).map_or(Recorded::NotRecorded, Recorded::Value)
}

fn missing(why: &str) -> Cell {
    Cell::Text(TextValue::NotRecorded(reason(why)))
}

fn unread(input: &In<'_>, what: &str) -> Option<Cell> {
    (!input.complete()).then(|| missing(input.refused(what).as_str()))
}

impl CountryLeaders {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let c = fold::column;
        Self {
            shown: Shown::new(columns()),
            names,
            definitions,
            fields: Fields {
                party: PARTY_FIELDS.map(|f| c(TableId::PoliticalParties, f)),
                leader: LEADER_FIELDS.map(|f| c(TableId::PartyLeaders, f)),
                character: CHARACTER_FIELDS.map(|f| c(TableId::Characters, f)),
                ideology: c(TableId::CountryLeaderRoles, "current_ideology"),
                literal: c(TableId::LexicalTokens, "literal"),
                original: [c(TableId::CountryAppearance, "original_tag"), c(TableId::CountryAppearance, "original_tag_reference")],
            },
            keys: BTreeSet::new(),
            refused: None,
        }
    }

    fn refuse(&mut self, why: &Missing) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.keys.clear();
        self.shown.refuse(Some(why.clone()));
        self.refused = Some(why.to_string());
    }

    fn ruling(&self, parties: &In<'_>) -> HashMap<u32, Option<Ruling>> {
        let [is_ruling, token, default, name] = self.fields.party;
        let mut out: HashMap<u32, Option<Ruling>> = HashMap::new();
        for (row, key) in parties.rows() {
            if parties.number(is_ruling, row).unwrap_or(0) == 0 {
                continue;
            }
            let country = (key >> 32) as u32;
            let read = utf8(parties.text(token, row)).map(|token| Ruling {
                party: key as u32,
                token: token.to_owned(),
                named: (parties.number(default, row) == Some(0)).then(|| utf8(parties.text(name, row)).map(str::to_owned)).flatten(),
            });
            match out.entry(country) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(read);
                }
                std::collections::hash_map::Entry::Occupied(mut slot) => {
                    slot.insert(None);
                }
            }
        }
        out
    }

    fn leaders(&self, rows: &In<'_>) -> HashMap<(u32, u32), (Option<u32>, Option<i32>)> {
        let [character, role] = self.fields.leader;
        rows.rows()
            .into_iter()
            .filter(|&(_, key)| key as u32 == 0)
            .map(|(row, key)| {
                let read = (rows.number(character, row).and_then(|id| u32::try_from(id).ok()), rows.number(role, row).and_then(|role| i32::try_from(role).ok()));
                (((key >> 64) as u32, (key >> 32) as u32), read)
            })
            .collect()
    }

    fn party_name(&self, ruling: &Ruling, tag: &str, appearance: &In<'_>, id: u32) -> TextValue {
        if let Some(named) = &ruling.named {
            return self.names.text(named);
        }
        let generated = |tag: &str| {
            let key = format!("{tag}_{}_party", ruling.token);
            matches!(self.names.get(&key), Ok(Some(_))).then(|| self.names.text(&key))
        };
        if let Some(name) = generated(tag) {
            return name;
        }
        if !appearance.complete() {
            return TextValue::NotRecorded(reason(appearance.refused("The ruling party's name is").as_str()));
        }
        match self.original(appearance, id, tag) {
            Ok(original) if original != tag => generated(&original).unwrap_or_else(|| self.names.text(&ruling.token)),
            Ok(_) => self.names.text(&ruling.token),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        }
    }

    fn character(&self, characters: &In<'_>, id: u32) -> TextValue {
        let [name, token] = self.fields.character;
        let Some(row) = characters.find(u128::from(id)) else { return TextValue::NotRecorded(reason(NO_CHARACTER)) };
        match (utf8(characters.text(name, row)), utf8(characters.text(token, row))) {
            (Some(saved), _) => self.names.text(saved),
            (None, Some(script)) => crate::stability_names::character_name(&self.names, &self.definitions, script),
            (None, None) => TextValue::NotRecorded(reason(NO_CHARACTER)),
        }
    }

    fn ideology(&self, roles: &In<'_>, tokens: &In<'_>, character: u32, role: i32) -> Cell {
        if let Some(cell) = unread(roles, "The country leader's ideology is").or_else(|| unread(tokens, "The country leader's ideology is")) {
            return cell;
        }
        let Some(row) = roles.find((u128::from(character) << 32) | u128::from(role as u32)) else { return missing(NO_LEADER_IDEOLOGY) };
        match roles.opaque::<Option<Option<u32>>>(self.fields.ideology, row).and_then(Result::ok) {
            Some(Some(Some(token))) => match tokens.find(u128::from(token)).and_then(|at| utf8(tokens.text(self.fields.literal, at))) {
                Some(literal) => Cell::Text(self.names.text(literal)),
                None => missing(IDEOLOGY_UNSPELLED),
            },
            Some(Some(None)) => Cell::Text(TextValue::NotApplicable(reason(LEADER_HOLDS_NONE))),
            Some(None) | None => missing(NO_LEADER_IDEOLOGY),
        }
    }

    fn original(&self, appearance: &In<'_>, id: u32, own: &str) -> Result<String, String> {
        let Some(row) = appearance.find(u128::from(id)) else { return Err(NO_ORIGINAL.to_owned()) };
        let [tag, reference] = self.fields.original;
        let (original, reference) = (recorded(appearance.opaque::<Option<Vec<u8>>>(tag, row)), appearance.number(reference, row).and_then(|reference| i32::try_from(reference).ok()).map_or(Recorded::NotRecorded, |reference| Recorded::Value(Some(reference))));
        replay_data::country_flags::original_tag_of(&reference, &original, own.as_bytes()).map(str::to_owned)
    }
}

impl Fold for CountryLeaders {
    fn hour(&mut self, at: &Hour<'_>) {
        let holders = at.holders();
        let holding = holders.holding();
        if let Some(why) = holding.refused() {
            self.refuse(why);
            return;
        }
        let inputs: Vec<In<'_>> = (PARTIES..=APPEARANCE).map(|i| at.input(i)).collect();
        let parties = &inputs[0];
        if !parties.complete() {
            self.refuse(&parties.refused("Political parties are"));
            return;
        }
        let changed = self.refused.is_some() || holders.whole() || holders.renamed() || !holders.changed().is_empty() || inputs.iter().any(|rows| !rows.quiet() || rows.moved);
        if !changed {
            return;
        }
        if self.refused.take().is_some() {
            self.shown.refuse(None);
        }
        let (leaders_in, characters, roles, tokens, appearance) = (&inputs[LEADERS - PARTIES], &inputs[CHARACTERS - PARTIES], &inputs[ROLES - PARTIES], &inputs[TOKENS - PARTIES], &inputs[APPEARANCE - PARTIES]);
        let ruling = self.ruling(parties);
        let leaders = self.leaders(leaders_in);
        let mut next = BTreeSet::new();
        for slot in holders.slots() {
            let Some(country) = holders.country(slot) else { continue };
            let tag = country.cells[3].text().and_then(TextValue::text).map(|t| t.as_str().to_owned()).unwrap_or_default();
            let found = holding.ids_of_slot(slot).find_map(|id| ruling.get(&id).map(|ruled| (id, ruled)));
            let cells = match found {
                Some((id, Some(ruled))) => {
                    let party = Cell::Text(self.party_name(ruled, &tag, appearance, id));
                    let (leader, ideology) = match unread(leaders_in, "The country leader is") {
                        Some(cell) => (cell.clone(), cell),
                        None => match leaders.get(&(id, ruled.party)) {
                            None => (missing(NO_LEADER), missing(NO_LEADER)),
                            Some((None, _)) => (missing(NO_CHARACTER), missing(NO_CHARACTER)),
                            Some((Some(character), role)) => {
                                let leader = unread(characters, "The country leader's character is").unwrap_or_else(|| Cell::Text(self.character(characters, *character)));
                                let ideology = role.map_or_else(|| missing(NO_LEADER_IDEOLOGY), |role| self.ideology(roles, tokens, *character, role));
                                (leader, ideology)
                            }
                        },
                    };
                    vec![leader, ideology, party]
                }
                Some((_, None)) | None => vec![missing(NO_RULING), missing(NO_RULING), missing(NO_RULING)],
            };
            next.insert(slot);
            self.shown.set(slot, RowKey::from(country.key.as_str()), cells);
        }
        for &gone in self.keys.difference(&next) {
            self.shown.remove(gone);
        }
        self.keys = next;
    }

    fn gap(&mut self, why: &str) {
        self.refused = None;
        self.refuse(&Missing::from(why));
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

    fn state(&self) -> Arc<State> {
        self.shown.state()
    }
}
