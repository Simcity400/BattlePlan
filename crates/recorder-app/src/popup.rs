use crate::{
    fault::Notice,
    snapshot::Snapshot,
    words,
};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Session(u64),
    Folder(String),
    Campaign(String),
    Process,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Alert {
    pub title: String,
    pub scope: Scope,
}

const WITHIN_RECORDING: [&str; 4] = [words::STOPPED_EARLY, words::NOT_SAVED, words::HOURS_NOT_RECORDED, words::LOADS_NOT_RECORDED];
const ABOUT_FOLDER: [&str; 2] = [words::FOLDER_UNWRITABLE, words::DISK_FULL];
const ABOUT_CAMPAIGN: [&str; 3] = [words::NOT_CONNECTED, words::ANOTHER_RECORDER, words::NOTHING_RECORDED];

fn opens(notice: &Notice) -> bool {
    notice.failure() && WITHIN_RECORDING.iter().chain(&ABOUT_FOLDER).chain(&ABOUT_CAMPAIGN).any(|title| notice.title == *title)
}

fn scope(notice: &Notice, snapshot: &Snapshot) -> Scope {
    let title = notice.title.as_str();
    if WITHIN_RECORDING.contains(&title) {
        return snapshot.session_key.map_or(Scope::Process, Scope::Session);
    }
    if ABOUT_FOLDER.contains(&title) {
        let folder = notice.details.as_deref().and_then(|details| details.lines().next()).or(snapshot.session.as_deref());
        return folder.map_or(Scope::Process, |folder| Scope::Folder(folder.to_owned()));
    }
    snapshot.campaign.clone().map_or(Scope::Process, Scope::Campaign)
}

pub fn alert(snapshot: &Snapshot) -> Option<Alert> {
    let omitted = words::omitted(snapshot.omitted.as_ref());
    let notice = snapshot.problem.iter().chain(omitted.iter()).find(|notice| opens(notice))?;
    Some(Alert { title: notice.title.clone(), scope: scope(notice, snapshot) })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Clear,
    Fullscreen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Open,
    Toast,
    Close,
}

#[derive(Debug, Default)]
pub struct Popup {
    seen: HashSet<Alert>,
    shown: Option<Alert>,
    auto: bool,
    touched: bool,
    toasted: Option<Alert>,
}

impl Popup {
    pub fn follow(&mut self, current: Option<&Alert>, screen: Screen, panel_open: bool) -> Option<Step> {
        if self.toasted.as_ref() != current {
            self.toasted = None;
        }
        if let Some(shown) = self.shown.clone()
            && current != Some(&shown)
        {
            self.shown = None;
            let untouched = self.auto && !self.touched;
            self.auto = false;
            if current.is_none() && untouched && panel_open {
                return Some(Step::Close);
            }
        }
        let current = current.filter(|alert| !self.seen.contains(*alert))?;
        if self.shown.as_ref() == Some(current) {
            return None;
        }
        if panel_open {
            self.shown = Some(current.clone());
            return None;
        }
        if screen == Screen::Fullscreen {
            if self.toasted.as_ref() == Some(current) {
                return None;
            }
            self.toasted = Some(current.clone());
            return Some(Step::Toast);
        }
        self.shown = Some(current.clone());
        self.auto = true;
        self.touched = false;
        self.toasted = None;
        Some(Step::Open)
    }

    pub fn deferred(&self) -> bool {
        self.toasted.is_some()
    }

    pub fn touched(&mut self) {
        self.touched = true;
    }

    pub fn auto_opened(&self) -> bool {
        self.auto && !self.touched && self.shown.is_some()
    }

    pub fn closed(&mut self) {
        if let Some(shown) = self.shown.take() {
            self.seen.insert(shown);
        }
        self.auto = false;
        self.touched = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fault::Notice,
        snapshot::{OmissionReason, OmittedLoads, Phase},
    };

    fn recording(problem: Option<Notice>) -> Snapshot {
        Snapshot { phase: Phase::Recording, campaign: Some("00000000-0000-4000-8000-000000000000".into()), session_key: Some(3), session: Some(r"C:\Recordings\sessions\7".into()), problem, ..Snapshot::default() }
    }

