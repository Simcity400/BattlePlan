use viewer_gpu::camera::MapSize;
use viewer_layer_core::{engagements, vision};
use viewer_layers_counters::{air_mission_counters, base_counters, counters, gun_counters, land_markers, naval_markers, relations};
use viewer_layers_forces::{aircraft, convoys, intel_icons, orders, ships, units as ground_units};
use viewer_layers_infrastructure::{buildings, intel, radar, rails, snow, sounds, strikes, trains};
use viewer_layers_political::{labels, map_text, mode_fills, names, naval, occupation_marks, political, resource_icons};
use viewer_layer_core::{layers::{Layer, SightInputs, View}, playhead_host::{At, MapClock, OrdersPolicy, PlaybackProducts, at_hour::{Composer, HourTables, Reading}, combat::Asking, engaged_form::EngagedForm, feed::ReaderClock, keep_registered, views::{self, RowsFrom}}};
use crate::{document::Content, overlay::{Ask, Made, Overlay}};
use replay_data::Hour;
use std::{io, sync::Arc};

pub type MapSide = viewer_layer_core::playhead_host::MapSide<Products>;
pub type Opening = viewer_layer_core::playhead_host::Opening<Products>;

pub struct Products;

impl PlaybackProducts for Products {
    type Sight = Content;
    type Combat = Combat;
    type OverlayAsk = Ask;
    type OverlayMade = Made;

    fn sight(content: &Content) -> SightInputs<'_> {
        SightInputs { scene: content, state_provinces: &content.icons.raids.trigger_content.state_provinces }
    }

    fn overlay_viewer(made: &Made) -> u32 {
        made.tables.ours()
    }

    fn overlay_matches(made: &Made, layers: viewer_layer_core::playhead_host::LayerParts<'_>, branch: Option<replay_data::BranchId>, seek: u64) -> bool {
        crate::overlay::RaidOverlaySource::current(layers, branch, seek).is_none_or(|source| source.admits(&made.raid_source()))
    }
}

#[derive(Clone)]
pub struct Combat(pub viewer_combat::Asking);

impl Asking for Combat {
    type Key = viewer_combat::ReadKey;
    type Made = viewer_combat::Product;

    fn key(&self) -> Self::Key {
        self.0.key()
    }

    fn read(&self, branch: replay_data::BranchId, hour: Hour, seek: u64, rows: Arc<replay_frame::frame::DecodedFrame>, engaged: Option<Arc<viewer_engagements::engagement_history::History>>) -> Self::Made {
        self.0.read(branch, hour, seek, rows, engaged)
    }
}

pub fn for_document_at(document: &crate::document::Document, at: Option<At>, policy: OrdersPolicy) -> io::Result<MapSide> {
    ForMap::of(document, at).made(policy)
}

pub fn for_document_with_view(
    document: &crate::document::Document,
    at: Option<At>,
    view: View,
    policy: OrdersPolicy,
) -> io::Result<MapSide> {
    ForMap::of_view(document, at, view).made(policy)
}

pub struct ForMap {
    content: Arc<crate::document::Content>,
    source: Arc<crate::on_reader::OnReader>,
    branch: replay_data::BranchId,
    hour: Hour,
    at: Option<At>,
    view: View,
    weather: Box<dyn Layer>,
    preloaded_tables: Option<HourTables>,
}

impl ForMap {
    pub fn of(document: &crate::document::Document, at: Option<At>) -> Self {
        Self::of_view(document, at, View::default())
    }

    pub fn of_view(document: &crate::document::Document, at: Option<At>, view: View) -> Self {
        let branch = at.map_or_else(|| document.playback.branch(), |at| at.branch);
        let hour = at.map_or_else(|| document.playback.hour(), |at| at.hour);
        let preloaded_tables = document.take_preloaded_tables(branch, hour);
        Self {
            content: Arc::clone(&document.content),
            source: Arc::clone(document.playback.recording()),
            branch,
            hour,
            at,
            view,
            weather: crate::layer_sources::weather(document),
            preloaded_tables,
        }
    }

    fn made(self, policy: OrdersPolicy) -> io::Result<MapSide> {
        let Self { content: document, source, branch: recording, hour, at, view, weather, preloaded_tables } = self;
        engine_executable::executable_tables::scope(document.tables, || {
            on_reader(&document, &source, weather, recording, hour, at, view, policy, preloaded_tables)
        })
    }
}

