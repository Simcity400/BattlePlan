use app_state::app::{App, AppEvent};
use app_state::leaving::Leave;
use app_state::update::{Offer, UpdateEvent, Updating};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};
use crate::icons::Icon;

pub const TRY_AGAIN: &str = "Try Again";
pub const DOWNLOAD: &str = "Download";
pub const RESTART: &str = "Restart";
pub const LATER: &str = "Later";
pub const UPDATE: &str = "Update";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Check,
    Download,
    Restart,
}

pub const UPDATE_AVAILABLE: &str = "Update Available";
pub const VERSION_AVAILABLE: &str = "Other Version Available";
pub const DOWNLOADING: &str = "Downloading Update";
pub const UPDATE_READY: &str = "Update Ready";
pub const UPDATE_BLOCKED: &str = "Update Blocked";
pub const INSTALLING: &str = "Installing Update";
pub const CHECK_FAILED: &str = "Update Check Failed";
pub const DOWNLOAD_FAILED: &str = "Download Failed";
pub const INSTALL_FAILED: &str = "Install Failed";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub title: &'static str,
    pub quantity: Option<String>,
    pub technical: Option<String>,
    pub action: Option<(&'static str, Step)>,
    pub failed: bool,
}

impl Entry {
    pub fn status(&self) -> kit_ui::Status<'_> {
        let shown = match &self.technical {
            Some(technical) if self.failed => chrome_controls::status::failure(self.title, "", technical),
            _ => kit_ui::Status::new(kit_ui::StatusTone::Quiet, self.title),
        };
        let shown = match self.action {
            Some((label, _)) => shown.action(label),
            None => shown,
        };
        match &self.quantity {
            Some(quantity) => shown.quantity(quantity),
            None => shown,
        }
    }
}

fn entry(title: &'static str, quantity: Option<String>, technical: Option<&String>, action: Option<(&'static str, Step)>) -> Option<Entry> {
    Some(Entry { title, quantity, technical: technical.cloned(), failed: technical.is_some(), action })
}

pub fn of(state: &Updating) -> Option<Entry> {
    let named = |version: &str| Some(format!("BattlePlan {version}"));
    match state {
        Updating::Disabled { .. } | Updating::Idle { .. } | Updating::Checking { .. } | Updating::UpToDate { .. } => None,
        Updating::CheckFailed { why, .. } => entry(CHECK_FAILED, None, Some(why), Some((TRY_AGAIN, Step::Check))),
        Updating::Available { version, offer } => entry(if *offer == Offer::Update { UPDATE_AVAILABLE } else { VERSION_AVAILABLE }, named(version), None, Some((DOWNLOAD, Step::Download))),
        Updating::Downloading { version, percent, .. } => entry(DOWNLOADING, Some(format!("BattlePlan {version} · {percent}%")), None, None),
        Updating::DownloadFailed { why, .. } => entry(DOWNLOAD_FAILED, None, Some(why), Some((TRY_AGAIN, Step::Download))),
        Updating::Downloaded { version, .. } => entry(UPDATE_READY, named(version), None, Some((RESTART, Step::Restart))),
        Updating::Blocked { version, why, .. } => entry(UPDATE_BLOCKED, named(version), Some(why), None),
        Updating::Installing { version, .. } => entry(INSTALLING, named(version), None, None),
        Updating::InstallFailed { why, .. } => entry(INSTALL_FAILED, None, Some(why), Some((TRY_AGAIN, Step::Restart))),
    }
}

fn event(step: Step) -> AppEvent {
    match step {
        Step::Check => AppEvent::Update(UpdateEvent::Check),
        Step::Download => AppEvent::Update(UpdateEvent::Download),
        Step::Restart => AppEvent::Leave(Leave::Restart),
    }
}

pub fn popover_id() -> egui::Id {
    egui::Id::new("sidebar update")
}

