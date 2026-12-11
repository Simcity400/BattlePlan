use dataset::rows::reason;
use dataset::State;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Followed, OptionSpec, Options, Population, Program, Read, View};
use widget_models::bars::{AxisChoice, BarsBuilder, BarsModel, Readout, Who};
use widget_data::model::{Cell, Paint, Valid};
use widget_data::{Format, NumberFormat, Text, TextValue, Value};

use crate::faction_goals_table::FACTION_OPTION;
use crate::faction_pooled_strength::{NO_COUNTRY, exact_resource_readout, no_pool, pick_faction, status_refusal};
use crate::faction_pools::{AMOUNT, DOCTRINE_POOL, DOCTRINE_STATUS_KEY, FACTION_POOLS, NO_RESEARCH_ROW, POOL, RESEARCH_POOL, RESEARCH_STATUS_KEY, UNLOCKS_STATUS_KEY, research_key};
use crate::factions::{FACTION, FACTIONS};

pub const NO_RESEARCH_POOL: &str = "The faction's research sharing pool was not recorded at this hour, nor whether it was unlocked";
pub const NO_DOCTRINES: &str = "No Shared Doctrines";
const DOCTRINES_LABEL: &str = "Shared doctrines";
const NO_NAME: &str = "The recording holds no name for this entry.";
const SHARING_NO_VALUE: &str = "Research sharing membership has no numeric bar value";
const DOCTRINE_NO_VALUE: &str = "Shared doctrines have no numeric bar value";
const READS: &[Read] = &[Read { dataset: &FACTION_POOLS, params: &[] }, Read { dataset: &FACTIONS, params: &[] }, views::series::HOLDERS];
const OPTIONS: &[OptionSpec] = &[COUNTRY, FACTION_OPTION];

fn known_str(state: &State, row: usize, col: Option<usize>) -> Option<&str> {
    match col.map(|c| state.table.cell(row, c)) {
        Some(Cell::Text(TextValue::Known(t))) => Some(t.as_str()),
        _ => None,
    }
}

fn known_text(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).expect("fixed label"))
}

fn who(state: &State, row: usize) -> Who {
    let t = &state.table;
    let cell = |k: &str| t.column(k).map(|c| t.cell(row, c));
    let name = match cell(dataset::NAME.key) {
        Some(Cell::Text(name)) => name.clone(),
        _ => TextValue::NotRecorded(reason(NO_NAME)),
    };
    let who = match cell(dataset::PAINT.key) {
        Some(Cell::Paint(paint)) if !matches!(paint, Paint::Role(_)) => Who::new(name, *paint),
        _ => Who::unpainted(name),
    };
    match cell(dataset::ART.key) {
        Some(Cell::Art(art)) => who.art(art.clone()),
        _ => who,
    }
}

fn research(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    let faction = match pick_faction(options, beside)? {
        Followed::Row(faction) => faction,
        Followed::Absent(why) => return Err(views::choices::not_here(&crate::faction_goals_table::FACTION_OPTION, &crate::faction_goals_table::named_absence(&why, options, beside))),
    };
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let (owner, kind, at) = (t.column(FACTION.key), t.column(POOL.key), t.column(AMOUNT.key));
    if let Some(why) = status_refusal(state, RESEARCH_STATUS_KEY, at) {
        return Err(views::not_recorded(why));
    }
    let header_key = research_key(&faction.key);
    let mut header_val: Option<Value> = None;
    let mut members: Vec<(&str, Who)> = Vec::new();
    for row in 0..t.len() {
        if known_str(state, row, owner) != Some(faction.key.as_str()) || known_str(state, row, kind) != Some(RESEARCH_POOL) {
            continue;
        }
        let key = t.rows()[row].key.as_str();
        if key == header_key {
            header_val = match at.map(|c| t.cell(row, c)) {
                Some(Cell::Value(v)) => Some(v.clone()),
                _ => Some(Value::NotRecorded(reason(NO_RESEARCH_ROW))),
            };
            continue;
        }
        members.push((key, who(state, row)));
    }
    let base_val = match header_val {
        None => {
            if let Some(why) = status_refusal(state, UNLOCKS_STATUS_KEY, at) {
                return Err(views::not_recorded(why));
            }
            return Err(views::not_recorded(NO_RESEARCH_POOL));
        }
        Some(Value::NotApplicable(why)) => return Err(views::not_recorded(why.as_str().to_owned())),
        Some(Value::NotRecorded(why)) if members.is_empty() && why.as_str() == NO_RESEARCH_ROW => return Err(views::not_recorded(why.as_str().to_owned())),
        Some(v) => v,
    };
    let mut b = BarsBuilder::race(hour, "Scientist base", Format::Number(NumberFormat::new(2)));
    b.axis(AxisChoice::Off);
    let summary = format!("{} sharing", members.len());
    b.caption(faction.name, Some(&summary));
    b.section("sec:base", "Research Pool");
    let exact_base = exact_resource_readout(&base_val);
    let mut base_row = b.row(&header_key, Who::unpainted(known_text("Scientist base")), base_val);
    if let Some(readout) = exact_base {
        base_row = base_row.readout(readout);
    }
    let _ = base_row;
    if !members.is_empty() {
        b.section("sec:members", "Sharing Members");
        for (key, member_who) in members {
            b.row(key, member_who, Value::NotApplicable(reason(SHARING_NO_VALUE))).readout(Readout::of(known_text("Sharing")));
        }
    }
    b.build().map_err(views::not_built)
}