pub fn reading_of(on: &crate::on_reader::OnReader, branch: replay_data::BranchId) -> io::Result<Reading> {
    let line = on.line(branch).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("branch {branch} is not one of this recording's histories")))?;
    let kinds: Vec<Vec<replay_columnar::state::Kind>> = replay_data::rows::TableId::ALL.iter().map(|table| replay_recording::column_kind::columns(table.schema()).unwrap_or_default()).collect();
    Ok(Reading::new(on.reader().clone(), line, Arc::new(kinds), Some(on.recorded().capture_mode)))
}

fn on_reader(document: &Arc<Content>, on: &crate::on_reader::OnReader, weather: Box<dyn Layer>, branch: replay_data::BranchId, hour: Hour, at: Option<At>, view: View, policy: OrdersPolicy, preloaded_tables: Option<HourTables>) -> io::Result<MapSide> {
    let _stage = viewer_runtime::load_record::stage("playhead.open");
    let tables: HourTables = {
        let _stage = viewer_runtime::load_record::stage("playhead.tables");
        match preloaded_tables {
            Some(tables) if tables.reader().revision() == on.reader().revision() => tables,
            _ => reading_of(on, branch)?.tables(),
        }
    };
    let engaged = {
        let _stage = viewer_runtime::load_record::stage("playhead.engaged");
        EngagedForm::of(tables.reader())
    };
    let history = engaged.as_ref().map(|form| Arc::clone(form.history()));
    let layers = {
        let _stage = viewer_runtime::load_record::stage("playhead.layers");
        layers(document, weather, RowsFrom::from(tables.reading()), branch, history, policy)?
    };
    let (first, last) = on.range(branch).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("branch {branch} holds no recorded hour")))?;
    let clock = Arc::new(ReaderClock::new(first, last, at.map_or(hour, |at| at.hour)));
    let mut side = {
        let _stage = viewer_runtime::load_record::stage("playhead.side_new");
        MapSide::on_reader(Arc::clone(&clock), tables, branch, engaged, layers, view, policy)?
    };
    side.enable_ahead();
    side.set_sight(Arc::clone(document));
    side.set_overlay(Box::new(Overlay::new(Arc::clone(document))));
    let (position, playing, speed) = at.map_or((f64::from(hour), false, 0.0), |at| (f64::from(at.hour) + at.fraction, at.playing, at.speed));
    clock.follow(position, playing, speed, std::time::Instant::now(), true);
    Ok(side)
}

pub fn composer(document: &crate::document::Document, reading: Reading, branch: replay_data::BranchId, policy: OrdersPolicy) -> io::Result<Composer> {
    let tables = reading.tables();
    let engaged = EngagedForm::of(tables.reader());
    let history = engaged.as_ref().map(|form| Arc::clone(form.history()));
    let layers = layers(&document.content, crate::layer_sources::weather(document), RowsFrom::from(reading), branch, history, policy)?;
    Ok(Composer::new(tables, branch, layers, View::default()).with_engaged(engaged))
}

