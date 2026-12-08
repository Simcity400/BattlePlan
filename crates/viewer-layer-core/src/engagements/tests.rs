use super::{Engagements, Index};
use crate::{layers::{Layer, View}, test_support::sound_recording::{complete, play, put, quick, record, sought, units}, playhead_host::{MapSide, open}};
use replay_columnar::state::Cell;
use replay_data::rows::TableId;
use std::sync::Arc;
use viewer_engagements::{
    engaged::Engaged,
    engagement_history::{Covered, History, LAND, Provenance},
};

fn combats(at: u32, store: &mut replay_columnar::store::Store) {
    complete(store, at, &[TableId::LandCombats, TableId::NavalCombats, TableId::NavalCombatDetails]);
    match at {
        0 => put(store, TableId::LandCombats, 0, Some(100), &[("province", Cell::U32(5))]),
        6 => put(store, TableId::LandCombats, 1, Some(101), &[("province", Cell::U32(6))]),
        _ => {}
    }
}

fn layer(side: &MapSide) -> &Engagements {
    side.parts().unwrap().1[0].any().downcast_ref::<Engagements>().unwrap()
}

#[test]
fn an_hour_the_index_has_not_reached_shows_unknown_and_a_covered_one_the_folded_flags() {
    let history = Arc::new(History::default());
    let entry = open(units(record(16, combats), "engagements index"), quick()).unwrap();
    let index = Index { history: Arc::clone(&history), branch: 3 };
    let mut side = MapSide::new(Arc::clone(&entry), vec![Box::new(Engagements::new(Some(index), Some(1)))], View::default()).unwrap();
    sought(&mut side, 4);
    let (land, _, provenance) = layer(&side).flags();
    assert_eq!(land.get(&100), Some(&Engaged::Unknown), "never a guess");
    assert_eq!(provenance[LAND], Provenance::Pending);
    {
        let mut covered = Covered::new(0);
        covered.last = 9;
        covered.viewers.push((0, 1));
        covered.fold(false).record(LAND, 0, &[((100, 0), Engaged::No), ((100, 1), Engaged::No)], &[]);
        covered.fold(false).record(LAND, 6, &[((101, 0), Engaged::No), ((101, 1), Engaged::No)], &[]);
        covered.fold(false).record(LAND, 7, &[((100, 0), Engaged::Yes)], &[]);
        history.insert_branch(3, covered);
    }
    let mut seen = Vec::new();
    play(&mut side, 4, |side, frame| {
        let hour = frame.applied.unwrap();
        let (land, _, provenance) = layer(side).flags();
        seen.push((hour, land.clone(), provenance[LAND]));
        hour >= 12
    });
    assert!(seen.iter().any(|(_, _, provenance)| *provenance == Provenance::Indexed), "the index answered an hour");
    for (hour, land, provenance) in seen {
        if hour <= 9 {
            assert_eq!(provenance, Provenance::Indexed, "hour {hour}");
            assert_eq!(land[&100], if hour >= 7 { Engaged::Yes } else { Engaged::No }, "hour {hour}");
            assert_eq!(land.get(&101).copied(), (hour >= 6).then_some(Engaged::No), "hour {hour}");
        } else {
            assert_eq!(provenance, Provenance::Pending, "hour {hour}: past what the index folded");
            assert!(land.values().all(|flag| *flag == Engaged::Unknown));
        }
    }
}


