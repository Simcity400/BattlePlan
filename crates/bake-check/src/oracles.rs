use std::io;

use dashboard_base::datasets::{Context, Dataset as OldDataset, Evaluate, open};
use dashboard_base::products::at_hour::AtHour;
use dataset::{Descriptor, Instance, Params};

pub struct Oracle {
    pub name: &'static str,
    pub open: fn(&Context, &'static Descriptor, &Params) -> Result<Box<dyn Evaluate>, String>,
}

const fn entry<D: OldDataset + 'static>(name: &'static str) -> Oracle
where
    <D::Product as AtHour>::Params: Sync,
    <D::Product as AtHour>::Context: Sync,
{
    Oracle { name, open: open::<D> }
}

pub const ORACLES: &[Oracle] = &[
    entry::<dashboard_world::products::scalars::FactoriesByCountry>("world.factories"),
    entry::<dashboard_land::products::army::ArmyByCountry>("land.army"),
    entry::<dashboard_politics::products::politics::elections_dataset::ElectionsByCountry>("politics.elections"),
];

pub fn lookup(name: &str) -> io::Result<&'static Oracle> {
    ORACLES.iter().find(|entry| entry.name == name).ok_or_else(|| io::Error::other(format!("no old product answers {name}")))
}

pub fn evaluate(context: &Context, instance: &Instance) -> io::Result<Box<dyn Evaluate>> {
    let oracle = lookup(instance.name())?;
    (oracle.open)(context, instance.descriptor, &instance.params).map_err(io::Error::other)
}

