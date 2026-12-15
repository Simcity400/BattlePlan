use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Arg, Facts, Identities, Identity, NameSource, Names, Registration, State};
use native_intelligence::agencies::{AGENCIES, DATASET};
use native_intelligence::agency_comparison;
use replay_data::rows::{AgencyUpgradeLevelRow, IntelligenceAgencyRow, TableId, TagHolderRow, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Direction, Fixed, Format, Reason, Text, TextValue, Value};

fn capture(campaign: &Campaign) -> BTreeMap<i32, State> {
    let instance = AGENCIES.instance(AGENCIES.defaults());
    dataset_fixtures::states(campaign, Registration::Chain(&DATASET), &instance)
}

struct AgencyNames;

impl NameSource for AgencyNames {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok(match key {
            "AGENCY_DEFENSE_LEVEL" => Some("Spy Shield: $LEVEL$".to_owned()),
            _ => None,
        })
    }

    fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        if key != "AGENCY_DEFENSE_LEVEL" {
            return self.lookup(key);
        }
        let level = args.iter().find_map(|(k, v)| (*k == "LEVEL").then_some(*v));
        Ok(match level {
            Some(Arg::Text(marker)) => Some(format!("Spy Shield: {marker}")),
            Some(Arg::Fixed5(raw)) => {
                let sign = if raw < 0 { "-" } else { "" };
                let abs = raw.unsigned_abs();
                let tenths = (abs + 5_000) / 10_000;
                Some(format!("Spy Shield: {sign}{}.{}", tenths / 10, tenths % 10))
            }
            _ => None,
        })
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"native-intelligence-agencies-names-v2");
    }
}

fn synthetic_identities() -> Identities {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (tag, name, index) in [
        ("KRR", "Korr Republic", 0),
        ("QRR", "Qorr Commonwealth", 1),
        ("MNN", "Menn Directorate", 2),
        ("PQQ", "Peqq Freeholds", 3),
        ("VXX", "Vexx League", 4),
        ("ZYY", "Zeyy Federation", 5),
    ] {
        identities.push(
            tag,
            0,
            Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) },
        );
    }
    identities
}

fn synthetic_agencies_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        let names = vec![
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
            TagNameRow { number: 2, tag: b"PQQ".to_vec() },
            TagNameRow { number: 3, tag: b"VXX".to_vec() },
            TagNameRow { number: 4, tag: b"ZYY".to_vec() },
            TagNameRow { number: 5, tag: b"QRR".to_vec() },
        ];
        snapshot(synthetic, TableId::TagNames, &names);
        if hour != 12 {
            let slot0 = if hour >= 15 { holder("QRR", 5, 0, 100) } else { holder("KRR", 0, 0, 100) };
            let holders: Vec<TagHolderRow> = vec![
                slot0,
                holder("MNN", 1, 1, 101),
                holder("PQQ", 2, 2, 102),
                holder("VXX", 3, 3, 103),
                holder("ZYY", 4, 4, 104),
            ];
            snapshot(synthetic, TableId::TagHolders, &holders);
        }
        if hour != 10 {
            let agencies = vec![
                IntelligenceAgencyRow {
                    country: 100,
                    created: 1,
                    name: b"\x11YSilver Bureau\x11!\0trailing".to_vec(),
                    defense_raw: 250_000,
                    active_count: 3,
                    unknown_f0: 5,
                    ..Default::default()
                },
                IntelligenceAgencyRow {
                    country: 101,
                    created: 0,
                    name: b"Uncreated Office".to_vec(),
                    defense_raw: 100_000,
                    active_count: 0,
                    unknown_f0: 1,
                    ..Default::default()
                },
                IntelligenceAgencyRow {
                    country: 102,
                    created: 1,
                    name: vec![0xff, 0xfe],
                    defense_raw: 300_000,
                    active_count: 1,
                    unknown_f0: 2,
                    ..Default::default()
                },
                IntelligenceAgencyRow {
                    country: 103,
                    created: 1,
                    name: b"Glass Watch".to_vec(),
                    defense_raw: 150_000,
                    active_count: 2,
                    unknown_f0: 4,
                    ..Default::default()
                },
                IntelligenceAgencyRow {
                    country: 104,
                    created: 1,
                    name: b"Cinder Desk".to_vec(),
                    defense_raw: 50_000,
                    active_count: 0,
                    unknown_f0: 2,
                    ..Default::default()
                },
                IntelligenceAgencyRow {
                    country: 777,
                    created: 1,
                    name: b"Orphan Desk".to_vec(),
                    defense_raw: 100_000,
                    active_count: 1,
                    unknown_f0: 1,
                    ..Default::default()
                },
                IntelligenceAgencyRow {
                    country: 778,
                    created: 0,
                    name: b"Orphan Uncreated".to_vec(),
                    defense_raw: 0,
                    active_count: 0,
                    unknown_f0: 0,
                    ..Default::default()
                },
            ];
            snapshot(synthetic, TableId::IntelligenceAgencies, &agencies);
        }
        if hour != 5 {
            let upgrades = vec![
                AgencyUpgradeLevelRow { country: 100, ordinal: 0, level: 2, identity_status: 0, ..Default::default() },
                AgencyUpgradeLevelRow { country: 100, ordinal: 1, level: 3, identity_status: 0, ..Default::default() },
                AgencyUpgradeLevelRow { country: 100, ordinal: 2, level: -1, identity_status: 0, ..Default::default() },
                AgencyUpgradeLevelRow { country: 102, ordinal: 0, level: 2, identity_status: 1, ..Default::default() },
                AgencyUpgradeLevelRow { country: 103, ordinal: 0, level: 1, identity_status: 0, ..Default::default() },
                AgencyUpgradeLevelRow { country: 103, ordinal: 2, level: 1, identity_status: 0, ..Default::default() },
            ];
            snapshot(synthetic, TableId::AgencyUpgradeLevels, &upgrades);
        }
    });
    let facts = Facts { identities: Arc::new(synthetic_identities()), names: Arc::new(Names::with_source(Arc::new(AgencyNames))), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: BTreeMap::new() }
}

