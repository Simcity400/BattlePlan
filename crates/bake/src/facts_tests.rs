use std::path::PathBuf;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let path = std::env::temp_dir().join(format!("bake-facts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    Dir(path)
}

const NAMES: (&str, &str) = ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZA:0 \"Zedland\"\n");

#[test]
fn facts_with_no_folders_are_the_recordings_own() {
    dashboard_base::test_fixtures::game::enter();
    let root = dir("no-folders");
    let (path, options) = dashboard_base::test_fixtures::recording_with_facts(&root.0, &[NAMES]);
    let without = crate::open_with(&path, &crate::Inputs { content_cache: root.0.join("bake-content"), ..crate::Inputs::default() }).unwrap();
    let source = &without.source;
    let installed = dashboard_base::products::LoadContext { content: Some(dashboard_base::products::ContentOptions { allow_unverified: false, ..options }) };
    let facts = source.in_scope(|| dataset::Facts {
        identities: std::sync::Arc::new(dashboard_world::datasets::identities(source, &installed, without.branch)),
        groups: std::sync::Arc::new(dashboard_land::products::army::groups(source, &installed)),
    });
    let language = dashboard_base::content::recorded_language(source.replay_ref());
    assert!(without.recording.content.is_some(), "a bake with no game folder keys the recording's facts");
    assert_eq!(without.recording.content, Some((crate::facts_key(&facts, &language), language)), "and they are the facts read with the game folder chosen");
}

#[test]
fn a_named_country_baked_with_no_folders_shows_its_recorded_name() {
    use dashboard_base::test_fixtures::{NamedCountry, named_frame, recording_with_facts_frames};
    use widget_core::model::{Cell, Paint, RowKey};
    use widget_core::TextValue;
    dashboard_base::test_fixtures::game::enter();
    let root = dir("named");
    let zza = |name_tag| NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag, colour: [0.25, 0.5, 0.75], group: "zeal", military: 5 };
    let zzc = NamedCountry { slot: 9, id: 901, tag: "ZZC", name_tag: "", colour: [0.1, 0.2, 0.3], group: "calm", military: 3 };
    let frames = (0..48).map(|hour| named_frame(100 + hour, &[zza(if hour < 30 { "" } else { "ZZN" }), zzc])).collect();
    let names = ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZA:0 \"Zedland\"\n ZZN:0 \"New Zedland\"\n");
    let (path, _) = recording_with_facts_frames(&root.0, &[names], frames, true);
    let opened = crate::open_with(&path, &crate::Inputs { content_cache: root.0.join("bake-content"), ..crate::Inputs::default() }).unwrap();
    let cache = timeline::Cache::new(root.0.join("cache"), u64::MAX).unwrap();
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let plan = crate::Plan { instances: vec![instance.clone()], from: None, through: None, workers: 1, coarse: true, fine: true };
    let baked = crate::bake(&opened, &cache, &plan, &|_| {}, &std::sync::atomic::AtomicBool::new(false));
    assert!(matches!(baked.ended, crate::Ended::Complete), "{:?}", baked.ended);
    let chunk = dataset::chunks(opened.span)[0];
    let mut cursor = cache.open(&dataset::cache_key(&opened.recording, &instance, chunk), chunk, dataset::StateCodec).unwrap().expect("the unit is stored");
    let mut cell = |hour: i32, key: &str, column: &str| {
        cursor.seek(hour).unwrap();
        let state = cursor.state().unwrap();
        let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("hour {hour}: no row {key} in {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
        state.table.cell(row, state.table.column(column).unwrap()).clone()
    };
    let text = |cell: &Cell| match cell {
        Cell::Text(TextValue::Known(text)) => Some(text.as_str().to_owned()),
        _ => None,
    };
    assert_eq!(text(&cell(110, "ZZA#7", "name")).as_deref(), Some("Zedland"), "the recorded name, read with no game folder");
    assert_eq!(cell(110, "ZZA#7", "paint"), Cell::Paint(Paint::Recorded(scene_marks::Color::rgba(63, 127, 191, 255))), "the recorded colour");
    assert!(matches!(cell(110, "ZZA#7", "art"), Cell::Art(art) if &*art.handle == "flag-chain/1/ZZA_zeal;ZZA"), "the recorded flag chain: {:?}", cell(110, "ZZA#7", "art"));
    assert_eq!(text(&cell(129, "ZZA#7", "name")).as_deref(), Some("Zedland"));
    assert_eq!(text(&cell(130, "ZZA#7", "name")).as_deref(), Some("New Zedland"), "a renamed country takes its new name at the hour of the change");
    assert!(matches!(cell(110, "ZZC#9", "name"), Cell::Text(TextValue::NotRecorded(_) | TextValue::Partial { .. })), "a name the recording does not hold says so: {:?}", cell(110, "ZZC#9", "name"));
}
