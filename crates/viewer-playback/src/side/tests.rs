use viewer_layer_core::test_support::host_recording::{Sum, record, units, busy, quick};
use super::SideThread;
use viewer_layer_core::layers::{Layer, View};
use crate::map_open::MapSide;
use viewer_layer_core::playhead_host::{Head, open};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

fn side(name: &str, layer: Box<dyn Layer>) -> SideThread {
    side_waking(name, layer, Arc::new(|| {}))
}

fn side_waking(name: &str, layer: Box<dyn Layer>, wake: Arc<dyn Fn() + Send + Sync>) -> SideThread {
    let (recording, _) = record(1, 8, busy);
    let entry = open(units(recording, name), quick()).unwrap();
    let side = SideThread::new(MapSide::with_products(entry, vec![layer], View::default()).unwrap(), wake).unwrap();
    side.anchor(0, false, 1.0, true);
    side
}

#[test]
fn a_playing_seek_withholds_buildings_while_composition_holds_the_layers() {
    let composes = Arc::new(Mutex::new(0));
    let mut side = side("buildings while composing after a backwards seek", Box::new(Sum::new(&composes)));
    side.products.buildings_hour = Some(5);
    assert!(side.buildings_drawable(&View::default(), 5));
    side.anchor(2, true, 1.0, true);
    side.products.composing = true;
    side.products.buildings_hour = None;
    assert!(!side.buildings_drawable(&View::default(), 2));
}

#[test]
fn a_missed_playing_window_withholds_raids_after_a_view_change_or_seek() {
    use crate::overlay::RaidOverlaySource;
    use viewer_foundation::perspective::Country;

    let composes = Arc::new(Mutex::new(0));
    let mut side = side("held raid overlay", Box::new(Sum::new(&composes)));
    side.campaign_scripts = true;
    side.products.lagging_scripts = true;
    side.products.branch = Some(1);
    side.products.ours = Some(7);
    side.products.drawn_raid_source = Some(RaidOverlaySource {
        branch: Some(1), seek: side.entry().playhead().epoch(), viewer: Some(7), schema: None,
    });
    (side.products.view.graphics.counters, side.products.view.graphics.raid_icons, side.products.view.sound) = (true, true, true);
    let shown = side.products.view.clone();
    let mut changed = shown.clone();
    changed.perspective.country = Country::Tag("ENG".into());
    let shared = Arc::clone(&side.shared);
    let _held = super::lock(&shared.held);
    assert!(side.window().is_none());
    assert!(side.raids_drawable(&shown.perspective, true, true));
    assert!(!side.raids_drawable(&shown.perspective, false, true));
    assert!(!side.raids_drawable(&shown.perspective, true, false));
    side.ask(changed.clone(), Head::Clock, None, None);
    let country_matches = side.raids_drawable(&changed.perspective, true, true);
    side.ask(shown.clone(), Head::Clock, None, None);
    side.products.ours = Some(8);
    let resolved_matches = side.raids_drawable(&shown.perspective, true, true);
    side.products.ours = Some(7);
    side.anchor(2, true, 1.0, true);
    let seek_matches = side.raids_drawable(&shown.perspective, true, true);
    assert_eq!((country_matches, resolved_matches, seek_matches), (false, false, false));
}

#[test]
fn a_paused_picture_settles_when_the_scripts_worker_cannot_start() {
    use viewer_layer_core::playhead_host::OrdersPolicy;
    use viewer_layers_political::scripts::{Held, NAME, Scripts};

    let (recording, _) = record(1, 8, busy);
    let entry = open(units(recording, "refused Scripts worker"), quick()).unwrap();
    let assets = Arc::new(viewer_raids::map::raids::test_support::unnamed_assets());
    let triggers = Arc::new(assets.trigger_content.clone());
    let policy = OrdersPolicy::MayLag;
    let scripts = Scripts::with(Held::new(assets, triggers, None, None), Vec::new()).for_first_picture(policy).fail_worker_start_for_test();
    let mut view = View::default();
    (view.graphics.counters, view.graphics.raid_icons) = (true, true);
    let composes = Arc::new(Mutex::new(0));
    let host = MapSide::with_orders_policy(entry, vec![Box::new(Sum::new(&composes)), Box::new(scripts)], view.clone(), policy).unwrap();
    assert!(host.refusals().any(|(layer, why)| layer == NAME && why.contains("fixture refused the Scripts worker")));
    let mut side = SideThread::new(host, Arc::new(|| {})).unwrap();
    side.anchor(2, false, 0.0, true);
    side.ask(view.clone(), Head::Still(2), None, None);
    side.wait_window(|side| side.on_screen().is_some_and(|on| on.drawn == Some(2))).unwrap();
    assert!(side.scripts_refused());
    assert!(side.scripts_exact_at(2));
    assert!(side.scripts_view_matches(&view));
    assert!(side.scripts_overlay_matches(None));
}