fn cell<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("missing row {key}"));
    state.table.cell(row, state.table.column(col).unwrap())
}

#[test]
fn intelligence_agencies_covers_created_upgrades_defense_withheld_names_refusals_and_rekey() {
    let campaign = synthetic_agencies_campaign();
    let states = capture(&campaign);

    let h0 = &states[&0];
    assert_eq!(h0.missing, None);
    assert_eq!(h0.population.unplaced, 1, "only created unplaced agency 777 is counted");
    assert_eq!(cell(h0, "MNN#1", "status"), &Cell::Text(TextValue::Known(Text::new("Not created").unwrap())), "an agency not created has a row that says so");
    assert_eq!(cell(h0, "MNN#1", "maximum"), &Cell::Value(Value::known(Fixed::from(1i64))), "with its recorded figures");
    let no_agency = widget_data::value::Reason::new("No intelligence agency yet").unwrap();
    assert_eq!(
        (cell(h0, "MNN#1", native_intelligence::agencies::UPGRADE_KEY), cell(h0, "MNN#1", native_intelligence::agencies::UPGRADE_DAYS_LEFT)),
        (&Cell::Text(TextValue::NotApplicable(no_agency.clone())), &Cell::Value(Value::NotApplicable(no_agency))),
        "an agency not yet created has no upgrade in progress to miss: not applicable, never not recorded"
    );
    assert_eq!(cell(h0, "KRR#0", "status"), &Cell::Empty, "a created agency says nothing");

    assert_eq!(&*h0.table.columns()[h0.table.column("defense").unwrap()].label, "Spy Shield");
    assert_eq!(cell(h0, "KRR#0", "agency"), &Cell::Text(TextValue::Known(Text::new("Silver Bureau").unwrap())));
    assert_eq!(cell(h0, "KRR#0", "upgrades"), &Cell::Value(Value::known(Fixed::from(5i64))));
    assert_eq!(cell(h0, "KRR#0", "defense"), &Cell::Text(TextValue::Known(Text::new("2.5").unwrap())));
    assert_eq!(cell(h0, "KRR#0", "active"), &Cell::Value(Value::known(Fixed::from(3i64))));
    assert_eq!(cell(h0, "KRR#0", "maximum"), &Cell::Value(Value::known(Fixed::from(5i64))));
    assert_eq!(cell(h0, "KRR#0", "defense-level"), &Cell::Value(Value::known(Fixed::new(250_000, 5).unwrap())));

    assert!(matches!(cell(h0, "PQQ#2", "agency"), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("not text")));
    assert!(matches!(cell(h0, "PQQ#2", "upgrades"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("unauthenticated")));
    assert!(matches!(cell(h0, "VXX#3", "upgrades"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("ordinals")));
    assert_eq!(cell(h0, "ZYY#4", "upgrades"), &Cell::Value(Value::Zero));

    let h5 = &states[&5];
    assert_eq!(h5.missing, None, "missing upgrade levels does not refuse the hour");
    assert!(matches!(cell(h5, "KRR#0", "upgrades"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("not recorded")));
    assert_eq!(cell(h5, "KRR#0", "active"), &Cell::Value(Value::known(Fixed::from(3i64))));

    let h10 = &states[&10];
    assert!(h10.missing.as_deref().is_some_and(|why| why.contains("Intelligence agencies")), "missing agencies refuses hour: {:?}", h10.missing);
    assert_eq!(h10.table.len(), 0);

    let h12 = &states[&12];
    assert!(h12.missing.as_deref().is_some_and(|why| why.contains("Countries are")), "missing holders refuses hour: {:?}", h12.missing);

    let h15 = &states[&15];
    assert_eq!(h15.missing, None);
    assert!(h15.table.position(&RowKey::from("KRR#0")).is_none());
    assert_eq!(cell(h15, "QRR#0", "agency"), &Cell::Text(TextValue::Known(Text::new("Silver Bureau").unwrap())));

    let h21 = &states[&21];
    assert!(h21.missing.is_some());
    assert_eq!(h21.table.len(), 0);

    let h23 = &states[&23];
    assert_eq!(h23.missing, None);
    assert_eq!(cell(h23, "QRR#0", "maximum"), &Cell::Value(Value::known(Fixed::from(5i64))));

    let mut bare = synthetic_agencies_campaign();
    bare.facts.names = Arc::new(Names::default());
    let bare_states = capture(&bare);
    let bare_h0 = &bare_states[&0];
    assert_eq!(&*bare_h0.table.columns()[bare_h0.table.column("defense").unwrap()].label, "Counter-Intelligence");
    assert!(matches!(cell(bare_h0, "KRR#0", "defense"), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("defense level")));
    assert_eq!(cell(bare_h0, "KRR#0", "defense-level"), &Cell::Value(Value::known(Fixed::new(250_000, 5).unwrap())), "the recorded level stays when its text cannot be formatted");
}

#[test]
fn agency_comparison_view_shows_columns_options_and_withheld_defense() {
    let view = &agency_comparison::DEFAULT;
    let Program::Stamped(views::Stamped::Table(program)) = view.program else { panic!("agency comparison is a table view") };
    let text = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    let defense_why = Reason::new("Counter-intelligence requires the recorded AGENCY_DEFENSE_LEVEL format template").unwrap();
    let mut table = Table::new(vec![
        Column::new("name", "name"),
        Column::new("paint", "paint"),
        Column::new("art", "art"),
        Column::new("tag", "tag"),
        Column::new("agency", "Agency"),
        Column::new("upgrades", "Upgrades").format(Format::Integer),
        Column::new("defense", "Spy Shield"),
        Column::new("active", "Active Operatives").format(Format::Integer),
        Column::new("maximum", "Maximum Operatives").format(Format::Integer),
        Column::new("defense-level", "Counter-Intelligence Level").format(Format::Amount),
        Column::new("status", "Agency"),
    ]);
    table
        .push(
            RowKey::from("KRR#0"),
            vec![
                text("Korr Republic"),
                Cell::Paint(Paint::Series(0)),
                Cell::Art(dataset::art::flag(["KRR"], "KRR")),
                text("KRR"),
                text("Silver Bureau"),
                Cell::Value(Value::known(Fixed::from(5i64))),
                text("0.30"),
                Cell::Value(Value::known(Fixed::from(3i64))),
                Cell::Value(Value::known(Fixed::from(5i64))),
                Cell::Value(Value::known(Fixed::new(30_000, 5).unwrap())),
                Cell::Empty,
            ],
        )
        .unwrap();
    table
        .push(
            RowKey::from("VXX#3"),
            vec![
                text("Vexx League"),
                Cell::Paint(Paint::Series(1)),
                Cell::Empty,
                text("VXX"),
                text("Glass Watch"),
                Cell::Value(Value::known(Fixed::from(2i64))),
                Cell::Text(TextValue::NotRecorded(defense_why.clone())),
                Cell::Value(Value::known(Fixed::from(2i64))),
                Cell::Value(Value::known(Fixed::from(4i64))),
                Cell::Value(Value::NotRecorded(Reason::new("Counter-intelligence level was not recorded at this hour").unwrap())),
                Cell::Empty,
            ],
        )
        .unwrap();
    table
        .push(
            RowKey::from("ZYY#4"),
            vec![
                text("Zyyan Union"),
                Cell::Paint(Paint::Series(2)),
                Cell::Empty,
                text("ZYY"),
                text("Cinder Desk"),
                Cell::Value(Value::Zero),
                text("0.25"),
                Cell::Value(Value::Zero),
                Cell::Value(Value::known(Fixed::from(2i64))),
                Cell::Value(Value::known(Fixed::new(25_000, 5).unwrap())),
                Cell::Empty,
            ],
        )
        .unwrap();
    table
        .push(
            RowKey::from("MNN#1"),
            vec![
                text("Menn Directorate"),
                Cell::Paint(Paint::Series(3)),
                Cell::Empty,
                text("MNN"),
                text("Agency"),
                Cell::Value(Value::Zero),
                text("0.10000"),
                Cell::Value(Value::Zero),
                Cell::Value(Value::known(Fixed::from(1i64))),
                Cell::Value(Value::known(Fixed::new(10_000, 5).unwrap())),
                text("Not created"),
            ],
        )
        .unwrap();
    let state = State::new(table);
    let options = view.options(Vec::new()).unwrap();
    let model = program(&options, &state, &Population::default(), &Beside::NONE, 10).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["country", "sort:defense-level", "defense", "active", "agency", "upgrades"], "the ranked measure leads, active and maximum operatives share one column, and the agency's name and upgrades give way first");
    let def_col = model.column("defense").unwrap();
    let ops_col = model.column("active").unwrap();
    assert_eq!(&*model.columns()[ops_col].label, "Operatives");
    assert!(model.rows().position(&RowKey::from("MNN#1")).is_none(), "agencies not created are left out by default");
    assert!(!view.options(Vec::new()).unwrap().toggle("uncreated"));
    assert_eq!(&*model.columns()[def_col].label, "CI", "the head is short, so it is never cut");
    assert_eq!(model.look(def_col).hint.as_deref(), Some("Counter-Intelligence"), "and its hover spells it out");
    assert_eq!(model.spec().sort, Some((u16::try_from(def_col).unwrap(), Direction::Descending)));
    assert_eq!(model.spec().top, None, "the comparison opens on every agency, as the old one did");
    let by_active = view.options([("rank".to_owned(), OptionValue::Choice(Arc::from("active"))), ("top".to_owned(), OptionValue::Count(Some(2)))]).unwrap();
    let ranked = program(&by_active, &state, &Population::default(), &Beside::NONE, 10).unwrap();
    let active_col = ranked.column("active").unwrap();
    assert_eq!((ranked.spec().sort, ranked.spec().top), (Some((u16::try_from(active_col).unwrap(), Direction::Descending)), Some(2)), "the top countries by the chosen measure");
    assert_eq!(view.options(Vec::new()).unwrap().choice("rank"), "defense", "counter-intelligence by default");

    let row_k = model.rows().position(&RowKey::from("KRR#0")).unwrap();
    assert!(matches!(model.rows().cell(row_k, def_col), widget_models::table::TableCell::Text(TextValue::Known(t), _) if t.as_str() == "0.30"), "every level at the same two places, so the column reads down");
    let order: Vec<String> = widget_models::table::default_sorted_keys(&model).iter().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(order, ["KRR#0", "ZYY#4", "VXX#3"], "counter-intelligence sorts by the recorded level, not its text, and an unrecorded level sorts last");
    assert!(
        matches!(model.rows().cell(row_k, ops_col), widget_models::table::TableCell::Figure(f) if f.value.measured() == Some(Fixed::integer(3)) && f.of.as_ref().and_then(Value::measured) == Some(Fixed::integer(5))),
        "active out of maximum: {:?}",
        model.rows().cell(row_k, ops_col)
    );
    let by_maximum = view.options([("rank".to_owned(), OptionValue::Choice(Arc::from("maximum")))]).unwrap();
    let by_max = program(&by_maximum, &state, &Population::default(), &Beside::NONE, 10).unwrap();
    let order: Vec<String> = widget_models::table::default_sorted_keys(&by_max).iter().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(order, ["KRR#0", "VXX#3", "ZYY#4"], "ranked by maximum operatives, drawn in the paired column");
    let with_uncreated = view.options([("uncreated".to_owned(), OptionValue::Toggle(true))]).unwrap();
    let all = program(&with_uncreated, &state, &Population::default(), &Beside::NONE, 10).unwrap();
    let row_m = all.rows().position(&RowKey::from("MNN#1")).expect("an agency not created is shown when asked");
    let agency_col = all.column("agency").unwrap();
    assert!(matches!(all.rows().cell(row_m, agency_col), widget_models::table::TableCell::Text(TextValue::Known(t), _) if t.as_str() == "Not Created"), "an agency not created says so where its name would be, as Agency Upgrades does");
    assert!(matches!(all.rows().cell(row_m, def_col), widget_models::table::TableCell::Text(TextValue::NotApplicable(_), _)), "no agency, no counter-intelligence: {:?}", all.rows().cell(row_m, def_col));
    for key in ["upgrades", "active"] {
        assert!(matches!(all.rows().cell(row_m, all.column(key).unwrap()), widget_models::table::TableCell::Figure(f) if matches!(f.value, Value::NotApplicable(_)) && f.of.is_none()), "no agency, no {key}, said once rather than as None/None");
    }
    assert_eq!(cell(&state, "KRR#0", "defense"), &text("0.30"), "recorded localization retains the original text");
    assert!(all.rows().info(row_m).tips.is_empty(), "the row itself says it is not created, so the hover does not repeat it");
    let row_v = model.rows().position(&RowKey::from("VXX#3")).unwrap();
    assert!(matches!(model.rows().cell(row_v, def_col), widget_models::table::TableCell::Text(TextValue::NotRecorded(why), _) if why == &defense_why));

    let followed = view.options([("follow".to_owned(), OptionValue::Country(Some(Arc::from("VXX"))))]).unwrap();
    let model_f = program(&followed, &state, &Population::default(), &Beside::NONE, 10).unwrap();
    assert_eq!(model_f.spec().followed, Some(RowKey::from("VXX#3")));
    let uncreated = view.options([("follow".to_owned(), OptionValue::Country(Some(Arc::from("MNN"))))]).unwrap();
    let model_u = program(&uncreated, &state, &Population::default(), &Beside::NONE, 10).unwrap();
    assert!(model_u.rows().position(&RowKey::from("MNN")).is_none(), "a followed country with no agency is never pinned by its tag");
    let row_u = model_u.rows().position(&RowKey::from("MNN#1")).expect("a followed country with no agency keeps its own row, named as the recording names it");
    assert_eq!(model_u.spec().followed, Some(RowKey::from("MNN#1")));
    assert!(matches!(model_u.rows().cell(row_u, model_u.column("agency").unwrap()), widget_models::table::TableCell::Text(TextValue::Known(t), _) if t.as_str() == "Not Created"), "and the row says its agency is not created");

    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("VXX")]))]).unwrap();
    let filtered = program(&only, &state, &Population::default(), &Beside::NONE, 10).unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered.rows().key(0).as_str(), "VXX#3");

    let bare = State::new(Table::new(vec![Column::new("name", "name")]));
    assert!(program(&options, &bare, &Population::default(), &Beside::NONE, 10).unwrap_err().to_string().contains("intelligence agency"));
}

