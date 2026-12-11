use app_state::notice::About;

pub const DEVICE: &str = "graphics device";
pub const DASHBOARD: &str = "dashboard";
pub const WATCHER: &str = "recordings folder watcher";
pub const REFUSED: &str = "refused";
pub const FRAME: &str = "frame";
pub const DETAIL: &str = "detail window";
pub const FLAGS: &str = "flags";
pub const DETECT: &str = "folder detection";
pub const BACKDROP_IMAGE: &str = "backdrop image";
pub const BACKDROP_CLEAR: &str = "clear backdrop";
pub const THEME: &str = "theme";
pub const EXPORT: &str = "Video Export";
pub const UNCONFIRMED: &str = "Saved, but not confirmed on disk";
pub const JOB: &str = "job";

pub const NOTICE: &str = "Notice";
pub const GRAPHICS_RESET: &str = "Graphics Device Reset";
pub const DASHBOARD_NOT_DRAWN: &str = "Dashboard Not Drawn";
pub const FOLDER_NOT_WATCHED: &str = "Recordings Folder Not Watched";
pub const CHANGE_REFUSED: &str = "Change Refused";
pub const WINDOW_NOT_DRAWN: &str = "Window Not Drawn";
pub const DETAIL_UNAVAILABLE: &str = "Detail Window Unavailable";
pub const FLAGS_UNAVAILABLE: &str = "Art Could Not Be Loaded";
pub const FOLDERS_UNDETECTED: &str = "Folders Not Found";
pub const BACKDROP_UNAVAILABLE: &str = "Backdrop Unavailable";
pub const CLEAR_BACKDROP_UNAVAILABLE: &str = "Clear Backdrop Unavailable";
pub const THEME_UNAVAILABLE: &str = "Theme Unavailable";
pub const EXPORT_FAILED: &str = "Export Failed";
pub const COUNTRY_UNAVAILABLE: &str = "Country Unavailable";
pub const STYLES_NOT_RELOADED: &str = "Styles Not Reloaded";
pub const SAVE_UNCONFIRMED: &str = "Save Unconfirmed";
pub const TASK_FAILED: &str = "Task Failed";
pub const SETTINGS_NOT_RESTORED: &str = "Settings Not Restored";
pub const PAGES_NOT_RESTORED: &str = "Pages Not Restored";
pub const NOTES_NOT_RESTORED: &str = "Notes Not Restored";
pub const FILE_NOT_RESTORED: &str = "Saved File Not Restored";
pub const NOT_BUILT: &str = "Not Built Yet";
pub const UPDATE_CHECK_FAILED: &str = "Update Check Failed";
pub const UPDATE_NOT_DOWNLOADED: &str = "Update Not Downloaded";
pub const UPDATE_DOWNLOADED: &str = "Update Downloaded";

pub fn title(about: &About) -> &'static str {
    match about {
        About::Fact(fact) => match fact.as_str() {
            DEVICE => GRAPHICS_RESET,
            DASHBOARD => DASHBOARD_NOT_DRAWN,
            WATCHER => FOLDER_NOT_WATCHED,
            REFUSED => CHANGE_REFUSED,
            FRAME => WINDOW_NOT_DRAWN,
            DETAIL => DETAIL_UNAVAILABLE,
            FLAGS | crate::library_ops::FLAGS => FLAGS_UNAVAILABLE,
            DETECT => FOLDERS_UNDETECTED,
            BACKDROP_IMAGE => BACKDROP_UNAVAILABLE,
            BACKDROP_CLEAR => CLEAR_BACKDROP_UNAVAILABLE,
            THEME => THEME_UNAVAILABLE,
            EXPORT => EXPORT_FAILED,
            crate::header::HEADER => COUNTRY_UNAVAILABLE,
            app_state::update::CHECK_FAILED_NOTICE => UPDATE_CHECK_FAILED,
            app_state::update::DOWNLOAD_FAILED_NOTICE => UPDATE_NOT_DOWNLOADED,
            app_state::update::DOWNLOADED_NOTICE => UPDATE_DOWNLOADED,
            crate::dev_styles::NOTICE | crate::dev_session::NOTICE => STYLES_NOT_RELOADED,
            other if other.starts_with(UNCONFIRMED) => SAVE_UNCONFIRMED,
            other if other.ends_with(JOB) => TASK_FAILED,
            _ => NOTICE,
        },
        About::Document(document) => match document.as_str() {
            <app_state::settings::Settings as app_state::document::Document>::NAME => SETTINGS_NOT_RESTORED,
            <app_state::layout::PagesDocument as app_state::document::Document>::NAME => PAGES_NOT_RESTORED,
            <app_state::session::CampaignNotes as app_state::document::Document>::NAME => NOTES_NOT_RESTORED,
            _ => FILE_NOT_RESTORED,
        },
        About::Refusal(_) => CHANGE_REFUSED,
        About::NotBuilt(_) => NOT_BUILT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_notice_the_app_posts_has_a_title_case_name_and_unknown_ones_fall_back_to_notice() {
        let facts = [DEVICE, DASHBOARD, WATCHER, REFUSED, FRAME, DETAIL, FLAGS, crate::library_ops::FLAGS, DETECT, BACKDROP_IMAGE, BACKDROP_CLEAR, THEME, EXPORT, crate::header::HEADER, crate::dev_styles::NOTICE, crate::dev_session::NOTICE, app_state::update::CHECK_FAILED_NOTICE, app_state::update::DOWNLOAD_FAILED_NOTICE, app_state::update::DOWNLOADED_NOTICE];
        for fact in facts {
            assert_ne!(title(&About::Fact(fact.into())), NOTICE, "{fact} has its own name");
        }
        assert_eq!(title(&About::Fact(format!("{UNCONFIRMED} C:\\out\\Army.mp4"))), SAVE_UNCONFIRMED);
        assert_eq!(title(&About::Fact(format!("thumbnail {JOB}"))), TASK_FAILED);
        assert_eq!(title(&About::Fact("something new".into())), NOTICE);
        assert_eq!(title(&About::Document(<app_state::settings::Settings as app_state::document::Document>::NAME.into())), SETTINGS_NOT_RESTORED);
    }
}