#[test]
fn a_scripts_schema_change_withholds_raids_and_keeps_the_overlay() {
    use crate::overlay::RaidOverlaySource;
    use viewer_layer_core::playhead_host::OrdersPolicy;
    use viewer_layers_political::scripts::{Held, Scripts};

    let (recording, _) = record(1, 8, busy);
    let entry = open(units(recording, "overlay with a changing Scripts request"), quick()).unwrap();
    let assets = Arc::new(viewer_raids::map::raids::test_support::unnamed_assets());
    let triggers = Arc::new(assets.trigger_content.clone());
    let policy = OrdersPolicy::MayLag;
    let layer = Scripts::with(Held::new(assets, triggers, None, None), Vec::new()).for_first_picture(policy);
    let mut view = View::default();
    (view.graphics.counters, view.graphics.raid_icons, view.sound) = (true, true, true);
    let mut host = MapSide::with_orders_policy(entry, vec![Box::new(layer)], view.clone(), policy).unwrap();
    let schema = |host: &MapSide| host.layer_parts().registered::<Scripts>().unwrap().schema();
    let before = schema(&host);
    assert!(before.is_some());
    view.sound = false;
    host.set_view(view.clone()).unwrap();
    let after = schema(&host);
    assert!(after.is_some() && before != after);

    let mut side = SideThread::new(host, Arc::new(|| {})).unwrap();
    let seek = side.entry().playhead().epoch();
    let source = |schema| RaidOverlaySource { branch: Some(1), seek, viewer: Some(7), schema };
    let before = source(before);
    let after = source(after);
    side.products.lagging_scripts = true;
    side.products.branch = after.branch;
    side.products.ours = after.viewer;
    side.products.view = view.clone();
    side.products.scripts_schema = after.schema.clone();
    side.products.drawn_raid_source = Some(before);
    side.products.retain_overlay_for(&after);
    assert!(!side.products.overlay_withdrawn);
    assert!(side.products.drawn_raid_source.is_some());
    assert!(!side.raids_drawable(&view.perspective, true, false));

    side.products.drawn_raid_source = Some(after);
    assert!(side.raids_drawable(&view.perspective, true, false));
}

#[test]
fn a_named_scripts_declaration_refusal_completes_an_exact_campaign_window() {
    use replay_data::rows::TableId;
    use viewer_layer_core::playhead_host::OrdersPolicy;
    use viewer_layer_core::test_support::recorded::record;
    use viewer_layers_political::scripts::{Held, Scripts};

    let mut units = record("withheld Scripts schema", 8, |_, _| {});
    Arc::make_mut(&mut units.kinds)[TableId::Countries.index()].clear();
    let assets = Arc::new(viewer_raids::map::raids::test_support::unnamed_assets());
    let triggers = Arc::new(assets.trigger_content.clone());
    let policy = OrdersPolicy::MayLag;
    let layer = Scripts::with(Held::new(assets, triggers, None, None), Vec::new()).for_first_picture(policy);
    let mut view = View::default();
    (view.graphics.counters, view.graphics.raid_icons) = (true, true);
    let vision = viewer_layer_core::vision::Vision::new(Arc::new(viewer_layer_core::vision::Content::new(Err("no fog in the fixture".to_owned()))));
    let mut host = MapSide::with_orders_policy(open(units, quick()).unwrap(), vec![Box::new(vision), Box::new(layer)], view.clone(), policy).unwrap();
    host.set_overlay(Box::new(StubOverlay { pending_refusal: Arc::default(), refused: false, hour: None }));
    assert!(host.vision_refused().is_some_and(|why| why.contains("Countries")));
    let mut side = SideThread::new(host, Arc::new(|| {})).unwrap();
    side.anchor(2, false, 0.0, true);
    side.ask(view, Head::Stepped(2), None, None);
    let mut window = side.stepped_window(2).unwrap();
    assert!(window.side().refusals().any(|(layer, why)| layer == viewer_layers_political::scripts::NAME && why.contains("Countries")));
    window.take(super::Wants { warnings: true, highlight: false });
    drop(window);
    assert!(side.scripts_refused());
    assert!(side.scripts_exact_at(2));
    assert!(side.scripts_overlay_matches(None));
    assert!(!side.products().overlay_coming());
}

