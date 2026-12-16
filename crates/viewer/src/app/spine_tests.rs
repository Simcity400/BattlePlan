use super::{Config, Options, Playhead, Viewer};
use viewer_layer_core::{layers::{Carried, Settling, Inputs, Layer, Published, View}, test_support::recorded::record};
use crate::playhead_host::{MapSide, mirror::Mirrors, open, views::tests::hourly_steps};
use playhead::Step;
use replay_columnar::manifest::Status;
use replay_data::{BranchId, Hour, rows::TableId};
use replay_frame::branches::Gap;
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use viewer_gpu::frame::DayNight;
use viewer_runtime::presentation::{Continuity, UnitRestart};
use viewer_map_modes::map_mode::{MapMode, Stock};

const BRANCH: BranchId = 1;
const LAST: Hour = 11;

struct Gated {
    orders: bool,
    open: Arc<AtomicBool>,
    next: Option<Hour>,
    published: Option<Hour>,
    viewed: bool,
}

impl Layer for Gated {
    fn name(&self) -> &'static str {
        if self.orders { "orders" } else { "gated" }
    }
    fn inputs(&mut self, _view: &View, inputs: &mut Inputs<'_>) -> io::Result<()> {
        inputs.table(TableId::Countries, true)?;
        inputs.index(TableId::Countries, 0)
    }
    fn compose(&mut self, mirrors: &Mirrors) -> io::Result<()> {
        self.next = mirrors.get(TableId::Countries).and_then(|mirror| mirror.head());
        Ok(())
    }
    fn apply(&mut self, step: &Step, _mirrors: &Mirrors) {
        self.next = Some(step.last());
    }
    fn viewed(&mut self, _view: &View, _mirrors: &Mirrors) {
        self.viewed = true;
    }
    fn settle(&mut self, _mirrors: &Mirrors, _settling: Settling) -> io::Result<()> {
        if self.open.load(Ordering::Acquire) {
            self.published = self.next;
            self.viewed = false;
        }
        Ok(())
    }
    fn carried(&self) -> Carried {
        Carried { entities: usize::from(self.viewed) }
    }
    fn published(&self) -> Published {
        match self.published == self.next {
            true => Published::Current,
            false => self.published.map_or(Published::Nothing, Published::At),
        }
    }
    fn held(&self) -> usize {
        0
    }
    fn lags_while_playing(&self) -> bool {
        self.orders
    }
    fn made_at(&self, hour: Hour) -> bool {
        !self.orders || self.published == Some(hour)
    }
    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

fn side(name: &str) -> (MapSide, Arc<AtomicBool>) {
    let units = record(name, LAST as u32 + 1, |at, store| {
        store.status(TableId::Countries.index(), Status::Complete, true, Some(at as i32), true).unwrap();
    });
    let entry = open(units, hourly_steps()).unwrap();
    let gate = Arc::new(AtomicBool::new(true));
    let layer = Gated { orders: false, open: Arc::clone(&gate), next: None, published: None, viewed: false };
    let mut side = MapSide::with_products(entry, vec![Box::new(layer)], View::default()).unwrap();
    side.set_branch(BRANCH);
    (side, gate)
}

fn campaign_side(name: &str) -> (MapSide, Arc<AtomicBool>) {
    let units = record(name, LAST as u32 + 1, |at, store| {
        store.status(TableId::Countries.index(), Status::Complete, true, Some(at as i32), true).unwrap();
    });
    let entry = open(units, hourly_steps()).unwrap();
    let gate = Arc::new(AtomicBool::new(true));
    let layer = Gated { orders: false, open: Arc::clone(&gate), next: None, published: None, viewed: false };
    let mut side = MapSide::with_orders_policy(entry, vec![Box::new(layer)], View::default(), crate::playhead_host::OrdersPolicy::MayLag).unwrap();
    side.set_branch(BRANCH);
    (side, gate)
}

fn map(viewer: &mut Viewer) -> &mut viewer_playback::side::SideThread {
    viewer.playhead_map.as_mut().expect("the window's reader")
}

fn frames_at(side: &mut viewer_playback::side::SideThread, hour: Hour, mut done: impl FnMut(&MapSide) -> bool) {
    side.with_side_mut(|side| {
        viewer_layer_core::test_support::recorded::frames_at(side, hour, &format!("hour {hour}"), |side, _| done(side));
    });
    side.driven(|_| ());
}

fn shown(side: &mut viewer_playback::side::SideThread, hour: Hour) {
    frames_at(side, hour, |side| !side.composing() && side.last_frame().drawn == Some(hour));
}

struct BuildingsInstall {
    installed: Arc<AtomicBool>,
    may_lag: bool,
}

