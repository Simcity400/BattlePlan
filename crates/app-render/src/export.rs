use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use app_capture::capture::{unpack_rgba8, ReadbackSlot, RenderTarget, Rgba8Layout};
use app_state::export::{Board, Job, Output, Phase, Progress, Target};
use app_state::layout::{Catalogue, GridMetrics, Placement, PlacementId, TimeMode};
use app_state::session::Role;
use app_state::settings::{ExportBackend, Settings};
use dashboard_engine::live::Generation;
use dashboard_engine::{Live, Question, Reply};
use scene_marks::Rect;
use scene_render::{GlassTier, Renderer, RendererOptions};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use video_plan::readiness::{Readiness, Waiting};
use video_plan::frame_plan::{
    CoverageScope, FramePlan, HourWindow, ParticipantBinding, ParticipantTime, PinSpec, PlacementKey, PlannedFrame, PreviewTarget, RangeSpec, SourceTrack, StillPlanRequest, TrackId, ValidationProfile, VideoPlanRequest, ViewWindowPolicy,
};
use video_export::schedule::ScheduleRequest;
use video_export::{mp4_boxes, BackendChoice, ColorSignal, EncodeRequest, EncoderControl, FrameKey, FrameKeyKind, VideoConfig, Work, WorkerCommand};

use crate::art::{Art, Done as ArtDone, Loader, Set};
use crate::dashboard::{Content, Export as ExactPage};
use crate::export_nv12::{nv12_frame, Nv12Converter};
use app_base::draw_pass::{draw_and_submit_readback, draw_frame, DrawLayout, DrawPasses, DrawTarget, Layer};
use crate::publish::{MediaPublished, MediaStage, Overwrite, Published};

pub mod dialog {
    pub use app_base::export_meta::{TITLE_LOOP, TITLE_PICTURE, TITLE_VIDEO, crumbs, file_name, job_of};
    pub use app_base::ui_types::ExportShown as Shown;
}
mod previews;
mod admission;
mod ahead;
mod follow;
mod limit;
mod map;
pub use map::FOLLOW_MARGIN;
mod opening;
mod pipeline;
mod spent;
mod stamp;

pub use previews::{Preview, PreviewTask, PreviewWorker, Previews};
pub use map::MAP;
use spent::{Part, Spent};

pub use app_base::export_meta::{CANCELLED, CROP_MAP_ONLY, NO_AUDIO_SOURCE, NO_MAP_AUDIO, grid, refused};
pub const STUCK: &str = "The export page kept waiting with nothing left to ask";
pub use app_state::export::{NO_PAGE, NO_PLACEMENT};
pub const EMPTY: &str = "The export holds no frame";
pub const OTHER_FRAME: &str = "The readback belongs to another frame";
pub const UNSETTLED: &str = "The frame was drawn before it was ready";