#[test]
fn the_first_playing_repaint_withholds_buildings_for_the_previous_recorded_country() {
    use replay_columnar::manifest::Status;
    use replay_columnar::state::Cell;
    use replay_data::rows::TableId;
    use viewer_buildings::map_buildings::{CityTerrain, Defines, MapBuildingAssets};
    use viewer_foundation::{perspective::Country, visibility::{FogContent, Topology, test_defines}};
    use viewer_layer_core::{playhead_host::{OrdersPolicy, views::tests::hourly_steps}, test_support::recorded::{column, frames_at, record}, vision};
    use viewer_layers_infrastructure::buildings::{Buildings, BuildingsFed, Catalogue};

    struct EmptyMap(MapBuildingAssets);

    impl Catalogue for EmptyMap {
        fn assets(&self) -> &MapBuildingAssets { &self.0 }
        fn city(&self) -> CityTerrain<'_> { CityTerrain { width: 0, height: 0, spawn_city: viewer_gpu::province_map::BitMask::empty_ref() } }
        fn sprawl_cutoff(&self) -> f32 { 200.0 }
    }

    let units = record("Buildings of the previous recorded country", 8, |at, store| {
        if at == 0 {
            for (slot, raw) in [(0, 101u32), (1, 102)] {
                for table in [TableId::CountryLinks, TableId::Countries] {
                    let mut rows = store.table(table.index()).unwrap();
                    rows.insert_at(slot, u128::from(raw)).unwrap();
                    rows.write(slot, column(table, "canonical_slot"), Cell::U32(slot + 1)).unwrap();
                }
            }
            store.table(TableId::LocalPlayer.index()).unwrap().insert_at(0, 0).unwrap();
        }
        if at == 0 || at == 4 {
            let country = if at == 0 { 101 } else { 102 };
            store.table(TableId::LocalPlayer.index()).unwrap().write(0, column(TableId::LocalPlayer, "country"), Cell::U32(country)).unwrap();
        }
        for table in TableId::ALL {
            store.status(table.index(), Status::Complete, true, Some(at as i32), true).unwrap();
        }
    });
    let fog = FogContent { topology: Topology { land: [1].into(), sea: [2].into(), neighbors: [(1, vec![2]), (2, vec![1])].into() }, defines: test_defines() };
    let vision = vision::Vision::new(Arc::new(vision::Content::new(Ok(fog))));
    let defines = Defines { shrink_distance: 180.0, destroyed: 6_000_000, recovered: 8_000_000, damaged: 80_000, max_levels: 10, popup_speed: 5.0 };
    let catalogue = Arc::new(EmptyMap(MapBuildingAssets::stub(&Default::default(), defines, vec![], vec![], vec![], None)));
    let policy = OrdersPolicy::MayLag;
    let buildings = BuildingsFed::for_first_picture(Buildings::reading_vision(catalogue), policy);
    let view = View::default();
    assert_eq!(view.perspective.country, Country::Recorded);
    let entry = open(units, hourly_steps()).unwrap();
    let host = MapSide::with_orders_policy(entry, vec![Box::new(vision), Box::new(buildings)], view.clone(), policy).unwrap();
    let mut side = SideThread::new(host, Arc::new(|| {})).unwrap();
    side.anchor(2, true, 1.0, true);

    side.driven(|host| {
        frames_at(host, 2, "the first country", |host, frame| host.viewer() == Some(1) && frame.drawn == Some(2));
        host.upload_each(|layer| {
            if let Some(buildings) = layer.any_mut().and_then(|layer| layer.downcast_mut::<BuildingsFed>()) {
                buildings.install_for_test()?;
            }
            Ok(())
        }).unwrap();
    });
    assert_eq!(side.products.ours, Some(1));
    assert_eq!(side.products.buildings_hour, Some(2));

    side.driven(|host| {
        frames_at(host, 4, "the next country", |host, _| !host.composing() && host.viewer() == Some(2));
    });
    assert_eq!(side.products.ours, Some(2));
    assert!(!side.has_lagging_buildings());
    assert!(side.on_screen().is_some_and(|on| on.layers_show_at(4, true)));
    let shared = Arc::clone(&side.shared);
    let _busy = super::lock(&shared.held);
    side.first_picture_shown();
    side.begin_frame(true);
    assert!(side.window().is_none());
    assert!(side.buildings_view_matches(&view));
    assert!(!side.buildings_drawable(&view, 4), "the bounded snapshot cannot carry the previous country's installation");
}

#[test]
fn the_frames_window_never_waits_while_the_sides_thread_prepares_a_step() {
    let composes = Arc::new(Mutex::new(0));
    let armed = Arc::new(AtomicBool::new(false));
    let (mut layer, release, began) = Sum::held_settle(&composes);
    layer.settle_armed = Some(Arc::clone(&armed));
    let mut side = side("window never waits", Box::new(layer));
    side.driven(|side| viewer_layer_core::test_support::recorded::frames_at(side, 0, "composed at hour 0", |side, frame| frame.swapped.is_some() && !side.composing()));
    armed.store(true, Ordering::Release);
    side.ask(View::default(), Head::Paced(7), None, None);
    began.recv().expect("the layer entered settle while holding the side");
    for _ in 0..100 {
        assert!(side.window().is_none(), "no window while the side's thread holds the side");
        assert!(side.products().missed.is_some(), "the frame is told what the side's thread was doing, rather than waiting for it");
    }
    release.send(()).unwrap();
    side.wait_window(|side| side.applied() == Some(7)).unwrap();
    assert_eq!(side.products().missed, None, "the window is given again once settle finishes");
}

#[test]
fn retiring_the_side_releases_a_layer_waiting_in_its_step() {
    let composes = Arc::new(Mutex::new(0));
    let (mut layer, stop, in_step) = Sum::held_settle(&composes);
    layer.stop_on_retirement = Some(stop);
    let side = side("retirement during a step", Box::new(layer));
    side.ask(View::default(), Head::Stepped(5), None, None);
    in_step.recv().expect("the layer is settling with the side held");
    drop(side);
}

#[test]
fn a_view_asked_between_two_steps_is_taken_at_the_next_one() {
    let composes = Arc::new(Mutex::new(0));
    let mut side = side("view between steps", Box::new(Sum::new(&composes)));
    let high = View { camera_height: 4.0, ..View::default() };
    side.ask(View::default(), Head::Paced(4), None, None);
    side.wait_window(|side| side.applied() == Some(4)).unwrap();
    side.ask(high, Head::Paced(6), None, None);
    side.wait_window(|side| side.view().camera_height == 4.0).unwrap();
    let heights = side.with_side(|side| side.parts().unwrap().1[0].any().downcast_ref::<Sum>().unwrap().viewed.clone());
    assert!(heights.contains(&4.0), "the camera the view asked for reached the layer: {heights:?}");
    assert_eq!(side.view().camera_height, 4.0, "and the products say the view its picture stands at");
}

