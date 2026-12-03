use std::collections::HashMap;
use std::sync::Arc;

use game_model::equipment_names::{NamingCountry, naming_country, variant_suffix, with_suffix};
use replay_data::rows::TableId;
use widget_core::model::Cell;
use widget_core::{Art, Text, TextValue};

use crate::art::{self, EquipmentIcon};
use crate::definitions::{Definitions, Picture, RecordedIcon};
use crate::fold::{self, Holder, Holders, Hour, In, Input};
use crate::names::Names;
use crate::rows::reason;
use crate::variant_icons::{self, HourFacts, Variant};

const VARIANT_FIELDS: [&str; 10] = ["equipment_token", "creator_link", "origin_link", "append_variant_name", "display_name", "variant_name", "icon_active", "icon_kind", "icon", "classifier_flags"];

pub const INPUTS: [Input; 12] = [
    Input { table: TableId::VariantDefinitions, columns: &VARIANT_FIELDS, keyed: true },
    Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    Input { table: TableId::CountryAppearance, columns: &["name_tag"], keyed: false },
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    variant_icons::INPUTS[0],
    variant_icons::INPUTS[1],
    variant_icons::INPUTS[2],
    variant_icons::INPUTS[3],
    variant_icons::INPUTS[4],
    variant_icons::INPUTS[5],
    variant_icons::INPUTS[6],
    variant_icons::INPUTS[7],
];

const DEFINITIONS: usize = 0;
const LEXICAL: usize = 1;
const APPEARANCE: usize = 2;
const LINKS: usize = 3;
const ICONS: usize = 4;

pub const NOT_NAMED: &str = "The recording does not name this design at this hour";

pub fn no_picture(equipment: &str) -> String {
    format!("No picture in the installed interface matches this design's recorded icon, nor equipment {equipment}'s fallback sprite names or graphics pools at this hour")
}

fn usable(entry: &str) -> bool {
    !entry.is_empty() && !entry.contains('\0')
}

fn text(value: &str) -> TextValue {
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason("The recording holds blank text here")), TextValue::Known)
}

