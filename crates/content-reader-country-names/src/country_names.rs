
use std::collections::{BTreeMap, BTreeSet};

use std::borrow::Cow;

use replay_data::rows::{
    AutonomyRow, CountryAppearanceRow, CountryLinkRow, CountryRow, PoliticalPartyRow,
    PoliticsRow, TableId, mask, tables,
};
use replay_frame::frame::{Rowset, Tables};

use crate::localisation::{Argument, Localisation};
pub use content_reader_country_tags::{
    original_or_own_reference, original_or_own_reference_of, original_or_own_tag, original_or_own_tag_in,
    original_tag, reserved_reference_of, reserved_zero_original_tag, reserved_zero_original_tag_in,
    reserved_zero_tag, reserved_zero_tag_in,
};
use content_reader_country_tags::{APPEARANCE, COUNTRY, RESERVED, SLOT, keyed, partial, reserved_zero_row};

#[path = "country_names/tables.rs"]
mod table_reads;
pub use table_reads::original_or_own_tag as original_or_own_tag_tables;

pub const TABLES: [TableId; 7] = [
    TableId::Countries,
    TableId::CountryLinks,
    TableId::CountryAppearance,
    TableId::Politics,
    TableId::PoliticalParties,
    TableId::Autonomy,
    TableId::ReservedCountryNaming,
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[derive(replay_spool::Spooled)]
pub struct Operands {
    pub tag: String,
    pub cosmetic: String,
    pub overlord: Option<u32>,
    overlord_suffix: String,
    subtype_suffix: String,
    group_suffix: String,
    autonomy_suffix: String,
}

impl Operands {
    pub fn heap_bytes(&self) -> usize {
        [
            &self.tag,
            &self.cosmetic,
            &self.overlord_suffix,
            &self.subtype_suffix,
            &self.group_suffix,
            &self.autonomy_suffix,
        ]
        .into_iter()
        .map(String::capacity)
        .sum()
    }

    pub fn parts(&self) -> (Option<u32>, [&str; 6]) {
        (
            self.overlord,
            [
                &self.tag,
                &self.cosmetic,
                &self.overlord_suffix,
                &self.subtype_suffix,
                &self.group_suffix,
                &self.autonomy_suffix,
            ],
        )
    }

    pub fn from_parts(
        overlord: Option<u32>,
        [
            tag,
            cosmetic,
            overlord_suffix,
            subtype_suffix,
            group_suffix,
            autonomy_suffix,
        ]: [String; 6],
    ) -> Self {
        Self {
            tag,
            cosmetic,
            overlord,
            overlord_suffix,
            subtype_suffix,
            group_suffix,
            autonomy_suffix,
        }
    }


    pub fn name_key(&self, suffix: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
        (!self.cosmetic.is_empty())
            .then(|| self.choose(&self.cosmetic, suffix, &exists))
            .flatten()
            .or_else(|| self.choose(&self.tag, suffix, exists))
    }

    pub fn candidate(
        &self,
        base: &str,
        suffix: &str,
        localisation: &Localisation,
    ) -> Option<String> {
        self.choose(base, suffix, |key| localisation.defines(key))
    }

    fn keys(&self, base: &str, suffix: &str) -> Vec<String> {
        let (o, t, g, a) = (
            &self.overlord_suffix,
            &self.subtype_suffix,
            &self.group_suffix,
            &self.autonomy_suffix,
        );
        let mut keys = Vec::new();
        if !o.is_empty() || !a.is_empty() {
            if !t.is_empty() {
                keys.push(format!("{base}{o}{t}{a}{suffix}"));
                keys.push(format!("{base}{o}{t}_subject{suffix}"));
            }
            keys.extend([
                format!("{base}{o}{g}{a}{suffix}"),
                format!("{base}{o}{g}_subject{suffix}"),
                format!("{base}{o}{a}{suffix}"),
                format!("COUNTRY{o}{a}{suffix}"),
                format!("{base}{o}_subject{suffix}"),
            ]);
            if !t.is_empty() {
                keys.push(format!("{base}{t}{a}{suffix}"));
                keys.push(format!("{base}{t}_subject{suffix}"));
            }
            keys.extend([
                format!("{base}{g}{a}{suffix}"),
                format!("{base}{g}_subject{suffix}"),
                format!("{base}{a}{suffix}"),
                format!("COUNTRY{a}{suffix}"),
                format!("{base}_subject{suffix}"),
            ]);
        }
        if !t.is_empty() {
            keys.push(format!("{base}{t}{suffix}"));
        }
        keys.extend([format!("{base}{g}{suffix}"), format!("{base}{suffix}")]);
        keys
    }

    fn choose(&self, base: &str, suffix: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
        let search = |suffix: &str| self.keys(base, suffix).into_iter().find(|k| exists(k));
        search(suffix).or_else(|| {
            let lower = suffix.to_ascii_lowercase();
            if lower != suffix {
                search(&lower)
            } else {
                let upper = suffix.to_ascii_uppercase();
                (upper != suffix).then(|| search(&upper)).flatten()
            }
        })
    }
}

const SUBJECT_ARGUMENTS: [&str; 5] = [
    "OVERLORDADJ",
    "OVERLORDNAMEDEF",
    "NONIDEOLOGY",
    "NONIDEOLOGYDEF",
    "NONIDEOLOGYADJ",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CountryName {
    Plain(String),
    Scripted { key: String, text: String },
}

#[derive(Default)]
struct Walk {
    active: BTreeSet<(u32, String)>,
    built: BTreeMap<(u32, String), Result<String, String>>,
}

struct Frame {
    identity: (u32, String),
    key: String,
    tag: String,
    overlord: u32,
    values: Vec<(&'static str, String)>,
    deferred: Vec<&'static str>,
    asked: Option<&'static str>,
}

enum Step {
    Done(Result<CountryName, String>),
    Subject(Frame),
}

pub struct CountryNames<'a> {
    localisation: &'a Localisation,
    operands: BTreeMap<u32, Result<Operands, String>>,
    reserved_built: Option<u8>,
}

impl<'a> CountryNames<'a> {
    pub fn of_operands(
        localisation: &'a Localisation,
        operands: BTreeMap<u32, Result<Operands, String>>,
    ) -> Self {
        Self {
            localisation,
            operands,
            reserved_built: None,
        }
    }
    pub fn read<F: Tables + ?Sized>(frame: &F, localisation: &'a Localisation) -> Self {
        let (operands, reserved_built) = Self::recorded_operands(frame);
        Self::recorded(localisation, operands, reserved_built)
    }

    pub fn recorded_operands<F: Tables + ?Sized>(
        frame: &F,
    ) -> (BTreeMap<u32, Result<Operands, String>>, Option<u8>) {
        let mut operands = operands(frame);
        operands.insert(0, reserved_zero(frame));
        (operands, reserved_zero_row(frame).ok().map(|row| row.built))
    }

    pub fn recorded(
        localisation: &'a Localisation,
        operands: BTreeMap<u32, Result<Operands, String>>,
        reserved_built: Option<u8>,
    ) -> Self {
        Self {
            localisation,
            operands,
            reserved_built,
        }
    }

    pub fn read_selected<F: Tables + ?Sized>(
        frame: &F,
        localisation: &'a Localisation,
        slots: impl IntoIterator<Item = u32>,
    ) -> Self {
        let mut operands = BTreeMap::new();
        let mut pending: Vec<_> = slots.into_iter().collect();
        let reserved_built = if pending.contains(&0) {
            let input = reserved_zero(frame);
            if let Some(overlord) = input.as_ref().ok().and_then(|input| input.overlord) {
                pending.push(overlord);
            }
            operands.insert(0, input);
            reserved_zero_row(frame).ok().map(|row| row.built)
        } else {
            None
        };
        if let Some(inputs) = Inputs::read(frame) {
            while let Some(slot) = pending.pop() {
                if operands.contains_key(&slot) {
                    continue;
                }
                let country = match inputs.country(slot) {
                    Ok(Some(country)) => country,
                    Ok(None) => continue,
                    Err(reason) => {
                        operands.insert(slot, Err(reason));
                        continue;
                    }
                };
                let input = inputs.operands(&country);
                if let Some(overlord) = input.as_ref().ok().and_then(|input| input.overlord) {
                    pending.push(overlord);
                }
                operands.insert(slot, input);
            }
        }
        Self {
            localisation,
            operands,
            reserved_built,
        }
    }

    pub fn into_operands(self) -> BTreeMap<u32, Result<Operands, String>> {
        self.operands
    }

    pub fn operands(&self, slot: u32) -> Option<&Result<Operands, String>> {
        self.operands.get(&slot)
    }

    pub fn reserved_built(&self) -> Option<u8> {
        self.reserved_built
    }

    pub fn name(&self, slot: u32) -> Result<String, String> {
        self.resolve(slot, "", &mut Walk::default())
    }

    pub fn name_with(&self, slot: u32, suffix: &str) -> Result<String, String> {
        self.resolve(slot, suffix, &mut Walk::default())
    }

    pub fn resolve_name(&self, slot: u32) -> Result<CountryName, String> {
        self.resolve_name_with(slot, "")
    }

    pub fn resolve_name_with(&self, slot: u32, suffix: &str) -> Result<CountryName, String> {
        self.resolve_classified(slot, suffix, &mut Walk::default())
    }

    pub fn ruling_group(&self, slot: u32) -> Result<Option<&str>, String> {
        match self.operands.get(&slot) {
            Some(Ok(input)) => Ok(input
                .group_suffix
                .strip_prefix('_')
                .filter(|group| !group.is_empty())),
            Some(Err(reason)) => Err(reason.clone()),
            None => Err(format!("country slot {slot} has no naming operands")),
        }
    }

    fn resolve_classified(&self, slot: u32, suffix: &str, walk: &mut Walk) -> Result<CountryName, String> {
        let mut stack = Vec::new();
        let mut answer = match self.begin(slot, suffix, walk, true) {
            Step::Done(result) => return result,
            Step::Subject(frame) => {
                walk.active.insert(frame.identity.clone());
                stack.push(frame);
                None
            }
        };
        let mut root_answer: Option<Result<CountryName, String>> = None;
        while let Some(top) = stack.len().checked_sub(1) {
            if let Some(result) = answer.take() {
                match result {
                    Ok(value) => {
                        let name = stack[top].asked.take().expect("an answer follows a question");
                        stack[top].values.push((name, value));
                    }
                    Err(reason) => {
                        let frame = stack.pop().expect("a top frame");
                        let finished = self.finish(frame, Err(reason), walk, top == 0);
                        if top == 0 {
                            root_answer = Some(finished);
                        } else {
                            answer = Some(plain_only(finished));
                        }
                        continue;
                    }
                }
            }
            let reached = {
                let frame = &stack[top];
                let arguments: Vec<_> = frame
                    .values
                    .iter()
                    .map(|(name, value)| (*name, Argument::Text(value.as_str())))
                    .collect();
                self.localisation
                    .localise_with_deferred(frame.key.as_bytes(), &arguments, &frame.deferred)
            };
            let index = match reached {
                Ok(text) => {
                    let text = text.map_err(|why| why.to_string());
                    let frame = stack.pop().expect("a top frame");
                    let finished = self.finish(frame, text, walk, top == 0);
                    if top == 0 {
                        root_answer = Some(finished);
                    } else {
                        answer = Some(plain_only(finished));
                    }
                    continue;
                }
                Err(index) => index,
            };
            let frame = &mut stack[top];
            let name = frame.deferred.remove(index);
            let value = match name {
                "OVERLORDADJ" | "OVERLORDNAMEDEF" => {
                    frame.asked = Some(name);
                    let suffix = if name == "OVERLORDADJ" { "_ADJ" } else { "_DEF" };
                    match self.begin(frame.overlord, suffix, walk, false) {
                        Step::Done(result) => answer = Some(plain_only(result)),
                        Step::Subject(next) => {
                            walk.active.insert(next.identity.clone());
                            stack.push(next);
                        }
                    }
                    continue;
                }
                "NONIDEOLOGY" => self.localised(&frame.tag),
                "NONIDEOLOGYDEF" => self.localised(&format!("{}_DEF", frame.tag)),
                _ => self.localised(&format!("{}_ADJ", frame.tag)),
            };
            match value {
                Ok(value) => frame.values.push((name, value)),
                Err(reason) => {
                    let frame = stack.pop().expect("a top frame");
                    let finished = self.finish(frame, Err(reason), walk, top == 0);
                    if top == 0 {
                        root_answer = Some(finished);
                    } else {
                        answer = Some(plain_only(finished));
                    }
                }
            }
        }
        root_answer.expect("the first frame's name")
    }

    fn resolve(&self, slot: u32, suffix: &str, walk: &mut Walk) -> Result<String, String> {
        plain_only(self.resolve_classified(slot, suffix, walk))
    }

    fn begin(&self, slot: u32, suffix: &str, walk: &mut Walk, allow_scripted: bool) -> Step {
        if slot == 0
            && let Some(built) = self.reserved_built
        {
            let bit = match suffix {
                "" => 1,
                "_DEF" => 2,
                "_ADJ" => 4,
                _ => 0,
            };
            if bit != 0 && built & bit == 0 {
                return Step::Done(Ok(CountryName::Plain(String::new())));
            }
        }
        let identity = (slot, suffix.to_owned());
        if let Some(built) = walk.built.get(&identity) {
            return Step::Done(built.clone().map(CountryName::Plain));
        }
        if walk.active.contains(&identity) {
            return Step::Done(Err("country names refer to each other in a cycle".into()));
        }
        let input = match self.operands.get(&slot) {
            Some(Ok(input)) => input,
            Some(Err(reason)) => return self.built(identity, Err(reason.clone()), walk),
            None => return self.built(identity, Err(format!("country slot {slot} has no naming operands")), walk),
        };
        let exists = |key: &str| self.localisation.defines(key);
        let Some(key) = input.name_key(suffix, exists) else {
            let result = if let Some(why) = self.localisation.withheld(&format!("{}{suffix}", input.tag)) {
                Err(why.to_owned())
            } else if self.localisation.is_empty() {
                Err(format!("no localisation key names {}{suffix}", input.tag))
            } else {
                Ok(CountryName::Plain(format!("{}{suffix}", input.tag)))
            };
            return self.built(identity, result, walk);
        };
        match input.overlord {
            None => {
                let text = self.localised(&key).and_then(|text| classify(&key, text, allow_scripted));
                self.built(identity, text, walk)
            }
            Some(overlord) => Step::Subject(Frame {
                identity,
                key,
                tag: input.tag.clone(),
                overlord,
                values: Vec::new(),
                deferred: SUBJECT_ARGUMENTS.to_vec(),
                asked: None,
            }),
        }
    }

    fn built(&self, identity: (u32, String), result: Result<CountryName, String>, walk: &mut Walk) -> Step {
        if let Ok(CountryName::Plain(ref plain)) = result {
            walk.built.insert(identity, Ok(plain.clone()));
        } else if let Err(ref err) = result {
            walk.built.insert(identity, Err(err.clone()));
        }
        Step::Done(result)
    }

    fn finish(&self, frame: Frame, text: Result<String, String>, walk: &mut Walk, allow_scripted: bool) -> Result<CountryName, String> {
        let result = text.and_then(|text| classify(&frame.key, text, allow_scripted));
        walk.active.remove(&frame.identity);
        if let Ok(CountryName::Plain(ref plain)) = result {
            walk.built.insert(frame.identity, Ok(plain.clone()));
        } else if let Err(ref err) = result {
            walk.built.insert(frame.identity, Err(err.clone()));
        }
        result
    }

    fn localised(&self, key: &str) -> Result<String, String> {
        if let Some(why) = self.localisation.withheld(key) {
            return Err(why.to_owned());
        }
        self.localisation
            .localise(key.as_bytes())
            .map_err(|why| why.to_string())
    }
}

fn plain_only(result: Result<CountryName, String>) -> Result<String, String> {
    match result {
        Ok(CountryName::Plain(text)) => Ok(text),
        Ok(CountryName::Scripted { key, .. }) => {
            Err(format!("localisation {key} uses unsupported scripted text"))
        }
        Err(reason) => Err(reason),
    }
}

fn classify(key: &str, text: String, allow_scripted: bool) -> Result<CountryName, String> {
    if text.contains('[') {
        if allow_scripted {
            return Ok(CountryName::Scripted {
                key: key.to_owned(),
                text,
            });
        }
        return Err(format!("localisation {key} uses unsupported scripted text"));
    }
    Ok(CountryName::Plain(text))
}

pub fn flag_keys(selected: Option<&str>, cosmetic: &str, group: Option<&str>) -> Vec<String> {
    let mut keys = Vec::new();
    for base in (!cosmetic.is_empty())
        .then_some(cosmetic)
        .into_iter()
        .chain(selected)
    {
        if let Some(group) = group {
            keys.push(format!("{base}_{group}"));
        }
        keys.push(base.to_owned());
    }
    keys
}

fn text(bytes: &[u8], what: &str) -> Result<String, String> {
    String::from_utf8(bytes.to_vec()).map_err(|_| format!("{what} is not UTF-8"))
}

pub fn reserved_zero<F: Tables + ?Sized>(frame: &F) -> Result<Operands, String> {
    let row = reserved_zero_row(frame)?;
    let tag = if row.name_tag.is_empty() {
        &row.tag
    } else {
        &row.name_tag
    };
    let overlord = if row.overlord > 0 {
        let links = frame
            .complete_rows::<tables::CountryLinks>(LINK)
            .map_err(|why| format!("country links is unavailable this hour: {why}"))?;
        Some(
            keyed(&links, u128::from(row.overlord as u32))?
                .ok_or_else(|| "the overlord has no recorded country link".to_owned())?
                .canonical_slot,
        )
    } else {
        None
    };
    let (overlord_suffix, autonomy_suffix) = match (overlord, row.autonomy.as_deref()) {
        (Some(slot), Some(autonomy)) => {
            if autonomy.is_empty() {
                return Err("reserved current autonomy has no definition".into());
            }
            let countries = frame
                .complete_rows::<tables::Countries>(COUNTRY)
                .map_err(|why| format!("Countries is unavailable this hour: {why}"))?;
            let mut overlord = None;
            for country in countries.iter() {
                let country = country.map_err(|why| why.to_string())?;
                if country.canonical_slot == slot {
                    overlord = Some(country);
                }
            }
            let overlord =
                overlord.ok_or_else(|| format!("overlord slot {slot} has no country"))?;
            (
                underscore(text(&overlord.tag, "overlord tag")?),
                underscore(text(autonomy, "autonomy")?),
            )
        }
        _ => (String::new(), String::new()),
    };
    Ok(Operands {
        tag: text(tag, "reserved naming tag")?,
        cosmetic: text(&row.cosmetic_tag, "reserved cosmetic tag")?,
        overlord,
        overlord_suffix,
        subtype_suffix: underscore(text(&row.leader_ideology, "reserved leader ideology")?),
        group_suffix: underscore(
            row.group
                .as_deref()
                .map(|group| text(group, "reserved ideology group"))
                .transpose()?
                .unwrap_or_default(),
        ),
        autonomy_suffix,
    })
}

fn underscore(token: String) -> String {
    if token.is_empty() {
        token
    } else {
        format!("_{token}")
    }
}

pub fn fields(table: TableId) -> u64 {
    match table {
        TableId::Countries => COUNTRY,
        TableId::CountryLinks => LINK,
        TableId::CountryAppearance => APPEARANCE,
        TableId::Politics => POLITICS,
        TableId::PoliticalParties => PARTY,
        TableId::Autonomy => AUTONOMY,
        TableId::ReservedCountryNaming => RESERVED,
        _ => 0,
    }
}

const LINK: u64 = mask::<CountryLinkRow>(&["canonical_slot"]);
const POLITICS: u64 = mask::<PoliticsRow>(&["ruling_party"]);
const PARTY: u64 = mask::<PoliticalPartyRow>(&["token"]);
const AUTONOMY: u64 = mask::<AutonomyRow>(&["state"]);

struct Inputs<'f> {
    countries: Rowset<'f, CountryRow>,
    slots: BTreeMap<u32, u128>,
    links: Result<Rowset<'f, CountryLinkRow>, String>,
    appearance: (Rowset<'f, CountryAppearanceRow>, bool),
    politics: (Rowset<'f, PoliticsRow>, bool),
    parties: (Rowset<'f, PoliticalPartyRow>, bool),
    autonomy: (Rowset<'f, AutonomyRow>, bool),
}

impl<'f> Inputs<'f> {
    fn read<F: Tables + ?Sized>(frame: &'f F) -> Option<Self> {
        let countries = frame.complete_rows::<tables::Countries>(COUNTRY).ok()?;
        let mut slots = BTreeMap::new();
        for row in countries.with_mask(SLOT).iter() {
            let row = row.ok()?;
            slots.insert(row.canonical_slot, row.key());
        }
        Some(Self {
            countries,
            slots,
            links: frame
                .complete_rows::<tables::CountryLinks>(LINK)
                .map_err(|why| format!("country links is unavailable this hour: {why}")),
            appearance: partial::<F, tables::CountryAppearance>(frame, APPEARANCE),
            politics: partial::<F, tables::Politics>(frame, POLITICS),
            parties: partial::<F, tables::PoliticalParties>(frame, PARTY),
            autonomy: partial::<F, tables::Autonomy>(frame, AUTONOMY),
        })
    }

    fn country(&self, slot: u32) -> Result<Option<Cow<'f, CountryRow>>, String> {
        match self.slots.get(&slot) {
            Some(&key) => keyed(&self.countries, key),
            None => Ok(None),
        }
    }

    fn operands(&self, country: &CountryRow) -> Result<Operands, String> {
        naming_operands(self, country.id, &country.tag)
    }
}

impl NamingRows for Inputs<'_> {
    fn appearance(&self, id: u32) -> Result<Option<NamingAppearance>, String> {
        Ok(keyed(&self.appearance.0, u128::from(id))?.map(|row| NamingAppearance::of(&row)))
    }

    fn ruling_party(&self, id: u32) -> Result<Option<Option<u32>>, String> {
        Ok(keyed(&self.politics.0, u128::from(id))?.map(|row| row.ruling_party))
    }

    fn party_token(&self, id: u32, party: u32) -> Result<Option<Vec<u8>>, String> {
        Ok(keyed(&self.parties.0, u128::from(id) << 32 | u128::from(party))?.map(|row| row.token.clone()))
    }

    fn link(&self, raw: u32) -> Result<Option<u32>, String> {
        let links = self.links.as_ref().map_err(String::clone)?;
        Ok(keyed(links, u128::from(raw))?.map(|row| row.canonical_slot))
    }

    fn autonomy(&self, id: u32) -> Result<Option<Vec<u8>>, String> {
        Ok(keyed(&self.autonomy.0, u128::from(id))?.map(|row| row.state.clone()))
    }

    fn slot_tag(&self, slot: u32) -> Result<Option<Vec<u8>>, String> {
        Ok(self.country(slot)?.map(|country| country.tag.clone()))
    }

    fn complete(&self, table: TableId) -> bool {
        match table {
            TableId::CountryAppearance => self.appearance.1,
            TableId::Politics => self.politics.1,
            TableId::PoliticalParties => self.parties.1,
            TableId::Autonomy => self.autonomy.1,
            _ => true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamingAppearance {
    pub name_tag: Vec<u8>,
    pub cosmetic_tag: Vec<u8>,
    pub leader_ideology: Vec<u8>,
    pub overlord: i32,
}

impl NamingAppearance {
    pub fn of(row: &CountryAppearanceRow) -> Self {
        Self {
            name_tag: row.name_tag.clone(),
            cosmetic_tag: row.cosmetic_tag.clone(),
            leader_ideology: row.leader_ideology.clone(),
            overlord: row.overlord,
        }
    }
}

pub trait NamingRows {
    fn appearance(&self, id: u32) -> Result<Option<NamingAppearance>, String>;
    fn ruling_party(&self, id: u32) -> Result<Option<Option<u32>>, String>;
    fn party_token(&self, id: u32, party: u32) -> Result<Option<Vec<u8>>, String>;
    fn link(&self, raw: u32) -> Result<Option<u32>, String>;
    fn autonomy(&self, id: u32) -> Result<Option<Vec<u8>>, String>;
    fn slot_tag(&self, slot: u32) -> Result<Option<Vec<u8>>, String>;
    fn complete(&self, table: TableId) -> bool;
}

pub fn naming_operands(rows: &impl NamingRows, id: u32, own_tag: &[u8]) -> Result<Operands, String> {
    let table = |table: TableId| (!rows.complete(table)).then(|| format!("{} is incomplete this hour", table.words()));
    let row = rows.appearance(id)?.ok_or_else(|| {
        table(TableId::CountryAppearance)
            .unwrap_or_else(|| "no naming operands recorded".into())
    })?;
    let (bytes, what) = if row.name_tag.is_empty() {
        (own_tag, "country tag")
    } else {
        (row.name_tag.as_slice(), "original tag")
    };
    let tag = std::str::from_utf8(bytes)
        .map_err(|_| format!("{what} is not UTF-8"))?
        .to_owned();
    let group = match rows.ruling_party(id)? {
        Some(Some(party)) => match rows.party_token(id, party)? {
            Some(token) => text(&token, "ideology group")?,
            None => {
                return Err(table(TableId::PoliticalParties)
                    .unwrap_or_else(|| "ruling party has no recorded row".into()));
            }
        },
        Some(None) => String::new(),
        None => {
            return Err(table(TableId::Politics)
                .unwrap_or_else(|| "no politics row recorded".into()));
        }
    };
    let overlord = if row.overlord > 0 {
        Some(
            rows.link(row.overlord as u32)?
                .ok_or_else(|| "the overlord has no recorded country link".to_owned())?,
        )
    } else {
        None
    };
    let state = match overlord {
        Some(_) => rows.autonomy(id)?,
        None => None,
    };
    let (overlord_suffix, autonomy_suffix) = match (overlord, state) {
        (Some(slot), Some(state)) => {
            if state.is_empty() {
                return Err("current autonomy has no definition".into());
            }
            let overlord = rows
                .slot_tag(slot)?
                .ok_or_else(|| format!("overlord slot {slot} has no country"))?;
            (
                format!("_{}", text(&overlord, "overlord tag")?),
                format!("_{}", text(&state, "autonomy")?),
            )
        }
        (Some(_), None) if !rows.complete(TableId::Autonomy) => {
            return Err("autonomy is incomplete this hour".into());
        }
        _ => (String::new(), String::new()),
    };
    Ok(Operands {
        tag,
        cosmetic: text(&row.cosmetic_tag, "cosmetic tag")?,
        overlord,
        overlord_suffix,
        subtype_suffix: underscore(text(&row.leader_ideology, "leader ideology")?),
        group_suffix: underscore(group),
        autonomy_suffix,
    })
}

fn operands<F: Tables + ?Sized>(frame: &F) -> BTreeMap<u32, Result<Operands, String>> {
    let Some(inputs) = Inputs::read(frame) else {
        return BTreeMap::new();
    };
    inputs
        .slots
        .iter()
        .map(|(&slot, &key)| {
            let operands = match keyed(&inputs.countries, key) {
                Ok(Some(country)) => inputs.operands(&country),
                Ok(None) => Err(format!("country slot {slot} has no Countries row")),
                Err(reason) => Err(reason),
            };
            (slot, operands)
        })
        .collect()
}
