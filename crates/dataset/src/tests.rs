use std::sync::Arc;

use proptest::prelude::*;
use timeline::{Codec as _, Span};
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Fixed, Reason, TextValue, Value};

use crate::{ParamError, State, StateCodec, catalogue, chunk_of, chunks};

#[test]
fn every_core_dataset_reads_declared_columns_and_carries_the_identity_columns() {
    for dataset in [&crate::army::DATASET, &crate::factories::DATASET, &crate::countries::DATASET, &crate::holders::DATASET] {
        let descriptor = dataset.descriptor;
        assert!(descriptor.column("name").is_some() && descriptor.column("paint").is_some() && descriptor.column("tag").is_some());
        for input in dataset.inputs {
            for column in input.columns {
                crate::fold::column(input.table, column);
            }
        }
    }
}

#[test]
fn params_take_defaults_and_refuse_by_name() {
    let army = &catalogue::ARMY;
    assert_eq!(army.defaults().get("count"), Some("owner"));
    assert_eq!(army.params([("count", "host")]).unwrap().get("count"), Some("host"));
    assert!(matches!(army.params([("count", "both")]), Err(ParamError::Choice { name: "count", .. })));
    assert!(matches!(army.params([("country", "X")]), Err(ParamError::Unknown { .. })));
    assert_eq!(army.instance(army.defaults()).to_string(), "land.army?count=owner");
    assert_eq!(catalogue::FACTORIES.instance(catalogue::FACTORIES.defaults()).to_string(), "world.factories");
    static OPEN: crate::Descriptor = crate::Descriptor {
        name: "test.open",
        version: 1,
        title: "Open",
        shape: crate::Shape::Table,
        key: "row key",
        columns: &[],
        cadence: crate::Cadence::Hourly,
        content: false,
        params: &[crate::ParamSpec { name: "regions", choices: &[], default: "", meaning: "A made-up set of ids" }],
        missing: "",
    };
    assert_eq!(OPEN.defaults().get("regions"), Some(""));
    assert_eq!(OPEN.params([("regions", "3,12")]).unwrap().get("regions"), Some("3,12"), "a parameter that declares no choices takes any value");
}

#[test]
fn a_part_column_matches_its_family_only() {
    let army = &catalogue::ARMY;
    assert!(army.column("part:infantry").is_some());
    assert!(army.column("part:").is_none());
    assert!(army.column("parts").is_none());
}

#[test]
fn chunks_cut_the_branch_at_fixed_absolute_hours() {
    let branch = Span::new(60_759_371, 60_846_733).unwrap();
    let cut = chunks(branch);
    assert_eq!(cut.first().unwrap().first(), branch.first());
    assert_eq!(cut.last().unwrap().last(), branch.last());
    for pair in cut.windows(2) {
        assert_eq!(pair[0].last() + 1, pair[1].first());
        assert_eq!(pair[1].first().rem_euclid(crate::CHUNK_HOURS), 0);
    }
    assert_eq!(chunk_of(&cut, branch.first()), Some(0));
    assert_eq!(chunk_of(&cut, cut[1].first()), Some(1));
    assert_eq!(chunk_of(&cut, branch.last() + 1), None);
}

fn other_part(key: &str) -> Option<String> {
    (key == "part:other").then(|| "Other".to_owned())
}

fn other_part_reworded(key: &str) -> Option<String> {
    (key == "part:other").then(|| "Everything Else".to_owned())
}

static WORDED: crate::Descriptor = crate::Descriptor {
    name: "test.worded",
    version: 1,
    title: "Worded",
    shape: crate::Shape::Table,
    key: "row key",
    columns: &[
        crate::NAME,
        crate::ColumnSpec::new("count", crate::CellKind::Value, "A count").label("Divisions").unit("Divisions"),
        crate::ColumnSpec::new("part:", crate::CellKind::Value, "One part").family().words(other_part),
    ],
    cadence: crate::Cadence::Hourly,
    content: false,
    params: &[],
    missing: "",
};

static REWORDED: crate::Descriptor = crate::Descriptor {
    name: "test.worded",
    version: 1,
    title: "Worded",
    shape: crate::Shape::Table,
    key: "row key",
    columns: &[
        crate::NAME,
        crate::ColumnSpec::new("count", crate::CellKind::Value, "A count").label("Division Count").unit("Units"),
        crate::ColumnSpec::new("part:", crate::CellKind::Value, "One part").family().words(other_part_reworded),
    ],
    cadence: crate::Cadence::Hourly,
    content: false,
    params: &[],
    missing: "",
};