fn not_recorded(why: &str) -> TextValue {
    TextValue::NotRecorded(reason(why))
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

pub struct Changed {
    pub all: bool,
    pub variants: Vec<u64>,
}

pub struct Designs {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    first: usize,
    variant: [usize; 10],
    literal: usize,
    name_tag: usize,
    link: usize,
    originals: Result<HashMap<u32, Vec<u8>>, String>,
    icon_columns: variant_icons::Columns,
    facts: Result<HourFacts, String>,
    memo: HashMap<u64, Design>,
    stale: bool,
}

impl Designs {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>, first: usize) -> Self {
        Self {
            names,
            definitions,
            first,
            variant: VARIANT_FIELDS.map(|field| fold::column(TableId::VariantDefinitions, field)),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            name_tag: fold::column(TableId::CountryAppearance, "name_tag"),
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            originals: Ok(HashMap::new()),
            icon_columns: variant_icons::Columns::default(),
            facts: Err("The hour's country facts for equipment icons are not read yet".to_owned()),
            memo: HashMap::new(),
            stale: true,
        }
    }

    fn input<'a>(&self, at: &Hour<'a>, which: usize) -> In<'a> {
        at.input(self.first + which)
    }

    pub fn forget(&mut self) {
        self.memo.clear();
        self.stale = true;
    }

    pub fn changes(&mut self, at: &Hour<'_>, holders_changed: bool) -> Changed {
        let (definitions, lexical, appearance, links) = (self.input(at, DEFINITIONS), self.input(at, LEXICAL), self.input(at, APPEARANCE), self.input(at, LINKS));
        let changed = |input: &In<'_>| input.whole || input.moved || !input.quiet();
        let originals = self.stale || changed(&appearance) || changed(&links);
        if originals {
            self.originals = self.originals(&appearance, &links);
        }
        let tables = self.icon_tables(at);
        let facts = self.stale || changed(&links) || changed(&lexical) || tables.changed();
        if facts {
            self.facts = HourFacts::read(&tables, &self.icon_columns);
        }
        let all = originals || facts || holders_changed || changed(&lexical) || definitions.whole || definitions.moved;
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

    fn icon_tables<'a>(&self, at: &Hour<'a>) -> variant_icons::Tables<'a> {
        let icon = |which: usize| self.input(at, ICONS + which);
        variant_icons::Tables {
            links: self.input(at, LINKS),
            lexical: self.input(at, LEXICAL),
            countries: icon(0),
            appearance: icon(1),
            reserved: icon(2),
            parties: icon(3),
            politics: icon(4),
            factions: icon(5),
            members: icon(6),
            states: icon(7),
        }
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

    pub fn slot(&self, at: &Hour<'_>, raw: u32) -> Result<u32, String> {
        linked(&self.input(at, LINKS), self.link, raw)
    }

    pub fn design(&mut self, at: &Hour<'_>, holders: &Holders, variant: u64) -> Design {
        if let Some(design) = self.memo.get(&variant) {
            return design.clone();
        }
        let design = self.read(at, holders, variant);
        self.memo.insert(variant, design.clone());
        design
    }

    fn read(&self, at: &Hour<'_>, holders: &Holders, variant: u64) -> Design {
        let definitions = self.input(at, DEFINITIONS);
        if !definitions.complete() {
            return Design::missing(&definitions.refusal(TableId::VariantDefinitions));
        }
        let Some(slot) = definitions.find(u128::from(variant)) else { return Design::missing(NOT_NAMED) };
        let number = |field: usize| definitions.number(self.variant[field], slot).unwrap_or(0);
        let bytes = |field: usize| definitions.text(self.variant[field], slot).unwrap_or_default();
        let name = self.name(at, holders, &definitions, slot);
        let short = shown_text(&name).unwrap_or("Equipment").to_owned();
        let facts = Variant { id: variant, creator: number(1) as u32, origin: number(2) as u32, active: number(6) as u8, kind: number(7) as u32, icon: bytes(8), flags: number(9) as u64 };
        let art = match self.picture(at, number(0) as u32, &facts) {
            Ok(Ok(Picture::Sprite(name))) => art::equipment(EquipmentIcon::Sprite(&name), short),
            Ok(Ok(Picture::Path(path))) => art::equipment(EquipmentIcon::Path(&path), short),
            Ok(Err(none)) => art::equipment(EquipmentIcon::Unresolved(&none), short),
            Err(why) => match variant_icons::recorded_icon(facts.id, facts.active, facts.kind, facts.icon) {
                RecordedIcon::Sprite(name) if usable(&name) => art::equipment(EquipmentIcon::Sprite(&name), short),
                RecordedIcon::Path(path) if usable(&path) => art::equipment(EquipmentIcon::Path(&path), short),
                _ => art::equipment(EquipmentIcon::Unresolved(&why), short),
            },
        };
        Design { name, art }
    }

    fn picture(&self, at: &Hour<'_>, token: u32, variant: &Variant<'_>) -> Result<Result<Picture, String>, String> {
        let equipment = self.token(at, token)?;
        let facts = self.facts.as_ref().map_err(|why| format!("The hour's country facts for equipment icons are unknown: {why}"))?;
        let query = variant_icons::query(facts, variant, &equipment);
        Ok(self.definitions.variant_icon(&query)?.ok_or_else(|| no_picture(&equipment)))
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
        let lexical = self.input(at, LEXICAL);
        if !lexical.complete() {
            return Err(lexical.refusal(TableId::LexicalTokens));
        }
        let literal = lexical.find(u128::from(token)).and_then(|slot| lexical.text(self.literal, slot)).filter(|literal| !literal.is_empty());
        let literal = literal.ok_or_else(|| format!("Lexical tokens lack equipment type token {token}"))?;
        std::str::from_utf8(literal).map(str::to_owned).map_err(|_| "The equipment type token is not UTF-8".to_owned())
    }

    fn naming_tag(&self, at: &Hour<'_>, holders: &Holders, creator: u32, origin: u32) -> Result<Option<String>, String> {
        let links = self.input(at, LINKS);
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

#[cfg(test)]
mod tests {
    use replay_columnar::manifest::Status;
    use replay_data::rows::{CountryAppearanceRow, CountryLinkRow, CountryRow, FactionMemberRow, FactionRow, LexicalTokenRow, PoliticalPartyRow, PoliticsRow, Recorded, StateRow, TagNameRow, VariantDefinitionRow};
    use replay_recording::cells::TableReader;
    use widget_core::model::Paint;

    use super::*;
    use crate::fold::HOLDER_TABLES;
    use crate::testing::{holder, recording, snapshot};
    use crate::definitions::{Continent, ContinentFact, Decision, DefinitionSource, Focus, Goal, Hasher, IconDesigner, IconOwner, IconPlace, Idea, LeaderTrait, Operation, TokenOf, VariantIconQuery};
    use crate::{Identities, Identity};

    const KRR: u32 = 100;
    const MNN: u32 = 101;
    const PQQ: u32 = 102;
    const TWIN: u32 = 103;

    const SUFFIXED: u64 = 1001;
    const OWN_NAME: u64 = 1002;
    const ORIGIN: u64 = 1003;
    const NO_TOKEN: u64 = 1004;
    const UNDEFINED: u64 = 1005;
    const ORIGINAL_TAG: u64 = 1006;
    const NO_APPEARANCE: u64 = 1007;
    const RENAMED: u32 = 3;
    const HOURS: u32 = 5;

    type Read = (Changed, Vec<(u64, Design)>);

    fn names() -> Names {
        let mut names = Names::default();
        names.insert("zq_rifle_kit", "Zeqq rifle kit");
        names.insert("KRR_zq_rifle_kit", "Korr pattern rifle");
        names.insert("PQQ_zq_rifle_kit", "Peqq pattern rifle");
        names.insert("zq_field_gun", "Zeqq field gun");
        names
    }

    fn variants(hour: u32) -> Vec<VariantDefinitionRow> {
        let own = if hour >= RENAMED { "Lancer II" } else { "Lancer" };
        vec![
            VariantDefinitionRow { id: SUFFIXED, equipment_token: 7, creator_link: KRR, append_variant_name: 1, variant_name: b"Mk 2".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_rifle".to_vec(), ..Default::default() },
            VariantDefinitionRow { id: OWN_NAME, equipment_token: 7, creator_link: KRR, display_name: own.as_bytes().to_vec(), icon_active: 1, icon_kind: 1, icon: b".".to_vec(), ..Default::default() },
            VariantDefinitionRow { id: ORIGIN, equipment_token: 8, creator_link: KRR, origin_link: PQQ, icon_active: 0, ..Default::default() },
            VariantDefinitionRow { id: NO_TOKEN, equipment_token: 9, creator_link: KRR, icon_active: 0, ..Default::default() },
            VariantDefinitionRow { id: ORIGINAL_TAG, equipment_token: 7, creator_link: MNN, icon_active: 0, ..Default::default() },
            VariantDefinitionRow { id: NO_APPEARANCE, equipment_token: 7, creator_link: PQQ, icon_active: 0, ..Default::default() },
        ]
    }

    fn designs_by_hour(twin_rows: bool) -> Vec<Read> {
        designs_with(twin_rows, false, Arc::new(Definitions::default()))
    }

    const CONTINENT: u32 = 31;
    const CAPITAL: u32 = 7;

    fn designs_with(twin_rows: bool, icon_facts: bool, definitions: Arc<Definitions>) -> Vec<Read> {
        let held = recording(1, |synthetic, hour| {
            snapshot(synthetic, TableId::TagNames, &["KRR", "MNN", "PQQ"].iter().zip(0..).map(|(tag, number)| TagNameRow { number, tag: tag.as_bytes().to_vec() }).collect::<Vec<_>>());
            snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN), holder("PQQ", 2, 2, PQQ)]);
            let mut links = vec![CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }, CountryLinkRow { id: PQQ, canonical_slot: 2 }];
            let mut appearance = vec![CountryAppearanceRow { country: KRR, ..Default::default() }, CountryAppearanceRow { country: MNN, name_tag: b"KRR".to_vec(), ..Default::default() }];
            if twin_rows {
                links.push(CountryLinkRow { id: TWIN, canonical_slot: 1 });
                appearance.push(CountryAppearanceRow { country: TWIN, name_tag: b"PQQ".to_vec(), ..Default::default() });
            }
            if icon_facts {
                appearance[0] = CountryAppearanceRow { country: KRR, graphical_culture: b"zq_west_gfx".to_vec(), graphical_culture_2d: b"zq_west_2d".to_vec(), original_tag_reference: Recorded::Value(Some(0)), ..Default::default() };
                snapshot(synthetic, TableId::Countries, &[("KRR", KRR, 0), ("MNN", MNN, 1), ("PQQ", PQQ, 2)].map(|(tag, id, canonical_slot)| CountryRow { id, canonical_slot, tag: tag.as_bytes().to_vec(), ..Default::default() }));
                snapshot(synthetic, TableId::PoliticalParties, &[
                    PoliticalPartyRow { country: KRR, id: 1, is_ruling: 1, token: b"zq_red".to_vec(), ..Default::default() },
                    PoliticalPartyRow { country: KRR, id: 2, is_ruling: 0, token: b"zq_blue".to_vec(), ..Default::default() },
                ]);
                snapshot(synthetic, TableId::Politics, &[(KRR, CAPITAL as i32), (MNN, 0), (PQQ, 0)].map(|(country, capital)| PoliticsRow { country, capital, ..Default::default() }));
                snapshot(synthetic, TableId::Factions, &[FactionRow { id: 9, ..Default::default() }]);
                snapshot(synthetic, TableId::FactionMembers, &[FactionMemberRow { country: KRR, faction: 9, ordinal: 0 }, FactionMemberRow { country: MNN, faction: 9, ordinal: 1 }]);
                snapshot(synthetic, TableId::States, &[StateRow { id: CAPITAL, continent: Recorded::Value(Some(CONTINENT)), ..Default::default() }]);
            }
            snapshot(synthetic, TableId::CountryLinks, &links);
            snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zq_rifle_kit".to_vec() }, LexicalTokenRow { token: 8, literal: b"zq_field_gun".to_vec() }, LexicalTokenRow { token: CONTINENT, literal: b"Zq_North".to_vec() }]);
            snapshot(synthetic, TableId::CountryAppearance, &appearance);
            snapshot(synthetic, TableId::VariantDefinitions, &variants(hour));
        });
        let inputs: Vec<Input> = HOLDER_TABLES.into_iter().chain(INPUTS).collect();
        let mut readers: Vec<TableReader> = inputs
            .iter()
            .map(|input| {
                let columns: Vec<usize> = input.columns.iter().map(|name| fold::column(input.table, name)).collect();
                let mut reader = TableReader::new(&held, 0, input.table, Some(&columns)).unwrap();
                if input.keyed {
                    reader.index_keys();
                }
                reader.seek(&held, 0).unwrap();
                reader
            })
            .collect();
        let map: Vec<usize> = (0..readers.len()).collect();
        let mut before: Vec<Option<Status>> = vec![None; readers.len()];
        let mut identities = Identities::default();
        identities.known(0, 1_000);
        for (index, tag) in (0..).zip(["KRR", "MNN", "PQQ"]) {
            identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(tag).unwrap()), paint: Paint::Series(index), art: None });
        }
        let mut holders = Holders::default();
        let mut designs = Designs::new(Arc::new(names()), definitions, HOLDER_TABLES.len());
        let mut out = Vec::new();
        for hour in 0..HOURS {
            if hour > 0 {
                for reader in &mut readers {
                    assert!(reader.step(&held).unwrap());
                }
            }
            let at = Hour::new(i32::try_from(hour).unwrap(), hour == 0, &readers, &map, &before);
            holders.update(&at.input(0), &at.input(1), at.hour, &identities);
            let changed = designs.changes(&at, hour == 0);
            let read = [SUFFIXED, OWN_NAME, ORIGIN, NO_TOKEN, UNDEFINED, ORIGINAL_TAG, NO_APPEARANCE].map(|variant| (variant, designs.design(&at, &holders, variant)));
            out.push((changed, read.to_vec()));
            for (b, r) in before.iter_mut().zip(&readers) {
                *b = Some(r.status());
            }
        }
        out
    }

    fn design(hour: &Read, variant: u64) -> &Design {
        &hour.1.iter().find(|(id, _)| *id == variant).unwrap().1
    }

    fn known(text: &str) -> TextValue {
        TextValue::Known(Text::new(text).unwrap())
    }

    fn unresolved(design: &Design, part: &str) -> bool {
        matches!(art::parse(&design.art.handle), Ok(art::Handle::Equipment(EquipmentIcon::Unresolved(why))) if why.contains(part))
    }

    fn says(value: &TextValue, part: &str) -> bool {
        matches!(value, TextValue::NotRecorded(why) if why.as_str().contains(part))
    }

    #[test]
    fn a_design_is_named_by_its_own_name_or_its_naming_countrys_localisation_and_never_by_the_generic_name_when_that_country_is_unknown() {
        let hours = designs_by_hour(false);
        let h0 = &hours[0];
        assert_eq!(design(h0, SUFFIXED).name, known("Korr pattern rifle Mk 2"), "the creator's tag picks the localised name, and the variant name is appended");
        assert_eq!(design(h0, SUFFIXED).art, art::equipment(EquipmentIcon::Sprite("GFX_zq_rifle"), "Korr pattern rifle Mk 2"));
        assert_eq!(design(h0, OWN_NAME).name, known("Lancer"), "a design's own name wins");
        assert!(unresolved(design(h0, OWN_NAME), "country facts for equipment icons are unknown"), "a pool icon without the hour's country facts is a named placeholder: {:?}", design(h0, OWN_NAME).art);
        assert!(says(&design(h0, UNDEFINED).name, "does not name this design"));
        assert_eq!(design(h0, UNDEFINED).art, art::equipment(EquipmentIcon::Unresolved(NOT_NAMED), "Equipment"));
        assert_eq!(design(h0, ORIGINAL_TAG).name, known("Korr pattern rifle"), "the creator's original tag names the design");
        assert!(says(&design(h0, NO_TOKEN).name, "Lexical tokens lack equipment type token 9"));
        assert_eq!(design(h0, ORIGIN).name, known("Zeqq field gun"), "an origin without its own localisation falls back to the generic name");
        assert!(unresolved(design(h0, ORIGIN), "country facts for equipment icons are unknown"), "{:?}", design(h0, ORIGIN).art);
        assert!(says(&design(h0, NO_APPEARANCE).name, "Country appearance lacks the equipment creator's row"), "never the generic name when the naming country is unknown");

        assert!(h0.0.all);
        let renamed = &hours[RENAMED as usize];
        assert_eq!((renamed.0.all, renamed.0.variants.as_slice()), (false, [OWN_NAME].as_slice()), "a changed definition names only its own design as changed");
        assert_eq!(design(&hours[RENAMED as usize - 1], OWN_NAME).name, known("Lancer"));
        assert_eq!(design(renamed, OWN_NAME).name, known("Lancer II"), "a changed design definition is read again");
    }

    #[test]
    fn of_two_appearance_rows_naming_one_slot_the_higher_country_id_gives_the_original_tag() {
        let hours = designs_by_hour(true);
        assert_eq!(design(&hours[0], ORIGINAL_TAG).name, known("Peqq pattern rifle"), "country {TWIN} outranks {MNN} for slot 1");
    }

    struct Pictures(std::sync::Mutex<Vec<(u64, VariantIconQuery)>>);

    impl DefinitionSource for Pictures {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn variant_icon(&self, query: &VariantIconQuery) -> Result<Option<Picture>, String> {
            let mut asked = self.0.lock().unwrap();
            let variant = match (&query.entry, query.equipment.as_str()) {
                (RecordedIcon::Pool, _) => OWN_NAME,
                (RecordedIcon::Sprite(_), _) => SUFFIXED,
                (_, "zq_field_gun") => ORIGIN,
                _ => 0,
            };
            asked.push((variant, query.clone()));
            Ok(match (&query.entry, &query.designer) {
                (RecordedIcon::Pool, Ok(Some(designer))) if designer.ideology.as_deref() == Some("zq_red") => Some(Picture::Sprite("GFX_zq_rifle_red_west".to_owned())),
                (RecordedIcon::Sprite(name), _) => Some(Picture::Sprite(name.clone())),
                _ => None,
            })
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"pictures");
        }
    }

    #[test]
    fn a_pool_icon_is_chosen_from_the_creators_recorded_ideology_culture_faction_and_capital_continent_at_the_hour() {
        let pictures = Arc::new(Pictures(std::sync::Mutex::new(Vec::new())));
        let definitions = Arc::new(Definitions::with_source(Arc::clone(&pictures) as Arc<dyn DefinitionSource>));
        let hours = designs_with(false, true, definitions);
        let h0 = &hours[0];
        assert_eq!(design(h0, OWN_NAME).art, art::equipment(EquipmentIcon::Sprite("GFX_zq_rifle_red_west"), "Lancer"), "the content's answer for the recorded facts is drawn");
        assert_eq!(design(h0, SUFFIXED).art, art::equipment(EquipmentIcon::Sprite("GFX_zq_rifle"), "Korr pattern rifle Mk 2"));
        assert!(unresolved(design(h0, ORIGIN), "zq_field_gun"), "no picture in the content is a named placeholder naming the equipment: {:?}", design(h0, ORIGIN).art);
        let place = IconPlace {
            tag: "KRR".to_owned(),
            faction_tags: vec!["KRR".to_owned(), "MNN".to_owned()],
            capital_continent: Continent::Known(Some("zq_north".to_owned())),
            continent_fact: Some(ContinentFact::Token(CONTINENT)),
        };
        let asked = pictures.0.lock().unwrap();
        let (_, pool) = asked.iter().find(|(variant, _)| *variant == OWN_NAME).expect("the pool design was asked about");
        assert_eq!(
            *pool,
            VariantIconQuery {
                equipment: "zq_rifle_kit".to_owned(),
                entry: RecordedIcon::Pool,
                capital: false,
                designer: Ok(Some(IconDesigner { place: Ok(Some(place.clone())), ideology: Some("zq_red".to_owned()), culture: "zq_west_gfx".to_owned() })),
                owner: Ok(Some(IconOwner { place: Ok(Some(place)), tag: Ok("KRR".to_owned()), technology_tag: Ok("KRR".to_owned()), culture_2d: Ok(Some("zq_west_2d".to_owned())) })),
            },
            "the creator's ruling party, graphical culture, faction roster in member order and capital continent are read from the hour's tables"
        );
        let (_, origin) = asked.iter().find(|(variant, _)| *variant == ORIGIN).expect("the fallback design was asked about");
        assert_eq!(origin.entry, RecordedIcon::Inactive);
        assert_eq!(origin.designer, Ok(None), "only a pool entry asks about its designer");
        assert!(matches!(&origin.owner, Ok(Some(owner)) if owner.tag.as_deref() == Ok("PQQ") && owner.culture_2d.as_ref().is_err_and(|why| why.contains("PQQ has no recorded appearance"))), "the fallback names the origin country, and its missing appearance is named: {:?}", origin.owner);
    }
}
