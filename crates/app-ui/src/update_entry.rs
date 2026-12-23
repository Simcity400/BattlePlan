use app_state::app::{App, AppEvent};
use app_state::leaving::Leave;
use app_state::update::{Offer, UpdateEvent, Updating};

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kit};

pub const CHECK: &str = "Check For Updates";
pub(crate) const CHECKING: &str = "Checking For Updates";
pub const INSTALLING: &str = "Installing Update";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Check,
    Download,
    Restart,
}

pub use chrome_controls::update::Glyph;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pill {
    pub glyph: Glyph,
    pub name: String,
    pub tip: Option<String>,
    pub step: Option<Step>,
    pub failed: bool,
}

impl Pill {
    fn new(glyph: Glyph, name: impl Into<String>, step: Option<Step>) -> Self {
        Pill { glyph, name: name.into(), tip: None, step, failed: false }
    }

    fn failed(mut self, why: &str) -> Self {
        self.failed = true;
        self.tip = Some(why.to_owned());
        self
    }

    pub fn tip(&self) -> &str {
        self.tip.as_deref().unwrap_or(&self.name)
    }
}

pub(crate) fn download_name(version: &str, offer: Offer) -> String {
    match offer {
        Offer::Update => format!("Download Update {version}"),
        Offer::Downgrade => format!("Download {version}"),
    }
}

pub(crate) fn restart_name(version: &str, offer: Offer) -> String {
    match offer {
        Offer::Update => format!("Restart To Update To {version}"),
        Offer::Downgrade => format!("Restart To Switch To {version}"),
    }
}

pub fn of(state: &Updating) -> Pill {
    match state {
        Updating::Disabled { why } => Pill { tip: Some(why.clone()), ..Pill::new(Glyph::Check, "Updates Unavailable", None) },
        Updating::NoStableRelease => Pill { tip: Some("No stable release available".into()), ..Pill::new(Glyph::Check, CHECK, Some(Step::Check)) },
        Updating::Idle | Updating::UpToDate { .. } | Updating::CheckFailed { .. } => Pill::new(Glyph::Check, CHECK, Some(Step::Check)),
        Updating::Checking { .. } => Pill::new(Glyph::Checking, CHECKING, None),
        Updating::Available { version, offer } => Pill::new(Glyph::Available, download_name(version, *offer), Some(Step::Download)),
        Updating::Downloading { percent, .. } => Pill::new(Glyph::Downloading(*percent), format!("Downloading Update · {}", widget_core::format::percent_text(percent)), None),
        Updating::DownloadFailed { version, offer, why } => Pill::new(Glyph::Available, download_name(version, *offer), Some(Step::Download)).failed(why),
        Updating::Downloaded { version, offer } => Pill::new(Glyph::Ready, restart_name(version, *offer), Some(Step::Restart)),
        Updating::Blocked { version, offer, why } => Pill::new(Glyph::Ready, restart_name(version, *offer), None).failed(why),
        Updating::Installing { .. } => Pill::new(Glyph::Ready, INSTALLING, None),
        Updating::InstallFailed { version, offer, why } => Pill::new(Glyph::Ready, restart_name(version, *offer), Some(Step::Restart)).failed(why),
    }
}

pub fn about(state: &Updating) -> Option<(String, Option<AppEvent>)> {
    let check = Some(event(Step::Check));
    Some(match state {
        Updating::Disabled { .. } => return None,
        Updating::Idle | Updating::CheckFailed { .. } => (CHECK.to_owned(), check),
        Updating::NoStableRelease => ("No Stable Release".to_owned(), check),
        Updating::UpToDate { .. } => ("Up To Date".to_owned(), check),
        Updating::Checking { .. } => ("Checking".to_owned(), None),
        Updating::Available { .. } | Updating::DownloadFailed { .. } => ("Download".to_owned(), Some(event(Step::Download))),
        Updating::Downloading { percent, .. } => (format!("Downloading {}", widget_core::format::percent_text(percent)), None),
        Updating::Downloaded { offer, .. } | Updating::InstallFailed { offer, .. } => (if *offer == Offer::Downgrade { "Restart To Switch" } else { "Restart To Update" }.to_owned(), Some(event(Step::Restart))),
        Updating::Blocked { offer, .. } => (if *offer == Offer::Downgrade { "Restart To Switch" } else { "Restart To Update" }.to_owned(), None),
        Updating::Installing { .. } => (INSTALLING.to_owned(), None),
    })
}