#[test]
fn a_still_publication_waits_for_no_fold_and_the_next_reads_it_once_folded() {
    let history = Arc::new(History::default());
    let entry = open(units(record(16, combats), "engagements still"), quick()).unwrap();
    let index = Index { history: Arc::clone(&history), branch: 3 };
    let mut side = MapSide::new(Arc::clone(&entry), vec![Box::new(Engagements::new(Some(index), Some(1)))], View::default()).unwrap();
    sought(&mut side, 4);
    let waited = layer(&side).fold_waits.get();
    side.frame_still(4).unwrap();
    assert_eq!(layer(&side).fold_waits.get(), waited, "a still publication enters no wait for the fold");
    let (land, _, provenance) = layer(&side).flags();
    assert_eq!((provenance[LAND], land.get(&100)), (Provenance::Pending, Some(&Engaged::Unknown)), "pending by name, never a guess");
    {
        let mut covered = Covered::new(0);
        covered.last = 9;
        covered.viewers.push((0, 1));
        covered.fold(false).record(LAND, 0, &[((100, 0), Engaged::No), ((100, 1), Engaged::No)], &[]);
        history.insert_branch(3, covered);
    }
    side.frame_still(4).unwrap();
    assert_eq!(layer(&side).fold_waits.get(), waited, "nor does the one after the fold");
    let (land, _, provenance) = layer(&side).flags();
    assert_eq!((provenance[LAND], land.get(&100)), (Provenance::Indexed, Some(&Engaged::No)), "the publication after the fold reads it");
}

fn passing(at: u32, store: &mut replay_columnar::store::Store) {
    complete(store, at, &[TableId::LandCombats, TableId::NavalCombats, TableId::NavalCombatDetails]);
    match at {
        0 => put(store, TableId::LandCombats, 0, Some(100), &[("province", Cell::U32(5))]),
        6 => put(store, TableId::LandCombats, 1, Some(101), &[("province", Cell::U32(6))]),
        10 => store.table(TableId::LandCombats.index()).unwrap().delete(1).unwrap(),
        _ => {}
    }
}

fn folded() -> Arc<History> {
    let history = Arc::new(History::default());
    let mut covered = Covered::new(0);
    covered.last = 15;
    covered.viewers.push((0, 1));
    covered.fold(false).record(LAND, 0, &[((100, 0), Engaged::No), ((100, 1), Engaged::No)], &[]);
    covered.fold(false).record(LAND, 6, &[((101, 0), Engaged::No), ((101, 1), Engaged::No)], &[]);
    covered.fold(false).record(LAND, 7, &[((100, 0), Engaged::Yes)], &[]);
    history.insert_branch(0, covered);
    history
}

#[test]
fn a_step_reads_the_flags_its_hours_and_rows_changed_and_no_others() {
    let history = folded();
    let entry = open(units(record(16, passing), "engagements step"), quick()).unwrap();
    let index = Index { history: Arc::clone(&history), branch: 0 };
    let mut side = MapSide::new(Arc::clone(&entry), vec![Box::new(Engagements::new(Some(index), Some(1)))], View::default()).unwrap();
    sought(&mut side, 0);
    let mut read: Vec<(replay_data::Hour, usize)> = Vec::new();
    let mut marked = layer(&side).marked();
    play(&mut side, 0, |side, frame| {
        let now = layer(side).marked();
        read.push((frame.applied.unwrap(), now - marked));
        marked = now;
        frame.applied.unwrap() >= 12
    });
    for &(hour, count) in &read {
        let expected = match hour {
            4 => 0,
            8 => 2,
            12 => 0,
            _ => continue,
        };
        assert_eq!(count, expected, "hour {hour} of {read:?}");
    }
    let (land, _, provenance) = layer(&side).flags();
    assert_eq!(provenance[LAND], Provenance::Indexed);
    assert_eq!(land, &std::collections::BTreeMap::from([(100, Engaged::Yes)]), "101's row is gone");
    side.settle_all().unwrap();
    let (mirrors, _) = side.parts().unwrap();
    let mut fresh = layer(&side).fresh();
    fresh.compose(mirrors).unwrap();
    let (whole, _, whole_provenance) = fresh.flags();
    assert_eq!((layer(&side).flags().0, provenance), (whole, whole_provenance));
}

