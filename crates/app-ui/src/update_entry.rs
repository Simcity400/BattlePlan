use app_state::app::{App, AppEvent};
use app_state::leaving::Leave;
use app_state::update::{Offer, UpdateEvent, Updating};
use scene_style::TypeRole;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub label: String,
    pub detail: Option<String>,
    pub action: Option<(&'static str, Step)>,
    pub failed: bool,
}

fn entry(label: String, detail: Option<String>, action: Option<(&'static str, Step)>, failed: bool) -> Option<Entry> {
    Some(Entry { label, detail, action, failed })
}

pub fn of(state: &Updating) -> Option<Entry> {
    let to = |offer: Offer, version: &str| match offer {
        Offer::Update => format!("update to BattlePlan {version}"),
        Offer::Downgrade => format!("switch to BattlePlan {version}"),
    };
    match state {
        Updating::Disabled { .. } | Updating::Idle { .. } | Updating::Checking { .. } | Updating::UpToDate { .. } => None,
        Updating::CheckFailed { why, .. } => entry("Couldn’t check for updates.".into(), Some(why.clone()), Some((TRY_AGAIN, Step::Check)), true),
        Updating::Available { version, offer } => entry(format!("You can {}.", to(*offer, version)), None, Some((DOWNLOAD, Step::Download)), false),
        Updating::Downloading { version, percent, .. } => entry(format!("Downloading BattlePlan {version} · {percent}%"), None, None, false),
        Updating::DownloadFailed { why, .. } => entry("Couldn’t download the update.".into(), Some(why.clone()), Some((TRY_AGAIN, Step::Download)), true),
        Updating::Downloaded { version, offer } => entry(format!("Restart to {}", to(*offer, version)), Some("BattlePlan closes and opens again. Unsaved changes are asked about first.".into()), Some((RESTART, Step::Restart)), false),
        Updating::Blocked { version, why, .. } => entry(format!("BattlePlan {version} is downloaded."), Some(why.clone()), None, true),
        Updating::Installing { version, .. } => entry(format!("Installing BattlePlan {version}…"), None, None, false),
        Updating::InstallFailed { why, .. } => entry("Couldn’t install the update.".into(), Some(why.clone()), Some((TRY_AGAIN, Step::Restart)), true),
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
    let button = ui.put(at, |ui: &mut egui::Ui| chrome_controls::icon_button(ui, c, &kit.tokens, size, Icon::Download, &shown.label, chrome_controls::Availability::Open));
    let button = kit_ui::on_hover_tooltip(button, kit, &shown.label, false);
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
        let c = m.kit.c;
        m.boxed(taffy::Style { padding: crate::menu::build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..crate::menu::build::column(c.menu_item_gap) }, |m| {
            m.wrapped(&shown.label, TypeRole::BodyStrong, c.overlay_ink);
            if let Some(detail) = &shown.detail {
                m.wrapped(detail, TypeRole::Label, c.quiet_ink);
            }
            m.row(c.popover_gap, |m| {
                if let Some((label, step)) = shown.action
                    && m.button_as(id.with("step"), Kind::Primary, Size::Small, None, label, true).clicked()
                {
                    acts.push(Act::app(event(step)));
                    close = true;
                }
                if m.button_as(id.with("later"), Kind::Quiet, Size::Small, None, LATER, true).clicked() {
                    close = true;
                }
            });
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
        assert_eq!((available.label.as_str(), available.action), ("You can update to BattlePlan 2.0.", Some((DOWNLOAD, Step::Download))));
        assert_eq!(of(&Updating::Available { version: "1.9".into(), offer: Offer::Downgrade }).map(|entry| entry.label), Some("You can switch to BattlePlan 1.9.".into()));
        let downloading = of(&Updating::Downloading { token: serde_json::from_str("1").expect("a token"), version: "2.0".into(), offer: Offer::Update, percent: 40 }).expect("a download is news");
        assert_eq!((downloading.label.as_str(), downloading.action), ("Downloading BattlePlan 2.0 · 40%", None));
        let ready = of(&Updating::Downloaded { version: "2.0".into(), offer: Offer::Update }).expect("a downloaded update is news");
        assert_eq!((ready.label.as_str(), ready.action), ("Restart to update to BattlePlan 2.0", Some((RESTART, Step::Restart))));
        for (state, step) in [
            (Updating::CheckFailed { why: "offline".into(), due: 1.0 }, Step::Check),
            (Updating::DownloadFailed { version: "2.0".into(), offer: Offer::Update, why: "offline".into() }, Step::Download),
            (Updating::InstallFailed { version: "2.0".into(), offer: Offer::Update, why: "denied".into() }, Step::Restart),
        ] {
            let failed = of(&state).expect("a failure is news");
            assert!(failed.failed && failed.detail.is_some() && failed.action == Some((TRY_AGAIN, step)), "{failed:?}");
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
            (found("You can update to BattlePlan 2.0."), found(DOWNLOAD), acts)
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
