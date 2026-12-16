use dataset::rows::reason;
use dataset::{NAME, State};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_models::card::{CardBuilder, CardModel, ItemLook};
use widget_data::date::format_day;
use widget_data::model::{Cell, RowKey, Valid};
use widget_data::{Bound, Format, Text, TextValue, Value};

use crate::faction_goals_table::FACTION_OPTION;
use crate::faction_pooled_strength::pick_faction;
use crate::faction_rules::{FACTION_RULES, HELD_BEFORE, RULE_SECTION, RULES_STATUS_KEY, SECTION, SINCE, SUBTITLE, UPGRADE_SECTION, UPGRADES_STATUS_KEY};
use crate::factions::{FACTION, FACTIONS};

pub const CHOOSE: &str = "Choose a country to see its faction's rules";
const NO_NAME: &str = "The recording holds no name for this entry";
const NO_SINCE: &str = "When this rule or upgrade began was not recorded";
pub const LEAD: &str = "__faction";
const UNNAMED_RULE: &str = "Unnamed Rule";
const UNNAMED_UPGRADE: &str = "Unnamed Upgrade";
const UNNAMED_PROJECT: &str = "Unnamed Project";
const BETWEEN: &str = " \u{00b7} ";
const READS: &[Read] = &[Read { dataset: &FACTION_RULES, params: &[] }, Read { dataset: &FACTIONS, params: &[] }, views::series::HOLDERS];
const OPTIONS: &[OptionSpec] = &[COUNTRY, FACTION_OPTION];

fn text_cell(cell: &Cell, fallback: &str) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(reason(fallback)),
    }
}

fn named_or(cell: &Cell, unnamed: &str) -> TextValue {
    match text_cell(cell, NO_NAME) {
        TextValue::NotRecorded(why) | TextValue::NotApplicable(why) => TextValue::Partial { text: Text::new(unnamed).expect("a fixed name"), reason: why, bound: Bound::Partial },
        other => other,
    }
}

