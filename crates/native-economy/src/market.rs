use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Debug;
use std::sync::Arc;

use dataset::art::{self, EquipmentIcon};
use dataset::fold::{self, Fold, HOLDER_TABLES, Holder, Holders, Hour, In, Input};
use dataset::rows::{Population, reason};
use dataset::{Descriptor, Names, Shown, State};
use game_model::equipment_names::{NamingCountry, naming_country, variant_suffix, with_suffix};
use replay_data::rows::{MarketPool, TableId};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Art, Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const FIXED5: u8 = 5;

const VARIANT_FIELDS: [&str; 9] = ["equipment_token", "creator_link", "origin_link", "append_variant_name", "display_name", "variant_name", "icon_active", "icon_kind", "icon"];

pub const BASE: [Input; 6] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::VariantDefinitions, columns: &VARIANT_FIELDS, keyed: true },
    Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    Input { table: TableId::CountryAppearance, columns: &["name_tag"], keyed: false },
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
];

pub const OWN: usize = BASE.len();

const DEFINITIONS: usize = 2;
const LEXICAL: usize = 3;
const APPEARANCE: usize = 4;
const LINKS: usize = 5;

pub const NOT_NAMED: &str = "The recording does not name this design at this hour";
pub const NO_COUNTRY: &str = "The recording names no country here";

pub fn text(value: &str) -> TextValue {
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason("The recording holds blank text here")), TextValue::Known)
}

pub fn not_recorded(why: &str) -> TextValue {
    TextValue::NotRecorded(reason(why))
}

pub fn fixed(raw: i64, scale: u8) -> Value {
    Fixed::from_i64(raw, scale).map_or_else(|_| Value::NotRecorded(reason("The recorded figure is out of range")), Value::known)
}

pub fn columns(descriptor: &Descriptor, amounts: &[&str], counts: &[&str]) -> Vec<Column> {
    descriptor
        .columns
        .iter()
        .map(|spec| {
            let column = Column::new(spec.key, spec.label);
            if amounts.contains(&spec.key) {
                column.format(Format::Number(NumberFormat::new(FIXED5)))
            } else if counts.contains(&spec.key) {
                column.format(Format::Integer)
            } else {
                column
            }
        })
        .collect()
}

pub fn count(value: Option<i64>, why: &str) -> Value {
    value.map_or_else(|| Value::NotRecorded(reason(why)), |value| Value::known(Fixed::from(value)))
}

pub enum Listed {
    None,
    One { variant: u64, amount_raw: i64 },
    Several(usize),
}

impl Listed {
    pub fn figure(&self, one: impl FnOnce(u64, i64) -> Value) -> Value {
        match *self {
            Listed::One { variant, amount_raw } => one(variant, amount_raw),
            Listed::None => Value::NotApplicable(reason(NO_EQUIPMENT)),
            Listed::Several(n) => Value::NotApplicable(reason(&several(n))),
        }
    }

    pub fn text(&self, one: impl FnOnce(u64) -> TextValue) -> TextValue {
        match *self {
            Listed::One { variant, .. } => one(variant),
            Listed::None => TextValue::NotApplicable(reason(NO_EQUIPMENT)),
            Listed::Several(n) => TextValue::NotApplicable(reason(&several(n))),
        }
    }
}

pub const NO_EQUIPMENT: &str = "The recorded terms list no equipment";

fn several(n: usize) -> String {
    format!("The terms list {n} designs, each with its own figures")
}

pub fn listed(cx: &mut Cx<'_, '_>, pool: &MarketPool, variants: &mut Vec<u64>) -> ([Cell; 2], Listed) {
    variants.extend(pool.items.iter().map(|item| item.variant));
    match pool.items.as_slice() {
        [] => ([Cell::Text(TextValue::NotApplicable(reason(NO_EQUIPMENT))), Cell::Empty], Listed::None),
        [one] => {
            let design = cx.design(one.variant);
            ([design.name_cell(), design.art_cell()], Listed::One { variant: one.variant, amount_raw: one.amount_raw })
        }
        [first, ..] => {
            let n = pool.items.len();
            let design = cx.design(first.variant);
            let why = reason(&format!("The terms list {n} designs; the first is shown"));
            let name = match design.name {
                TextValue::Known(text) | TextValue::Partial { text, .. } => TextValue::Partial { text, reason: why, bound: Bound::Partial },
                _ => TextValue::NotRecorded(why),
            };
            ([Cell::Text(name), Cell::Art(design.art)], Listed::Several(n))
        }
    }
}

pub const FUEL_SCALE: u8 = 15;

