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
    time::Instant,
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
    let mut playback = viewer_playback::playback::Playback::new(viewer_playback::playback::tests::fixture()).unwrap();
    assert!(!viewer.finish_first_picture(&mut playback, false, true), "the first bounded picture needs its Buildings installation");
    assert!(!viewer.shown_whole);
    assert_eq!(viewer.hold_seek_head(Head::Clock), Head::Clock);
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
    let mut playback = viewer_playback::playback::Playback::new(viewer_playback::playback::tests::fixture()).unwrap();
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
    viewer.scene_target.generation = 9;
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
        viewer.scene_target.generation = 9;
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

fn empty_buildings() -> viewer_layers_infrastructure::buildings::Buildings {
    use viewer_buildings::map_buildings::{CityTerrain, Defines, MapBuildingAssets};
    use viewer_layers_infrastructure::buildings::{Buildings, Catalogue};

    struct EmptyMap(MapBuildingAssets);

    impl Catalogue for EmptyMap {
        fn assets(&self) -> &MapBuildingAssets { &self.0 }
        fn city(&self) -> CityTerrain<'_> { CityTerrain { width: 0, height: 0, spawn_city: &[] } }
        fn sprawl_cutoff(&self) -> f32 { 200.0 }
    }

    let defines = Defines { shrink_distance: 180.0, destroyed: 6_000_000, recovered: 8_000_000, damaged: 80_000, max_levels: 10, popup_speed: 5.0 };
    let assets = MapBuildingAssets::stub(&Default::default(), defines, vec![], vec![], vec![], None);
    Buildings::new(Arc::new(EmptyMap(assets)))
}