fn layers(
    document: &Arc<Content>,
    weather: Box<dyn Layer>,
    rows: RowsFrom,
    recording: replay_data::BranchId,
    engaged: Option<Arc<viewer_engagements::engagement_history::History>>,
    policy: OrdersPolicy,
) -> io::Result<Vec<Box<dyn Layer>>> {
    let branch = recording;
    {
        let document = Arc::clone(document);
        let content = Arc::new(political::Content::new(Arc::clone(&document.map), Arc::clone(&document.border_meshes)));
        let place_in = Arc::clone(&document);
        let intel = document.intel_content.clone();
        let snow = document
            .products
            .snow_content()
            .map(|content| Arc::new(snow::Content::new(content.cells.clone(), content.winter.clone(), MapSize::of(&document.map), document.map_defines)))
            .map_err(|error| error.to_string());
        let counters = counters::Content::new(Arc::clone(&document.counters), document.movement.clone(), (MapSize::of(&document.map), document.map_defines), document.tables);
        let marker_index = || engaged.as_ref().map(|history| engagements::Index { history: Arc::clone(history), branch });
        let (land_index, naval_index) = (marker_index(), marker_index());
        let guns = gun_counters::Content::new(Arc::clone(&document.counters), Arc::clone(&document.map), document.movement.clone());
        let mut layers: Vec<Box<dyn Layer>> = vec![
            Box::new(political::Political::new(content)),
            Box::new(mode_fills::new(Arc::clone(&document) as Arc<dyn mode_fills::Paint>, false)?.in_window(rows.clone(), views::Recording { branch: recording })?),
            Box::new(vision::Vision::new(Arc::new(vision::Content::new(document.products.fog.as_ref().clone())))),
            Box::new(crate::layer_sources::scripts(&document).for_first_picture(policy)),
            Box::new(intel::Intel::new(intel)),
            Box::new(radar::Radar::new()),
            weather,
            Box::new(snow::Snow::new(snow)),
            Box::new(sounds::SoundsFed::new({
                let mut s = sounds::Sounds::new(
                    document.audio().map(|source| Arc::clone(&source.content)),
                );
                if let Some(deferred) = document.deferred_audio_content() {
                    s = s.with_deferred_audio(deferred);
                }
                s
            })),
            Box::new(strikes::Strikes::new(Arc::new(move |province| place_in.products.impact_place(province)))),
            Box::new(map_text::MapText::new(Arc::clone(&document) as Arc<dyn map_text::Source>, recording).with_rows(rows.clone())),
            Box::new(convoys::Convoys::new(Arc::clone(&document) as Arc<dyn convoys::Routes>).in_window()),
            Box::new({
                let ships = ships::Ships::new(Arc::clone(&document) as Arc<dyn ships::Naval>)?.in_window();
                ships.set_source(rows.clone(), views::Recording { branch: recording })?;
                ships
            }),
            Box::new(aircraft::new(Arc::clone(&document) as Arc<dyn aircraft::Source>, false)?.in_window(rows.clone(), views::Recording { branch: recording })?),
            Box::new(
                ground_units::Units::new(Arc::clone(&document) as Arc<dyn ground_units::Ground>)
                    .in_window(Arc::clone(&document) as Arc<dyn ground_units::models::Select>),
            ),
            Box::new(orders::Orders::with_policy(Arc::clone(&document) as Arc<dyn orders::Plans>, policy).in_window()),
            Box::new(buildings::BuildingsFed::for_first_picture(buildings::Buildings::reading_vision(Arc::clone(&document) as Arc<dyn buildings::Catalogue>), policy)),
            Box::new(naval::Naval::new(Arc::new(document.naval_dominance.clone()))),
            Box::new(engagements::Engagements::new(engaged.map(|history| engagements::Index { history, branch }), None).reading_vision()),
            Box::new(intel_icons::Icons::new(Arc::clone(&document) as Arc<dyn intel_icons::Evaluate>, views::Pace::Ready)),
            Box::new(resource_icons::ResourceIcons::new(Arc::clone(&document) as Arc<dyn resource_icons::Source>)),
            Box::new(occupation_marks::OccupationMarks::new(Arc::clone(&document) as Arc<dyn occupation_marks::Source>)),
            Box::new(relations::Relations::new()),
            Box::new(counters::fed::Fed::new(counters::Counters::new(Arc::new(counters)).reading_vision())),
            Box::new(land_markers::LandMarkers::new(Arc::clone(&document) as Arc<dyn land_markers::Front>, land_index)),
            Box::new(naval_markers::NavalMarkers::new(Arc::clone(&document) as Arc<dyn naval_markers::Shore>, naval_index)),
            Box::new(base_counters::BaseCountersFed::new(base_counters::BaseCounters::new())),
            Box::new(gun_counters::GunCounters::new(Arc::new(guns))),
            Box::new(air_mission_counters::AirMissionCounters::new(Arc::new(air_mission_counters::Content::new(&document.counters)))),
            Box::new(rails::Rails::new(Arc::clone(&document) as Arc<dyn rails::Geography>)),
            Box::new(trains::Trains::new(Arc::clone(&document) as Arc<dyn trains::Yard>, None).reading_vision()),
            Box::new(names::Names::new(Arc::clone(&document) as Arc<dyn names::Atlas>).in_window(rows, views::Recording { branch: recording })?),
            Box::new(labels::Labels::new(Arc::clone(&document.names.localisation), None).reading_vision()),
        ];
        keep_registered(&mut layers);
        Ok(layers)
    }
}

pub fn open_document(document: &crate::document::Document, at: Option<At>, policy: OrdersPolicy, wake: impl FnOnce() + Send + 'static) -> io::Result<Opening> {
    open_document_with_view(document, at, View::default(), policy, wake)
}

pub fn open_document_with_view(document: &crate::document::Document, at: Option<At>, view: View, policy: OrdersPolicy, wake: impl FnOnce() + Send + 'static) -> io::Result<Opening> {
    let made = ForMap::of_view(document, at, view);
    Opening::spawn(move || {
        let result = made.made(policy);
        wake();
        result
    })
}
