use app_state::app::App;
use app_state::export::{Exporting, InterfaceScale, Job, Laid, Output, Sheet, Target};
use app_state::layout::GridMetrics;
use app_state::pages::Pages;
use scene_style::{Mode, Scale, Theme, Tokens};

pub const TITLE_VIDEO: &str = "Export Video";
pub const TITLE_PICTURE: &str = "Export Picture";
pub const TITLE_LOOP: &str = "Export Loop";
pub const MISSING: &str = "Missing";
pub const CANCELLED: &str = "The export was cancelled";
pub const NO_MAP_AUDIO: &str = "Map audio is not in the app's export yet: the map's sound plays live and is not mixed into exported frames.";
pub const NO_AUDIO_SOURCE: &str = "Page and widget exports are silent. Turn audio off to export the video.";
pub const CROP_MAP_ONLY: &str = "Only a map export can be cropped";

pub fn grid() -> GridMetrics {
    let unit = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    GridMetrics { row: unit.grid.row, gap: unit.grid.gap, least: unit.grid.least }
}

pub fn stamp_band(theme: &Theme, job: &Job) -> f32 {
    if !job.config.date_stamp {
        return 0.0;
    }
    let scale = app_state::export::stamp_scale(job.size(), job.config.interface);
    let tokens = Tokens::resolve(theme, Scale::new(scale).unwrap_or(Scale::ONE));
    widget_core::states::date_stamp_band(&tokens, &tokens.styles())
}

pub fn with_sheet<R>(theme: &Theme, catalogue: &app_state::layout::Catalogue, job: &Job, read: impl FnOnce(&Sheet<'_>) -> R) -> R {
    read(&Sheet { grid: grid(), band: stamp_band(theme, job), least: &|placement| catalogue.least_rows(&placement.view) })
}

pub fn laid(theme: &Theme, catalogue: &app_state::layout::Catalogue, job: &Job) -> Laid {
    with_sheet(theme, catalogue, job, |sheet| job.framed.board.laid(job.at(), sheet))
}

pub fn small_text(job: &Job, laid: &Laid) -> Option<f32> {
    let shown = laid.scale / (app_state::export::auto_scale(job.size()) * job.config.interface.factor());
    (!laid.widgets.is_empty() && job.config.interface == InterfaceScale::Auto && shown < app_state::export::READABLE).then_some(shown)
}

pub fn refused(job: &Job) -> Option<&'static str> {
    let map = job.map();
    if job.config.audio && job.config.output == Output::Video {
        return Some(if map { NO_MAP_AUDIO } else { NO_AUDIO_SOURCE });
    }
    (!map && !job.config.crop.is_full()).then_some(CROP_MAP_ONLY)
}

pub fn job_of(app: &App) -> Option<&Job> {
    match app.export().state() {
        Exporting::Idle => None,
        Exporting::Configuring { job, .. } | Exporting::Running { job, .. } | Exporting::Done { job, .. } | Exporting::Failed { job, .. } | Exporting::Saving { job, .. } | Exporting::Cancelled { job } => Some(job),
    }
}

fn page_label(pages: &Pages, page: &app_state::layout::PageId) -> String {
    pages.document().pages.iter().find(|shown| shown.id == *page).map_or_else(|| MISSING.to_owned(), |shown| pages.label(shown).to_owned())
}

pub fn crumbs(pages: &Pages, job: &Job) -> Vec<String> {
    match &job.target {
        Target::Map => vec![crate::catalogue::MAP_TITLE.to_owned()],
        Target::Page(page) => vec![page_label(pages, page)],
        Target::Widget(page, id) => vec![widget_title(pages, page, *id, job)],
    }
}

fn widget_title(pages: &Pages, page: &app_state::layout::PageId, id: app_state::layout::PlacementId, job: &Job) -> String {
    if let Some(drill) = &job.framed.drill {
        return drill.title.clone();
    }
    let held = pages.placements_of(page).and_then(|placements| placements.iter().find(|placement| placement.id == id));
    let placement = job.framed.board.tile(id).map(|tile| &tile.placement).or(held);
    placement.map_or_else(|| MISSING.to_owned(), |placement| pages.title(placement).into_owned())
}

pub fn file_name(pages: &Pages, job: &Job) -> String {
    let named = match &job.target {
        Target::Widget(page, id) => vec![page_label(pages, page), widget_title(pages, page, *id, job)],
        _ => crumbs(pages, job),
    };
    let stem: String = named.join(" - ").chars().filter(|ch| !r#"<>:"/\|?*"#.contains(*ch)).collect();
    format!("{}.{}", stem.trim(), job.config.output.extension())
}