#[test]
fn a_pending_embedded_seek_is_acknowledged_on_the_first_picture() {
    use crate::playhead_host::{Head, OrdersPolicy};
    use viewer_layers_infrastructure::buildings::BuildingsFed;

    let units = record("first campaign picture after a seek", LAST as u32 + 1, |at, store| {
        store.status(TableId::Countries.index(), Status::Complete, true, Some(at as i32), true).unwrap();
    });
    let entry = open(units, hourly_steps()).unwrap();
    let mut view = View::default();
    (view.graphics.buildings, view.graphics.city_sprawl) = (false, false);
    let mut side = MapSide::with_orders_policy(entry, vec![
        Box::new(Gated { orders: false, open: Arc::new(AtomicBool::new(true)), next: None, published: None, viewed: false }),
        Box::new(BuildingsFed::for_first_picture(empty_buildings(), OrdersPolicy::MayLag)),
    ], view.clone(), OrdersPolicy::MayLag).unwrap();
    side.set_branch(BRANCH);
    let mut viewer = viewer(side, 4);
    viewer.graphics = view.graphics;
    viewer.embedded_seek_picture = Some(super::SeekPicture {
        target: at(4), id: Some(9), resume: None, since: viewer.last_step, expired: false,
    });
    map(&mut viewer).anchor(4, false, 0.0, true);
    shown(map(&mut viewer), 4);
    whole_at(&mut viewer, 4);
    assert!(!viewer.embedded_seek_drawn(false));

    let mut playback = viewer_playback::playback::Playback::new(viewer_playback::playback::tests::fixture()).unwrap();
    assert!(viewer.finish_first_picture(&mut playback, false, true));
    drawn(&mut viewer);
    viewer.drawn_at = Some(1.0);
    assert!(viewer.embedded_seek_drawn(true), "reporting this draw must acknowledge the pending seek");

    map(&mut viewer).ask(view, Head::Still(4), None, None);
    map(&mut viewer).wait_window(|side| side.has_lagging_buildings()).unwrap();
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
    let mut playback = viewer_playback::playback::Playback::new(viewer_playback::playback::tests::fixture()).unwrap();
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
fn the_first_scripts_picture_can_acknowledge_a_seek_but_later_requests_need_their_own_raids() {
    use crate::playhead_host::{Head, OrdersPolicy};
    use viewer_layers_political::scripts::{Held, Scripts};

    let units = record("first campaign Scripts picture", LAST as u32 + 1, |at, store| {
        store.status(TableId::Countries.index(), Status::Complete, true, Some(at as i32), true).unwrap();
    });
    let assets = Arc::new(viewer_raids::map::raids::test_support::unnamed_assets());
    let triggers = Arc::new(assets.trigger_content.clone());
    let policy = OrdersPolicy::MayLag;
    let scripts = Scripts::with(Held::new(assets, triggers, None, None), Vec::new()).for_first_picture(policy);
    let mut view = View { sound: false, ..View::default() };
    view.graphics.raid_icons = false;
    let mut side = MapSide::with_orders_policy(open(units, hourly_steps()).unwrap(), vec![
        Box::new(Gated { orders: false, open: Arc::new(AtomicBool::new(true)), next: None, published: None, viewed: false }),
        Box::new(scripts),
    ], view.clone(), policy).unwrap();
    side.set_branch(BRANCH);
    let mut viewer = viewer(side, 4);
    viewer.graphics = view.graphics;
    viewer.audio_focus = false;
    viewer.playing = false;
    viewer.embedded_seek_picture = Some(super::SeekPicture {
        target: at(4), id: Some(9), resume: None, since: viewer.last_step, expired: false,
    });
    map(&mut viewer).anchor(4, false, 0.0, true);
    let stepped = |side: &mut viewer_playback::side::SideThread| {
        side.ask(view.clone(), Head::Stepped(4), None, None);
        let mut window = side.stepped_window(4).unwrap();
        window.take(Default::default());
    };
    stepped(map(&mut viewer));
    whole_at(&mut viewer, 4);
    assert!(!viewer.embedded_seek_drawn(false));

    let mut playback = viewer_playback::playback::Playback::new(viewer_playback::playback::tests::fixture()).unwrap();
    viewer.graphics.raid_icons = true;
    assert!(!viewer.finish_first_picture(&mut playback, false, true));
    viewer.graphics.raid_icons = false;
    assert!(viewer.finish_first_picture(&mut playback, false, true));
    drawn(&mut viewer);
    viewer.drawn_at = Some(1.0);
    assert!(viewer.embedded_seek_drawn(true));
    viewer.begin_map_frame();
    assert!(viewer.scripts_owed(), "the repeated hour still has the bounded startup snapshot");
    assert!(!super::playback_cost::stepped_frame_ready(&viewer));
    map(&mut viewer).with_side_mut(|side| assert!(side.first_picture_shown()));
    stepped(map(&mut viewer));
    viewer.begin_map_frame();
    assert!(!viewer.scripts_owed());
    assert!(super::playback_cost::stepped_frame_ready(&viewer));
    viewer.scene_target.texture = Some(eframe::egui::TextureId::User(7));
    viewer.remember_map_request();
    assert_eq!(viewer.kept_map_texture(Some(0)), viewer.scene_target.texture);

    viewer.graphics.raid_icons = true;
    assert!(viewer.scripts_owed());
    assert!(!viewer.presentation_ready(at(4), false));
    assert!(!viewer.embedded_seek_drawn(true));
    assert_eq!(viewer.kept_map_texture(Some(0)), None);
}

#[test]
fn saved_frames_with_raid_icons_hidden_finish_without_waiting_for_the_pending_placeholder() {
    let pending = viewer_raids::map::raids::RaidReport { pending: true, ..Default::default() };
    assert!(super::saved_raid_waiting(&pending, false).is_none());
    assert_eq!(super::saved_raid_waiting(&pending, true).as_deref(), Some("its raid icons were still being built"));
}

fn viewer(side: MapSide, hour: Hour) -> Viewer {
    let mut viewer = Viewer::create(Config::default(), Options::default(), None, Arc::new(Mutex::new(None)), None, None);
    viewer.playhead = Some(at(hour));
    viewer.rendered_sequence = 1;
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

fn target(hour: Hour, playing: bool) -> dashboard_core::protocol::DashboardMapView {
    let bounds = dashboard_core::protocol::ViewBounds { x: 0, y: 0, width: 256, height: 144 };
    dashboard_core::protocol::DashboardMapView {
        options: Default::default(),
        id: "spine".into(),
        source_id: "spine".into(),
        path: "spine".into(),
        revision: "spine".into(),
        branch_id: BRANCH.to_string(),
        playing,
        hours_per_second: 1.0,
        hour,
        fraction: 0.,
        sequence: 1,
        seek_sequence: Some(1),
        composed_at: 0.0,
        clock_id: "page-1".into(),
        bounds,
        clip: bounds,
        visible: true,
        focus_province: None,
        battle: None,
    }
}

#[test]
fn the_window_is_ready_at_the_hosts_first_picture_and_loads_after_a_seek() {
    let (side, gate) = side("spine first picture");
    let mut viewer = viewer(side, 2);
    viewer.dashboard_map = true;
    let mut playback =
        viewer_playback::playback::Playback::new(viewer_playback::playback::tests::fixture())
            .unwrap();
    playback.seek(1, 105).unwrap();
    drop(playback.release_source());
    let bootstrap = playback.frame().unwrap().tables[TableId::Clock.index()].identity();

    viewer.complete_first_picture(&mut playback);
    assert!(bootstrap.is_alive(), "the opened map has no replacement picture yet");
    assert!(!viewer.picture_ready(), "no picture before the host's first");
    assert_eq!(viewer.layers_on_screen(), None);
    assert!(viewer.map_state(&target(2, false)).loading);
    map(&mut viewer).anchor(2, false, 0.0, true);
    shown(map(&mut viewer), 2);
    assert!(viewer.picture_ready(), "the host's first picture is the window's");
    drawn(&mut viewer);
    assert!(viewer.map_state(&target(2, false)).loading, "no overlay is laid out yet");
    viewer.complete_first_picture(&mut playback);
    assert!(bootstrap.is_alive(), "the first picture still needs its overlay");
    whole_at(&mut viewer, 2);
    let state = viewer.map_state(&target(2, false));
    assert_eq!((state.loading, state.hour, state.branch_id.as_deref()), (false, Some(2), Some("1")), "{state:?}");
    viewer.perspective.country = viewer_foundation::perspective::Country::Tag("FRA".into());
    assert!(viewer.load_complete(false, true), "on the frame of the country change the previously asked picture can finish loading");
    viewer.complete_first_picture(&mut playback);
    assert!(!bootstrap.is_alive(), "the first complete picture releases the bootstrap before the same frame's country ask");
    gate.store(false, Ordering::Release);
    viewer.anchor_playback(at(8), false, 0.0, true, None, Instant::now(), LAST);
    frames_at(map(&mut viewer), 8, |side| !side.composing() && side.applied() == Some(8));
    drawn(&mut viewer);
    let state = viewer.map_state(&target(8, false));
    assert_eq!((state.loading, state.hour), (true, Some(2)), "the seek's hour is applied, but the held layer still shows hour 2: {state:?}");
    gate.store(true, Ordering::Release);
    shown(map(&mut viewer), 8);
    drawn(&mut viewer);
    assert!(viewer.map_state(&target(8, false)).loading, "the overlay is laid out over hour 2's rows");
    whole_at(&mut viewer, 8);
    let state = viewer.map_state(&target(8, false));
    assert_eq!((state.loading, state.hour), (false, Some(8)), "{state:?}");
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
    viewer.anchor_playback(at(3), false, 0.0, false, None, viewer.last_step, LAST);
    frames_at(map(&mut viewer), 3, |side| side.on_screen().is_some_and(|on| !on.composing && on.lagging_layers_at == Some(3)));
    assert_eq!(viewer.layers_on_screen(), Some((BRANCH, 2)));
    assert!(viewer.picture_ready(), "the previous picture is still on hand");
    assert!(viewer.orders_owed(), "the paused draw cannot use hour 3's Orders with hour 2's map");
    gate.store(true, Ordering::Release);
    shown(map(&mut viewer), 3);
    assert!(!viewer.orders_owed(), "both the map and Orders now show the paused hour");
}

#[test]
fn a_visual_reload_carries_a_playing_seek_until_its_replacement_draws() {
    use crate::playhead_host::Head;

    let (side, _) = campaign_side("campaign before reloading visuals");
    let mut viewer = viewer(side, 2);
    let ctx = eframe::egui::Context::default();
    let path = std::env::current_dir().unwrap().canonicalize().unwrap().join("campaign.battleplan");
    let revision = "reload revision";
    let source = dashboard_base::Source::from_replay(
        dashboard_base::SourceKey { source_id: "reload".into(), revision: revision.into() },
        path.clone(),
        Arc::new(viewer_playback::playback::tests::fixture()),
        &AtomicBool::new(false),
    ).unwrap();
    viewer.options.replay = Some(path);
    viewer.revision = Some(revision.into());
    let target = at(4);
    let resume = Playhead { fraction: 0.5, ..at(7) };
    let playback = dashboard_core::protocol::MapPlayback {
        playing: true,
        seek_sequence: 1,
        fraction: resume.fraction,
        hours_per_second: 1.0,
        composed_at: 0.0,
        clock_id: "reload clock".into(),
    };
    viewer.anchor_playback(target, false, 1.0, true, None, viewer.last_step, LAST);
    viewer.embedded_seek_picture = Some(super::SeekPicture {
        target, id: Some(9), resume: Some((resume, playback)), since: viewer.last_step, expired: false,
    });
    viewer.reload_campaign_map(Arc::new(source), &ctx);
    assert!(viewer.awaiting_folders, "the failed reload still has its old side");
    assert_eq!(viewer.hold_seek_head(Head::Clock), Head::Still(target.hour), "the reload keeps the original seek");
    let draw_seek = |viewer: &mut Viewer| {
        shown(map(viewer), target.hour);
        whole_at(viewer, target.hour);
        drawn(viewer);
        viewer.drawn_at = Some(1.0);
        viewer.shown_whole = true;
    };
    draw_seek(&mut viewer);
    assert!(viewer.drawn_stamp().is_some(), "the old side has an exact picture");
    assert!(!viewer.embedded_seek_drawn(true), "the old side cannot acknowledge the carried seek");
    assert_eq!(viewer.embedded_seek_picture.as_ref().and_then(|seek| seek.id), Some(9));

    viewer.begin_open(std::sync::mpsc::channel().1);
    assert!(viewer.playhead_map.is_none(), "the replacement open retires the old side");
    viewer.loading = None;
    viewer.awaiting_folders = false;
    viewer.shown_whole = false;
    let held = viewer.held_view.take().expect("the replacement keeps the paused clock").clock;
    viewer.playhead = held.playhead;
    viewer.clock_anchor = held.anchor;
    viewer.playing = held.playing;
    let (replacement, _) = campaign_side("campaign after reloading visuals");
    replacement.entry().anchor(target.hour, false, 1.0, true);
    viewer.side_opened(viewer_playback::side::SideThread::new(replacement, Arc::new(|| {})).unwrap());

    assert_eq!(viewer.hold_seek_head(Head::Clock), Head::Still(target.hour), "the replacement owes the original seek");
    assert!(!viewer.playing && !viewer.embedded_seek_drawn(false));
    assert!(!viewer.embedded_seek_drawn(true), "the replacement has yet to draw the sought picture");
    draw_seek(&mut viewer);
    assert!(viewer.embedded_seek_drawn(true));
    assert_eq!(viewer.embedded_seek_picture.as_ref().and_then(|seek| seek.id), Some(9));
    viewer.finish_embedded_seek(Some(LAST), &ctx);
    assert!(viewer.embedded_seek_picture.is_none() && viewer.playing);
    assert_eq!(viewer.clock_anchor, Some((resume, true, 1.0)));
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
fn the_embedded_seek_is_acknowledged_only_after_the_exact_picture_is_drawn() {
    let (side, gate) = campaign_side("embedded seek stamp");
    let mut viewer = viewer(side, 2);
    let mut playback = viewer_playback::playback::Playback::new(viewer_playback::playback::tests::fixture()).unwrap();
    map(&mut viewer).anchor(2, false, 0.0, true);
    shown(map(&mut viewer), 2);
    drawn(&mut viewer);
    whole_at(&mut viewer, 2);
    viewer.drawn_at = Some(1.0);
    assert_eq!(viewer.drawn_stamp(), None);
    viewer.complete_first_picture(&mut playback);
    assert_eq!(viewer.drawn_stamp(), Some((BRANCH, 2, 1.0)));

    gate.store(false, Ordering::Release);
    viewer.anchor_playback(at(8), false, 0.0, true, None, viewer.last_step, LAST);
    frames_at(map(&mut viewer), 8, |side| !side.composing() && side.applied() == Some(8));
    assert_eq!(viewer.layers_on_screen(), Some((BRANCH, 2)));
    viewer.rendered = viewer.playhead;
    viewer.drawn_at = Some(2.0);
    assert!(!viewer.presentation_ready(at(8), false));
    assert_eq!(viewer.drawn_stamp(), None, "the layers still owe the sought picture");
    gate.store(true, Ordering::Release);
    shown(map(&mut viewer), 8);
    whole_at(&mut viewer, 8);
    drawn(&mut viewer);
    viewer.overlay_generation = Some(1);
    assert_eq!(viewer.drawn_stamp(), None, "an overlay from another request cannot acknowledge the seek");
    viewer.overlay_generation = None;
    assert_eq!(viewer.drawn_stamp(), Some((BRANCH, 8, 2.0)));
}

#[test]
fn a_playing_dashboard_request_at_the_last_hour_accepts_the_previous_hours_picture() {
    let (side, _) = side("playing at end");
    let mut viewer = viewer(side, LAST - 1);
    map(&mut viewer).anchor(LAST - 1, false, 0.0, true);
    shown(map(&mut viewer), LAST - 1);
    drawn(&mut viewer);
    whole_at(&mut viewer, LAST - 1);
    viewer.playing = true;
    viewer.speed = 1.0;
    viewer.tick_playhead(1.0, LAST);
    assert_eq!(viewer.playhead, Some(at(LAST)));
    assert!(!viewer.playing);
    assert!(viewer.presentation_ready(at(LAST), true));
    assert!(!viewer.presentation_ready(at(LAST), false));
    assert!(!viewer.map_state(&target(LAST, true)).loading);
    viewer.dashboard_map = true;
    viewer.clock_anchor = Some((at(LAST), false, 1.0));
    assert_eq!(viewer.hold_seek_head(crate::playhead_host::Head::Clock), crate::playhead_host::Head::Clock, "a paused widget follows its clock and never asks a fixed hour");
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
        let mut playback = viewer_playback::playback::Playback::new(viewer_playback::playback::tests::fixture()).unwrap();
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
fn a_same_hour_seek_waits_for_the_draw_with_the_new_allied_plans_setting() {
    use crate::playhead_host::Head;

    let (side, _) = campaign_side("same hour with new allied plans");
    let mut viewer = viewer(side, 2);
    let mut playback = viewer_playback::playback::Playback::new(viewer_playback::playback::tests::fixture()).unwrap();
    map(&mut viewer).anchor(2, false, 0.0, true);
    shown(map(&mut viewer), 2);
    whole_at(&mut viewer, 2);
    drawn(&mut viewer);
    viewer.drawn_at = Some(1.0);
    viewer.complete_first_picture(&mut playback);
    let mut requested = View::default();
    requested.graphics.show_allied_plans = !requested.graphics.show_allied_plans;
    viewer.graphics.show_allied_plans = requested.graphics.show_allied_plans;
    viewer.embedded_seek_picture = Some(super::SeekPicture { target: at(2), id: Some(1), resume: None, since: viewer.last_step, expired: false });
    assert_eq!(viewer.hold_seek_head(Head::Clock), Head::Still(2));
    assert!(!viewer.embedded_seek_drawn(false), "a report before this draw cannot acknowledge the seek");

    map(&mut viewer).ask(requested.clone(), Head::Paced(2), None, None);
    assert!(!viewer.embedded_seek_drawn(true), "the previous orders setting still owes a draw");
    map(&mut viewer).with_side_mut(|side| side.set_view(requested).unwrap());
    shown(map(&mut viewer), 2);
    assert!(viewer.embedded_seek_drawn(true));
}

#[test]
fn resuming_a_late_seek_starts_the_viewer_and_side_at_the_same_hour() {
    use crate::page_clock::ClockSample;
    use viewer_runtime::presentation::Target;

    let (side, _) = campaign_side("seek resumes both clocks");
    let mut viewer = viewer(side, 2);
    let now = viewer.last_step;
    let composed = ClockSample { origin: "first-page", composed_at: 0.0 };
    viewer.anchor_playback(at(2), false, 4.0, true, Some(composed), now, LAST);
    shown(map(&mut viewer), 2);
    viewer.map_animation_target = Some(Target { branch: BRANCH, hour: 2, seek_sequence: Some(1) });
    let later = Target { branch: BRANCH, hour: 3, seek_sequence: Some(1) };
    assert!(!viewer.host_seeks(later, Some("first-page")));
    assert!(viewer.host_seeks(later, Some("next-page")));

    let resumed = now + std::time::Duration::from_millis(500);
    viewer.resume_after_seek(at(2), 4.0, composed, resumed, LAST);
    assert_eq!(viewer.playhead, Some(at(4)));
    assert_eq!(map(&mut viewer).head(resumed), 4);

    let joined = now + std::time::Duration::from_millis(625);
    viewer.resume_after_seek(at(2), 4.0, composed, joined, LAST);
    assert_eq!(viewer.playhead, Some(Playhead { fraction: 0.5, ..at(4) }));

    let ended = now + std::time::Duration::from_secs(3);
    viewer.resume_after_seek(at(2), 4.0, composed, ended, LAST);
    assert_eq!(viewer.playhead, Some(at(LAST)));
    assert_eq!(map(&mut viewer).head(ended), LAST);
    assert!(!viewer.playing);
}

#[test]
fn the_hour_on_screen_is_the_hosts_drawn_hour() {
    let (side, _gate) = side("spine hour on screen");
    let mut viewer = viewer(side, 8);
    viewer.rendered = Some(at(2));
    map(&mut viewer).anchor(8, false, 0.0, true);
    shown(map(&mut viewer), 8);
    assert_eq!(viewer.layers_on_screen(), Some((BRANCH, 8)));
    whole_at(&mut viewer, 8);
    let state = viewer.map_state(&target(8, false));
    assert_eq!((state.loading, state.hour), (false, Some(8)), "{state:?}");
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
    viewer.anchor_playback(other, false, 0.0, true, None, Instant::now(), LAST);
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
fn picture_whole_requires_mode_and_overlay_mode_to_match() {
    use viewer_map_modes::map_mode::{MapMode, Stock};
    let (side, _gate) = side("spine mode match");
    let mut viewer = viewer(side, 2);
    map(&mut viewer).anchor(2, false, 0.0, true);
    shown(map(&mut viewer), 2);
    drawn(&mut viewer);
    whole_at(&mut viewer, 2);
    assert!(!viewer.map_state(&target(2, false)).loading, "political mode matches");

    viewer.map_mode = MapMode::Stock(Stock::Supply);
    assert!(viewer.map_state(&target(2, false)).loading, "mode switch before layers settle is loading");
    map(&mut viewer).driven(|side| side.set_view(View { map_mode: MapMode::Stock(Stock::Supply), ..View::default() })).unwrap();
    shown(map(&mut viewer), 2);
    assert!(viewer.map_state(&target(2, false)).loading, "layers switched to supply, but overlay still holds political");
    whole_at(&mut viewer, 2);
    assert!(!viewer.map_state(&target(2, false)).loading, "overlay matches supply mode: ready");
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
    viewer.anchor_playback(at(8), false, 0.0, true, None, Instant::now(), LAST);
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
    viewer.anchor_playback(at(4), false, 0.0, false, None, Instant::now(), LAST);
    shown(map(&mut viewer), 4);
    assert_eq!(viewer.follow_continuity(&gaps), Some((Continuity::Continue, UnitRestart::Keep)), "forward on the branch");
    assert!(!viewer.audio_reset);
    assert!(!day_night_reset(&mut viewer, 4));
    running(&mut viewer, 4);
    viewer.anchor_playback(at(3), false, 0.0, true, None, Instant::now(), LAST);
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

#[test]
fn a_new_playing_origin_seeks_the_attached_map_side_to_the_new_hour() {
    let (side, _) = side("spine origin switch");
    let mut viewer = viewer(side, 2);
    let now = viewer.last_step;
    let sample = |origin, composed_at| {
        Some(crate::page_clock::ClockSample {
            origin,
            composed_at,
        })
    };
    viewer.anchor_playback(
        at(2),
        true,
        1_440.0,
        true,
        sample("page-A", 10_000.0),
        now,
        LAST,
    );
    shown(map(&mut viewer), 2);
    let before_epoch = map(&mut viewer).entry().playhead().epoch();
    viewer.anchor_playback(
        at(9),
        true,
        1_440.0,
        false,
        sample("page-B", 9_500.0),
        now + std::time::Duration::from_millis(500),
        LAST,
    );
    assert_eq!(viewer.playhead, Some(at(9)));
    assert!(
        map(&mut viewer).entry().playhead().epoch() > before_epoch,
        "a new playing page origin must issue a seek to the attached map side"
    );
    shown(map(&mut viewer), 9);
    assert_eq!(map(&mut viewer).applied(), Some(9));
}
