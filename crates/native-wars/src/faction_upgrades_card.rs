use dataset::rows::reason;
use dataset::{NAME, State};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Population, Program, Read, Side, View};
use widget_card::{CardBuilder, CardModel};
use widget_core::date::format_day;
use widget_core::model::{Cell, RowKey, Valid};
use widget_core::{Format, TextValue, Value};

use crate::faction_rules::{FACTION_RULES, RULE_SECTION, RULES_STATUS_KEY, SECTION, SINCE, SUBTITLE, UPGRADE_SECTION, UPGRADES_STATUS_KEY};
use crate::factions::{FACTION, FACTIONS, of_country};

pub const CHOOSE: &str = "Choose a country to see its faction's rules";
const NO_MEMBERS: &str = "This view reads who is in which faction (wars.factions), and it was not read";
const NO_NAME: &str = "The recording holds no name for this entry";
const NO_SINCE: &str = "When this rule or upgrade began was not recorded";
const READS: &[Read] = &[Read { dataset: &FACTION_RULES, params: &[] }, Read { dataset: &FACTIONS, params: &[] }];

fn text_cell(cell: &Cell, fallback: &str) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(fallback)),
    }
}

fn since_text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Value(value) => match value {
            Value::Pending(why) => TextValue::Pending(why.clone()),
            Value::NotApplicable(why) => TextValue::NotApplicable(why.clone()),
            Value::NotRecorded(why) => TextValue::NotRecorded(why.clone()),
            Value::Known(_) | Value::Zero | Value::Partial { .. } => match value.exact().and_then(|f| i32::try_from(f.trunc()).ok()) {
                Some(hour) => widget_card::named(&format!("since {}", format_day(hour))),
                None => TextValue::NotRecorded(value.reason().cloned().unwrap_or_else(|| reason(NO_SINCE))),
            },
        },
        _ => TextValue::NotRecorded(reason(NO_SINCE)),
    }
}

fn known_str(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(t)) => Some(t.as_str()),
        _ => None,
    }
}

fn status_reason(state: &State, key: &str, name_col: usize) -> Option<TextValue> {
    let pos = state.table.position(&RowKey::from(key))?;
    match state.table.cell(pos, name_col) {
        Cell::Text(tv) => Some(tv.clone()),
        _ => None,
    }
}

