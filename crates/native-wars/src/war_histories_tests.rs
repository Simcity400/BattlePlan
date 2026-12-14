use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, NamingLook, Operation, TokenOf};
use dataset::fold::Facts;
use dataset::stream::Decoder;
use dataset::stream_out::HistoryOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Arg, Identities, Identity, Instance, NameSource, Names, Registration, State};
use replay_data::rows::{
    CapitulationRow, CountryAppearanceRow, CountryLinkRow, FactionMemberRow, LexicalTokenRow, LocalPlayerRow, PoliticalPartyRow, PoliticsRow, StateRow, TableId, TagNameRow, WarNameRuleRow, WarOverviewCountryRow,
    WarOwnedRelationRow, WarRelationGoalRow, WarRelationRow,
};
use timeline::Span;
use views::{Base, Beside, Gain, OptionValue, Side, Slice, Window};
use widget_data::model::{Cell, Paint, RowKey, Valid};
use widget_data::{Text, TextValue};
use widget_models::timeline::{Kind, L, R, TimelineModel, kind_of, run_key};

use crate::war_history::{self, HISTORY, LABELS, PARTICIPANTS, WAR_LABELS};
use crate::war_histories::{COUNTRIES, GANTT};

const COUNT: u32 = 6;
const LAST: u32 = 79;
const CLAIM_TOKEN: u32 = 7;
const VALE: u32 = 11;

#[derive(Clone, Copy)]
struct Variant {
    ids: u32,
    content: bool,
    staggered: Option<bool>,
}

const ORDINARY: Variant = Variant { ids: 500, content: true, staggered: None };

fn tag(slot: u32) -> String {
    format!("Y{slot:02}")
}

fn id(variant: Variant, slot: u32) -> u32 {
    variant.ids + slot
}

fn wars(h: u32) -> Vec<(u32, u32, i32)> {
    let mut wars = Vec::new();
    if h >= 10 {
        wars.extend([(0, 2, 10), (1, 2, 10), (4, 2, 10)]);
    }
    if (30..45).contains(&h) {
        wars.extend([(0, 3, 30), (2, 3, 30)]);
    }
    if (47..50).contains(&h) {
        wars.extend([(0, 5, 47), (2, 5, 47)]);
    }
    if h >= 60 {
        wars.extend([(0, 3, 60), (2, 3, 60)]);
    }
    wars
}

struct Localised;

const TEXTS: [(&str, &str); 2] = [("zq_claim_war", "$FIRST$ claim on $STATE$"), ("zq_war", "$FIRST$ against $SECOND$")];

impl NameSource for Localised {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok(TEXTS.iter().find(|(held, _)| *held == key).map(|(_, text)| (*text).to_owned()))
    }

    fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        Ok(self.lookup(key)?.map(|mut text| {
            for (name, arg) in args {
                if let Arg::Text(value) = arg {
                    text = text.replace(&format!("${name}$"), value);
                }
            }
            text
        }))
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"zq-names");
    }
}

struct Content;

impl DefinitionSource for Content {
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

    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<Operation>, String> {
        Ok(None)
    }

    fn country_name_with(&self, chain: &[NamingLook], suffix: &str) -> Result<String, String> {
        let look = chain.first().ok_or("no country")?;
        let group = look.ruling_group.as_deref().map(String::from_utf8_lossy).unwrap_or_default();
        Ok(format!("{}-{group}{}", look.tag, suffix.to_ascii_lowercase()))
    }

    fn war_goal_name_prefix(&self, goal_type: &str) -> Result<String, String> {
        match goal_type {
            "zq_claim" => Ok("zq_claim_war".to_owned()),
            _ => Err(format!("war goal type {goal_type:?} is absent from the recorded content")),
        }
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"zq-content");
    }
}

