use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Idea, LeaderTrait, Operation, TokenOf};
use dataset::rows::count;
use dataset::testing::{Campaign, holder, recording, snapshot, snapshot_in_part};
use dataset::{Facts, Identities, Identity, Registration, State};
use native_intelligence::coverage::{self, COVERAGE};
use native_intelligence::coverage_view;
use native_intelligence::decryption::{self, CipherDefines, DECRYPTION, STATUS_BROKEN, STATUS_DECRYPTING, STATUS_PAUSED, fully_decrypted, progress_percent, threshold};
use native_intelligence::decryption_views;
use native_intelligence::operative_pairs::{self, PAIRS};
use native_intelligence::raid_tally_race;
use native_intelligence::raids::{self, RAIDS};
use native_intelligence::who_spies_on_whom_matrix;
use replay_data::rows::{
    CountryLinkRow, CryptologyRow, IntelNetworkSummaryRow, OperativeMembershipRow, RaidIntelInputRow, RaidRow, Recorded, TableId, TagNameRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program, Side};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::tooltip::TipValue;
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};
use widget_models::heat::{Entry, MatrixModel};
use widget_models::meter::col as mcol;

fn identities() -> Identities {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (tag, name, index) in [("KRR", "Korr Republic", 0), ("QRR", "Qorr Commonwealth", 1), ("MNN", "Menn Directorate", 2), ("PQQ", "Peqq Freeholds", 3)] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    identities
}

struct CryptoDefs {
    present: bool,
}

impl DefinitionSource for CryptoDefs {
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

    fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
        if !self.present {
            return Err(format!("Define {section}.{name} absent from test definitions"));
        }
        match (section, name) {
            ("NOperatives", "CRYPTO_BASE_CRYPTO_LEVEL") => Ok(210_000),
            ("NOperatives", "CRYPTO_CRYPTO_LEVEL_PER_CRYPTO_UPGRADE") => Ok(330_000),
            _ => Err(format!("Define {section}.{name} absent")),
        }
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(if self.present { b"p7-crypto-defs-present-v1" } else { b"p7-crypto-defs-absent-v1" });
    }
}

fn known_text(s: &str) -> Cell {
    Cell::Text(TextValue::Known(Text::new(s).unwrap()))
}

fn countries_state(entries: &[(u32, &str, &str, Paint)]) -> Arc<State> {
    let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for &(slot, tag, name, paint) in entries {
        let art = Cell::Art(dataset::art::flag([tag], tag));
        table.push(RowKey::new(format!("{tag}#{slot}")), vec![known_text(name), Cell::Paint(paint), art, known_text(tag)]).unwrap();
    }
    Arc::new(State::new(table))
}

fn factories_state(entries: &[(u32, &str, i64)]) -> Arc<State> {
    let mut table = Table::new(vec![
        Column::new(dataset::NAME.key, dataset::NAME.label),
        Column::new("all.built", "Factories").format(Format::Integer),
    ]);
    for &(slot, tag, built) in entries {
        table.push(RowKey::new(format!("{tag}#{slot}")), vec![known_text(tag), count(Some(built), None, None)]).unwrap();
    }
    Arc::new(State::new(table))
}

fn entry_at<'a>(model: &'a MatrixModel, row: &str, col: &str) -> &'a Entry {
    let r = model.rows.position(&RowKey::from(row)).unwrap_or_else(|| panic!("missing matrix row {row}"));
    let cells_col = model.rows.column("cells").unwrap();
    let absent_col = model.rows.column("absent").unwrap();
    let entries = model.rows.get(r, cells_col).unwrap().entries();
    if let Ok(i) = entries.binary_search_by(|(k, _)| (**k).cmp(col)) {
        return &entries[i].1;
    }
    model.rows.get(r, absent_col).unwrap().entry().unwrap()
}

fn cell<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("missing row {key}"));
    state.table.cell(row, state.table.column(col).unwrap())
}

