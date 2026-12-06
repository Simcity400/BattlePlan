use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Idea, LeaderTrait, Operation, TokenOf};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Arg, Facts, Identities, Identity, NameSource, Names, Registration, State};
use native_intelligence::operative_pairs::{self, PAIRS};
use native_intelligence::operatives::{self, OPERATIVES};
use native_intelligence::{operatives_roster, who_spies_on_whom};
use replay_data::rows::{
    CharacterOperativeRow, CharacterPortrait, CharacterPortraitRow, LexicalTokenRow, OperationRow, OperativeMembershipRow, PORTRAIT_LARGE, Recorded, TableId, TagHolderRow, TagNameRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program};
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Bound, Direction, Fixed, Text, TextValue, Value};

const MISSION: u32 = 3;
const OPERATION: u32 = 4;

fn identities() -> Identities {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (tag, name, index) in [("KRR", "Korr Republic", 0), ("QRR", "Qorr Commonwealth", 1), ("MNN", "Menn Directorate", 2), ("PQQ", "Peqq Freeholds", 3)] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    identities
}

struct OpNames;

impl NameSource for OpNames {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok(match key {
            "OPERATIVE_MISSION_BUILD_INTEL_NETWORK_TITLE" => Some("Weave the Web".to_owned()),
            "OPERATIVE_HARMED_IN_MISSION" => Some("Lying Low".to_owned()),
            "ZZ_OPERATIVE_KEY" => Some("Quill Marrow".to_owned()),
            "zz_trait_sharp" => Some("Sharp Eye".to_owned()),
            "zz_trait_silent" => Some("Silent Step".to_owned()),
            "zz_op_heist" => Some("Vault Heist".to_owned()),
            "OPERATIVE_CAPTURED_BY" => Some("Held by $CAPTURER$".to_owned()),
            "DURATION_DAYS" => Some("$NUM$ days".to_owned()),
            _ => None,
        })
    }

    fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        if args.is_empty() {
            return self.lookup(key);
        }
        match key {
            "OPERATIVE_CAPTURED_BY" => {
                let capturer = args.iter().find_map(|(k, v)| match (*k, *v) {
                    ("CAPTURER", Arg::Text(s)) => Some(s),
                    _ => None,
                });
                Ok(capturer.map(|s| format!("Held by {s}")))
            }
            "LEADER_SKILL_WITH_PROGRESS" => {
                let skill = args.iter().find_map(|(k, v)| match (*k, *v) {
                    ("SKILL", Arg::Int(n)) => Some(n),
                    _ => None,
                });
                let progress = args.iter().find_map(|(k, v)| match (*k, *v) {
                    ("PROGRESS", Arg::Fixed5(n)) => Some(n),
                    _ => None,
                });
                Ok(skill.zip(progress).map(|(s, p)| format!("Level {s}, {p} toward the next")))
            }
            "LEADER_SKILL_AT_CAP" => Ok(args.iter().find_map(|(k, v)| match (*k, *v) {
                ("SKILL", Arg::Int(n)) => Some(format!("Level {n}, the highest")),
                _ => None,
            })),
            "DURATION_DAYS" => {
                let num = args.iter().find_map(|(k, v)| match (*k, *v) {
                    ("NUM", Arg::Int(n)) => Some(n),
                    _ => None,
                });
                Ok(num.map(|n| format!("{n} days")))
            }
            _ => Ok(None),
        }
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"native-intelligence-operatives-names-v2");
    }
}

struct OpDefs;