fn campaign(variant: Variant) -> Campaign {
    let recording = recording(1, |synthetic, h| {
        let all: Vec<u32> = (0..COUNT).collect();
        snapshot(synthetic, TableId::TagHolders, &all.iter().map(|&slot| holder(&tag(slot), slot, slot, id(variant, slot))).collect::<Vec<_>>());
        snapshot(synthetic, TableId::TagNames, &all.iter().map(|&slot| TagNameRow { number: slot, tag: tag(slot).into_bytes() }).collect::<Vec<_>>());
        snapshot(synthetic, TableId::CountryLinks, &all.iter().map(|&slot| CountryLinkRow { id: id(variant, slot), canonical_slot: slot }).collect::<Vec<_>>());
        snapshot(synthetic, TableId::LocalPlayer, &[LocalPlayerRow { country: id(variant, 0), observer_country: 0 }]);
        snapshot(synthetic, TableId::WarNameRules, &[WarNameRuleRow { index: 0, prefix: b"zq_war".to_vec(), viewpoint: id(variant, 0) }]);
        snapshot(synthetic, TableId::FactionMembers, &[] as &[FactionMemberRow]);
        let scores: Vec<WarOverviewCountryRow> = all.iter().map(|&slot| WarOverviewCountryRow { country: id(variant, slot), major: 1, divisions: 10, factories: 10, view_subject: 0, score_available: 1 }).collect();
        snapshot(synthetic, TableId::WarOverviewCountries, &scores);
        let relations: Vec<WarRelationRow> = wars(h)
            .into_iter()
            .map(|(a, b, start)| WarRelationRow { first_country: id(variant, a), second_country: id(variant, b), start_hour: start, first_was_instigator: 1, ..WarRelationRow::default() })
            .collect();
        snapshot(synthetic, TableId::WarRelations, &relations);
        let mut ordinals: BTreeMap<u32, u32> = BTreeMap::new();
        let mut owned = Vec::new();
        for (a, b, _) in wars(h) {
            for owner in [a, b] {
                let ordinal = ordinals.entry(owner).or_default();
                let first_goal_count = u32::from((owner, a, b) == (0, 0, 2));
                owned.push(WarOwnedRelationRow { owner: id(variant, owner), ordinal: *ordinal, first_country: id(variant, a), second_country: id(variant, b), first_goal_count, ..WarOwnedRelationRow::default() });
                *ordinal += 1;
            }
        }
        snapshot(synthetic, TableId::WarOwnedRelations, &owned);
        let goals = if h >= 10 {
            vec![WarRelationGoalRow { owner: id(variant, 0), relation_ordinal: 0, side: 0, ordinal: 0, resolved: 1, type_token: CLAIM_TOKEN, state_count: 1, first_state: VALE, ..WarRelationGoalRow::default() }]
        } else {
            Vec::new()
        };
        snapshot(synthetic, TableId::WarRelationGoals, &goals);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: CLAIM_TOKEN, literal: b"zq_claim".to_vec() }]);
        snapshot(synthetic, TableId::States, &[StateRow { id: VALE, custom_name: b"Vale Eleven".to_vec(), ..StateRow::default() }]);
        snapshot(synthetic, TableId::CountryAppearance, &all.iter().map(|&slot| CountryAppearanceRow { country: id(variant, slot), ..CountryAppearanceRow::default() }).collect::<Vec<_>>());
        snapshot(synthetic, TableId::Politics, &all.iter().map(|&slot| PoliticsRow { country: id(variant, slot), ruling_party: Some(1), ..PoliticsRow::default() }).collect::<Vec<_>>());
        snapshot(synthetic, TableId::PoliticalParties, &all.iter().map(|&slot| PoliticalPartyRow { country: id(variant, slot), id: 1, is_ruling: 1, token: b"zq_red".to_vec(), ..PoliticalPartyRow::default() }).collect::<Vec<_>>());
        snapshot(synthetic, TableId::Autonomy, &[] as &[replay_data::rows::AutonomyRow]);
        let capitulated = match variant.staggered {
            None if h >= 40 => vec![CapitulationRow { country: id(variant, 3), capitulated: 1, capitulated_hour: 40, ..CapitulationRow::default() }],
            None => Vec::new(),
            Some(reversed) => {
                let (early, late) = if reversed { (2, 3) } else { (3, 2) };
                let row = |slot: u32| CapitulationRow { country: id(variant, slot), capitulated: u8::from(h >= 40), capitulated_hour: 40, ..CapitulationRow::default() };
                [(early, 32), (late, 34)].into_iter().filter(|&(_, from)| h >= from).map(|(slot, _)| row(slot)).collect()
            }
        };
        snapshot(synthetic, TableId::Capitulation, &capitulated);
    });
    let last = i32::try_from(LAST).unwrap();
    let mut identities = Identities::default();
    identities.known(0, last);
    for slot in 0..COUNT {
        identities.push(&tag(slot), 0, Identity { name: TextValue::Known(Text::new(format!("Yland {slot}")).unwrap()), paint: Paint::Series(u8::try_from(slot).unwrap()), art: None });
    }
    let definitions = if variant.content { Definitions::with_source(Arc::new(Content)) } else { Definitions::default() };
    let stretches = vec![(0, 0, 49), (0, 55, last)];
    let tenures = Arc::new(dataset::tenures::Tenures::read(&recording, &stretches));
    let facts = Facts { identities: Arc::new(identities), names: Arc::new(Names::with_source(Arc::new(Localised))), definitions: Arc::new(definitions), tenures, ..Facts::default() };
    Campaign { facts, recording, stretches, span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

fn labels_instance() -> Instance {
    WAR_LABELS.instance(WAR_LABELS.defaults())
}

fn history_instance() -> Instance {
    PARTICIPANTS.instance(PARTICIPANTS.defaults())
}

fn labels(variant: Variant) -> BTreeMap<i32, State> {
    dataset_fixtures::states(&campaign(variant), Registration::Chain(&LABELS), &labels_instance())
}

fn cell<'s>(state: &'s State, row: &str, column: &str) -> Option<&'s Cell> {
    let t = &state.table;
    Some(t.cell(t.position(&RowKey::from(row))?, t.column(column)?))
}

