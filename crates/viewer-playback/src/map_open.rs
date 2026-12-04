use viewer_gpu::{camera::MapSize, textures::IntelCells};
use viewer_layer_core::{engagements, vision};
use viewer_layers_counters::{air_mission_counters, base_counters, counters, gun_counters, land_markers, naval_markers, relations};
use viewer_layers_forces::{aircraft, convoys, intel_icons, orders, ships, units as ground_units};
use viewer_layers_infrastructure::{buildings, intel, radar, rails, snow, sounds, strikes, trains};
use viewer_layers_political::{labels, map_text, mode_fills, names, naval, occupation_marks, political, resource_icons};
use viewer_layer_core::{layers::{Layer, SightInputs, View}, playhead_host::{At, MapClock, OrdersPolicy, PlaybackProducts, Side, at_hour::{Composer, HourTables, Reading}, combat::Asking, engaged_form::EngagedForm, feed::ReaderClock, keep_registered, open, open_private, settings, units, views::{self, RowsFrom}}};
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
    ForMap::of(document, at).made(false, policy)
}

pub fn for_document_private(document: &crate::document::Document, at: Option<At>) -> io::Result<MapSide> {
    ForMap::of(document, at).made(true, OrdersPolicy::MayLag)
}

enum Source {
    Replay(Arc<replay::campaign::Replay>),
    Reader(Arc<crate::on_reader::OnReader>),
}

pub struct ForMap {
    content: Arc<crate::document::Content>,
    source: Source,
    branch: replay_data::BranchId,
    hour: Hour,
    at: Option<At>,
    weather: Box<dyn Layer>,
}

impl ForMap {
    pub fn of(document: &crate::document::Document, at: Option<At>) -> Self {
        Self {
            content: Arc::clone(&document.content),
            source: match document.playback.recording() {
                crate::on_reader::Held::Replay(replay) => Source::Replay(Arc::clone(replay)),
                crate::on_reader::Held::Reader(on) => Source::Reader(Arc::clone(on)),
            },
            branch: at.map_or_else(|| document.playback.branch(), |at| at.branch),
            hour: at.map_or_else(|| document.playback.hour(), |at| at.hour),
            at,
            weather: crate::layer_sources::weather(document),
        }
    }

    fn made(self, private: bool, policy: OrdersPolicy) -> io::Result<MapSide> {
        let Self { content: document, source, branch: recording, hour, at, weather } = self;
        let replay = match source {
            Source::Replay(replay) => replay,
            Source::Reader(on) => return on_reader(&document, &on, weather, recording, hour, at, policy),
        };
        let units = units::of(&replay, recording)?;
        let engaged = crate::engaged_index::lanes::shared(&replay, &units, recording, &viewer_foundation::perspective::Country::Recorded)?;
        let entry = if private {
            open_private(units, settings(), Side::Map)?
        } else {
            open(units, settings())?
        };
        entry.set_capture(replay.capture_mode);
        let layers = layers(&document, weather, RowsFrom::from(Arc::clone(&entry)), recording, Some(engaged), policy)?;
        let anchored = entry.anchored();
        let mut side = MapSide::with_orders_policy(Arc::clone(&entry), layers, View::default(), policy)?;
        side.set_branch(recording);
        side.set_sight(Arc::clone(&document));
        side.set_overlay(Box::new(Overlay::new(Arc::clone(&document))));
        if !anchored {
            let (position, playing, speed) = at.map_or((f64::from(hour), false, 0.0), |at| (f64::from(at.hour) + at.fraction, at.playing, at.speed));
            entry.follow(position, playing, speed, std::time::Instant::now(), true);
        }
        Ok(side)
    }
}

pub fn reading_of(on: &crate::on_reader::OnReader, branch: replay_data::BranchId) -> io::Result<Reading> {
    let line = on.line(branch).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("branch {branch} is not one of this recording's histories")))?;
    let kinds: Vec<Vec<replay_columnar::state::Kind>> = replay_data::rows::TableId::ALL.iter().map(|table| replay_recording::column_kind::columns(table.schema()).unwrap_or_default()).collect();
    Ok(Reading::new(on.reader().clone(), line, Arc::new(kinds), Some(on.recorded().capture_mode)))
}

fn on_reader(document: &Arc<Content>, on: &crate::on_reader::OnReader, weather: Box<dyn Layer>, branch: replay_data::BranchId, hour: Hour, at: Option<At>, policy: OrdersPolicy) -> io::Result<MapSide> {
    let tables: HourTables = reading_of(on, branch)?.tables();
    let engaged = EngagedForm::of(tables.reader());
    let history = engaged.as_ref().map(|form| Arc::clone(form.history()));
    let layers = layers(document, weather, RowsFrom::from(tables.reading()), branch, history, policy)?;
    let (first, last) = on.range(branch).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("branch {branch} holds no recorded hour")))?;
    let clock = Arc::new(ReaderClock::new(first, last, at.map_or(hour, |at| at.hour)));
    let mut side = MapSide::on_reader(Arc::clone(&clock), tables, branch, engaged, layers, View::default(), policy)?;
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
        let map = &document.map;
        let largest = map.definitions.last_key_value().map_or(0, |(&id, _)| id).max(map.province_ids.iter().copied().max().unwrap_or(0));
        let intel = IntelCells::new(map).map(|cells| Arc::new(intel::Content::new(cells, largest))).map_err(|error| error.to_string());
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
            Box::new(intel::Intel::new(intel)),
            Box::new(radar::Radar::new()),
            weather,
            Box::new(snow::Snow::new(snow)),
            Box::new(sounds::SoundsFed::new(sounds::Sounds::new(document.audio.as_ref().map(|source| Arc::clone(&source.content))))),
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
            Box::new(crate::layer_sources::scripts(&document).for_first_picture(policy)),
        ];
        keep_registered(&mut layers);
        Ok(layers)
    }
}

pub fn open_document(document: &crate::document::Document, at: Option<At>, private: bool, policy: OrdersPolicy, wake: impl FnOnce() + Send + 'static) -> io::Result<Opening> {
    let made = ForMap::of(document, at);
    Opening::spawn(move || {
        let result = made.made(private, policy);
        wake();
        result
    })
}