#[test]
fn an_agency_row_opens_nothing() {
    let recording = recording(1, |synthetic, _| {
        let names = [(0, "KRR"), (1, "MNN")].map(|(number, tag)| TagNameRow { number, tag: tag.as_bytes().to_vec() });
        snapshot(synthetic, TableId::TagNames, &names);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        let agency = |country: u32, name: &str| IntelligenceAgencyRow { country, created: 1, name: name.as_bytes().to_vec(), defense_raw: 100_000, active_count: 1, unknown_f0: 1, ..Default::default() };
        snapshot(synthetic, TableId::IntelligenceAgencies, &[agency(100, "Silver Bureau"), agency(101, "Paper Office")]);
        snapshot(synthetic, TableId::AgencyUpgradeLevels, &Vec::<AgencyUpgradeLevelRow>::new());
    });
    let facts = Facts { identities: Arc::new(synthetic_identities()), names: Arc::new(Names::with_source(Arc::new(AgencyNames))), ..Facts::default() };
    let campaign = Campaign { facts, recording, stretches: vec![(0, 0, 3)], span: Span::new(0, 3).unwrap(), witnessed: BTreeMap::new() };
    let states = capture(&campaign);
    let view = &agency_comparison::DEFAULT;
    let Program::Stamped(views::Stamped::Table(program)) = view.program else { panic!("agency comparison is a table view") };
    let model = program(&view.options(Vec::new()).unwrap(), &states[&2], &Population::default(), &Beside::NONE, 2).unwrap();
    assert_eq!(model.rows().len(), 2);
    assert!((0..model.rows().len()).all(|row| model.rows().info(row).detail.is_none()), "no agency row opens a window");
}