#[test]
fn who_spies_on_whom_matrix_shows_operative_pairs_unknown_targets_and_unheld_tags() {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
            TagNameRow { number: 2, tag: b"PQQ".to_vec() },
        ]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101), holder("PQQ", 2, 2, 102)]);
        let mut rows = vec![
            OperativeMembershipRow { id: 1, owner_country: 100, roster_country: 100, roster_kind: 0, assignment: 3, action_variant: Some(1), target_country: Recorded::Value(Some(101)), name: Recorded::Value(b"Ash Vole".to_vec()), ..Default::default() },
            OperativeMembershipRow { id: 2, owner_country: 100, roster_country: 100, roster_kind: 0, assignment: 3, action_variant: Some(1), target_country: Recorded::Value(Some(101)), name: Recorded::Value(b"Pale Lynx".to_vec()), ..Default::default() },
            OperativeMembershipRow { id: 3, owner_country: 100, roster_country: 100, roster_kind: 0, assignment: 3, action_variant: Some(1), target_country: Recorded::Value(Some(102)), name: Recorded::NotRecorded, ..Default::default() },
            OperativeMembershipRow { id: 4, owner_country: 101, roster_country: 101, roster_kind: 0, assignment: 3, action_variant: Some(2), target_country: Recorded::NotRecorded, ..Default::default() },
        ];
        rows.sort_by_key(|r| (u128::from(r.id) << 40) | (u128::from(r.roster_country) << 8) | u128::from(r.roster_kind));
        if hour != 4 {
            snapshot(synthetic, TableId::OperativeMemberships, &rows);
        }
    });
    let campaign = Campaign { facts: Facts { identities: Arc::new(identities()), ..Facts::default() }, recording, stretches: vec![(0, 0, 7)], span: Span::new(0, 7).unwrap(), witnessed: BTreeMap::new() };
    let pair_states = dataset_fixtures::states(&campaign, Registration::Chain(&operative_pairs::DATASET), &PAIRS.instance(PAIRS.defaults()));
    let country_states = dataset_fixtures::states(&campaign, Registration::Chain(&dataset::countries::DATASET), &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()));

    let view = &who_spies_on_whom_matrix::MATRIX_VIEW;
    assert_eq!(view.hosted(), Ok(()));
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("who-spies-on-whom", "matrix", "Who Spies On Whom", "Matrix", "Intelligence"));
    let Program::Stamped(views::Stamped::HeatMatrix(project)) = view.program else { panic!("matrix view is HeatMatrix") };
    let mut agencies = Table::new(native_intelligence::agencies::AGENCIES.columns.iter().map(|c| Column::new(c.key, c.label).format(Format::Integer)).collect());
    let agency = |active: i64, maximum: i64, status: Cell| {
        let mut cells: Vec<Cell> = native_intelligence::agencies::AGENCIES.columns.iter().map(|_| Cell::Empty).collect();
        let at = |key: &str| native_intelligence::agencies::AGENCIES.columns.iter().position(|c| c.key == key).unwrap();
        cells[at("active")] = Cell::Value(Value::known(Fixed::from(active)));
        cells[at("maximum")] = Cell::Value(Value::known(Fixed::from(maximum)));
        cells[at("status")] = status;
        cells
    };
    agencies.push(RowKey::from("KRR#0"), agency(3, 5, Cell::Empty)).unwrap();
    agencies.push(RowKey::from("MNN#1"), agency(0, 1, known_text("Not created"))).unwrap();
    let sides = [Side::Read(Arc::new(country_states[&0].clone())), Side::Read(Arc::new(State::new(agencies)))];
    let beside = Beside::new(view.beside(), &sides);
    let opts = view.options([]).unwrap();
    let model = project(&opts, &pair_states[&0], &Population::default(), &beside, 0).unwrap();
    let side = |row: &str, col: &str| {
        let r = model.rows.position(&RowKey::from(row)).unwrap();
        model.rows.column(col).and_then(|c| model.rows.get(r, c)).map(|cell| cell.base().clone())
    };
    assert_eq!(side("KRR#0", "margin"), Some(Cell::Value(Value::known(Fixed::from(3)))), "a spy's active operatives beside it");
    assert_eq!(side("KRR#0", "cap"), Some(Cell::Value(Value::known(Fixed::from(5)))), "out of its maximum");
    for key in ["MNN#1", "PQQ#2"] {
        assert!(matches!(side(key, "trailing"), Some(Cell::Text(TextValue::NotApplicable(why))) if why.as_str() == "No Agency"), "{key} has no agency to count operatives for");
    }
    let said = |row: &str| widget_models::heat::matrix_facts::row(&model, model.rows.position(&RowKey::from(row)).unwrap());
    assert_eq!((said("MNN#1").speech(), said("MNN#1").tip_rows().len()), ("No Agency".to_owned(), 1), "a country with no agency has no operatives to count: its row says so, never that its operatives were not recorded");
    assert_eq!(said("KRR#0").speech(), "Active 3 of 5", "a spy still counts its active operatives");
    assert_eq!(model.spec.0.margin.as_ref().map(|m| &*m.header), Some("Active"), "the margin counts every active operative, home and abroad, so it is never read as the cells' sum");
    assert_eq!(model.spec.0.axes.as_ref().map(|a| (&*a.rows, &*a.columns)), Some(("Agency", "Target")), "the matrix says which way it reads");
    let order: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    let held: Vec<&str> = model.columns.rows().iter().map(|r| r.key.as_str()).filter(|k| *k != "unknown").collect();
    assert_eq!(order, held, "one order on both axes, the unknown-target column last");
    let following = project(&view.options([("follow".to_owned(), OptionValue::Country(Some(Arc::from("MNN"))))]).unwrap(), &pair_states[&0], &Population::default(), &beside, 0).unwrap();
    assert_eq!(following.spec.0.followed, Some(RowKey::from("MNN#1")), "the matrix names its Always Show row");

    assert_eq!(entry_at(&model, "KRR#0", "MNN#1"), &Entry::Value(Value::known(Fixed::from(2))));
    assert_eq!(entry_at(&model, "KRR#0", "PQQ#2"), &Entry::Value(Value::known(Fixed::from(1))));
    assert_eq!(entry_at(&model, "PQQ#2", "KRR#0"), &Entry::Value(Value::Zero), "a spy whose every operative was read has none in a target it holds no operative in: a known zero, not a pair the reading does not apply to");
    assert!(matches!(entry_at(&model, "MNN#1", "KRR#0"), Entry::Value(Value::NotRecorded(r)) if r.as_str().contains("not recorded")), "a spy with unknown-target operatives is not known to have none elsewhere");
    assert!(matches!(entry_at(&model, "MNN#1", "unknown"), Entry::Value(Value::NotRecorded(r)) if r.as_str().contains("not recorded")), "an operative whose target was not recorded is not counted");

    let tip = |row: &str, column: &str| {
        let i = model.rows.position(&RowKey::from(row)).unwrap();
        widget_models::heat::cell_tips(&model, i, column).into_iter().map(|r| (r.label, r.value)).collect::<Vec<_>>()
    };
    assert_eq!(tip("KRR#0", "MNN#1"), [("Names".to_owned(), TipValue::Text("Ash Vole, Pale Lynx".to_owned()))], "a pair's hover names its operatives");
    assert!(matches!(tip("KRR#0", "PQQ#2").as_slice(), [(label, TipValue::Partial { figure, .. })] if label == "Names" && figure == "\u{2014}"), "a name that is not recorded is a dash: {:?}", tip("KRR#0", "PQQ#2"));
    assert!(tip("PQQ#2", "KRR#0").is_empty() && tip("MNN#1", "KRR#0").is_empty(), "an empty pair carries no facts; its card says None Between Them");

    let top2 = view.options([("top".to_owned(), OptionValue::Count(Some(2)))]).unwrap();
    let top_model = project(&top2, &pair_states[&0], &Population::default(), &beside, 0).unwrap();
    let keys: Vec<&str> = top_model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["KRR#0", "MNN#1"], "top 2 by operatives sent and received");

    let with_unheld = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR"), Arc::from("VZZ")]))]).unwrap();
    let unheld_model = project(&with_unheld, &pair_states[&0], &Population::default(), &beside, 0).unwrap();
    assert!(matches!(entry_at(&unheld_model, "KRR#0", "unheld:VZZ"), Entry::Value(Value::NotRecorded(r)) if r.as_str().contains("This country was not held")));
    assert!(project(&opts, &pair_states[&4], &Population::default(), &beside, 4).unwrap_err().to_string().contains("Operatives are"));
}