fn text(cell: Option<&Cell>) -> Option<String> {
    cell?.text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
}

fn int(cell: Option<&Cell>) -> Option<i64> {
    crate::war_histories::whole(cell?)
}

#[test]
fn war_labels_name_each_war_from_its_goal_and_countries_and_keep_its_capitulations() {
    let hours = labels(ORDINARY);
    let at = |h: i32| hours.get(&h).unwrap_or_else(|| panic!("no labels at hour {h}"));
    assert!(at(5).table.rows().is_empty(), "at peace there is no war to label");
    let first = at(12);
    assert_eq!(text(cell(first, "w:10.0", "label")).as_deref(), Some("Y00-zq_red_adj claim on Vale Eleven"), "a goal's type names the war through its override, filled with the instigator's adjective and the goal state's name");
    assert_eq!(int(cell(first, "w:10.0", "viewpoint")), Some(0));
    assert_eq!(int(cell(first, "w:10.0", "viewpoint-attacks")), Some(1), "the recording client's side holds the instigator");
    assert_eq!((int(cell(first, "w:10.0", "instigator")), int(cell(first, "w:10.0", "defender"))), (Some(0), Some(2)));
    let second = at(35);
    assert_eq!(text(cell(second, "w:30.0", "label")).as_deref(), Some("Y00-zq_red_adj against Y03-zq_red_adj"), "without a goal the war takes the prefix's own name, filled with both adjectives");
    let fallen = at(41);
    let row = "c:30.0:Y03#3@40";
    assert_eq!(text(cell(fallen, row, "kind")).as_deref(), Some("capitulation"));
    assert_eq!(text(cell(fallen, row, "name")).as_deref(), Some("Yland 3"), "the country that capitulated, named as it stood");
    assert_eq!((int(cell(fallen, row, "slot")), int(cell(fallen, row, "hour"))), (Some(3), Some(40)));
    assert!(fallen.table.rows().iter().all(|row| !row.key.as_str().starts_with("c:10.0")), "a country capitulates only in the wars it fought");
    let later = at(70);
    assert!(text(cell(later, "w:10.0", "label")).is_some() && text(cell(later, "w:30.0", "label")).is_some(), "a war keeps its label after it ends and across a gap");
    assert!(later.table.position(&RowKey::from("w:55.0")).is_none(), "a war seen again after a gap or a load, holding a relation it held before, is the same war");
    assert_eq!(text(cell(later, "w:60.0", "label")).as_deref(), Some("Y00-zq_red_adj against Y03-zq_red_adj"), "a war between the same countries that began after it is another war, though named alike");
    assert_eq!(later.table.rows().iter().filter(|row| row.key.as_str().starts_with("c:")).count(), 1, "a capitulation dated before its identity was seen again is not counted twice");
    assert_eq!(hours.get(&52).map(|state| state.table.len()), Some(at(49).table.len()), "a gap changes no label");

    let unopened = labels(Variant { content: false, ..ORDINARY });
    let why = match cell(&unopened[&12], "w:10.0", "label") {
        Some(Cell::Text(TextValue::NotRecorded(why))) => why.as_str().to_owned(),
        other => panic!("a war without its content is not named: {other:?}"),
    };
    assert!(why.contains("was not read"), "the missing content is named: {why}");
}