impl DefinitionSource for OpDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, _: &str) -> Result<Option<Decision>, String> {
        Ok(None)
    }

    fn focus(&self, _: &str) -> Result<Option<Focus>, String> {
        Ok(None)
    }

    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, ordinal: u32) -> Result<Option<LeaderTrait>, String> {
        Ok(match ordinal {
            1 => Some(LeaderTrait { token: "zz_trait_sharp".to_owned(), sprite: None }),
            2 => Some(LeaderTrait { token: "zz_trait_silent".to_owned(), sprite: None }),
            _ => None,
        })
    }

    fn operation(&self, token: &str) -> Result<Option<Operation>, String> {
        Ok(match token {
            "zz_op_heist" => Some(Operation { name_key: "zz_op_heist".to_owned(), icon: None }),
            _ => None,
        })
    }

    fn leader_skill_cost(&self, skill: i32, category: i32) -> Result<Option<i32>, String> {
        match (skill, category) {
            (_, c) if c != 3 => Err(format!("Category {c} is not an operative's")),
            (1..=4, _) => Ok(Some(skill * 100)),
            (5, _) => Ok(None),
            _ => Err(format!("Skill {skill} has no recorded level")),
        }
    }

    fn define_i32(&self, section: &str, name: &str) -> Result<i32, String> {
        match (section, name) {
            ("NOperatives", "OPERATIVE_CAPTURE_DURATION_IN_DAYS") => Ok(47),
            _ => Err(format!("Define {section}.{name} is absent from synthetic test definitions")),
        }
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"native-intelligence-operatives-defs-v2");
    }
}

fn names() -> Names {
    Names::with_source(Arc::new(OpNames))
}

struct Op {
    id: u64,
    roster: u32,
    kind: u8,
    owner: u32,
    assignment: u32,
    skill: Option<i32>,
    capturer: u32,
    captured_hour: i32,
    variant: Option<u32>,
    target: Recorded<Option<u32>>,
    operation: Recorded<Option<u64>>,
    name: &'static [u8],
    cooldown: Option<u32>,
    experience: i64,
    cooldown_end: Option<i32>,
}

impl Op {
    fn row(&self) -> OperativeMembershipRow {
        OperativeMembershipRow {
            id: self.id,
            owner_country: self.owner,
            roster_country: self.roster,
            roster_kind: self.kind,
            assignment: self.assignment,
            skill: self.skill,
            capturer_country: self.capturer,
            captured_hour: self.captured_hour,
            action_variant: self.variant,
            target_country: self.target.clone(),
            operation: self.operation.clone(),
            name: Recorded::Value(self.name.to_vec()),
            cooldown_kind: Recorded::Value(self.cooldown),
            experience_raw: self.experience,
            cooldown_start_hour: Recorded::Value(self.cooldown_end.map(|end| end - 72)),
            cooldown_end_hour: Recorded::Value(self.cooldown_end),
            ..Default::default()
        }
    }
}

fn op(id: u64, roster: u32, assignment: u32, name: &'static [u8]) -> Op {
    Op {
        id,
        roster,
        kind: 0,
        owner: roster,
        assignment,
        skill: Some(1),
        capturer: 0,
        captured_hour: 0,
        variant: None,
        target: Recorded::Value(None),
        operation: Recorded::Value(None),
        name,
        cooldown: None,
        experience: 0,
        cooldown_end: None,
    }
}

fn members(hour: u32) -> Vec<OperativeMembershipRow> {
    rows_of(ops(hour).into_iter())
}

fn pair_members(hour: u32) -> Vec<OperativeMembershipRow> {
    let more = [
        Op { variant: Some(1), target: Recorded::Value(None), ..op(12, 100, MISSION, b"Dim Crow") },
        Op { variant: Some(1), target: Recorded::NotRecorded, ..op(13, 100, MISSION, b"Mute Stoat") },
        Op { variant: Some(1), target: Recorded::Value(Some(999)), ..op(14, 102, MISSION, b"Far Heron") },
    ];
    rows_of(ops(hour).into_iter().chain(more))
}

fn rows_of(ops: impl Iterator<Item = Op>) -> Vec<OperativeMembershipRow> {
    let mut rows: Vec<OperativeMembershipRow> = ops.map(|o| o.row()).collect();
    rows.sort_by_key(|r| (u128::from(r.id) << 40) | (u128::from(r.roster_country) << 8) | u128::from(r.roster_kind));
    rows
}