#[test]
fn a_whole_settle_whose_fold_cannot_answer_leaves_the_flags_unknown() {
    let history = Arc::new(History::default());
    history.cancelled.store(true, std::sync::atomic::Ordering::Release);
    let entry = open(units(record(16, combats), "engagements fold cancelled"), quick()).unwrap();
    let index = Index { history: Arc::clone(&history), branch: 3 };
    let mut side = MapSide::new(Arc::clone(&entry), vec![Box::new(Engagements::new(Some(index), Some(1)))], View::default()).unwrap();
    sought(&mut side, 4);
    side.settle_all().expect("a fold that cannot answer never refuses the settle");
    let (land, _, provenance) = layer(&side).flags();
    assert_eq!(provenance[LAND], Provenance::Pending);
    assert_eq!(land.get(&100), Some(&Engaged::Unknown), "never a guess");
}

#[test]
fn a_whole_settle_reads_the_flags_the_fold_covers() {
    let history = folded();
    let entry = open(units(record(16, passing), "engagements fold covers"), quick()).unwrap();
    let index = Index { history: Arc::clone(&history), branch: 0 };
    let mut side = MapSide::new(Arc::clone(&entry), vec![Box::new(Engagements::new(Some(index), Some(1)))], View::default()).unwrap();
    sought(&mut side, 8);
    side.settle_all().expect("the fold covers hour 8");
    let (land, _, provenance) = layer(&side).flags();
    assert_eq!(provenance[LAND], Provenance::Indexed);
    assert_eq!(land.get(&100), Some(&Engaged::Yes), "100 is engaged from hour 7");
}