fn worded_columns(descriptor: &'static crate::Descriptor) -> Vec<Column> {
    let count = descriptor.column("count").unwrap();
    let unit = widget_core::NumberFormat::new(0).unit(count.unit.unwrap());
    let other = descriptor.worded("part:other").unwrap();
    vec![
        Column::new("name", crate::NAME.label),
        Column::new("count", count.label).format(widget_core::Format::Number(unit)),
        Column::new("part:other", other.as_ref()),
        Column::new("part:panzer", "Panzer"),
    ]
}

fn worded_bytes(descriptor: &'static crate::Descriptor) -> (Vec<u8>, Vec<u8>, State) {
    let mut shown = crate::Shown::<u32>::new(Vec::new());
    shown.reset(worded_columns(descriptor));
    let known = |n: i128| Cell::Value(Value::known(Fixed::integer(n)));
    shown.set(1, RowKey::from("GER"), vec![Cell::Text(TextValue::from_option(Some("Germany"), Reason::new("no name").unwrap())), known(40), known(3), known(37)]);
    let mut out = Vec::new();
    assert!(shown.take(&mut out), "the first hour sets the columns and the row");
    let codec = StateCodec::of(descriptor);
    let reset = codec.settled(shown.shown(), &out).into_owned();
    let mut full = Vec::new();
    StateCodec::of(descriptor).encode_full(&Arc::new(shown.shown().clone()), &mut full);
    (reset, full, shown.shown().clone())
}

#[test]
fn rewording_a_label_or_unit_leaves_the_stored_bytes_unchanged() {
    let (reset, full, _) = worded_bytes(&WORDED);
    let (reset_again, full_again, reworded) = worded_bytes(&REWORDED);
    assert_eq!(reset, reset_again, "a fold's reset hour stores the same bytes whatever our labels and units say");
    assert_eq!(full, full_again, "a whole state stores the same bytes whatever our labels and units say");
    let mut codec = StateCodec::of(&REWORDED);
    let read = codec.decode_full(&full).unwrap();
    assert_eq!(*read, reworded, "the bytes stored under the old wording read back in the new wording");
    assert_eq!(read.table.columns(), worded_columns(&REWORDED).as_slice());
    assert_eq!(&*read.table.columns()[3].label, "Panzer", "a part named from the recording keeps its recorded name");
    let mut held = Arc::new(State::default());
    codec.apply_delta(&mut held, &reset).unwrap();
    assert_eq!(*held, reworded, "a reset hour reads back in the new wording too");
}

fn table(rows: &[(String, Option<i64>, u8)]) -> Table {
    let mut t = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("battalions", "Battalions")]);
    for (key, value, paint) in rows {
        let value = value.map_or_else(|| Value::NotRecorded(Reason::new("not recorded").unwrap()), |v| Value::known(Fixed::integer(i128::from(v))));
        let name = TextValue::from_option(Some(key.as_str()), Reason::new("no name").unwrap());
        let _ = t.push(RowKey::from(key.as_str()), vec![Cell::Text(name), Cell::Paint(Paint::Series(*paint)), Cell::Value(value)]);
    }
    t
}

fn rows() -> impl Strategy<Value = Vec<(String, Option<i64>, u8)>> {
    proptest::collection::btree_map("[A-Z]{3}", (proptest::option::of(-5i64..5_000), 0u8..8), 0..40)
        .prop_map(|rows| rows.into_iter().map(|(k, (v, p))| (k, v, p)).collect())
}

proptest! {
    #[test]
    fn a_state_delta_rebuilds_the_next_state(a in rows(), b in rows(), refused in any::<bool>(), unplaced in 0u32..4, floor in any::<bool>(), same in any::<bool>()) {
        let base = Arc::new(State::new(table(&a)));
        let mut next = State::new(table(if same { &a } else { &b }));
        if refused { next.missing = Some(Arc::from("refused")); }
        next.population = crate::rows::Population { refused: floor.then(|| Reason::new("a holder is not known").unwrap()), unplaced, breakdown: None };
        let next = Arc::new(next);
        let mut codec = StateCodec::default();
        let mut bytes = Vec::new();
        codec.encode_delta(&base, &next, &mut bytes);
        let mut state = Arc::clone(&base);
        codec.apply_delta(&mut state, &bytes).unwrap();
        prop_assert_eq!(&state, &next, "a change of rows, refusal or population alone is a delta");
        let mut full = Vec::new();
        codec.encode_full(&next, &mut full);
        prop_assert_eq!(codec.decode_full(&full).unwrap(), next.clone());
    }
}

struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let path = std::env::temp_dir().join(format!("dataset-review-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    Scratch(path)
}

fn container(blob: &[u8]) -> Vec<u8> {
    use replay_columnar::container::{ContainerWriter, SectionKey, SectionKind, Tags};
    use replay_columnar::envelope::Kind;
    let identity = replay_columnar::envelope::Identity { schema: [1; 32], campaign: b"campaign".to_vec(), content: b"content".to_vec(), capture_mode: 2 };
    let mut writer = ContainerWriter::create(std::io::Cursor::new(Vec::new()), identity, 3, None).unwrap();
    let section = SectionKey::new(SectionKind::FamilyAnswers, 1);
    writer.section(section, 1).unwrap();
    let extent = writer.put(Kind::Stored, Tags::default(), u64::try_from(blob.len()).unwrap(), blob).unwrap();
    writer.append(section, extent).unwrap();
    writer.commit(None, true, |_| Ok(())).unwrap();
    writer.file_mut().get_ref().clone()
}

#[test]
fn item_13_a_recording_is_keyed_by_its_committed_root_not_by_reading_every_byte() {
    let dir = scratch("identity");
    let blob: Vec<u8> = (0..9u32 << 20).map(|i| (i % 251) as u8).collect();
    let mut other = blob.clone();
    other[blob.len() / 2] ^= 0xff;
    let mut bytes = container(&blob);
    std::fs::write(dir.0.join("a.battleplan"), &bytes).unwrap();
    std::fs::write(dir.0.join("b.battleplan"), container(&other)).unwrap();
    let a = crate::recording_identity(&dir.0.join("a.battleplan")).unwrap();
    let b = crate::recording_identity(&dir.0.join("b.battleplan")).unwrap();
    assert_ne!(a, b, "a revision committed over other content has another root, so another key");
    let revision = crate::committed_revision(&bytes[..]).unwrap();
    assert_eq!(revision.length, u64::try_from(bytes.len()).unwrap());
    assert_eq!(a, crate::revision_identity(revision), "the key is the committed revision itself");
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    std::fs::write(dir.0.join("damaged.battleplan"), &bytes).unwrap();
    assert_eq!(crate::recording_identity(&dir.0.join("damaged.battleplan")).unwrap(), a, "a byte damaged inside a block leaves the committed root as it was: the block is refused as damaged when it is read, never rekeyed");
}

fn manifest(branch: u64) -> crate::Manifest {
    crate::Manifest { recording: crate::Recording { identity: vec![7; 16], branch, segments: vec![(1, 10, 50), (2, 60, 99)], content: Some(([3; 32], "english".into())) }, span: Span::new(10, 99).unwrap() }
}

#[test]
fn item_12_concurrent_publications_of_one_manifest_never_fail() {
    let dir = scratch("manifest-race");
    let cache = timeline::Cache::new(&dir.0, u64::MAX).unwrap();
    let failures = std::sync::atomic::AtomicU32::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..50 {
                    if crate::write_manifest(&cache, &manifest(1)).is_err() {
                        failures.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        }
    });
    assert_eq!(failures.into_inner(), 0);
    assert_eq!(crate::read_manifests(&cache, &[7; 16]).unwrap(), [manifest(1)]);
}

#[test]
fn item_12_a_manifest_with_content_but_no_language_is_skipped_alone() {
    let dir = scratch("manifest-malformed");
    let cache = timeline::Cache::new(&dir.0, u64::MAX).unwrap();
    crate::write_manifest(&cache, &manifest(1)).unwrap();
    crate::write_manifest(&cache, &manifest(2)).unwrap();
    let folder = std::fs::read_dir(cache.path(&timeline::CacheKey::new(vec![7; 16], 0, timeline::ViewKey::new("manifest"), 0)).parent().unwrap()).unwrap();
    for entry in folder {
        let path = entry.unwrap().path();
        if path == crate::manifest_path(&cache, &manifest(2)) {
            let text = std::fs::read_to_string(&path).unwrap();
            let cut: String = text.lines().filter(|l| !l.starts_with("language=")).map(|l| format!("{l}\n")).collect();
            std::fs::write(&path, cut).unwrap();
        }
    }
    assert_eq!(crate::read_manifests(&cache, &[7; 16]).unwrap(), [manifest(1)], "a half-written content key must not read as content-free");
}