fn ops(hour: u32) -> [Op; 11] {
    [
        Op { skill: Some(if hour >= 6 { 4 } else { 3 }), experience: 7_500_000, variant: Some(1), target: Recorded::Value(Some(101)), ..op(1, 100, MISSION, b"Ash Vole") },
        Op { skill: None, capturer: 101, captured_hour: 0, target: Recorded::NotRecorded, ..op(2, 100, 0, b"") },
        Op { skill: Some(2), operation: Recorded::Value(Some(55)), target: Recorded::Value(Some(102)), ..op(3, 100, OPERATION, b"ZZ_OPERATIVE_KEY") },
        Op { cooldown: Some(2), cooldown_end: Some(60), target: Recorded::Value(Some(999)), ..op(4, 101, 1, b"Fen Dusk") },
        op(5, 100, 5, b"Gone Wren"),
        Op { variant: Some(1), target: Recorded::Value(Some(101)), ..op(6, 777, MISSION, b"Lost Kite") },
        Op { kind: 1, ..op(7, 100, MISSION, b"Spare Moth") },
        Op { variant: Some(3), target: Recorded::Value(Some(101)), ..op(8, 101, MISSION, b"Home Owl") },
        Op { variant: Some(2), target: Recorded::NotRecorded, ..op(9, 101, MISSION, b"Blind Hare") },
        Op { skill: Some(5), variant: Some(1), target: Recorded::Value(Some(101)), ..op(10, 100, MISSION, b"Pale Lynx") },
        Op { operation: Recorded::Value(None), target: Recorded::Value(Some(100)), ..op(11, 101, OPERATION, b"Idle Newt") },
    ]
}

fn campaign() -> Campaign {
    campaign_with(members)
}

fn campaign_with(members: fn(u32) -> Vec<OperativeMembershipRow>) -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        let names = vec![TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }, TagNameRow { number: 2, tag: b"PQQ".to_vec() }, TagNameRow { number: 3, tag: b"QRR".to_vec() }];
        snapshot(synthetic, TableId::TagNames, &names);
        if hour != 12 {
            let slot0 = if hour >= 15 { holder("QRR", 3, 0, 100) } else { holder("KRR", 0, 0, 100) };
            let holders: Vec<TagHolderRow> = vec![slot0, holder("MNN", 1, 1, 101), holder("PQQ", 2, 2, 102)];
            snapshot(synthetic, TableId::TagHolders, &holders);
        }
        if hour != 10 {
            snapshot(synthetic, TableId::OperativeMemberships, &members(hour));
        }
        if hour != 5 {
            let characters = vec![
                CharacterOperativeRow { character: 50, reference: 1, resolved: true, category: 3, trait_definitions: vec![1, 2], ..Default::default() },
                CharacterOperativeRow { character: 51, reference: 3, resolved: true, category: 2, ..Default::default() },
                CharacterOperativeRow { character: 52, reference: 10, resolved: true, category: 3, trait_definitions: Vec::new(), ..Default::default() },
            ];
            snapshot(synthetic, TableId::CharacterOperatives, &characters);
        }
        snapshot(synthetic, TableId::Operations, &[OperationRow { id: 55, definition_token: 901, ..Default::default() }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 901, literal: b"zz_op_heist".to_vec() }]);
        let portraits = vec![CharacterPortraitRow {
            character: 50,
            portraits: vec![CharacterPortrait { category: 4, size: PORTRAIT_LARGE, is_set: 1, kind: 1, identity: b"gfx/zz_spy.png".to_vec() }],
        }];
        snapshot(synthetic, TableId::CharacterPortraits, &portraits);
    });
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(OpDefs))), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: BTreeMap::new() }
}

fn cell<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("missing row {key} in {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    state.table.cell(row, state.table.column(col).unwrap())
}

fn known(s: &str) -> Cell {
    Cell::Text(TextValue::Known(Text::new(s).unwrap()))
}

fn number(n: i64) -> Cell {
    Cell::Value(Value::known(Fixed::from(n)))
}