#[test]
fn a_stepped_frame_is_told_when_the_side_stops_in_its_step() {
    let composes = Arc::new(Mutex::new(0));
    let (layer, release, began) = Sum::settle_stops(&composes);
    let mut side = side("stepped failure", Box::new(layer));
    side.ask(View::default(), Head::Stepped(5), None, None);
    began.recv().expect("the side's thread settles the step");
    let _ = release.send(());
    assert!(side.stepped_window(5).is_none(), "no window once the side has stopped");
    let why = side.failure().expect("the frame is told why it has no window");
    assert!(why.contains("the test layer settles no further"), "named by the layer that stopped it: {why}");
}

#[test]
fn a_stepped_frame_refuses_by_name_rather_than_wait_for_a_picture_nothing_will_make() {
    let composes = Arc::new(Mutex::new(0));
    let mut side = side("stepped bound", Box::new(Sum::new(&composes).times_out_at(6)));
    side.ask(View::default(), Head::Stepped(3), None, None);
    drop(side.stepped_window(3).expect("the picture of the hour asked"));
    let short = (Duration::ZERO, Duration::ZERO);
    assert!(side.whole_at(6, short.0, short.1).is_none(), "no window for an hour nothing stands at");
    let why = side.take_refusal().expect("refused by name");
    assert!(why.contains("hour 6") && why.contains("Stepped(3)") && why.contains("whole at Some(3)"), "says what it waited for: {why}");
    assert!(side.failure().is_none(), "the side does not stop for a capture's refusal");
    drop(side.stepped_window(3).expect("the side still answers the frames after"));
    side.ask(View::default(), Head::Stepped(6), None, None);
    assert!(side.stepped_window(6).is_none(), "no window for an hour not made whole");
    let why = side.take_refusal().expect("refused by name");
    assert!(why.contains("times out once"), "says why: {why}");
    assert!(side.failure().is_none(), "the side does not stop for a capture's refusal");
    side.ask(View::default(), Head::Stepped(6), None, None);
    drop(side.stepped_window(6).expect("the refused hour asked again is made whole"));
    assert!(side.take_refusal().is_none());
}

#[test]
fn a_seek_while_catching_up_leaves_the_rows_driven_at_the_stepped_hour() {
    let composes = Arc::new(Mutex::new(0));
    let (layer, release, began) = Sum::held_settle(&composes);
    let mut side = side("seek while catching up", Box::new(layer));
    side.ask(View::default(), Head::Stepped(6), None, None);
    began.recv().expect("the side's thread settles within its catch-up");
    let before = side.entry().playhead().epoch();
    side.entry().anchor(2, false, 1.0, true);
    assert_ne!(side.entry().playhead().epoch(), before, "the seek is in force");
    let _ = release.send(());
    let mut window = side.stepped_window(6).expect("the picture of the hour asked");
    window.take(Default::default());
    drop(window);
    assert_eq!(side.applied(), Some(6), "the side stands at the stepped hour, so its views do");
}

#[test]
fn a_second_stepped_request_reuses_the_cached_window_after_a_seek_epoch_changes() {
    let composes = Arc::new(Mutex::new(0));
    let mut side = side("stepped cache after seek", Box::new(Sum::new(&composes)));
    side.ask(View::default(), Head::Stepped(6), None, None);
    let made = side.stepped_window(6).expect("the first stepped window").side().last_frame().made;

    let before = side.entry().playhead().epoch();
    side.entry().playhead().seek(2);
    assert_ne!(side.entry().playhead().epoch(), before);
    side.ask(View::default(), Head::Stepped(6), None, None);
    let window = side.stepped_window(6).expect("the second stepped window");
    assert_eq!(window.side().last_frame().made, made, "the cache can still serve the earlier seek");
}

#[test]
fn a_second_stepped_request_prepares_a_new_window_after_the_seek_epoch_changes() {
    let composes = Arc::new(Mutex::new(0));
    use viewer_layer_core::playhead_host::OrdersPolicy;

    let (recording, _) = record(1, 8, busy);
    let entry = open(units(recording, "campaign stepped cache after seek"), quick()).unwrap();
    let side = MapSide::with_orders_policy(entry, vec![Box::new(Sum::new(&composes))], View::default(), OrdersPolicy::MayLag).unwrap();
    let mut side = SideThread::new(side, Arc::new(|| {})).unwrap();
    side.anchor(0, false, 1.0, true);
    side.ask(View::default(), Head::Stepped(6), None, None);
    let made = side.stepped_window(6).expect("the first stepped window").side().last_frame().made;

    let before = side.entry().playhead().epoch();
    side.entry().playhead().seek(2);
    assert_ne!(side.entry().playhead().epoch(), before);
    side.ask(View::default(), Head::Stepped(6), None, None);
    let window = side.stepped_window(6).expect("the second stepped window");
    assert!(window.side().last_frame().made > made, "the old preparation cannot answer the new seek");
    assert_eq!(window.side().applied(), Some(6));
}