fn event(step: Step) -> AppEvent {
    match step {
        Step::Check => AppEvent::Update(UpdateEvent::Check),
        Step::Download => AppEvent::Update(UpdateEvent::Download),
        Step::Restart => AppEvent::Leave(Leave::Restart),
    }
}

pub fn draw(ui: &mut egui::Ui, kit: &Kit, at: egui::Rect, app: &App, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let shown = of(app.update().state());
    let availability = if shown.step.is_some() { chrome_controls::Availability::Open } else { chrome_controls::Availability::Held(shown.tip()) };
    let button = ui.put(at, |ui: &mut egui::Ui| chrome_controls::update::sidebar_button(ui, c, &kit.tokens, shown.glyph, &shown.name, availability));
    let notes = app.update().release_notes();
    let button = if !shown.failed && matches!(shown.step, Some(Step::Download | Step::Restart)) && !notes.is_empty() {
        let title = if shown.step == Some(Step::Restart) { "Ready to restart" } else { "Update available" };
        release_popover(&button, kit, title, notes);
        button
    } else {
        kit_ui::on_hover_tooltip(button, kit, shown.tip(), false)
    };
    let marks = chrome_controls::update::marks(c, &kit.frame, &kit.tokens, button.rect, shown.glyph, shown.failed, ui.input(|input| input.time), kit.reduced);
    ui.painter().extend(marks.shapes);
    if let Some((rect, icon, ink)) = marks.badge {
        crate::icons::paint(ui.painter(), rect, icon, ink);
    }
    if marks.turning {
        ui.ctx().request_repaint();
    }
    if button.clicked()
        && let Some(step) = shown.step
    {
        acts.push(Act::app(event(step)));
    }
}

#[derive(Clone, Copy, Default)]
struct ReleaseHover {
    panel: Option<egui::Rect>,
    suppressed: bool,
    link_focus: bool,
}