fn says(cell: &Cell, words: &str) -> bool {
    match cell {
        Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why)) | Cell::Value(Value::NotRecorded(why)) => why.as_str().contains(words),
        Cell::Text(TextValue::Partial { reason, .. }) => reason.as_str().contains(words),
        _ => false,
    }
}

fn operative_states() -> BTreeMap<i32, State> {
    bake::testing::states(&campaign(), Registration::Chain(&operatives::DATASET), &OPERATIVES.instance(OPERATIVES.defaults()))
}

#[test]
fn operatives_list_each_active_roster_with_name_portrait_skill_mission_target_and_state() {
    let states = operative_states();
    let h0 = &states[&0];
    assert_eq!(h0.missing, None);
    let keys: Vec<&str> = h0.table.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["KRR#0/1", "KRR#0/2", "KRR#0/3", "MNN#1/4", "MNN#1/8", "MNN#1/9", "KRR#0/10", "MNN#1/11"]);
    assert_eq!(h0.population.unplaced, 1, "the operative whose roster country no slot holds");

    assert_eq!(cell(h0, "KRR#0/1", "name"), &known("Ash Vole"));
    assert_eq!(cell(h0, "KRR#0/1", "art"), &Cell::Art(dataset::art::portrait(1, "gfx/zz_spy.png", "OP")));
    assert_eq!(cell(h0, "KRR#0/1", "skill"), &number(3));
    assert_eq!(cell(h0, "KRR#0/1", "traits"), &known("Sharp Eye, Silent Step"));
    assert_eq!(cell(h0, "KRR#0/1", "mission"), &known("Weave the Web"));
    assert_eq!(cell(h0, "KRR#0/1", "target"), &known("Menn Directorate"));
    assert_eq!(cell(h0, "KRR#0/1", "target-art"), &Cell::Art(dataset::art::flag(["MNN"], "MNN")));
    assert_eq!(cell(h0, "KRR#0/1", "state"), &known("On mission"));

    assert_eq!(cell(h0, "KRR#0/2", "name"), &known("Unnamed operative"));
    assert!(says(cell(h0, "KRR#0/2", "skill"), "skill was not recorded"));
    assert!(says(cell(h0, "KRR#0/2", "traits"), "No character is linked"));
    assert_eq!(cell(h0, "KRR#0/2", "mission"), &known("Held by Menn Directorate (47 days)"));
    assert_eq!(cell(h0, "KRR#0/2", "state"), &known("Captured"));
    assert_eq!(cell(h0, "KRR#0/2", "captor"), &known("Menn Directorate"), "the country holding a captured operative");
    assert_eq!(cell(h0, "KRR#0/2", "captured-on"), &known(&widget_core::date::format_day(0)), "the day it was captured");
    assert_eq!((cell(h0, "KRR#0/1", "captor"), cell(h0, "KRR#0/1", "captured-on")), (&Cell::Empty, &Cell::Empty), "an operative not captured has neither");

    assert_eq!(cell(h0, "KRR#0/3", "name"), &known("Quill Marrow"), "a stored key is localised through the recording's names");
    assert_eq!(cell(h0, "KRR#0/3", "art"), &Cell::Empty, "a character of another category links no portrait");
    assert_eq!(cell(h0, "KRR#0/3", "mission"), &known("Vault Heist"));
    assert_eq!(cell(h0, "KRR#0/3", "target"), &known("Peqq Freeholds"));
    assert_eq!(cell(h0, "KRR#0/3", "state"), &known("In operation"));

    assert!(matches!(cell(h0, "KRR#0/10", "traits"), Cell::Text(TextValue::NotApplicable(why)) if why.as_str() == "No traits"));

    let progress = |hour: i32, key: &str| cell(&states[&hour], key, "progress").clone();
    assert_eq!(progress(0, "KRR#0/1"), Cell::Value(Value::known(Fixed::new(25_000, 3).unwrap())), "75 experience of the 300 skill 3 needs is 25 percent toward the next level");
    assert_eq!(cell(h0, "KRR#0/1", "experience"), &known("Level 3, 25000 toward the next"), "the game's skill line with its progress");
    assert_eq!(progress(6, "KRR#0/1"), Cell::Value(Value::known(Fixed::new(18_750, 3).unwrap())), "at skill 4 the same experience is measured against 400");
    assert!(matches!(progress(0, "KRR#0/10"), Cell::Value(Value::NotApplicable(_))), "the highest skill has no next level");
    assert_eq!(cell(h0, "KRR#0/10", "experience"), &known("Level 5, the highest"));
    assert!(says(cell(h0, "KRR#0/2", "progress"), "skill was not recorded"), "{:?}", cell(h0, "KRR#0/2", "progress"));
    assert_eq!(cell(h0, "KRR#0/2", "days-left"), &known("47 days"), "a captivity's remaining days");
    assert_eq!(cell(&states[&24], "QRR#0/2", "days-left"), &known("46 days"));
    assert_eq!(cell(h0, "MNN#1/4", "days-left"), &known("3 days"), "a cooldown's remaining days, from its recorded end");
    assert_eq!(cell(&states[&24], "MNN#1/4", "days-left"), &known("2 days"));
    assert_eq!(cell(h0, "KRR#0/1", "days-left"), &Cell::Empty, "an operative on a mission has no countdown");
    assert!(says(cell(h0, "MNN#1/11", "mission"), "operation id was not recorded"));

    assert_eq!(cell(h0, "MNN#1/4", "mission"), &known("Lying Low"));
    assert!(says(cell(h0, "MNN#1/4", "target"), "No slot holds"));
    assert_eq!(cell(h0, "MNN#1/4", "state"), &known("Cooling down"));
    assert!(matches!(cell(h0, "MNN#1/9", "mission"), Cell::Text(TextValue::Known(t)) if t.as_str().ends_with("_TITLE")), "a mission the recording does not name shows its localisation key: {:?}", cell(h0, "MNN#1/9", "mission"));

    let h5 = &states[&5];
    assert_eq!(h5.missing, None, "characters not recorded do not refuse the hour");
    assert_eq!(cell(h5, "KRR#0/1", "art"), &Cell::Empty);
    assert!(says(cell(h5, "KRR#0/1", "traits"), "not recorded"));
    assert_eq!(cell(&states[&6], "KRR#0/1", "skill"), &number(4));
    assert_eq!(cell(&states[&6], "KRR#0/1", "art"), &Cell::Art(dataset::art::portrait(1, "gfx/zz_spy.png", "OP")));
    assert_eq!(cell(&states[&6], "KRR#0/1", "traits"), &known("Sharp Eye, Silent Step"));

    assert!(states[&10].missing.as_deref().is_some_and(|why| why.contains("Operatives are not known")), "{:?}", states[&10].missing);
    assert_eq!(states[&10].table.len(), 0);
    assert!(states[&12].missing.is_some());
    let h15 = &states[&15];
    assert_eq!(h15.missing, None);
    assert!(h15.table.position(&RowKey::from("KRR#0/1")).is_none());
    assert_eq!(cell(h15, "QRR#0/1", "name"), &known("Ash Vole"));
    assert!(states[&21].missing.is_some());
    assert_eq!(cell(&states[&23], "QRR#0/10", "skill"), &number(5));
    assert_eq!(cell(&states[&24], "QRR#0/2", "mission"), &known("Held by Menn Directorate (46 days)"), "capture countdown advances on the next day");
}