pub fn instances() -> io::Result<Vec<Instance>> {
    let mut out = Vec::new();
    for oracle in ORACLES {
        let registration = catalogue::dataset(oracle.name).ok_or_else(|| io::Error::other(format!("oracle {} is not a catalogued dataset", oracle.name)))?;
        out.extend(bake::instances_of(registration.descriptor()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use dashboard_base::datasets::Context;
    use dashboard_base::test_fixtures::{NamedCountry, game_folder, named_frame, write_with_facts};
    use dashboard_core::test_fixtures::snapshot_records;
    use game_model::calendar::{GameDate, engine_hour};
    use game_model::elections::{NULL_ELECTION_HOUR, RESET_LAST_ELECTION};
    use replay_data::rows::{CountryCounterInputRow, PoliticsRow, Recorded, TableId, TableRows};
    use replay_data::scope::CaptureMode;
    use replay_frame::frame::TableView;
    use widget_core::TextValue;
    use widget_core::model::{Cell, RowKey, Table};

    use super::{ORACLES, evaluate, instances, lookup};

    #[test]
    fn every_listed_oracle_names_a_distinct_catalogued_dataset_and_enumerates_its_instances() {
        let names: Vec<&str> = ORACLES.iter().map(|entry| entry.name).collect();
        let distinct: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(distinct.len(), names.len(), "an oracle is listed twice: {names:?}");
        for &name in &names {
            assert!(catalogue::dataset(name).is_some(), "oracle {name} is not in the catalogue");
        }
        let expanded: Vec<String> = instances().unwrap().into_iter().map(|instance| instance.to_string()).collect();
        assert!(expanded.contains(&"world.factories".to_owned()), "missing world.factories in {expanded:?}");
        assert!(expanded.contains(&"land.army?count=owner".to_owned()), "missing land.army?count=owner in {expanded:?}");
        assert!(expanded.contains(&"land.army?count=host".to_owned()), "missing land.army?count=host in {expanded:?}");
        assert!(expanded.contains(&"politics.elections".to_owned()), "missing politics.elections in {expanded:?}");
    }

    #[test]
    fn unknown_dataset_oracle_is_refused_by_name() {
        assert_eq!(lookup("world.factories").unwrap().name, "world.factories");
        assert_eq!(lookup("land.army").unwrap().name, "land.army");
        assert_eq!(lookup("politics.elections").unwrap().name, "politics.elections");
        let why = lookup("no.such.dataset").err().expect("unknown dataset is refused").to_string();
        assert_eq!(why, "no old product answers no.such.dataset");
    }

    #[test]
    fn chain_of_resolves_catalogued_domain_chains_and_refuses_streams() {
        let elections = catalogue::dataset("politics.elections").expect("politics.elections is catalogued");
        let instance = elections.descriptor().instance(elections.descriptor().defaults());
        assert_eq!(bake::chain_of(&bake_app::registered(), &instance).unwrap().descriptor.name, "politics.elections");

        let air = catalogue::dataset("air.force-size").expect("air.force-size is catalogued");
        let stream_instance = air.descriptor().instance(air.descriptor().defaults());
        let why = bake::chain_of(&bake_app::registered(), &stream_instance).err().expect("stream dataset has no table fold").to_string();
        assert!(why.contains("air.force-size") && why.contains("stream"), "unexpected refusal: {why}");
    }

    fn tag_of(table: &Table, row: usize) -> Option<&str> {
        match table.column("tag").map(|c| table.cell(row, c)) {
            Some(Cell::Text(TextValue::Known(t))) => Some(t.as_str()),
            _ => None,
        }
    }

    fn matched(new: &Table, old: &RowKey) -> Option<usize> {
        new.position(old).or_else(|| (0..new.len()).find(|&row| tag_of(new, row) == Some(old.as_str())))
    }

    #[test]
    fn politics_elections_oracle_matches_native_fold_on_synthetic_recording() {
        dashboard_base::test_fixtures::game::enter();
        let root = bake::testing::dir();
        std::fs::create_dir_all(&root.0).unwrap();
        let last = engine_hour(GameDate { year: 1936, month: 1, day: 1, hour: 1 }).unwrap();
        let cached = engine_hour(GameDate { year: 1939, month: 6, day: 15, hour: 1 }).unwrap();
        let countries = [
            NamedCountry { slot: 0, id: 700, tag: "KRR", name_tag: "", colour: [0.2, 0.4, 0.6], group: "zeal", military: 1 },
            NamedCountry { slot: 1, id: 701, tag: "MNN", name_tag: "", colour: [0.3, 0.5, 0.7], group: "zeal", military: 1 },
            NamedCountry { slot: 2, id: 702, tag: "PQQ", name_tag: "", colour: [0.4, 0.6, 0.8], group: "zeal", military: 1 },
            NamedCountry { slot: 3, id: 703, tag: "ZYY", name_tag: "", colour: [0.5, 0.7, 0.9], group: "zeal", military: 1 },
            NamedCountry { slot: 4, id: 704, tag: "WQQ", name_tag: "", colour: [0.6, 0.2, 0.4], group: "zeal", military: 1 },
            NamedCountry { slot: 5, id: 705, tag: "VXX", name_tag: "", colour: [0.7, 0.3, 0.5], group: "zeal", military: 1 },
        ];
        let frames: Vec<_> = (0..6)
            .map(|offset| {
                let hour = 100 + offset;
                let mut frame = named_frame(hour, &countries);
                if offset == 4 {
                    frame.tables[TableId::Politics.index()] = TableView::NotRecorded { mode: CaptureMode::Full }.into();
                } else {
                    let politics = vec![
                        PoliticsRow { country: 700, last_election: last, has_elections: Recorded::Value(true), election_interval: Recorded::Value(48), next_election_cache: Recorded::Value(None), ruling_party: Some(1), ..Default::default() },
                        PoliticsRow { country: 701, last_election: last, has_elections: Recorded::Value(false), election_interval: Recorded::Value(48), next_election_cache: Recorded::Value(None), ruling_party: Some(1), ..Default::default() },
                        PoliticsRow { country: 702, last_election: last, has_elections: Recorded::Value(true), election_interval: Recorded::Value(48), next_election_cache: Recorded::Value(None), ruling_party: Some(1), ..Default::default() },
                        PoliticsRow { country: 703, last_election: RESET_LAST_ELECTION, has_elections: Recorded::Value(true), election_interval: Recorded::Value(48), next_election_cache: Recorded::Value(Some(cached)), ruling_party: Some(1), ..Default::default() },
                        PoliticsRow { country: 704, last_election: NULL_ELECTION_HOUR, has_elections: Recorded::Value(true), election_interval: Recorded::Value(48), next_election_cache: Recorded::Value(None), ruling_party: Some(1), ..Default::default() },
                        PoliticsRow { country: 705, last_election: last, has_elections: Recorded::Value(true), election_interval: Recorded::NotRecorded, next_election_cache: Recorded::Value(None), ruling_party: Some(1), ..Default::default() },
                    ];
                    frame.tables[TableId::Politics.index()] = TableView::Complete(TableRows::Politics(politics)).into();
                }
                let counters = vec![
                    CountryCounterInputRow { country: 700, owned_state_count: 3, ..Default::default() },
                    CountryCounterInputRow { country: 701, owned_state_count: 2, ..Default::default() },
                    CountryCounterInputRow { country: 702, owned_state_count: 0, ..Default::default() },
                    CountryCounterInputRow { country: 703, owned_state_count: 1, ..Default::default() },
                    CountryCounterInputRow { country: 704, owned_state_count: 1, ..Default::default() },
                    CountryCounterInputRow { country: 705, owned_state_count: 2, ..Default::default() },
                ];
                frame.tables[TableId::CountryCounterInputs.index()] = TableView::Complete(TableRows::CountryCounterInputs(counters)).into();
                frame
            })
            .collect();
        let names = (
            "localisation/english/zz_l_english.yml",
            "\u{feff}l_english:\n KRR:0 \"Korr Republic\"\n MNN:0 \"Menn Directorate\"\n PQQ:0 \"Peqq Freeholds\"\n ZYY:0 \"Zeyy Federation\"\n WQQ:0 \"Weqq Canton\"\n VXX:0 \"Vexx League\"\n",
        );
        let (options, identity) = game_folder(&root.0, &[names]);
        let path = root.0.join("campaign.battleplan");
        write_with_facts(&path, &options, &identity, snapshot_records(1, frames));
        let sourced = bake_app::sourced(&path, None, None).unwrap();
        let opened = &sourced.opened;
        let context = Context { source: Arc::clone(&sourced.source), load: sourced.load(), branch: opened.branch, identities: Arc::clone(&opened.facts.identities) };
        let registration = catalogue::dataset("politics.elections").expect("politics.elections is catalogued");
        let instance = registration.descriptor().instance(registration.descriptor().defaults());
        let evaluator = sourced.source.in_scope(|| evaluate(&context, &instance)).unwrap();
        let hours = vec![100, 102, 104, 105];
        let fresh = bake::fresh(opened, &bake_app::registered(), &instance, &hours).unwrap();
        assert_eq!(fresh.len(), hours.len());

        for (&hour, new) in &fresh {
            let old = sourced.source.in_scope(|| evaluator.cold(hour));
            assert_eq!(old.missing, new.missing, "hour {hour}: missing mismatch");
            assert_eq!(old.table.len(), new.table.len(), "hour {hour}: row count mismatch");
            for row in old.table.rows() {
                let at = matched(&new.table, &row.key).unwrap_or_else(|| panic!("hour {hour}: missing row {:?}", row.key));
                for (column, cell) in old.table.columns().iter().zip(&row.cells) {
                    if &*column.key == dataset::TAG.key {
                        continue;
                    }
                    let theirs = new.table.column(&column.key).map(|c| new.table.cell(at, c));
                    assert_eq!(theirs, Some(cell), "hour {hour} row {:?} column {}", row.key, column.key);
                }
            }
        }
        assert_eq!(fresh[&100].table.len(), 4, "eligible KRR, ZYY, WQQ, VXX rows are present; MNN and PQQ are excluded");
        assert!(fresh[&104].missing.as_deref().is_some_and(|why| why.contains("Politics")), "hour 104 refuses missing Politics");
    }
}