impl Layer for BuildingsInstall {
    fn name(&self) -> &'static str { "buildings" }
    fn inputs(&mut self, _view: &View, _inputs: &mut Inputs<'_>) -> io::Result<()> { Ok(()) }
    fn compose(&mut self, _mirrors: &Mirrors) -> io::Result<()> { Ok(()) }
    fn apply(&mut self, _step: &Step, _mirrors: &Mirrors) {}
    fn settle(&mut self, _mirrors: &Mirrors, _settling: Settling) -> io::Result<()> { Ok(()) }
    fn carried(&self) -> Carried { Carried::default() }
    fn held(&self) -> usize { 0 }
    fn any(&self) -> &dyn std::any::Any { self }
    fn uploaded(&self) -> bool { self.installed.load(Ordering::Acquire) }
    fn lags_while_playing(&self) -> bool { self.may_lag }
    fn first_picture_shown(&mut self, _view: &View) -> bool {
        self.may_lag = true;
        false
    }
}

fn buildings_installation(name: &str) -> (MapSide, Arc<AtomicBool>) {
    let units = record(name, LAST as u32 + 1, |at, store| {
        store.status(TableId::Countries.index(), Status::Complete, true, Some(at as i32), true).unwrap();
    });
    buildings_side(open(units, hourly_steps()).unwrap())
}

fn buildings_side(entry: Arc<crate::playhead_host::Entry>) -> (MapSide, Arc<AtomicBool>) {
    use crate::playhead_host::OrdersPolicy;
    let installed = Arc::new(AtomicBool::new(false));
    let mut side = MapSide::with_orders_policy(entry, vec![
        Box::new(Gated { orders: false, open: Arc::new(AtomicBool::new(true)), next: None, published: None, viewed: false }),
        Box::new(BuildingsInstall { installed: Arc::clone(&installed), may_lag: false }),
    ], View::default(), OrdersPolicy::MayLag).unwrap();
    side.set_branch(BRANCH);
    (side, installed)
}

#[test]
fn a_playing_visual_reload_waits_for_the_first_bounded_picture_and_artwork() {
    use crate::playhead_host::Head;

    let (side, installed) = buildings_installation("playing reload with Buildings held");
    let mut viewer = viewer(side, 2);
    viewer.speed = 1.0;
    let head = at(2);
    let now = viewer.last_step;
    viewer.restore_reloaded_clock(super::HeldClock { playhead: Some(head), playing: true, anchor: Some((head, true, 1.0)), at: now }, head, LAST, now);
    assert!(viewer.playing);
    map(&mut viewer).anchor(2, true, 1.0, true);
    frames_at(map(&mut viewer), 2, |side| !side.composing() && side.applied() == Some(2));
    whole_at(&mut viewer, 2);
    let mut playback = viewer_playback::playback::Playback::reading(viewer_playback::on_reader::fixture()).unwrap();
    assert!(!viewer.finish_first_picture(&mut playback, false, true), "the first bounded picture needs its Buildings installation");
    assert!(!viewer.shown_whole);
    assert!(map(&mut viewer).entry().playhead().playing());

    installed.store(true, Ordering::Release);
    shown(map(&mut viewer), 2);
    assert!(!viewer.finish_first_picture(&mut playback, true, true));
    assert!(!viewer.shown_whole);
    installed.store(false, Ordering::Release);
    viewer.tick_playhead(2.0, LAST);
    assert_eq!(viewer.playhead, Some(at(4)));
    frames_at(map(&mut viewer), 4, |side| !side.composing() && side.applied() == Some(4));
    assert_eq!(viewer.layers_on_screen(), Some((BRANCH, 2)), "the bounded picture can still show hour 2");
    assert!(!viewer.finish_first_picture(&mut playback, false, false));
    assert!(viewer.finish_first_picture(&mut playback, false, true));
    assert!(viewer.shown_whole && viewer.playing);
    assert_eq!(viewer.last_step, now, "showing the scene leaves the host clock anchor alone");

    viewer.tick_playhead(1.0, LAST);
    map(&mut viewer).ask(View::default(), Head::Paced(5), None, None);
    map(&mut viewer).wait_window(|side| !side.composing() && side.last_frame().drawn == Some(5)).unwrap();
    whole_at(&mut viewer, 5);
    assert!(viewer.load_complete(false, true), "Buildings can run behind once the scene is visible");
}

#[test]
fn showing_a_playing_campaign_again_waits_for_the_new_buildings_installation() {
    use crate::playhead_host::Head;

    let (side, installed) = buildings_installation("campaign before hide");
    let entry = Arc::clone(side.entry());
    let mut viewer = viewer(side, 2);
    viewer.playing = true;
    viewer.speed = 1.0;
    map(&mut viewer).anchor(2, true, 1.0, true);
    installed.store(true, Ordering::Release);
    shown(map(&mut viewer), 2);
    whole_at(&mut viewer, 2);
    let mut playback = viewer_playback::playback::Playback::reading(viewer_playback::on_reader::fixture()).unwrap();
    viewer.complete_first_picture(&mut playback);
    assert!(viewer.shown_whole);

    let epoch = entry.playhead().epoch();
    viewer.not_drawn();
    assert!(!viewer.shown_whole);
    assert!(viewer.overlay_hour().is_none());
    let (side, installed) = buildings_side(entry);
    viewer.side_opened(viewer_playback::side::SideThread::new(side, Arc::new(|| {})).unwrap());
    let reopened = map(&mut viewer);
    reopened.ask(View::default(), Head::Paced(2), None, None);
    reopened.wait_window(|side| !side.composing() && side.applied() == Some(2)).unwrap();
    assert_eq!(reopened.entry().playhead().epoch(), epoch);
    assert!(reopened.entry().playhead().playing());
    whole_at(&mut viewer, 2);
    assert!(!viewer.load_complete(false, true), "showing the same hour still needs a new scene installation");
    viewer.complete_first_picture(&mut playback);
    assert!(!viewer.shown_whole);

    installed.store(true, Ordering::Release);
    map(&mut viewer).wait_window(|side| !side.composing() && side.last_frame().drawn == Some(2)).unwrap();
    assert!(viewer.load_complete(false, true));
    viewer.complete_first_picture(&mut playback);
    assert!(viewer.shown_whole);
}

#[test]
fn a_recorded_country_change_withholds_the_previous_campaign_texture() {
    use replay_columnar::state::Cell;
    use viewer_foundation::{perspective::{Country, VISION_TABLES}, visibility::{FogContent, Topology, test_defines}};
    use viewer_layer_core::{test_support::recorded::column, vision};
    use std::collections::{BTreeMap, BTreeSet};

    let units = record("the recording changes viewing country", LAST as u32 + 1, |at, store| {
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
            store.table(TableId::LocalPlayer.index()).unwrap().write(0, column(TableId::LocalPlayer, "country"), Cell::U32(if at == 0 { 101 } else { 102 })).unwrap();
        }
        for &table in VISION_TABLES {
            store.status(table.index(), Status::Complete, true, Some(at as i32), true).unwrap();
        }
    });
    let entry = open(units, hourly_steps()).unwrap();
    let fog = FogContent { topology: Topology { land: BTreeSet::from([1]), sea: BTreeSet::from([2]), neighbors: BTreeMap::from([(1, vec![2]), (2, vec![1])]) }, defines: test_defines() };
    let vision = vision::Vision::new(Arc::new(vision::Content::new(Ok(fog))));
    let view = View::default();
    assert_eq!(view.perspective.country, Country::Recorded);
    let mut side = MapSide::with_orders_policy(entry, vec![Box::new(vision)], view, crate::playhead_host::OrdersPolicy::MayLag).unwrap();
    side.set_branch(BRANCH);
    let mut viewer = viewer(side, 2);
    viewer.perspective.country = Country::Recorded;
    map(&mut viewer).anchor(2, true, 1.0, true);
    frames_at(map(&mut viewer), 2, |side| side.viewer() == Some(1) && side.last_frame().drawn == Some(2));
    let epoch = map(&mut viewer).entry().playhead().epoch();
    let texture = Some(eframe::egui::TextureId::User(7));
    viewer.scene_target.texture = texture;
    viewer.scene_target.bound = Some(9);
    viewer.remember_map_request();
    assert_eq!(viewer.kept_map_texture(Some(9)), texture);

    viewer.playhead = Some(at(4));
    frames_at(map(&mut viewer), 4, |side| side.viewer() == Some(2) && side.last_frame().drawn == Some(4));
    assert_eq!(map(&mut viewer).entry().playhead().epoch(), epoch);
    assert_eq!(viewer.perspective.country, Country::Recorded);
    assert!(viewer.overlay_frame.is_none());
    assert_eq!(viewer.kept_map_texture(Some(9)), None, "the pending overlay belongs to a different recorded viewing country");
}

#[test]
fn a_waiting_overlay_never_repaints_a_campaign_texture_for_another_request() {
    use crate::playhead_host::OrdersPolicy;
    use viewer_layers_infrastructure::buildings::BuildingsFed;

    for dashboard in [false, true] {
        let policy = if dashboard { OrdersPolicy::Bounded } else { OrdersPolicy::MayLag };
        let units = record(&format!("cached Buildings texture, dashboard={dashboard}"), LAST as u32 + 1, |at, store| {
            store.status(TableId::Countries.index(), Status::Complete, true, Some(at as i32), true).unwrap();
        });
        let entry = open(units, hourly_steps()).unwrap();
        let layer = BuildingsFed::with_policy(empty_buildings(), policy);
        let mut side = MapSide::with_orders_policy(entry, vec![
            Box::new(Gated { orders: false, open: Arc::new(AtomicBool::new(true)), next: None, published: None, viewed: false }),
            Box::new(layer),
        ], View::default(), policy).unwrap();
        side.set_branch(BRANCH);
        let mut viewer = viewer(side, 2);
        viewer.dashboard_map = dashboard;
        let generation = Some(9);
        let texture = Some(eframe::egui::TextureId::User(7));
        viewer.scene_target.texture = texture;
        viewer.scene_target.bound = Some(9);
        if !dashboard {
            map(&mut viewer).anchor(2, true, 1.0, true);
            shown(map(&mut viewer), 2);
            viewer.remember_map_request();
        }
        assert!(viewer.overlay_frame.is_none());
        assert_eq!(viewer.kept_map_texture(generation), texture);
        let changed = if dashboard { texture } else { None };
        let country = viewer.perspective.country.clone();
        viewer.perspective.country = viewer_foundation::perspective::Country::Tag("FRA".into());
        assert_eq!(viewer.kept_map_texture(generation), changed, "the replacement overlay belongs to another viewing country");
        viewer.perspective.country = country;
        assert_eq!(viewer.kept_map_texture(generation), texture);
        map(&mut viewer).anchor(4, true, 1.0, true);
        assert_eq!(viewer.kept_map_texture(generation), changed, "the new seek waits for its own pixels");
        if !dashboard {
            viewer.remember_map_request();
            assert_eq!(viewer.kept_map_texture(generation), None, "the old draw still belongs to the old seek");
            shown(map(&mut viewer), 4);
            viewer.remember_map_request();
        }
        assert_eq!(viewer.kept_map_texture(generation), texture);
        viewer.playhead = Some(Playhead { branch: BRANCH + 1, ..at(4) });
        assert_eq!(viewer.kept_map_texture(generation), changed, "the clock has left the texture's branch");
        viewer.follow_branch();
        assert_eq!(viewer.kept_map_texture(generation), changed, "the retained target can still contain the prior branch");
    }
}