#[test]
fn operatives_roster_shows_the_chosen_countrys_operatives_sorted_by_skill() {
    let states = operative_states();
    let view = &operatives_roster::DEFAULT;
    let Program::Stamped(views::Stamped::Table(program)) = view.program else { panic!("the roster is a table") };
    let unbound = view.options(Vec::new()).unwrap();
    assert!(view.unbound(&unbound).is_some());
    let options = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap();
    let model = program(&options, &states[&0], &Population::default(), &Beside::NONE, 0).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    let mut rows: Vec<&str> = (0..model.len()).map(|i| model.rows().key(i).as_str()).collect();
    rows.sort_unstable();
    assert_eq!(rows, ["KRR#0/1", "KRR#0/10", "KRR#0/2", "KRR#0/3"]);
    let skill = model.column("skill").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(skill).unwrap(), Direction::Descending)));
    let tips = |key: &str| {
        let row = model.rows().position(&RowKey::from(key)).unwrap();
        model.rows().info(row).tips.iter().map(|tip| tip.label.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(keys[1..], ["item", "skill", "progress", "traits", "mission", "target", "state"], "the progress to the next skill follows the skill");
    assert_eq!(tips("KRR#0/2"), ["Experience", "Days Left", "Captured By", "Captured On"], "a captured operative's hover names its experience (not recorded: its skill was not), countdown, captor and the day, and no target it does not have");
    assert_eq!(tips("KRR#0/1"), ["Experience", "Target"], "an operative at work names its experience and target in the hover");
    let other = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("MNN"))))]).unwrap();

    assert_eq!(program(&other, &states[&0], &Population::default(), &Beside::NONE, 0).unwrap().len(), 4);
}