struct UpgradeDays;

impl dataset::definitions::DefinitionSource for UpgradeDays {
    fn idea(&self, _: &str) -> Result<Option<dataset::definitions::Idea>, String> {
        Ok(None)
    }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn decision(&self, _: &str) -> Result<Option<dataset::definitions::Decision>, String> {
        Ok(None)
    }
    fn focus(&self, _: &str) -> Result<Option<dataset::definitions::Focus>, String> {
        Ok(None)
    }
    fn faction_template(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn faction_goal(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::Goal>, String> {
        Ok(None)
    }
    fn leader_trait(&self, _: u32) -> Result<Option<dataset::definitions::LeaderTrait>, String> {
        Ok(None)
    }
    fn operation(&self, _: &str) -> Result<Option<dataset::definitions::Operation>, String> {
        Ok(None)
    }
    fn agency_upgrades(&self) -> Result<Vec<dataset::definitions::AgencyUpgradeBranch>, String> {
        use dataset::definitions::{AgencyUpgrade, AgencyUpgradeBranch};
        let upgrades = ["upgrade_offensive_cyber_operations", "upgrade_cyber_elite"]
            .into_iter()
            .map(|key| AgencyUpgrade { key: key.to_owned(), name_key: key.to_owned(), sprite: format!("GFX_{key}"), levels: 4 })
            .collect();
        Ok(vec![AgencyUpgradeBranch { key: "branch_cyber".to_owned(), upgrades }])
    }
    fn define_i32(&self, section: &str, name: &str) -> Result<i32, String> {
        match (section, name) {
            ("NOperatives", "AGENCY_UPGRADE_DAYS") => Ok(45),
            _ => Err(format!("Define {section}.{name} is absent from synthetic test definitions")),
        }
    }
    fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
        match (section, name) {
            ("NFactions", "FACTION_INTELLIGENCE_SHARING_BONUS") => Ok(5_000),
            _ => Err(format!("Define {section}.{name} is absent from synthetic test definitions")),
        }
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"native-intelligence-agency-upgrade-days-v1");
    }
}