#[test]
fn raid_tally_race_ranks_countries_by_chosen_count_from_the_raids_series() {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        let rows = match hour {
            0 => vec![RaidRow { reference_type: 1, id: 1, parent_slot: 0, phase: 4, outcome: 0, ..Default::default() }],
            1 => vec![
                RaidRow { reference_type: 1, id: 1, parent_slot: 0, phase: 5, outcome: 3, travelled: Some(5), ..Default::default() },
                RaidRow { reference_type: 1, id: 2, parent_slot: 1, phase: 4, outcome: 0, ..Default::default() },
            ],
            2 => vec![
                RaidRow { reference_type: 1, id: 2, parent_slot: 1, phase: 5, outcome: 2, travelled: Some(5), ..Default::default() },
                RaidRow { reference_type: 1, id: 3, parent_slot: 1, phase: 4, outcome: 0, ..Default::default() },
            ],
            _ => Vec::new(),
        };
        if hour != 4 {
            snapshot(synthetic, TableId::Raids, &rows);
        }
    });
    let campaign = Campaign { facts: Facts { identities: Arc::new(identities()), ..Facts::default() }, recording, stretches: vec![(0, 0, 5)], span: Span::new(0, 5).unwrap(), witnessed: BTreeMap::new() };
    let countries = dataset_fixtures::states(&campaign, Registration::Chain(&dataset::countries::DATASET), &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()));
    let view = &raid_tally_race::RACE;
    assert_eq!(view.hosted(), Ok(()));
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("raid-tally", "race", "Raid Tally", "Race", "Intelligence"));
    let Program::Stamped(views::Stamped::Bars(project)) = view.program else { panic!("raid-tally/race is stamped bars") };
    assert!(view.reads[0].params.is_empty(), "one raids instance holds both counts");

    let instance = RAIDS.instance(RAIDS.defaults());
    let series = dataset_fixtures::series(&campaign, Registration::Stream(&raids::DATASET), &instance);
    let mut held_h2 = BTreeMap::new();
    for slot in [0u64, 1] {
        for part in [raids::LAUNCHED, raids::SUCCEEDED] {
            let key = views::series::part_key(slot, part);
            held_h2.insert(key, series.at(2, key));
        }
    }
    assert_eq!(held_h2[&views::series::part_key(1, raids::SUCCEEDED)], dataset_fixtures::Held::Value(0), "a limited success is not a success: a held country has succeeded zero times");
    let raw_state = views::series::state(&RAIDS, &held_h2);
    let sides = [Side::Read(Arc::new(countries[&2].clone()))];
    let beside = Beside::new(view.beside(), &sides);
    let labelled = views::series::label_state(&raw_state, &beside);
    let pop = dataset::rows::population(&labelled);
    let keys = |model: &widget_models::bars::BarsModel| model.rows.rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>();

    let opts = view.options([]).unwrap();
    assert_eq!(opts.choice("count"), "both", "the old default shows launches and successes together");
    let both = project(&opts, &labelled, &pop, &beside, 2).unwrap();
    assert_eq!(keys(&both), ["MNN#1", "KRR#0"], "Menn launched 2 raids vs Korr's 1: Both ranks by launches");
    assert_eq!(both.spec.0.form, widget_models::bars::Form::Race);
    let value = both.rows.column(widget_models::bars::col::VALUE).unwrap();
    let readout = both.rows.column(widget_models::bars::col::READOUT).unwrap();
    assert_eq!(both.rows.cell(1, value).value(), Some(&Value::known(Fixed::from(1))));
    let said = |row: usize| both.rows.cell(row, readout).text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    assert_eq!((said(0).as_deref(), said(1).as_deref()), (Some("0 / 2"), Some("1 / 1")), "the readout gives successes over launches, as the legend parts them");
    assert_eq!(both.spec.0.readout_header.as_deref(), Some(native_intelligence::raid_tally_race::READOUT_KEY), "and its key says which figure is which");
    let part = |row: usize, label: &str| {
        let at = both.rows.columns().iter().position(|c| c.key.starts_with(widget_models::bars::col::PART) && &*c.label == label).unwrap_or_else(|| panic!("a {label} part"));
        both.rows.cell(row, at).value().cloned()
    };
    assert_eq!((part(0, "Succeeded"), part(0, "Other Launched")), (Some(Value::known(Fixed::ZERO)), Some(Value::known(Fixed::from(2)))), "Menn's launches are all other launched");
    assert_eq!((part(1, "Succeeded"), part(1, "Other Launched")), (Some(Value::known(Fixed::from(1))), Some(Value::known(Fixed::ZERO))), "Korr's one launch succeeded");

    let launched = project(&view.options([("count".to_owned(), OptionValue::Choice("launched".into()))]).unwrap(), &labelled, &pop, &beside, 2).unwrap();
    assert_eq!(keys(&launched), ["MNN#1", "KRR#0"]);
    assert!(launched.rows.columns().iter().all(|c| !c.key.starts_with(widget_models::bars::col::PART)), "one count draws plain bars");
    let succeeded = project(&view.options([("count".to_owned(), OptionValue::Choice("succeeded".into()))]).unwrap(), &labelled, &pop, &beside, 2).unwrap();
    assert_eq!(keys(&succeeded), ["KRR#0"], "only a country with a counted success enters the race of successes");
}