#[test]
fn operatives_are_a_function_of_the_recording_and_pinned() {
    let campaign = campaign();
    let registration = Registration::Chain(&operatives::DATASET);
    let instance = OPERATIVES.instance(OPERATIVES.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[8, 17]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[8, 17], 4, "16090 bytes beafb9da8bd353a3c3d9e08789027a033ec4621cbfa4f03c6b160ffff3e82bf9");
}

fn pair_states() -> BTreeMap<i32, State> {
    bake::testing::states(&campaign_with(pair_members), Registration::Chain(&operative_pairs::DATASET), &PAIRS.instance(PAIRS.defaults()))
}

#[test]
fn operative_pairs_count_working_operatives_abroad_by_spy_and_target() {
    let states = pair_states();
    let h0 = &states[&0];
    assert_eq!(h0.missing, None);
    let keys: Vec<&str> = h0.table.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["KRR#0>MNN#1", "KRR#0>PQQ#2", "KRR#0>?", "MNN#1>?", "PQQ#2>?"], "home counter-intelligence, cooldowns, captives and an unnamed operation are no pair");
    assert_eq!(h0.population.unplaced, 1);
    assert_eq!(cell(h0, "KRR#0>MNN#1", "name"), &known("Korr Republic → Menn Directorate"));
    assert_eq!(cell(h0, "KRR#0>MNN#1", "paint"), &Cell::Paint(Paint::Series(0)));
    assert_eq!(cell(h0, "KRR#0>MNN#1", "art"), &Cell::Art(dataset::art::flag(["KRR"], "KRR")));
    assert_eq!(cell(h0, "KRR#0>MNN#1", "operatives"), &number(2));
    assert_eq!(cell(h0, "KRR#0>PQQ#2", "operatives"), &number(1));
    assert_eq!(cell(h0, "KRR#0>MNN#1", "names"), &known("Ash Vole, Pale Lynx"), "a pair names the operatives it counts");
    assert_eq!(cell(h0, "KRR#0>?", "names"), &known("Dim Crow"), "the unknown-target row names those it counts, not the one whose target was not recorded");
    assert_eq!(cell(h0, "PQQ#2>?", "names"), &known("Far Heron"));
    assert!(matches!(cell(h0, "MNN#1>?", "name"), Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Menn Directorate → Target not known" && reason.as_str().contains("not recorded")));
    assert!(says(cell(h0, "MNN#1>?", "operatives"), "target country of 1 working operative was not recorded"), "an unrecorded target is not counted as none: {:?}", cell(h0, "MNN#1>?", "operatives"));
    assert!(matches!(cell(h0, "KRR#0>?", "name"), Cell::Text(TextValue::Partial { reason, .. }) if reason.as_str().contains("recorded as none") && reason.as_str().contains("not recorded")));
    assert!(
        matches!(cell(h0, "KRR#0>?", "operatives"), Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) if *value == Fixed::from(1i64) && reason.as_str().contains("1 more working operative")),
        "the target recorded as none is counted, the unrecorded one is not: {:?}",
        cell(h0, "KRR#0>?", "operatives")
    );
    assert!(matches!(cell(h0, "PQQ#2>?", "name"), Cell::Text(TextValue::Partial { reason, .. }) if reason.as_str().contains("held by no slot") && !reason.as_str().contains("not recorded")));
    assert_eq!(cell(h0, "PQQ#2>?", "operatives"), &number(1));

    assert!(states[&10].missing.is_some());
    assert!(states[&12].missing.is_some());
    assert_eq!(cell(&states[&15], "QRR#0>MNN#1", "name"), &known("Qorr Commonwealth → Menn Directorate"));
    assert!(states[&21].missing.is_some());
    assert_eq!(cell(&states[&23], "QRR#0>PQQ#2", "operatives"), &number(1));
}

