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
    let zza = dashboard_base::test_fixtures::NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: 5 };
    let frames = (100..=101).map(|hour| dashboard_base::test_fixtures::named_frame(hour, &[zza])).collect();
    let (path, options) = dashboard_base::test_fixtures::recording_with_facts_frames(&root.0, &[NAMES], frames, true);
    let sourced = crate::sourced_with(&path, &crate::Inputs { content_cache: root.0.join("bake-content"), ..crate::Inputs::default() }).unwrap();
    let (without, source) = (&sourced.opened, &sourced.source);
    let installed = dashboard_base::products::LoadContext { content: Some(dashboard_base::products::ContentOptions { allow_unverified: false, ..options }) };
    let facts = source.in_scope(|| dataset::Facts {
        identities: std::sync::Arc::new(dashboard_base::world::identities::identities(source, &installed, without.branch)),
        groups: std::sync::Arc::new(dashboard_base::army_groups::groups(source, &installed)),
        names: std::sync::Arc::new(dashboard_base::content::names(source, installed.content.as_ref())),
        definitions: std::sync::Arc::new(dashboard_base::content::definitions(source, installed.content.as_ref())),
        ..dataset::Facts::default()
    });
    let language = dashboard_base::content::recorded_language(source.replay_ref());
    assert!(without.recording.content.is_some(), "a bake with no game folder keys the recording's facts");
    assert_eq!(without.recording.content, Some((bake::facts_key(&facts, &language), language)), "and they are the facts read with the game folder chosen");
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
    let plan = bake::Plan { instances: vec![instance.clone()], from: None, through: None, workers: 1, registered: vec![dataset::Registration::Chain(&dataset::factories::DATASET)] };
    let baked = bake::bake(&opened, &cache, &plan, &|_| {}, &std::sync::atomic::AtomicBool::new(false));
    assert!(matches!(baked.ended, bake::Ended::Complete), "{:?}", baked.ended);
    let chunk = dataset::chunks(opened.span)[0];
    let mut cursor = cache.open(&dataset::cache_key(&opened.recording, &instance, chunk), chunk, dataset::StateCodec::of(instance.descriptor)).unwrap().expect("the unit is stored");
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

#[test]
fn a_bake_under_other_joins_is_never_served_for_this_chain() {
    use dashboard_base::test_fixtures::{NamedCountry, named_frame, recording_with_facts_sessions};
    use widget_core::model::RowKey;
    dashboard_base::test_fixtures::game::enter();
    let root = dir("joins");
    let session = |id: u64, hours: std::ops::RangeInclusive<i32>| {
        let country = NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: i64::try_from(id).unwrap() * 10 };
        (id, hours.map(|hour| named_frame(hour, &[country])).collect())
    };
    let path = recording_with_facts_sessions(&root.0, &[NAMES], vec![session(1, 100..=110), session(2, 105..=115), session(3, 108..=112)]);
    let open = |joins: &[(u64, u64)]| crate::open_with(&path, &crate::Inputs { branch: Some(3), joins: joins.iter().copied().collect(), content_cache: root.0.join("bake-content") }).unwrap();
    let through_second = open(&[]);
    let through_first = open(&[(3, 1)]);
    assert_eq!(through_second.branch, through_first.branch, "the join choice keeps the branch id");
    assert_eq!(through_second.recording.segments, [(0, 100, 104), (1, 105, 107), (2, 108, 112)]);
    assert_eq!(through_first.recording.segments, [(0, 100, 107), (2, 108, 112)], "and changes what the branch holds");
    let cache = timeline::Cache::new(root.0.join("cache"), u64::MAX).unwrap();
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let plan = bake::Plan { instances: vec![instance.clone()], from: None, through: None, workers: 1, registered: vec![dataset::Registration::Chain(&dataset::factories::DATASET)] };
    let bake = |opened: &bake::Opened| {
        let baked = bake::bake(opened, &cache, &plan, &|_| {}, &std::sync::atomic::AtomicBool::new(false));
        assert!(matches!(baked.ended, bake::Ended::Complete), "{:?}", baked.ended);
    };
    let manifest = |opened: &bake::Opened| dataset::published(&cache, &dataset::Manifest { recording: opened.recording.clone(), span: opened.span }).unwrap();
    let military = |recording: &dataset::Recording, hour: i32| {
        let chunk = dataset::chunks(through_second.span)[0];
        let mut cursor = cache.open(&dataset::cache_key(recording, &instance, chunk), chunk, dataset::StateCodec::of(instance.descriptor)).unwrap().expect("the unit is stored");
        cursor.seek(hour).unwrap();
        let state = cursor.state().unwrap();
        let row = state.table.position(&RowKey::from("ZZA#7")).unwrap();
        state.table.cell(row, state.table.column("military.built").unwrap()).clone()
    };
    bake(&through_second);
    assert_ne!(military(&through_second.recording, 106), military(&through_second.recording, 102), "the bake through the second session holds its figures at hour 106");
    assert!(!manifest(&through_first), "a bake under other joins is nothing baked for this chain");
    bake(&through_first);
    assert!(manifest(&through_first), "the bake of this chain");
    let served = through_first.recording;
    assert_eq!(military(&served, 106), military(&served, 102), "hour 106 is the first session's under this choice");
    assert!(manifest(&through_second), "and the other chain's bake is still served for its own choice");
}