struct ModNames;

impl NameSource for ModNames {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok((key == "md_upgrade_signals_intercept").then(|| "Signals Intercept".to_owned()))
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"native-intelligence-agency-mod-names-v1");
    }
}

#[test]
fn the_upgrade_in_progress_reads_a_mod_key_level_progress_and_cost_and_names_every_absence() {
    use replay_data::rows::{LexicalTokenRow, Recorded};
    let recording = recording(1, |synthetic, _| {
        let tags = ["KRR", "MNN", "PQQ", "VXX", "ZYY", "QRR"];
        let names: Vec<TagNameRow> = tags.iter().enumerate().map(|(at, tag)| TagNameRow { number: at as u32, tag: tag.as_bytes().to_vec() }).collect();
        snapshot(synthetic, TableId::TagNames, &names);
        let holders: Vec<TagHolderRow> = tags.iter().enumerate().map(|(at, tag)| holder(tag, at as u32, at as u32, 100 + at as u32)).collect();
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(
            synthetic,
            TableId::LexicalTokens,
            &[
                LexicalTokenRow { token: 900, literal: b"md_upgrade_signals_intercept".to_vec() },
                LexicalTokenRow { token: 901, literal: b"md_branch_signals".to_vec() },
            ],
        );
        let agency = |country: u32, status: Recorded<u8>, token: Option<u32>, level: Option<i32>, time: Option<i64>| IntelligenceAgencyRow {
            country,
            created: 1,
            name: b"Bureau".to_vec(),
            upgrade_progress_raw: 1_250_000,
            upgrade_token: token.into(),
            upgrade_branch_token: token.map(|_| 901).into(),
            upgrade_level: level.into(),
            upgrade_identity_status: status,
            upgrade_time_modifier_raw: time.into(),
            ..Default::default()
        };
        let not_recorded = IntelligenceAgencyRow {
            upgrade_token: Recorded::NotRecorded,
            upgrade_branch_token: Recorded::NotRecorded,
            upgrade_level: Recorded::NotRecorded,
            upgrade_identity_status: Recorded::NotRecorded,
            upgrade_time_modifier_raw: Recorded::NotRecorded,
            upgrade_factory_use_raw: Recorded::NotRecorded,
            upgrade_factories_available: Recorded::NotRecorded,
            upgrade_shared_slots: Recorded::NotRecorded,
            ..agency(104, 0.into(), None, None, None)
        };
        let rate = |row: IntelligenceAgencyRow, factory_use: i64, available: i32, shared: i32| IntelligenceAgencyRow {
            upgrade_factory_use_raw: Some(factory_use).into(),
            upgrade_factories_available: Some(available).into(),
            upgrade_shared_slots: Some(shared).into(),
            ..row
        };
        snapshot(
            synthetic,
            TableId::IntelligenceAgencies,
            &[
                rate(agency(100, 0.into(), Some(900), Some(7), Some(-25_000)), 450_000, 3, 2),
                agency(101, 1.into(), None, None, None),
                agency(102, 6.into(), None, Some(1), Some(0)),
                agency(103, 0.into(), Some(900), Some(2), None),
                not_recorded,
                rate(agency(105, 0.into(), Some(900), Some(1), Some(0)), 500_000, 0, 0),
            ],
        );
    });
    let facts = Facts {
        identities: Arc::new(synthetic_identities()),
        names: Arc::new(Names::with_source(Arc::new(ModNames))),
        definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(UpgradeDays))),
        ..Facts::default()
    };
    let campaign = Campaign { facts, recording, stretches: vec![(0, 0, 1)], span: Span::new(0, 1).unwrap(), witnessed: BTreeMap::new() };
    let h0 = &capture(&campaign)[&0];
    let text = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    let whole = |n: i64| Cell::Value(Value::known(Fixed::from(n)));
    assert_eq!(cell(h0, "KRR#0", "upgrade"), &text("Signals Intercept"));
    assert_eq!(cell(h0, "KRR#0", "upgrade-key"), &text("md_upgrade_signals_intercept"));
    assert_eq!(cell(h0, "KRR#0", "upgrade-branch"), &text("md_branch_signals"));
    assert_eq!(cell(h0, "KRR#0", "upgrade-level"), &whole(7));
    assert_eq!(cell(h0, "KRR#0", "upgrade-progress"), &Cell::Value(Value::known(Fixed::new(1_250_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0", "upgrade-cost"), &whole(33), "45 days times 0.75, truncated as the game truncates");
    assert!(matches!(cell(h0, "MNN#1", "upgrade-key"), Cell::Text(TextValue::NotApplicable(why)) if why.as_str().contains("No agency upgrade")));
    assert!(matches!(cell(h0, "MNN#1", "upgrade-cost"), Cell::Value(Value::NotApplicable(_))));
    assert!(matches!(cell(h0, "PQQ#2", "upgrade-key"), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("could not be identified")));
    assert!(matches!(cell(h0, "VXX#3", "upgrade-cost"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("agency upgrade time")));
    assert_eq!(cell(h0, "VXX#3", "upgrade-level"), &whole(2));
    assert!(matches!(cell(h0, "ZYY#4", "upgrade-level"), Cell::Value(Value::NotRecorded(why)) if why.as_str() == native_intelligence::agencies::UPGRADE_NOT_RECORDED), "a recording made before agency upgrades were recorded says so in the player's words");
    assert_eq!(
        cell(h0, "KRR#0", "upgrade-days-left"),
        &whole(31),
        "4.5 factories round to 5, 3 of them make a 0.6 share, two sharing slots add 0.1: 20.5 days over 0.66 a day, truncated"
    );
    assert!(matches!(cell(h0, "QRR#5", "upgrade-days-left"), Cell::Value(Value::NotApplicable(why)) if why.as_str().contains("blocked")));
    assert!(matches!(cell(h0, "MNN#1", "upgrade-days-left"), Cell::Value(Value::NotApplicable(_))));
    assert!(matches!(cell(h0, "VXX#3", "upgrade-days-left"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("agency upgrade time")));
    assert!(matches!(cell(h0, "ZYY#4", "upgrade-days-left"), Cell::Value(Value::NotRecorded(why)) if why.as_str() == native_intelligence::agencies::UPGRADE_NOT_RECORDED), "a recording made before agency upgrades were recorded says so in the player's words");

    let mut undefined = campaign;
    undefined.facts.definitions = Arc::new(dataset::definitions::Definitions::default());
    let h0 = &capture(&undefined)[&0];
    assert!(matches!(cell(h0, "KRR#0", "upgrade-cost"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("agency upgrade time")));
}

#[test]
fn agency_upgrade_levels_date_every_level_and_the_level_worked_toward_by_when_its_run_began() {
    use native_intelligence::agency_upgrade_definitions::{AGENCY_UPGRADE_DEFINITIONS, DATASET as DEFINITIONS};
    use native_intelligence::agency_upgrades::{AGENCY_UPGRADES, DATASET as UPGRADES};
    use replay_data::rows::LexicalTokenRow;
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(
            synthetic,
            TableId::LexicalTokens,
            &[
                LexicalTokenRow { token: 900, literal: b"branch_cyber".to_vec() },
                LexicalTokenRow { token: 901, literal: b"upgrade_offensive_cyber_operations".to_vec() },
                LexicalTokenRow { token: 902, literal: b"upgrade_cyber_elite".to_vec() },
            ],
        );
        let level = |ordinal: u32, upgrade: u32, level: i32| AgencyUpgradeLevelRow { country: 100, ordinal, upgrade_token: Some(upgrade), branch_token: Some(900), level, identity_status: 0, ..Default::default() };
        let mut rows = vec![level(0, 901, if hour >= 3 { 2 } else { 1 })];
        if hour >= 4 {
            rows.push(level(1, 902, if hour >= 8 { 2 } else { 1 }));
            rows.push(level(3, 901, 9));
        }
        if hour != 1 {
            rows.push(AgencyUpgradeLevelRow { country: 100, ordinal: 2, level: 4, identity_status: 6, ..Default::default() });
        }
        snapshot(synthetic, TableId::AgencyUpgradeLevels, &rows);
        let (upgrade, target) = match hour {
            0..=2 => (901, 2),
            3 => (902, 1),
            4..=7 => (902, 2),
            _ => (901, 3),
        };
        let agency = IntelligenceAgencyRow {
            country: 100,
            created: 1,
            upgrade_token: Some(upgrade).into(),
            upgrade_branch_token: Some(900).into(),
            upgrade_level: Some(target).into(),
            upgrade_identity_status: 0.into(),
            ..Default::default()
        };
        snapshot(synthetic, TableId::IntelligenceAgencies, &[agency]);
    });
    let facts = Facts {
        identities: Arc::new(synthetic_identities()),
        definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(UpgradeDays))),
        ..Facts::default()
    };
    let campaign = Campaign { facts, recording, stretches: vec![(0, 0, 5), (0, 8, 10)], span: Span::new(0, 10).unwrap(), witnessed: BTreeMap::new() };
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&UPGRADES), &AGENCY_UPGRADES.instance(AGENCY_UPGRADES.defaults()));
    dataset_fixtures::read_again_at_a_load(&campaign, Registration::Chain(&UPGRADES), &AGENCY_UPGRADES.instance(AGENCY_UPGRADES.defaults()), (0, 0), 4, 10);
    let hour = |n: i64| Cell::Value(Value::known(Fixed::from(n)));
    let late = |at: &State, key: &str, col: &str, n: i64| matches!(cell(at, key, col), Cell::Value(Value::Partial { value, .. }) if *value == Fixed::from(n));
    let unreached = |at: &State, key: &str| matches!(cell(at, key, "reached"), Cell::Value(Value::NotApplicable(_)));
    let offensive = |n: u32| format!("0/branch_cyber/upgrade_offensive_cyber_operations/{n}");
    let elite = |n: u32| format!("0/branch_cyber/upgrade_cyber_elite/{n}");
    let h0 = &states[&0];
    assert_eq!(cell(h0, &offensive(1), "branch"), &Cell::Text(TextValue::Known(Text::new("branch_cyber").unwrap())));
    assert_eq!(cell(h0, &offensive(1), "upgrade"), &Cell::Text(TextValue::Known(Text::new("upgrade_offensive_cyber_operations").unwrap())));
    assert_eq!(cell(h0, &offensive(1), "reached"), &hour(0), "a level held when the recording began is held as of its first hour, never an upper bound");
    assert_eq!(cell(h0, &offensive(1), "country"), &hour(0), "the holder's slot, which world.countries names");
    assert!(unreached(h0, &offensive(2)) && cell(h0, &offensive(2), "started") == &hour(0), "work already under way when the recording began is shown as of its first hour");
    assert!(matches!(cell(h0, "0/#2", "upgrade"), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("could not be identified")));
    assert_eq!(cell(h0, "0/#2", "level"), &hour(4), "a refused identity keeps its recorded level");
    assert_eq!(cell(&states[&2], &offensive(2), "started"), &hour(0), "an unbroken run keeps the hour it began");
    let h3 = &states[&3];
    assert_eq!(cell(h3, &elite(1), "started"), &hour(3), "work begun while the hour before was read is exact");
    let h4 = &states[&4];
    assert_eq!(cell(h4, &offensive(1), "reached"), &hour(0), "a lower level keeps its own date when the next is reached");
    assert_eq!(cell(h4, &offensive(2), "reached"), &hour(3), "a level reached while the hour before was read is exact");
    assert!(matches!(cell(h4, &offensive(2), "started"), Cell::Value(Value::NotApplicable(_))), "a held level keeps no start");
    assert_eq!(cell(h4, &elite(1), "reached"), &hour(4));
    assert_eq!(cell(h4, &elite(2), "started"), &hour(4), "the next level of the same upgrade starts a new run");
    assert_eq!(h4.table.len(), 5, "a repeated entry of an upgrade is read once, at its first level, as the game reads it");
    let h9 = &states[&9];
    assert_eq!(cell(h9, &offensive(2), "reached"), &hour(3), "a level unchanged across a gap keeps its hour");
    assert!(late(h9, &elite(2), "reached", 8), "a level first seen after the gap was reached no later than that hour");
    assert!(late(h9, &offensive(3), "started", 8), "work first seen after the gap was started no later than that hour");

    let view = &native_intelligence::agency_upgrades_view::DEFAULT;
    let Program::Stamped(views::Stamped::Upgrades(project)) = view.program else { panic!("agency upgrades view") };
    let options = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap();
    let definitions = dataset_fixtures::states(&campaign, Registration::Chain(&DEFINITIONS), &AGENCY_UPGRADE_DEFINITIONS.instance(AGENCY_UPGRADE_DEFINITIONS.defaults()));
    let agencies = capture(&campaign);
    let at = |hour| {
        let sides = [views::Side::Read(Arc::new(states[&hour].clone())), views::Side::Read(Arc::new(definitions[&hour].clone()))];
        project(&options, &agencies[&hour], &Population::default(), &Beside::new(view.beside(), &sides), hour).unwrap()
    };
    let before = at(0);
    let upgrades = &before.tree.0.branches.as_ref().unwrap()[0].upgrades;
    assert_eq!(upgrades[0].held.count(), Some(1));
    assert!(
        matches!(&upgrades[1].held, widget_models::upgrades::Held::NotRecorded(why) if why.as_str().contains("could not be identified")),
        "the refused acquired entry leaves the other upgrade's held levels unknown"
    );
    let after = at(1);
    assert_eq!(after.tree.0.branches.as_ref().unwrap()[0].upgrades[1].held.count(), Some(0), "a complete list confirms no levels are held");
}
