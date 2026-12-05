use crate::{
    commands::SettingsPatch,
    flags::FlagImage,
    kit::{self, Kind, Kit, Severity},
    model::{Act, AskKind, Focus, Model, View},
    recordings::{Saved, Status as Row, Unsaved},
    snapshot::{Light, Problem},
    words::{self, Dot, Head, HeadAction},
};
use app_update::{Action, Channel, UpdateState};
use egui::{Color32, Response, Sense, TextureHandle, Ui, Vec2};
use replay_data::scope::CaptureMode;
use replay_settings::{compression::Compression, recorder_settings::NextLoad};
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

    fn problem_actions(&mut self, ui: &mut Ui, problem: &Problem, files: bool) {
        if problem.detail.is_empty() && !files {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if !problem.detail.is_empty() {
                let open = self.model.disclosed.as_deref() == Some(problem.detail.as_str());
                let response = kit::button(ui, self.kit, Kind::Quiet, "Details", true);
                response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, open, "Details"));
                if response.clicked() {
                    self.act(Act::Disclose(Some(problem.detail.clone())));
                }
            }
            if files && self.button(ui, Kind::Quiet, "Show Files", true) {
                self.act(Act::ShowFiles);
            }
        });
        if self.model.disclosed.as_deref() == Some(problem.detail.as_str()) && !problem.detail.is_empty() {
            ui.add(egui::Label::new(self.kit.text(&problem.detail, TypeRole::Label, self.kit.c.quiet_ink)).wrap().selectable(true));
        }
    }

    fn notice(&mut self, ui: &mut Ui, shown: Option<(String, Option<String>, bool, bool)>) {
        let Some((text, detail, failed, dismissible)) = shown else { return };
        let tone = if failed { Severity::Error } else { Severity::Warning };
        let ink = kit::notice_ink(self.kit, tone);
        kit::notice(ui, self.kit, tone, |ui| {
            ui.add(egui::Label::new(self.kit.text(&text, TypeRole::Body, ink)).wrap());
            if let Some(detail) = detail.filter(|detail| !detail.is_empty()) {
                ui.add(egui::Label::new(self.kit.text(detail, TypeRole::Label, self.kit.c.quiet_ink)).wrap().selectable(true));
            }
            if dismissible && self.button(ui, Kind::Quiet, "Dismiss", true) {
                self.act(Act::Dismiss);
            }
        });
    }

    fn error_notice(&mut self, ui: &mut Ui) {
        let shown = self.model.failure.as_ref().map(|failure| (failure.text.clone(), failure.detail.clone(), !failure.caveat, true));
        self.notice(ui, shown);
    }

    fn failure_line(&mut self, ui: &mut Ui, text: &str, detail: Option<&str>, retry: Option<Act>, enabled: bool) {
        kit::notice(ui, self.kit, Severity::Error, |ui| {
            ui.add(egui::Label::new(self.kit.text(text, TypeRole::Body, self.kit.c.error_ink)).wrap());
            if let Some(detail) = detail.filter(|detail| !detail.is_empty()) {
                ui.add(egui::Label::new(self.kit.text(detail, TypeRole::Label, self.kit.c.quiet_ink)).wrap().selectable(true));
            }
            if let Some(retry) = retry
                && self.button(ui, Kind::Secondary, "Try Again", enabled)
            {
                self.act(retry);
            }
        });
    }

    fn prompt_failure(&mut self, ui: &mut Ui) {
        if let Some(failure) = self.model.prompt_failure.clone() {
            let enabled = !self.model.prompt_busy;
            self.failure_line(ui, &failure.failure.text, failure.failure.detail.as_deref(), Some(Act::Retry(failure.retry)), enabled);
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

    fn compact(&mut self, ui: &mut Ui) {
        let model = self.model;
        let snapshot = &model.snapshot;
        if model.failure.is_some() {
            self.error_notice(ui);
        }
        let prompt = words::stop_prompt_visible(model.prompting(), snapshot);
        if !prompt {
            self.prompt_failure(ui);
            return;
        }
        let quitting = model.quitting();
        let discarding = model.discarding();
        ui.label(self.kit.strong(words::prompt_title(quitting, discarding), TypeRole::Body, self.kit.c.overlay_ink));
        let lead = if discarding {
            words::discard_detail(snapshot.name.as_deref(), snapshot.started_at, self.now)
        } else {
            words::stop_question(snapshot.name.as_deref(), snapshot.started_at, self.now)
        };
        kit::body(ui, self.kit, &lead);
        if discarding {
            kit::body(ui, self.kit, words::discard_consequence(snapshot.continued));
        }
        self.prompt_actions(ui);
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

    fn switch(&mut self, ui: &mut Ui, label: &str, description: Option<&str>, checked: bool) -> Option<bool> {
        let mut on = checked;
        let changed = ui.checkbox(&mut on, self.kit.text(label, TypeRole::Body, self.kit.c.overlay_ink)).changed();
        if let Some(description) = description {
            ui.indent(label, |ui| kit::quiet(ui, self.kit, description));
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
        self.error_notice(ui);
        let model = self.model;
        match &model.recordings {
            None => {
                if model.failure.is_none() {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new());
                        kit::quiet(ui, self.kit, "Loading recordings…");
                    });
                }
            }
            Some(recordings) => {
                egui::ScrollArea::vertical().max_height(LIST_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        kit::group(ui, self.kit, "Not saved yet");
                        if let Some(total) = words::spool_total_text(&recordings.unsaved) {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| kit::quiet(ui, self.kit, &total));
                        }
                    });
                    if recordings.unsaved.is_empty() {
                        kit::quiet(ui, self.kit, "Nothing is waiting to be saved.");
                    }
                    for row in &recordings.unsaved {
                        self.unsaved(ui, row);
                    }
                    ui.add_space(self.kit.space(SpaceRole::Sm));
                    kit::group(ui, self.kit, "Saved");
                    if let Some(unreadable) = &recordings.unreadable {
                        let text = if unreadable.whole { "Couldn’t read the recordings folder." } else { "Couldn’t read some folders in the recordings folder." };
                        self.failure_line(ui, text, Some(&unreadable.detail), Some(Act::Relist), !model.relisting);
                    }
                    if recordings.saved.is_empty() && recordings.unreadable.is_none() {
                        kit::quiet(ui, self.kit, "No saved recordings yet.");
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
                    kit::body(ui, self.kit, &format!("{} {}", words::waiting_discard_question(continued), words::discard_consequence(continued)));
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
        let kept = words::compress_kept(row.job.as_ref());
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
                let ink = if kept { self.kit.c.notice_ink } else { self.kit.c.quiet_ink };
                let label = ui.add(egui::Label::new(self.kit.text(meta, TypeRole::Label, ink)).wrap());
                if let Some(detail) = words::compress_detail(row.job.as_ref()) {
                    label.on_hover_text(detail);
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.button(ui, Kind::Quiet, "Show in Folder", true) {
                    self.act(Act::Reveal(row.path.clone()));
                }
                if words::compress_offered(self.model.settings.as_ref().map(|view| &view.settings), row) {
                    let compress = kit::button(ui, self.kit, Kind::Secondary, "Compress", true).on_hover_text(words::COMPRESS_TOOLTIP);
                    if compress.clicked() {
                        self.act(Act::Compress(row.path.clone()));
                    }
                }
            });
        });
    }

    fn record(&mut self, ui: &mut Ui) {
        let model = self.model;
        let Some(view) = &model.settings else { return };
        self.top(ui, View::Settings, "What to Record");
        self.error_notice(ui);
        kit::group(ui, self.kit, "Capture Mode");
        let fixed = words::capture_mode_fixed(&model.snapshot);
        let mode = model.snapshot.capture_mode.and_then(CaptureMode::from_name).unwrap_or(view.settings.capture_mode);
        for (value, title, text, tag) in [
            (CaptureMode::Full, "Full", "Everything: the map, battle windows, division details and every dashboard.", None),
            (CaptureMode::Map, "Map", "Campaign map, counters and battle windows; no dashboards or division details.", Some("Smaller files")),
        ] {
            let label = match tag {
                Some(tag) => format!("{title} · {tag}"),
                None => title.to_owned(),
            };
            let response = ui.add_enabled(!fixed, egui::RadioButton::new(mode == value, self.kit.strong(label, TypeRole::Body, self.kit.c.overlay_ink)));
            if response.clicked() && mode != value {
                self.act(Act::Settings(SettingsPatch { capture_mode: Some(value), ..SettingsPatch::default() }));
            }
            ui.indent(title, |ui| kit::quiet(ui, self.kit, text));
        }
        kit::quiet(ui, self.kit, if fixed { words::MODE_FIXED } else { words::MODE_FREE });
        self.footer(ui, |_, _| {});
    }

    fn settings(&mut self, ui: &mut Ui) {
        let model = self.model;
        let Some(view) = &model.settings else { return };
        let settings = &view.settings;
        self.top(ui, View::Main, "Settings");
        self.error_notice(ui);
        kit::group(ui, self.kit, "Recording");
        if let Some(on) = self.switch(ui, "Auto Record", Some("Records each campaign when it loads."), settings.record_every_campaign) {
            self.act(Act::Settings(SettingsPatch { record_every_campaign: Some(on), ..SettingsPatch::default() }));
        }
        if let Some(on) = self.switch(ui, "Auto Save", Some("Saves when you load another campaign or close the game."), settings.auto_save) {
            self.act(Act::Settings(SettingsPatch { auto_save: Some(on), ..SettingsPatch::default() }));
        }
        self.row(ui, "What to Record", |draw, ui| {
            let opens = kit::button(ui, draw.kit, Kind::Secondary, &format!("{} ›", words::what_to_record(settings)), true);
            draw.focus(&opens, Focus::Opens(View::Record));
            if opens.clicked() {
                draw.act(Act::View(View::Record));
            }
        });
        self.row(ui, "Compression", |draw, ui| {
            if let Some(compression) = kit::tabs(ui, draw.kit, "Compression", settings.compression, &[(Compression::Low, "Low"), (Compression::High, "High")], true) {
                draw.act(Act::Settings(SettingsPatch { compression: Some(compression), ..SettingsPatch::default() }));
            }
        });
        kit::quiet(ui, self.kit, words::COMPRESSION_NOTE);
        if settings.compression == Compression::Low {
            if let Some(on) = self.switch(ui, "Auto Compress", Some(words::AUTO_COMPRESS_NOTE), settings.auto_compress) {
                self.act(Act::Settings(SettingsPatch { auto_compress: Some(on), ..SettingsPatch::default() }));
            }
        } else {
            self.row(ui, "Auto Compress", |draw, ui| kit::quiet(ui, draw.kit, "Low only"));
            ui.indent("auto-compress-high", |ui| kit::quiet(ui, self.kit, words::AUTO_COMPRESS_HIGH));
        }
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
        if unread {
            self.failure_line(ui, words::UPDATE_READ_FAILED, model.update_read.as_deref(), Some(Act::UpdateRetry), true);
        } else if let Some(failure) = words::update_failure(state) {
            self.failure_line(ui, &failure.text, failure.detail.as_deref(), Some(Act::UpdatePress), !model.update_pending);
        } else {
            kit::quiet(ui, self.kit, &words::update_description(state));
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
        if let Some(note) = words::channel_description(state) {
            kit::quiet(ui, self.kit, &note);
        }
    }

    fn notes(&mut self, ui: &mut Ui, state: &UpdateState) {
        if state.releases.is_empty() && !state.unlisted {
            return;
        }
        let offered = state.downloaded_version.as_ref().or(state.available_version.as_ref());
        if let Some(offered) = offered.filter(|offered| !state.releases.iter().any(|notes| &notes.version == *offered)) {
            kit::quiet(ui, self.kit, "This update’s changes aren’t listed here.");
            if state.enabled && self.button(ui, Kind::Quiet, "Release on GitHub ↗", true) {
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
            if let Some((text, strong)) = &view.footer {
                if *strong { ui.label(self.kit.strong(text, TypeRole::Label, self.kit.c.overlay_ink)) } else { kit::quiet(ui, self.kit, text) };
            }
            if state.enabled && self.button(ui, Kind::Quiet, &format!("{} ↗", words::release_link(notes)), true) {
                self.act(Act::OpenRelease(notes.version.clone()));
            }
        }
        if state.unlisted && !state.releases.is_empty() {
            kit::quiet(ui, self.kit, "Earlier releases aren’t listed here.");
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
                    let light = if shown.problem.is_some() { Light::Problem } else { model.snapshot.light() };
                    let glyph = self.pictures.glyph(ui.ctx(), light, dark);
                    ui.add(egui::Image::new((glyph, Vec2::splat(28.0))));
                } else {
                    self.flag(ui, shown.flag.as_ref(), &shown.title, FLAG);
                }
                ui.vertical(|ui| {
                    ui.set_max_width(ui.available_width() - 90.0);
                    let title_ink = if shown.problem.is_some() { self.kit.c.error_ink } else { self.kit.c.overlay_ink };
                    let title = short(ui, self.kit, &shown.title, ui.available_width());
                    let label = ui.label(self.kit.strong(title, TypeRole::Body, title_ink));
                    if label.rect.width() + 1.0 < ui.ctx().fonts_mut(|fonts| fonts.layout_no_wrap(shown.title.clone(), self.kit.font(TypeRole::Body), Color32::WHITE).size().x) {
                        label.on_hover_text(&shown.title);
                    }
                    match &shown.problem {
                        Some(problem) => {
                            if !problem.text.is_empty() {
                                ui.add(egui::Label::new(self.kit.text(&problem.text, TypeRole::Label, self.kit.c.error_ink)).wrap());
                            }
                            let files = model.snapshot.session.is_some() && model.snapshot.problem.as_ref().is_some_and(|problem| problem.failed);
                            self.problem_actions(ui, problem, files);
                        }
                        None => {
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
                        }
                    }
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
        let problem = model.failure.as_ref().map(|failure| (failure.text.clone(), failure.detail.clone(), !failure.caveat, true)).or_else(|| {
            snapshot.problem.as_ref().filter(|_| shown.problem.is_none()).map(|problem| (problem.text.clone(), None, problem.failed, false))
        });
        let from_snapshot = model.failure.is_none() && shown.problem.is_none();
        self.notice(ui, problem);
        if from_snapshot && let Some(problem) = &snapshot.problem {
            let files = snapshot.session.is_some() && problem.failed;
            self.problem_actions(ui, problem, files);
        }
        let prompt = words::stop_prompt_visible(model.prompting(), snapshot);
        if prompt {
            egui::Frame::new().fill(self.kit.ink(self.kit.c.overlay_ground)).corner_radius(self.kit.radius(self.kit.c.control_radius)).inner_margin(8_i8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let length = words::session_length(snapshot.started_at, self.now);
                ui.label(self.kit.strong(words::ask_question(model.quitting(), model.discarding(), &length), TypeRole::Body, self.kit.c.overlay_ink));
                if model.discarding() {
                    kit::body(ui, self.kit, words::discard_consequence(snapshot.continued));
                }
                self.prompt_actions(ui);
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
                kit::group(ui, self.kit, "This campaign");
                if let Some(record) = self.switch(ui, "Auto Record", None, words::records_automatically(&view.settings, campaign)) {
                    self.act(Act::Campaign(campaign.clone(), Some(record), None));
                }
                self.row(ui, "Next time it loads", |draw, ui| {
                    if let Some(next) = kit::tabs(ui, draw.kit, "Next time it loads", words::next_load(&view.settings, campaign), &[(NextLoad::Continue, "Continue"), (NextLoad::NewFile, "New File")], true) {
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
            ui.horizontal(|ui| {
                match words::update_failure(state) {
                    Some(failure) => {
                        ui.add(egui::Label::new(self.kit.text(&failure.text, TypeRole::Body, self.kit.c.error_ink)).wrap()).on_hover_text(failure.detail.unwrap_or_default());
                    }
                    None => {
                        let offer = if state.is_some_and(|state| state.downgrade) { "Version" } else { "Update" };
                        ui.label(self.kit.text(format!("{offer} {version} is ready"), TypeRole::Body, self.kit.c.overlay_ink));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let press = kit::button(ui, self.kit, Kind::Secondary, words::restart_label(state), true);
                    self.focus(&press, Focus::Update);
                    if press.clicked() {
                        self.act(Act::UpdatePress);
                    }
                });
            });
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
