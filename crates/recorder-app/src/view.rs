use crate::{
    commands::SettingsPatch,
    fault::{Fix, Notice},
    flags::FlagImage,
    kit::{self, Kind, Kit},
    model::{Act, AskKind, Focus, Model, View},
    recordings::{Saved, Status as Row, Unsaved},
    snapshot::Light,
    words::{self, Dot, Head, HeadAction},
};
use chrome_controls::status::{self, Hooks, Layout, Press, Status, Tone};
use app_update::{Action, Channel, UpdateState};
use egui::{Color32, Response, Sense, TextureHandle, Ui, Vec2};
use replay_data::scope::CaptureMode;
use replay_settings::recorder_settings::NextLoad;
use scene_style::{ColourRole, SpaceRole, TypeRole};
use std::collections::HashMap;

pub const BROWSE: &str = "Choose…";
const LIST_HEIGHT: f32 = 380.0;
const FLAG: Vec2 = Vec2::new(30.0, 20.0);
const ROW_FLAG: Vec2 = Vec2::new(21.0, 14.0);

const KEPT_FRAMES: u64 = 60;

#[derive(Default)]
pub struct Pictures {
    flags: HashMap<(u32, u32, u64, [u32; 2]), (TextureHandle, u64)>,
    frame: u64,
    glyphs: HashMap<(u8, bool), TextureHandle>,
}

fn hash(pixels: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    pixels.hash(&mut hasher);
    hasher.finish()
}

impl Pictures {
    fn flag(&mut self, ctx: &egui::Context, flag: &FlagImage, size: Vec2) -> Option<egui::TextureId> {
        if usize::try_from(u64::from(flag.width) * u64::from(flag.height) * 4).ok() != Some(flag.pixels.len()) {
            return None;
        }
        let frame = ctx.cumulative_frame_nr();
        if frame != self.frame {
            self.frame = frame;
            self.flags.retain(|_, (_, used)| used.saturating_add(KEPT_FRAMES) >= frame);
        }
        let device = size * ctx.pixels_per_point();
        let device = [device.x.round().max(1.0) as u32, device.y.round().max(1.0) as u32];
        let key = (flag.width, flag.height, hash(&flag.pixels), device);
        let (texture, used) = self.flags.entry(key).or_insert_with(|| {
            let source = content_reader_image::Rgba8Image { width: flag.width, height: flag.height, pixels: flag.pixels.as_slice() };
            let fitted = content_reader_image::resample::resample(&source, device[0], device[1]);
            let image = egui::ColorImage::from_rgba_unmultiplied([fitted.width as usize, fitted.height as usize], &fitted.pixels);
            (ctx.load_texture("flag", image, egui::TextureOptions::LINEAR), frame)
        });
        *used = frame;
        Some(texture.id())
    }

    fn glyph(&mut self, ctx: &egui::Context, light: Light, dark: bool) -> egui::TextureId {
        let key = (light as u8, dark);
        let texture = self.glyphs.entry(key).or_insert_with(|| {
            let pixels = crate::tray::icon_pixels(light, 64, !dark);
            ctx.load_texture("status", egui::ColorImage::from_rgba_unmultiplied([64, 64], &pixels), egui::TextureOptions::LINEAR)
        });
        texture.id()
    }
}

#[derive(Default)]
pub struct Out {
    pub acts: Vec<Act>,
    pub drag: bool,
    pub focused: bool,
}

struct Draw<'a> {
    kit: &'a Kit,
    model: &'a Model,
    now: u64,
    pictures: &'a mut Pictures,
    out: Out,
}

fn short(ui: &Ui, kit: &Kit, text: &str, width: f32) -> String {
    let font = kit.font(TypeRole::Body);
    let fits = |text: &str| ui.ctx().fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x) <= width;
    if fits(text) {
        return text.to_owned();
    }
    let mut cut: String = text.to_owned();
    while !cut.is_empty() && !fits(&format!("{cut}…")) {
        cut.pop();
    }
    format!("{cut}…")
}