#[test]
fn item_r2_10_a_manifest_with_a_bad_segment_is_skipped_alone() {
    let dir = scratch("manifest-segments");
    let cache = timeline::Cache::new(&dir.0, u64::MAX).unwrap();
    crate::write_manifest(&cache, &manifest(1)).unwrap();
    let bad: [(u64, Vec<(u32, i32, i32)>); 5] = [
        (2, vec![(1, 90, 50)]),
        (3, vec![(1, 5, 50)]),
        (4, vec![(1, 50, 120)]),
        (5, vec![(1, 10, 50), (2, 40, 99)]),
        (6, vec![(2, 60, 99), (1, 10, 50)]),
    ];
    for (branch, segments) in bad {
        let mut bad = manifest(branch);
        bad.recording.segments = segments;
        crate::write_manifest(&cache, &bad).unwrap();
    }
    assert_eq!(crate::read_manifests(&cache, &[7; 16]).unwrap(), [manifest(1)], "reversed, out-of-span, overlapping or reordered segments must not select a key");
}

#[test]
fn item_r3_7_a_recording_is_keyed_by_its_saved_revision_not_its_physical_end() {
    use replay_columnar::container::{ContainerWriter, Tags};
    use replay_columnar::envelope::Kind;
    let dir = scratch("committed");
    let identity = replay_columnar::envelope::Identity { schema: [1; 32], campaign: b"campaign".to_vec(), content: b"content".to_vec(), capture_mode: 2 };
    let mut writer = ContainerWriter::create(std::io::Cursor::new(Vec::new()), identity, 3, None).unwrap();
    writer.commit(None, true, |_| Ok(())).unwrap();
    let saved = writer.file_mut().get_ref().clone();
    writer.put(Kind::Stored, Tags::default(), 5, b"later").unwrap();
    writer.commit(None, false, |_| Ok(())).unwrap();
    let mut grown = writer.file_mut().get_ref().clone();
    grown.extend_from_slice(b"an incomplete tail the recorder never committed");
    std::fs::write(dir.0.join("saved.battleplan"), &saved).unwrap();
    std::fs::write(dir.0.join("grown.battleplan"), &grown).unwrap();
    let held = crate::recording_identity(&dir.0.join("saved.battleplan")).unwrap();
    assert_eq!(crate::recording_identity(&dir.0.join("grown.battleplan")).unwrap(), held, "an unsaved revision and an incomplete tail changed the recording's key");
    assert_eq!(crate::committed_identity(&saved[..]).unwrap(), held, "the path and the held snapshot are keyed by one routine");
}

#[test]
fn item_r3_11_hours_at_the_ends_of_the_range_chunk_and_sort_without_overflow() {
    for (first, last) in [(i32::MAX - 1, i32::MAX), (i32::MIN, i32::MIN + 1), (i32::MAX - crate::CHUNK_HOURS - 5, i32::MAX)] {
        let branch = Span::new(first, last).unwrap();
        let cut = chunks(branch);
        assert_eq!((cut.first().unwrap().first(), cut.last().unwrap().last()), (first, last));
        assert!(cut.windows(2).all(|pair| i64::from(pair[0].last()) + 1 == i64::from(pair[1].first())));
    }
    let dir = scratch("manifest-ends");
    let cache = timeline::Cache::new(&dir.0, u64::MAX).unwrap();
    let mut wide = manifest(1);
    wide.span = Span::new(i32::MIN, i32::MAX).unwrap();
    wide.recording.segments = vec![(1, i32::MIN, i32::MAX)];
    crate::write_manifest(&cache, &wide).unwrap();
    crate::write_manifest(&cache, &manifest(2)).unwrap();
    assert_eq!(crate::read_manifests(&cache, &[7; 16]).unwrap(), [wide, manifest(2)], "the widest manifest comes first");
}