#[test]
fn names_fact_comes_only_from_the_recording_and_changes_the_content_digest() {
    use dashboard_base::test_fixtures::{recording_with_facts_frames, source};
    use widget_core::{Text, TextValue};
    dashboard_base::test_fixtures::game::enter();
    let first_root = dir("names-first");
    let second_root = dir("names-second");
    let first_file = ("localisation/english/zz_items_l_english.yml", "\u{feff}l_english:\n zz_carbine:0 \"Zed Carbine\"\n zz_scripted:0 \"[Root.GetName] Carbine\"\n");
    let second_file = ("localisation/english/zz_items_l_english.yml", "\u{feff}l_english:\n zz_carbine:0 \"Zed Carbine Mk II\"\n zz_scripted:0 \"[Root.GetName] Carbine\"\n");
    let (first_path, first_options) = recording_with_facts_frames(&first_root.0, &[first_file], vec![source(1, 100, Some(1))], true);
    let (second_path, _) = recording_with_facts_frames(&second_root.0, &[second_file], vec![source(1, 100, Some(1))], true);

    std::fs::write(first_options.options.game_dir.join(first_file.0), "\u{feff}l_english:\n zz_carbine:0 \"Installed Override\"\n").unwrap();

    let sourced = crate::sourced_with(&first_path, &crate::Inputs { content_cache: first_root.0.join("bake-content"), ..crate::Inputs::default() }).unwrap();
    let first = &sourced.opened;
    let second = crate::open_with(&second_path, &crate::Inputs { content_cache: second_root.0.join("bake-content"), ..crate::Inputs::default() }).unwrap();

    assert_eq!(first.facts.names.text("zz_carbine"), TextValue::Known(Text::new("Zed Carbine").unwrap()));
    assert_eq!(second.facts.names.text("zz_carbine"), TextValue::Known(Text::new("Zed Carbine Mk II").unwrap()));

    let installed = dashboard_base::products::ContentOptions { allow_unverified: false, ..first_options };
    let with_folder = sourced.source.in_scope(|| dashboard_base::content::names(&sourced.source, Some(&installed)));
    assert_eq!(with_folder.text("zz_carbine"), TextValue::Known(Text::new("Zed Carbine").unwrap()), "playback takes names from the recording's own facts, never the installed folder");

    assert_eq!(first.facts.names.text("zz_absent"), TextValue::Known(Text::new("zz_absent").unwrap()), "a key the recording's localisation has no entry for is shown as the key, as the game shows it");

    let scripted = first.facts.names.text("zz_scripted");
    assert!(matches!(&scripted, TextValue::Partial { text, reason, .. } if text.as_str() == "\u{2026} Carbine" && reason.as_str().contains("[Root.GetName]")), "{scripted:?}");

    assert_ne!(first.recording.content, second.recording.content, "changing a recorded name must change the bake content digest");
}