impl Draw<'_> {
    fn act(&mut self, act: Act) {
        self.out.acts.push(act);
    }

    fn focus(&mut self, response: &Response, tag: Focus) {
        if self.model.focus == Some(tag) {
            response.request_focus();
            self.out.focused = true;
        }
    }

    fn button(&mut self, ui: &mut Ui, kind: Kind, label: &str, enabled: bool) -> bool {
        kit::button(ui, self.kit, kind, label, enabled).clicked()
    }

    fn flag(&mut self, ui: &mut Ui, flag: Option<&FlagImage>, name: &str, size: Vec2) {
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let painter = ui.painter();
        let line = egui::Stroke::new(self.kit.c.control_stroke, self.kit.ink(self.kit.c.overlay_line));
        let texture = flag.and_then(|flag| self.pictures.flag(ui.ctx(), flag, size));
        match texture {
            Some(texture) => {
                painter.image(texture, rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                response.on_hover_text("Flag from the current installation");
            }
            None => {
                let short: String = name.chars().filter(|c| c.is_alphanumeric()).take(2).collect::<String>().to_uppercase();
                let quiet = self.kit.ink(self.kit.c.quiet_ink);
                painter.text(rect.center(), egui::Align2::CENTER_CENTER, short, self.kit.font(TypeRole::Micro), quiet);
                response.on_hover_text("No flag is known for this country");
            }
        }
        painter.rect_stroke(rect, egui::CornerRadius::same(1), line, egui::StrokeKind::Inside);
    }

    fn dot(&mut self, ui: &mut Ui, dot: Dot) {
        if dot == Dot::Spin {
            ui.add(egui::Spinner::new().size(10.0));
            return;
        }
        let colour = match dot {
            Dot::Red => self.kit.ink(ColourRole::TextNegative),
            Dot::Green => self.kit.ink(ColourRole::TextPositive),
            _ => self.kit.ink(self.kit.c.quiet_ink),
        };
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.0, colour);
    }

    fn fixed(fix: Fix, again: Option<Act>) -> Option<Act> {
        match fix {
            Fix::Again => again,
            Fix::ChooseFolder => Some(Act::SaveFolder),
            Fix::ChooseUserFolder => Some(Act::UserFolder(true)),
            Fix::Refresh => Some(Act::Relist),
            Fix::ShowFiles => Some(Act::ShowFiles),
            Fix::Dismiss => Some(Act::Dismiss),
        }
    }

    fn status(&mut self, ui: &mut Ui, key: &str, notice: &Notice, again: Option<Act>, ready: bool) {
        let fix = notice.fix.filter(|fix| ready && (*fix != Fix::Again || again.is_some()));
        let shown = Status {
            tone: notice.tone,
            title: &notice.title,
            quantity: notice.quantity.as_deref(),
            action: fix.map(Fix::label),
            reason: notice.reason.as_deref(),
            details: notice.details.as_deref(),
        };
        let hooks = Hooks { reduced: self.kit.reduced, ..Hooks::plain() };
        let id = ui.id().with(("status", key));
        match status::status(ui, self.kit.status_theme(), id, &shown, Layout::Inline, &hooks) {
            Some(Press::Action) => {
                if let Some(act) = fix.and_then(|fix| Self::fixed(fix, again)) {
                    self.act(act);
                }
            }
            Some(Press::Copy) => {
                if let Some(details) = &notice.details {
                    ui.ctx().copy_text(details.clone());
                }
            }
            Some(Press::Details) | None => {}
        }
    }

    fn failure(&mut self, ui: &mut Ui) {
        if let Some(failed) = self.model.failure.clone() {
            self.status(ui, "failure", &failed.notice, failed.again, true);
        }
    }

    fn updating(&mut self, ui: &mut Ui) {
        let Some(updating) = &self.model.updating else { return };
        let shown = Status {
            tone: Tone::Busy,
            title: replay::campaign::recorded::UPDATING_RECORDING,
            quantity: Some(&updating.quantity),
            action: None,
            reason: updating.hover.as_deref(),
            details: None,
        };
        let hooks = Hooks { reduced: self.kit.reduced, ..Hooks::plain() };
        let id = ui.id().with(("status", "updating recording"));
        let _ = status::status(ui, self.kit.status_theme(), id, &shown, Layout::Inline, &hooks);
    }

    fn prompt_failure(&mut self, ui: &mut Ui) {
        if let Some(failed) = self.model.prompt_failure.clone() {
            self.status(ui, "prompt failure", &failed.notice, Some(Act::Retry(failed.retry)), !self.model.prompt_busy);
        }
    }

    fn snapshot_notices(&mut self, ui: &mut Ui) {
        let snapshot = &self.model.snapshot;
        if let Some(problem) = &snapshot.problem {
            let files = problem.failure() && snapshot.session.is_some();
            let problem = Notice { fix: problem.fix.or(files.then_some(Fix::ShowFiles)), ..problem.clone() };
            self.status(ui, "problem", &problem, None, true);
        }
        if let Some(omitted) = words::omitted(self.model.snapshot.omitted.as_ref()) {
            self.status(ui, "omitted", &omitted, None, true);
        }
    }

    fn prompt_actions(&mut self, ui: &mut Ui) {
        self.prompt_failure(ui);
        let busy = self.model.prompt_busy;
        ui.horizontal(|ui| {
            if self.model.discarding() {
                let cancel = kit::button(ui, self.kit, Kind::Quiet, "Cancel", !busy);
                if ui.memory(|memory| memory.focused().is_none()) {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    self.act(Act::CancelDiscard);
                }
                if self.button(ui, Kind::Danger, "Discard", !busy) {
                    self.act(Act::Stop(true));
                }
            } else {
                if self.button(ui, Kind::Quiet, "Cancel", !busy) {
                    self.act(Act::ToggleAsk);
                }
                let discard = kit::button(ui, self.kit, Kind::Secondary, "Discard", !busy);
                self.focus(&discard, Focus::Discard);
                if discard.clicked() {
                    self.act(Act::AskDiscard);
                }
                let save = kit::button(ui, self.kit, Kind::Primary, "Save", !busy);
                if ui.memory(|memory| memory.focused().is_none()) {
                    save.request_focus();
                }
                if save.clicked() {
                    self.act(Act::Stop(false));
                }
            }
        });
    }

    fn question(&mut self, ui: &mut Ui, name: Option<&str>) {
        let model = self.model;
        let snapshot = &model.snapshot;
        let discarding = model.discarding();
        ui.label(self.kit.strong(words::prompt_title(model.quitting(), discarding), TypeRole::Body, self.kit.c.overlay_ink));
        if discarding {
            kit::body(ui, self.kit, &words::discard_detail(name, snapshot.started_at, self.now));
            kit::body(ui, self.kit, words::discard_consequence(snapshot.continued));
        } else {
            kit::quiet(ui, self.kit, &words::session_line(name, snapshot.started_at, self.now));
        }
        self.prompt_actions(ui);
    }

    fn compact(&mut self, ui: &mut Ui) {
        let model = self.model;
        self.failure(ui);
        self.updating(ui);
        if !words::stop_prompt_visible(model.prompting(), &model.snapshot) {
            self.prompt_failure(ui);
            return;
        }
        self.question(ui, model.snapshot.name.as_deref());
    }

    fn top(&mut self, ui: &mut Ui, back: View, title: &str) {
        let response = ui
            .horizontal(|ui| {
                let back_button = kit::button(ui, self.kit, Kind::Quiet, "‹ Back", true);
                back_button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Back"));
                if back_button.clicked() {
                    self.act(Act::View(back));
                }
                kit::heading(ui, self.kit, title);
            })
            .response;
        if ui.interact(response.rect, ui.id().with("drag-top"), Sense::drag()).drag_started() {
            self.out.drag = true;
        }
    }

    fn footer(&mut self, ui: &mut Ui, more: impl FnOnce(&mut Self, &mut Ui)) {
        kit::divider(ui, self.kit);
        ui.horizontal(|ui| {
            if self.button(ui, Kind::Quiet, "Open BattlePlan", true) {
                self.act(Act::Open(None));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| more(self, ui));
        });
    }

    fn switch(&mut self, ui: &mut Ui, label: &str, hint: Option<&str>, checked: bool) -> Option<bool> {
        let mut on = checked;
        let response = ui.checkbox(&mut on, self.kit.text(label, TypeRole::Body, self.kit.c.overlay_ink));
        let changed = response.changed();
        if let Some(hint) = hint {
            response.on_hover_text(hint);
        }
        (changed && on != checked).then_some(on)
    }

    fn row<R>(&mut self, ui: &mut Ui, label: &str, add: impl FnOnce(&mut Self, &mut Ui) -> R) -> R {
        ui.horizontal(|ui| {
            ui.label(self.kit.text(label, TypeRole::Body, self.kit.c.overlay_ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| add(self, ui)).inner
        })
        .inner
    }

    fn recordings(&mut self, ui: &mut Ui) {
        self.top(ui, View::Main, "Recordings");
        self.failure(ui);
        self.updating(ui);
        let model = self.model;
        match &model.recordings {
            None => {
                if model.failure.is_none() {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new());
                        kit::quiet(ui, self.kit, "Loading Recordings…");
                    });
                }
            }
            Some(recordings) => {
                egui::ScrollArea::vertical().max_height(LIST_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        kit::group(ui, self.kit, "Not Saved Yet");
                        if let Some(total) = words::spool_total_text(&recordings.unsaved) {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| kit::quiet(ui, self.kit, &total));
                        }
                    });
                    if recordings.unsaved.is_empty() {
                        kit::quiet(ui, self.kit, "Nothing Waiting");
                    }
                    for row in &recordings.unsaved {
                        self.unsaved(ui, row);
                    }
                    ui.add_space(self.kit.space(SpaceRole::Sm));
                    kit::group(ui, self.kit, "Saved");
                    if let Some(unreadable) = &recordings.unreadable {
                        self.status(ui, "unreadable", &words::unreadable(unreadable), Some(Act::Relist), !model.relisting);
                    }
                    if recordings.saved.is_empty() && recordings.unreadable.is_none() {
                        kit::quiet(ui, self.kit, "No Saved Recordings");
                    }
                    let paths: Vec<String> = recordings.saved.iter().map(|row| row.path.clone()).collect();
                    let folders = words::distinguishing_folders(&paths);
                    for (row, folder) in recordings.saved.iter().zip(folders) {
                        self.saved(ui, row, folder.as_deref());
                    }
                });
            }
        }
        self.footer(ui, |draw, ui| {
            if draw.button(ui, Kind::Quiet, "Open Recordings Folder", true) {
                draw.act(Act::Folder);
            }
        });
    }

    fn unsaved(&mut self, ui: &mut Ui, row: &Unsaved) {
        let key = format!("{}/{}", row.session, row.campaign);
        let asking = self.model.confirming_waiting.as_deref() == Some(key.as_str()) && row.status == Row::Waiting;
        let name = words::recording_name(row.name.as_deref());
        ui.horizontal(|ui| {
            self.flag(ui, row.flag.as_ref(), &name, ROW_FLAG);
            ui.vertical(|ui| {
                ui.label(self.kit.text(short(ui, self.kit, &name, ui.available_width() - 120.0), TypeRole::Body, self.kit.c.overlay_ink)).on_hover_text(&name);
                if asking {
                    let continued = row.recording.is_some();
                    ui.label(self.kit.strong(words::waiting_discard_question(continued), TypeRole::Label, self.kit.c.overlay_ink));
                    kit::body(ui, self.kit, words::discard_consequence(continued));
                } else {
                    ui.horizontal(|ui| {
                        self.dot(ui, if row.status == Row::Recording { Dot::Red } else { Dot::Grey });
                        kit::quiet(ui, self.kit, &words::unsaved_meta(row));
                    });
                }
            });
            if row.status != Row::Waiting {
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if asking {
                    if self.button(ui, Kind::Danger, "Discard", true) {
                        self.act(Act::Waiting { session: row.session.clone(), campaign: row.campaign.clone(), discard: true });
                    }
                    let cancel = kit::button(ui, self.kit, Kind::Quiet, "Cancel", true);
                    if ui.memory(|memory| memory.focused().is_none()) {
                        cancel.request_focus();
                    }
                    if cancel.clicked() {
                        self.act(Act::AskDiscardWaiting(None));
                    }
                } else {
                    if self.button(ui, Kind::Primary, "Save", true) {
                        self.act(Act::Waiting { session: row.session.clone(), campaign: row.campaign.clone(), discard: false });
                    }
                    let discard = kit::button(ui, self.kit, Kind::Secondary, "Discard", true);
                    if self.model.focus == Some(Focus::WaitingDiscard) {
                        discard.request_focus();
                        self.out.focused = true;
                    }
                    if discard.clicked() {
                        self.act(Act::AskDiscardWaiting(Some(key.clone())));
                    }
                }
            });
        });
    }

    fn saved(&mut self, ui: &mut Ui, row: &Saved, folder: Option<&str>) {
        let name = words::recording_display_name(&row.path);
        let full = words::qualified_name(folder, &row.path);
        ui.horizontal(|ui| {
            self.flag(ui, row.flag.as_ref(), &name, ROW_FLAG);
            ui.vertical(|ui| {
                let shown = short(ui, self.kit, &name, ui.available_width() - 120.0);
                let open = ui.add(egui::Button::new(self.kit.text(shown, TypeRole::Body, self.kit.c.overlay_ink)).frame(false));
                let open = open.on_hover_text(format!("{full}\nOpen in BattlePlan"));
                open.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{full}, open in BattlePlan")));
                if open.clicked() {
                    self.act(Act::Open(Some(row.path.clone())));
                }
                let meta = match folder {
                    Some(folder) => format!("{folder} · {}", words::saved_meta(row)),
                    None => words::saved_meta(row),
                };
                ui.add(egui::Label::new(self.kit.text(meta, TypeRole::Label, self.kit.c.quiet_ink)).wrap());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.button(ui, Kind::Quiet, "Show In Folder", true) {
                    self.act(Act::Reveal(row.path.clone()));
                }
            });
        });
    }

    fn record(&mut self, ui: &mut Ui) {
        let model = self.model;
        let Some(view) = &model.settings else { return };
        self.top(ui, View::Settings, "What To Record");
        self.failure(ui);
        kit::group(ui, self.kit, "Capture Mode");
        let fixed = words::capture_mode_fixed(&model.snapshot);
        let mode = model.snapshot.capture_mode.and_then(CaptureMode::from_name).unwrap_or(view.settings.capture_mode);
        for (value, title, holds, tag) in [(CaptureMode::Full, "Full", words::FULL_HOLDS, None), (CaptureMode::Map, "Map", words::MAP_HOLDS, Some(words::SMALLER_FILES))] {
            let label = match tag {
                Some(tag) => format!("{title} · {tag}"),
                None => title.to_owned(),
            };
            let response = ui.add_enabled(!fixed, egui::RadioButton::new(mode == value, self.kit.strong(label, TypeRole::Body, self.kit.c.overlay_ink)));
            if response.clicked() && mode != value {
                self.act(Act::Settings(SettingsPatch { capture_mode: Some(value), ..SettingsPatch::default() }));
            }
            ui.indent(title, |ui| kit::quiet(ui, self.kit, holds));
        }
        kit::quiet(ui, self.kit, if fixed { words::MODE_FIXED } else { words::MODE_CHANGE });
        self.footer(ui, |_, _| {});
    }

    fn settings(&mut self, ui: &mut Ui) {
        let model = self.model;
        let Some(view) = &model.settings else { return };
        let settings = &view.settings;
        self.top(ui, View::Main, "Settings");
        self.failure(ui);
        kit::group(ui, self.kit, "Recording");
        if let Some(on) = self.switch(ui, "Auto Record", Some(words::AUTO_RECORD_HINT), settings.record_every_campaign) {
            self.act(Act::Settings(SettingsPatch { record_every_campaign: Some(on), ..SettingsPatch::default() }));
        }
        if let Some(on) = self.switch(ui, "Auto Save", Some(words::AUTO_SAVE_HINT), settings.auto_save) {
            self.act(Act::Settings(SettingsPatch { auto_save: Some(on), ..SettingsPatch::default() }));
        }
        self.row(ui, "What To Record", |draw, ui| {
            let opens = kit::button(ui, draw.kit, Kind::Secondary, &format!("{} ›", words::what_to_record(settings)), true);
            draw.focus(&opens, Focus::Opens(View::Record));
            if opens.clicked() {
                draw.act(Act::View(View::Record));
            }
        });
        ui.add_space(self.kit.space(SpaceRole::Sm));
        kit::group(ui, self.kit, "Folders");
        self.row(ui, "Recordings Folder", |draw, ui| {
            if draw.button(ui, Kind::Secondary, BROWSE, true) {
                draw.act(Act::SaveFolder);
            }
            let name = words::folder_name(&view.effective_save_folder);
            kit::quiet(ui, draw.kit, &short(ui, draw.kit, &name, 120.0)).on_hover_text(&view.effective_save_folder);
        });
        self.row(ui, "Paradox User Folder", |draw, ui| {
            if draw.button(ui, Kind::Secondary, BROWSE, true) {
                draw.act(Act::UserFolder(true));
            }
            match &settings.user_folder {
                Some(folder) => {
                    let text = folder.display().to_string();
                    if draw.button(ui, Kind::Quiet, "Automatic", true) {
                        draw.act(Act::UserFolder(false));
                    }
                    kit::quiet(ui, draw.kit, &short(ui, draw.kit, &words::folder_name(&text), 100.0)).on_hover_text(text);
                }
                None => {
                    kit::quiet(ui, draw.kit, "Automatic");
                }
            }
        });
        ui.add_space(self.kit.space(SpaceRole::Sm));
        kit::group(ui, self.kit, "Start Automatically");
        if let Some(on) = self.switch(ui, "With Windows", None, view.start_with_windows) {
            self.act(Act::Settings(SettingsPatch { start_with_windows: Some(on), ..SettingsPatch::default() }));
        }
        if let Some(on) = self.switch(ui, "With BattlePlan", None, settings.start_with_replay) {
            self.act(Act::Settings(SettingsPatch { start_with_replay: Some(on), ..SettingsPatch::default() }));
        }
        ui.add_space(self.kit.space(SpaceRole::Sm));
        self.update_section(ui);
        if model.update_asked() {
            self.update_ask(ui);
        }
        self.footer(ui, |_, _| {});
    }

    fn update_section(&mut self, ui: &mut Ui) {
        let model = self.model;
        let state = model.update.as_ref();
        kit::group(ui, self.kit, "Updates");
        let unread = state.is_none() && model.update_read.is_some();
        ui.label(self.kit.text(format!("BattlePlan Recorder {}", state.map(|state| state.current_version).unwrap_or_default()).trim_end(), TypeRole::Body, self.kit.c.overlay_ink));
        if let Some(error) = model.update_read.as_deref().filter(|_| unread) {
            self.status(ui, "updates unavailable", &words::updates_unavailable(error), Some(Act::UpdateRetry), true);
        } else if let Some(failure) = words::update_failure(state) {
            self.status(ui, "update failure", &failure, Some(Act::UpdatePress), !model.update_pending);
        } else {
            if let Some((label, hover)) = words::update_state(state) {
                let shown = kit::quiet(ui, self.kit, &label);
                if let Some(hover) = hover {
                    shown.on_hover_text(hover);
                }
            }
            let primary = words::update_action(state) == Some(Action::Install);
            let kind = if primary { Kind::Primary } else { Kind::Secondary };
            let enabled = !words::update_disabled(state) && !model.update_pending;
            let press = kit::button(ui, self.kit, kind, &words::update_button_label(state), enabled).on_hover_text(words::update_tooltip(state));
            self.focus(&press, Focus::UpdateSettings);
            if press.clicked() {
                self.act(Act::UpdatePress);
            }
        }
        if let Some(state) = state.filter(|state| state.available_version.is_some() || state.downloaded_version.is_some()) {
            self.notes(ui, state);
        }
        self.row(ui, "Channel", |draw, ui| match state {
            Some(state) if state.enabled => {
                let locked = words::channel_locked(Some(state), model.update_pending);
                if let Some(channel) = kit::tabs(ui, draw.kit, "Update Channel", state.channel, &[(Channel::Stable, "Stable"), (Channel::Nightly, "Nightly")], !locked) {
                    draw.act(Act::UpdateChannel(channel));
                }
            }
            Some(state) => {
                kit::quiet(ui, draw.kit, words::channel_label(state.channel));
            }
            None => {
                kit::quiet(ui, draw.kit, if unread { "Unavailable" } else { "—" });
            }
        });
        if let Some(notice) = words::channel_notice(state) {
            self.status(ui, "channel", &notice, None, true);
        }
    }

    fn notes(&mut self, ui: &mut Ui, state: &UpdateState) {
        if state.releases.is_empty() && !state.unlisted {
            return;
        }
        let link = format!("{} ↗", words::RELEASE_LINK);
        let offered = state.downloaded_version.as_ref().or(state.available_version.as_ref());
        if let Some(offered) = offered.filter(|offered| !state.releases.iter().any(|notes| &notes.version == *offered)) {
            kit::quiet(ui, self.kit, words::CHANGES_NOT_LISTED);
            if state.enabled && self.button(ui, Kind::Quiet, &link, true) {
                self.act(Act::OpenRelease(offered.clone()));
            }
        }
        for notes in &state.releases {
            if Some(&notes.version) != offered {
                ui.label(self.kit.strong(words::release_heading(&notes.version, &state.releases, self.now), TypeRole::Label, self.kit.c.overlay_ink));
            }
            let view = words::release_view(notes, 6);
            for (label, text) in &view.items {
                let line = match label {
                    Some(label) => format!("• {label}. {text}"),
                    None => format!("• {text}"),
                };
                kit::body(ui, self.kit, &line);
            }
            if let Some(text) = &view.footer {
                kit::quiet(ui, self.kit, text);
            }
            if state.enabled && self.button(ui, Kind::Quiet, &link, true) {
                self.act(Act::OpenRelease(notes.version.clone()));
            }
        }
        if state.unlisted && !state.releases.is_empty() {
            kit::quiet(ui, self.kit, words::EARLIER_NOT_LISTED);
        }
    }

    fn update_ask(&mut self, ui: &mut Ui) {
        let model = self.model;
        let (Some(state), Some(ask)) = (model.update.as_ref(), model.update_ask.as_ref()) else { return };
        let version = state.downloaded_version.clone().or_else(|| state.available_version.clone()).unwrap_or_default();
        egui::Frame::new().fill(self.kit.ink(self.kit.c.overlay_ground)).corner_radius(self.kit.radius(self.kit.c.control_radius)).inner_margin(8_i8).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(self.kit.strong(words::restart_question(&version, state.downgrade), TypeRole::Body, self.kit.c.overlay_ink));
            match words::blocked_reason(Some(state)) {
                Some(blocked) => {
                    ui.add(egui::Label::new(self.kit.text(blocked, TypeRole::Body, self.kit.c.notice_ink)).wrap());
                }
                None => {
                    kit::body(ui, self.kit, &words::confirm_install(&version, state.downgrade));
                }
            }
            ui.horizontal(|ui| {
                let later = kit::button(ui, self.kit, Kind::Quiet, if ask.kind == AskKind::Downloaded { "Later" } else { "Cancel" }, true);
                if ui.memory(|memory| memory.focused().is_none()) {
                    later.request_focus();
                }
                if later.clicked() {
                    self.act(Act::UpdateDismiss);
                }
                if self.button(ui, Kind::Primary, words::restart_label(Some(state)), state.install_blocked.is_none() && !model.update_pending) {
                    self.act(Act::UpdateRestart);
                }
            });
        });
    }

    fn head(&mut self, ui: &mut Ui, shown: &Head) {
        let model = self.model;
        let dark = self.kit.tokens.mode == scene_style::Mode::Dark;
        let response = ui
            .horizontal(|ui| {
                if shown.glyph {
                    let glyph = self.pictures.glyph(ui.ctx(), model.snapshot.light(), dark);
                    ui.add(egui::Image::new((glyph, Vec2::splat(28.0))));
                } else {
                    self.flag(ui, shown.flag.as_ref(), &shown.title, FLAG);
                }
                ui.vertical(|ui| {
                    ui.set_max_width(ui.available_width() - 90.0);
                    let title = short(ui, self.kit, &shown.title, ui.available_width());
                    let label = ui.label(self.kit.strong(title, TypeRole::Body, self.kit.c.overlay_ink));
                    if label.rect.width() + 1.0 < ui.ctx().fonts_mut(|fonts| fonts.layout_no_wrap(shown.title.clone(), self.kit.font(TypeRole::Body), Color32::WHITE).size().x) {
                        label.on_hover_text(&shown.title);
                    }
                    ui.horizontal_wrapped(|ui| {
                        if let Some(dot) = shown.dot {
                            self.dot(ui, dot);
                        }
                        if let Some(label) = &shown.label {
                            ui.label(self.kit.strong(label, TypeRole::Label, self.kit.c.overlay_ink));
                        }
                        if let Some(detail) = &shown.detail {
                            kit::quiet(ui, self.kit, detail);
                        }
                    });
                    if let Some(sizes) = &shown.sizes {
                        kit::quiet(ui, self.kit, sizes);
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| match shown.action {
                    Some(HeadAction::Stop) => {
                        let asking = model.prompting();
                        let stop = kit::button(ui, self.kit, if asking { Kind::Primary } else { Kind::Secondary }, "■ Stop", true);
                        stop.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, asking, "Stop"));
                        self.focus(&stop, Focus::Stop);
                        if stop.clicked() {
                            self.act(Act::ToggleAsk);
                        }
                    }
                    Some(HeadAction::Record) => {
                        if self.button(ui, Kind::Secondary, "● Record", true) {
                            self.act(Act::Record);
                        }
                    }
                    Some(HeadAction::Open) => {
                        if self.button(ui, Kind::Primary, "Open", true) {
                            self.act(Act::Open(model.snapshot.recording.clone()));
                        }
                    }
                    None => {}
                });
            })
            .response;
        if ui.interact(response.rect, ui.id().with("drag-head"), Sense::drag()).drag_started() {
            self.out.drag = true;
        }
    }

    fn main(&mut self, ui: &mut Ui) {
        let model = self.model;
        let snapshot = &model.snapshot;
        let shown = words::head(snapshot);
        self.head(ui, &shown);
        self.failure(ui);
        self.updating(ui);
        self.snapshot_notices(ui);
        let prompt = words::stop_prompt_visible(model.prompting(), snapshot);
        if prompt {
            egui::Frame::new().fill(self.kit.ink(self.kit.c.overlay_ground)).corner_radius(self.kit.radius(self.kit.c.control_radius)).inner_margin(8_i8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.question(ui, None);
            });
        }
        ui.add_enabled_ui(!prompt, |ui| {
            if !prompt {
                self.prompt_failure(ui);
            }
            if shown.campaign
                && let (Some(campaign), Some(view)) = (&snapshot.campaign, &model.settings)
            {
                ui.add_space(self.kit.space(SpaceRole::Sm));
                kit::group(ui, self.kit, "This Campaign");
                if let Some(record) = self.switch(ui, "Auto Record", None, words::records_automatically(&view.settings, campaign)) {
                    self.act(Act::Campaign(campaign.clone(), Some(record), None));
                }
                self.row(ui, "Next Time It Loads", |draw, ui| {
                    if let Some(next) = kit::tabs(ui, draw.kit, "Next Time It Loads", words::next_load(&view.settings, campaign), &[(NextLoad::Continue, "Continue"), (NextLoad::NewFile, "New File")], true) {
                        draw.act(Act::Campaign(campaign.clone(), None, Some(next)));
                    }
                });
            }
        });
        if model.update_asked() {
            self.update_ask(ui);
        }
        let state = model.update.as_ref();
        let ready = (model.update_ask.is_none() && words::update_action(state) == Some(Action::Install)).then(|| state.and_then(|state| state.downloaded_version.clone())).flatten();
        if let Some(version) = &ready
            && !prompt
        {
            match words::update_failure(state) {
                Some(failure) => self.status(ui, "update failure", &failure, Some(Act::UpdatePress), !model.update_pending),
                None => {
                    ui.horizontal(|ui| {
                        let offer = if state.is_some_and(|state| state.downgrade) { "Version" } else { "Update" };
                        ui.label(self.kit.text(format!("{offer} {version} Ready"), TypeRole::Body, self.kit.c.overlay_ink));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let press = kit::button(ui, self.kit, Kind::Secondary, words::restart_label(state), true);
                            self.focus(&press, Focus::Update);
                            if press.clicked() {
                                self.act(Act::UpdatePress);
                            }
                        });
                    });
                }
            }
        }
        let waiting = model.recordings.as_ref().map_or(0, |recordings| words::waiting_count(&recordings.unsaved));
        self.footer(ui, |draw, ui| {
            let settings = kit::button(ui, draw.kit, Kind::Quiet, "Settings", model.settings.is_some());
            draw.focus(&settings, Focus::Opens(View::Settings));
            if settings.clicked() {
                draw.act(Act::View(View::Settings));
            }
            let label = if waiting > 0 { format!("Recordings ({waiting})") } else { "Recordings".to_owned() };
            let recordings = kit::button(ui, draw.kit, Kind::Quiet, &label, true);
            recordings.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, if waiting > 0 { format!("Recordings, {waiting} waiting to be saved") } else { "Recordings".to_owned() }));
            draw.focus(&recordings, Focus::Opens(View::Recordings));
            if recordings.clicked() {
                draw.act(Act::View(View::Recordings));
            }
            if ready.is_none() && model.update_ask.is_none() && words::update_news(state) {
                let tooltip = words::update_tooltip(state);
                let glyph = match state.map(|state| state.status) {
                    Some(app_update::Status::Downloading) => format!("↓ {}%", state.and_then(|state| state.download_percent).unwrap_or(0.0).floor()),
                    _ if words::update_failure(state).is_some() => "↓ !".to_owned(),
                    _ => "↓ •".to_owned(),
                };
                let enabled = !words::update_disabled(state) && !model.update_pending;
                let press = kit::button(ui, draw.kit, Kind::Quiet, &glyph, enabled).on_hover_text(&tooltip);
                press.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &tooltip));
                if press.clicked() {
                    draw.act(Act::UpdatePress);
                }
            }
        });
    }
}

pub fn draw(ui: &mut Ui, kit: &Kit, model: &Model, now: u64, pictures: &mut Pictures) -> Out {
    let mut draw = Draw { kit, model, now, pictures, out: Out::default() };
    if model.compact {
        draw.compact(ui);
    } else {
        match model.view {
            View::Recordings => draw.recordings(ui),
            View::Record if model.settings.is_some() => draw.record(ui),
            View::Settings if model.settings.is_some() => draw.settings(ui),
            _ => draw.main(ui),
        }
    }
    draw.out
}