#[test]
fn war_labels_number_capitulations_first_seen_in_one_hour_alike_whichever_order_storage_holds_them() {
    let listed = labels(Variant { staggered: Some(false), ..ORDINARY });
    let reversed = labels(Variant { staggered: Some(true), ..ORDINARY });
    assert!(text(cell(&listed[&41], "c:10.0:Y02#2@40", "kind")).is_some() && text(cell(&listed[&41], "c:30.0:Y03#3@40", "kind")).is_some(), "both countries capitulate at hour 40");
    for (hour, state) in &listed {
        assert!(Some(state) == reversed.get(hour), "hour {hour}: the same capitulations stored in another order label differently");
    }
}

#[test]
fn war_participants_follow_each_wars_sides_and_the_same_war_after_a_gap() {
    let history = dataset_fixtures::history(&campaign(ORDINARY), Registration::Stream(&HISTORY), &history_instance());
    let open = |h: i32| -> BTreeSet<(String, u32, i64)> { history.at(h).open.iter().map(|run| (war_history::war_of(run.lane).text(), war_history::run_slot(run.key), run.id)).collect() };
    let war = |name: &str, members: &[(u32, i64)]| members.iter().map(|&(slot, side)| (name.to_owned(), slot, side)).collect::<BTreeSet<_>>();
    assert!(open(5).is_empty());
    assert_eq!(open(12), war("10.0", &[(0, 0), (1, 0), (4, 0), (2, 1)]), "an ally fighting the same enemy is on the recording client's side");
    let both: BTreeSet<_> = war("10.0", &[(0, 0), (1, 0), (4, 0), (2, 1)]).union(&war("30.0", &[(0, 0), (3, 1)])).cloned().collect();
    assert_eq!(open(35), both, "a second war has its own lane");
    assert_eq!(open(46), war("10.0", &[(0, 0), (1, 0), (4, 0), (2, 1)]), "an ended war's runs end");
    assert!(history.at(52).dark.is_some(), "a recording gap is dark");
    assert_eq!(open(58), war("10.0", &[(0, 0), (1, 0), (4, 0), (2, 1)]), "after a gap the war that holds the same relations is the same war");
    let later: BTreeSet<_> = war("10.0", &[(0, 0), (1, 0), (4, 0), (2, 1)]).union(&war("60.0", &[(0, 0), (3, 1)])).cloned().collect();
    assert_eq!(open(60), later, "a war between countries that fought before the gap, begun after it, is another war");
    let ended = history.runs().iter().find(|run| war_history::war_of(run.lane).text() == "30.0" && war_history::run_slot(run.key) == 3).unwrap();
    assert_eq!((ended.start, ended.end, ended.unseen), (30, Some(44), false), "a war's end seen in the recording is seen");
    let cut = history.runs().iter().find(|run| war_history::war_of(run.lane).text() == "10.0" && war_history::run_slot(run.key) == 0).unwrap();
    assert!(cut.unseen && cut.end == Some(49), "a war's run cut by a gap ends unseen, and the war's next run begins after it");
}

#[test]
fn the_war_histories_are_keyed_by_slot_a_function_of_the_recording_and_pinned() {
    for (registration, instance) in [(Registration::Stream(&HISTORY), history_instance()), (Registration::Chain(&LABELS), labels_instance())] {
        let stored = |variant: Variant| dataset_fixtures::folded(&campaign(variant), registration, &instance);
        assert_eq!(stored(Variant { ids: 900, ..ORDINARY }), stored(ORDINARY), "{instance}: countries are keyed by slot, so other ids store the same bytes");
        let ordinary = campaign(ORDINARY);
        dataset_fixtures::shapes::property(&ordinary, registration, &instance, 16).unwrap();
    }
}

pub(crate) fn gains(history: &dataset_fixtures::HistoryHours, last: i32) -> Vec<(i32, Gain)> {
    let mut out = HistoryOut::new();
    let mut decoder = Decoder::default();
    let mut placed: BTreeSet<u64> = BTreeSet::new();
    (0..=last)
        .map(|h| {
            out.begin(h);
            let hour = history.at(h);
            match &hour.dark {
                Some(dark) => {
                    out.dark(dark.clone());
                    placed.clear();
                }
                None => {
                    let was_dark = out.lit();
                    let keys: BTreeSet<u64> = hour.open.iter().map(|run| run.key).collect();
                    for &gone in placed.difference(&keys) {
                        out.absent(gone);
                    }
                    for run in &hour.open {
                        out.present(run.key, run.lane, run.id, !was_dark && run.start == h);
                    }
                    placed = keys;
                }
            }
            let mut bytes = Vec::new();
            if h == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (h, Gain::History { hour: h, records: decoder.hour(h, &bytes).unwrap() })
        })
        .collect()
}