#[test]
fn open_fills_commands_fact_and_measures_cost() {
    use dashboard_base::test_fixtures::{NamedCountry, named_frame, recording_with_facts_frames};
    use dataset::commands::ActorCountry;
    use replay_data::rows::TableId;
    use replay_recording::cells::count_reads;
    use replay_recording::command_packet::{Event, Origin};
    use replay_recording::records::Records;

    use bake::testing::{command_actor, command_packet, command_span};

    dashboard_base::test_fixtures::game::enter();
    let root = dir("commands-open");
    let zza = NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: 5 };
    let zzc = NamedCountry { slot: 9, id: 901, tag: "ZZC", name_tag: "", colour: [0.1, 0.2, 0.3], group: "calm", military: 3 };
    let frames = (100..=147).map(|hour| named_frame(hour, &[zza, zzc])).collect();
    let (path, _) = recording_with_facts_frames(&root.0, &[NAMES], frames, true);

    let initial = crate::open(&path, None, None).unwrap();
    let session = initial.replay_ref().sessions[0].clone();
    let freq = session.qpc_frequency;
    assert!(freq > 0);
    let spans: Vec<_> = (100..=147)
        .map(|hour| {
            let base = u64::try_from(hour - 100).unwrap() * 60 * freq;
            command_span(base, base + 60 * freq, hour, hour % 4 == 0)
        })
        .collect();
    let events: Vec<_> = (100..=147)
        .map(|hour| Event {
            qpc: u64::try_from(hour - 100).unwrap() * 60 * freq + 15 * freq,
            hour,
            actor: 1,
            player: 1,
            kind: 1,
            command_country: Some(701),
            origin: Origin::PlayerOrder,
            sequence: u32::try_from(hour - 99).unwrap(),
            paused: hour % 4 == 0,
        })
        .collect();
    let added = Records {
        controls: vec![command_packet(initial.branch, session.id, 1, 1, 0, spans, |batch| {
            batch.actors = vec![
                command_actor(1, 701, "ZZA", "Vexil", b"vex", 0),
                command_actor(2, 9999, "ZZX", "Miral", b"mir", 0),
                command_actor(3, 0, "", "Sable", b"sab", 0),
            ];
            batch.events = events;
        })],
        ..Default::default()
    };
    replay::campaign::writer::revise(
        &path,
        initial.replay_ref().recording(),
        &replay::campaign::writer::Addition { records: Some(&added), facts: None },
        true,
        3,
    )
    .unwrap();
    drop(initial);

    let opened = crate::open(&path, None, None).unwrap();
    let commands = &opened.facts.commands;
    assert_eq!(commands.unavailable_reason(), None);
    assert!(commands.recorded());
    assert!(commands.observed(100));
    assert!(commands.observed(147));
    assert_eq!(commands.clock(101).len(), 1);
    assert_eq!(commands.clock(101)[0].recorded_ticks, u128::from(60 * freq));
    assert_eq!(commands.clock(101)[0].playing_ticks, Some(u128::from(60 * freq)));
    assert_eq!(commands.clock(100)[0].playing_ticks, Some(0));

    let actors = commands.actors(101);
    assert_eq!(actors.len(), 3);
    assert_eq!(actors[0].country, ActorCountry::Placed { slot: 7, tag: Some("ZZA") });
    assert_eq!(actors[0].counts.orders, 1);
    assert!(matches!(actors[1].country, ActorCountry::Unplaced { raw: 9999, tag: Some("ZZX"), reason } if reason.contains("9999")));
    assert_eq!(actors[2].country, ActorCountry::Observer);

    let (reloaded, reads) = count_reads(|| bake::commands::load(opened.replay_ref(), opened.branch, &opened.recording.segments));
    assert!(reads.is_empty(), "loading Commands reads no table: country links are read for a window when an hour in it is asked: {:?}", reads.keys().collect::<Vec<_>>());
    let (placed, reads) = count_reads(|| reloaded.actors(101).into_iter().map(|actor| actor.country).collect::<Vec<_>>());
    assert_eq!(placed, actors.iter().map(|actor| actor.country).collect::<Vec<_>>());
    let link_reads = reads.get(&TableId::CountryLinks).copied().unwrap_or_default();
    assert_eq!(link_reads.opened, 1);
    assert_eq!(link_reads.columns, 1);
    assert_eq!(reads.len(), 1, "only CountryLinks is opened while placing the window's actors");
    assert_eq!(&reloaded, commands.as_ref());

    let rec = opened.replay_ref().recording();
    let (records_stored, records_raw) = rec
        .records_extents()
        .iter()
        .fold((0u64, 0u64), |(s, r), ext| (s + ext.stored, r + ext.raw));
    let links_entry = rec.table_entry(0, 0, TableId::CountryLinks.index()).unwrap();
    let restore_stored: u64 = links_entry
        .unit
        .first
        .iter()
        .chain(links_entry.unit.restore.iter())
        .flat_map(|part| part.streams.iter().flat_map(|(_, chunks)| chunks.iter().map(|c| u64::from(c.frame.stored))))
        .sum();
    let parts_stored: u64 = links_entry
        .unit
        .parts
        .iter()
        .flat_map(|part| part.frames.iter().map(|frame| u64::from(frame.stored)))
        .sum();
    let links_stored = restore_stored + parts_stored;
    assert!(records_stored > 0);
    assert!(records_raw >= records_stored);
    assert!(links_stored > 0);
    assert!(commands.memory_bytes() > 0);
}