pub fn fuel(raw: i64) -> Value {
    Fixed::new(i128::from(raw) * 5_i128.pow(u32::from(FUEL_SCALE)), FUEL_SCALE).map_or_else(|_| Value::NotRecorded(reason("The recorded fuel figure is out of range")), Value::known)
}

pub fn decimal(raw: i64, scale: u8) -> String {
    Fixed::from_i64(raw, scale).map_or_else(|_| raw.to_string(), |value| value.to_string())
}

pub fn fuel_text(raw: i64) -> String {
    Fixed::new(i128::from(raw) * 5_i128.pow(u32::from(FUEL_SCALE)), FUEL_SCALE).map_or_else(|_| raw.to_string(), |value| value.to_string())
}

pub fn price_level(level: i32) -> TextValue {
    match level {
        0 => text("Low"),
        1 => text("Normal"),
        2 => text("High"),
        other => not_recorded(&format!("Price level {other} is not one this app knows")),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Design {
    pub name: TextValue,
    pub art: Art,
}

impl Design {
    fn missing(why: &str) -> Self {
        Design { name: not_recorded(why), art: art::equipment(EquipmentIcon::Unresolved(why), "Equipment") }
    }

    pub fn name_cell(&self) -> Cell {
        Cell::Text(self.name.clone())
    }

    pub fn art_cell(&self) -> Cell {
        Cell::Art(self.art.clone())
    }
}

fn shown_text(value: &TextValue) -> Option<&str> {
    match value {
        TextValue::Known(text) | TextValue::Partial { text, .. } => Some(text.as_str()),
        _ => None,
    }
}

fn suffixed(base: TextValue, suffix: &str) -> TextValue {
    match base {
        TextValue::Known(text) => Text::new(with_suffix(text.as_str(), suffix)).map_or(TextValue::Known(text), TextValue::Known),
        TextValue::Partial { text, reason, bound } => TextValue::Partial { text: Text::new(with_suffix(text.as_str(), suffix)).unwrap_or(text), reason, bound },
        other => other,
    }
}

pub struct Designs {
    names: Arc<Names>,
    variant: [usize; 9],
    literal: usize,
    name_tag: usize,
    link: usize,
    originals: Result<HashMap<u32, Vec<u8>>, String>,
    memo: HashMap<u64, Design>,
    stale: bool,
}

pub struct Changed {
    pub all: bool,
    pub variants: Vec<u64>,
}

impl Designs {
    pub fn new(names: Arc<Names>) -> Self {
        Self {
            names,
            variant: VARIANT_FIELDS.map(|field| fold::column(TableId::VariantDefinitions, field)),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            name_tag: fold::column(TableId::CountryAppearance, "name_tag"),
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            originals: Ok(HashMap::new()),
            memo: HashMap::new(),
            stale: true,
        }
    }

    fn forget(&mut self) {
        self.memo.clear();
        self.stale = true;
    }

    fn changes(&mut self, at: &Hour<'_>, holders_changed: bool) -> Changed {
        let (definitions, lexical, appearance, links) = (at.input(DEFINITIONS), at.input(LEXICAL), at.input(APPEARANCE), at.input(LINKS));
        let changed = |input: &In<'_>| input.whole || input.moved || !input.quiet();
        let originals = self.stale || changed(&appearance) || changed(&links);
        if originals {
            self.originals = self.originals(&appearance, &links);
        }
        let all = originals || holders_changed || changed(&lexical) || definitions.whole || definitions.moved;
        self.stale = false;
        if all {
            self.memo.clear();
            return Changed { all: true, variants: Vec::new() };
        }
        let mut variants: Vec<u64> = definitions.deleted().iter().map(|&(_, key)| key as u64).chain(definitions.touched().into_iter().map(|(_, key)| key as u64)).collect();
        variants.sort_unstable();
        variants.dedup();
        for variant in &variants {
            self.memo.remove(variant);
        }
        Changed { all: false, variants }
    }

    fn originals(&self, appearance: &In<'_>, links: &In<'_>) -> Result<HashMap<u32, Vec<u8>>, String> {
        if !appearance.complete() {
            return Err(format!("{}, so the equipment creator's original tag is unknown", appearance.refusal(TableId::CountryAppearance)));
        }
        if !links.complete() {
            return Err(format!("{}, so the equipment creator's original tag is unknown", links.refusal(TableId::CountryLinks)));
        }
        let mut rows = appearance.rows();
        rows.sort_unstable_by_key(|&(_, key)| key);
        let mut originals = HashMap::with_capacity(rows.len());
        for (slot, key) in rows {
            if let Some(canonical) = links.find(key).and_then(|at| links.number(self.link, at)) {
                originals.insert(canonical as u32, appearance.text(self.name_tag, slot).unwrap_or_default().to_vec());
            }
        }
        Ok(originals)
    }

    fn design(&mut self, at: &Hour<'_>, holders: &Holders, variant: u64) -> Design {
        if let Some(design) = self.memo.get(&variant) {
            return design.clone();
        }
        let design = self.read(at, holders, variant);
        self.memo.insert(variant, design.clone());
        design
    }

    fn read(&self, at: &Hour<'_>, holders: &Holders, variant: u64) -> Design {
        let definitions = at.input(DEFINITIONS);
        if !definitions.complete() {
            return Design::missing(&definitions.refusal(TableId::VariantDefinitions));
        }
        let Some(slot) = definitions.find(u128::from(variant)) else { return Design::missing(NOT_NAMED) };
        let number = |field: usize| definitions.number(self.variant[field], slot).unwrap_or(0);
        let bytes = |field: usize| definitions.text(self.variant[field], slot).unwrap_or_default();
        let name = self.name(at, holders, &definitions, slot);
        let icon = art::recorded_equipment_icon(number(6) as u8, number(7) as u32, bytes(8));
        let short = shown_text(&name).unwrap_or("Equipment").to_owned();
        Design { name, art: art::equipment(icon, short) }
    }

    fn name(&self, at: &Hour<'_>, holders: &Holders, definitions: &In<'_>, slot: u32) -> TextValue {
        let number = |field: usize| definitions.number(self.variant[field], slot).unwrap_or(0);
        let bytes = |field: usize| definitions.text(self.variant[field], slot).unwrap_or_default();
        let own = bytes(4);
        let base = if own.is_empty() {
            let token = match self.token(at, number(0) as u32) {
                Ok(token) => token,
                Err(why) => return not_recorded(&why),
            };
            match self.naming_tag(at, holders, number(1) as u32, number(2) as u32) {
                Ok(tag) => self.localised(tag.as_deref(), &token),
                Err(why) => return not_recorded(&why),
            }
        } else {
            match std::str::from_utf8(own) {
                Ok(own) => text(own),
                Err(_) => return not_recorded("The design's own name is not UTF-8"),
            }
        };
        let Ok(suffix) = std::str::from_utf8(bytes(5)) else { return not_recorded("The design's variant name is not UTF-8") };
        match variant_suffix(number(3) != 0, suffix) {
            Some(suffix) => suffixed(base, suffix),
            None => base,
        }
    }

    fn localised(&self, tag: Option<&str>, token: &str) -> TextValue {
        if let Some(tag) = tag
            && let Ok(Some(name)) = self.names.get(&format!("{tag}_{token}"))
            && let Ok(name) = Text::new(name)
        {
            return TextValue::Known(name);
        }
        self.names.text(token)
    }

    fn token(&self, at: &Hour<'_>, token: u32) -> Result<String, String> {
        let lexical = at.input(LEXICAL);
        if !lexical.complete() {
            return Err(lexical.refusal(TableId::LexicalTokens));
        }
        let literal = lexical.find(u128::from(token)).and_then(|slot| lexical.text(self.literal, slot)).filter(|literal| !literal.is_empty());
        let literal = literal.ok_or_else(|| format!("Lexical tokens lack equipment type token {token}"))?;
        std::str::from_utf8(literal).map(str::to_owned).map_err(|_| "The equipment type token is not UTF-8".to_owned())
    }

    fn naming_tag(&self, at: &Hour<'_>, holders: &Holders, creator: u32, origin: u32) -> Result<Option<String>, String> {
        let links = at.input(LINKS);
        match naming_country(creator, origin) {
            NamingCountry::Origin(raw) => tag_of(holders, linked(&links, self.link, raw)?).map(Some),
            NamingCountry::Creator(0) => Ok(None),
            NamingCountry::Creator(raw) => {
                let slot = linked(&links, self.link, raw)?;
                let originals = self.originals.as_ref().map_err(Clone::clone)?;
                match originals.get(&slot) {
                    Some(tag) if !tag.is_empty() => std::str::from_utf8(tag).map(|tag| Some(tag.to_owned())).map_err(|_| "The equipment creator's original tag is not UTF-8".to_owned()),
                    Some(_) => tag_of(holders, slot).map(Some),
                    None => Err(format!("Country appearance lacks the equipment creator's row (country slot {slot})")),
                }
            }
        }
    }
}

fn linked(links: &In<'_>, column: usize, raw: u32) -> Result<u32, String> {
    if !links.complete() {
        return Err(links.refusal(TableId::CountryLinks));
    }
    links.find(u128::from(raw)).and_then(|slot| links.number(column, slot)).and_then(|slot| u32::try_from(slot).ok()).ok_or_else(|| format!("Country {raw} has no country link at this hour"))
}

fn tag_of(holders: &Holders, slot: u32) -> Result<String, String> {
    match holders.holding().holder(slot) {
        Some(Holder::One { tag, .. }) => Ok(tag.to_owned()),
        Some(Holder::Many(tags)) => Err(format!("Slot {slot} holds {} at this hour, so the equipment's naming country is not one tag", tags.join(" and "))),
        None => Err(format!("No country holds slot {slot} at this hour, so the equipment's naming country has no tag")),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Party {
    pub name: Cell,
    pub paint: Cell,
    pub art: Cell,
    pub tag: Cell,
}

impl Party {
    fn unplaced(raw: u32, why: &str) -> Self {
        let why = reason(why);
        let name = Text::new(raw.to_string()).map_or_else(|_| TextValue::NotRecorded(why.clone()), |text| TextValue::Partial { text, reason: why.clone(), bound: Bound::Partial });
        Party { name: Cell::Text(name), paint: Cell::Empty, art: Cell::Empty, tag: Cell::Text(TextValue::NotRecorded(why)) }
    }

    fn none() -> Self {
        let why = reason(NO_COUNTRY);
        Party { name: Cell::Text(TextValue::NotApplicable(why.clone())), paint: Cell::Empty, art: Cell::Empty, tag: Cell::Text(TextValue::NotApplicable(why)) }
    }

    pub fn cells(self) -> [Cell; 4] {
        [self.name, self.paint, self.art, self.tag]
    }
}

pub struct Cx<'h, 'a> {
    pub hour: &'h Hour<'a>,
    pub holders: &'a Holders,
    pub main: In<'a>,
    pub extra: Option<In<'a>>,
    designs: &'h mut Designs,
}

impl Cx<'_, '_> {
    pub fn party(&self, raw: u32) -> Party {
        if raw == 0 {
            return Party::none();
        }
        let slot = match linked(&self.hour.input(LINKS), self.designs.link, raw) {
            Ok(slot) => slot,
            Err(why) => return Party::unplaced(raw, &why),
        };
        match self.holders.country(slot) {
            Some(country) => {
                let [name, paint, art, tag] = country.cells.clone();
                Party { name, paint, art, tag }
            }
            None => Party::unplaced(raw, &format!("No country holds slot {slot} at this hour")),
        }
    }

    pub fn design(&mut self, variant: u64) -> Design {
        self.designs.design(self.hour, self.holders, variant)
    }
}

pub type Built<Id> = Vec<(Id, RowKey, Vec<Cell>)>;

pub trait Rows: Send + 'static {
    type Id: Ord + Copy + Debug + Send + 'static;
    const TABLE: TableId;
    const WHAT: &'static str;
    const EXTRA: Option<TableId> = None;
    const PARTIAL: bool = false;

    fn columns() -> Vec<Column>;

    fn extra_key(_owner: u128) -> Option<u128> {
        None
    }

    fn build(&self, cx: &mut Cx<'_, '_>, slot: u32, key: u128, out: &mut Built<Self::Id>, variants: &mut Vec<u64>) -> Result<(), String>;
}

struct Owner<Id> {
    rows: Vec<Id>,
    variants: Vec<u64>,
}

pub struct Market<R: Rows> {
    rows: R,
    shown: Shown<R::Id>,
    designs: Designs,
    owners: HashMap<u128, Owner<R::Id>>,
    uses: HashMap<u64, BTreeSet<u128>>,
    extras: HashMap<u128, BTreeSet<u128>>,
    broken: BTreeMap<u128, String>,
    refused: Option<String>,
    seen: u64,
}

impl<R: Rows> Market<R> {
    pub fn new(rows: R, names: Arc<Names>) -> Self {
        Self {
            rows,
            shown: Shown::new(R::columns()),
            designs: Designs::new(names),
            owners: HashMap::new(),
            uses: HashMap::new(),
            extras: HashMap::new(),
            broken: BTreeMap::new(),
            refused: None,
            seen: u64::MAX,
        }
    }

    fn forget(&mut self) {
        self.shown.clear();
        self.owners.clear();
        self.uses.clear();
        self.extras.clear();
        self.broken.clear();
        self.designs.forget();
        self.seen = u64::MAX;
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.forget();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn unlink(&mut self, key: u128, owner: &Owner<R::Id>) {
        for variant in &owner.variants {
            if let Some(owners) = self.uses.get_mut(variant) {
                owners.remove(&key);
                if owners.is_empty() {
                    self.uses.remove(variant);
                }
            }
        }
        if let Some(extra) = R::extra_key(key)
            && let Some(owners) = self.extras.get_mut(&extra)
        {
            owners.remove(&key);
            if owners.is_empty() {
                self.extras.remove(&extra);
            }
        }
    }

    fn drop_owner(&mut self, key: u128) {
        self.broken.remove(&key);
        if let Some(owner) = self.owners.remove(&key) {
            self.unlink(key, &owner);
            for id in owner.rows {
                self.shown.remove(id);
            }
        }
    }

    fn build<'a>(&mut self, hour: &Hour<'a>, holders: &'a Holders, main: In<'a>, extra: Option<In<'a>>, slot: u32, key: u128) {
        let mut built = Vec::new();
        let mut variants = Vec::new();
        let result = {
            let mut cx = Cx { hour, holders, main, extra, designs: &mut self.designs };
            self.rows.build(&mut cx, slot, key, &mut built, &mut variants)
        };
        let old = self.owners.remove(&key);
        if let Some(old) = &old {
            self.unlink(key, old);
        }
        match result {
            Ok(()) => {
                self.broken.remove(&key);
            }
            Err(why) => {
                self.broken.insert(key, why);
                built.clear();
            }
        }
        let ids: Vec<R::Id> = built.iter().map(|(id, ..)| *id).collect();
        for id in old.into_iter().flat_map(|old| old.rows) {
            if !ids.contains(&id) {
                self.shown.remove(id);
            }
        }
        for (id, row, cells) in built {
            self.shown.set(id, row, cells);
        }
        variants.sort_unstable();
        variants.dedup();
        for &variant in &variants {
            self.uses.entry(variant).or_default().insert(key);
        }
        if let Some(extra) = R::extra_key(key) {
            self.extras.entry(extra).or_default().insert(key);
        }
        self.owners.insert(key, Owner { rows: ids, variants });
    }

    fn population(&self, main: &In<'_>, truncated: bool) -> Population {
        let mut why: Vec<String> = Vec::new();
        if truncated {
            why.push(format!("{} are listed only where they were read at this hour: {}", R::WHAT, main.refusal(R::TABLE)));
        }
        if let Some((_, first)) = self.broken.first_key_value() {
            why.push(format!("{} rows of {} are not listed because they do not read: {first}", self.broken.len(), R::TABLE.words()));
        }
        Population { refused: (!why.is_empty()).then(|| reason(&why.join("; "))), unplaced: 0, breakdown: None }
    }
}

impl<R: Rows> Fold for Market<R> {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let main = at.input(OWN);
        if let Some(why) = held.holding().refused() {
            return self.refuse(why.to_owned());
        }
        let truncated = R::PARTIAL && !main.complete() && main.rows().iter().any(|&(slot, _)| main.witnessed(slot));
        if !main.complete() && !truncated {
            return self.refuse(format!("{} are not known at this hour: {}", R::WHAT, main.refusal(R::TABLE)));
        }
        let mut all = truncated || main.whole || main.moved;
        if self.refused.take().is_some() {
            self.shown.refuse(None);
            all = true;
        }
        let version = held.holding().version();
        let holders_changed = version != self.seen || held.renamed() || held.whole() || !held.changed().is_empty();
        self.seen = version;
        let names = self.designs.changes(at, holders_changed);
        let extra = R::EXTRA.map(|_| at.input(OWN + 1));
        all |= names.all || extra.as_ref().is_some_and(|extra| extra.whole || extra.moved);
        if all {
            self.shown.clear();
            self.owners.clear();
            self.uses.clear();
            self.extras.clear();
            self.broken.clear();
            for (slot, key) in main.rows() {
                if !truncated || main.witnessed(slot) {
                    self.build(at, held, main, extra, slot, key);
                }
            }
        } else {
            for &(_, key) in main.deleted() {
                self.drop_owner(key);
            }
            let mut dirty: BTreeSet<u128> = main.touched().into_iter().map(|(_, key)| key).collect();
            for variant in &names.variants {
                dirty.extend(self.uses.get(variant).into_iter().flatten());
            }
            if let Some(extra) = &extra {
                let keys = extra.deleted().iter().map(|&(_, key)| key).chain(extra.touched().into_iter().map(|(_, key)| key));
                for key in keys {
                    dirty.extend(self.extras.get(&key).into_iter().flatten());
                }
            }
            for key in dirty {
                match main.find(key) {
                    Some(slot) => self.build(at, held, main, extra, slot, key),
                    None => self.drop_owner(key),
                }
            }
        }
        let population = self.population(&main, truncated);
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }
}