#[test]
fn a_waiting_overlay_holds_the_shown_map_across_a_seek_instead_of_flashing_blank() {
    use crate::playhead_host::OrdersPolicy;
    use viewer_runtime::map_frame::Picture;

    let units = record("held map across seek", LAST as u32 + 1, |at, store| {
        store.status(TableId::Countries.index(), Status::Complete, true, Some(at as i32), true).unwrap();
    });
    let entry = open(units, hourly_steps()).unwrap();
    let mut side = MapSide::with_orders_policy(entry, vec![
        Box::new(Gated { orders: false, open: Arc::new(AtomicBool::new(true)), next: None, published: None, viewed: false }),
    ], View::default(), OrdersPolicy::MayLag).unwrap();
    side.set_branch(BRANCH);
    let mut viewer = viewer(side, 2);
    let generation = Some(9);
    let texture = eframe::egui::TextureId::User(7);
    viewer.scene_target.texture = Some(texture);
    viewer.scene_target.bound = Some(9);
    map(&mut viewer).anchor(2, true, 1.0, true);
    shown(map(&mut viewer), 2);
    viewer.remember_map_request();

    viewer.shown_whole = false;
    map(&mut viewer).anchor(4, true, 1.0, true);
    viewer.scene_target.request = None;
    assert_eq!(viewer.waiting_overlay_picture(generation), None);

    viewer.shown_whole = true;
    assert_eq!(viewer.kept_map_texture(generation), None);
    assert_eq!(viewer.waiting_overlay_picture(generation), Some(Picture::Held(texture)));

    viewer.playhead = Some(Playhead { branch: BRANCH + 1, ..at(4) });
    viewer.follow_branch();
    assert_eq!(viewer.waiting_overlay_picture(generation), None);
}

fn empty_buildings() -> viewer_layers_infrastructure::buildings::Buildings {
    use viewer_buildings::map_buildings::{CityTerrain, Defines, MapBuildingAssets};
    use viewer_layers_infrastructure::buildings::{Buildings, Catalogue};

    struct EmptyMap(MapBuildingAssets);

    impl Catalogue for EmptyMap {
        fn assets(&self) -> &MapBuildingAssets { &self.0 }
        fn city(&self) -> CityTerrain<'_> { CityTerrain { width: 0, height: 0, spawn_city: viewer_gpu::province_map::BitMask::empty_ref() } }
        fn sprawl_cutoff(&self) -> f32 { 200.0 }
    }

    let defines = Defines { shrink_distance: 180.0, destroyed: 6_000_000, recovered: 8_000_000, damaged: 80_000, max_levels: 10, popup_speed: 5.0 };
    let assets = MapBuildingAssets::stub(&Default::default(), defines, vec![], vec![], vec![], None);
    Buildings::new(Arc::new(EmptyMap(assets)))
}

#[test]
fn a_paused_zoom_after_first_presentation_waits_for_buildings_when_the_window_is_missed() {
    use crate::playhead_host::{Head, OrdersPolicy};
    use viewer_gpu::camera::{MapDefines, MapSize, Placement};
    use viewer_layer_core::test_support::host_recording::Sum;
    use viewer_layers_infrastructure::buildings::BuildingsFed;

    let units = record("paused zoom with the first side window held", LAST as u32 + 1, |at, store| {
        store.status(TableId::ALL[0].index(), Status::Complete, true, Some(at as i32), true).unwrap();
    });
    let (gated, release, held) = Sum::held_settle(&Arc::new(Mutex::new(0)));
    let armed = Arc::new(AtomicBool::new(false));
    let mut gated = gated;
    gated.settle_armed = Some(Arc::clone(&armed));
    let camera_at = |height| Placement::map([0.0, 0.0], height).on(MapSize::TEST, MapDefines::test());
    let mut viewer_camera = super::View { camera: camera_at(600.0), viewport: [256, 144], ui_scale: 1.0 };
    let view = View { camera: Some(viewer_camera.camera.placement()), camera_height: 600.0, ..View::default() };
    let entry = open(units, hourly_steps()).unwrap();
    let mut side = MapSide::with_orders_policy(entry, vec![
        Box::new(gated),
        Box::new(BuildingsFed::for_first_picture(empty_buildings(), OrdersPolicy::MayLag)),
    ], view, OrdersPolicy::MayLag).unwrap();
    side.set_branch(BRANCH);
    let mut viewer = viewer(side, 4);
    viewer.last_view = Some(viewer_camera);
    map(&mut viewer).anchor(4, false, 0.0, true);
    shown(map(&mut viewer), 4);
    whole_at(&mut viewer, 4);
    drawn(&mut viewer);
    let mut playback = viewer_playback::playback::Playback::reading(viewer_playback::on_reader::fixture()).unwrap();
    assert!(viewer.finish_first_picture(&mut playback, false, true));
    assert!(viewer.presentation_ready(at(4), false));

    viewer_camera.camera = camera_at(100.0);
    viewer.last_view = Some(viewer_camera);
    viewer.begin_map_frame();
    let zoomed = viewer.layer_view();
    let side = map(&mut viewer);
    assert!(!side.same_buildings_request(side.view(), &zoomed));
    armed.store(true, Ordering::Release);
    map(&mut viewer).ask(zoomed, Head::Still(4), None, None);
    held.recv().unwrap();
    let missed = map(&mut viewer).window().is_none();
    let reports_whole = viewer.presentation_ready(at(4), false);
    let owes_buildings = viewer.buildings_owed();
    release.send(()).unwrap();
    assert!(missed);
    assert!(!reports_whole && owes_buildings, "the old picture cannot answer a zoom that reveals Buildings");
}

#[test]
fn saved_frames_with_raid_icons_hidden_finish_without_waiting_for_the_pending_placeholder() {
    let pending = viewer_raids::map::raids::RaidReport { pending: true, ..Default::default() };
    assert!(super::saved_raid_waiting(&pending, false).is_none());
    assert_eq!(super::saved_raid_waiting(&pending, true).as_deref(), Some("its raid icons were still being built"));
}

fn viewer(side: MapSide, hour: Hour) -> Viewer {
    let mut viewer = Viewer::create(Config::default(), Options::default(), None, Arc::new(Mutex::new(None)), None);
    viewer.playhead = Some(at(hour));
    viewer.playhead_opened = true;
    let mut side = viewer_playback::side::SideThread::new(side, Arc::new(|| {})).unwrap();
    side.driven(|_| ());
    viewer.playhead_map = Some(side);
    viewer
}

fn at(hour: Hour) -> Playhead {
    Playhead { branch: BRANCH, hour, fraction: 0.0 }
}