fn doctrine(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    let faction = match pick_faction(options, beside)? {
        Followed::Row(faction) => faction,
        Followed::Absent(why) => return Err(views::choices::not_here(&crate::faction_goals_table::FACTION_OPTION, &crate::faction_goals_table::named_absence(&why, options, beside))),
    };
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let (owner, kind, at) = (t.column(FACTION.key), t.column(POOL.key), t.column(AMOUNT.key));
    if let Some(why) = status_refusal(state, DOCTRINE_STATUS_KEY, at) {
        return Err(views::not_recorded(why));
    }
    let mut doctrines: Vec<(&str, Who)> = Vec::new();
    for row in 0..t.len() {
        if known_str(state, row, owner) != Some(faction.key.as_str()) || known_str(state, row, kind) != Some(DOCTRINE_POOL) {
            continue;
        }
        doctrines.push((t.rows()[row].key.as_str(), who(state, row)));
    }
    if doctrines.is_empty() {
        let why = faction.name.text().map(|name| format!("No member shares a doctrine with {}", name.as_str()));
        return no_pool(hour, DOCTRINES_LABEL, NO_DOCTRINES, why.as_deref());
    }
    let mut b = BarsBuilder::race(hour, DOCTRINES_LABEL, Format::Integer);
    b.axis(AxisChoice::Off);
    let summary = format!("{} {}", doctrines.len(), if doctrines.len() == 1 { "doctrine" } else { "doctrines" });
    b.caption(faction.name, Some(&summary));
    for (key, doc_who) in doctrines {
        b.row(key, doc_who, Value::NotApplicable(reason(DOCTRINE_NO_VALUE))).readout(Readout::of(known_text("Shared")));
    }
    b.build().map_err(views::not_built)
}