fn card(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, String> {
    let tag = options.country(COUNTRY.name).ok_or_else(|| CHOOSE.to_owned())?;
    let members = match beside.of(&FACTIONS) {
        Some(Side::Read(state)) => state.as_ref(),
        Some(Side::Without(why)) => return Err(why.to_string()),
        None => return Err(NO_MEMBERS.to_owned()),
    };
    let faction = of_country(members, tag)?.ok_or_else(|| format!("{tag} is in no faction at this hour"))?;
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let at = |k: &str| t.column(k).ok_or_else(|| format!("wars.faction-rules holds no {k} column"));
    let (fac_col, sec_col, name_col, sub_col, since_col) = (at(FACTION.key)?, at(SECTION.key)?, at(NAME.key)?, at(SUBTITLE.key)?, at(SINCE.key)?);

    let rules_unread = status_reason(state, RULES_STATUS_KEY, name_col);
    let upgrades_unread = status_reason(state, UPGRADES_STATUS_KEY, name_col);

    let mut rules: Vec<(&str, &[Cell])> = Vec::new();
    let mut upgrades: Vec<(&str, &[Cell])> = Vec::new();
    for row in t.rows() {
        if known_str(&row.cells[fac_col]) != Some(faction.faction.as_str()) {
            continue;
        }
        match known_str(&row.cells[sec_col]) {
            Some(RULE_SECTION) => rules.push((row.key.as_str(), &row.cells)),
            Some(UPGRADE_SECTION) => upgrades.push((row.key.as_str(), &row.cells)),
            _ => {}
        }
    }

    let mut b = CardBuilder::new(hour, "Since", Format::Integer);
    b.strong_titles();

    if let Some(why) = rules_unread {
        b.section("__rules", widget_card::named("Rules"));
        b.list("__rules-unread", None, Vec::new(), why);
    } else {
        b.section("__rules", widget_card::named("Rules")).tally(widget_card::named(&rules.len().to_string()));
        for (key, cells) in rules {
            b.item(key, text_cell(&cells[name_col], NO_NAME)).figure("Since", since_text(&cells[since_col]));
        }
    }

    if upgrades_unread.is_some() {
        b.section("__upgrades", widget_card::named("Upgrades"));
    } else {
        b.section("__upgrades", widget_card::named("Upgrades")).tally(widget_card::named(&upgrades.len().to_string()));
    }
    for (key, cells) in upgrades {
        let mut item = b.item(key, text_cell(&cells[name_col], NO_NAME)).figure("Since", since_text(&cells[since_col]));
        if let Cell::Text(sub) = &cells[sub_col] {
            item = item.sub(sub.clone());
        }
        let _ = item;
    }
    if let Some(why) = upgrades_unread {
        b.list("__upgrades-unread", None, Vec::new(), why);
    }

    b.build().map_err(|e| e.to_string())
}

pub static DEFAULT: View = View {
    kind: "faction-upgrades",
    view: "default",
    title: "Faction upgrades & rules",
    group: "Diplomacy",
    label: "Cards",
    family: Family::Card,
    reads: READS,
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Card(card)),
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::fold::Facts;
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::{Names, Registration};
    use replay_data::rows::{
        CountryLinkRow, FactionAccountOwnerRow, FactionAccountRow, FactionDoctrineRow, FactionMemberRow, FactionMinimumUpgradeRow, FactionProgramRow, FactionRow, FactionRuleRow, LexicalTokenRow, ProjectProgramRow, ProjectRow, TableId, TagNameRow,
    };
    use timeline::Span;
    use views::{Beside, OptionValue, Side};
    use widget_card::col;
    use widget_core::date::format_day;
    use widget_core::model::{Cell, RowKey};
    use widget_core::{TextValue, Value};

    use super::*;
    use crate::faction_rules::{DATASET, SINCE_BEFORE, SINCE_UNRECORDED};

    const CINDER: u64 = 8_000_000_001;
    const HOURS: u32 = 80;
    const CUTS: [i32; 2] = [20, 50];
    const PROG_REF: u64 = (10u64 << 32) | 1;

    fn tag(slot: u32) -> String {
        format!("U{slot:02}")
    }

    fn campaign() -> Campaign {
        let recording = recording(1, |s, h| {
            let holders: Vec<_> = (0..4).map(|slot| holder(&tag(slot), slot, slot, 4000 + slot)).collect();
            snapshot(s, TableId::TagHolders, &holders);
            let tags: Vec<TagNameRow> = (0..4).map(|n| TagNameRow { number: n, tag: tag(n).into_bytes() }).collect();
            snapshot(s, TableId::TagNames, &tags);
            let links: Vec<CountryLinkRow> = (0..4).map(|slot| CountryLinkRow { id: 4000 + slot, canonical_slot: slot }).collect();
            snapshot(s, TableId::CountryLinks, &links);
            snapshot(s, TableId::Factions, &[FactionRow { id: CINDER, name: b"Cinder League".to_vec(), ..Default::default() }]);
            snapshot(s, TableId::FactionMembers, &[FactionMemberRow { country: 4000, faction: CINDER, ordinal: 0 }, FactionMemberRow { country: 4001, faction: CINDER, ordinal: 1 }]);
            let spelled = |token: u32, lit: &str| LexicalTokenRow { token, literal: lit.as_bytes().to_vec() };
            snapshot(
                s,
                TableId::LexicalTokens,
                &[
                    spelled(101, "zz_rule_charter"),
                    spelled(102, "zz_rule_levy"),
                    spelled(103, "zz_doc_wave"),
                    spelled(104, "zz_grp_armor"),
                    spelled(105, "zz_upg_steel"),
                    spelled(106, "zz_upg_plate"),
                    spelled(107, "zz_proj_anvil"),
                ],
            );
            snapshot(
                s,
                TableId::ProjectPrograms,
                &[ProjectProgramRow { id: 10, owner: 4000, active_project: Some(7), ..Default::default() }],
            );
            snapshot(
                s,
                TableId::Projects,
                &[ProjectRow { owner: 4000, local_id: 7, definition_id: 107, program_reference: PROG_REF, ..Default::default() }],
            );

            if !(60..63).contains(&h) {
                let mut rules = vec![FactionRuleRow { faction: CINDER, ordinal: 0, token: 101 }];
                if h >= 10 {
                    rules.push(FactionRuleRow { faction: CINDER, ordinal: 1, token: 102 });
                }
                snapshot(s, TableId::FactionRules, &rules);
            }
            if !(65..67).contains(&h) {
                snapshot(s, TableId::FactionDoctrine, &[FactionDoctrineRow { faction: CINDER, ordinal: 0, token: 103 }]);
                snapshot(s, TableId::FactionPrograms, &[FactionProgramRow { faction: CINDER, ordinal: 0, reference: PROG_REF }]);
                snapshot(s, TableId::FactionMinimumUpgrades, &[FactionMinimumUpgradeRow { faction: CINDER, ordinal: 0, group: 104, token: 105 }]);
                snapshot(s, TableId::FactionAccountOwners, &[FactionAccountOwnerRow { account: 55, faction: CINDER, slot: 1, id: 4001, member: 1 }]);
                snapshot(
                    s,
                    TableId::FactionAccounts,
                    &[FactionAccountRow { account: 55, kind: 0, ordinal: 0, upgrade_groups: vec![104], upgrade_tokens: vec![106], ..Default::default() }],
                );
            }
        });
        let last = i32::try_from(HOURS).unwrap() - 1;
        let mut names = Names::default();
        names.insert("zz_rule_charter", "Iron Charter");
        names.insert("zz_rule_levy", "Joint Levy");
        names.insert("zz_doc_wave", "Wave Doctrine");
        names.insert("zz_proj_anvil", "Anvil Initiative");
        let facts = Facts { names: Arc::new(names), ..Facts::default() };
        Campaign { facts, recording, stretches: vec![(0, 0, 29), (0, 35, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
    }

    #[test]
    fn faction_rules_tracks_start_hours_gaps_and_partial_table_reads_and_is_pinned() {
        let camp = campaign();
        let registration = Registration::Chain(&DATASET);
        let instance = FACTION_RULES.instance(FACTION_RULES.defaults());
        let states = bake::testing::states(&camp, registration, &instance);

        let cell = |h: i32, row: &str, col_name: &str| {
            let t = &states[&h].table;
            t.cell(t.position(&RowKey::from(row)).unwrap(), t.column(col_name).unwrap()).clone()
        };
        let fk = crate::factions::key(CINDER);
        assert!(matches!(cell(5, &format!("{fk}/rule#0"), "since"), Cell::Value(Value::NotRecorded(why)) if why.as_str() == SINCE_BEFORE), "rule present at stretch start has no recorded start date");
        assert_eq!(cell(15, &format!("{fk}/rule#1"), "since"), Cell::Value(Value::known(widget_core::Fixed::from(10))), "rule enacted during a witnessed stretch keeps its exact hour");
        assert!(matches!(cell(40, &format!("{fk}/rule#0"), "since"), Cell::Value(Value::NotRecorded(why)) if why.as_str() == SINCE_BEFORE), "after a gap the fresh stretch starts again");
        assert!(matches!(cell(63, &format!("{fk}/rule#0"), "since"), Cell::Value(Value::NotRecorded(why)) if why.as_str() == SINCE_UNRECORDED), "rule seen after an unread rules stretch has no recorded start date");
        assert!(states[&61].table.position(&RowKey::from(RULES_STATUS_KEY)).is_some(), "unread rules emits rules status row while upgrades remain");
        assert!(states[&61].table.position(&RowKey::from(format!("{fk}/doctrine#0").as_str())).is_some());
        assert!(states[&65].table.position(&RowKey::from(UPGRADES_STATUS_KEY)).is_some(), "unread upgrades emits upgrades status row while rules remain");
        assert!(states[&65].table.position(&RowKey::from(format!("{fk}/rule#0").as_str())).is_some());

        bake::testing::check_dataset(&camp, registration, &instance, &CUTS).unwrap();
        bake::carried::check_dataset(&camp, registration, &instance, &CUTS).unwrap();
        bake::testing::check_dataset(&bake::testing::fixed_campaign(), registration, &instance, &[50, 120]).unwrap();
        bake::testing::assert_pin(&camp, registration, &instance, &CUTS, 1, "10167 bytes f5d26fbb1429cfd60c4e65f073521a39e154f41427a6e11b8aedc0a83768a247");
    }

    #[test]
    fn faction_upgrades_card_builds_rules_and_upgrades_sections_with_since_dates() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        assert_eq!((DEFAULT.kind, DEFAULT.view, DEFAULT.title, DEFAULT.group, DEFAULT.label), ("faction-upgrades", "default", "Faction upgrades & rules", "Diplomacy", "Cards"));
        assert!(DEFAULT.unbound(&DEFAULT.options(Vec::new()).unwrap()).is_some());

        let camp = campaign();
        let rules_states = bake::testing::states(&camp, Registration::Chain(&DATASET), &FACTION_RULES.instance(FACTION_RULES.defaults()));
        let fac_states = bake::testing::states(&camp, Registration::Chain(&crate::factions::DATASET), &FACTIONS.instance(FACTIONS.defaults()));

        let build = |h: i32, who: &str| {
            let sides = [Side::Read(Arc::new(fac_states[&h].clone()))];
            let beside = Beside::new(DEFAULT.beside(), &sides);
            let opts = DEFAULT.options(vec![("country".into(), OptionValue::Country(Some(Arc::from(who))))]).unwrap();
            card(&opts, &rules_states[&h], &Population::default(), &beside, h)
        };

        let m15 = build(15, "U00").unwrap();
        let fk = crate::factions::key(CINDER);
        fn at<'a>(m: &'a CardModel, key: &str, col_name: &str) -> &'a Cell {
            let row = m.rows.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key}"));
            m.rows.cell(row, m.rows.column(col_name).unwrap())
        }
        assert_eq!(at(&m15, &format!("{fk}/rule#0"), col::TITLE).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Iron Charter"));
        assert_eq!(at(&m15, &format!("{fk}/rule#1"), col::FIGURE).text().and_then(TextValue::text).map(|t| t.as_str()), Some(format!("since {}", format_day(10)).as_str()));
        assert_eq!(at(&m15, &format!("{fk}/doctrine#0"), col::SUB).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Shared doctrine"));
        assert_eq!(at(&m15, &format!("{fk}/programme#0"), col::SUB).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Shared programme"));
        assert!(matches!(at(&m15, &format!("{fk}/minimum#104"), col::TITLE), Cell::Text(TextValue::Partial { .. })), "upgrade without Facts.definitions reader is marked partial");
        assert!(m15.rows.position(&RowKey::from(format!("{fk}/member#55#1#104").as_str())).is_some(), "member upgrade is present");

        let m61 = build(61, "U00").unwrap();
        assert!(m61.rows.position(&RowKey::from("__rules-unread")).is_some(), "unread rules shows named list row");
        assert!(m61.rows.position(&RowKey::from(format!("{fk}/doctrine#0").as_str())).is_some(), "upgrades still show when rules are unread");

        assert_eq!(build(15, "U02").unwrap_err(), "U02 is in no faction at this hour");
    }
}