#[test]
fn a_fixed_seek_finishes_while_another_map_runs_the_shared_clock() {
    let composes = Arc::new(Mutex::new(0));
    let mut fast = side("two maps share an entry", Box::new(Sum::new(&composes)));
    let entry = Arc::clone(fast.entry());
    let slow = MapSide::with_products(Arc::clone(&entry), vec![Box::new(Sum::new(&composes))], View::default()).unwrap();
    let mut slow = SideThread::new(slow, Arc::new(|| {})).unwrap();
    fast.anchor(3, false, 4.0, true);
    fast.ask(View::default(), Head::Paced(3), None, None);
    fast.wait_window(|side| side.on_screen().is_some_and(|on| on.layers_show_at(3, false))).unwrap();
    entry.playhead().place(6);
    fast.anchor(6, true, 4.0, false);
    assert!(entry.playhead().playing());
    slow.ask(View::default(), Head::Still(3), None, None);
    slow.wait_window(|side| side.on_screen().is_some_and(|on| on.layers_show_at(3, false))).unwrap();
    assert_eq!(slow.applied(), Some(3));
}

#[test]
fn cached_readiness_expires_when_the_orders_reader_changes_schema() {
    use replay_data::{rows::TableId, scope::CaptureMode};
    use viewer_foundation::perspective::{Choice, Vision};
    use viewer_gpu::ribbon_content::OrderField;
    use viewer_layer_core::{playhead_host::{OrdersPolicy, views::tests::hourly_steps}, test_support::recorded::record};
    use viewer_layers_forces::orders::{Orders, Plans};

    struct EmptyPlans;
    impl Plans for EmptyPlans {
        fn build(&self, _frame: &replay_frame::frame::DecodedFrame, _ours: u32, _show_allied: bool) -> std::io::Result<OrderField> {
            Ok(OrderField::default())
        }
    }

    let recording = record("cached readiness after orders schema", 3, |hour, store| {
        for table in viewer_counter_products::map::orders::memo_tables(false) {
            store.status(table.index(), replay_columnar::manifest::Status::Complete, true, Some(hour as i32), true).unwrap();
        }
    });
    let entry = open(recording, hourly_steps()).unwrap();
    entry.set_capture(CaptureMode::Full);
    let orders = Orders::with_policy(Arc::new(EmptyPlans), OrdersPolicy::MayLag);
    orders.set_vision(Choice::default(), Arc::new(Vision::sharing(3, [])));
    let map = MapSide::with_orders_policy(entry, vec![Box::new(orders)], View::default(), OrdersPolicy::MayLag).unwrap();
    let mut side = SideThread::new(map, Arc::new(|| {})).unwrap();
    side.anchor(0, false, 1.0, true);
    side.ask(View::default(), Head::Stepped(0), None, None);
    let mut window = side.stepped_window(0).expect("the plan of hour 0 is ready");
    window.take(Default::default());
    drop(window);
    assert!(side.on_screen().unwrap().layers_show_at(0, false));
    assert!(side.orders_plan(0).is_some());

    let turn = super::lock(&side.shared.held);
    let (reader, generation) = turn.side.layer_parts().drawn::<Orders>("orders").unwrap().schema().unwrap();
    reader.declare_only(&[TableId::Clock]);
    assert_ne!(reader.schema_version(), generation);
    assert!(!side.shared.ready(&turn, 0));
    assert!(!side.on_screen().unwrap().layers_show_at(0, false));
    assert!(side.orders_plan(0).is_none());
}

#[test]
fn a_stepped_frames_window_is_the_picture_of_exactly_its_hour() {
    let composes = Arc::new(Mutex::new(0));
    let mut side = side("stepped picture", Box::new(Sum::new(&composes)));
    for hour in [3, 5, 6] {
        side.ask(View::default(), Head::Stepped(hour), None, None);
        let mut window = side.stepped_window(hour).expect("the picture of the hour asked");
        window.take(Default::default());
        drop(window);
        assert_eq!(side.applied(), Some(hour), "every step to the hour is applied");
        assert_eq!(side.last_frame().drawn, Some(hour), "and every layer shows it");
    }
    let high = View { camera_height: 4.0, ..View::default() };
    side.ask(high, Head::Stepped(6), None, None);
    let mut window = side.stepped_window(6).expect("the picture of the view asked");
    window.take(Default::default());
    drop(window);
    assert_eq!(side.view().camera_height, 4.0, "the picture stands at the view asked");
}

fn drive_until(side: &mut SideThread, woke_recv: &std::sync::mpsc::Receiver<()>, mut done: impl FnMut(&SideThread) -> bool) {
    for _ in 0..64 {
        woke_recv.recv_timeout(Duration::from_secs(5)).expect("side woke the frame");
        side.driven(|_| ());
        if done(side) {
            return;
        }
    }
    panic!("paused side did not settle within 64 woken turns");
}

fn come_to_rest(side: &mut SideThread, woke_recv: &std::sync::mpsc::Receiver<()>, hour: replay_data::Hour) -> u64 {
    for _ in 0..64 {
        {
            let turn = super::lock(&side.shared.held);
            let ask = side.shared.asked().expect("ask held");
            if turn.framed {
                if super::rests(&turn, &ask, hour, false, false) {
                    return turn.side.landed_seen();
                }
                assert_ne!(turn.side.landed_seen(), viewer_runtime::landed::count(), "a settled side stopped short of rest though nothing landed");
            }
        }
        woke_recv.recv_timeout(Duration::from_secs(5)).expect("a side short of rest woke the frame");
        side.driven(|_| ());
    }
    panic!("paused side did not come to rest within 64 woken turns");
}