fn lane_text(model: &TimelineModel, key: &str, column: L) -> Option<String> {
    let at = model.lanes.position(&RowKey::from(key))?;
    model.lanes.cell(at, column.at()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
}

#[test]
fn the_wars_timeline_shows_each_war_with_its_sides_dates_and_capitulations_coloured_by_side_and_each_countrys_wars() {
    for view in [&GANTT, &COUNTRIES] {
        assert_eq!(view.hosted(), Ok(()));
        assert_eq!((view.kind, view.title, view.group), ("wars", "Wars Timeline", "Diplomacy"));
    }
    assert_eq!((GANTT.view, GANTT.label, COUNTRIES.view, COUNTRIES.label), ("gantt", "Wars", "countries", "Countries"));
    let camp = campaign(ORDINARY);
    let history = dataset_fixtures::history(&camp, Registration::Stream(&HISTORY), &history_instance());
    let holders = dataset_fixtures::states(&camp, Registration::Chain(&dataset::holders::DATASET), &dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults()));
    let labels = dataset_fixtures::states(&camp, Registration::Chain(&LABELS), &labels_instance());
    let window = Window::new(Base::History { from: 0 }, 0, 70, gains(&history, 70));
    let sides = [Side::Read(Arc::new(holders[&70].clone())), Side::Read(Arc::new(labels[&70].clone()))];
    let project = |view: &'static views::View, options: Vec<(String, OptionValue)>| -> Valid<TimelineModel> {
        let views::Program::Timeline(stepping) = view.program else { panic!("a wars view is a timeline") };
        let beside = Beside::new(view.beside(), &sides);
        (stepping.project)(&view.options(options).unwrap(), &Slice { window: Arc::clone(&window), through: 70 }, &beside, 70).unwrap()
    };

    let wars = project(&GANTT, Vec::new());
    for war in ["war:10.0", "war:30.0", "war:60.0"] {
        let at = wars.lanes.position(&RowKey::from(war)).unwrap_or_else(|| panic!("{war} has a lane"));
        assert_eq!(kind_of(&wars.lanes.rows()[at]), Some(Kind::Group));
    }
    assert!(wars.lanes.position(&RowKey::from("war:55.0")).is_none(), "a war fought across a gap is one lane");
    assert_eq!(lane_text(&wars, "war:10.0", L::Name).as_deref(), Some("Y00-zq_red_adj claim on Vale Eleven"), "a war is shown by its name");
    let opens = |key: &str| widget_models::timeline::opens_of(&wars.lanes.rows()[wars.lanes.position(&RowKey::from(key)).unwrap()]);
    assert_eq!((opens("war:10.0"), opens("war:30.0")), (Some(widget_models::timeline::Opens::Open), Some(widget_models::timeline::Opens::Closed)), "the war being fought opens; ended wars wait closed");
    assert_eq!(crate::war_histories::opened(&[false, false]), [true, true], "with no war being fought, every war opens rather than leaving closed rows");
    assert_eq!(crate::war_histories::opened(&[true, false, true]), [true, false, true]);
    assert!(lane_text(&wars, "war:10.0", L::Sub).is_some_and(|text| text.ends_with("\u{2013} Ongoing")), "the war fought across the gap is ongoing: {:?}", lane_text(&wars, "war:10.0", L::Sub));
    assert!(lane_text(&wars, "war:47.0", L::Sub).is_some_and(|text| text.contains("Last Recorded")), "a war cut by a gap and not seen after it was last recorded, not ended");
    assert!(["war:10.0", "war:30.0", "war:60.0"].iter().all(|war| lane_text(&wars, war, L::Outcome).is_none() && lane_text(&wars, war, L::Pair).is_none()), "a war's row is its name and dates");
    let fall = wars.runs.row(&run_key("war:30.0", "cap:3@40")).expect("the capitulation is marked on the war");
    assert_eq!(fall.cells[R::Shape.at()], Cell::Int(1), "as a mark, not a span");
    assert!(fall.cells[R::Label.at()].text().and_then(TextValue::text).is_some_and(|t| t.as_str().starts_with("Yland 3 capitulated")), "its hover names who fell");
    assert!(wars.runs.row(&run_key("war:30.0:1:c:Y03", "cap@40")).is_none(), "once, on the war's row");
    let member = wars.runs.row(&run_key("war:10.0:1:c:Y02", "10@1")).expect("the defender's run");
    assert_eq!(member.cells[R::Label.at()], Cell::Empty, "a member's bar carries no words");
    let side = wars.runs.columns().iter().position(|c| &*c.label == crate::war_histories::SIDE).expect("the side is a hover fact");
    assert_eq!(member.cells[side].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Defender"));
    assert_eq!(member.cells[R::Paint.at()].paint(), Some(crate::war_histories::DEFENDER_PAINT), "by side, the default, defenders are blue");
    let attacker = wars.runs.row(&run_key("war:10.0:0:c:Y00", "10@0")).expect("the attacker's run");
    assert_eq!(attacker.cells[R::Paint.at()].paint(), Some(crate::war_histories::ATTACKER_PAINT), "and attackers orange, the butterfly's colours");
    assert!(wars.lanes.position(&RowKey::from("war:10.0:against")).is_none(), "coloured by side, the sides need no heading");
    let by_war = project(&GANTT, vec![("colour".to_owned(), OptionValue::Choice(Arc::from("war")))]);
    assert!(by_war.lanes.position(&RowKey::from("war:10.0:against")).is_some(), "coloured by war, a heading splits the sides");
    let at = |model: &TimelineModel, key: &str| model.lanes.position(&RowKey::from(key)).unwrap_or_else(|| panic!("{key} has a lane"));
    assert!(at(&wars, "war:10.0:0:c:Y00") < at(&wars, "war:10.0:0:c:Y04"), "with no country chosen the side's first and named member leads it");
    let viewed = project(&GANTT, vec![("country".to_owned(), OptionValue::Country(Some(Arc::from("Y04"))))]);
    assert!(at(&viewed, "war:10.0:0:c:Y04") < at(&viewed, "war:10.0:0:c:Y00"), "the chosen country leads its side in each war it fights");
    assert!(viewed.lanes.position(&RowKey::from("war:30.0")).is_none(), "and only the wars it fights are listed, the rule War Contribution follows");
    let unfought = project(&GANTT, vec![("country".to_owned(), OptionValue::Country(Some(Arc::from("ZQQ"))))]);
    let player = views::series::Labels::of(&Beside::new(GANTT.beside(), &sides)).who(0).0.text().map(|name| name.as_str().to_owned()).expect("the player's country is named");
    assert_eq!(
        (unfought.lanes.len(), unfought.spec.0.empty.as_str().to_owned(), unfought.spec.0.why.as_deref().map(str::to_owned)),
        (0, widget_data::body::STATE_NOT_RECORDED.to_owned(), Some(format!("Only the wars {player} has fought are recorded."))),
        "the recording follows only the player's country's wars, so another country outside them has its wars not recorded, never \"no war\""
    );

    let countries = project(&COUNTRIES, Vec::new());
    assert_eq!(lane_text(&countries, "country:c:Y00", L::Sub).as_deref(), Some("2 Wars Ongoing"), "the war fought across the gap and the later war of the same name");
    assert_eq!(lane_text(&countries, "country:c:Y03", L::Sub).as_deref(), Some("1 War Ongoing"), "Y03 fights the later war of the same name");
    let fought = countries.runs.row(&run_key("country:c:Y03", "30.0:30")).expect("a country's run in a war");
    assert_eq!(fought.cells[R::Label.at()].text().and_then(TextValue::text).map(|t| t.as_str()), Some("Y00-zq_red_adj against Y03-zq_red_adj"), "a country's run is named by its war");
    let defended = countries.runs.row(&run_key("country:c:Y02", "10.0:10")).expect("a defender's run");
    assert_eq!(defended.cells[R::Paint.at()].paint(), Some(crate::war_histories::DEFENDER_PAINT), "by side, the default, a defender's runs share the defenders' colour");
    let by_war = project(&COUNTRIES, vec![("colour".to_owned(), OptionValue::Choice(Arc::from("war")))]);
    let coloured = by_war.runs.row(&run_key("country:c:Y02", "10.0:10")).expect("a defender's run");
    assert_eq!(coloured.cells[R::Paint.at()].paint(), Some(Paint::Series(0)), "by war, the first war's colour");
}