fn decryption_campaign(defs_present: bool) -> Campaign {
    decryption_runs(defs_present, &[(0, 32)], 0, vec![(0, 0, 18), (0, 21, 25)], 25)
}

fn decryption_runs(defs_present: bool, runs: &[(i32, u32)], per_run: u32, stretches: Vec<(u32, i32, i32)>, last: i32) -> Campaign {
    let recording = dataset::testing::recording_runs(runs, |synthetic, run, at| {
        let hour = run * per_run + at;
        snapshot(synthetic, TableId::TagNames, &[
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
            TagNameRow { number: 2, tag: b"PQQ".to_vec() },
            TagNameRow { number: 3, tag: b"QRR".to_vec() },
        ]);
        if hour != 12 {
            let slot0 = if hour >= 15 { holder("QRR", 3, 0, 100) } else { holder("KRR", 0, 0, 100) };
            snapshot(synthetic, TableId::TagHolders, &[slot0, holder("MNN", 1, 1, 101), holder("PQQ", 2, 2, 102)]);
        }
        snapshot(synthetic, TableId::CountryLinks, &[
            CountryLinkRow { id: 100, canonical_slot: 0 },
            CountryLinkRow { id: 101, canonical_slot: 1 },
            CountryLinkRow { id: 102, canonical_slot: 2 },
            CountryLinkRow { id: 201, canonical_slot: 1 },
        ]);
        if hour != 10 {
            let mut rows = vec![
                CryptologyRow { owner_country: 100, target_country: 201, amount_raw: if hour >= 6 { 540_000 } else { 270_000 }, bonus_days: 0, bonus_active: 0, decrypting: 1, ordinal: Recorded::Value(0) },
                CryptologyRow { owner_country: 101, target_country: 100, amount_raw: 100_000, bonus_days: 0, bonus_active: 0, decrypting: 0, ordinal: Recorded::Value(1) },
                CryptologyRow { owner_country: 100, target_country: 102, amount_raw: 900_000, bonus_days: 14, bonus_active: 1, decrypting: 0, ordinal: Recorded::Value(2) },
                CryptologyRow {
                    owner_country: 102,
                    target_country: 100,
                    amount_raw: match hour {
                        1 | 2 => 50_000,
                        7.. => 10_000,
                        _ => 0,
                    },
                    bonus_days: 0,
                    bonus_active: 0,
                    decrypting: u8::from(matches!(hour, 1 | 2 | 7..)),
                    ordinal: Recorded::Value(3),
                },
                CryptologyRow { owner_country: 777, target_country: 100, amount_raw: 50_000, bonus_days: 0, bonus_active: 0, decrypting: 1, ordinal: Recorded::Value(4) },
            ];
            rows.sort_by_key(|r| (u128::from(r.owner_country) << 32) | u128::from(r.target_country));
            snapshot(synthetic, TableId::Cryptology, &rows);
        }
        if hour != 5 {
            let mut inputs = vec![
                RaidIntelInputRow { country: 100, crypto_strength: Some(100_000), ..Default::default() },
                RaidIntelInputRow { country: 201, crypto_strength: Some(100_000), ..Default::default() },
                RaidIntelInputRow { country: 102, crypto_strength: None, ..Default::default() },
            ];
            inputs.sort_by_key(|r| r.country);
            snapshot(synthetic, TableId::RaidIntelInputs, &inputs);
        }
    });
    let facts = Facts { identities: Arc::new(identities()), definitions: Arc::new(Definitions::with_source(Arc::new(CryptoDefs { present: defs_present }))), ..Facts::default() };
    Campaign { facts, recording, stretches, span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn decryption_carries_an_attempt_s_start_across_a_load() {
    let loaded = decryption_runs(true, &[(0, 8), (8, 11)], 8, vec![(0, 0, 7), (1, 8, 18)], 18);
    let states = dataset_fixtures::states(&loaded, Registration::Chain(&decryption::DATASET), &DECRYPTION.instance(DECRYPTION.defaults()));
    assert_eq!(cell(&states[&9], "2>0", "started"), &Cell::Value(Value::known(Fixed::from(7))), "an attempt dated before a load that missed no hours keeps its start after it");
}

#[test]
fn decryption_math_matches_cryptology_rules_and_dataset_tracks_ciphers_honestly() {
    let d = CipherDefines { base: 200_000, upgrade: 300_000 };
    assert_eq!(threshold(149_999, d), 500_000);
    assert_eq!(threshold(150_000, d), 800_000);
    assert_eq!(threshold(-150_000, d), -400_000);
    assert_eq!(fully_decrypted(799_999, 0, Some(800_000)), Some(false));
    assert_eq!(fully_decrypted(800_000, 0, Some(800_000)), Some(true));
    assert_eq!(fully_decrypted(-1, 7, None), Some(true));
    assert_eq!(fully_decrypted(0, 0, None), None);
    assert_eq!(progress_percent(270_000, 0, 540_000), Some(50));
    assert_eq!([progress_percent(1, 0, 540_000), progress_percent(2_699, 0, 540_000), progress_percent(2_700, 0, 540_000)], [Some(0), Some(0), Some(1)], "near-zero points read 0%; the game's floor of 1 picks its meter's first frame, not a percentage");
    assert_eq!(progress_percent(-5_400, 0, 540_000), Some(0));
    assert_eq!(progress_percent(0, 1, 540_000), Some(100));

    let states = dataset_fixtures::states(&decryption_campaign(true), Registration::Chain(&decryption::DATASET), &DECRYPTION.instance(DECRYPTION.defaults()));
    let h0 = &states[&0];
    assert_eq!(h0.missing, None);
    assert_eq!(h0.population.unplaced, 1, "unheld owner 777 is counted as not placed");
    assert_eq!(cell(h0, "0>1", "progress"), &Cell::Value(Value::known(Fixed::integer(50))));
    assert_eq!(cell(h0, "0>1", "status"), &known_text(STATUS_DECRYPTING));
    assert_eq!(cell(h0, "1>0", "status"), &known_text(STATUS_PAUSED));
    assert_eq!(cell(h0, "0>2", "status"), &known_text(STATUS_BROKEN), "active bonus short-circuits even without target strength");
    assert!(matches!(cell(h0, "0>2", "progress"), Cell::Value(Value::Partial { value, bound: Bound::Partial, .. }) if *value == Fixed::integer(100)));
    assert_eq!(cell(h0, "0>2", "bonus-days"), &Cell::Value(Value::known(Fixed::integer(14))));
    assert!(h0.table.position(&RowKey::from("2>0")).is_none(), "idle zero-amount pair is not shown");

    let h5 = &states[&5];
    assert_eq!(h5.missing, None, "missing RaidIntelInputs does not refuse the hour");
    assert!(matches!(cell(h5, "0>1", "progress"), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("not recorded")));
    assert!(matches!(cell(h5, "0>1", "status"), Cell::Text(TextValue::NotRecorded(_))));
    assert_eq!(cell(h5, "0>2", "status"), &known_text(STATUS_BROKEN));

    let h6 = &states[&6];
    assert_eq!(cell(h6, "0>1", "progress"), &Cell::Value(Value::known(Fixed::integer(100))));
    assert_eq!(cell(h6, "0>1", "status"), &known_text(STATUS_BROKEN));

    assert!(states[&10].missing.as_deref().is_some_and(|w| w.contains("Ciphers are")));
    assert!(states[&12].missing.is_some());
    assert!(states[&19].missing.is_some());
    assert_eq!(cell(&states[&21], "0>1", "status"), &known_text(STATUS_BROKEN));

    let seen = |hour: i64| Cell::Value(Value::partial(Fixed::from(hour), widget_data::value::Reason::new(decryption::SEEN_LATE).unwrap(), Bound::Partial));
    let none = |why: &str| Cell::Value(Value::NotApplicable(widget_data::value::Reason::new(why).unwrap()));
    let from_start = Cell::Value(Value::known(Fixed::from(0)));
    assert_eq!((cell(h0, "0>1", "started"), cell(h0, "0>1", "broken-at")), (&from_start, &none(decryption::NOT_BROKEN)), "an attempt already under way when the recording began is shown as of its first hour, and is not broken yet");
    assert_eq!((cell(h0, "0>2", "started"), cell(h0, "0>2", "broken-at")), (&from_start, &from_start), "a cipher already broken when the recording began is broken as of its first hour");
    assert_eq!((cell(h6, "0>1", "started"), cell(h6, "0>1", "broken-at")), (&from_start, &seen(6)), "broken at hour 6, but whether it was broken at hour 5 is not known, so no later than hour 6");
    assert_eq!(cell(&states[&2], "2>0", "started"), &seen(1), "an attempt that begins with no earlier attempt seen ending began no later than the first hour it is seen");
    assert!(states[&4].table.position(&RowKey::from("2>0")).is_none(), "the attempt ended at hour 3");
    assert_eq!(cell(&states[&7], "2>0", "started"), &Cell::Value(Value::known(Fixed::from(7))), "after an attempt was seen ending, the next one is dated exactly");
    assert_eq!((cell(&states[&11], "0>1", "started"), cell(&states[&11], "0>1", "broken-at")), (&seen(11), &seen(11)), "after an hour whose ciphers were not read, an attempt is dated from the next hour read");
    assert_eq!(cell(&states[&11], "2>0", "started"), &seen(11));
    assert_eq!(cell(&states[&21], "0>1", "started"), &seen(21), "a new run dates attempts from its own first hour");

    let no_defs = dataset_fixtures::states(&decryption_campaign(false), Registration::Chain(&decryption::DATASET), &DECRYPTION.instance(DECRYPTION.defaults()));
    assert!(matches!(cell(&no_defs[&0], "0>1", "threshold"), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("The game's cipher rules could not be read from the recording")));
    assert_eq!(cell(&no_defs[&0], "0>2", "status"), &known_text(STATUS_BROKEN));
}

#[test]
fn decryption_ciphers_and_matrix_project_sections_progress_and_unheld_tags() {
    let states = dataset_fixtures::states(&decryption_campaign(true), Registration::Chain(&decryption::DATASET), &DECRYPTION.instance(DECRYPTION.defaults()));
    let countries = countries_state(&[
        (0, "KRR", "Korr Republic", Paint::Series(0)),
        (1, "MNN", "Menn Directorate", Paint::Series(1)),
        (2, "PQQ", "Peqq Freeholds", Paint::Series(2)),
    ]);

    let ciphers = &decryption_views::CIPHERS;
    assert_eq!(ciphers.hosted(), Ok(()));
    assert_eq!((ciphers.kind, ciphers.view, ciphers.title, ciphers.label, ciphers.group), ("decryption", "ciphers", "Decryption", "Ciphers", "Intelligence"));
    let Program::Stamped(views::Stamped::Meter(project_ciphers)) = ciphers.program else { panic!("ciphers is Meter") };
    let sides = [Side::Read(Arc::clone(&countries))];
    let beside = Beside::new(ciphers.beside(), &sides);
    let opts = ciphers.options([]).unwrap();
    let model = project_ciphers(&opts, &states[&0], &Population::default(), &beside, 0).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["decrypting", "0>1", "paused", "1>0", "broken", "0>2"]);
    let caption = |row: &str| model.rows.cell(model.rows.position(&RowKey::from(row)).unwrap(), model.rows.column(mcol::CAPTION).unwrap()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    assert_eq!((caption("decrypting").as_deref(), caption("paused")), (Some("1 Paused \u{b7} 1 Broken"), None), "the first heading counts the groups below it, so they read before any scrolling");
    let note_col = model.rows.column(mcol::NOTE).unwrap();
    assert_eq!(model.rows.cell(5, note_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("14 Bonus Days"));
    let day = widget_data::date::format_day;
    let text_at = |row: &str, column: usize| model.rows.cell(model.rows.position(&RowKey::from(row)).unwrap(), column).text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    let fact_col = |label: &str| model.rows.columns().iter().position(|c| c.key.starts_with(mcol::FACT) && &*c.label == label).unwrap_or_else(|| panic!("no {label} fact"));
    let chip_col = model.rows.column(mcol::CHIP).expect("broken ciphers are chips");
    assert_eq!(text_at("0>2", chip_col), Some(day(0)), "a broken cipher is a chip that says when it broke");
    assert_eq!(model.rows.cell(5, model.rows.column(mcol::LINE).unwrap()), &Cell::Key(RowKey::from("owner:0")), "grouped under its decryptor");
    assert_eq!(&*model.rows.columns()[chip_col].label, "Broken");
    assert_eq!((text_at("0>2", fact_col("Started")), text_at("0>2", chip_col)), (Some(day(0)), Some(day(0))), "its hover dates the attempt and the break");
    assert_eq!((text_at("0>1", fact_col("Started")), text_at("0>1", chip_col)), (Some(day(0)), None), "a cipher not broken has no break date");
    let sub_col = model.rows.column(mcol::SUB);
    assert!(sub_col.is_none_or(|c| text_at("0>1", c).is_none() && text_at("1>0", c).is_none()), "a cipher under its status heading does not repeat the status beneath its name");

    let chosen = |tag: &str, role: Option<&str>| {
        let mut given = vec![("countries".to_owned(), OptionValue::Countries(vec![Arc::from(tag)]))];
        given.extend(role.map(|role| ("role".to_owned(), OptionValue::Choice(Arc::from(role)))));
        let model = project_ciphers(&ciphers.options(given).unwrap(), &states[&0], &Population::default(), &beside, 0).unwrap();
        model.rows.rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(chosen("PQQ", Some("target")), ["broken", "0>2"], "as the target, the ciphers others hold against the country");
    assert_eq!(chosen("KRR", None), ["decrypting", "0>1", "broken", "0>2"], "by default the chosen country is matched as the decryptor");
    assert!(chosen("PQQ", None).is_empty(), "a country that decrypts nothing has no rows as the decryptor");

    let matrix_view = &decryption_views::MATRIX;
    assert_eq!(matrix_view.hosted(), Ok(()));
    assert_eq!((matrix_view.kind, matrix_view.view, matrix_view.title, matrix_view.label, matrix_view.group), ("decryption", "matrix", "Decryption", "Who Reads Whom", "Intelligence"));
    let Program::Stamped(views::Stamped::HeatMatrix(project_matrix)) = matrix_view.program else { panic!("matrix is HeatMatrix") };
    let m_beside = Beside::new(matrix_view.beside(), &sides);
    let m_opts = matrix_view.options([]).unwrap();
    let mmodel = project_matrix(&m_opts, &states[&0], &Population::default(), &m_beside, 0).unwrap();
    assert_eq!(entry_at(&mmodel, "KRR#0", "MNN#1"), &Entry::Value(Value::known(Fixed::integer(50))));
    let following = project_matrix(&matrix_view.options([("follow".to_owned(), OptionValue::Country(Some(Arc::from("PQQ"))))]).unwrap(), &states[&0], &Population::default(), &m_beside, 0).unwrap();
    assert_eq!(following.spec.0.followed, Some(RowKey::from("PQQ#2")), "a matrix built by the shared view names its Always Show row");
    assert!(matches!(entry_at(&mmodel, "PQQ#2", "KRR#0"), Entry::Value(Value::NotApplicable(_))));
    assert_eq!(entry_at(&mmodel, "KRR#0", "PQQ#2"), &Entry::category("broken"), "a broken cipher is its own colour");
    assert_eq!(entry_at(&mmodel, "MNN#1", "KRR#0"), &Entry::category("paused"), "and a paused one is grey");
    let census_missing = mmodel.rows.rows().iter().enumerate().any(|(i, _)| {
        let absent = mmodel.rows.get(i, mmodel.rows.column("absent").unwrap()).unwrap().entry().unwrap();
        matches!(absent, Entry::Value(Value::NotRecorded(_)))
    });
    assert!(!census_missing, "a pair with no row on an hour that was read is empty, never Not Recorded");
    let tip = |row: &str, column: &str| {
        let i = mmodel.rows.position(&RowKey::from(row)).unwrap();
        widget_models::heat::cell_tips(&mmodel, i, column).into_iter().map(|r| (r.label, r.value)).collect::<Vec<_>>()
    };
    let status = |s: &str| ("Status".to_owned(), TipValue::Text(s.into()));
    let broken = tip("KRR#0", "PQQ#2");
    assert_eq!(broken[0].0, "Progress", "a broken pair's hover gives its progress: {broken:?}");
    let at = |label: &str| (label.to_owned(), TipValue::Text(day(0)));
    assert_eq!(broken[1..], [status("Broken"), at("Started"), at("Broken")], "then its status, and when it started and broke: held when the recording began, as of its first hour");
    assert_eq!(tip("KRR#0", "MNN#1"), [status("Decrypting"), at("Started")], "a pair not broken gives no break date");

    let unheld_opts = matrix_view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR"), Arc::from("VZZ")]))]).unwrap();
    let umodel = project_matrix(&unheld_opts, &states[&0], &Population::default(), &m_beside, 0).unwrap();
    assert!(matches!(entry_at(&umodel, "unheld:VZZ", "MNN#1"), Entry::Value(Value::NotRecorded(r)) if r.as_str().contains("This country was not held")), "a chosen tag no country holds says so down the side");
    let axes = |tags: &[&str]| {
        let given = vec![("countries".to_owned(), OptionValue::Countries(tags.iter().map(|t| Arc::from(*t)).collect()))];
        let model = project_matrix(&matrix_view.options(given).unwrap(), &states[&0], &Population::default(), &m_beside, 0).unwrap();
        let rows = model.rows.rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>();
        let columns = model.columns.rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>();
        (rows, columns)
    };
    let (rows, columns) = axes(&["KRR", "PQQ"]);
    assert_eq!((rows.len(), &rows), (2, &columns), "the chosen countries are both axes, in one order");
    assert_eq!(matrix_view.options([]).unwrap().count("top"), None, "Who Reads Whom shows every country by default");
}

fn coverage_campaign() -> Campaign {
    coverage_campaign_shaped(false)
}

fn coverage_campaign_shaped(ten_in_part: bool) -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
            TagNameRow { number: 2, tag: b"PQQ".to_vec() },
        ]);
        if hour != 12 {
            snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101), holder("PQQ", 2, 2, 102)]);
        }
        snapshot(synthetic, TableId::CountryLinks, &[
            CountryLinkRow { id: 100, canonical_slot: 0 },
            CountryLinkRow { id: 101, canonical_slot: 1 },
            CountryLinkRow { id: 102, canonical_slot: 2 },
            CountryLinkRow { id: 201, canonical_slot: 0 },
        ]);
        let mut rows = vec![
            IntelNetworkSummaryRow { owner_country: 201, target_country: 101, ordinal: 0, covered_core_states: 2, covered_controlled_states: 4, covered_worth: 0, controlled_strength_sum: 20_725_000, core_strength_sum: 12_000_000, max_state_strength: 6_050_000 },
            IntelNetworkSummaryRow { owner_country: 101, target_country: 102, ordinal: 1, covered_core_states: 1, covered_controlled_states: if hour >= 6 { 3 } else { 1 }, covered_worth: 0, controlled_strength_sum: 90_000, core_strength_sum: 75_000, max_state_strength: 60_000 },
            IntelNetworkSummaryRow { owner_country: 102, target_country: 100, ordinal: 2, covered_core_states: -1, covered_controlled_states: 0, covered_worth: 0, controlled_strength_sum: 0, core_strength_sum: 0, max_state_strength: 0 },
            IntelNetworkSummaryRow { owner_country: 777, target_country: 100, ordinal: 3, covered_core_states: 1, covered_controlled_states: 1, covered_worth: 0, controlled_strength_sum: 50_000, core_strength_sum: 50_000, max_state_strength: 50_000 },
        ];
        rows.sort_by_key(|r| (u128::from(r.owner_country) << 32) | u128::from(r.target_country));
        if hour != 10 {
            snapshot(synthetic, TableId::IntelNetworkSummaries, &rows);
        } else if ten_in_part {
            snapshot_in_part(synthetic, TableId::IntelNetworkSummaries, &rows);
        }
    });
    Campaign { facts: Facts { identities: Arc::new(identities()), ..Facts::default() }, recording, stretches: vec![(0, 0, 15), (0, 18, 22)], span: Span::new(0, 22).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn an_hour_that_holds_the_networks_only_in_part_keeps_the_networks_it_read() {
    let states = dataset_fixtures::states(&coverage_campaign_shaped(true), Registration::Chain(&coverage::DATASET), &COVERAGE.instance(COVERAGE.defaults()));
    assert_eq!(states[&10].missing, None, "networks read in part keep their readings, never refused as not recorded");
    assert_eq!(cell(&states[&10], "1>2", "covered-controlled"), &Cell::Value(Value::known(Fixed::from(3))), "a network it read keeps its reading");
}

#[test]
fn coverage_dataset_and_matrix_handle_all_measures_bases_refusals_and_ranking() {
    let states = dataset_fixtures::states(&coverage_campaign(), Registration::Chain(&coverage::DATASET), &COVERAGE.instance(COVERAGE.defaults()));
    let h0 = &states[&0];
    assert_eq!(h0.missing, None);
    assert_eq!(h0.population.unplaced, 1);
    assert_eq!(cell(h0, "0>1", "covered-controlled"), &Cell::Value(Value::known(Fixed::from(4))));
    assert_eq!(cell(h0, "0>1", "covered-core"), &Cell::Value(Value::known(Fixed::from(2))));
    assert_eq!(cell(h0, "0>1", "strength-controlled"), &Cell::Value(Value::known(Fixed::from_i64(5_181_250, 5).unwrap())), "the game's strength sum of 207.25 over 4 covered states, a strength of 0 to 100 a state, is 51.8125%");
    assert_eq!(cell(h0, "0>1", "strength-core"), &Cell::Value(Value::known(Fixed::from_i64(6_000_000, 5).unwrap())));
    assert_eq!(cell(h0, "0>1", "strongest"), &Cell::Value(Value::known(Fixed::from_i64(6_050_000, 5).unwrap())), "the strongest state's 60.5 is 60.5%");
    assert!(matches!(cell(h0, "2>0", "strength-controlled"), Cell::Value(Value::NotApplicable(_))), "no state covered, no mean strength");
    assert!(matches!(cell(h0, "2>0", "strength-core"), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("below zero")), "a mean over an unread count is not recorded");
    assert!(matches!(cell(h0, "2>0", "covered-core"), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("below zero")));
    assert!(matches!(cell(h0, "0", "covered-controlled"), Cell::Value(Value::NotApplicable(_))));

    assert_eq!(cell(&states[&6], "1>2", "covered-controlled"), &Cell::Value(Value::known(Fixed::from(3))));
    assert!(states[&10].missing.as_deref().is_some_and(|w| w.contains("Intel networks are")));
    assert!(states[&12].missing.is_some());
    assert!(states[&16].missing.is_some());

    let countries = countries_state(&[
        (0, "KRR", "Korr Republic", Paint::Series(0)),
        (1, "MNN", "Menn Directorate", Paint::Series(1)),
        (2, "PQQ", "Peqq Freeholds", Paint::Series(2)),
    ]);
    let factories = factories_state(&[(0, "KRR", 50), (1, "MNN", 30), (2, "PQQ", 10)]);
    let view = &coverage_view::DEFAULT;
    assert_eq!(view.hosted(), Ok(()));
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("intel-network-coverage", "default", "Intel Network Coverage", "Matrix", "Intelligence"));
    assert_eq!(view.options(Vec::new()).unwrap().count("top"), Some(10), "the matrix opens on ten countries, an offered count");
    let Program::Stamped(views::Stamped::HeatMatrix(project)) = view.program else { panic!("coverage is HeatMatrix") };
    let sides = [Side::Read(countries), Side::Read(factories)];
    let beside = Beside::new(view.beside(), &sides);

    let covered_core = view.options([("basis".to_owned(), OptionValue::Choice("core".into()))]).unwrap();
    let m1 = project(&covered_core, h0, &Population::default(), &beside, 0).unwrap();
    assert_eq!(entry_at(&m1, "KRR#0", "MNN#1"), &Entry::Value(Value::known(Fixed::from(2))));
    assert!(matches!(entry_at(&m1, "PQQ#2", "KRR#0"), Entry::Value(Value::NotRecorded(r)) if r.as_str().contains("below zero")));
    let i = m1.rows.position(&RowKey::from("KRR#0")).unwrap();
    let tips = widget_models::heat::cell_tips(&m1, i, "MNN#1");
    let labels: Vec<&str> = tips.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["Controlled States", "Controlled Strength", "Core Strength", "Strongest State"], "a cell's hover gives every other measure of the pair");
    assert_eq!(tips[0].value, TipValue::Figure("4".into()));

    let strength = view.options([("measure".to_owned(), OptionValue::Choice("strength".into())), ("basis".to_owned(), OptionValue::Choice("controlled".into()))]).unwrap();
    let m2 = project(&strength, h0, &Population::default(), &beside, 0).unwrap();
    assert_eq!(entry_at(&m2, "KRR#0", "MNN#1"), &Entry::Value(Value::known(Fixed::from_i64(5_181_250, 5).unwrap())));

    let strongest = view.options([("measure".to_owned(), OptionValue::Choice("strongest".into())), ("top".to_owned(), OptionValue::Count(Some(2)))]).unwrap();
    let m3 = project(&strongest, h0, &Population::default(), &beside, 0).unwrap();
    let keys: Vec<&str> = m3.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["KRR#0", "MNN#1"]);
    assert_eq!(entry_at(&m3, "KRR#0", "MNN#1"), &Entry::Value(Value::known(Fixed::from_i64(6_050_000, 5).unwrap())));

    let unheld = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR"), Arc::from("VZZ")]))]).unwrap();
    let m4 = project(&unheld, h0, &Population::default(), &beside, 0).unwrap();
    assert!(matches!(entry_at(&m4, "KRR#0", "unheld:VZZ"), Entry::Value(Value::NotRecorded(r)) if r.as_str().contains("This country was not held")));
}