fn identity_named(name: &str) -> crate::Identity {
    crate::Identity { name: TextValue::from_option(Some(name), Reason::new("no name").unwrap()), paint: Paint::Series(1), art: None }
}

#[test]
fn item_r3_12_identity_is_never_carried_across_hours_where_it_was_unknown() {
    let mut identities = crate::Identities::default();
    identities.known(0, 9);
    identities.known(20, 29);
    identities.push("AAA", 0, identity_named("Alpha"));
    assert_eq!(identities.at("AAA", 5), identity_named("Alpha"));
    let unknown = identities.at("AAA", 12);
    assert!(matches!(&unknown.name, TextValue::Partial { text, .. } if text.as_str() == "AAA"), "an hour with unknown identity shows the tag with its reason: {:?}", unknown.name);
    assert_eq!((unknown.paint, unknown.art), (Paint::Role(scene_style::ColourRole::Missing), None), "no colour or flag is carried into the unknown hours");
    assert_eq!(identities.at("AAA", 25), identity_named("Alpha"));
    assert!(identities.changes_in(9, 10) && identities.changes_in(19, 20), "both edges of the unknown hours are changes");
    assert!(!identities.changes_in(10, 19));
    let mut late = crate::Identities::default();
    late.known(0, 99);
    late.push("BBB", 10, identity_named("Bravo"));
    late.push("BBB", 20, identity_named("Bravo the Second"));
    late.push("BBB", 0, identity_named("Bravo the Second"));
    assert_eq!(late.at("BBB", 5), identity_named("Bravo the Second"), "an earlier insertion equal to the last stored identity was dropped");
    assert_eq!(late.at("BBB", 15), identity_named("Bravo"));
}

#[test]
fn item_r3_13_every_holder_of_a_shared_tag_is_keyed_by_its_slot() {
    let identities = crate::Identities::unavailable("not loaded here");
    let keys = |holders: &[(&str, Option<u32>)]| {
        let mut rows = crate::rows::CountryRows::new(&catalogue::FACTORIES, &identities, 0);
        for &(tag, slot) in holders {
            rows.row(tag, slot);
        }
        rows.finish().rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(keys(&[("AAA", Some(7)), ("BBB", Some(1)), ("AAA", Some(3))]), ["AAA#3", "AAA#7", "BBB"], "both holders are qualified, not only the second");
    assert_eq!(keys(&[("AAA", Some(7))]), ["AAA"]);
    assert_eq!(keys(&[("AAA", None), ("AAA", None)]).len(), 2, "two holders without a slot stay two rows");
}

#[test]
fn an_altered_manifest_extent_is_refused_and_can_be_withdrawn() {
    let dir = scratch("manifest-extent");
    let cache = timeline::Cache::new(&dir.0, u64::MAX).unwrap();
    let truth = manifest(1);
    crate::write_manifest(&cache, &truth).unwrap();
    let path = crate::manifest_path(&cache, &truth);
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("last=99", "last=899")).unwrap();
    assert!(crate::read_manifests(&cache, &[7; 16]).unwrap().is_empty(), "a manifest whose extent was changed on disk is listed");
    assert!(crate::chain_manifests(&cache, &[7; 16], 1, &truth.recording.segments).unwrap().is_empty(), "a manifest whose extent was changed on disk is handed to the shell");
    assert!(!crate::published(&cache, &truth).unwrap(), "a manifest whose extent was changed on disk is accepted for its chain");
    crate::take_back_manifest(&cache, &truth).unwrap();
    assert!(!path.exists(), "a take-back left the altered manifest at the variant's path");
}

#[test]
fn an_old_report_cannot_certify_a_new_dataset_version() {
    let dir = scratch("report-version");
    let cache = timeline::Cache::new(&dir.0, u64::MAX).unwrap();
    let truth = manifest(1);
    crate::write_report(&cache, &truth, &[("land.army?count=owner".to_owned(), 8, crate::Reported::Whole)]).unwrap();
    assert_eq!(crate::read_report(&cache, &truth, |_| Some(8)).unwrap(), Some(vec![("land.army?count=owner".to_owned(), crate::Reported::Whole)]), "a line for the version it was written for is read");
    assert_eq!(crate::read_report(&cache, &truth, |_| Some(9)).unwrap(), Some(Vec::new()), "a line written for version 8 was taken as the word on version 9");
}