#[test]
fn a_baked_unit_is_stale_when_control_records_change() {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    use dashboard_base::test_fixtures::{NamedCountry, named_frame, recording_with_facts_frames};
    use replay_recording::records::Records;
    use widget_core::model::{Cell, RowKey};
    use widget_core::{Fixed, TextValue, Value};

    use bake::testing::{command_packet, command_span};

    dashboard_base::test_fixtures::game::enter();
    let root = dir("commands-staleness");
    let zza = NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: 5 };
    let frames = (100..=105).map(|hour| named_frame(hour, &[zza])).collect();
    let (path, _) = recording_with_facts_frames(&root.0, &[NAMES], frames, true);

    let seed = crate::open(&path, None, None).unwrap();
    let session = seed.replay_ref().sessions[0].clone();
    let freq = session.qpc_frequency;
    let first_spans: Vec<_> = (100..=102)
        .map(|hour| {
            let base = u64::try_from(hour - 100).unwrap() * 60 * freq;
            command_span(base, base + 60 * freq, hour, false)
        })
        .collect();
    let first_records = Records {
        controls: vec![command_packet(seed.branch, session.id, 1, 1, 0, first_spans, |_| {})],
        ..Default::default()
    };
    replay::campaign::writer::revise(
        &path,
        seed.replay_ref().recording(),
        &replay::campaign::writer::Addition { records: Some(&first_records), facts: None },
        true,
        3,
    )
    .unwrap();
    drop(seed);

    let registration = catalogue::dataset("players.clock").expect("players.clock is catalogued");
    let descriptor = registration.descriptor();
    let instance = descriptor.instance(descriptor.defaults());
    let plan = bake::Plan {
        instances: vec![instance.clone()],
        from: None,
        through: None,
        workers: 1,
        registered: vec![registration],
    };
    let cache = timeline::Cache::new(root.0.join("cache"), u64::MAX).unwrap();

    let bake_once = |opened: &bake::Opened| -> Vec<bake::Done> {
        let seen = Mutex::new(Vec::new());
        let baked = bake::bake(
            opened,
            &cache,
            &plan,
            &|p| seen.lock().unwrap().push(p.done),
            &AtomicBool::new(false),
        );
        assert!(matches!(baked.ended, bake::Ended::Complete), "{:?}", baked.ended);
        seen.into_inner().unwrap()
    };

    let read_hour = |opened: &bake::Opened, hour: i32| {
        let chunk = dataset::chunks(opened.span)[0];
        let mut cursor = cache
            .open(&dataset::cache_key(&opened.recording, &instance, chunk), chunk, dataset::StateCodec::of(instance.descriptor))
            .unwrap()
            .expect("players.clock unit is stored");
        cursor.seek(hour).unwrap();
        let state = cursor.state().unwrap();
        let row = state.table.position(&RowKey::from("100")).unwrap_or_else(|| {
            panic!(
                "hour {hour}: row 100 missing; state.missing={:?}, rows={:?}",
                state.missing,
                state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()
            )
        });
        let rec = state.table.cell(row, state.table.column("recorded").unwrap()).value().and_then(Value::measured).map(Fixed::trunc);
        let cov = match state.table.cell(row, state.table.column("coverage").unwrap()) {
            Cell::Text(TextValue::Known(t)) => (t.as_str().to_owned(), true),
            Cell::Text(TextValue::Partial { text, .. }) => (text.as_str().to_owned(), false),
            other => panic!("unexpected coverage cell: {other:?}"),
        };
        (rec, cov)
    };

    let before = crate::open(&path, None, None).unwrap();
    assert_eq!(bake_once(&before), vec![bake::Done::Baked]);
    assert_eq!(read_hour(&before, 105), (Some(180), ("Incomplete".to_owned(), false)));
    assert_eq!(bake_once(&before), vec![bake::Done::Present], "unchanged recording serves cached bake");

    let second_spans: Vec<_> = (103..=105)
        .map(|hour| {
            let base = u64::try_from(hour - 100).unwrap() * 60 * freq;
            command_span(base, base + 60 * freq, hour, false)
        })
        .collect();
    let second_records = Records {
        controls: vec![command_packet(before.branch, session.id, 1, 1, 1, second_spans, |batch| batch.kinds.clear())],
        ..Default::default()
    };
    replay::campaign::writer::revise(
        &path,
        before.replay_ref().recording(),
        &replay::campaign::writer::Addition { records: Some(&second_records), facts: None },
        true,
        3,
    )
    .unwrap();

    let after = crate::open(&path, None, None).unwrap();
    let chunk = dataset::chunks(before.span)[0];
    assert_eq!(after.branch, before.branch);
    assert_eq!(after.recording.segments, before.recording.segments);
    assert_ne!(after.recording.identity, before.recording.identity, "new control records change committed identity");
    assert_ne!(
        dataset::cache_key(&after.recording, &instance, chunk),
        dataset::cache_key(&before.recording, &instance, chunk),
        "new control records invalidate the bake cache key"
    );

    assert_eq!(bake_once(&after), vec![bake::Done::Baked], "unit baked before command arrived is baked again after");
    assert_eq!(read_hour(&after, 105), (Some(360), ("Complete".to_owned(), true)));
}