fn whole(store: &mut replay_columnar::store::Store, table: TableId, slot: u32, key: u128, cells: &[(&str, Cell<'_>)]) {
    use replay_columnar::state::Kind;
    let zero = |kind: &Kind| match kind {
        Kind::U8 => Cell::U8(0),
        Kind::I8 => Cell::I8(0),
        Kind::U16 => Cell::U16(0),
        Kind::I16 => Cell::I16(0),
        Kind::U32 => Cell::U32(0),
        Kind::I32 => Cell::I32(0),
        Kind::U64 => Cell::U64(0),
        Kind::I64 => Cell::I64(0),
        Kind::Bool => Cell::Bool(false),
        Kind::OptionalI32 => Cell::OptionalI32(None),
        Kind::OptionalU32 => Cell::OptionalU32(None),
        Kind::OptionalI64 => Cell::OptionalI64(None),
        Kind::OptionalU64 => Cell::OptionalU64(None),
        Kind::Bytes => Cell::Bytes(0),
        Kind::U32List => Cell::U32List(&[]),
        Kind::U64List => Cell::U64List(&[]),
        Kind::Opaque => Cell::Opaque(&[]),
    };
    {
        let mut changes = store.table(table.index()).unwrap();
        changes.insert_at(slot, key).unwrap();
        for (column, kind) in replay_recording::column_kind::columns(table.schema()).unwrap().iter().enumerate() {
            changes.write(slot, column, zero(kind)).unwrap();
        }
    }
    put(store, table, slot, None, cells);
}

fn other_viewers_world(at: u32, store: &mut replay_columnar::store::Store) {
    complete(store, at, &super::REBUILT_FROM);
    if at != 0 {
        return;
    }
    for (slot, raw) in [(0, 10u32), (1, 11), (2, 12), (3, 13)] {
        whole(store, TableId::CountryLinks, slot, u128::from(raw), &[("canonical_slot", Cell::U32(slot + 1))]);
        whole(store, TableId::Countries, slot, u128::from(raw), &[("canonical_slot", Cell::U32(slot + 1))]);
    }
    whole(store, TableId::LocalPlayer, 0, 0, &[("country", Cell::U32(12))]);
    whole(store, TableId::WarRelations, 0, 10 << 32 | 11, &[]);
    let flags = {
        use replay_data::rows::{Field, NativeValue, Opaque};
        let Field::Opaque(Opaque::Native(value)) = [0u32, 0].field() else { panic!("an opaque value") };
        let mut bytes = Vec::new();
        value.encode_value(&mut bytes).unwrap();
        bytes
    };
    for (slot, id, attacker, defender) in [(0, 100u64, 11u32, 10u32), (1, 101, 12, 13)] {
        whole(store, TableId::LandCombats, slot, u128::from(id), &[("province", Cell::U32(5)), ("attackers", Cell::U64List(&[2])), ("defenders", Cell::U64List(&[1]))]);
        whole(store, TableId::LandCombatSides, slot, u128::from(id), &[("flags", Cell::Opaque(&flags)), ("attacker_primary", Cell::U32List(&[attacker])), ("defender_primary", Cell::U32List(&[defender]))]);
    }
}

fn dump_flags(viewer: u32) -> std::collections::BTreeMap<u64, Engaged> {
    use replay_data::rows::{CountryLinkRow, CountryRow, LandCombatRow, LandCombatSideRow, TableRows, WarRelationRow};
    use replay_frame::frame::{DecodedFrame, TableView};
    let mut frame = DecodedFrame { branch: 0, hour: 4, tables: std::array::from_fn(|_| TableView::Unavailable { reason: "not captured".into() }.into()), metrics: Default::default() };
    let mut put = |table: TableId, rows: TableRows| *frame.tables[table.index()] = TableView::Complete(rows);
    let raws = [10u32, 11, 12, 13];
    put(TableId::CountryLinks, TableRows::CountryLinks(raws.iter().zip(1..).map(|(&id, canonical_slot)| CountryLinkRow { id, canonical_slot, ..Default::default() }).collect()));
    put(TableId::Countries, TableRows::Countries(raws.iter().zip(1..).map(|(&id, canonical_slot)| CountryRow { id, canonical_slot, ..Default::default() }).collect()));
    put(TableId::CountryAppearance, TableRows::CountryAppearance(Vec::new()));
    put(TableId::WarRelations, TableRows::WarRelations(vec![WarRelationRow { first_country: 10, second_country: 11, ..Default::default() }]));
    put(TableId::FactionMembers, TableRows::FactionMembers(Vec::new()));
    put(TableId::Subjects, TableRows::Subjects(Vec::new()));
    let sides = [(100u64, 11u32, 10u32), (101, 12, 13)];
    put(TableId::LandCombats, TableRows::LandCombats(sides.iter().map(|&(id, _, _)| LandCombatRow { id, province: 5, attackers: vec![2], defenders: vec![1], ..Default::default() }).collect()));
    put(TableId::LandCombatSides, TableRows::LandCombatSides(sides.iter().map(|&(combat, attacker, defender)| LandCombatSideRow { combat, attacker_primary: vec![attacker], defender_primary: vec![defender], ..Default::default() }).collect()));
    let index = viewer_foundation::country_index::CountryIndex::read(&frame).unwrap();
    let relations = viewer_foundation::visibility::Relations::read(&frame, index.links());
    viewer_engagements::engagement_history::CombatFlags::read(&frame, viewer, index.links(), relations.as_ref().map_err(|reason| *reason), None).unwrap().land
}

#[test]
fn a_viewer_the_index_does_not_answer_gets_the_load_rebuilt_flags_a_dump_draws() {
    let viewer = 1;
    let mut covered = Covered::new(0);
    covered.last = 15;
    covered.viewers.push((0, 3));
    let history = Arc::new(History::default());
    history.insert_branch(0, covered);
    for (index, provenance) in [(Some(Index { history, branch: 0 }), Provenance::OtherViewer), (None, Provenance::Unindexed)] {
        let entry = open(units(record(16, other_viewers_world), "engagements other viewer"), quick()).unwrap();
        let mut side = MapSide::new(Arc::clone(&entry), vec![Box::new(Engagements::new(index, Some(viewer)))], View::default()).unwrap();
        sought(&mut side, 4);
        side.settle_all().unwrap();
        let (land, _, provenances) = layer(&side).flags();
        assert_eq!(provenances[LAND], provenance, "the limitation names why the flags are load-rebuilt");
        assert_eq!(land, &dump_flags(viewer), "the map draws what a dump of the hour draws");
        assert_eq!(land.get(&100), Some(&Engaged::Yes), "the viewer defends combat 100");
    }
}