fn since_hour(cell: &Cell) -> Option<i32> {
    match cell {
        Cell::Value(value) => value.exact().and_then(|f| i32::try_from(f.trunc()).ok()),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Began {
    since: usize,
    held_before: usize,
}

impl Began {
    fn held_before(self, cells: &[Cell]) -> bool {
        since_hour(&cells[self.held_before]) == Some(1)
    }

    fn said(self, cells: &[Cell]) -> Option<TextValue> {
        (!(self.held_before(cells) && since_hour(&cells[self.since]).is_some())).then(|| since_text(&cells[self.since]))
    }
}

struct Upgrade {
    key: String,
    title: TextValue,
    sub: Option<TextValue>,
    since: Option<TextValue>,
}

fn known_parts(cell: &Cell) -> Option<Vec<&str>> {
    cell.list()?.iter().map(|part| match part {
        TextValue::Known(t) => Some(t.as_str()),
        _ => None,
    }).collect()
}

fn subtitle(cell: &Cell) -> Option<TextValue> {
    let parts = cell.list()?;
    if let Some(why) = parts.iter().find_map(|part| match part {
        TextValue::Pending(why) => Some(why),
        _ => None,
    }) {
        return Some(TextValue::Pending(why.clone()));
    }
    let said: Vec<&str> = parts.iter().filter_map(|part| part.text().map(Text::as_str)).collect();
    let why = parts.iter().find_map(|part| match part {
        TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) => Some(reason.clone()),
        TextValue::Known(_) | TextValue::Pending(_) => None,
    });
    match (Text::new(said.join(BETWEEN)), why) {
        (Ok(text), None) => Some(TextValue::Known(text)),
        (Ok(text), Some(reason)) => Some(TextValue::Partial { text, reason, bound: Bound::Partial }),
        (Err(_), Some(why)) => Some(TextValue::NotRecorded(why)),
        (Err(_), None) => None,
    }
}

fn upgrades_of(rows: &[(&str, &[Cell])], name_col: usize, sub_col: usize, began: Began) -> Vec<Upgrade> {
    let mut entries: Vec<(Option<(String, String)>, Vec<usize>)> = Vec::new();
    for (at, (key, cells)) in rows.iter().enumerate() {
        let group = key.split_once("/member#").and_then(|(_, fields)| fields.rsplit('#').next());
        let same = match (group, known_str(&cells[name_col]), known_parts(&cells[sub_col]).as_deref()) {
            (Some(group), Some(name), Some([_, _])) => Some((name.to_owned(), group.to_owned())),
            _ => None,
        };
        match entries.iter_mut().find(|(seen, _)| same.is_some() && *seen == same) {
            Some((_, members)) => members.push(at),
            None => entries.push((same, vec![at])),
        }
    }
    entries
        .into_iter()
        .map(|(same, members)| {
            let (key, cells) = rows[members[0]];
            let unnamed = if key.contains("/programme#") { UNNAMED_PROJECT } else { UNNAMED_UPGRADE };
            let title = named_or(&cells[name_col], unnamed);
            let Some((name, _)) = same else {
                return Upgrade { key: key.to_owned(), title, sub: subtitle(&cells[sub_col]), since: began.said(cells) };
            };
            let split: Vec<(&str, &str)> = members.iter().filter_map(|&at| match known_parts(&rows[at].1[sub_col])?.as_slice() {
                [member, group] => Some((*member, *group)),
                _ => None,
            }).collect();
            let group = split.first().map(|(_, group)| *group).filter(|group| split.iter().all(|(_, g)| g == group));
            let mut words = split.iter().map(|(member, _)| *member).collect::<Vec<_>>().join(", ");
            if let Some(group) = group.filter(|group| *group != name) {
                words = format!("{words}{BETWEEN}{group}");
            }
            let earliest = members.iter().filter_map(|&at| Some((since_hour(&rows[at].1[began.since])?, rows[at].1))).min_by_key(|(hour, _)| *hour);
            let since = match (members.len(), earliest) {
                (1, _) | (_, None) => began.said(cells),
                (_, Some((_, first))) if began.held_before(first) => None,
                (_, Some((hour, _))) => Some(widget_models::card::named(&format_day(hour))),
            };
            Upgrade { key: key.to_owned(), title, sub: Some(widget_models::card::named(&words)), since }
        })
        .collect()
}

fn since_text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Value(value) => match value {
            Value::Pending(why) => TextValue::Pending(why.clone()),
            Value::NotApplicable(why) => TextValue::NotApplicable(why.clone()),
            Value::NotRecorded(why) => TextValue::NotRecorded(why.clone()),
            Value::Known(_) | Value::Zero | Value::Partial { .. } => match value.exact().and_then(|f| i32::try_from(f.trunc()).ok()) {
                Some(hour) => widget_models::card::named(&format_day(hour)),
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

fn card(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, views::Blocked> {
    let faction = match pick_faction(options, beside)? {
        views::Followed::Row(faction) => faction,
        views::Followed::Absent(_) => return Err(views::choices::not_here(&crate::faction_goals_table::FACTION_OPTION)),
    };
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let at = |k: &str| t.column(k).ok_or_else(|| format!("wars.faction-rules holds no {k} column"));
    let (fac_col, sec_col, name_col, sub_col) = (at(FACTION.key).map_err(views::not_recorded)?, at(SECTION.key).map_err(views::not_recorded)?, at(NAME.key).map_err(views::not_recorded)?, at(SUBTITLE.key).map_err(views::not_recorded)?);
    let began = Began { since: at(SINCE.key).map_err(views::not_recorded)?, held_before: at(HELD_BEFORE.key).map_err(views::not_recorded)? };

    let rules_unread = status_reason(state, RULES_STATUS_KEY, name_col);
    let upgrades_unread = status_reason(state, UPGRADES_STATUS_KEY, name_col);

    let mut rules: Vec<(&str, &[Cell])> = Vec::new();
    let mut upgrades: Vec<(&str, &[Cell])> = Vec::new();
    for row in t.rows() {
        if known_str(&row.cells[fac_col]) != Some(faction.key.as_str()) {
            continue;
        }
        match known_str(&row.cells[sec_col]) {
            Some(RULE_SECTION) => rules.push((row.key.as_str(), &row.cells)),
            Some(UPGRADE_SECTION) => upgrades.push((row.key.as_str(), &row.cells)),
            _ => {}
        }
    }

    let mut b = CardBuilder::new(hour, "Since", Format::Integer);
    let members: Vec<(String, TextValue, Option<widget_data::Art>)> = match beside.of(&FACTIONS) {
        Some(Side::Read(m)) if m.missing.is_none() => {
            let t = &m.table;
            let (fc, nc, ac) = (t.column(FACTION.key), t.column(NAME.key), t.column(dataset::ART.key));
            (0..t.len())
                .filter(|&r| fc.and_then(|c| known_str(t.cell(r, c))) == Some(faction.key.as_str()))
                .map(|r| (t.rows()[r].key.as_str().to_owned(), nc.map_or_else(|| TextValue::NotRecorded(reason(NO_NAME)), |c| text_cell(t.cell(r, c), NO_NAME)), ac.and_then(|c| t.cell(r, c).art().cloned())))
                .collect()
        }
        _ => Vec::new(),
    };
    let count = widget_data::format::counted(members.len(), "Member", "Members");
    let _ = b.item(LEAD, faction.name).look(ItemLook::Lead).sub(widget_models::card::named(&count));
    for (tag, name, art) in members {
        let mut item = b.item(&format!("member:{tag}"), name).look(ItemLook::Mark);
        if let Some(art) = art {
            item = item.flag(art);
        }
        let _ = item;
    }

    if let Some(why) = rules_unread {
        b.section("__rules", widget_models::card::named("Rules"));
        b.list("__rules-unread", None, Vec::new(), why);
    } else {
        b.section("__rules", widget_models::card::named("Rules")).tally(widget_models::card::named(&rules.len().to_string()));
        for (key, cells) in rules {
            let item = b.item(key, named_or(&cells[name_col], UNNAMED_RULE));
            if let Some(since) = began.said(cells) {
                item.figure_led("Since", since);
            }
        }
    }

    let upgrades = upgrades_of(&upgrades, name_col, sub_col, began);
    if upgrades_unread.is_some() {
        b.section("__upgrades", widget_models::card::named("Upgrades"));
    } else {
        b.section("__upgrades", widget_models::card::named("Upgrades")).tally(widget_models::card::named(&upgrades.len().to_string()));
    }
    for upgrade in upgrades {
        let mut item = b.item(&upgrade.key, upgrade.title);
        if let Some(since) = upgrade.since {
            item = item.figure_led("Since", since);
        }
        if let Some(sub) = upgrade.sub {
            item = item.sub(sub);
        }
        let _ = item;
    }
    if let Some(why) = upgrades_unread {
        b.list("__upgrades-unread", None, Vec::new(), why);
    }

    b.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "faction-upgrades",
    view: "default",
    title: "Faction Upgrades & Rules",
    group: "Diplomacy",
    label: "Cards",
    family: Family::Card,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Card(card)),
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::definitions::{
        Decision, DefinitionSource, Definitions, DoctrineFolderInfo, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, SpecialProjectInfo, TokenOf,
    };
    use dataset::fold::Facts;
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::{Names, Registration};
    use replay_data::rows::{
        CountryLinkRow, FactionAccountOwnerRow, FactionAccountRow, FactionDoctrineRow, FactionMemberRow, FactionMinimumUpgradeRow, FactionProgramRow, FactionRow, FactionRuleRow, LexicalTokenRow, ProjectProgramRow, ProjectRow, TableId, TagNameRow,
    };
    use timeline::Span;
    use views::{Beside, OptionValue, Side};
    use widget_models::card::col;
    use widget_data::date::format_day;
    use widget_data::model::{Cell, RowKey};
    use widget_data::{TextValue, Value};

    use super::*;
    use crate::faction_rules::{DATASET, SINCE_UNRECORDED};

    struct UpgradeDefs(Option<i32>);

    impl DefinitionSource for UpgradeDefs {
        fn game_start(&self) -> Result<i32, String> {
            self.0.ok_or_else(|| "NGame.START_DATE is not defined".to_owned())
        }

        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn doctrine_folder(&self, token: &str) -> Result<Option<DoctrineFolderInfo>, String> {
            Ok((token == "zz_doc_wave").then(|| DoctrineFolderInfo { name_key: Ok(Some("ZZ_DOC_WAVE_TITLE".to_owned())), icon: Ok(None) }))
        }
        fn special_project(&self, token: &str, tag: Option<&str>) -> Result<Option<SpecialProjectInfo>, String> {
            Ok((token == "zz_proj_anvil").then(|| SpecialProjectInfo {
                name_key: if tag == Some("U00") { "U00_ZZ_PROJ_ANVIL" } else { "zz_proj_anvil" }.to_owned(),
                specialization: None,
                specialization_key: Ok(None),
                icon: Ok(None),
            }))
        }
        fn faction_upgrade_name_key(&self, token: &str) -> Result<Option<String>, String> {
            match token {
                "zz_upg_steel" => Ok(Some("ZZ_UPG_STEEL_NAME".to_owned())),
                "zz_upg_plate" => Ok(Some("ZZ_UPG_PLATE_NAME".to_owned())),
                _ => Ok(None),
            }
        }
        fn faction_upgrade_group_name_key(&self, token: &str) -> Result<Option<String>, String> {
            Ok((token == "zz_grp_armor").then(|| "ZZ_GRP_ARMOR_NAME".to_owned()))
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"syn-faction-upgrade-defs");
        }
    }

    const CINDER: u64 = 8_000_000_001;
    const HOURS: u32 = 80;
    const PROG_REF: u64 = (10u64 << 32) | 1;

    fn tag(slot: u32) -> String {
        format!("U{slot:02}")
    }

    fn campaign() -> Campaign {
        campaign_with(None)
    }

    fn write_hour(s: &mut replay_journal::synthetic::Synthetic, h: u32, second_minimum_first: Option<bool>) {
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
            let first = FactionMinimumUpgradeRow { faction: CINDER, ordinal: 0, group: 104, token: 105 };
            let minimums = match second_minimum_first {
                None => vec![first],
                Some(second_first) => {
                    let second = FactionMinimumUpgradeRow { faction: CINDER, ordinal: 1, group: 104, token: 106 };
                    match (h < 3, second_first) {
                        (true, true) => vec![second],
                        (true, false) => vec![first],
                        (false, _) => vec![first, second],
                    }
                }
            };
            snapshot(s, TableId::FactionMinimumUpgrades, &minimums);
            snapshot(s, TableId::FactionAccountOwners, &[FactionAccountOwnerRow { account: 55, faction: CINDER, slot: 1, id: 4001, member: 1 }]);
            snapshot(
                s,
                TableId::FactionAccounts,
                &[FactionAccountRow { account: 55, kind: 0, ordinal: 0, upgrade_groups: vec![104], upgrade_tokens: vec![106], ..Default::default() }],
            );
        }
    }

    fn campaign_with(second_minimum_first: Option<bool>) -> Campaign {
        let recording = recording(1, |s, h| write_hour(s, h, second_minimum_first));
        let last = i32::try_from(HOURS).unwrap() - 1;
        let mut names = Names::default();
        names.insert("zz_rule_charter", "Iron Charter");
        names.insert("zz_rule_levy", "Joint Levy");
        names.insert("ZZ_DOC_WAVE_TITLE", "Wave Doctrine");
        names.insert("U00_ZZ_PROJ_ANVIL", "Vanguard Anvil Initiative");
        names.insert("zz_proj_anvil", "Anvil Initiative");
        names.insert("ZZ_UPG_STEEL_NAME", "Hardened Steel");
        names.insert("ZZ_UPG_PLATE_NAME", "Composite Plate");
        names.insert("ZZ_GRP_ARMOR_NAME", "Armor Corps");
        let facts = Facts { names: Arc::new(names), definitions: Arc::new(Definitions::with_source(Arc::new(UpgradeDefs(None)))), ..Facts::default() };
        let first = if second_minimum_first.is_some() { 5 } else { 0 };
        Campaign { facts, recording, stretches: vec![(0, first, 29), (0, 35, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
    }

    #[test]
    fn faction_rules_show_a_factions_minimum_for_a_group_from_its_lowest_ordinal_whichever_storage_holds_first() {
        let rules = |second_first: bool| dataset_fixtures::states(&campaign_with(Some(second_first)), Registration::Chain(&crate::faction_rules::DATASET), &crate::faction_rules::FACTION_RULES.instance(crate::faction_rules::FACTION_RULES.defaults()));
        let (first_stored, second_stored) = (rules(false), rules(true));
        for (hour, state) in &first_stored {
            assert!(Some(state) == second_stored.get(hour), "hour {hour}: the same minimum rows stored in another order show another minimum");
        }
    }

    #[test]
    fn faction_rules_tracks_start_hours_gaps_and_partial_table_reads_and_is_pinned() {
        let mut camp = campaign();
        let identities = Arc::make_mut(&mut camp.facts.identities);
        identities.known(camp.span.first(), camp.span.last());
        for (slot, name) in [(1, "Member"), (2, "Other")] {
            let name = TextValue::Known(widget_data::Text::new(name).unwrap());
            identities.push_slot("U01", slot, 0, dataset::Identity { name, paint: widget_data::model::Paint::Series(0), art: None });
        }
        let registration = Registration::Chain(&DATASET);
        let instance = FACTION_RULES.instance(FACTION_RULES.defaults());
        let states = dataset_fixtures::states(&camp, registration, &instance);

        let cell = |h: i32, row: &str, col_name: &str| {
            let t = &states[&h].table;
            t.cell(t.position(&RowKey::from(row)).unwrap(), t.column(col_name).unwrap()).clone()
        };
        let fk = crate::factions::key(CINDER);
        let member = format!("{fk}/member#55#1#104");
        let (_, _, keys) = dataset_fixtures::keyed_states(&camp, registration, &instance).into_iter().find(|(hour, ..)| *hour == 15).unwrap();
        let Some(dataset::keyed::Named::Cells(named)) = crate::faction_rules::named(&camp.facts, &member, keys.get(&member), 15) else { panic!("missing member label") };
        let part = |said: &str| TextValue::Known(widget_data::Text::new(said).unwrap());
        assert_eq!(named[1], Cell::List([part("Member"), part("Armor Corps")].into()), "a member's subtitle carries the member and its upgrade group as parts");
        assert_eq!(named[1], cell(15, &member, "subtitle"));
        let held_from_start = Cell::Value(Value::known(widget_data::Fixed::from(0)));
        assert_eq!(cell(5, &format!("{fk}/rule#0"), "since"), held_from_start, "a rule held when the recording began is held since the recording's first hour");
        assert_eq!(cell(15, &format!("{fk}/rule#1"), "since"), Cell::Value(Value::known(widget_data::Fixed::from(10))), "rule enacted during a witnessed stretch keeps its exact hour");
        assert_eq!(cell(40, &format!("{fk}/rule#0"), "since"), held_from_start, "a rule held on both sides of a gap keeps its start: the gap is not where it began");
        let held_before = |h: i32, row: &str| cell(h, &format!("{fk}/{row}"), "held-before") == Cell::Value(Value::known(widget_data::Fixed::from(1)));
        assert!(held_before(5, "rule#0") && held_before(40, "rule#0"), "a rule held when the recording began was held before its since hour, and stays so across a gap it is held on both sides of");
        assert!(!held_before(15, "rule#1"), "a rule seen enacted was not");
        assert!(held_before(63, "rule#0"), "and so is one first seen after an unread stretch, whose start was not seen");
        assert!(matches!(cell(63, &format!("{fk}/rule#0"), "since"), Cell::Value(Value::NotRecorded(why)) if why.as_str() == SINCE_UNRECORDED), "rule seen after an unread rules stretch has no recorded start date");
        assert!(states[&61].table.position(&RowKey::from(RULES_STATUS_KEY)).is_some(), "unread rules emits rules status row while upgrades remain");
        assert!(states[&61].table.position(&RowKey::from(format!("{fk}/doctrine#0").as_str())).is_some());
        assert!(states[&65].table.position(&RowKey::from(UPGRADES_STATUS_KEY)).is_some(), "unread upgrades emits upgrades status row while rules remain");
        assert!(states[&65].table.position(&RowKey::from(format!("{fk}/rule#0").as_str())).is_some());

        dataset_fixtures::shapes::property(&camp, registration, &instance, 16).unwrap();

        let started = Campaign { facts: Facts { definitions: Arc::new(Definitions::with_source(Arc::new(UpgradeDefs(Some(0))))), ..camp.facts }, ..campaign() };
        let states = dataset_fixtures::states(&started, registration, &instance);
        let since = |h: i32, row: &str| {
            let t = &states[&h].table;
            t.cell(t.position(&RowKey::from(row)).unwrap(), t.column("since").unwrap()).clone()
        };
        assert_eq!(since(5, &format!("{fk}/rule#0")), Cell::Value(Value::known(widget_data::Fixed::from(0))), "a rule held at the game's first hour, NGame.START_DATE, was held from it: nothing precedes it");
        assert_eq!(since(40, &format!("{fk}/rule#0")), Cell::Value(Value::known(widget_data::Fixed::from(0))), "a rule held from the game's first hour and on both sides of a gap still began then");
    }

    #[test]
    fn faction_rules_carry_a_start_hour_across_a_load() {
        let mut camp = campaign();
        camp.recording = dataset::testing::recording_runs(&[(0, 30), (30, HOURS - 30)], |s, run, at| write_hour(s, run * 30 + at, None));
        camp.stretches = vec![(0, 0, 29), (1, 30, i32::try_from(HOURS).unwrap() - 1)];
        let states = dataset_fixtures::states(&camp, Registration::Chain(&DATASET), &FACTION_RULES.instance(FACTION_RULES.defaults()));
        let since = |h: i32, row: &str| {
            let t = &states[&h].table;
            t.cell(t.position(&RowKey::from(row)).unwrap(), t.column("since").unwrap()).clone()
        };
        let fk = crate::factions::key(CINDER);
        assert_eq!(since(40, &format!("{fk}/rule#1")), Cell::Value(Value::known(widget_data::Fixed::from(10))), "a rule enacted before a load that missed no hours keeps its start hour after it");
        assert_eq!(since(40, &format!("{fk}/rule#0")), Cell::Value(Value::known(widget_data::Fixed::from(0))), "one held when the branch began is held since its first hour, and a load carries it");
    }

    #[test]
    fn member_contributions_of_one_upgrade_read_as_one_row_naming_each_member_and_an_unnamed_project_is_named() {
        let known = |s: &str| TextValue::Known(widget_data::Text::new(s).unwrap());
        let text = |s: &str| Cell::Text(known(s));
        let parts = |said: &[&str]| Cell::List(said.iter().map(|s| known(s)).collect());
        let hour = |h: i64| Cell::Value(Value::known(widget_data::Fixed::from(h)));
        let (seen, before) = (hour(0), hour(1));
        let rows: Vec<(String, Vec<Cell>)> = vec![
            ("f/programme#0".to_owned(), vec![Cell::Text(TextValue::NotRecorded(dataset::rows::reason("The project has no name"))), parts(&["Shared programme"]), hour(30), seen.clone()]),
            ("f/member#1#1#9".to_owned(), vec![text("Manpower Contribution"), parts(&["Aldenmark", "Manpower Contribution"]), hour(20), seen.clone()]),
            ("f/member#2#2#9".to_owned(), vec![text("Manpower Contribution"), parts(&["Bexmark", "Manpower Contribution"]), hour(5), seen.clone()]),
            ("f/member#3#3#8".to_owned(), vec![text("Plate"), parts(&["Corvia \u{b7} Vale", "Armor Corps"]), hour(7), before.clone()]),
            ("f/member#4#4#8".to_owned(), vec![text("Plate"), Cell::List([known("Dunmark"), TextValue::Partial { text: widget_data::Text::new("Upgrade group not recorded").unwrap(), reason: dataset::rows::reason("Unread"), bound: widget_data::Bound::Partial }].into()), hour(9), seen.clone()]),
            ("f/member#5#5#7".to_owned(), vec![text("Rails"), parts(&["Eskar", "Logistics"]), hour(0), before]),
            ("f/member#6#6#7".to_owned(), vec![text("Rails"), parts(&["Fenmark", "Logistics"]), hour(12), seen]),
        ];
        let borrowed: Vec<(&str, &[Cell])> = rows.iter().map(|(k, c)| (k.as_str(), c.as_slice())).collect();
        let shown = upgrades_of(&borrowed, 0, 1, Began { since: 2, held_before: 3 });
        let read = |t: &TextValue| t.text().map(|t| t.as_str().to_owned());
        assert_eq!(shown.iter().map(|u| u.key.as_str()).collect::<Vec<_>>(), ["f/programme#0", "f/member#1#1#9", "f/member#3#3#8", "f/member#4#4#8", "f/member#5#5#7"], "two members' Manpower Contribution read as one row");
        assert!(matches!(&shown[0].title, TextValue::Partial { text, .. } if text.as_str() == UNNAMED_PROJECT), "an unnamed project takes a named fallback, never a dash");
        assert_eq!(shown[1].sub.as_ref().and_then(read).as_deref(), Some("Aldenmark, Bexmark"), "naming each member once, without repeating the upgrade's own name");
        assert_eq!(shown[1].since.as_ref().and_then(read).as_deref(), Some(format_day(5).as_str()), "since the first member took it");
        assert_eq!(shown[2].since, None, "an upgrade already held when the recording first read it gives no Since: that day is not when it was taken");
        assert_eq!(shown[4].since, None, "nor does a shared one whose first member held it before the recording began, though a later member's day is known");
        assert_eq!(shown[2].sub.as_ref().and_then(read).as_deref(), Some("Corvia \u{b7} Vale \u{b7} Armor Corps"), "a group named apart from its upgrade keeps its name, and a member's own name is never cut at its words");
        assert!(matches!(&shown[3].sub, Some(TextValue::Partial { text, .. }) if text.as_str() == "Dunmark \u{b7} Upgrade group not recorded"), "a part with a reason leaves the subtitle partial and its row apart: {:?}", shown[3].sub);
        assert_eq!(shown[0].sub.as_ref().and_then(read).as_deref(), Some("Shared programme"));
    }

    #[test]
    fn faction_upgrades_card_builds_rules_and_upgrades_sections_with_since_dates() {
        assert_eq!(DEFAULT.hosted(), Ok(()));
        assert_eq!((DEFAULT.kind, DEFAULT.view, DEFAULT.title, DEFAULT.group, DEFAULT.label), ("faction-upgrades", "default", "Faction Upgrades & Rules", "Diplomacy", "Cards"));
        assert!(DEFAULT.unbound(&DEFAULT.options(Vec::new()).unwrap()).is_some());

        let camp = campaign();
        let rules_states = dataset_fixtures::states(&camp, Registration::Chain(&DATASET), &FACTION_RULES.instance(FACTION_RULES.defaults()));
        let fac_states = dataset_fixtures::states(&camp, Registration::Chain(&crate::factions::DATASET), &FACTIONS.instance(FACTIONS.defaults()));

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
        assert_eq!(at(&m15, &format!("{fk}/rule#0"), col::FIGURE), &Cell::Empty, "a rule held when the recording began gives no Since, which would only name the recording's first day");
        assert_eq!(at(&m15, &format!("{fk}/rule#1"), col::FIGURE).text().and_then(TextValue::text).map(|t| t.as_str()), Some(format_day(10).as_str()));
        assert_eq!(at(&m15, &format!("{fk}/rule#1"), col::FIGURE_LED), &Cell::Int(1), "the card says Since before the day, as a figure its label leads");
        assert_eq!(m15.rows.rows().first().map(|r| r.key.as_str()), Some(LEAD), "the faction leads the card");
        assert_eq!(at(&m15, LEAD, col::LOOK), &Cell::Int(widget_models::card::ItemLook::Lead.code()));
        let members: Vec<&str> = m15.rows.rows().iter().map(|r| r.key.as_str()).filter(|k| k.starts_with("member:")).collect();
        assert!(!members.is_empty(), "with its member flags");
        let said = at(&m15, LEAD, col::SUB).text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
        assert!(said.as_deref().is_some_and(|s| s == format!("{} Members", members.len()) || (members.len() == 1 && s == "1 Member")), "and how many members it has: {said:?}");
        assert_eq!(at(&m15, &format!("{fk}/doctrine#0"), col::TITLE).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Wave Doctrine"));
        assert_eq!(at(&m15, &format!("{fk}/doctrine#0"), col::SUB).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Shared doctrine"));
        assert_eq!(at(&m15, &format!("{fk}/programme#0"), col::TITLE).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Vanguard Anvil Initiative"));
        assert_eq!(at(&m15, &format!("{fk}/programme#0"), col::SUB).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Shared programme"));
        assert_eq!(at(&m15, &format!("{fk}/minimum#104"), col::TITLE).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Hardened Steel"));
        assert_eq!(at(&m15, &format!("{fk}/minimum#104"), col::SUB).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Faction minimum \u{00b7} Armor Corps"));
        assert_eq!(at(&m15, &format!("{fk}/member#55#1#104"), col::TITLE).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Composite Plate"));

        let sides15 = [Side::Read(Arc::new(fac_states[&15].clone()))];
        let beside15 = Beside::new(DEFAULT.beside(), &sides15);
        let direct_opts = DEFAULT.options(vec![("faction".into(), OptionValue::Row(Some(Arc::from(fk.as_str()))))]).unwrap();
        assert!(DEFAULT.unbound(&direct_opts).is_none(), "direct faction picker needs no country");
        assert!(card(&direct_opts, &rules_states[&15], &Population::default(), &beside15, 15).is_ok());

        let m61 = build(61, "U00").unwrap();
        assert!(m61.rows.position(&RowKey::from("__rules-unread")).is_some(), "unread rules shows named list row");
        assert!(m61.rows.position(&RowKey::from(format!("{fk}/doctrine#0").as_str())).is_some(), "upgrades still show when rules are unread");

        assert!(build(15, "U02").is_ok(), "a country in no faction shows the largest faction rather than asking for one");
    }
}