#[test]
fn baking_without_a_command_dataset_never_builds_commands() {
    use dashboard_base::test_fixtures::{NamedCountry, named_frame, recording_with_facts_frames};
    use replay_recording::records::Records;

    use bake::testing::{command_packet, command_span};

    dashboard_base::test_fixtures::game::enter();
    let root = dir("commands-lazy");
    let zza = NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: 5 };
    let frames = (100..=105).map(|hour| named_frame(hour, &[zza])).collect();
    let (path, _) = recording_with_facts_frames(&root.0, &[NAMES], frames, true);

    let seed = crate::open(&path, None, None).unwrap();
    let session = seed.replay_ref().sessions[0].clone();
    let freq = session.qpc_frequency;
    let spans: Vec<_> = (100..=105)
        .map(|hour| {
            let base = u64::try_from(hour - 100).unwrap() * 60 * freq;
            command_span(base, base + 60 * freq, hour, false)
        })
        .collect();
    let records = Records {
        controls: vec![command_packet(seed.branch, session.id, 1, 1, 0, spans, |_| {})],
        ..Default::default()
    };
    replay::campaign::writer::revise(
        &path,
        seed.replay_ref().recording(),
        &replay::campaign::writer::Addition { records: Some(&records), facts: None },
        true,
        3,
    )
    .unwrap();
    drop(seed);

    let opened = crate::open(&path, None, None).unwrap();
    assert!(!opened.facts.commands.is_loaded(), "open does not eagerly build Facts.commands");

    let cache = timeline::Cache::new(root.0.join("cache"), u64::MAX).unwrap();
    let instance = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let plan = bake::Plan {
        instances: vec![instance],
        from: None,
        through: None,
        workers: 1,
        registered: vec![dataset::Registration::Chain(&dataset::factories::DATASET)],
    };
    let baked = bake::bake(&opened, &cache, &plan, &|_| {}, &std::sync::atomic::AtomicBool::new(false));
    assert!(matches!(baked.ended, bake::Ended::Complete), "{:?}", baked.ended);
    assert!(!opened.facts.commands.is_loaded(), "baking a plan with no command dataset never builds Facts.commands");

    assert!(opened.facts.commands.recorded());
    assert!(opened.facts.commands.is_loaded(), "reading Facts.commands builds it on demand");
}