#[test]
fn a_paused_side_wakes_on_seek_mode_switch_and_landed_answer_and_stops_at_rest() {
    use std::sync::mpsc;
    use viewer_layer_core::{playhead_host::views::Need, test_support::host_recording::table};
    let (woke_send, woke_recv) = mpsc::channel::<()>();
    let composes = Arc::new(Mutex::new(0));
    let mut side = side_waking("paused wake", Box::new(Sum::new(&composes)), Arc::new(move || {
        let _ = woke_send.send(());
    }));
    side.ask(View::default(), Head::Paced(3), None, None);
    drive_until(&mut side, &woke_recv, |side| side.applied() == Some(3) && side.on_screen().is_some_and(|on| on.settled && on.drawn == Some(3)));

    side.anchor(6, false, 0.0, true);
    side.ask(View::default(), Head::Paced(6), None, None);
    drive_until(&mut side, &woke_recv, |side| side.applied() == Some(6) && side.on_screen().is_some_and(|on| on.settled && on.drawn == Some(6)));

    let switched = View { map_mode: viewer_map_modes::map_mode::MapMode::Stock(viewer_map_modes::map_mode::Stock::Supply), ..View::default() };
    side.ask(switched.clone(), Head::Paced(6), None, None);
    drive_until(&mut side, &woke_recv, |side| side.mode_on_screen() == Some(&switched.map_mode) && side.on_screen().is_some_and(|on| on.settled && on.drawn == Some(6)));

    let ask_before = side.shared.asked().expect("ask held").serial;
    side.ask(switched.clone(), Head::Paced(6), None, None);
    assert_eq!(side.shared.asked().expect("ask held").serial, ask_before, "an identical live ask does not advance serial");
    let landed = come_to_rest(&mut side, &woke_recv, 6);
    assert!(woke_recv.try_recv().is_err() || viewer_runtime::landed::count() != landed, "an identical ask at rest wakes nothing");

    let table = table(0);
    let reader = side.views.reader("late column at the paused head", &[Need::columns(table, 1 << 1)]);
    drive_until(&mut side, &woke_recv, |_| reader.frame_of(6).is_some());
    assert!(side.with_side(|side| side.parts().unwrap().0.get(table).unwrap().holds(1)));
    assert_eq!(side.view().map_mode, switched.map_mode);

    let (send, _receive) = viewer_runtime::landed::channel::<u32>();
    send.send(1).unwrap();
    woke_recv.recv_timeout(Duration::from_secs(5)).expect("a landed answer wakes a resting paused side");
}

#[test]
fn a_view_change_keeps_independent_products_in_the_window() {
    let (recording, _) = record(2, 8, busy);
    let entry = open(units(recording, "hide one layer"), quick()).unwrap();
    let first = Sum::new(&Arc::new(Mutex::new(0)));
    let mut second = Sum::new(&Arc::new(Mutex::new(0)));
    (second.second, second.hide_high) = (true, true);
    let map = MapSide::with_products(entry, vec![Box::new(first), Box::new(second)], View::default()).unwrap();
    let mut side = SideThread::new(map, Arc::new(|| {})).unwrap();
    side.anchor(0, false, 1.0, true);
    side.ask(View::default(), Head::Paced(3), None, None);
    side.wait_window(|side| side.applied() == Some(3) && !side.composing() && side.draws("sum") && side.draws("second")).unwrap();
    side.ask(View { camera_height: 4.0, ..View::default() }, Head::Paced(3), None, None);
    side.wait_window(|side| {
        assert!(side.draws("sum") && !side.composing(), "every window keeps the independent product during the view change");
        side.view().camera_height == 4.0
    }).unwrap();
    assert!(side.with_side(|side| side.parts().is_some()));
}

struct StubOverlay {
    pending_refusal: Arc<AtomicBool>,
    refused: bool,
    hour: Option<replay_data::Hour>,
}

impl viewer_layer_core::playhead_host::Overlaying<crate::map_open::Products> for StubOverlay {
    fn ask(&mut self, _ask: crate::overlay::Ask) {}
    fn ask_step(&mut self, mut side: viewer_layer_core::playhead_host::OverlayStep<'_>, whole: bool, _lay: bool, _moved: Arc<viewer_unit_reads::counter_move::MovedHours>) -> bool {
        if side.layers.registered::<viewer_layer_core::vision::Vision>().is_some() && side.vision(whole).is_err() {
            return false;
        }
        self.hour = side.applied;
        true
    }
    fn join(&mut self, _layers: &[Box<dyn Layer>], _perspective: &viewer_foundation::perspective::Choice, _branch: Option<replay_data::BranchId>, _settling: viewer_layer_core::layers::Settling) -> bool {
        true
    }
    fn stepped(&mut self) {}
    fn stands_at(&self, hour: replay_data::Hour) -> bool {
        !self.refused && self.hour.is_some_and(|held| held >= hour)
    }
    fn take(&mut self) -> Option<viewer_runtime::landed::Landed<crate::overlay::Made>> {
        if self.pending_refusal.load(Ordering::Acquire) {
            self.refused = true;
            self.hour = None;
        }
        None
    }
    fn reset(&mut self) {
        self.hour = None;
        self.refused = false;
    }
    fn generation(&self) -> u64 {
        0
    }
    fn hour(&self) -> Option<replay_data::Hour> {
        (!self.refused).then_some(self.hour).flatten()
    }
    fn loading(&self) -> &[String] {
        &[]
    }
    fn missed(&self) -> &[replay_data::rows::TableId] {
        &[]
    }
    fn refused(&self) -> bool {
        self.refused
    }
    fn needs_reask(&self) -> bool {
        false
    }
    fn offered_stale(&self, _layers: viewer_layer_core::playhead_host::LayerParts<'_>, _branch: Option<replay_data::BranchId>) -> bool {
        false
    }
}