pub static RESEARCH_VIEW: View = View {
    kind: "faction-pooled-strength",
    view: "research",
    title: "Faction Pooled Strength",
    group: "Diplomacy",
    label: "Research",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    program: Program::Stamped(views::Stamped::Bars(research)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};

pub static DOCTRINE_VIEW: View = View {
    kind: "faction-pooled-strength",
    view: "doctrine",
    title: "Faction Pooled Strength",
    group: "Diplomacy",
    label: "Doctrine",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    program: Program::Stamped(views::Stamped::Bars(doctrine)),
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::fold::Facts;
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::{Names, Registration};
    use replay_data::rows::{
        CountryLinkRow, FactionDoctrineRow, FactionManpowerRow, FactionMemberRow, FactionResearchRow, FactionResourceRow, FactionRow, FactionUnlockRow, LexicalTokenRow, ReservedCountryNamingRow, ResourceDefinitionRow, TableId, TagNameRow,
    };
    use timeline::Span;
    use views::{Beside, OptionValue, Side};
    use widget_models::bars::col;
    use widget_data::model::RowKey;
    use widget_data::{Fixed, TextValue, Value};

    use super::*;
    use crate::faction_pools::RESEARCH_LOCKED;

    const SOLAR: u64 = 7_500_000_001;
    const LUNAR: u64 = 88;

    fn tag(slot: u32) -> String {
        format!("W{slot:02}")
    }

    fn campaign() -> Campaign {
        let recording = recording(1, |s, h| {
            let holders: Vec<_> = (0..4).map(|slot| holder(&tag(slot), slot, slot, 5500 + slot)).collect();
            snapshot(s, TableId::TagHolders, &holders);
            let tags: Vec<TagNameRow> = (0..4).map(|n| TagNameRow { number: n, tag: tag(n).into_bytes() }).collect();
            snapshot(s, TableId::TagNames, &tags);
            let links: Vec<CountryLinkRow> = (0..4).map(|slot| CountryLinkRow { id: 5500 + slot, canonical_slot: slot }).collect();
            snapshot(s, TableId::CountryLinks, &links);
            snapshot(s, TableId::Factions, &[FactionRow { id: SOLAR, name: b"Solar Pact".to_vec(), ..Default::default() }, FactionRow { id: LUNAR, name: b"Lunar Bloc".to_vec(), ..Default::default() }]);
            snapshot(
                s,
                TableId::FactionMembers,
                &[
                    FactionMemberRow { country: 5500, faction: SOLAR, ordinal: 0 },
                    FactionMemberRow { country: 5501, faction: SOLAR, ordinal: 1 },
                    FactionMemberRow { country: 5502, faction: LUNAR, ordinal: 0 },
                ],
            );
            snapshot(s, TableId::ResourceDefinitions, &[ResourceDefinitionRow { id: 1, token: 11, active: 1, factory_cost: 0 }]);
            let spelled = |token: u32, lit: &str| LexicalTokenRow { token, literal: lit.as_bytes().to_vec() };
            snapshot(s, TableId::LexicalTokens, &[spelled(11, "zz_ore"), spelled(31, "zz_doc_lance"), spelled(32, "zz_doc_unknown")]);
            snapshot(s, TableId::FactionUnlocks, &[FactionUnlockRow { faction: SOLAR, research: 1, manpower: 1 }, FactionUnlockRow { faction: LUNAR, research: 0, manpower: 1 }]);
            snapshot(s, TableId::ReservedCountryNaming, &[ReservedCountryNamingRow { tag: b"ZZR".to_vec(), ..Default::default() }]);
            snapshot(s, TableId::FactionManpower, &[FactionManpowerRow { faction: SOLAR, ordinal: 0, country: 5500, value: 500 }, FactionManpowerRow { faction: SOLAR, ordinal: 1, country: 0, value: 120 }]);
            if !(25..28).contains(&h) {
                snapshot(s, TableId::FactionResources, &[FactionResourceRow { faction: SOLAR, ordinal: 1, token: 11, raw: 100_000 }]);
            }
            if !(20..23).contains(&h) {
                snapshot(s, TableId::FactionResearch, &[FactionResearchRow { faction: SOLAR, ordinal: 0, scientist_base_raw: 250_000, countries: vec![5500, 5501], bonus_raw: 0 }]);
                snapshot(s, TableId::FactionDoctrine, &[FactionDoctrineRow { faction: SOLAR, ordinal: 0, token: 31 }, FactionDoctrineRow { faction: SOLAR, ordinal: 1, token: 32 }]);
            }
        });
        let mut names = Names::default();
        names.insert("zz_doc_lance", "Lance Doctrine");
        let facts = Facts { names: Arc::new(names), ..Facts::default() };
        Campaign { facts, recording, stretches: vec![(0, 0, 39)], span: Span::new(0, 39).unwrap(), witnessed: BTreeMap::new() }
    }

    #[test]
    fn faction_pooled_research_and_doctrine_views_render_sections_locks_and_missing_tables() {
        assert_eq!(RESEARCH_VIEW.hosted(), Ok(()));
        assert_eq!(DOCTRINE_VIEW.hosted(), Ok(()));
        assert_eq!((RESEARCH_VIEW.kind, RESEARCH_VIEW.view, RESEARCH_VIEW.label), ("faction-pooled-strength", "research", "Research"));
        assert_eq!((DOCTRINE_VIEW.kind, DOCTRINE_VIEW.view, DOCTRINE_VIEW.label), ("faction-pooled-strength", "doctrine", "Doctrine"));
        assert!(RESEARCH_VIEW.unbound(&RESEARCH_VIEW.options(Vec::new()).unwrap()).is_some());
        assert!(DOCTRINE_VIEW.unbound(&DOCTRINE_VIEW.options(Vec::new()).unwrap()).is_some());

        let camp = campaign();
        let reg = Registration::Chain(&crate::faction_pools::DATASET);
        let inst = FACTION_POOLS.instance(FACTION_POOLS.defaults());
        let pools = dataset_fixtures::states(&camp, reg, &inst);
        let members = dataset_fixtures::states(&camp, Registration::Chain(&crate::factions::DATASET), &FACTIONS.instance(FACTIONS.defaults()));

        let opt = |v: &'static View, who: &str| v.options(vec![("country".into(), OptionValue::Country(Some(Arc::from(who))))]).unwrap();
        let run = |v: &'static View, h: i32, who: &str| {
            let (Program::BarsAt(f) | Program::Stamped(views::Stamped::Bars(f))) = v.program else { panic!("bars") };
            let sides = [Side::Read(Arc::new(members[&h].clone()))];
            let beside = Beside::new(v.beside(), &sides);
            f(&opt(v, who), &pools[&h], &Population::default(), &beside, h)
        };

        let r10 = run(&RESEARCH_VIEW, 10, "W00").unwrap();
        let fk = crate::factions::key(SOLAR);
        let base_row = r10.rows.position(&RowKey::from(research_key(&fk).as_str())).unwrap();
        let val_col = r10.rows.column(col::VALUE).unwrap();
        assert_eq!(r10.rows.cell(base_row, val_col).value(), Some(&Value::known(Fixed::new(250_000, 5).unwrap())));
        let m0 = r10.rows.position(&RowKey::from(format!("{fk}/research#0").as_str())).unwrap();
        let m1 = r10.rows.position(&RowKey::from(format!("{fk}/research#1").as_str())).unwrap();
        let ro_col = r10.rows.column(col::READOUT).unwrap();
        let r_name_col = r10.rows.column(col::NAME).unwrap();
        assert_eq!(r10.rows.cell(m0, r_name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("W00"));
        assert_eq!(r10.rows.cell(m1, r_name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("W01"));
        assert_eq!(r10.rows.cell(m0, ro_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Sharing"));
        assert_eq!(run(&RESEARCH_VIEW, 10, "W02").unwrap_err(), views::not_recorded(RESEARCH_LOCKED), "locked research pool says so");
        assert!(run(&RESEARCH_VIEW, 21, "W00").unwrap_err().to_string().contains("research"), "unread FactionResearch refuses research view");

        let d10 = run(&DOCTRINE_VIEW, 10, "W00").unwrap();
        let name_col = d10.rows.column(col::NAME).unwrap();
        let d0 = d10.rows.position(&RowKey::from(format!("{fk}/doctrine#0").as_str())).unwrap();
        let d1 = d10.rows.position(&RowKey::from(format!("{fk}/doctrine#1").as_str())).unwrap();
        assert_eq!(d10.rows.cell(d0, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Lance Doctrine"));
        assert_eq!(d10.rows.cell(d1, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("zz_doc_unknown"), "unlocalised doctrine spelling falls back to its raw key");
        assert_eq!(run(&DOCTRINE_VIEW, 10, "W02").unwrap().spec.0.empty.as_ref().map(|e| e.label()), Some(NO_DOCTRINES), "a faction sharing no doctrines is an empty pool, not a missing reading");
        assert!(run(&DOCTRINE_VIEW, 21, "W00").unwrap_err().to_string().contains("doctrine"), "unread FactionDoctrine refuses doctrine view");

        let direct_run = |v: &'static View, h: i32, faction_id: u64| {
            let Program::Stamped(views::Stamped::Bars(f)) = v.program else { panic!("bars") };
            let sides = [Side::Read(Arc::new(members[&h].clone()))];
            let beside = Beside::new(v.beside(), &sides);
            let opts = v.options(vec![("faction".into(), OptionValue::Row(Some(Arc::from(crate::factions::key(faction_id)))))]).unwrap();
            assert!(v.unbound(&opts).is_none());
            f(&opts, &pools[&h], &Population::default(), &beside, h)
        };
        assert!(direct_run(&RESEARCH_VIEW, 10, SOLAR).is_ok(), "direct faction picker works on research view");
        assert!(direct_run(&DOCTRINE_VIEW, 10, SOLAR).is_ok(), "direct faction picker works on doctrine view");
        let mp26 = direct_run(&crate::faction_pooled_strength::MANPOWER_VIEW, 26, SOLAR).expect("missing FactionResources must not withhold manpower pool");
        let mp_names: Vec<&str> = (0..mp26.rows.len()).filter_map(|i| mp26.rows.cell(i, mp26.rows.column(col::NAME).unwrap()).text().and_then(TextValue::text).map(|t| t.as_str())).collect();
        assert!(mp_names.contains(&"ZZR"), "country zero contributor resolves via ReservedCountryNaming: {mp_names:?}");
        assert!(
            direct_run(&crate::faction_pooled_strength::RESOURCES_VIEW, 26, SOLAR).unwrap_err().to_string().contains("resources"),
            "missing FactionResources refuses only resources view"
        );
    }
}