fn release_popover(button: &egui::Response, kit: &Kit, title: &str, notes: &[app_state::update::ReleaseNote]) {
    let ctx = &button.ctx;
    let c = &kit.c;
    let id = button.id.with("update release notes");
    let card_id = id.with("card");
    let mut hover = ctx.data(|data| data.get_temp::<ReleaseHover>(id)).unwrap_or_default();
    let over_button = button.hovered() || ctx.pointer_hover_pos().is_some_and(|at| button.rect.contains(at));
    let over_panel = hover.panel.is_some_and(|rect| ctx.pointer_hover_pos().is_some_and(|at| rect.expand(c.popover_gap).contains(at)));
    let focused = button.has_focus() && chrome_controls::focus::keyboard_led(ctx);
    if !over_button && !over_panel && !focused && !hover.link_focus {
        if hover.panel.is_some() {
            crate::menu::host::clear_hover_backdrop(ctx, card_id);
            kit_ui::record_active_popover(ctx, card_id, false);
        }
        ctx.data_mut(|data| data.remove::<ReleaseHover>(id));
        return;
    }
    if button.clicked() || (hover.panel.is_some() && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))) {
        if hover.link_focus {
            button.request_focus();
        }
        crate::menu::host::clear_hover_backdrop(ctx, card_id);
        kit_ui::record_active_popover(ctx, card_id, false);
        hover.suppressed = true;
        hover.panel = None;
        hover.link_focus = false;
    }
    if !hover.suppressed {
        let viewport = ctx.content_rect();
        let width = (viewport.width() - c.popover_edge - c.popover_edge).clamp(1.0, c.tooltip_max_width);
        let fallback_rows = c.tooltip_rows_count as usize;
        if let Some(shown) = egui::Popup::from_response(button)
            .id(card_id)
            .open(true)
            .align(egui::RectAlign::RIGHT_START)
            .gap(0.0)
            .width(width)
            .frame(egui::Frame::new().inner_margin(Kit::margin(c.tooltip_pad_x, c.tooltip_pad_y)))
            .show(|ui| {
                ui.set_max_width((width - c.tooltip_pad_x - c.tooltip_pad_x).max(1.0));
                let top = ui.cursor().top();
                ui.heading(title);
                if let Some(latest) = notes.first() {
                    ui.label(egui::RichText::new(release_caption(latest)).small().weak());
                }
                ui.add_space(c.tooltip_head_gap);
                let room = viewport.height() - (ui.cursor().top() - top) - c.tooltip_pad_y - c.tooltip_pad_y - c.popover_edge - c.popover_edge;
                let list_height = room.clamp(1.0, c.tooltip_max_width);
                let mut link_focus = false;
                egui::ScrollArea::vertical().max_height(list_height).show(ui, |ui| {
                    for (index, note) in notes.iter().enumerate() {
                        if index == 0 {
                            ui.strong("What’s changed");
                        } else {
                            ui.add_space(c.tooltip_head_gap);
                            ui.separator();
                            ui.label(egui::RichText::new(release_caption(note)).small().weak());
                        }
                        if note.changes != 0 {
                            let count = note.changes;
                            let unit = if count == 1 { "change" } else { "changes" };
                            ui.label(egui::RichText::new(format!("{count} {unit} in this release")).small().weak());
                        }
                        ui.add_space(c.popover_gap);
                        if let Some(highlights) = &note.highlights {
                            for highlight in highlights {
                                release_bullet(ui, kit, Some(&highlight.label), &highlight.detail);
                            }
                            if highlights.is_empty() && release_more(note, fallback_rows) == 0 {
                                ui.label("No user-facing highlights listed.");
                            }
                        } else if !note.pulls.is_empty() {
                            for (_, title) in note.pulls.iter().take(fallback_rows) {
                                release_bullet(ui, kit, None, title);
                            }
                        } else if note.changes > 0 {
                            ui.label("See the release notes for details.");
                        } else {
                            ui.label("No changes listed.");
                        }
                        let version = note.version.trim_start_matches('v');
                        if !version.is_empty() && version.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+')) {
                            ui.add_space(c.tooltip_head_gap);
                            link_focus |= ui.hyperlink_to(release_link_label(release_more(note, fallback_rows)), format!("https://github.com/Simcity400/BattlePlan/releases/tag/v{version}")).has_focus();
                        }
                    }
                });
                link_focus
            })
        {
            crate::menu::host::hover_backdrop(ctx, kit, &shown.response);
            kit_ui::record_active_popover(ctx, card_id, true);
            hover.panel = Some(shown.response.rect);
            hover.link_focus = shown.inner;
        }
    }
    ctx.data_mut(|data| data.insert_temp(id, hover));
}

fn release_more(note: &app_state::update::ReleaseNote, fallback_rows: usize) -> u32 {
    if note.highlights.is_some() {
        note.more.unwrap_or(0)
    } else {
        note.changes.saturating_sub(note.pulls.len().min(fallback_rows) as u32)
    }
}

fn release_link_label(more: u32) -> String {
    match more {
        0 => "View release on GitHub ↗".into(),
        1 => "1 more change on GitHub ↗".into(),
        _ => format!("{more} more changes on GitHub ↗"),
    }
}

fn release_caption(note: &app_state::update::ReleaseNote) -> String {
    let version = format!("v{}", note.version.trim_start_matches('v'));
    match note.date.as_deref().and_then(|date| date.get(..10)) {
        Some(date) => format!("{version} · {date}"),
        None => version,
    }
}

fn release_bullet(ui: &mut egui::Ui, kit: &Kit, lead: Option<&str>, detail: &str) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.horizontal_top(|ui| {
        ui.label(egui::RichText::new("•").weak());
        let mut row = egui::text::LayoutJob::default();
        if let Some(lead) = lead {
            let lead = lead.trim_end_matches(['.', ':']);
            row.append(&format!("{lead}. "), 0.0, egui::TextFormat::simple(font.clone(), ui.visuals().strong_text_color()));
        }
        row.append(detail, 0.0, egui::TextFormat::simple(font, ui.visuals().text_color()));
        ui.add(egui::Label::new(row).wrap());
    });
    ui.add_space(kit.c.popover_gap);
}