    #[test]
    fn errors_that_affect_the_recording_open_the_panel_and_warnings_or_action_errors_never_do() {
        for title in [words::STOPPED_EARLY, words::NOT_SAVED, words::HOURS_NOT_RECORDED, words::FOLDER_UNWRITABLE, words::DISK_FULL, words::NOT_CONNECTED, words::ANOTHER_RECORDER, words::NOTHING_RECORDED] {
            assert!(alert(&recording(Some(Notice::failed(title)))).is_some(), "{title} opens");
        }
        for reason in [OmissionReason::Settings, OmissionReason::NotAdmitted] {
            let lost = Snapshot { omitted: Some(OmittedLoads { loads: 2, hours: 12, reason: Some(reason) }), ..recording(None) };
            assert_eq!(alert(&lost).map(|alert| alert.title), Some(words::LOADS_NOT_RECORDED.to_owned()), "{reason:?} lost loads without the user's choice");
        }
        for reason in [OmissionReason::Off, OmissionReason::Elsewhere] {
            let chosen = Snapshot { omitted: Some(OmittedLoads { loads: 2, hours: 12, reason: Some(reason) }), ..recording(None) };
            assert_eq!(alert(&chosen), None, "{reason:?} is the user's choice");
        }
        for quiet in [Notice::warning("Name Not Applied"), Notice::warning(words::FOLDER_UNWRITABLE), Notice::failed("Campaign Unavailable"), Notice::failed("Update Check Failed")] {
            assert_eq!(alert(&recording(Some(quiet.clone()))), None, "{} stays in place", quiet.title);
        }
        assert_eq!(alert(&Snapshot { behind: Some(40), build_warning: Some("unknown build".into()), ..recording(None) }), None, "falling behind and an unrecognised build never open it");
    }

    #[test]
    fn an_error_opens_once_per_identity_and_a_new_session_folder_or_kind_opens_it_again() {
        let mut popup = Popup::default();
        let lost = alert(&recording(Some(Notice::failed(words::HOURS_NOT_RECORDED).quantity("2 Hours")))).unwrap();
        assert_eq!(popup.follow(Some(&lost), Screen::Clear, false), Some(Step::Open));
        assert!(popup.auto_opened());
        assert_eq!(popup.follow(Some(&lost), Screen::Clear, true), None, "more lost hours update the count in place");
        popup.closed();
        let more = alert(&recording(Some(Notice::failed(words::HOURS_NOT_RECORDED).quantity("9 Hours")))).unwrap();
        assert_eq!(more, lost, "the identity is the kind and the session, never the count");
        assert_eq!(popup.follow(Some(&more), Screen::Clear, false), None, "the same ongoing error never reopens the popup");
        let next_session = alert(&Snapshot { session_key: Some(4), ..recording(Some(Notice::failed(words::HOURS_NOT_RECORDED))) }).unwrap();
        assert_eq!(popup.follow(Some(&next_session), Screen::Clear, false), Some(Step::Open), "a new session opens it again");
        popup.closed();
        let disk = |folder: &str| alert(&recording(Some(Notice::failed(words::DISK_FULL).details(folder)))).unwrap();
        assert_eq!(popup.follow(Some(&disk(r"D:\Recordings")), Screen::Clear, false), Some(Step::Open));
        popup.closed();
        assert_eq!(popup.follow(Some(&disk(r"D:\Recordings")), Screen::Clear, false), None);
        assert_eq!(popup.follow(Some(&disk(r"E:\Other")), Screen::Clear, false), Some(Step::Open), "another folder opens it again");
        assert_eq!(Popup::default().follow(Some(&lost), Screen::Clear, false), Some(Step::Open), "seen errors aren't saved, so a restart shows a still-present one once more");
    }

    #[test]
    fn a_resolved_error_closes_an_untouched_popup_and_leaves_one_the_user_clicked() {
        let mut popup = Popup::default();
        let full = alert(&recording(Some(Notice::failed(words::DISK_FULL).details(r"D:\Recordings")))).unwrap();
        assert_eq!(popup.follow(Some(&full), Screen::Clear, false), Some(Step::Open));
        assert_eq!(popup.follow(None, Screen::Clear, true), Some(Step::Close), "writing resumed, so the untouched popup closes itself");
        assert_eq!(popup.follow(Some(&full), Screen::Clear, false), Some(Step::Open), "an error that resolved and came back is shown again");
        popup.touched();
        assert!(!popup.auto_opened(), "a click turns the popup into the ordinary panel");
        assert_eq!(popup.follow(None, Screen::Clear, true), None, "a popup the user touched stays until Close");
        let mut opened = Popup::default();
        assert_eq!(opened.follow(Some(&full), Screen::Clear, true), None, "an error arriving in a panel the user opened shows in place");
        opened.closed();
        assert_eq!(opened.follow(Some(&full), Screen::Clear, false), None, "and closing that panel marks it seen");
    }

    #[test]
    fn over_an_exclusive_fullscreen_game_a_notification_fires_and_the_window_waits_until_the_screen_clears() {
        let mut popup = Popup::default();
        let stopped = alert(&recording(Some(Notice::failed(words::STOPPED_EARLY)))).unwrap();
        assert_eq!(popup.follow(Some(&stopped), Screen::Fullscreen, false), Some(Step::Toast));
        assert_eq!(popup.follow(Some(&stopped), Screen::Fullscreen, false), None, "one notification per error");
        assert_eq!(popup.follow(Some(&stopped), Screen::Clear, false), Some(Step::Open), "the deferred window opens once the game leaves fullscreen");
        let mut windowed = Popup::default();
        assert_eq!(windowed.follow(Some(&stopped), Screen::Clear, false), Some(Step::Open), "otherwise no notification, only the window");
    }
}