#[test]
fn a_paused_side_with_an_overlay_rests_when_settled_and_wakes_on_refusal() {
    use std::sync::mpsc;
    let (woke_send, woke_recv) = mpsc::channel::<()>();
    let composes = Arc::new(Mutex::new(0));
    let refused = Arc::new(AtomicBool::new(false));
    let (recording, _) = record(1, 8, busy);
    let entry = open(units(recording, "paused overlay rest"), quick()).unwrap();
    let mut map_side = MapSide::with_products(entry, vec![Box::new(Sum::new(&composes))], View::default()).unwrap();
    map_side.set_overlay(Box::new(StubOverlay { pending_refusal: Arc::clone(&refused), refused: false, hour: None }));
    let mut side = SideThread::new(map_side, Arc::new(move || {
        let _ = woke_send.send(());
    })).unwrap();
    side.anchor(0, false, 1.0, true);
    side.ask(View::default(), Head::Paced(4), None, None);
    drive_until(&mut side, &woke_recv, |side| side.applied() == Some(4) && side.on_screen().is_some_and(|on| on.settled && on.drawn == Some(4)));
    let landed = come_to_rest(&mut side, &woke_recv, 4);
    assert!(woke_recv.try_recv().is_err() || viewer_runtime::landed::count() != landed, "no extra wake once settled");
    refused.store(true, Ordering::Release);
    let (send, _recv) = viewer_runtime::landed::channel::<()>();
    send.send(()).unwrap();
    drive_until(&mut side, &woke_recv, |side| side.products().overlay_refused);
    assert!(side.products().overlay_refused && !side.products().overlay_coming() && side.products().overlay_hour.is_none());
    come_to_rest(&mut side, &woke_recv, 4);
}

#[test]
fn dropping_side_thread_releases_shared_and_entry() {
    let composes = Arc::new(Mutex::new(0));
    let (recording, _) = record(1, 4, busy);
    let entry = open(units(recording, "side drop cycle"), quick()).unwrap();
    let weak_entry = Arc::downgrade(&entry);
    let map_side = MapSide::with_products(entry, vec![Box::new(Sum::new(&composes))], View::default()).unwrap();
    let side = SideThread::new(map_side, Arc::new(|| {})).unwrap();
    let weak_shared = Arc::downgrade(&side.shared);
    drop(side);
    assert!(
        weak_shared.upgrade().is_none(),
        "SideThread drop must not leak Shared via side_progress cycle"
    );
    assert!(
        weak_entry.upgrade().is_none(),
        "SideThread drop must release playhead_host Entry"
    );
}

#[test]
fn first_picture_shown_wakes_unframed_side_thread() {
    use std::sync::mpsc;
    use viewer_layer_core::playhead_host::OrdersPolicy;

    let (woke_send, woke_recv) = mpsc::channel::<()>();
    let composes = Arc::new(Mutex::new(0));
    let (recording, _) = record(1, 8, busy);
    let entry = open(units(recording, "first picture pacing"), quick()).unwrap();
    let policy = OrdersPolicy::MayLag;
    let host = MapSide::with_orders_policy(
        entry,
        vec![Box::new(Sum::new(&composes))],
        View::default(),
        policy,
    )
    .unwrap();
    let mut side = SideThread::new(
        host,
        Arc::new(move || {
            let _ = woke_send.send(());
        }),
    )
    .unwrap();
    side.anchor(0, false, 0.0, true);
    side.ask(View::default(), Head::Still(0), None, None);
    side.wait_window(|side| side.on_screen().is_some_and(|on| on.drawn == Some(0)))
        .unwrap();
    while woke_recv.try_recv().is_ok() {}

    let looks_before = {
        let mut turn = super::lock(&side.shared.held);
        turn.framed = false;
        turn.looks
    };
    side.first_picture_shown();

    let mut cleared = false;
    for _ in 0..16 {
        if !side.shared.first_picture_shown.load(Ordering::Acquire)
            && super::lock(&side.shared.held).looks > looks_before
        {
            cleared = true;
            break;
        }
        woke_recv
            .recv_timeout(Duration::from_secs(2))
            .expect("first_picture_shown must bypass the !turn.framed wait and wake the frame");
    }
    assert!(
        cleared,
        "first_picture_shown must bypass the !turn.framed wait and let the side thread advance"
    );
}