pub(crate) const IDLE_TURNS: u32 = 8;
const POLL: Duration = Duration::from_millis(50);
const TRACK: TrackId = TrackId(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Follow {
    Player,
    Country(String, u32),
}

impl Follow {
    pub fn at(app: &app_state::app::App, role: Role) -> Self {
        app.followed(role).selection().map_or(Self::Player, |(tag, slot)| Self::Country(tag.to_owned(), slot))
    }

    fn resolved<'a>(&'a self, player: Option<u32>, countries: Option<&'a crate::header::Countries>, hour: i32) -> (app_state::country::Followed<'a>, Option<&'a str>) {
        use app_state::country::Followed;

        let holder = |slot| countries?.held_tag(slot, hour);
        match self {
            Self::Player => (Followed::Player, player.and_then(holder)),
            Self::Country(tag, slot) => match holder(*slot) {
                Some(tag) => (Followed::Country { tag, slot: *slot }, None),
                None => {
                    let tag = countries.and_then(|table| table.last_tag_before(*slot, hour)).unwrap_or(tag);
                    (Followed::Gone { tag, slot: *slot }, None)
                }
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Media {
    Picture { hour: i32, fraction: f64, hours_per_second: f64 },
    Video { schedule: ScheduleRequest, quality: video_export::Quality, profile: ValidationProfile, cap: Option<limit::Cap> },
    Loop { schedule: ScheduleRequest, profile: ValidationProfile, seam: video_export::loops::Seam, encoding: LoopEncoding, limit: Option<f64> },
}

pub use video_export::loops::Encoding as LoopEncoding;

pub(crate) fn loop_encoding(config: &app_state::export::ExportConfig, plan: Option<video_export::size_plan::LoopPlan>) -> LoopEncoding {
    let quality = export_quality(config.quality);
    match config.output {
        app_state::export::Output::Loop(app_state::export::LoopFormat::Webp) => LoopEncoding::Webp { quality: video_export::webp_loop::quality(quality), frame_bytes: plan.and_then(|plan| plan.frame_bytes).map(|bytes| bytes as usize) },
        _ => LoopEncoding::Gif { colours: plan.and_then(|plan| plan.palette).unwrap_or_else(|| video_export::size_plan::palette(quality)) },
    }
}

fn export_quality(quality: app_state::export::Quality) -> video_export::Quality {
    app_base::export_plan::quality(quality)
}

pub(crate) fn loop_schedule(config: &app_state::export::ExportConfig) -> ScheduleRequest {
    let ways = if config.seam == app_state::export::Seam::PingPong { 2.0 } else { 1.0 };
    ScheduleRequest { from_hour: config.from, to_hour: config.to, fps: config.loop_fps, hours_per_second: config.hours_per_second * ways, skip_gaps: config.skip_gaps, cut_card_seconds: config.cut_card_seconds }
}

#[derive(Clone, Debug)]
pub struct Inputs {
    pub job: Job,
    pub country_colours: Option<views::CountryColours>,
    pub placements: Vec<Placement>,
    pub catalogue: Catalogue,
    pub grid: GridMetrics,
    pub theme: Theme,
    pub reduced: bool,
    pub backend: BackendChoice,
    pub ffmpeg: Option<PathBuf>,
    pub follow: Follow,
    pub player: Option<u32>,
    pub role: Option<Role>,
    pub campaign: Option<String>,
    pub destination: PathBuf,
    pub overwrite: Overwrite,
    pub profile: ValidationProfile,
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
    pub map: dashboard_core::protocol::ResolvedMapSettings,
    pub backdrop: crate::style::PageGround,
    pub data: Option<PathBuf>,
    pub icons: BTreeMap<String, app_state::settings::IconStyle>,
}

pub fn backend(settings: &Settings) -> (BackendChoice, Option<PathBuf>) {
    match &settings.export_backend {
        ExportBackend::Auto => (BackendChoice::Auto, None),
        ExportBackend::MediaFoundation => (BackendChoice::MediaFoundation, None),
        ExportBackend::Ffmpeg(path) => (BackendChoice::Ffmpeg, path.clone()),
    }
}

pub fn theme(settings: &Settings, mode: Mode) -> Theme {
    crate::style::theme(settings, mode).unwrap_or_else(|_| crate::style::built_in(settings, mode))
}



pub struct Chosen<'a> {
    pub pages: &'a app_state::pages::Pages,
    pub notes: &'a app_state::session::CampaignNotes,
    pub settings: &'a Settings,
    pub mode: Mode,
    pub follow: Follow,
    pub player: Option<u32>,
    pub role: Option<Role>,
    pub grid: GridMetrics,
    pub overwrite: Overwrite,
    pub profile: ValidationProfile,
    pub folders: app_state::settings::Folders,
    pub map: dashboard_core::protocol::ResolvedMapSettings,
    pub backdrop: &'a [crate::theme_file::Pixels],
    pub data: Option<&'a std::path::Path>,
}

impl Inputs {
    pub fn of(job: &Job, chosen: &Chosen<'_>) -> Result<Self, String> {
        let placements = job.placements();
        let destination = job.destination.clone().ok_or("The export has no destination")?;
        let (backend, ffmpeg) = backend(chosen.settings);
        let mut job = job.clone();
        let map = &mut job.framed.map;
        if chosen.profile == ValidationProfile::Cli && map.country.is_none() && map.country_slot.is_none() && !map.country_pinned {
            match &chosen.follow {
                Follow::Player => map.country_slot = chosen.player,
                Follow::Country(tag, slot) => {
                    map.country = Some(tag.clone());
                    map.country_slot = Some(*slot);
                }
            }
        }
        Ok(Inputs {
            country_colours: chosen.notes.country_colours(&job.recording).cloned(),
            job,
            placements,
            catalogue: chosen.pages.catalogue().clone(),
            grid: chosen.grid,
            theme: theme(chosen.settings, chosen.mode),
            reduced: crate::style::reduced(chosen.settings, false),
            backend,
            ffmpeg,
            follow: chosen.follow.clone(),
            player: chosen.player,
            role: chosen.role,
            campaign: None,
            destination,
            overwrite: chosen.overwrite,
            profile: chosen.profile,
            game: chosen.folders.game.clone(),
            user: chosen.folders.user.clone(),
            map: chosen.map.clone(),
            backdrop: crate::style::PageGround::of(&app_state::look::main_ground(&app_state::look::chosen(chosen.settings)), chosen.backdrop),
            data: chosen.data.map(std::path::Path::to_path_buf),
            icons: chosen.settings.widget_icons.clone(),
        })
    }
}

pub enum Drawing {
    Page { content: Box<Content>, rects: BTreeMap<PlacementId, Rect>, scale: f32 },
    Map(Option<Box<Composed>>),
}

pub struct Composed {
    pub content: Content,
    pub rects: BTreeMap<PlacementId, Rect>,
    pub scale: f32,
    pub map: Rect,
    pub stamp_left: bool,
}

pub fn stamp_scale(config: &app_state::export::ExportConfig, size: [u32; 2]) -> f32 {
    app_state::export::stamp_scale(size, config.interface)
}

fn stack_least(inputs: &Inputs) -> f32 {
    widget_core::natural::stack_least(&Tokens::resolve(&inputs.theme, Scale::ONE).styles())
}

pub struct Recipe {
    pub inputs: Inputs,
    pub drawing: Drawing,
    pub size: [u32; 2],
    pub media: Media,
}

pub type Presented = (BTreeMap<PlacementId, BTreeMap<String, app_state::layout::OptionValue>>, BTreeMap<PlacementId, dashboard_engine::Presentation>, BTreeMap<PlacementId, String>, std::collections::BTreeSet<PlacementId>);

const EVERY_COUNTRY: &str = "Every Country";

fn multi_country_chip(
    catalogue: &app_state::layout::Catalogue,
    placement: &app_state::layout::Placement,
    lookup: &dyn Fn(&str) -> (String, Option<widget_core::Art>, bool),
) -> Option<widget_core::CountryChip> {
    use app_state::layout::{OptionKind, OptionValue};
    let entry = catalogue.view(&placement.view)?;
    let option = entry.options.iter().find(|opt| opt.kind == OptionKind::Countries).filter(|opt| opt.when.is_none() || app_state::layout::Catalogue::shown(entry, &placement.options).contains(opt))?;
    if let Some(OptionValue::Countries(tags)) = placement.options.get(&option.name)
        && !tags.is_empty()
    {
        if tags.len() > 1 {
            let count = u32::try_from(tags.len()).unwrap_or(u32::MAX);
            return Some(widget_core::CountryChip { label: format!("{count} Countries"), art: Some(widget_core::Icon::Globe.art()), count: Some(count), shown: None, pinned: false });
        }
        let (name, art, present) = lookup(&tags[0]);
        let label = if present { name } else { format!("{name} · Not at this date") };
        return Some(widget_core::CountryChip { label, art: if present { art } else { None }, count: None, shown: None, pinned: false });
    }
    let top_limit = entry
        .options
        .iter()
        .find(|opt| opt.name == views::common::TOP.name)
        .and_then(|opt| match placement.options.get(&opt.name).cloned().unwrap_or_else(|| catalogue.followed_default(opt)) {
            OptionValue::Count(count) => count,
            _ => None,
        });
    let label = match top_limit {
        Some(n) => format!("Top {n}"),
        None => EVERY_COUNTRY.to_owned(),
    };
    Some(widget_core::CountryChip { label, art: Some(widget_core::Icon::Globe.art()), count: top_limit, shown: None, pinned: false })
}

fn country_chip(
    catalogue: &Catalogue,
    placement: &Placement,
    followed: app_state::country::Followed<'_>,
    player: Option<&str>,
    lookup: &dyn Fn(&str) -> (String, Option<widget_core::Art>, bool),
    held: Option<&crate::groups::Held>,
    hour: i32,
) -> Option<widget_core::CountryChip> {
    if crate::catalogue::header_replaces_country(&placement.view) {
        return None;
    }
    let chip = |label: String, art| Some(widget_core::CountryChip { label, art, count: None, shown: None, pinned: false });
    match catalogue.resolve_country(placement, followed, player).map(|resolved| resolved.bound) {
        Some(app_state::layout::BoundCountry::Following(tag)) => {
            let (name, art, present) = lookup(&tag);
            if present { chip(name, art) } else { chip(format!("{name} · Not at this date"), None) }
        }
        Some(app_state::layout::BoundCountry::Pinned(tag)) => {
            let (name, art, present) = lookup(&tag);
            if present { Some(widget_core::CountryChip { pinned: true, ..chip(format!("{name} · Pinned"), art)? }) } else { chip(format!("{name} · Not at this date"), None) }
        }
        Some(app_state::layout::BoundCountry::Gone(tag)) => chip(format!("{tag} · Not at this date"), None),
        Some(app_state::layout::BoundCountry::Unset) => chip(widget_core::body::Action::ChooseCountry.label().to_owned(), None),
        Some(app_state::layout::BoundCountry::Every) => chip(EVERY_COUNTRY.to_owned(), Some(widget_core::Icon::Globe.art())),
        None => match placement.countries.group().filter(|_| catalogue.view(&placement.view).and_then(Catalogue::countries_option).is_some()) {
            Some(group) => {
                let flag = crate::groups::leader(group, held, hour).and_then(|tag| lookup(&tag).1);
                chip(crate::groups::label(group, held, hour, &|tag| lookup(tag).0), flag)
            }
            None => multi_country_chip(catalogue, placement, lookup),
        },
    }
}

#[derive(Clone)]
pub struct Source {
    pub follow: Follow,
    pub player: Option<u32>,
    pub countries: Option<Arc<crate::header::Countries>>,
    pub memberships: Option<crate::groups::Held>,
    pub hour: i32,
    pub extent: playback_clock::Extent,
    pub game_start: Option<i32>,
    pub pending: bool,
}

pub fn with_icons(presentations: &mut BTreeMap<PlacementId, dashboard_engine::Presentation>, placements: &[Placement], icons: &BTreeMap<String, app_state::settings::IconStyle>) {
    for placement in placements {
        let (Some(style), Some(presentation)) = (icons.get(&placement.view.kind), presentations.get_mut(&placement.id)) else { continue };
        match &style.icon {
            Some(app_state::settings::Icon::Named(name)) => {
                if let Some(icon) = widget_core::icons::Icon::from_name(name) {
                    presentation.icon = Some(icon.art());
                }
            }
            Some(app_state::settings::Icon::Image(name)) => presentation.icon = Some(crate::art::stored(name, &placement.view.kind)),
            None => {}
        }
        presentation.icon_ink = style.colour.as_deref().and_then(|colour| app_state::look::parse_colour(colour).ok()).map(Into::into);
    }
}

pub fn presented<'a>(
    catalogue: &Catalogue,
    placements: &[Placement],
    source: impl Fn(&Placement) -> Option<&'a Source>,
    editing: bool,
) -> Presented {
    let mut effective_options = BTreeMap::new();
    let mut presentations = BTreeMap::new();
    let mut waiting = std::collections::BTreeSet::new();
    let mut grouped_out = BTreeMap::new();
    for placement in placements {
        let source = source(placement);
        let country = if let Some(source) = source {
            let hour = crate::groups::shown_hour(placement.time, source.hour, source.extent);
            let countries = source.countries.as_deref();
            let (followed, player) = source.follow.resolved(source.player, countries, hour);
            let held = source.memberships.as_ref();
            if source.pending && catalogue.follows_header(placement) {
                waiting.insert(placement.id);
            }
            let options = || catalogue.effective_options(placement, followed, player);
            let effective = match crate::groups::resolve(catalogue, placement, options(), held, hour) {
                crate::groups::Resolved::Options(options) => options,
                crate::groups::Resolved::Waiting => {
                    waiting.insert(placement.id);
                    options()
                }
                crate::groups::Resolved::Without(why) => {
                    grouped_out.insert(placement.id, why);
                    options()
                }
            };
            effective_options.insert(placement.id, effective);
            country_chip(catalogue, placement, followed, player, &|tag| country_at(countries, tag, hour), held, hour)
        } else {
            None
        };
        let display_title = catalogue.title(placement);
        let time_static = catalogue.view(&placement.view).is_some_and(|entry| entry.times.len() <= 1);
        presentations.insert(
            placement.id,
            dashboard_engine::Presentation {
                title: catalogue.named_title(placement).map(std::borrow::Cow::into_owned),
                short: crate::catalogue::short_title(&display_title).map(str::to_owned).filter(|_| placement.title.is_none()),
                icon: Some(crate::catalogue::icon(&placement.view).art()),
                icon_ink: None,
                country,
                views: crate::catalogue::switch(&placement.view, &display_title),
                measure_flag: None,
                measure: crate::catalogue::measure_label(&placement.view, &placement.options).map(str::to_owned).or_else(|| crate::catalogue::header_rows_label(&placement.view, &placement.options, |_| None, None)),
                window: crate::catalogue::window_label(&placement.view, &placement.options, placement.time),
                zoom: placement.zoom,
                editing,
                time_static,
                footers: catalogue.widgets.footers.unwrap_or(true),
                table: Some(crate::table_choices::resolved(&placement.table, &catalogue.widgets)),
                exported: None,
                expand: None,
                expand_key: None,
                counted: None,
                campaign: None,
                root: placement.root.clone(),
                folded: placement.folded.clone(),
                drill: Vec::new(),
                pane: false,
                over_time: None,
                dated: false,
                room: None,
            },
        );
    }
    let mut unavailable: BTreeMap<_, _> = placements.iter().filter_map(|placement| catalogue.unavailable(placement).map(|why| (placement.id, why))).collect();
    for (id, why) in grouped_out {
        unavailable.entry(id).or_insert(why);
    }
    waiting.retain(|id| !unavailable.contains_key(id));
    (effective_options, presentations, unavailable, waiting)
}

pub fn freeze(mut inputs: Inputs, reader: &crate::io::Reader) -> Result<Recipe, String> {
    let config = inputs.job.config;
    let size = [config.width, config.height];
    if let Some(why) = app_state::export::size_refusal(size[0], size[1]) {
        return Err(why.to_owned());
    }
    if let Some(why) = refused(&inputs.job) {
        return Err(why.to_owned());
    }
    if config.follow_pinned {
        for placement in &mut inputs.placements {
            if matches!(placement.time, TimeMode::Pin(_)) {
                placement.time = TimeMode::Follow;
            }
        }
    }
    let drawing = drawn_board(&inputs, reader);
    let media = match config.output {
        Output::Picture => Media::Picture { hour: config.at.floor() as i32, fraction: config.at.fract(), hours_per_second: config.hours_per_second },
        Output::Video => Media::Video {
            schedule: ScheduleRequest { from_hour: config.from, to_hour: config.to, fps: config.fps.per_second(), hours_per_second: config.hours_per_second, skip_gaps: config.skip_gaps, cut_card_seconds: config.cut_card_seconds },
            quality: export_quality(config.quality),
            profile: inputs.profile,
            cap: None,
        },
        Output::Loop(_) => Media::Loop {
            schedule: loop_schedule(&config),
            profile: inputs.profile,
            seam: match config.seam {
                app_state::export::Seam::StartEqualsEnd => video_export::loops::Seam::StartEqualsEnd,
                app_state::export::Seam::PingPong => video_export::loops::Seam::PingPong,
            },
            encoding: loop_encoding(&config, None),
            limit: config.size_limit,
        },
    };
    Ok(Recipe { inputs, drawing, size, media })
}



fn country_at(countries: Option<&crate::header::Countries>, tag: &str, hour: i32) -> (String, Option<widget_core::Art>, bool) {
    let Some(entry) = countries.and_then(|countries| countries.by_tag(tag, hour)) else {
        return (tag.to_owned(), None, countries.is_none());
    };
    let name = entry.title();
    let art = entry.art.map(|handle| widget_core::Art { handle, short: Arc::from(tag) });
    (name, art, true)
}

fn content_of(inputs: &Inputs, page: app_state::layout::PageId, placements: &[Placement], reader: &crate::io::Reader) -> Content {
    let job = &inputs.job;
    let config = job.config;
    let start = match config.output {
        Output::Picture => config.at.floor() as i32,
        Output::Video | Output::Loop(_) => config.from,
    };
    let source = Source {
        follow: inputs.follow.clone(),
        player: inputs.player,
        countries: reader.countries(job.branch).ok(),
        memberships: placements.iter().any(|placement| crate::groups::wants(&inputs.catalogue, placement)).then(|| reader.groups(job.branch)),
        hour: start,
        extent: job.extent,
        game_start: reader.game_start(job.branch),
        pending: false,
    };
    let (effective_options, mut presentations, unavailable, waiting) = presented(&inputs.catalogue, placements, |placement| placement.reads.other_role(inputs.role).is_none().then_some(&source), false);
    with_icons(&mut presentations, placements, &inputs.icons);
    for (_, presentation) in presentations.iter_mut().filter(|(id, _)| crate::dashboard::stack_owner(**id).is_some()) {
        presentation.pane = true;
        presentation.icon = None;
        presentation.views = None;
    }
    let header = widget_core::Exported { title: config.header.title, country: config.header.country };
    let drill = match (&job.target, &job.framed.drill) {
        (Target::Widget(..), Some(drill)) if drill.drawn.is_none() => drill.path.clone(),
        _ => Vec::new(),
    };
    for presentation in presentations.values_mut() {
        presentation.exported = Some(header);
        presentation.footers = true;
        presentation.campaign.clone_from(&inputs.campaign);
        presentation.drill.clone_from(&drill);
    }
    Content {
        page,
        placements: placements.to_vec(),
        effective_options,
        presentations,
        unavailable,
        waiting,
        recording: job.recording.clone(),
        country_colours: inputs.country_colours.clone(),
        role: inputs.role,
        branch: job.branch,
        extent: job.extent,
        revision: 0,
        compared: Vec::new(),
    }
}

fn stacked(catalogue: &app_state::layout::Catalogue, placements: Vec<Placement>, mut rects: BTreeMap<PlacementId, Rect>, least: f32) -> (Vec<Placement>, BTreeMap<PlacementId, Rect>) {
    let mut panes = Vec::new();
    for placement in placements.iter().filter(|placement| placement.stack.len() > 1) {
        let Some(laid) = rects.get(&placement.id).and_then(|rect| app_base::stack::lay(&placement.stack, *rect, least)) else { continue };
        for (at, part) in laid.parts.iter().enumerate().skip(1) {
            let id = crate::dashboard::stacked(placement.id, at);
            let view = app_state::layout::ViewRef { kind: placement.view.kind.clone(), view: part.view.clone() };
            if let Some(pane) = crate::catalogue::stacked(catalogue, placement, &view, id) {
                rects.insert(id, part.rect);
                panes.push(pane);
            }
        }
    }
    (placements.into_iter().chain(panes).collect(), rects)
}

fn drawn_board(inputs: &Inputs, reader: &crate::io::Reader) -> Drawing {
    let job = &inputs.job;
    let laid = app_base::export_meta::laid(&inputs.theme, &inputs.catalogue, job);
    let place = |at: app_state::layout::Rect| Rect::new(at.x, at.y, at.x + at.w, at.y + at.h);
    let rects: BTreeMap<PlacementId, Rect> = laid.widgets.iter().map(|(id, at)| (*id, place(*at))).collect();
    let order = |placement: &Placement| laid.widgets.iter().position(|(id, _)| *id == placement.id);
    let mut placements: Vec<Placement> = inputs.placements.iter().filter(|placement| rects.contains_key(&placement.id)).cloned().collect();
    placements.sort_by_key(order);
    if job.map() && placements.is_empty() {
        return Drawing::Map(None);
    }
    let page = match &job.target {
        Target::Page(page) | Target::Widget(page, _) => page.clone(),
        Target::Map => app_state::layout::PageId(String::new()),
    };
    let (placements, rects) = stacked(&inputs.catalogue, placements, rects, stack_least(inputs) * laid.scale);
    let content = content_of(inputs, page, &placements, reader);
    match laid.map {
        Some(map) => Drawing::Map(Some(Box::new(Composed { content, rects, scale: laid.scale, map: place(map), stamp_left: laid.stamp_left }))),
        None => Drawing::Page { content: Box::new(content), rects, scale: laid.scale },
    }
}

fn time(mode: TimeMode) -> ParticipantTime {
    match mode {
        TimeMode::Follow => ParticipantTime::Follow,
        TimeMode::Campaign => ParticipantTime::WholeCampaign { resolved: None },
        TimeMode::Pin(hour) => ParticipantTime::Pin { windows: vec![(TRACK, PinSpec::NativeSourceHour(hour))] },
        TimeMode::Range { from, to } => ParticipantTime::Range(RangeSpec::SourceWindow(HourWindow { first: from, last: to })),
    }
}

pub fn plan(recipe: &Recipe, reader: &crate::io::Reader) -> Result<FramePlan, String> {
    let native = reader.native();
    let branch = recipe.inputs.job.branch;
    let line = native.reader().line(branch, native.choices()).map_err(|refused| format!("Couldn’t read the recording’s history {branch}: {refused}"))?;
    let tracks = vec![SourceTrack { id: TRACK, revision: native.reader().revision(), line, label: recipe.inputs.job.recording.0.clone(), offset: 0 }];
    let bound = |placement: PlacementKey, label: String, time: ParticipantTime| ParticipantBinding { placement, label, tracks: vec![TRACK], visible: true, policy: ViewWindowPolicy::Moment, time };
    let participants: Vec<ParticipantBinding> = match &recipe.drawing {
        Drawing::Page { content, .. } => content.placements.iter().map(|placement| bound(PlacementKey(u64::from(placement.id.0)), recipe.inputs.catalogue.title(placement).into_owned(), time(placement.time))).collect(),
        Drawing::Map(composed) => std::iter::once(bound(MAP, "Map".to_owned(), ParticipantTime::Follow))
            .chain(composed.iter().flat_map(|composed| composed.content.placements.iter().map(|placement| bound(PlacementKey(u64::from(placement.id.0)), recipe.inputs.catalogue.title(placement).into_owned(), time(placement.time)))))
            .collect(),
    };
    let coverage = match &recipe.inputs.job.target {
        _ if recipe.inputs.job.map() => CoverageScope::SingleWidget { placement: MAP },
        Target::Widget(_, placement) if matches!(&recipe.drawing, Drawing::Page { rects, .. } if rects.len() == 1 && rects.contains_key(placement)) => CoverageScope::SingleWidget { placement: PlacementKey(u64::from(placement.0)) },
        Target::Widget(..) | Target::Page(_) | Target::Map => CoverageScope::Page { fallback_tracks: vec![TRACK] },
    };
    let reduced_motion = recipe.inputs.reduced;
    let follow_pinned = recipe.inputs.job.config.follow_pinned;
    match &recipe.media {
        Media::Picture { hour, fraction, hours_per_second } => {
            FramePlan::build_still(StillPlanRequest { hour: *hour, fraction: *fraction, hours_per_second: *hours_per_second, reference_track: TRACK, coverage, tracks, participants, follow_pinned, reduced_motion })
        }
        Media::Video { schedule, profile, .. } | Media::Loop { schedule, profile, .. } => FramePlan::build_video(VideoPlanRequest { schedule: schedule.clone(), profile: *profile, reference_track: TRACK, coverage, tracks, participants, follow_pinned, reduced_motion }),
    }
    .map_err(|error| error.to_string())
}

fn output_summary(config: &app_state::export::ExportConfig, plan: &FramePlan) -> video_export::schedule::ScheduleSummary {
    let mut summary = plan.summary().schedule.clone();
    if matches!(config.output, Output::Loop(_)) && config.seam == app_state::export::Seam::PingPong {
        summary.total_frames = app_base::export_plan::loop_frames(summary.total_frames, config.seam);
        summary.output_seconds = summary.total_frames as f64 / f64::from(config.loop_fps);
        summary.cadence.suggested_hours_per_second = summary.cadence.suggested_hours_per_second.map(|speed| speed / 2.0);
    }
    summary
}

pub fn summary(job: &Job, reader: &crate::io::Reader) -> Result<video_export::schedule::ScheduleSummary, String> {
    let native = reader.native();
    let line = native.reader().line(job.branch, native.choices()).map_err(|refused| format!("Couldn’t read the recording’s history {}: {refused}", job.branch))?;
    let tracks = vec![SourceTrack { id: TRACK, revision: native.reader().revision(), line, label: job.recording.0.clone(), offset: 0 }];
    let participants = vec![ParticipantBinding { placement: MAP, label: String::new(), tracks: vec![TRACK], visible: true, policy: ViewWindowPolicy::Moment, time: ParticipantTime::Follow }];
    let config = job.config;
    let schedule = match config.output {
        Output::Loop(_) => loop_schedule(&config),
        Output::Video | Output::Picture => ScheduleRequest { from_hour: config.from, to_hour: config.to, fps: config.fps.per_second(), hours_per_second: config.hours_per_second, skip_gaps: config.skip_gaps, cut_card_seconds: config.cut_card_seconds },
    };
    let request = VideoPlanRequest { schedule, profile: ValidationProfile::Gui, reference_track: TRACK, coverage: CoverageScope::SingleWidget { placement: MAP }, tracks, participants, follow_pinned: false, reduced_motion: false };
    FramePlan::build_video(request).map(|plan| output_summary(&config, &plan)).map_err(|error| error.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Read,
    Capture,
    Encode,
}

pub trait Watch: Send {
    fn note(&mut self, _line: &str) {}
    fn progress(&mut self, _progress: Progress) {}
    fn at(&mut self, _stage: Stage, _frame: u64) {}
    fn accepted(&mut self, _key: &FrameKey, _raw: &[u8]) {}
}

pub struct Quiet;

impl Watch for Quiet {}

pub struct Told;

impl Watch for Told {
    fn note(&mut self, line: &str) {
        eprintln!("{line}");
    }

    fn progress(&mut self, progress: Progress) {
        let phase = match progress.phase {
            Phase::Preparing => "preparing",
            Phase::Rendering => "rendering",
            Phase::Finalising => "finalising",
        };
        eprintln!("{phase}: frame {} of {}, hour {}", progress.frame, progress.frames, progress.hour);
    }
}

#[derive(Clone, Default)]
pub struct Control {
    stop: Arc<AtomicBool>,
    encoder: EncoderControl,
    test_encoders: Arc<Mutex<Vec<EncoderControl>>>,
    started: Arc<Mutex<Option<Started>>>,
    spent: Arc<Spent>,
    reading: Arc<Mutex<Option<Generation>>>,
}

impl Control {
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
        self.close_encoders();
        if let Some(generation) = self.reading.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            generation.move_to(u64::MAX);
        }
    }

    fn close_encoders(&self) {
        self.encoder.terminate();
        self.test_encoders.lock().unwrap_or_else(PoisonError::into_inner).iter().for_each(EncoderControl::terminate);
    }

    fn test_encoder(&self) -> EncoderControl {
        let encoder = EncoderControl::new();
        self.test_encoders.lock().unwrap_or_else(PoisonError::into_inner).push(encoder.clone());
        if self.cancelled() || self.encoder.is_terminated() {
            encoder.terminate();
        }
        encoder
    }

    pub fn cancelled(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn check(&self) -> Result<(), Stopped> {
        if self.cancelled() { Err(Stopped::Cancelled) } else { Ok(()) }
    }

    fn read<T>(&self, generation: &Generation, read: impl FnOnce() -> T) -> Result<T, Stopped> {
        let mut reading = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        self.check()?;
        *reading = Some(generation.clone());
        drop(reading);
        let answer = read();
        *self.reading.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.check()?;
        Ok(answer)
    }

    fn stopped(&self, why: impl Into<String>) -> Stopped {
        self.faulted(Fault::Export, why)
    }

    fn faulted(&self, fault: Fault, why: impl Into<String>) -> Stopped {
        if self.cancelled() { Stopped::Cancelled } else { Stopped::Failed { why: why.into(), fault, partial: None } }
    }
}

pub struct Device {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub format: wgpu::TextureFormat,
    pub map: viewer::embed::Gpu,
}

impl Device {
    pub fn of(gpu: &crate::gpu::Gpu) -> Self {
        Device { device: gpu.device().clone(), queue: gpu.queue().clone(), format: gpu.format, map: gpu.map.clone() }
    }
}

pub struct Held {
    stage: MediaStage,
    through: i32,
    expect: mp4_boxes::MediaExpectation,
}

impl Held {
    pub fn through(&self) -> i32 {
        self.through
    }

    pub fn publish(self, published: &Published) -> Result<MediaPublished, String> {
        let destination = self.stage.destination().to_owned();
        let stem = destination.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let preferred = destination.with_file_name(format!("{stem} (partial through hour {}).mp4", self.through));
        let expect = self.expect;
        self.stage.publish_partial(published, &preferred, |path| mp4_boxes::verify_media(path, &expect).map(drop))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fault {
    #[default]
    Export,
    Gpu,
    Encoder,
    HourOutside,
    Target,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub fault: Fault,
    pub why: String,
}

impl Unfinished {
    fn new(fault: Fault, why: impl Into<String>) -> Self {
        Unfinished { fault, why: why.into() }
    }
}

impl From<String> for Unfinished {
    fn from(why: String) -> Self {
        Unfinished::new(Fault::Export, why)
    }
}

impl From<&str> for Unfinished {
    fn from(why: &str) -> Self {
        Unfinished::new(Fault::Export, why)
    }
}

impl From<Stopped> for Unfinished {
    fn from(stopped: Stopped) -> Self {
        match stopped {
            Stopped::Cancelled => Unfinished::new(Fault::Export, CANCELLED),
            Stopped::Failed { why, fault, .. } => Unfinished { fault, why },
        }
    }
}

pub enum Stopped {
    Cancelled,
    Failed { why: String, fault: Fault, partial: Option<Box<Held>> },
}

impl Stopped {
    fn failed(why: impl Into<String>) -> Self {
        Stopped::Failed { why: why.into(), fault: Fault::Export, partial: None }
    }

    pub fn why(&self) -> String {
        match self {
            Stopped::Cancelled => CANCELLED.to_owned(),
            Stopped::Failed { why, .. } => why.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub path: PathBuf,
    pub size: [u32; 2],
    pub fps: Option<u32>,
    pub frames: u64,
    pub samples: Option<u64>,
    pub warnings: Vec<String>,
    pub left_out: Vec<String>,
    pub backend: Option<String>,
}

pub struct Run<'a> {
    pub recipe: &'a Recipe,
    pub reader: &'a crate::io::Reader,
    pub device: &'a Device,
    pub text: Arc<TextSystem>,
    pub art: Option<Arc<dyn Loader>>,
    pub published: &'a Published,
    pub worker: Option<WorkerCommand>,
    pub control: &'a Control,
    pub work: Work,
}

enum Subject {
    Page(Box<Page>),
    Map(Box<map::Map>, Option<Box<Page>>),
}

struct Painter {
    subject: Subject,
    target: RenderTarget,
    layout: DrawLayout,
    date_stamp: bool,
    stamp: Option<stamp::Stamp>,
}

impl Painter {
    fn finished_warnings(&self, mut warnings: Vec<String>) -> Vec<String> {
        let notes = match &self.subject {
            Subject::Map(map, page) => map.notes().into_iter().chain(page.iter().flat_map(|page| page.notes())).collect(),
            Subject::Page(page) => page.notes(),
        };
        for note in notes {
            if !warnings.contains(&note) {
                warnings.push(note);
            }
        }
        warnings
    }
}

impl Painter {
    fn new(run: &Run<'_>, plan: &FramePlan) -> Result<Self, String> {
        Self::new_with_usage(run, plan, wgpu::TextureUsages::empty(), None)
    }

    fn new_with_usage(run: &Run<'_>, plan: &FramePlan, usage: wgpu::TextureUsages, loaded: Option<map::Surface>) -> Result<Self, String> {
        let (subject, left) = match &run.recipe.drawing {
            Drawing::Page { content, rects, scale } => (Subject::Page(Box::new(Page::new(run, content, rects, *scale)?)), false),
            Drawing::Map(composed) => {
                let widgets = composed.as_ref().map(|composed| Page::new(run, &composed.content, &composed.rects, composed.scale).map(Box::new)).transpose()?;
                let region = composed.as_ref().map(|composed| composed.map);
                (Subject::Map(Box::new(map::Map::new(run, region, loaded)?), widgets), composed.as_ref().is_some_and(|composed| composed.stamp_left))
            }
        };
        let device = run.device;
        let target = RenderTarget::new(&device.device, run.recipe.size, device.format, usage).map_err(|error| format!("{error:?}"))?;
        let layout = DrawLayout::screen(run.recipe.size, 1.0).map_err(|error| format!("{error:?}"))?;
        let config = &run.recipe.inputs.job.config;
        let stamp = (config.date_stamp || plan.is_still() || !plan.axis_gaps().is_empty())
            .then(|| stamp::Stamp::new(device, Arc::clone(&run.text), &run.recipe.inputs.theme, run.recipe.size, (stamp_scale(config, run.recipe.size), left)))
            .transpose()?;
        Ok(Painter { subject, target, layout, date_stamp: config.date_stamp, stamp })
    }

    fn settle(&mut self, frame: &PlannedFrame, run: &Run<'_>, watch: &mut dyn Watch) -> Result<(), Stopped> {
        run.control.check()?;
        if self.date_stamp || is_card(frame.key) {
            let stamp = self.stamp.as_mut().ok_or_else(|| Stopped::failed(UNSETTLED))?;
            stamp.settle(&frame.scheduled.kind, &run.text).map_err(Stopped::failed)?;
        }
        if is_card(frame.key) {
            return Ok(());
        }
        match &mut self.subject {
            Subject::Page(page) => page.settle(frame, run, watch)?,
            Subject::Map(map, widgets) => {
                map.settle(frame, &run.text, run.control, watch)?;
                if let Some(widgets) = widgets {
                    let mut own = frame.clone();
                    own.participants.retain(|planned| planned.placement != map::MAP);
                    widgets.settle(&own, run, watch)?;
                }
            }
        }
        Ok(())
    }

    fn frames_ahead(&self) -> usize {
        match &self.subject {
            Subject::Page(_) | Subject::Map(_, Some(_)) => ahead::frames(),
            Subject::Map(_, None) => 0,
        }
    }

    fn look_ahead(&mut self, frame: &PlannedFrame, coming: &VecDeque<PlannedFrame>) {
        if let Subject::Page(page) | Subject::Map(_, Some(page)) = &mut self.subject
            && !is_card(frame.key)
        {
            page.look_ahead(frame, coming);
        }
    }

    fn draw(&mut self, device: &Device, key: FrameKey, slot: Option<&mut ReadbackSlot>) -> Result<(), String> {
        let target = DrawTarget { texture: self.target.texture(), layout: self.layout, frame: key };
        let tokens = match &self.subject {
            Subject::Page(page) => &page.tokens,
            Subject::Map(map, _) => &map.tokens,
        };
        let mut passes = DrawPasses { canvas_clear: Some(scene_controls::paint::canvas(tokens)), ..DrawPasses::default() };
        if !is_card(key) {
            match &mut self.subject {
                Subject::Page(page) => page.layers(&mut passes, true),
                Subject::Map(map, widgets) => {
                    map.layers(&mut passes)?;
                    if let Some(widgets) = widgets {
                        widgets.layers(&mut passes, false);
                    }
                }
            }
        }
        if self.date_stamp || is_card(key) {
            self.stamp.as_mut().ok_or(UNSETTLED)?.layers(&mut passes);
        }
        match slot {
            Some(slot) => draw_and_submit_readback(&device.device, &device.queue, &target, passes, slot).map(drop),
            None => draw_frame(&device.device, &device.queue, &target, passes).map(drop),
        }
        .map_err(|error| format!("{error:?}"))
    }
}

fn is_card(key: FrameKey) -> bool {
    matches!(key.kind, FrameKeyKind::GapCard | FrameKeyKind::SkipCutCard)
}

struct CountryBinding {
    index: usize,
    group: bool,
    valid: Option<(i32, i32)>,
}

struct FrameCountries {
    content: Content,
    rects: BTreeMap<PlacementId, Rect>,
    memberships: Option<crate::groups::Held>,
    countries: Option<Arc<crate::header::Countries>>,
    follow: Follow,
    player: Option<u32>,
    bindings: Vec<CountryBinding>,
}

impl FrameCountries {
    fn new(
        catalogue: &Catalogue,
        content: &Content,
        rects: &BTreeMap<PlacementId, Rect>,
        countries: Option<Arc<crate::header::Countries>>,
        follow: Follow,
        player: Option<u32>,
        memberships: impl FnOnce() -> crate::groups::Held,
    ) -> Option<Self> {
        let mut bindings = Vec::new();
        for (index, placement) in content.placements.iter().enumerate() {
            if !rects.contains_key(&placement.id) || catalogue.unavailable(placement).is_some() {
                continue;
            }
            let group = crate::groups::wants(catalogue, placement);
            let chip = content.presentations.get(&placement.id).is_some_and(|presentation| presentation.country.is_some());
            if group || chip || catalogue.follows_header(placement) {
                bindings.push(CountryBinding { index, group, valid: None });
            }
        }
        if bindings.is_empty() {
            return None;
        }
        let memberships = bindings.iter().any(|binding| binding.group).then(memberships);
        Some(Self { content: content.clone(), rects: rects.clone(), memberships, countries, follow, player, bindings })
    }

    fn update(&mut self, catalogue: &Catalogue, frame: &PlannedFrame) -> bool {
        use video_plan::frame_plan::ParticipantState;

        let mut changed = false;
        let countries = self.countries.as_deref();
        let mut shared_range = None;
        for binding in &mut self.bindings {
            let placement = &self.content.placements[binding.index];
            let id = placement.id;
            let Some(participant) = frame.participant(PlacementKey(u64::from(id.0))) else { continue };
            let hour = match &participant.state {
                ParticipantState::Ready(sample) => sample.source_hour,
                ParticipantState::Absent(absent) => absent.source_hour,
            };
            let covers = |(first, last)| first <= hour && hour <= last;
            if binding.valid.is_some_and(covers) {
                continue;
            }
            binding.valid = if binding.group {
                Some((hour, hour))
            } else {
                if !shared_range.is_some_and(covers) {
                    shared_range = Some(countries.map_or((i32::MIN, i32::MAX), |table| table.valid_range(hour)));
                }
                shared_range
            };
            let (followed, player) = self.follow.resolved(self.player, countries, hour);
            let effective = catalogue.effective_options(placement, followed, player);
            let options = self.content.effective_options.entry(id).or_insert_with(|| placement.options.clone());
            match crate::groups::resolve(catalogue, placement, effective, self.memberships.as_ref(), hour) {
                crate::groups::Resolved::Options(next) => {
                    changed |= self.content.unavailable.remove(&id).is_some();
                    if *options != next {
                        *options = next;
                        changed = true;
                    }
                }
                crate::groups::Resolved::Without(why) => {
                    if self.content.unavailable.get(&id) != Some(&why) {
                        self.content.unavailable.insert(id, why);
                        changed = true;
                    }
                }
                crate::groups::Resolved::Waiting => unreachable!("the export has already read group membership"),
            }
            if let Some(presentation) = self.content.presentations.get_mut(&id) {
                let lookup = |tag: &str| country_at(countries, tag, hour);
                let chip = country_chip(catalogue, placement, followed, player, &lookup, self.memberships.as_ref(), hour);
                if presentation.country != chip {
                    presentation.country = chip;
                    changed = true;
                }
            }
        }
        changed
    }
}

struct Page {
    page: ExactPage,
    tiles: Vec<map::Surface>,
    countries: Option<FrameCountries>,
    renderer: Renderer,
    tokens: Tokens,
    styles: FamilyStyles,
    art: Art,
    loader: Option<Arc<dyn Loader>>,
    data: Option<(PathBuf, u32)>,
    live: Arc<Live>,
    ahead: ahead::Ahead,
    asked: Vec<Question>,
    header: app_state::export::Header,
}

pub fn withheld(header: &app_state::export::Header) -> Vec<&'static str> {
    [(!header.path).then_some(widget_core::frame::FOOT_PATH), (!header.total).then_some(widget_core::frame::FOOT_TOTAL)].into_iter().flatten().collect()
}

pub fn page_renderer(device: &Device, text: &Arc<TextSystem>, tokens: &Tokens, (backdrop, scale): (&crate::style::PageGround, f32)) -> Result<Renderer, String> {
    let mut renderer = Renderer::new(&device.device, device.format, RendererOptions::default(), Arc::clone(text)).map_err(|error| crate::gpu::unstarted(&error))?;
    renderer.set_backdrop(backdrop.spec(tokens, scale));
    renderer.set_faces(&tokens.lens);
    renderer.set_tier(GlassTier::Full);
    crate::gpu::load_ramps(&mut renderer, tokens);
    Ok(renderer)
}

impl Page {
    fn notes(&self) -> Vec<String> {
        self.tiles.iter().flat_map(map::Surface::notes).collect()
    }

    fn new(run: &Run<'_>, content: &Content, rects: &BTreeMap<PlacementId, Rect>, scale: f32) -> Result<Self, String> {
        let native = run.reader.native();
        let live = native.live(run.recipe.inputs.job.branch)?;
        let factor = scale;
        let scale = Scale::new(scale).map_err(|_| "The export's scale is not usable")?;
        let tokens = Tokens::resolve(&run.recipe.inputs.theme, scale);
        let styles = tokens.styles();
        let device = run.device;
        let mut renderer = page_renderer(device, &run.text, &tokens, (&run.recipe.inputs.backdrop, factor))?;
        let mut page = ExactPage::of(content, rects, &mut renderer)?;
        let inputs = &run.recipe.inputs;
        let countries = FrameCountries::new(&inputs.catalogue, content, rects, run.reader.countries(content.branch).ok(), inputs.follow.clone(), inputs.player, || run.reader.groups(content.branch));
        let mut art = Art::default();
        let installed = run.art.as_ref().map(|_| PathBuf::new());
        art.show(Some(Set { recording: run.reader.path(), game: installed.clone(), user: installed }));
        if let Some(loader) = run.art.clone() {
            let token = art.token();
            art.reply(ArtDone::Read { token, result: Ok(loader), cpu_ns: 0 }, &mut renderer, &device.queue);
        }
        let header = run.recipe.inputs.job.config.header;
        let withheld = withheld(&header);
        let cx = widget_core::Ctx::new(&tokens, &styles, &*run.text, 1).with_art(&art).withholding(&withheld);
        let [width, height] = run.recipe.size;
        let canvas = Rect::new(0.0, 0.0, width as f32, height as f32);
        let mut tiles = Vec::new();
        for placement in content.placements.iter().filter(|placement| crate::dashboard::map_tile(content, placement)) {
            let Some(rect) = rects.get(&placement.id).filter(|rect| rect.intersects(&canvas)) else { continue };
            let key = PlacementKey(u64::from(placement.id.0));
            let panel = page.map_panel(key)?;
            panel.set_body(widget_core::body::Body::Picture);
            panel.rebuild(&cx, scene_marks::Fades::NONE);
            let body = panel.picture_rect().ok_or("The campaign map has no picture area")?.translate(rect.x0, rect.y0).round();
            if body.is_empty() {
                return Err("The campaign map is too small to draw at this export size".to_owned());
            }
            if body.intersects(&canvas) {
                tiles.push(map::Surface::tile(run, key, body, &tokens, &styles)?);
            }
        }
        Ok(Page { page, tiles, countries, renderer, tokens, styles, art, loader: run.art.clone(), data: run.recipe.inputs.data.clone().map(|data| (data, device.device.limits().max_texture_dimension_2d)), ahead: ahead::Ahead::new(Arc::clone(&live), run.work.generation, run.control), asked: Vec::new(), live, header })
    }

    fn ask(&mut self, questions: Vec<Question>, generation: u64, control: &Control) -> Result<(), Stopped> {
        if questions.is_empty() {
            return Ok(());
        }
        self.asked.extend(questions.iter().cloned());
        let (mut answered, unanswered) = self.ahead.answered(questions, control)?;
        if !unanswered.is_empty() {
            let held = Generation::new(generation);
            let replies: Vec<Reply> = control.read(&held, || self.live.ask(&unanswered, &held))?;
            answered.extend(unanswered.into_iter().zip(replies));
        }
        for (question, reply) in answered {
            self.page.answer(&question, reply).map_err(|rejected| Stopped::failed(format!("A reply did not fit its question: {rejected:?}")))?;
        }
        Ok(())
    }

    fn load_art(&mut self, queue: &wgpu::Queue) -> bool {
        let before = self.art.placeholders;
        let handles = self.art.wanted(self.page.wanted_art());
        self.art.register(&mut self.renderer, queue);
        let any = !handles.is_empty() || self.art.placeholders != before;
        for (handle, size) in handles {
            let result = match (&self.data, crate::art::stored_name(&handle)) {
                (Some((data, largest)), Some(_)) => crate::art::load(None, (data, *largest), &handle, size),
                _ => match &self.loader {
                    Some(loader) => crate::art::dispatch(&**loader, &handle, size),
                    None => Err(dashboard_base::flags::Unavailable::new(self.art.trouble().unwrap_or_else(|| crate::header::NO_FLAG.to_owned()))),
                },
            };
            let token = self.art.token();
            self.art.reply(ArtDone::Loaded { token, handle, size, result, cpu_ns: 0 }, &mut self.renderer, queue);
        }
        any
    }

    fn settle(&mut self, frame: &PlannedFrame, run: &Run<'_>, watch: &mut dyn Watch) -> Result<(), Stopped> {
        let (text, queue, control) = (&*run.text, &run.device.queue, run.control);
        watch.at(Stage::Read, frame.key.frame_index);
        control.check()?;
        self.asked.clear();
        if let Some(countries) = &mut self.countries
            && countries.update(&run.recipe.inputs.catalogue, frame)
        {
            self.page.arrange(&countries.content, &countries.rects, &mut self.renderer).map_err(Stopped::failed)?;
        }
        let questions = self.page.begin(frame);
        self.ask(questions, frame.key.generation, control)?;
        for tile in &mut self.tiles {
            let body = tile.settle(frame, control)?;
            self.page.map_panel(tile.placement).map_err(Stopped::failed)?.set_body(body);
        }
        let mut idle = 0;
        let mut last: Vec<Waiting> = Vec::new();
        loop {
            control.check()?;
            let withheld = withheld(&self.header);
            let cx = widget_core::Ctx::new(&self.tokens, &self.styles, text, 1).with_art(&self.art).withholding(&withheld);
            match self.page.ready(&frame.key, &cx, &mut self.renderer) {
                Readiness::Ready(_) => return Ok(()),
                Readiness::Failed(failed) => return Err(Stopped::failed(failed.iter().map(|failed| failed.name.clone()).collect::<Vec<_>>().join("; "))),
                Readiness::Cancelled => return Err(Stopped::Cancelled),
                Readiness::Waiting(waiting) => {
                    let asked = self.page.questions();
                    let moved = !asked.is_empty();
                    self.ask(asked, frame.key.generation, control)?;
                    let loaded = self.load_art(queue);
                    idle = if moved || loaded || waiting != last { 0 } else { idle + 1 };
                    if idle >= IDLE_TURNS {
                        return Err(Stopped::failed(format!("{STUCK}: {waiting:?}")));
                    }
                    last = waiting;
                }
            }
        }
    }

    fn look_ahead(&mut self, frame: &PlannedFrame, coming: &VecDeque<PlannedFrame>) {
        if !self.asked.is_empty() {
            self.ahead.learn(frame, std::mem::take(&mut self.asked));
        }
        self.ahead.look(frame, coming);
    }

    fn layers<'a>(&'a mut self, passes: &mut DrawPasses<'a>, backdrop: bool) {
        let only = (!backdrop).then(|| self.page.widget_ids());
        passes.layers.push(Layer::Scene { renderer: passes.renderers.len(), backdrop, only, clip: None });
        passes.renderers.push(&mut self.renderer);
        for tile in &mut self.tiles {
            if matches!(self.page.body(tile.placement.0), Some(widget_core::body::Body::Picture)) {
                passes.layers.push(tile.layer());
            }
        }
    }
}

fn wake() -> Arc<dyn Fn() + Send + Sync> {
    Arc::new(|| {})
}

fn unpacked(target: &RenderTarget, bytes: &[u8]) -> Result<Vec<u8>, Stopped> {
    let mut rgba = Vec::new();
    Rgba8Layout::checked(target.size()).and_then(|layout| unpack_rgba8(bytes, layout, target.format(), &mut rgba)).map_err(|error| Stopped::failed(format!("{error:?}")))?;
    Ok(rgba)
}

fn rgba(painter: &mut Painter, device: &Device, key: FrameKey, control: &Control, watch: &mut dyn Watch) -> Result<Vec<u8>, Stopped> {
    let mut slot = ReadbackSlot::for_rgba8(&device.device, painter.target.size(), wake()).map_err(|error| Stopped::failed(format!("{error:?}")))?;
    control.spent.time(Part::Draw, || painter.draw(device, key, Some(&mut slot))).map_err(Stopped::failed)?;
    watch.at(Stage::Capture, key.frame_index);
    pipeline::read(&mut slot, &device.device, control, key, |bytes| unpacked(&painter.target, bytes))
}

pub struct Previewed {
    pub shot: app_capture::Shot,
    pub hour: i32,
    pub counts: (u64, f64),
    pub bands: Vec<app_base::ui_types::Band>,
}

pub fn preview(run: &Run<'_>, target: PreviewTarget) -> Result<app_capture::Shot, String> {
    previewed(run, target).map(|previewed| previewed.shot)
}

pub fn need(run: &Run<'_>) -> Result<app_base::export_plan::Need, String> {
    limit::need(run, &mut Quiet).map_err(|stopped| stopped.why())
}

pub fn ground_of(reader: &crate::io::Reader, branch: u64, hour: i32, camera: &app_state::export::CameraSpec, provinces: &video_export::follow::Provinces) -> Result<([f32; 4], bool), String> {
    let native = reader.native();
    let frames = playback_frames::Frames::new(native.reader(), native.choices().clone());
    follow::at(&frames, branch, hour, camera, provinces).map(|(bounds, front)| ([bounds.min[0], bounds.min[1], bounds.max[0], bounds.max[1]], front))
}

pub fn units_of(reader: &crate::io::Reader, branch: u64, slot: u32, from: i32, to: i32) -> Vec<app_base::ui_types::UnitChoice> {
    let native = reader.native();
    let frames = playback_frames::Frames::new(native.reader(), native.choices().clone());
    follow::units(&frames, branch, &follow::unit_hours(from, to), slot)
}

pub struct PreviewTexture {
    pub texture: wgpu::Texture,
    pub size: [u32; 2],
    pub hour: i32,
    pub counts: (u64, f64),
    pub bands: Vec<app_base::ui_types::Band>,
    pub place: Option<app_state::map::Place>,
    pub facts: Vec<crate::dashboard::Facts>,
}

#[derive(PartialEq)]
pub(crate) struct PreviewKey {
    recording: app_state::session::RecordingId,
    branch: u64,
    extent: playback_clock::Extent,
    target: Target,
    reader_ptr: usize,
    output: Output,
    from: i32,
    to: i32,
    hours_per_second_bits: u64,
    skip_gaps: bool,
    cut_card_bits: u64,
    width: u32,
    height: u32,
    fps: app_state::export::Fps,
    loop_fps: u32,
    seam: app_state::export::Seam,
    date_stamp: bool,
    follow_pinned: bool,
    header: app_state::export::Header,
    shape: app_state::export::Shape,
    interface: app_state::export::InterfaceScale,
    viewport: Option<[u32; 2]>,
    projection_scale_bits: Option<u32>,
    drill: Option<app_state::export::Drill>,
    map_options: app_state::map::ViewerOptions,
    camera_mode: app_state::export::CameraMode,
    camera_follow: app_state::export::FollowTarget,
    camera_country: Option<String>,
    camera_country_slot: Option<u32>,
    camera_unit: Option<app_state::export::UnitRef>,
    camera_zoom_bits: u32,
    board: Board,
    theme: Theme,
    reduced: bool,
    follow: Follow,
    player: Option<u32>,
    role: Option<Role>,
    campaign: Option<String>,
    country_colours: Option<views::CountryColours>,
    placements: Vec<Placement>,
    game: Option<PathBuf>,
    user: Option<PathBuf>,
    map_settings: dashboard_core::protocol::ResolvedMapSettings,
    backdrop: (bool, Option<(String, [u32; 2], usize, u32, u32)>),
}

impl PreviewKey {
    fn loads_same_map(&self, other: &Self) -> bool {
        let made = |key: &Self| (key.branch, key.reader_ptr, map::graphics([key.width, key.height], key.map_settings.graphics));
        made(self) == made(other) && self.recording == other.recording && self.game == other.game && self.user == other.user && self.map_settings == other.map_settings
    }

    pub(crate) fn of(inputs: &Inputs, reader: &Arc<crate::io::Reader>) -> Self {
        let job = &inputs.job;
        let config = job.config;
        let camera = &job.framed.camera;
        Self {
            recording: job.recording.clone(),
            branch: job.branch,
            extent: job.extent,
            target: job.target.clone(),
            reader_ptr: Arc::as_ptr(reader) as usize,
            output: config.output,
            from: config.from,
            to: config.to,
            hours_per_second_bits: config.hours_per_second.to_bits(),
            skip_gaps: config.skip_gaps,
            cut_card_bits: config.cut_card_seconds.to_bits(),
            width: config.width,
            height: config.height,
            fps: config.fps,
            loop_fps: config.loop_fps,
            seam: config.seam,
            date_stamp: config.date_stamp,
            follow_pinned: config.follow_pinned,
            header: config.header,
            shape: config.shape,
            interface: config.interface,
            viewport: job.framed.viewport,
            projection_scale_bits: job.framed.projection_scale.map(f32::to_bits),
            drill: job.framed.drill.clone(),
            map_options: (*job.framed.map).clone(),
            camera_mode: camera.mode,
            camera_follow: camera.follow,
            camera_country: camera.country.clone(),
            camera_country_slot: camera.country_slot,
            camera_unit: camera.unit,
            camera_zoom_bits: camera.zoom.to_bits(),
            board: (*job.framed.board).clone(),
            theme: inputs.theme.clone(),
            reduced: inputs.reduced,
            follow: inputs.follow.clone(),
            player: inputs.player,
            role: inputs.role,
            campaign: inputs.campaign.clone(),
            country_colours: inputs.country_colours.clone(),
            placements: inputs.placements.clone(),
            game: inputs.game.clone(),
            user: inputs.user.clone(),
            map_settings: inputs.map.clone(),
            backdrop: (inputs.backdrop.lit, inputs.backdrop.image.as_ref().map(|b| (b.name.clone(), b.size, b.rgba.as_ptr() as usize, b.dim.to_bits(), b.blur.to_bits()))),
        }
    }
}

pub(crate) struct PreviewSession {
    key: PreviewKey,
    generation: u64,
    recipe: Recipe,
    plan: FramePlan,
    painter: Painter,
    swap: RenderTarget,
    reader: Arc<crate::io::Reader>,
    device: Device,
    text: Arc<TextSystem>,
    art: Option<Arc<dyn Loader>>,
    published: Arc<Published>,
    counts: (u64, f64),
    output_seconds: f64,
}

impl PreviewSession {
    #[expect(clippy::too_many_arguments, reason = "preview session keeps the persistent export painter inputs for instant scrubbing")]
    fn new(
        key: PreviewKey,
        inputs: Inputs,
        reader: Arc<crate::io::Reader>,
        device: Device,
        text: Arc<TextSystem>,
        art: Option<Arc<dyn Loader>>,
        published: Arc<Published>,
        control: &Control,
        work: Work,
        loaded: Option<map::Surface>,
    ) -> Result<Self, String> {
        Spent::begin_load();
        let recipe = freeze(inputs, &reader)?;
        let frame_plan = plan(&recipe, &reader)?;
        let summary = output_summary(&recipe.inputs.job.config, &frame_plan);
        let counts = (summary.total_frames, summary.output_seconds);
        let output_seconds = match &recipe.media {
            Media::Loop { schedule, .. } | Media::Video { schedule, .. } => f64::from(schedule.to_hour - schedule.from_hour) / schedule.hours_per_second.max(f64::MIN_POSITIVE),
            Media::Picture { .. } => 0.0,
        };
        let run = Run { recipe: &recipe, reader: &reader, device: &device, text: Arc::clone(&text), art: art.clone(), published: &published, worker: None, control, work };
        let painter = control.spent.time(Part::Painter, || Painter::new_with_usage(&run, &frame_plan, wgpu::TextureUsages::TEXTURE_BINDING, loaded))?;
        let swap = RenderTarget::new(&device.device, recipe.size, device.format, wgpu::TextureUsages::TEXTURE_BINDING).map_err(|error| format!("{error:?}"))?;
        Ok(Self { key, generation: work.generation, recipe, plan: frame_plan, painter, swap, reader, device, text, art, published, counts, output_seconds })
    }

    pub(crate) fn matches(&self, key: &PreviewKey) -> bool {
        self.key == *key
    }

    fn into_loaded_map(self, key: &PreviewKey) -> Option<map::Surface> {
        match self.painter.subject {
            Subject::Map(map, _) if self.key.loads_same_map(key) => Some(map.into_surface()),
            _ => None,
        }
    }

    pub(crate) fn update_dynamic(&mut self, job: &Job) {
        self.recipe.inputs.job = job.clone();
        if let Media::Picture { hour, fraction, .. } = &mut self.recipe.media {
            *hour = job.config.at.floor() as i32;
            *fraction = job.config.at.fract();
        }
        if let Subject::Map(map, _) = &mut self.painter.subject {
            map.sync_camera(job, self.output_seconds);
        }
    }

    pub(crate) fn render(&mut self, hour: i32, work: Work, control: &Control) -> Result<PreviewTexture, String> {
        let work = Work { job: work.job, generation: self.generation };
        let frame = self.plan.preview_frame(PreviewTarget::AxisHour(hour), work).map_err(|error| error.to_string())?;
        let run = Run {
            recipe: &self.recipe,
            reader: &self.reader,
            device: &self.device,
            text: Arc::clone(&self.text),
            art: self.art.clone(),
            published: &self.published,
            worker: None,
            control,
            work,
        };
        control.spent.time(Part::State, || self.painter.settle(&frame, &run, &mut Quiet)).map_err(|stopped| stopped.why())?;
        std::mem::swap(&mut self.painter.target, &mut self.swap);
        control.spent.time(Part::Draw, || self.painter.draw(&self.device, frame.key, None))?;
        control.spent.told();
        let bands = match &self.painter.subject {
            Subject::Map(map, _) => map.follow.as_ref().and_then(|follow| follow.followed.as_ref()).map(follow::bands).unwrap_or_default(),
            Subject::Page(_) => Vec::new(),
        };
        let place = match &self.painter.subject {
            Subject::Map(map, _) => map.place(),
            Subject::Page(_) => None,
        };
        let facts = match &self.painter.subject {
            Subject::Map(_, Some(page)) | Subject::Page(page) => page.page.facts(),
            Subject::Map(_, None) => Vec::new(),
        };
        Ok(PreviewTexture {
            texture: self.painter.target.texture().clone(),
            size: self.recipe.size,
            hour: frame.key.axis_hour.ok_or(EMPTY)?,
            counts: self.counts,
            bands,
            place,
            facts,
        })
    }
}

pub fn previewed(run: &Run<'_>, target: PreviewTarget) -> Result<Previewed, String> {
    let plan = plan(run.recipe, run.reader)?;
    let mut painter = Painter::new(run, &plan)?;
    let frame = plan.preview_frame(target, run.work).map_err(|error| error.to_string())?;
    painter.settle(&frame, run, &mut Quiet).map_err(|stopped| stopped.why())?;
    let key = frame.key;
    let pixels = rgba(&mut painter, run.device, key, run.control, &mut Quiet).map_err(|stopped| stopped.why())?;
    let bands = match &painter.subject {
        Subject::Map(map, _) => map.follow.as_ref().and_then(|follow| follow.followed.as_ref()).map(follow::bands).unwrap_or_default(),
        Subject::Page(_) => Vec::new(),
    };
    let summary = output_summary(&run.recipe.inputs.job.config, &plan);
    Ok(Previewed {
        shot: app_capture::Shot { width: run.recipe.size[0], height: run.recipe.size[1], rgba: pixels },
        hour: key.axis_hour.ok_or(EMPTY)?,
        counts: (summary.total_frames, summary.output_seconds),
        bands,
    })
}

pub fn run(run: &Run<'_>, watch: &mut dyn Watch) -> Result<Finished, Stopped> {
    run.control.check()?;
    admitted_as_asked(run.recipe).map_err(|why| run.control.stopped(why))?;
    match limit::planned(run, watch)? {
        Some(recipe) => drawn(&Run { recipe: &recipe, reader: run.reader, device: run.device, text: Arc::clone(&run.text), art: run.art.clone(), published: run.published, worker: run.worker.clone(), control: run.control, work: run.work }, watch),
        None => drawn(run, watch),
    }
}

fn drawn(run: &Run<'_>, watch: &mut dyn Watch) -> Result<Finished, Stopped> {
    let plan = plan(run.recipe, run.reader).map_err(Stopped::failed)?;
    let frames = u32::try_from(plan.summary().schedule.total_frames).unwrap_or(u32::MAX);
    watch.progress(Progress { frame: 0, frames, hour: run.recipe.inputs.job.config.first_hour(), phase: Phase::Preparing });
    run.control.check()?;
    let admitted = admission::admit(&ask(run.recipe)).map_err(|why| run.control.stopped(why))?;
    let config = video_config(run.recipe, &admitted);
    let started = match (run.control.started.lock().unwrap_or_else(PoisonError::into_inner).take(), &config) {
        (Some(started), Some(_)) => Some(started),
        (_, Some(config)) => {
            let stage = MediaStage::create(run.published, &run.recipe.inputs.destination).map_err(Stopped::failed)?;
            Some(start_encoder(run.recipe, &admitted, config, stage, run.worker.as_ref(), true, run.control)?)
        }
        (_, None) => None,
    };
    let mut painter = run.control.spent.time(Part::Painter, || Painter::new(run, &plan)).map_err(|why| run.control.stopped(why))?;
    match &run.recipe.media {
        Media::Picture { .. } => picture(run, &plan, &mut painter, watch),
        Media::Video { cap, .. } => {
            let (Some(config), Some(started)) = (config, started) else { return Err(Stopped::failed(EMPTY)) };
            video(run, &plan, &mut painter, (config, *cap, admitted), started, frames, watch)
        }
        Media::Loop { seam, encoding, schedule, limit, .. } => looped(run, &plan, &mut painter, (*seam, *encoding, schedule.fps, *limit), frames, watch),
    }
}

pub(crate) fn gif_over(limit_mb: f64, size: [u32; 2]) -> String {
    format!("This loop is over {} as a GIF at {} × {}", app_state::export::megabytes_label(limit_mb), size[0], size[1])
}

pub(crate) fn webp_over(limit_mb: f64, size: [u32; 2]) -> String {
    format!("This loop is over {} as a WebP at {} × {}", app_state::export::megabytes_label(limit_mb), size[0], size[1])
}

fn looped(run: &Run<'_>, plan: &FramePlan, painter: &mut Painter, (seam, encoding, fps, limit): (video_export::loops::Seam, LoopEncoding, u32, Option<f64>), frames: u32, watch: &mut dyn Watch) -> Result<Finished, Stopped> {
    use std::fs::{File, OpenOptions};
    use std::io::{BufWriter, Read, Write};
    use video_export::loops::{Encoder, Seam, indices};

    let config = &run.recipe.inputs.job.config;
    let total = app_base::export_plan::loop_frames(plan.summary().schedule.total_frames, config.seam);
    let total = u32::try_from(total).map_err(|_| Stopped::failed("The loop has too many frames for the encoder"))?;
    let mut size = run.recipe.size;
    let destination = &run.recipe.inputs.destination;
    let fail = |error: std::io::Error| run.control.stopped(format!("{} could not be encoded: {error}", destination.display()));
    let stage = MediaStage::create(run.published, destination).map_err(Stopped::failed)?;
    let scratch = (seam == Seam::PingPong || limit.is_some()).then(|| MediaStage::create(run.published, destination)).transpose().map_err(Stopped::failed)?;
    let mut source = scratch.as_ref().map(|stage| OpenOptions::new().read(true).write(true).open(stage.path())).transpose().map_err(fail)?;
    let share = |size, encoding: LoopEncoding| admission::loop_share(&ask(run.recipe), |lanes| encoding.held_bytes(size, lanes));
    let open = |size, encoding| {
        let output = BufWriter::new(File::create(stage.path())?);
        job_priority::below_normal(|| Encoder::new(output, size, fps, encoding, share(size, encoding).1))
    };
    let mut writer = open(size, encoding).map_err(fail)?;
    let mut through = run.recipe.inputs.job.config.from;
    let mut drawn = 0;
    let mut cursor = plan.video_cursor(run.work).map_err(|error| Stopped::failed(error.to_string()))?;
    let spent = &run.control.spent;
    let device = &run.device.device;
    let slots = (0..share(size, encoding).0).map(|_| ReadbackSlot::for_rgba8(device, size, wake())).collect::<Result<Vec<_>, _>>().map_err(|error| Stopped::failed(format!("{error:?}")))?;
    let (padded, format) = (Rgba8Layout::checked(size).map_err(|error| Stopped::failed(format!("{error:?}")))?, painter.target.format());
    let mut buffers: Vec<Arc<Vec<u8>>> = Vec::new();
    pipeline::overlapped(
        run,
        painter,
        &mut cursor,
        (slots, &|_| true),
        watch,
        |painter, key, slot| painter.draw(run.device, key, Some(slot)),
        |frame, slot, watch| {
            let free = buffers.iter().position(|buffer| Arc::strong_count(buffer) == 1);
            let mut rgba = free.and_then(|at| Arc::into_inner(buffers.swap_remove(at))).unwrap_or_default();
            pipeline::read(slot, device, run.control, frame.key, |bytes| {
                spent.time(Part::Unpack, || unpack_rgba8(bytes, padded, format, &mut rgba)).map_err(|error| Stopped::failed(format!("{error:?}")))
            })?;
            let pixels = Arc::new(rgba);
            if matches!(encoding, LoopEncoding::Gif { .. }) {
                buffers.push(Arc::clone(&pixels));
            }
            watch.accepted(&frame.key, &pixels);
            run.control.check()?;
            if let Some(source) = &mut source {
                spent.time(Part::Kept, || source.write_all(&pixels)).map_err(fail)?;
            }
            spent.time(Part::Encode, || writer.push_rgba(pixels, &run.control.stop)).map_err(fail)?;
            drawn += 1;
            through = frame.hour;
            watch.progress(Progress { frame: drawn, frames, hour: through, phase: Phase::Rendering });
            Ok(())
        },
    )?;
    run.control.check()?;
    if drawn != frames || drawn == 0 {
        return Err(Stopped::failed(format!("The loop rendered {drawn} of {frames} frames")));
    }
    drop(buffers);
    watch.at(Stage::Encode, u64::from(total));
    watch.progress(Progress { frame: frames, frames, hour: through, phase: Phase::Finalising });
    if let Some(source) = &mut source {
        writer.replay(source, size, indices(total, seam).skip(drawn as usize), &run.control.stop).map_err(fail)?;
    }
    let mut bytes = spent.time(Part::Finish, || writer.finish(&run.control.stop)).map_err(fail)?;
    if let Some(limit) = limit.filter(|limit| bytes as f64 > limit * video_export::size_plan::MB) {
        run.control.check()?;
        let over = bytes as f64;
        let retried = match encoding {
            LoopEncoding::Webp { quality, frame_bytes } => {
                let budget = frame_bytes.unwrap_or((bytes / u64::from(total)) as usize);
                let lower = (budget as f64 * limit * video_export::size_plan::MB * video_export::size_plan::HEADROOM / over) as usize;
                Some((size, LoopEncoding::Webp { quality, frame_bytes: Some(lower.max(1)) }))
            }
            LoopEncoding::Gif { colours } => {
                let sizes = config.shape.loop_sizes();
                let smaller = sizes.iter().rev().copied().find(|candidate| candidate[0] < size[0] && candidate[1] < size[1]);
                match smaller {
                    Some(smaller) => Some((smaller, encoding)),
                    None => (colours / 2 >= video_export::size_plan::SMALLEST_PALETTE).then_some((size, LoopEncoding::Gif { colours: colours / 2 })),
                }
            }
        };
        let missed = |size| match encoding {
            LoopEncoding::Gif { .. } => gif_over(limit, size),
            LoopEncoding::Webp { .. } => webp_over(limit, size),
        };
        let Some((next_size, next)) = retried else { return Err(run.control.stopped(missed(size))) };
        let source = source.as_mut().ok_or_else(|| Stopped::failed("The loop's frames are unavailable for the retry"))?;
        let mut retry = open(next_size, next).map_err(fail)?;
        retry.replay(source, size, indices(total, seam), &run.control.stop).map_err(fail)?;
        bytes = retry.finish(&run.control.stop).map_err(fail)?;
        if bytes as f64 > limit * video_export::size_plan::MB {
            return Err(run.control.stopped(missed(next_size)));
        }
        size = next_size;
    }
    drop(source);
    drop(scratch);
    let magic: &[u8] = match encoding {
        LoopEncoding::Gif { .. } => b"GIF89a",
        LoopEncoding::Webp { .. } => b"RIFF",
    };
    let published = stage.publish(run.published, run.recipe.inputs.overwrite, &run.control.stop, |path| {
        let unreadable = |error| format!("{} could not be read back: {error}", path.display());
        let mut file = File::open(path).map_err(unreadable)?;
        let mut header = [0; 6];
        file.read_exact(&mut header).map_err(unreadable)?;
        if header.starts_with(magic) && file.metadata().map_err(unreadable)?.len() == bytes { Ok(()) } else { Err(format!("{} did not read back as the loop that was written", path.display())) }
    }).map_err(|why| run.control.stopped(why))?;
    Ok(Finished { path: published.path, size, fps: Some(fps), frames: u64::from(total), samples: None, warnings: painter.finished_warnings(published.warning.into_iter().collect()), left_out: Vec::new(), backend: None })
}

fn hour_of(frame: &PlannedFrame) -> i32 {
    frame.key.axis_hour.unwrap_or_default()
}

fn picture(run: &Run<'_>, plan: &FramePlan, painter: &mut Painter, watch: &mut dyn Watch) -> Result<Finished, Stopped> {
    let stage = MediaStage::create(run.published, &run.recipe.inputs.destination).map_err(Stopped::failed)?;
    let mut cursor = plan.still_cursor(run.work).map_err(|error| Stopped::failed(error.to_string()))?;
    let frame = cursor.next_frame().map_err(|error| Stopped::failed(error.to_string()))?.ok_or_else(|| Stopped::failed(EMPTY))?;
    let spent = &run.control.spent;
    spent.time(Part::First, || painter.settle(&frame, run, watch))?;
    let pixels = rgba(painter, run.device, frame.key, run.control, watch)?;
    watch.accepted(&frame.key, &pixels);
    watch.at(Stage::Encode, frame.key.frame_index);
    run.control.check()?;
    let [width, height] = run.recipe.size;
    let shot = app_capture::Shot { width, height, rgba: pixels };
    spent.time(Part::Encode, || shot.write_png(stage.path())).map_err(|error| Stopped::failed(format!("{} could not be written: {error}", stage.path().display())))?;
    watch.progress(Progress { frame: 1, frames: 1, hour: hour_of(&frame), phase: Phase::Finalising });
    let publishing = std::time::Instant::now();
    let published = stage
        .publish(run.published, run.recipe.inputs.overwrite, &run.control.stop, |path| {
            let read = app_capture::Shot::read_png(path).map_err(|error| format!("{} could not be read back: {error}", path.display()))?;
            if [read.width, read.height] == [width, height] && read.rgba == shot.rgba { Ok(()) } else { Err(format!("{} did not read back as the frame that was drawn", path.display())) }
        })
        .map_err(|why| run.control.stopped(why))?;
    spent.add(Part::Publish, publishing.elapsed());
    Ok(Finished { path: published.path, size: [width, height], fps: None, frames: 1, samples: None, warnings: painter.finished_warnings(published.warning.into_iter().collect()), left_out: Vec::new(), backend: None })
}

fn expectation(size: [u32; 2], fps: u32, frames: u64) -> mp4_boxes::MediaExpectation {
    mp4_boxes::MediaExpectation { frames, fps, width: size[0], height: size[1], audio_frames: None, color: ColorSignal::BT709_LIMITED }
}

struct Started {
    opening: opening::Opening,
    stage: MediaStage,
}

fn start_encoder(recipe: &Recipe, admitted: &admission::Admitted, config: &VideoConfig, stage: MediaStage, worker: Option<&WorkerCommand>, early: bool, control: &Control) -> Result<Started, Stopped> {
    let request = EncodeRequest { video: config.clone(), audio: None, worker: worker.cloned() };
    let together = early && admission::fits_two_encoders(&ask(recipe));
    let opening = job_priority::below_normal(|| opening::Opening::begin(request, admitted.withheld.clone(), &stage, together, control))?;
    Ok(Started { opening, stage })
}

fn video_config(recipe: &Recipe, admitted: &admission::Admitted) -> Option<VideoConfig> {
    let Media::Video { schedule, quality, cap, .. } = &recipe.media else { return None };
    let mut config = VideoConfig::new(recipe.size, schedule.fps, *quality, admitted.backend.unwrap_or(recipe.inputs.backend), recipe.inputs.ffmpeg.clone());
    if let Some(cap) = cap {
        config.rate = video_export::Rate::Capped(cap.bps);
    }
    Some(config)
}

enum Attempt {
    Encoded(Encoded),
    Unproven { stage: MediaStage, why: String },
}

struct Encoded {
    stage: MediaStage,
    accepted: u64,
    backend: String,
    selection: video_export::Selection,
}

fn encode_video(run: &Run<'_>, plan: &FramePlan, painter: &mut Painter, (fps, frames_in_flight): (u32, u64), started: Started, frames: u32, watch: &mut dyn Watch) -> Result<Attempt, Stopped> {
    let size = run.recipe.size;
    let spent = &run.control.spent;
    let Started { opening, stage } = started;
    let mut opening = Some(opening);
    let mut encoder: Option<opening::Opened> = None;
    let mut unproven = None;
    let converter = Nv12Converter::new(&run.device.device, &run.device.queue, size, run.device.format).map_err(|error| Stopped::failed(format!("{error:?}")))?;
    let device = &run.device.device;
    let slots = (0..frames_in_flight).map(|_| ReadbackSlot::for_nv12(device, size, wake())).collect::<Result<Vec<_>, _>>().map_err(|error| Stopped::failed(format!("{error:?}")))?;
    let mut accepted = 0u64;
    let mut through = run.recipe.inputs.job.config.from;
    let mut cursor = plan.video_cursor(run.work).map_err(|error| Stopped::failed(error.to_string()))?;
    let encoded = pipeline::overlapped(
        run,
        painter,
        &mut cursor,
        (slots, &|_| true),
        watch,
        |painter, key, slot| draw_nv12(painter, run.device, &converter, key, slot),
        |frame, slot, watch| {
            if let Some(opening) = opening.take() {
                encoder = Some(opening.wait()?);
            }
            let Some(opening::Opened { sink, proof, .. }) = &mut encoder else { return Err(Stopped::failed(EMPTY)) };
            if let Some(why) = proof.as_mut().and_then(opening::Proof::refused) {
                unproven = Some(why.clone());
                return Err(run.control.faulted(Fault::Encoder, why));
            }
            pipeline::read(slot, device, run.control, frame.key, |planes| {
                watch.accepted(&frame.key, planes);
                watch.at(Stage::Encode, frame.key.frame_index);
                run.control.check()?;
                spent.time(Part::Encode, || sink.push_video_nv12(&nv12_frame(planes, converter.layout()))).map_err(|error| run.control.faulted(Fault::Encoder, error.to_string()))
            })?;
            accepted += 1;
            through = frame.hour;
            watch.progress(Progress { frame: u32::try_from(accepted).unwrap_or(u32::MAX), frames, hour: through, phase: Phase::Rendering });
            Ok(())
        },
    );
    drop(opening);
    let Some(opening::Opened { selection, sink, proof }) = encoder else { return Err(encoded.err().unwrap_or_else(|| Stopped::failed(EMPTY))) };
    let by_encoder = matches!(encoded, Ok(()) | Err(Stopped::Failed { fault: Fault::Encoder, .. }));
    let refused = if run.control.cancelled() { None } else { unproven.or_else(|| spent.time(Part::EncoderWait, || proof.and_then(opening::Proof::settled))) };
    if let Some(why) = refused.filter(|_| !run.control.cancelled()) {
        sink.abort();
        return match encoded {
            Err(Stopped::Failed { why, fault, .. }) if !by_encoder => Err(run.control.faulted(fault, why)),
            _ => Ok(Attempt::Unproven { stage, why }),
        };
    }
    match encoded {
        Ok(()) => {}
        Err(Stopped::Cancelled) => {
            sink.abort();
            return Err(Stopped::Cancelled);
        }
        Err(Stopped::Failed { why, fault, .. }) => {
            if accepted == 0 || run.control.cancelled() {
                sink.abort();
                return Err(run.control.faulted(fault, why));
            }
            let expect = expectation(size, fps, accepted);
            let partial = sink.finish_cancellable(&run.control.stop).ok().filter(|_| mp4_boxes::verify_media(stage.path(), &expect).is_ok()).map(|_| Box::new(Held { stage, through, expect }));
            return Err(Stopped::Failed { why, fault, partial });
        }
    }
    watch.progress(Progress { frame: frames, frames, hour: through, phase: Phase::Finalising });
    let finished = spent.time(Part::Finish, || sink.finish_cancellable(&run.control.stop)).map_err(|error| run.control.faulted(Fault::Encoder, error.to_string()))?;
    Ok(Attempt::Encoded(Encoded { stage, accepted, backend: finished.backend, selection }))
}

fn draw_nv12(painter: &mut Painter, device: &Device, converter: &Nv12Converter, key: FrameKey, slot: &mut ReadbackSlot) -> Result<(), String> {
    painter.draw(device, key, None)?;
    converter.submit_readback(&device.device, &device.queue, painter.target.texture(), slot, key).map(drop).map_err(|error| format!("{error:?}"))
}

fn admitted_as_asked(recipe: &Recipe) -> Result<(), String> {
    if recipe.inputs.job.config.auto_size {
        return Ok(());
    }
    admission::admit(&ask(recipe)).map(drop)
}

fn ask(recipe: &Recipe) -> admission::Ask {
    let size = recipe.size;
    let asked = match &recipe.media {
        Media::Picture { .. } => admission::Asked::Picture,
        Media::Loop { .. } => admission::Asked::Loop,
        Media::Video { .. } => admission::Asked::Video(recipe.inputs.backend),
    };
    let edge = |rect: &Rect| [(rect.width().round() as u32).min(size[0]), (rect.height().round() as u32).min(size[1])];
    let tiles = |content: &Content, rects: &BTreeMap<PlacementId, Rect>| content.placements.iter().filter(|placement| crate::dashboard::map_tile(content, placement)).filter_map(|placement| rects.get(&placement.id).map(edge)).collect::<Vec<_>>();
    let (renderers, maps) = match &recipe.drawing {
        Drawing::Page { content, rects, .. } => (2, tiles(content, rects)),
        Drawing::Map(None) => (2, vec![size]),
        Drawing::Map(Some(composed)) => (3, std::iter::once(edge(&composed.map)).chain(tiles(&composed.content, &composed.rects)).collect()),
    };
    let aspect = |other: &[u32; 2]| u64::from(other[0]) * u64::from(size[1]) == u64::from(other[1]) * u64::from(size[0]);
    let listed: Vec<[u32; 2]> = recipe.inputs.job.config.shape.sizes().iter().map(|(_, size)| *size).filter(aspect).collect();
    let sizes = if listed.is_empty() { admission::smaller(size) } else { listed };
    admission::Ask { size, asked, renderers, maps, graphics: recipe.inputs.map.graphics, sizes }
}

fn file_bytes(path: &Path) -> Result<f64, Stopped> {
    std::fs::metadata(path).map(|meta| meta.len() as f64).map_err(|error| Stopped::failed(format!("{} could not be read: {error}", path.display())))
}

fn video(run: &Run<'_>, plan: &FramePlan, painter: &mut Painter, (mut config, cap, admitted): (VideoConfig, Option<limit::Cap>, admission::Admitted), mut started: Started, frames: u32, watch: &mut dyn Watch) -> Result<Finished, Stopped> {
    let size = run.recipe.size;
    let fps = config.fps;
    let mut unproven = Vec::new();
    let mut choice = config.backend;
    let mut encoded = loop {
        match encode_video(run, plan, painter, (fps, admitted.frames_in_flight), started, frames, watch)? {
            Attempt::Encoded(encoded) => break encoded,
            Attempt::Unproven { why, .. } if choice != BackendChoice::Auto => return Err(run.control.faulted(Fault::Encoder, why)),
            Attempt::Unproven { stage, why } => {
                unproven.push((video_export::Backend::MediaFoundation, why));
                choice = BackendChoice::Ffmpeg;
                let withheld = admission::Admitted { withheld: unproven.clone(), ..admitted.clone() };
                started = start_encoder(run.recipe, &withheld, &VideoConfig { backend: choice, ..config.clone() }, stage, run.worker.as_ref(), true, run.control)?;
            }
        }
    };
    encoded.selection.skipped.splice(0..0, unproven);
    let mut retried = None;
    if let Some(cap) = cap {
        let first = file_bytes(encoded.stage.path())?;
        if first > cap.limit * video_export::size_plan::MB {
            let streams = limit::stream_bytes(encoded.stage.path()).map_err(|error| Stopped::failed(error.to_string()))? as f64;
            let seconds = plan.summary().schedule.output_seconds;
            let audio = app_base::export_plan::audio_bps(&run.recipe.inputs.job.config);
            let again = video_export::size_plan::retry_rate(f64::from(cap.bps), cap.limit, first, seconds, audio, (first - streams).max(0.0));
            watch.note(&format!("Retry: the first file was {}, over {}; encoding again on the software encoder at {:.2} Mbps", limit::megabytes(first), app_state::export::megabytes_label(cap.limit), again / 1e6));
            config.rate = video_export::Rate::Capped(again.round().max(1.0) as u32);
            config.software = true;
            let again = start_encoder(run.recipe, &admitted, &config, encoded.stage, run.worker.as_ref(), false, run.control)?;
            encoded = match encode_video(run, plan, painter, (fps, admitted.frames_in_flight), again, frames, watch)? {
                Attempt::Encoded(encoded) => encoded,
                Attempt::Unproven { why, .. } => return Err(run.control.faulted(Fault::Encoder, why)),
            };
            if file_bytes(encoded.stage.path())? > cap.limit * video_export::size_plan::MB {
                return Err(run.control.stopped(limit::video_over(cap.limit, size)));
            }
            retried = Some(first);
        }
    }
    let Encoded { stage, accepted, backend, selection } = encoded;
    let expect = expectation(size, fps, accepted);
    let mut samples = None;
    let mut written = 0.0;
    let published = stage
        .publish(run.published, run.recipe.inputs.overwrite, &run.control.stop, |path| {
            let tables = mp4_boxes::verify_media(path, &expect)?;
            samples = tables.video.map(|video| u64::from(video.sample_count));
            written = std::fs::metadata(path).map(|meta| meta.len() as f64).unwrap_or_default();
            Ok(())
        })
        .map_err(|why| run.control.stopped(why))?;
    if cap.is_some() {
        watch.note(&format!("Final {}{}", limit::megabytes(written), if retried.is_some() { " after one retry" } else { "" }));
    }
    let mut warnings: Vec<String> = published.warning.into_iter().collect();
    if !selection.skipped.is_empty() {
        warnings.push(selection.report());
    }
    Ok(Finished { path: published.path, size, fps: Some(fps), frames: accepted, samples, warnings: painter.finished_warnings(warnings), left_out: Vec::new(), backend: Some(backend) })
}

pub fn reveal(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut select = std::ffi::OsString::from("/select,\"");
        select.push(path.as_os_str());
        select.push("\"");
        std::process::Command::new("explorer.exe").raw_arg(select).spawn().map(drop).map_err(|error| format!("{} could not be shown: {error}", path.display()))
    }
    #[cfg(target_os = "linux")]
    {
        crate::reveal::reveal(path)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Err(format!("{} could not be shown on this system", path.display()))
    }
}

pub trait Setup {
    fn prepare(&mut self) {}
    fn device(&mut self) -> Result<Device, String>;
    fn worker(&mut self) -> Option<WorkerCommand>;
    fn text(&mut self) -> Arc<TextSystem>;
    fn art(&mut self, reader: &crate::io::Reader, settings: &Settings, cache: &Path) -> Option<Arc<dyn Loader>>;
}

#[derive(Default)]
pub struct Machine {
    gpu: Option<crate::gpu::Gpu>,
    opening: Option<std::thread::JoinHandle<Result<crate::gpu::Gpu, String>>>,
}

impl Machine {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        if let Some(opening) = self.opening.take() {
            let _ = opening.join();
        }
    }
}

fn open_gpu() -> Result<crate::gpu::Gpu, String> {
    crate::gpu::Gpu::new(&viewer::embed::instance(), None, None)
}

impl Setup for Machine {
    fn prepare(&mut self) {
        if self.gpu.is_none() && self.opening.is_none() {
            self.opening = std::thread::Builder::new().name("export graphics device".to_owned()).spawn(open_gpu).ok();
        }
    }

    fn device(&mut self) -> Result<Device, String> {
        let gpu = match self.opening.take() {
            Some(opening) => opening.join().map_err(|_| "The graphics device's start stopped unexpectedly".to_owned())??,
            None => open_gpu()?,
        };
        let device = Device::of(&gpu);
        self.gpu = Some(gpu);
        Ok(device)
    }

    fn worker(&mut self) -> Option<WorkerCommand> {
        WorkerCommand::this_executable().ok()
    }

    fn text(&mut self) -> Arc<TextSystem> {
        Arc::new(if std::env::var_os("BATTLEPLAN_BUNDLED_FONTS").is_some_and(|v| !v.is_empty()) {
            TextSystem::bundled_only()
        } else {
            TextSystem::new()
        })
    }

    fn art(&mut self, reader: &crate::io::Reader, settings: &Settings, cache: &Path) -> Option<Arc<dyn Loader>> {
        let native = reader.native();
        let (game, user) = (settings.folders.game.as_deref()?, settings.folders.user.as_deref()?);
        Some(crate::art::read_native(native.recorded(), game, user, cache))
    }
}

pub fn job_of(args: &crate::args::Export, recording: &app_state::session::Recording) -> Result<Job, Unfinished> {
    let branch = match args.branch {
        Some(id) => recording.branch(id).ok_or_else(|| format!("The recording holds no history {id}"))?,
        None => app_state::session::default_branch(&recording.branches).ok_or("The recording holds no history")?,
    };
    let extent = branch.extent;
    let mut config = app_state::export::ExportConfig::new(extent);
    config.width = args.size[0];
    config.height = args.size[1];
    config.quality = args.quality;
    config.audio = args.audio;
    config.date_stamp = args.date_stamp;
    config.follow_pinned = args.follow_pinned;
    config.crop = args.crop;
    config.interface = args.interface;
    config.size_limit = args.size_limit;
    config.auto_size = args.size_limit.is_some() && args.auto_size;
    config.auto_fps = args.size_limit.is_some() && args.auto_fps;
    if let Some(shape) = args.preset {
        config.shape = shape;
    }
    match args.media {
        crate::args::Media::Picture { hour } => {
            config.output = Output::Picture;
            config.at = hour;
        }
        crate::args::Media::Video { from, to, fps, speed, linear, cut_seconds, looped } => {
            config.from = from;
            config.to = to;
            config.skip_gaps = !linear;
            config.cut_card_seconds = cut_seconds;
            match looped {
                Some((format, seam)) => {
                    config.output = Output::Loop(format);
                    config.seam = seam;
                    config.loop_fps = fps;
                    config.shape = args.preset.unwrap_or(app_state::export::Shape::Square);
                    config.hours_per_second = speed.unwrap_or_else(|| app_state::export::default_loop_speed(from, to));
                }
                None => {
                    config.output = Output::Video;
                    config.fps = app_state::export::Fps::of(fps).ok_or_else(|| format!("--fps takes {}", app_state::export::FPS_CHOICES))?;
                    config.hours_per_second = speed.unwrap_or_else(|| app_state::export::default_speed(from, to));
                }
            }
        }
    }
    let outside = match args.media {
        crate::args::Media::Picture { hour } => !(f64::from(extent.first)..=f64::from(extent.last)).contains(&hour),
        crate::args::Media::Video { from, to, .. } => from < extent.first || to > extent.last,
    };
    config.check(extent).map_err(|refusal| Unfinished::new(if outside { Fault::HourOutside } else { Fault::Export }, refusal.0))?;
    let destination = app_state::export::destination_for(&args.out, config.output).map_err(|refusal| refusal.0)?;
    let mut camera = app_state::export::CameraSpec { zoom: args.follow_zoom, country: args.country.clone(), ..app_state::export::CameraSpec::default() };
    if !args.framings.is_empty() {
        camera.mode = app_state::export::CameraMode::Scripted;
        camera.framings = video_export::camera::sorted(args.framings.iter().map(|framing| video_export::camera::Framing { hour: framing.hour, view: video_export::camera::View { x: framing.place.x, z: framing.place.z, height: framing.place.height } }).collect())
            .into_iter()
            .map(|framing| app_state::export::KeyFraming { hour: framing.hour, place: app_state::map::Place { x: framing.view.x, z: framing.view.z, height: framing.view.height } })
            .collect();
    }
    if let Some((target, unit)) = args.follow {
        (camera.mode, camera.follow, camera.unit) = (app_state::export::CameraMode::Follow, target, unit);
    }
    if matches!(args.target, Target::Map) && let Some(why) = app_state::export::interface_held([config.width, config.height], config.interface, true) {
        return Err(why.into());
    }
    let framed = app_state::export::Framed { hour: extent.first, place: args.camera, viewport: args.viewport, camera: Box::new(camera), ..app_state::export::Framed::default() };
    Ok(Job { recording: recording.id.clone(), branch: branch.id, extent, target: args.target.clone(), config, destination: Some(destination), framed })
}

pub fn board_of(args: &crate::args::Export, job: &Job, pages: &app_state::pages::Pages) -> Result<Board, String> {
    let mut board = Board::opening(&args.target, pages)?;
    let size = job.size();
    let mut hand = Vec::new();
    match &args.target {
        Target::Map => {
            board.arrange = args.layout.arrange.unwrap_or(board.arrange);
            for (page, id, placed) in &args.slots {
                let held = pages.placements_of(page).ok_or_else(|| format!("{NO_PAGE}: {}", page.0))?;
                let placement = held.iter().find(|held| held.id == *id).cloned().ok_or_else(|| format!("{NO_PLACEMENT}: {}/{}", page.0, id.0))?;
                let (next, id) = board.with(size, app_state::export::Tile::of(placement, Some(page.clone())));
                board = next;
                hand.push((id, *placed));
            }
        }
        Target::Page(_) => {
            board.arrange = args.page.unwrap_or_default();
            hand.extend(args.slots.iter().map(|(_, id, placed)| (*id, *placed)));
            if !hand.is_empty() {
                board.shown = Some(hand.iter().map(|(id, _)| *id).collect());
            }
        }
        Target::Widget(..) => {}
    }
    let cornered = matches!(hand[..], [(_, None)]) && board.arrange == app_state::export::Arrange::Corners;
    if cornered || hand.iter().any(|(_, placed)| placed.is_some()) {
        let mut places = board.places(job.config.shape, size);
        for (id, at) in &mut places {
            match hand.iter().find(|(held, _)| held == id) {
                Some((_, Some(placed))) => *at = *placed,
                Some((_, None)) if cornered => (at.x, at.y) = (args.corner[0] * (1.0 - at.w), args.corner[1] * (1.0 - at.h)),
                _ => {}
            }
        }
        board.hand.insert(job.config.shape, places);
    }
    Ok(board)
}

pub struct SessionProfile {
    pub pages: app_state::pages::Pages,
    pub notes: app_state::session::CampaignNotes,
    pub header: Option<(Role, app_state::session::Selection, Follow)>,
    pub settings: Settings,
    pub mode: Mode,
    pub grid: GridMetrics,
    pub map: dashboard_core::protocol::ResolvedMapSettings,
    pub backdrop: Vec<crate::theme_file::Pixels>,
    pub cache: PathBuf,
    pub protection: crate::publish::Protection,
}

impl SessionProfile {
    fn saved(args: &crate::args::Export) -> Result<Self, String> {
        let folders = match &args.data {
            Some(data) => platform::Folders::under(data, data),
            None => platform::Folders::from_env(),
        };
        let config = folders.config().map_err(|error| error.to_string())?;
        let cache = folders.cache().map_err(|error| error.to_string())?;
        let content_cache = dashboard_core::config::Config::content_cache_dir_in(&folders).map_err(|error| error.to_string())?;
        let documents = crate::io::Documents::under(&config);
        let mut settings = crate::io::settings_of(&folders)?;
        settings.folders.game = settings.folders.game.take().or_else(|| args.game.clone());
        settings.folders.user = settings.folders.user.take().or_else(|| args.user.clone());
        let saved = crate::io::read::<app_state::layout::PagesDocument>(&documents.layouts)?;
        let pages = app_state::pages::Pages::new(app_state::layout::Catalogue { widgets: settings.widgets.clone(), ..crate::catalogue::build() }, saved);
        let game = settings.folders.user.as_deref().and_then(|user| content_reader_settings::map_settings::read_installed(user, settings.folders.game.as_deref(), &content_cache).ok()).unwrap_or_default();
        let map = crate::map_settings::resolve(&game, &settings.map.choices);
        let mode = crate::style::theme_mode(&settings, true);
        let protection = crate::publish::Protection::of(Vec::new(), &settings.folders, &app_state::settings::Folders::default());
        let notes = crate::io::read(&documents.notes)?.unwrap_or_default();
        Ok(Self { pages, notes, header: None, settings, mode, grid: grid(), map, backdrop: Vec::new(), cache, protection })
    }
}

pub fn command(args: &crate::args::Export, setup: &mut dyn Setup, watch: &mut dyn Watch) -> Result<Finished, String> {
    command_with_control(args, setup, watch, &Control::default(), None, Vec::new(), None).map_err(|unfinished| unfinished.why)
}

pub fn command_with_cancel(args: &crate::args::Export, setup: &mut dyn Setup, watch: &mut dyn Watch, cancel: Arc<AtomicBool>) -> Result<Finished, String> {
    command_for_profile(args, setup, watch, cancel, None, Vec::new(), None).map_err(|unfinished| unfinished.why)
}

pub fn command_for_profile(args: &crate::args::Export, setup: &mut dyn Setup, watch: &mut dyn Watch, cancel: Arc<AtomicBool>, profile: Option<SessionProfile>, caller_folders: Vec<PathBuf>, replaced_in_place: Option<Arc<AtomicBool>>) -> Result<Finished, Unfinished> {
    let control = Control { stop: cancel, ..Control::default() };
    std::thread::scope(|scope| {
        let (_done, finished) = std::sync::mpsc::channel::<()>();
        let control = &control;
        scope.spawn(move || {
            while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = finished.recv_timeout(POLL) {
                if control.cancelled() {
                    control.cancel();
                    break;
                }
            }
        });
        command_with_control(args, setup, watch, control, profile, caller_folders, replaced_in_place).map_err(|unfinished| control.faulted(unfinished.fault, unfinished.why).into())
    })
}

fn command_with_control(args: &crate::args::Export, setup: &mut dyn Setup, watch: &mut dyn Watch, control: &Control, profile: Option<SessionProfile>, caller_folders: Vec<PathBuf>, replaced_in_place: Option<Arc<AtomicBool>>) -> Result<Finished, Unfinished> {
    let active = || control.check().map_err(|stopped| stopped.why());
    active()?;
    if let Some(why) = app_state::export::size_refusal(args.size[0], args.size[1]) {
        return Err(why.into());
    }
    let standalone = profile.is_none();
    let profile = match profile {
        Some(profile) => profile,
        None => SessionProfile::saved(args)?,
    };
    let game_dir = profile.settings.folders.game.clone().unwrap_or_default();
    let user_dir = profile.settings.folders.user.clone().unwrap_or_default();
    let export = || content_reader_layers::with_install_dirs(game_dir, user_dir, || run_export_with_profile(args, setup, watch, control, standalone, profile, caller_folders, replaced_in_place));
    let exported = if standalone { job_priority::below_normal(export) } else { export() };
    let unused = control.started.lock().unwrap_or_else(PoisonError::into_inner).take();
    drop(unused);
    exported
}

#[expect(clippy::too_many_arguments, reason = "internal helper scoping install dirs around the export pipeline")]
fn run_export_with_profile(
    args: &crate::args::Export,
    setup: &mut dyn Setup,
    watch: &mut dyn Watch,
    control: &Control,
    standalone: bool,
    profile: SessionProfile,
    caller_folders: Vec<PathBuf>,
    replaced_in_place: Option<Arc<AtomicBool>>,
) -> Result<Finished, Unfinished> {
    let active = || control.check().map_err(|stopped| stopped.why());
    let SessionProfile { pages, notes, header, settings, mode, grid, map, backdrop, cache, mut protection } = profile;
    protection.folders.extend(caller_folders);
    let guarded = protection.clone();
    let form_cache = if standalone
        && args.data.is_none()
        && std::env::var_os(recorder_forms::local_cache::FORM_CACHE_ENV).is_some_and(|v| !v.is_empty())
    {
        None
    } else {
        Some(cache.join("viewer").join("form-cache"))
    };
    let opening = recorder_forms::recorded::OpenControl {
        cancel: Some(Arc::clone(&control.stop)),
        can_write_in: Some(Arc::new(move |folder| guarded.can_refresh_in(folder))),
        replaced_in_place,
        cache_root: form_cache,
        ..Default::default()
    };
    let spent = &control.spent;
    Spent::begin_load();
    let (recording, reader) = spent.time(Part::Open, || crate::io::open_watched_with(&args.recording, &args.joins, &opening, active))?;
    active()?;
    let named = match &args.target {
        Target::Map => None,
        Target::Page(page) => Some((page, None)),
        Target::Widget(page, placement) => Some((page, Some(placement))),
    };
    for (page, placement) in named.into_iter().chain(args.slots.iter().map(|(page, placement, _)| (page, Some(placement)))) {
        let unknown = |why: String| Unfinished { fault: Fault::Target, why };
        let held = pages.placements_of(page).ok_or_else(|| unknown(format!("{NO_PAGE}: {}", page.0)))?;
        if let Some(placement) = placement && !held.iter().any(|held| held.id == *placement) {
            return Err(unknown(format!("{NO_PLACEMENT}: {}/{}", page.0, placement.0)));
        }
    }
    let mut job = job_of(args, &recording)?;
    job.framed.map.fog = settings.map.fog;
    *job.framed.board = board_of(args, &job, &pages)?;
    let (role, follow) = match header {
        Some((role, shown, follow)) if shown.branch == job.branch && reader.holds(&shown.recording, &shown.revision, &shown.joins) => (Some(role), follow),
        _ => (standalone.then_some(Role(0)), Follow::Player),
    };
    let chosen = Chosen {
        pages: &pages,
        notes: &notes,
        settings: &settings,
        mode,
        follow,
        player: recording.branch(job.branch).and_then(|branch| branch.player_slot),
        role,
        grid,
        overwrite: if args.overwrite { Overwrite::Confirmed } else { Overwrite::CreateOnly },
        profile: ValidationProfile::Cli,
        folders: settings.folders.clone(),
        map,
        backdrop: &backdrop,
        data: Some(&cache),
    };
    let inputs = Inputs::of(&job, &chosen)?;
    let recipe_fps = match args.media {
        crate::args::Media::Video { fps, .. } => Some(fps),
        crate::args::Media::Picture { .. } => None,
    };
    if !args.overwrite && inputs.destination.exists() {
        return Err(format!("{} already exists, so nothing was exported; pass --overwrite to replace it", inputs.destination.display()).into());
    }
    let mut recipe = freeze(inputs, &reader)?;
    if let (Some(fps), Media::Video { schedule, .. }) = (recipe_fps, &mut recipe.media) {
        schedule.fps = fps;
    }
    admitted_as_asked(&recipe)?;
    let published = Published::default();
    protection.open.push(args.recording.clone());
    published.set(protection);
    active()?;
    setup.prepare();
    let worker = match recipe.media {
        Media::Video { .. } => setup.worker(),
        Media::Picture { .. } | Media::Loop { .. } => None,
    };
    if recipe.inputs.job.config.size_limit.is_none() {
        let admitted = admission::admit(&ask(&recipe))?;
        if let Some(config) = video_config(&recipe, &admitted) {
            let stage = MediaStage::create(&published, &recipe.inputs.destination)?;
            let started = start_encoder(&recipe, &admitted, &config, stage, worker.as_ref(), true, control)?;
            *control.started.lock().unwrap_or_else(PoisonError::into_inner) = Some(started);
        }
    }
    let text = setup.text();
    let art = spent.time(Part::Art, || setup.art(&reader, &settings, &cache));
    let device = spent.time(Part::Device, || setup.device()).map_err(|why| Unfinished::new(Fault::Gpu, why))?;
    let ground = app_state::look::main_ground(&app_state::look::chosen(&settings));
    let unshown = match &ground.backdrop {
        app_state::settings::Backdrop::Image(name) if recipe.inputs.backdrop.image.is_none() => match crate::theme_file::backdrop_image(&cache, name, device.device.limits().max_texture_dimension_2d) {
            Ok(pixels) => {
                recipe.inputs.backdrop = crate::style::PageGround::of(&ground, std::slice::from_ref(&pixels));
                None
            }
            Err(why) => Some(why),
        },
        _ => None,
    };
    let job_run = Run { recipe: &recipe, reader: &reader, device: &device, text, art, published: &published, worker, control, work: Work { job: 1, generation: 1 } };
    let mut finished = run(&job_run, watch)?;
    spent.told();
    if let Target::Page(page) = &job.target {
        let laid = app_base::export_meta::laid(&recipe.inputs.theme, pages.catalogue(), &job);
        finished.left_out = job.framed.board.left_out(&laid, job.size()).into_iter().map(|id| format!("{}/{}", page.0, id.0)).collect();
    }
    finished.warnings.extend(unshown);
    finished.warnings.extend(recording.notices.into_iter().filter_map(|notice| match notice {
        app_state::session::Notice::Damaged { detail, .. } => Some(detail),
        _ => None,
    }));
    Ok(finished)
}

pub fn open(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let opener = "explorer.exe";
    #[cfg(not(windows))]
    let opener = "xdg-open";
    let started = std::process::Command::new(opener).arg(path).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    let mut child = started.map_err(|error| format!("{} could not be opened: {error}", path.display()))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub fn copy(path: &Path) -> Result<(), String> {
    let refused = |error: arboard::Error| format!("{} could not be copied: {error}", path.display());
    let mut clipboard = arboard::Clipboard::new().map_err(refused)?;
    #[cfg(target_os = "linux")]
    {
        use arboard::SetExtLinux;
        clipboard.set().wait().file_list(&[path]).map_err(refused)
    }
    #[cfg(not(target_os = "linux"))]
    clipboard.set().file_list(&[path]).map_err(refused)
}