fn whole_at(viewer: &mut Viewer, hour: Hour) {
    viewer.overlay_hour = Some(hour);
    let mut view = viewer_playback::map_views::CounterView::default();
    view.set_mode(&viewer.map_mode);
    viewer.overlay_view = Some(view);
}

fn drawn(viewer: &mut Viewer) {
    viewer.rendered = viewer.layers_on_screen().map(|(branch, hour)| Playhead { branch, hour, fraction: 0.0 });
}

#[derive(Clone, Copy, Debug)]
enum Do {
    Sample(playback_clock::Sample),
    Settle(Hour),
    Ahead(Hour),
    Make,
    Place,
    Spinner,
    Installed,
    Rebuilt,
}

struct Row {
    act: Do,
    seen: Option<(Option<(f64, bool)>, Option<&'static str>, Option<(Hour, bool)>)>,
}

fn sample(position: f64, playing: bool, hours_per_second: f64, generation: u64) -> Do {
    Do::Sample(playback_clock::Sample { branch: BRANCH, position, playing, hours_per_second, generation })
}

fn elsewhere(branch: BranchId, act: Do) -> Do {
    match act {
        Do::Sample(sample) => Do::Sample(playback_clock::Sample { branch, ..sample }),
        other => other,
    }
}

fn go(act: Do) -> Row {
    Row { act, seen: None }
}

fn see(act: Do, head: Option<(f64, bool)>, refused: Option<&'static str>, shown: Option<(Hour, bool)>) -> Row {
    Row { act, seen: Some((head, refused, shown)) }
}

const FRAMES: usize = 10_000;

fn by_its_clock(side: &mut viewer_playback::side::SideThread, wanted: Hour) {
    use viewer_layer_core::test_support::recorded::reads_landed;
    let now = super::tests::origin();
    side.with_side_mut(|side| {
        for _ in 0..FRAMES {
            let hour = side.entry().playhead().head(now);
            reads_landed(side);
            let before = side.entry().playhead().step_state();
            let frame = if side.composing() { side.frame_waiting(hour) } else { side.frame_synced(hour) }.unwrap();
            let epoch = side.entry().playhead().epoch();
            if hour == wanted && !side.composing() && side.on_screen().is_some_and(|on| on.drawn == Some(wanted) && on.epoch == epoch) {
                return;
            }
            if side.composing() || frame.steps > 0 || frame.swapped.is_some() || frame.superseded || frame.exact {
                continue;
            }
            let more = side.wait_step_after(before, hour).unwrap();
            assert!(more, "the reader's clock stands at hour {hour} without showing hour {wanted}");
        }
        panic!("the reader did not show hour {wanted} by its own clock in {FRAMES} frames");
    });
    side.driven(|_| ());
}

fn shows(side: &mut viewer_playback::side::SideThread, hour: Hour, what: &str) {
    use viewer_layer_core::test_support::recorded::reads_landed;
    side.with_side_mut(|side| {
        for _ in 0..FRAMES {
            reads_landed(side);
            let before = side.entry().playhead().step_state();
            let frame = if side.composing() { side.frame_waiting(hour) } else { side.frame_synced(hour) }.unwrap();
            if !side.composing() && side.last_frame().drawn == Some(hour) {
                return;
            }
            if side.composing() || frame.steps > 0 || frame.swapped.is_some() || frame.superseded || frame.exact {
                continue;
            }
            assert!(side.wait_step_after(before, hour).unwrap(), "{what}: the reader has no step left and does not show hour {hour}");
        }
        panic!("{what}: hour {hour} was not shown in {FRAMES} frames");
    });
    side.driven(|_| ());
}

fn act(viewer: &mut Viewer, act: Do) -> Result<(), String> {
    match act {
        Do::Sample(sample) => viewer.follow_sample(sample),
        Do::Settle(hour) => by_its_clock(map(viewer), hour),
        Do::Ahead(hour) => frames_at(map(viewer), hour, |side| !side.composing() && side.last_frame().drawn == Some(hour)),
        Do::Make => viewer.stamp_picture(),
        Do::Place => {
            viewer.placed = None;
            viewer.place_picture();
        }
        Do::Spinner => viewer.placed = None,
        Do::Installed => {
            viewer.extents.insert(BRANCH, Some(playback_clock::Extent { first: 0, last: LAST }));
            viewer.installed();
        }
        Do::Rebuilt => {
            let sought = viewer.hosted.as_ref().and_then(|hosted| hosted.generations.last()).map(|&(epoch, _)| epoch);
            let now = map(viewer).entry().playhead().epoch();
            if sought.is_none_or(|sought| now <= sought) {
                return Err(format!("no exact rebuild after the seek: epoch {now}, sought {sought:?}"));
            }
        }
    }
    Ok(())
}

fn hosted(name: &str) -> Viewer {
    let (side, _) = side(name);
    let mut viewer = viewer(side, 2);
    viewer.private_playhead = true;
    viewer.extents.insert(BRANCH, Some(playback_clock::Extent { first: 0, last: LAST }));
    viewer.extents.insert(4, None);
    viewer
}

#[test]
fn an_embedded_map_keeps_one_clock_for_its_head_its_reader_and_its_picture() {
    const SLOW: f64 = 0.001;
    let cases: Vec<(&str, Vec<Row>)> = vec![
        ("B. a resume plays from the paused hour", vec![
            go(sample(2.0, false, 1.0, 1)), go(Do::Settle(2)), go(Do::Make),
            see(Do::Place, Some((2.0, false)), None, Some((2, false))),
            see(sample(2.0, true, SLOW, 1), Some((2.0, true)), None, Some((2, false))),
        ]),
        ("C. a refusal stops the head, and the clock it had is followed again", vec![
            see(sample(2.0, true, 1.0, 1), Some((2.0, true)), None, None),
            see(elsewhere(4, sample(3.0, true, 1.0, 1)), Some((2.0, false)), Some("Branch 4 is not in this recording"), None),
            see(sample(3.0, true, 1.0, 1), Some((3.0, true)), None, None),
        ]),
        ("D. a seek to the hour already shown ends when its own picture is placed", vec![
            go(sample(2.0, false, 1.0, 1)), go(Do::Settle(2)), go(Do::Make),
            see(Do::Place, Some((2.0, false)), None, Some((2, false))),
            go(sample(2.0, false, 1.0, 2)), go(Do::Make),
            see(Do::Place, Some((2.0, false)), None, Some((2, true))),
            go(Do::Settle(2)), go(Do::Make),
            see(Do::Place, Some((2.0, false)), None, Some((2, false))),
        ]),
        ("E. of two seeks outstanding only the latest one's picture is fresh", vec![
            go(sample(2.0, false, 1.0, 1)), go(Do::Settle(2)), go(Do::Make), go(Do::Place),
            go(sample(5.0, false, 1.0, 2)),
            go(sample(8.0, false, 1.0, 3)), go(Do::Make),
            see(Do::Place, Some((8.0, false)), None, Some((2, true))),
            go(Do::Settle(8)), go(Do::Make),
            see(Do::Place, Some((8.0, false)), None, Some((8, false))),
        ]),
        ("H. the first sample ever is where the map starts", vec![
            see(sample(3.0, true, SLOW, 1), Some((3.0, true)), None, None),
            go(Do::Settle(3)), go(Do::Make),
            see(Do::Place, Some((3.0, true)), None, Some((3, false))),
        ]),
        ("I. while refused, a sample of a new generation is followed", vec![
            go(sample(4.0, false, 1.0, 1)), go(Do::Settle(4)), go(Do::Make), go(Do::Place),
            see(sample(20.0, false, 1.0, 1), Some((4.0, false)), Some("Position 20 is outside branch 1 (0..11)"), Some((4, false))),
            see(sample(9.0, false, 1.0, 2), Some((9.0, false)), None, Some((4, true))),
            go(Do::Settle(9)), go(Do::Make),
            see(Do::Place, Some((9.0, false)), None, Some((9, false))),
        ]),
        ("J. a clock played to the end of its branch has its last hour composed", vec![
            go(sample(10.0, true, 2.0, 1)),
            see(sample(11.0, false, 2.0, 1), Some((11.0, false)), None, None),
            go(Do::Settle(11)), go(Do::Make),
            see(Do::Place, Some((11.0, false)), None, Some((11, false))),
        ]),
        ("a refusal during an outstanding seek leaves no old hour behind", vec![
            go(sample(2.0, true, 1.0, 1)),
            go(sample(5.0, true, 1.0, 1)), go(Do::Make),
            see(elsewhere(4, sample(5.0, true, 1.0, 1)), Some((5.0, false)), Some("Branch 4 is not in this recording"), None),
            go(sample(5.0, true, SLOW, 1)), go(Do::Settle(5)), go(Do::Make),
            see(Do::Place, Some((5.0, true)), None, Some((5, false))),
        ]),
        ("a pause at a fraction after an exact rebuild shows its hour", vec![
            go(sample(4.5, true, SLOW, 1)), go(Do::Ahead(5)),
            go(sample(4.75, false, SLOW, 1)), go(Do::Settle(4)), go(Do::Rebuilt), go(Do::Make),
            see(Do::Place, Some((4.75, false)), None, Some((4, false))),
        ]),
        ("two seeks to hour 8: the first one's picture is stale under the second", vec![
            go(sample(8.0, false, 1.0, 1)), go(Do::Settle(8)),
            go(sample(8.0, false, 1.0, 2)), go(Do::Make),
            see(Do::Place, Some((8.0, false)), None, Some((8, true))),
            go(Do::Settle(8)), go(Do::Make),
            see(Do::Place, Some((8.0, false)), None, Some((8, false))),
        ]),
        ("a retained picture keeps its stamp and a spinner frame has none", vec![
            go(sample(4.0, false, 1.0, 1)), go(Do::Settle(4)), go(Do::Make),
            see(Do::Place, Some((4.0, false)), None, Some((4, false))),
            see(Do::Place, Some((4.0, false)), None, Some((4, false))),
            see(Do::Spinner, Some((4.0, false)), None, None),
        ]),
        ("the frame a recording finishes loading on takes that frame's sample", vec![
            see(Do::Spinner, Some((2.0, false)), None, None),
            see(Do::Installed, Some((7.25, false)), None, None),
        ]),
        ("samples the map cannot follow are refused by name", vec![
            see(sample(3.0, false, 1.0, 1), Some((3.0, false)), None, None),
            see(sample(f64::NAN, false, 1.0, 1), Some((3.0, false)), Some("Position NaN is not a finite hour"), None),
            see(sample(3.0, true, 0.0, 1), Some((3.0, false)), Some("Speed 0 hours a second cannot be followed"), None),
            see(sample(3.0, false, f64::INFINITY, 1), Some((3.0, false)), Some("Speed inf hours a second cannot be followed"), None),
            see(sample(11.5, false, 1.0, 1), Some((3.0, false)), Some("Position 11.5 is outside branch 1 (0..11)"), None),
            see(sample(11.0, true, 1.0, 1), Some((3.0, false)), Some("Position 11 is the end of branch 1 (0..11) and cannot play"), None),
        ]),
    ];
    let mut wrong = Vec::new();
    for (name, rows) in cases {
        let mut viewer = hosted(name);
        if name.starts_with("the frame a recording finishes loading") {
            viewer.extents.clear();
            viewer.follow_sample(playback_clock::Sample { branch: BRANCH, position: 7.25, playing: false, hours_per_second: 1.0, generation: 1 });
        }
        for (at, row) in rows.into_iter().enumerate() {
            if let Err(why) = act(&mut viewer, row.act) {
                wrong.push(format!("{name}, row {at}: {why}"));
            }
            let Some((head, refused, shown)) = row.seen else { continue };
            let seen = (
                viewer.head().map(|head| (f64::from(head.hour) + head.fraction, viewer.playing())),
                viewer.clock_refused().map(str::to_owned),
                viewer.shown().map(|(branch, hour, stale)| {
                    assert_eq!(branch, BRANCH);
                    (hour, stale)
                }),
            );
            let wanted = (head, refused.map(str::to_owned), shown);
            if seen != wanted {
                wrong.push(format!("{name}, row {at} {:?}: (head, refused, shown) {seen:?}, wanted {wanted:?}", row.act));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn two_maps_given_the_same_samples_are_at_the_same_head_on_every_frame() {
    let (mut one, mut two) = (hosted("one clock, first map"), hosted("one clock, second map"));
    let mut clock = playback_clock::Clock::new(2.0).unwrap();
    clock.open(BRANCH, playback_clock::Extent { first: 0, last: LAST }, 1.0).unwrap();
    let steps: [&dyn Fn(&mut playback_clock::Clock); 9] = [
        &|clock| clock.play(),
        &|clock| clock.advance(0.75),
        &|clock| clock.advance(0.5),
        &|clock| clock.pause(),
        &|clock| clock.advance(3.0),
        &|clock| clock.set_speed(0.5).unwrap(),
        &|clock| clock.play(),
        &|clock| clock.advance(1.5),
        &|clock| clock.advance(60.0),
    ];
    for (at, step) in steps.iter().enumerate() {
        step(&mut clock);
        let sample = clock.sample().expect("an open clock");
        one.follow_sample(sample);
        two.follow_sample(sample);
        let head = |viewer: &Viewer| viewer.head().map(|head| (head.branch, f64::from(head.hour) + head.fraction, viewer.playing(), viewer.speed));
        let wanted = Some((sample.branch, sample.position, sample.playing, sample.hours_per_second));
        assert_eq!((head(&one), head(&two)), (wanted, wanted), "step {at}");
    }
    assert_eq!(clock.sample().map(|sample| (sample.position, sample.playing)), Some((11.0, false)));
}

#[test]
fn a_paused_campaign_picture_waits_when_orders_finish_first() {
    let units = record("orders finish before the paused picture", LAST as u32 + 1, |at, store| {
        store.status(TableId::Countries.index(), Status::Complete, true, Some(at as i32), true).unwrap();
    });
    let entry = open(units, hourly_steps()).unwrap();
    let gate = Arc::new(AtomicBool::new(true));
    let layers: Vec<Box<dyn Layer>> = vec![
        Box::new(Gated { orders: false, open: Arc::clone(&gate), next: None, published: None, viewed: false }),
        Box::new(Gated { orders: true, open: Arc::new(AtomicBool::new(true)), next: None, published: None, viewed: false }),
    ];
    let mut side = MapSide::with_orders_policy(entry, layers, View::default(), crate::playhead_host::OrdersPolicy::MayLag).unwrap();
    side.set_branch(BRANCH);
    let mut viewer = viewer(side, 2);
    map(&mut viewer).anchor(2, false, 0.0, true);
    shown(map(&mut viewer), 2);
    gate.store(false, Ordering::Release);
    viewer.anchor_playback(at(3), false, 0.0, false, Duration::ZERO, viewer.last_step, LAST);
    frames_at(map(&mut viewer), 3, |side| side.on_screen().is_some_and(|on| !on.composing && on.lagging_layers_at == Some(3)));
    assert_eq!(viewer.layers_on_screen(), Some((BRANCH, 2)));
    assert!(viewer.picture_ready(), "the previous picture is still on hand");
    assert!(viewer.orders_owed(), "the paused draw cannot use hour 3's Orders with hour 2's map");
    gate.store(true, Ordering::Release);
    shown(map(&mut viewer), 3);
    assert!(!viewer.orders_owed(), "both the map and Orders now show the paused hour");
}

#[test]
fn a_dashboard_export_rejects_the_previous_viewing_countrys_plan() {
    use std::{sync::mpsc, time::Duration};
    use viewer_foundation::perspective::{Choice, Country, Vision};
    use viewer_layers_forces::orders::{Orders, Plans};

    struct PlansByCountry(Mutex<mpsc::Receiver<()>>);

    impl Plans for PlansByCountry {
        fn build(&self, _frame: &replay_frame::frame::DecodedFrame, ours: u32, _show_allied: bool) -> io::Result<viewer_gpu::ribbon_content::OrderField> {
            if ours == 4 {
                let _ = self.0.lock().unwrap().recv();
            }
            Ok(Default::default())
        }
    }

    fn orders(side: &MapSide) -> &Orders {
        viewer_layer_core::layers::drawn_layer::<Orders>(side, "orders").unwrap()
    }

    let units = record("dashboard export after a viewpoint change", LAST as u32 + 1, |at, store| {
        for table in viewer_counter_products::map::orders::memo_tables(false) {
            store.status(table.index(), Status::Complete, true, Some(at as i32), true).unwrap();
        }
    });
    let entry = open(units, hourly_steps()).unwrap();
    entry.set_capture(replay_data::scope::CaptureMode::Full);
    let (release_four, wait) = mpsc::channel();
    let layer = Orders::new(Arc::new(PlansByCountry(Mutex::new(wait))));
    layer.set_vision(Choice::default(), Arc::new(Vision::sharing(3, [])));
    let mut side = MapSide::with_products(Arc::clone(&entry), vec![Box::new(layer)], View::default()).unwrap();
    let release = release_four;
    entry.anchor(2, false, 0.0, true);
    side.catch_up(2).unwrap();
    super::settle_plan(&mut side, 2, Duration::ZERO).unwrap();

    let viewing = Choice { country: Country::Tag("other".into()), ..Choice::default() };
    orders(&side).set_vision(viewing.clone(), Arc::new(Vision::sharing(4, [])));
    side.frame_synced(2).unwrap();
    let (perspective, held) = (orders(&side).perspective().cloned(), orders(&side).made_for());
    let result = super::settle_plan(&mut side, 2, Duration::ZERO);
    drop(release);
    assert_eq!(perspective, Some(viewing));
    assert_eq!(held, None, "the stored plan belongs to the previous viewing country");
    assert!(result.is_err(), "the previous viewing country's plan cannot finish an export");
}

#[test]
fn the_map_target_keeps_its_readiness_policy_without_an_orders_product() {
    use crate::playhead_host::Head;

    for dashboard in [true, false] {
        let (side, _) = if dashboard {
            side("dashboard readiness without orders")
        } else {
            campaign_side("campaign readiness without orders")
        };
        let mut viewer = viewer(side, 2);
        viewer.dashboard_map = dashboard;
        let mut playback = viewer_playback::playback::Playback::reading(viewer_playback::on_reader::fixture()).unwrap();
        map(&mut viewer).anchor(2, false, 0.0, true);
        shown(map(&mut viewer), 2);
        whole_at(&mut viewer, 2);
        drawn(&mut viewer);
        assert!(!map(&mut viewer).names().contains(&"orders"));

        map(&mut viewer).ask(View { camera_height: 4.0, sound: false, ..View::default() }, Head::Clock, None, None);
        assert!(viewer.load_complete(false, true));
        let mut view = View::default();
        view.perspective.country = viewer_foundation::perspective::Country::Tag("FRA".into());
        map(&mut viewer).ask(view.clone(), Head::Clock, None, None);
        assert_eq!(viewer.load_complete(false, true), dashboard);
        viewer.complete_first_picture(&mut playback);
        assert_eq!(viewer.shown_whole, dashboard);
        if !dashboard {
            map(&mut viewer).with_side_mut(|side| side.set_view(view).unwrap());
            shown(map(&mut viewer), 2);
            viewer.complete_first_picture(&mut playback);
            assert!(viewer.shown_whole);
        }
    }
}

#[test]
fn a_branch_change_lets_the_reader_go_and_opens_one_on_the_clocks_branch() {
    let (side, _gate) = side("spine branch");
    let entry = Arc::downgrade(side.entry());
    let mut viewer = viewer(side, 2);
    map(&mut viewer).anchor(2, false, 0.0, true);
    shown(map(&mut viewer), 2);
    viewer.head_rows.end_frame(viewer.playhead_map.as_ref().map(|side| side.views()));
    let other = Playhead { branch: BRANCH + 1, hour: 5, fraction: 0.0 };
    viewer.anchor_playback(other, false, 0.0, true, Duration::ZERO, super::tests::origin(), LAST);
    assert!(viewer.playhead_map.is_none(), "the reader of branch {BRANCH} is let go");
    assert!(entry.upgrade().is_none(), "the map's click reader releases the closed playhead");
    assert!(!viewer.playhead_opened, "the next frame opens a reader at the clock");
    assert_eq!(viewer.playhead.map(|clock| (clock.branch, clock.hour)), Some((BRANCH + 1, 5)));
}

#[test]
fn a_reader_not_made_over_the_maps_content_is_let_go_and_opens_again_over_it() {
    let (side, _gate) = side("spine content");
    let mut viewer = viewer(side, 2);
    map(&mut viewer).anchor(2, false, 0.0, true);
    shown(map(&mut viewer), 2);
    viewer.follow_content(std::ptr::NonNull::dangling().as_ptr());
    assert!(viewer.playhead_map.is_none(), "the reader made over other content is let go");
    assert!(!viewer.playhead_opened, "the next frame opens a reader over the map's content");
}

#[test]
fn a_map_whose_overlay_is_not_laid_out_is_not_ready() {
    let (side, _gate) = side("spine overlay");
    let mut viewer = viewer(side, 2);
    map(&mut viewer).anchor(2, false, 0.0, true);
    shown(map(&mut viewer), 2);
    drawn(&mut viewer);
    assert!(!viewer.presentation_ready(at(2), false), "the layers show hour 2, the overlay nothing");
    whole_at(&mut viewer, 2);
    assert!(viewer.presentation_ready(at(2), false), "every part shows hour 2");
    viewer.overlay_missed = vec![TableId::Countries];
    assert!(!viewer.presentation_ready(at(2), false), "a read the overlay missed is still learned");
}

#[test]
fn the_load_ends_only_once_the_picture_asked_for_is_whole() {
    let (side, gate) = side("spine load complete");
    let mut viewer = viewer(side, 2);
    map(&mut viewer).anchor(2, false, 0.0, true);
    shown(map(&mut viewer), 2);
    gate.store(false, Ordering::Release);
    viewer.anchor_playback(at(8), false, 0.0, true, Duration::ZERO, super::tests::origin(), LAST);
    frames_at(map(&mut viewer), 8, |side| !side.composing() && side.applied() == Some(8));
    drawn(&mut viewer);
    whole_at(&mut viewer, 8);
    assert!(!viewer.load_complete(false, true), "the held layer still shows hour 2");
    gate.store(true, Ordering::Release);
    shown(map(&mut viewer), 8);
    drawn(&mut viewer);
    assert!(viewer.load_complete(false, true), "every part shows hour 8");
    map(&mut viewer).ask(View { camera_height: 4.0, ..View::default() }, crate::playhead_host::Head::Clock, None, None);
    assert!(viewer.load_complete(false, true), "a camera-only ask does not invalidate the drawn picture");
    assert!(!viewer.load_complete(true, true) && !viewer.load_complete(false, false), "art decoding, or an overlay laid out before it, holds the load");
    viewer.playing = true;
    viewer.shown_whole = false;
    assert!(
        !viewer.load_complete(true, true) && !viewer.load_complete(false, false),
        "even while playing, pending visible art or a stale overlay holds the initial load cover"
    );
    assert!(
        viewer.load_complete(false, true),
        "once visible art settles and the overlay is fresh, playing initial load completes"
    );
    map(&mut viewer).anchor(8, true, 1440.0, false);
    assert_eq!(
        viewer.wanted_head(true),
        crate::playhead_host::Head::Sample(8, true),
        "cold playing startup holds the side at the initial hour until the first whole picture settles"
    );
    viewer.playhead = Some(at(12));
    assert_eq!(
        viewer.wanted_head(true),
        crate::playhead_host::Head::Sample(8, true),
        "advancing playhead while loading does not supersede the first whole picture"
    );
    map(&mut viewer).anchor(12, true, 1.0, false);
    assert_eq!(
        viewer.wanted_head(true),
        crate::playhead_host::Head::Sample(12, true),
        "slowing playback bumps the reader epoch and re-latches the startup hold"
    );
    viewer.shown_whole = true;
    assert_eq!(
        viewer.wanted_head(true),
        crate::playhead_host::Head::Clock,
        "after the first whole picture is shown, live playback resumes immediately"
    );
    viewer.playing = false;
}

fn day_night_reset(viewer: &mut Viewer, hour: Hour) -> bool {
    let marker = DayNight { hour_fraction: 0.77, ..DayNight::at_hour(hour) };
    viewer.day_night.update(hour, marker, 0.0, 1.0).hour_fraction == marker.hour_fraction
}

fn running(viewer: &mut Viewer, hour: Hour) {
    viewer.day_night = Default::default();
    viewer.day_night.update(hour, DayNight::at_hour(hour), 0.0, 1.0);
    viewer.audio_reset = false;
}

#[test]
fn the_windows_histories_follow_todays_continuity_over_the_hosts_pictures() {
    let (side, _gate) = side("spine continuity");
    let mut viewer = viewer(side, 2);
    let gaps = [Gap { branch: BRANCH, first_hour: 5, last_hour: 6, reason: "recorder paused".into() }];
    map(&mut viewer).anchor(2, false, 0.0, true);
    shown(map(&mut viewer), 2);
    viewer.presented.reopened = true;
    assert_eq!(viewer.follow_continuity(&gaps), Some((Continuity::Reset, UnitRestart::All)), "a reopened reader's first picture");
    assert!(viewer.audio_reset);
    assert_eq!(viewer.follow_continuity(&gaps), None, "the same picture presents nothing new");
    running(&mut viewer, 2);
    let now = super::tests::origin();
    viewer.anchor_playback(at(4), false, 0.0, false, Duration::ZERO, now, LAST);
    shown(map(&mut viewer), 4);
    assert_eq!(viewer.follow_continuity(&gaps), Some((Continuity::Continue, UnitRestart::Keep)), "forward on the branch");
    assert!(!viewer.audio_reset);
    assert!(!day_night_reset(&mut viewer, 4));
    running(&mut viewer, 4);
    viewer.anchor_playback(at(3), false, 0.0, true, Duration::ZERO, now, LAST);
    shown(map(&mut viewer), 3);
    assert_eq!(viewer.follow_continuity(&gaps), Some((Continuity::Reset, UnitRestart::All)), "the picture composed for the window's seek");
    assert!(viewer.audio_reset);
    running(&mut viewer, 3);
    assert_eq!(viewer.present_continuity((BRANCH, 4, None), false, &gaps), Some((Continuity::Continue, UnitRestart::Keep)));
    assert!(!viewer.audio_reset);
    assert!(!day_night_reset(&mut viewer, 4));
    running(&mut viewer, 4);
    assert_eq!(viewer.present_continuity((BRANCH, 3, None), false, &gaps), Some((Continuity::Reset, UnitRestart::All)), "a step back");
    assert!(viewer.audio_reset);
    running(&mut viewer, 3);
    assert_eq!(viewer.present_continuity((BRANCH, 3, Some("7".into())), false, &gaps), Some((Continuity::Reset, UnitRestart::ViewingCountry)), "another viewing country");
    assert!(viewer.audio_reset);
    assert!(day_night_reset(&mut viewer, 3));
    running(&mut viewer, 3);
    assert_eq!(viewer.present_continuity((BRANCH, 4, Some("7".into())), false, &gaps), Some((Continuity::Continue, UnitRestart::Keep)));
    running(&mut viewer, 4);
    assert_eq!(viewer.present_continuity((BRANCH, 8, Some("7".into())), false, &gaps), Some((Continuity::Reset, UnitRestart::Keep)), "a recorded gap crossed");
    assert!(viewer.audio_reset);
    assert!(day_night_reset(&mut viewer, 8));
    running(&mut viewer, 8);
    assert_eq!(viewer.present_continuity((BRANCH + 1, 8, Some("7".into())), false, &gaps), Some((Continuity::Reset, UnitRestart::All)), "another branch");
    assert!(viewer.audio_reset);
    assert!(day_night_reset(&mut viewer, 8));
}

#[test]
fn the_mode_on_screen_stays_the_previous_one_until_the_picture_for_the_new_one_is_settled() {
    let (side, gate) = side("spine mode");
    let mut viewer = viewer(side, 2);
    map(&mut viewer).anchor(2, false, 0.0, true);
    shown(map(&mut viewer), 2);
    assert_eq!(*viewer.shown_mode(), MapMode::default());
    let diplomacy = MapMode::Stock(Stock::Diplomacy);
    viewer.map_mode = diplomacy.clone();
    gate.store(false, Ordering::Release);
    let at = View { map_mode: diplomacy.clone(), ..View::default() };
    map(&mut viewer).with_side_mut(|side| {
        side.set_view(at).unwrap();
        side.frame(2).unwrap();
        side.frame(2).unwrap();
    });
    map(&mut viewer).driven(|_| ());
    assert_eq!(*viewer.shown_mode(), MapMode::default(), "the layer has not settled the new mode");
    gate.store(true, Ordering::Release);
    frames_at(map(&mut viewer), 2, |side| side.mode_on_screen() == Some(&diplomacy));
    assert_eq!(*viewer.shown_mode(), diplomacy);
}

#[test]
fn overlay_continuity_matches_destination_across_lagging_layers_and_rejects_stale_overlays() {
    let gaps = [Gap { branch: BRANCH, first_hour: 5, last_hour: 6, reason: "recorder paused".into() }];
    assert!(
        !super::overlay_matches_continuity((0, BRANCH, 8, 7), (BRANCH, 4, Some("7")), Some(0), &gaps),
        "destination overlay arriving while layers lag before the gap stays stale on Frame 1"
    );
    assert!(
        super::overlay_matches_continuity((0, BRANCH, 8, 7), (BRANCH, 8, Some("7")), Some(0), &gaps),
        "destination overlay matches once layers catch up across the gap on Frame 2"
    );
    assert!(
        !super::overlay_matches_continuity((0, BRANCH, 4, 7), (BRANCH, 8, Some("7")), Some(0), &gaps),
        "retained pre-gap overlay is not promoted across the gap"
    );
    assert!(
        !super::overlay_matches_continuity((0, BRANCH, 8, 7), (BRANCH, 8, Some("7")), Some(1), &gaps),
        "retained pre-seek overlay is rejected once overlay generation advances"
    );
    assert!(
        super::overlay_matches_continuity((1, BRANCH, 8, 7), (BRANCH, 8, Some("7")), Some(1), &gaps),
        "destination overlay from the current generation matches after seek"
    );
    assert!(
        !super::overlay_matches_continuity((0, BRANCH, 8, 7), (BRANCH, 8, Some("9")), Some(1), &gaps),
        "retained overlay from another viewing country is rejected"
    );
    assert!(
        !super::overlay_matches_continuity((0, BRANCH, 8, 7), (BRANCH + 1, 8, Some("7")), Some(0), &gaps),
        "retained overlay from another branch is rejected"
    );
}


struct HeldCompose {
    armed: Arc<AtomicBool>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
}

impl Layer for HeldCompose {
    fn name(&self) -> &'static str { "held" }
    fn inputs(&mut self, _view: &View, inputs: &mut Inputs<'_>) -> io::Result<()> { inputs.table(TableId::Countries, true) }
    fn compose(&mut self, _mirrors: &Mirrors) -> io::Result<()> {
        if self.armed.load(Ordering::Acquire) {
            let _ = self.release.lock().unwrap().recv();
        }
        Ok(())
    }
    fn apply(&mut self, _step: &Step, _mirrors: &Mirrors) {}
    fn settle(&mut self, _mirrors: &Mirrors, _settling: Settling) -> io::Result<()> { Ok(()) }
    fn carried(&self) -> Carried { Carried::default() }
    fn held(&self) -> usize { 0 }
    fn any(&self) -> &dyn std::any::Any { self }
}

#[test]
fn a_picture_composed_before_a_seek_is_stamped_with_the_generation_it_was_made_for() {
    let units = record("a picture made before a seek", LAST as u32 + 1, |at, store| {
        store.status(TableId::Countries.index(), Status::Complete, true, Some(at as i32), true).unwrap();
    });
    let armed = Arc::new(AtomicBool::new(false));
    let (release, gate) = std::sync::mpsc::channel();
    let layers: Vec<Box<dyn Layer>> = vec![
        Box::new(Gated { orders: false, open: Arc::new(AtomicBool::new(true)), next: None, published: None, viewed: false }),
        Box::new(HeldCompose { armed: Arc::clone(&armed), release: Mutex::new(gate) }),
    ];
    let mut side = MapSide::with_products(open(units, hourly_steps()).unwrap(), layers, View::default()).unwrap();
    side.set_branch(BRANCH);
    let mut viewer = viewer(side, 2);
    viewer.private_playhead = true;
    viewer.extents.insert(BRANCH, Some(playback_clock::Extent { first: 0, last: LAST }));
    for step in [sample(2.0, false, 1.0, 1), Do::Settle(2), Do::Make, Do::Place] {
        act(&mut viewer, step).unwrap();
    }
    assert_eq!(viewer.shown(), Some((BRANCH, 2, false)));
    armed.store(true, Ordering::Release);
    act(&mut viewer, sample(8.0, true, 0.001, 2)).unwrap();
    frames_at(map(&mut viewer), 8, |side| side.composing());
    act(&mut viewer, Do::Make).unwrap();
    act(&mut viewer, Do::Place).unwrap();
    let during = viewer.shown();
    armed.store(false, Ordering::Release);
    release.send(()).unwrap();
    assert_eq!(during, Some((BRANCH, 2, true)), "hour 2 was composed for generation 1, before the seek to 8");
    for step in [Do::Settle(8), Do::Make, Do::Place] {
        act(&mut viewer, step).unwrap();
    }
    assert_eq!(viewer.shown(), Some((BRANCH, 8, false)));
}

#[test]
fn an_opener_for_a_branch_no_longer_followed_lets_the_followed_branch_open() {
    let mut viewer = hosted("an opener for another branch");
    viewer.extents.insert(BRANCH + 1, Some(playback_clock::Extent { first: 0, last: LAST }));
    act(&mut viewer, sample(2.0, false, 1.0, 1)).unwrap();
    drop(viewer.playhead_map.take());
    viewer.playhead_opened = true;
    viewer.playhead_refused = Some("The reader of branch 1 could not open".into());
    act(&mut viewer, elsewhere(BRANCH + 1, sample(3.0, false, 1.0, 2))).unwrap();
    assert_eq!((viewer.playhead_opened, viewer.playhead_refused.clone()), (false, None), "the next frame opens a reader on branch {}", BRANCH + 1);
}

#[test]
fn a_hosted_map_has_no_head_until_it_follows_a_sample() {
    let mut viewer = hosted("refused from the first sample");
    act(&mut viewer, elsewhere(4, sample(3.0, false, 1.0, 1))).unwrap();
    assert_eq!((viewer.head(), viewer.clock_refused()), (None, Some("Branch 4 is not in this recording")));
}

fn composed(viewer: &mut Viewer) -> Hour {
    let at = viewer.wanted_head(true);
    let playhead = map(viewer).entry().playhead();
    let now = super::tests::origin();
    viewer_playback::side::composed_head(at, || playhead.head(now), |asked| playhead.head_from(asked, Duration::from_millis(100))).0
}

fn gated_hosted(name: &str) -> (Viewer, Arc<AtomicBool>) {
    let (side, gate) = side(name);
    let mut viewer = viewer(side, 2);
    viewer.private_playhead = true;
    viewer.extents.insert(BRANCH, Some(playback_clock::Extent { first: 0, last: LAST }));
    (viewer, gate)
}

#[test]
fn two_maps_given_one_sample_place_the_hour_of_that_sample() {
    let (mut one, _) = gated_hosted("one sample, first picture");
    let (mut two, gate) = gated_hosted("one sample, second picture");
    let placed = |viewer: &mut Viewer| {
        act(viewer, Do::Make).unwrap();
        act(viewer, Do::Place).unwrap();
        viewer.shown()
    };
    for (viewer, name) in [(&mut one, "the first map"), (&mut two, "the second map")] {
        act(viewer, sample(3.0, false, 1.0, 1)).unwrap();
        let hour = composed(viewer);
        assert_eq!(hour, 3, "{name} composes the paused sample's hour");
        shows(map(viewer), hour, name);
    }
    assert_eq!((placed(&mut one), placed(&mut two)), (Some((BRANCH, 3, false)), Some((BRANCH, 3, false))), "idle on one sample, one picture");
    gate.store(false, Ordering::Release);
    for viewer in [&mut one, &mut two] {
        act(viewer, sample(6.0, true, 0.001, 1)).unwrap();
    }
    assert_eq!((composed(&mut one), composed(&mut two)), (6, 6), "both compose the playing sample's hour");
    shows(map(&mut one), 6, "the first map");
    map(&mut two).with_side_mut(|side| side.frame_synced(6).map(drop)).unwrap();
    map(&mut two).driven(|_| ());
    assert_eq!((placed(&mut one), placed(&mut two)), (Some((BRANCH, 6, false)), Some((BRANCH, 3, false))), "the map still working names the older hour it placed");
    gate.store(true, Ordering::Release);
    shows(map(&mut two), 6, "the second map, released");
    assert_eq!(placed(&mut two), Some((BRANCH, 6, false)));

    act(&mut one, sample(8.0, true, 1_000.0, 1)).unwrap();
    assert_eq!(composed(&mut one), 8, "a fast clock's map composes the sample's hour, not the reader's read-ahead");
    shows(map(&mut one), 8, "the first map at a fast clock");
    assert_eq!(placed(&mut one), Some((BRANCH, 8, false)));
}