pub fn draw(ui: &mut egui::Ui, kit: &Kit, at: egui::Rect, app: &App, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let Some(shown) = of(app.update().state()) else { return };
    let id = popover_id();
    let size = chrome_controls::metrics::shell_icon_button(c);
    let button = ui.put(at, |ui: &mut egui::Ui| chrome_controls::icon_button(ui, c, &kit.tokens, size, Icon::Download, shown.title, chrome_controls::Availability::Open));
    let button = kit_ui::on_hover_tooltip(button, kit, shown.title, false);
    let dot = egui::pos2(at.right() - c.notice_gap, at.top() + c.notice_gap);
    let dot_ink = if shown.failed { kit.ink(c.warning_mark) } else { kit.ink(c.primary_band) };
    ui.painter().circle_filled(dot, c.aircraft_status_dot_radius, dot_ink);
    if button.clicked() {
        kit_ui::popover_toggle(ui.ctx(), id, Some(button.id));
    }
    if !kit_ui::popover_is_open(ui.ctx(), id) {
        return;
    }
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(button.rect), UPDATE).align(kit_ui::PopoverAlign::Start).width(c.notice_max_width).padding(egui::Vec2::splat(c.widget_menu_pad)).opener(kit_ui::popover_opener(ui.ctx(), id));
    let mut close = false;
    crate::menu::popover(ui.ctx(), kit, config, |m| {
        let status = shown.status();
        let press = m.status(id.with("status"), &status);
        let act = kit_ui::status_act(press, &status, || shown.action.map(|(_, step)| Act::app(event(step))));
        if let Some(act) = act {
            close = matches!(act, Act::App(_));
            acts.push(act);
        }
        let c = m.kit.c;
        m.boxed(taffy::Style { padding: crate::menu::build::pad(c.menu_row_pad_x, 0.0), ..crate::menu::build::row(0.0) }, |m| {
            if m.button_as(id.with("later"), Kind::Quiet, Size::Small, None, LATER, true).clicked() {
                close = true;
            }
        });
    });
    if close {
        kit_ui::popover_close(ui.ctx(), id, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_update_entry_shows_only_news_and_offers_the_next_step() {
        assert_eq!(of(&Updating::Idle { due: 1.0 }), None);
        assert_eq!(of(&Updating::UpToDate { version: "1.0".into(), due: 1.0 }), None);
        assert_eq!(of(&Updating::Disabled { why: "off".into() }), None);
        let available = of(&Updating::Available { version: "2.0".into(), offer: Offer::Update }).expect("an offer is news");
        assert_eq!((available.title, available.quantity.as_deref(), available.action), (UPDATE_AVAILABLE, Some("BattlePlan 2.0"), Some((DOWNLOAD, Step::Download))));
        assert_eq!(of(&Updating::Available { version: "1.9".into(), offer: Offer::Downgrade }).map(|entry| entry.title), Some(VERSION_AVAILABLE));
        let downloading = of(&Updating::Downloading { token: serde_json::from_str("1").expect("a token"), version: "2.0".into(), offer: Offer::Update, percent: 40 }).expect("a download is news");
        assert_eq!((downloading.title, downloading.quantity.as_deref(), downloading.action), (DOWNLOADING, Some("BattlePlan 2.0 · 40%"), None));
        let ready = of(&Updating::Downloaded { version: "2.0".into(), offer: Offer::Update }).expect("a downloaded update is news");
        assert_eq!((ready.title, ready.action), (UPDATE_READY, Some((RESTART, Step::Restart))), "the restart is offered once, with no sentence about it");
        for (state, step, title) in [
            (Updating::CheckFailed { why: "error sending request for url (https://example.invalid/feed.json): connection refused".into(), due: 1.0 }, Step::Check, CHECK_FAILED),
            (Updating::DownloadFailed { version: "2.0".into(), offer: Offer::Update, why: "offline".into() }, Step::Download, DOWNLOAD_FAILED),
            (Updating::InstallFailed { version: "2.0".into(), offer: Offer::Update, why: r"C:\Program Files\BattlePlan: Access is denied. (os error 5)".into() }, Step::Restart, INSTALL_FAILED),
        ] {
            let failed = of(&state).expect("a failure is news");
            assert!(failed.failed && failed.title == title && failed.action == Some((TRY_AGAIN, step)), "{failed:?}");
            let status = failed.status();
            assert!(status.reason.is_none_or(|reason| !reason.contains("://") && !reason.contains("os error")), "the raw blocker stays behind Details: {status:?}");
            assert_eq!(status.details.or(status.reason), failed.technical.as_deref());
        }
        assert_eq!(event(Step::Restart), AppEvent::Leave(Leave::Restart), "a restart goes through the unsaved-changes guard");
    }

    #[test]
    fn the_sidebar_update_entry_downloads_an_offered_update_from_its_popover() {
        use app_state::app::{AppEffect, Start};
        use app_state::update::{Found, UpdateEffect};
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let start = Start {
            catalogue: crate::catalogue::build(),
            pages: app_state::notice::Restored::Missing,
            settings: app_state::notice::Restored::Missing,
            notes: app_state::notice::Restored::Missing,
            updates_off: None,
            content_ready: true,
            launch: None,
            session: app_state::settings::Folders::default(),
            set_aside: app_state::settings::Folders::default(),
            paths: app_state::settings::PathSyntax::Unix,
            grid: app_state::layout::GridMetrics { row: 16.0, gap: 8.0 },
        };
        let mut app = App::new(start).0;
        let checked = app.step(AppEvent::Update(UpdateEvent::Check)).effects();
        let Some(token) = checked.iter().find_map(|effect| match effect {
            AppEffect::Update(UpdateEffect::Check { token }) => Some(*token),
            _ => None,
        }) else {
            panic!("{checked:?}")
        };
        app.step(AppEvent::Update(UpdateEvent::Checked { token, found: Found::Available { version: "2.0".into(), offer: Offer::Update } }));
        let at = egui::Rect::from_min_size(egui::pos2(10.0, 560.0), egui::Vec2::splat(kit.c.gear_size));
        let frame = |events: Vec<egui::Event>| {
            let mut acts = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), events, ..Default::default() }, |ui| draw(ui, &kit, at, &app, &mut acts));
            out.textures_delta.clear();
            let found = |label: &str| out.platform_output.accesskit_update.as_ref().and_then(|update| update.nodes.iter().find(|(_, node)| node.label() == Some(label)).and_then(|(_, node)| node.bounds()));
            (found(UPDATE_AVAILABLE), found(DOWNLOAD), acts)
        };
        let click = |rect: egui::accesskit::Rect| {
            let pos = egui::pos2(((rect.x0 + rect.x1) / 2.0) as f32, ((rect.y0 + rect.y1) / 2.0) as f32);
            let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            vec![egui::Event::PointerMoved(pos), press(true), press(false)]
        };
        frame(Vec::new());
        let (button, download, _) = frame(Vec::new());
        assert!(download.is_none(), "the popover waits for a click");
        let button = button.expect("the sidebar shows the update entry, named by the offer");
        frame(click(button));
        frame(Vec::new());
        let (_, download, _) = frame(Vec::new());
        let download = download.expect("the popover offers Download");
        let (_, _, acts) = frame(click(download));
        assert_eq!(acts, [Act::app(AppEvent::Update(UpdateEvent::Download))]);
    }
}
