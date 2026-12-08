use app_state::app::App;
use app_state::export::{Exporting, Job, Output, Target};
use app_state::layout::GridMetrics;
use app_state::pages::Pages;
use scene_style::{Mode, Scale, Theme, Tokens};

pub const TITLE_VIDEO: &str = "Export Video";
pub const TITLE_PICTURE: &str = "Export Picture";
pub const TITLE_LOOP: &str = "Export Loop";
pub const MISSING: &str = "Missing";
pub const CANCELLED: &str = "The export was cancelled";
pub const NO_MAP_AUDIO: &str = "Map audio is not in the app's export yet: the map's sound plays live and is not mixed into exported frames. The standalone viewer's export includes it.";
pub const NO_AUDIO_SOURCE: &str = "A page or widget export has no audio source: the native app has no map widget to take sound from, so turn audio off";
pub const CROP_MAP_ONLY: &str = "Only a map export can be cropped";
pub const FOLLOW_HELD: &str = "Follow isn't in this BattlePlan's export yet: it would export the fixed camera instead";
pub const SIZE_LIMIT_HELD: &str = "A size limit isn't applied by this BattlePlan's export yet: the file would not be held to it";

pub fn grid() -> GridMetrics {
    let unit = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    GridMetrics { row: unit.grid.row, gap: unit.grid.gap }
}

pub fn refused(job: &Job) -> Option<&'static str> {
    let map = matches!(job.target, Target::Map);
    if job.config.audio && job.config.output == Output::Video {
        return Some(if map { NO_MAP_AUDIO } else { NO_AUDIO_SOURCE });
    }
    if map && job.framed.camera.mode == app_state::export::CameraMode::Follow {
        return Some(FOLLOW_HELD);
    }
    if job.config.size_limit.is_some() && job.config.output.moving() {
        return Some(SIZE_LIMIT_HELD);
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
    pages.document().pages.iter().find(|shown| shown.id == *page).map_or_else(|| MISSING.to_owned(), |shown| shown.label.clone())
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
    let placement = pages.placements_of(page).and_then(|placements| placements.iter().find(|placement| placement.id == id));
    placement.map_or_else(
        || MISSING.to_owned(),
        |placement| placement.title.clone().or_else(|| crate::catalogue::find(&placement.view).map(|view| view.title.to_owned())).unwrap_or_else(|| placement.view.kind.clone()),
    )
}

pub fn file_name(pages: &Pages, job: &Job) -> String {
    let named = match &job.target {
        Target::Widget(page, id) => vec![page_label(pages, page), widget_title(pages, page, *id, job)],
        _ => crumbs(pages, job),
    };
    let stem: String = named.join(" - ").chars().filter(|ch| !r#"<>:"/\|?*"#.contains(*ch)).collect();
    format!("{}.{}", stem.trim(), job.config.output.extension())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_export_refuses_by_name_what_it_would_otherwise_draw_without() {
        use app_state::export::{CameraMode, CameraSpec, ExportConfig, Framed};
        let extent = playback_clock::Extent { first: 0, last: 100 };
        let job = Job { recording: app_state::session::RecordingId("r".into()), branch: 0, extent, target: Target::Map, config: ExportConfig::new(extent), destination: None, framed: Framed::default() };
        assert_eq!(refused(&job), None);
        let follow = Job { framed: Framed { camera: Box::new(CameraSpec { mode: CameraMode::Follow, ..CameraSpec::default() }), ..Framed::default() }, ..job.clone() };
        assert_eq!(refused(&follow), Some(FOLLOW_HELD), "Follow is refused rather than exported as the fixed camera");
        let limited = Job { config: ExportConfig { size_limit: Some(20.0), ..job.config }, ..job.clone() };
        assert_eq!(refused(&limited), Some(SIZE_LIMIT_HELD), "a limit is refused rather than ignored");
        let picture = Job { config: ExportConfig { size_limit: Some(20.0), output: Output::Picture, ..job.config }, ..job };
        assert_eq!(refused(&picture), None, "a picture has no size limit");
    }
}