#[test]
fn cancelled_compose_followed_by_late_replacement_read_recovers_without_new_request() {
    use replay_data::rows::TableId;
    use std::sync::mpsc;
    use viewer_layer_core::{
        layers::{Carried, Inputs, Settling},
        playhead_host::{OrdersPolicy, at_hour::HourTables, feed::ReaderClock, mirror::Mirrors},
        test_support::dual::{Rng, plain, plain_campaign, state_tables},
    };

    struct SwitchableClock(AtomicBool);

    impl recording::Clock for SwitchableClock {
        fn now(&self) -> std::time::Instant {
            let now = recording::Wall.now();
            if self.0.load(Ordering::Acquire) {
                now + Duration::from_secs(3600)
            } else {
                now
            }
        }
    }

    struct GatedLayer {
        table: TableId,
        entered: mpsc::Sender<()>,
        release: Arc<Mutex<mpsc::Receiver<()>>>,
        hour: Option<i32>,
    }

    impl Layer for GatedLayer {
        fn name(&self) -> &'static str {
            "gated"
        }

        fn inputs(&mut self, _view: &View, inputs: &mut Inputs<'_>) -> std::io::Result<()> {
            inputs.table(self.table, true)?;
            Ok(())
        }

        fn compose(&mut self, mirrors: &Mirrors) -> std::io::Result<()> {
            let _ = self.entered.send(());
            let _ = self.release.lock().unwrap_or_else(std::sync::PoisonError::into_inner).recv();
            self.hour = mirrors.get(self.table).and_then(viewer_layer_core::playhead_host::mirror::Mirror::head);
            Ok(())
        }

        fn apply(&mut self, _step: &playhead::Step, _mirrors: &Mirrors) {}

        fn settle(&mut self, mirrors: &Mirrors, _settling: Settling) -> std::io::Result<()> {
            self.hour = mirrors.get(self.table).and_then(viewer_layer_core::playhead_host::mirror::Mirror::head);
            Ok(())
        }

        fn carried(&self) -> Carried {
            Carried { entities: 0 }
        }

        fn held(&self) -> usize {
            usize::from(self.hour.is_some())
        }

        fn any(&self) -> &dyn std::any::Any {
            self
        }
    }

    let mut rng = Rng::new(91);
    let mut tables: Vec<TableId> = state_tables().into_iter().filter(|&table| plain(table)).collect();
    let table = tables.swap_remove(rng.below(tables.len() as u64) as usize);
    let campaign = plain_campaign(92, &[table], 160);
    let clock_gate = Arc::new(SwitchableClock(AtomicBool::new(false)));
    let (reader, line) = campaign.clocked(Arc::clone(&clock_gate) as Arc<dyn recording::Clock>);
    let (first, last) = (line.stretches.first().unwrap().first, line.stretches.last().unwrap().last);
    let reader_clock = Arc::new(ReaderClock::new(first, last, first));
    let source = HourTables::new(reader, line, Arc::clone(&campaign.kinds), None);
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let layer = GatedLayer { table, entered: entered_tx, release: Arc::new(Mutex::new(release_rx)), hour: None };
    let host = MapSide::on_reader(reader_clock, source, 0, None, vec![Box::new(layer)], View::default(), OrdersPolicy::Bounded).unwrap();
    let (woke_tx, woke_rx) = mpsc::channel::<()>();
    let mut side = SideThread::new(host, Arc::new(move || { let _ = woke_tx.send(()); })).unwrap();

    let pump_ui = |side: &mut SideThread| {
        side.begin_frame(true);
        if let Some(mut window) = side.window() {
            window.take(super::Wants::default());
        }
    };

    side.anchor(120, false, 0.0, true);
    side.ask(View::default(), Head::Still(120), None, None);
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    release_tx.send(()).unwrap();
    let mut reached_initial = false;
    for _ in 0..200 {
        if side.on_screen().is_some_and(|on| on.drawn == Some(120)) {
            reached_initial = true;
            break;
        }
        let _ = woke_rx.recv_timeout(Duration::from_millis(50));
        pump_ui(&mut side);
    }
    assert!(reached_initial, "side scheduler reached initial hour 120");

    side.anchor(60, false, 0.0, true);
    side.ask(View::default(), Head::Still(60), None, None);
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();

    clock_gate.0.store(true, Ordering::Release);
    side.anchor(80, false, 0.0, true);
    side.ask(View::default(), Head::Still(80), None, None);
    let mut saw_cancel_target = false;
    for _ in 0..200 {
        if super::lock(&side.shared.held).answered.is_some_and(|(_, head)| head == 80) {
            saw_cancel_target = true;
            break;
        }
        let _ = woke_rx.recv_timeout(Duration::from_millis(50));
        pump_ui(&mut side);
    }
    assert!(saw_cancel_target, "side scheduler received the replacement target hour 80 before releasing the blocked compose");
    release_tx.send(()).unwrap();

    let mut stranded_state_seen = false;
    for _ in 0..200 {
        let _ = woke_rx.recv_timeout(Duration::from_millis(50));
        pump_ui(&mut side);
        let turn = super::lock(&side.shared.held);
        if turn.side.composing() && !turn.side.worker_composing() && turn.side.reader_feed().is_some_and(|feed| feed.late() > 0) {
            stranded_state_seen = true;
            break;
        }
    }
    assert!(stranded_state_seen, "cancelled compose followed by a late read leaves superseded set with no worker running");

    clock_gate.0.store(false, Ordering::Release);
    let mut recovered = false;
    for _ in 0..200 {
        if entered_rx.try_recv().is_ok() {
            release_tx.send(()).unwrap();
        }
        let _ = woke_rx.recv_timeout(Duration::from_millis(50));
        pump_ui(&mut side);
        if side.on_screen().is_some_and(|on| on.drawn == Some(80)) && !side.composing() {
            recovered = true;
            break;
        }
    }
    assert!(recovered, "side scheduler retries the late replacement read and finishes hour 80 without a new request");
}