#[test]
fn who_spies_on_whom_pairs_are_bars_of_operatives_most_first() {
    let states = pair_states();
    let view = &who_spies_on_whom::PAIRS_VIEW;
    let Program::Stamped(views::Stamped::Bars(project)) = view.program else { panic!("top pairs are bars") };
    let options = view.options(Vec::new()).unwrap();
    let model = project(&options, &states[&0], &Population::default(), &Beside::NONE, 0).unwrap();
    let order: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(order[0], "KRR#0>MNN#1");
    assert_eq!(order.len(), 5);
    let short = model.rows.column(widget_bars::col::SHORT).unwrap();
    assert_eq!(model.rows.cell(0, short).text().and_then(TextValue::text).map(|t| t.as_str()), Some("KRR → MNN"), "a pair carries its tags as the label it draws where the names do not fit");
    let names = model.rows.columns().iter().position(|c| c.key.starts_with(widget_bars::col::FACT) && &*c.label == "Names").expect("the pair's names are a hover fact");
    assert_eq!(model.rows.cell(0, names), &known("Ash Vole, Pale Lynx"), "the bar's hover names the pair's operatives");
    let mnn = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("MNN")]))]).unwrap();
    let chosen = project(&mnn, &states[&0], &Population::default(), &Beside::NONE, 0).unwrap();
    let pairs: Vec<&str> = chosen.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert!(!pairs.is_empty() && pairs.iter().all(|key| key.split('>').any(|end| end == "MNN#1")), "the chosen country's pairs, as spy or as target: {pairs:?}");
    assert!(pairs.len() < order.len(), "and no other pair");
}

#[test]
fn operative_pairs_are_a_function_of_the_recording_and_pinned() {
    let campaign = campaign_with(pair_members);
    let registration = Registration::Chain(&operative_pairs::DATASET);
    let instance = PAIRS.instance(PAIRS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[8, 17]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[8, 17], 4, "13191 bytes 34cbb6f23e9e9350e1bffad55a23a9347a791c1819e596e03375cde652197b5b");
}

#[test]
fn a_mission_or_state_the_table_cannot_name_says_why() {
    let names = names();
    assert!(matches!(operatives::mission(MISSION, Some(9), None, &names), TextValue::NotRecorded(why) if why.as_str().contains("mission 9")));
    assert!(matches!(operatives::mission(1, None, None, &names), TextValue::NotRecorded(why) if why.as_str().contains("kind")));
    assert!(matches!(operatives::mission(1, None, Some(1), &names), TextValue::NotApplicable(_)));
    assert!(matches!(operatives::state(7), TextValue::NotRecorded(why) if why.as_str().contains("assignment 7")));
    assert!(matches!(operative_pairs::label(("Korr".into(), Some("no flag".into())), Ok(("Menn".into(), None))), TextValue::Partial { text, .. } if text.as_str() == "Korr → Menn"));
}
