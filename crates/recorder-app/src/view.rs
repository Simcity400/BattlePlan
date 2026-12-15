use crate::{
    commands::SettingsPatch,
    fault::{Fix, Notice, Tone},
    flags::FlagImage,
    kit::{self, Icon, Kind, Kit},
    model::{Act, AskKind, Focus, Model, View},
    recordings::{Saved, Status as Row, Unsaved},
    snapshot::{Light, Phase},
    words::{self, CardAction, Dot},
};
use chrome_controls::status::{self, Hooks, Layout, Press, Status};
use egui::{Color32, Response, Sense, TextureHandle, Ui, Vec2};
use replay_settings::recorder_settings::NextLoad;
use scene_style::{ColourRole, SpaceRole, TypeRole};
use std::collections::HashMap;

const LIST_HEIGHT: f32 = 380.0;
const FLAG: Vec2 = Vec2::new(30.0, 20.0);
const ROW_FLAG: Vec2 = Vec2::new(21.0, 14.0);
const GLYPH: f32 = 16.0;
const BODY_PAD: i8 = 12;
const BODY_GAP: f32 = 10.0;
const ROW_HEIGHT: f32 = 36.0;
const DIMMED: f32 = 0.45;
const CARD_GAP: f32 = 10.0;
const CARD_LINE_GAP: f32 = 2.0;
const DOT: f32 = 10.0;

const KEPT_FRAMES: u64 = 60;

#[derive(Default)]
pub struct Pictures {
    flags: HashMap<(u32, u32, u64, [u32; 2]), (TextureHandle, u64)>,
    frame: u64,
    glyphs: HashMap<(Light, bool, u32), TextureHandle>,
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
        let side = (GLYPH * ctx.pixels_per_point()).round().max(16.0) as u32;
        let texture = self.glyphs.entry((light, dark, side)).or_insert_with(|| {
            let pixels = crate::tray::icon_pixels(light, side, !dark);
            ctx.load_texture("status", egui::ColorImage::from_rgba_unmultiplied([side as usize, side as usize], &pixels), egui::TextureOptions::LINEAR)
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

fn text_width(ui: &Ui, font: &egui::FontId, text: &str) -> f32 {
    ui.ctx().fonts_mut(|fonts| fonts.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x)
}

fn drawn_width(ui: &Ui, text: egui::RichText) -> f32 {
    egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body).size().x
}

fn short(ui: &Ui, kit: &Kit, text: &str, width: f32) -> String {
    let font = kit.font(TypeRole::Label);
    if text_width(ui, &font, text) <= width {
        return text.to_owned();
    }
    let mut cut: String = text.to_owned();
    while !cut.is_empty() && text_width(ui, &font, &format!("{cut}\u{2026}")) > width {
        cut.pop();
    }
    format!("{cut}\u{2026}")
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

    fn dark(&self) -> bool {
        self.kit.tokens.mode == scene_style::Mode::Dark
    }

    fn flag(&mut self, ui: &mut Ui, flag: Option<&FlagImage>, country: &str, size: Vec2) {
        let texture = flag.and_then(|flag| self.pictures.flag(ui.ctx(), flag, size));
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let kit = self.kit;
        let painter = ui.painter_at(rect);
        match texture {
            Some(texture) => {
                let corner = corner(widget_core::flag::radius(&kit.c));
                painter.image(texture, rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                painter.rect_stroke(rect, corner, egui::Stroke::new(kit.tokens.stroke.get(scene_style::StrokeRole::Hairline), kit.ink(kit.frame.art_edge)), egui::StrokeKind::Inside);
                if !country.is_empty() {
                    response.on_hover_text(country);
                }
            }
            None => {
                let shown = widget_core::flag::placeholder(&kit.tokens, &kit.frame, &kit.missing, rect.height());
                let hatch = shown.hatch;
                let corner = corner(hatch.radius);
                let rgba = |c: [u8; 4]| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
                painter.rect_filled(rect, corner, rgba([hatch.ground.r(), hatch.ground.g(), hatch.ground.b(), hatch.ground.a()]));
                let line = egui::Stroke::new(hatch.width, rgba([hatch.line.r(), hatch.line.g(), hatch.line.b(), hatch.line.a()]));
                let mut x = rect.left() - rect.height();
                while x < rect.right() {
                    painter.line_segment([egui::pos2(x, rect.bottom()), egui::pos2(x + rect.height(), rect.top())], line);
                    x += hatch.pitch.max(1.0);
                }
                painter.rect_stroke(rect, corner, egui::Stroke::new(shown.edge_width, rgba([shown.edge.r(), shown.edge.g(), shown.edge.b(), shown.edge.a()])), egui::StrokeKind::Inside);
                let not_recorded = widget_core::flag::NOT_RECORDED;
                response.on_hover_text(if country.is_empty() { not_recorded.to_owned() } else { format!("{country} · {not_recorded}") });
            }
        }
    }

    fn dot(&mut self, ui: &mut Ui, dot: Dot) {
        if dot == Dot::Spin {
            if self.kit.reduced {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter().circle_stroke(rect.center(), 4.0, egui::Stroke::new(1.5, self.kit.ink(self.kit.c.quiet_ink)));
            } else {
                ui.add(egui::Spinner::new().size(10.0));
            }
            return;
        }
        let colour = match dot {
            Dot::Red => self.kit.ink(ColourRole::TextNegative),
            Dot::Green => self.kit.ink(ColourRole::TextPositive),
            _ => self.kit.ink(self.kit.c.quiet_ink),
        };
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.0, colour);
    }

    fn fixed(fix: Fix, again: Option<Act>) -> Option<Act> {
        match fix {
            Fix::Again => again,
            Fix::ChooseFolder => Some(Act::SaveFolder),
            Fix::ShowFolder => Some(Act::Folder),
            Fix::BrowseUser => Some(Act::UserFolder),
            Fix::Refresh => Some(Act::Relist),
            Fix::ShowFiles => Some(Act::ShowFiles),
            Fix::Dismiss => Some(Act::Dismiss),
            Fix::OpenSettings => Some(Act::View(View::Settings)),
            Fix::CheckForUpdates | Fix::Download | Fix::Restart | Fix::Switch => Some(Act::UpdatePress),
        }
    }

    fn status(&mut self, ui: &mut Ui, key: &str, notice: &Notice, again: Option<Act>, ready: bool) {
        let fix = match notice.fix.filter(|fix| ready && (*fix != Fix::Again || again.is_some())) {
            Some(Fix::CheckForUpdates) if self.model.update_pending || words::update_action(self.model.update.as_ref()) != Some(app_update::Action::Check) => Some(Fix::OpenSettings),
            other => other,
        };
        let shown = Status { tone: notice.tone, title: &notice.title, quantity: notice.quantity.as_deref(), action: fix.map(Fix::label), reason: notice.reason.as_deref(), details: notice.details.as_deref() };
        let hooks = Hooks { reduced: self.kit.reduced, face: status::Face::Warnings, ..Hooks::plain() };
        let id = ui.id().with(("status", key));
        let pressed = if notice.tone == Tone::Error {
            let c = &self.kit.c;
            let plate = self.kit.ink(c.error_band).gamma_multiply(c.notice_opacity);
            let pad = egui::Margin::symmetric(c.notice_pad_x.round() as i8, c.notice_pad_y.round() as i8);
            egui::Frame::new().fill(plate).corner_radius(self.kit.radius(c.control_radius)).inner_margin(pad).show(ui, |ui| {
                ui.set_width(ui.available_width());
                status::status(ui, self.kit.status_theme(), id, &shown, Layout::Inline, &hooks)
            })
            .inner
        } else {
            status::status(ui, self.kit.status_theme(), id, &shown, Layout::Inline, &hooks)
        };
        match pressed {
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

    fn prompt_failure(&mut self, ui: &mut Ui) {
        if let Some(failed) = self.model.prompt_failure.clone() {
            self.status(ui, "prompt failure", &failed.notice, Some(Act::Retry(failed.retry)), !self.model.prompt_busy());
        }
    }

    fn status_stack(&mut self, ui: &mut Ui) {
        for (key, notice, again) in rows(&self.model.snapshot) {
            self.status(ui, key, &notice, again, true);
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.header_strip(ui);
            kit::divider(ui, self.kit);
        });
    }

    fn header_strip(&mut self, ui: &mut Ui) {
        let c = &self.kit.c;
        let width = ui.available_width();
        let (above, drag) = ui.allocate_exact_size(Vec2::new(width, c.tray_header_height - c.control_stroke), Sense::drag());
        if drag.drag_started() {
            self.out.drag = true;
        }
        let rect = above.with_max_y(above.bottom() + c.control_stroke);
        let glyph = self.pictures.glyph(ui.ctx(), self.model.snapshot.light(), self.dark());
        let left = rect.left() + f32::from(BODY_PAD);
        let glyph_rect = egui::Rect::from_center_size(egui::pos2(left + GLYPH / 2.0, rect.center().y), Vec2::splat(GLYPH));
        ui.painter().image(glyph, glyph_rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        let ink = self.kit.ink(ColourRole::TextSecondary);
        let galley = ui.painter().layout_no_wrap("BattlePlan Recorder".to_owned(), self.kit.font(TypeRole::Label), ink);
        ui.painter().galley(egui::pos2(glyph_rect.right() + 8.0, rect.center().y - galley.size().y / 2.0), galley, ink);
        let caption = kit::caption_width(self.kit);
        let close = egui::Rect::from_min_size(egui::pos2(rect.right() - caption, rect.top()), Vec2::new(caption, rect.height()));
        let minimise = close.translate(Vec2::new(-caption, 0.0));
        if kit::caption(ui, self.kit, minimise, Icon::WindowMinimise, words::MINIMISE, false).clicked() {
            self.act(Act::Minimise);
        }
        if kit::caption(ui, self.kit, close, Icon::Close, words::CLOSE, true).clicked() {
            self.act(Act::Close);
        }
    }

    fn body(&mut self, ui: &mut Ui, add: impl FnOnce(&mut Self, &mut Ui)) {
        egui::Frame::new().inner_margin(egui::Margin::same(BODY_PAD)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = BODY_GAP;
            ui.set_width(ui.available_width());
            add(self, ui);
        });
    }

    fn card_margin(&self) -> egui::Margin {
        egui::Margin::same((CARD_GAP - self.kit.c.control_stroke).round() as i8)
    }

    fn row<R>(&mut self, ui: &mut Ui, label: &str, hover: Option<&str>, add: impl FnOnce(&mut Self, &mut Ui) -> R) -> R {
        let width = ui.available_width();
        let height = self.kit.grown(ROW_HEIGHT);
        ui.allocate_ui_with_layout(Vec2::new(width, height), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_height(height);
            let shown = ui.label(self.kit.text(label, TypeRole::Body, self.kit.c.overlay_ink));
            if let Some(hover) = hover {
                shown.on_hover_text(hover);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| add(self, ui)).inner
        })
        .inner
    }

    fn rule(&self, ui: &mut Ui) {
        kit::divider(ui, self.kit);
    }

    fn switch_row(&mut self, ui: &mut Ui, label: &str, hover: Option<&str>, on: bool) -> Option<bool> {
        kit::switch_row(ui, self.kit, label, on, hover)
    }

    fn group<R>(&mut self, ui: &mut Ui, heading: Option<&str>, add: impl FnOnce(&mut Self, &mut Ui) -> R) -> R {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            if let Some(heading) = heading {
                kit::group(ui, self.kit, heading);
            }
            self.kit.card(ui, egui::Margin::symmetric(10, 0), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.set_width(ui.available_width());
                add(self, ui)
            })
        })
        .inner
    }

    fn card_name(&mut self, ui: &mut Ui, name: &str, temporary: bool, width: f32) {
        let strong = |text: &str| self.kit.strong(text, TypeRole::Body, self.kit.c.overlay_ink);
        let shown = words::fitted_name(name, |text| drawn_width(ui, strong(text)) <= width);
        let cut = shown != name;
        let hover = match (temporary, cut) {
            (true, true) => Some(format!("{name}\n{}", words::NAMED_ON_SAVE)),
            (true, false) => Some(words::NAMED_ON_SAVE.to_owned()),
            (false, true) => Some(name.to_owned()),
            (false, false) => None,
        };
        let sense = if hover.is_some() { Sense::hover() | Sense::focusable_noninteractive() } else { Sense::hover() };
        let label = ui.add(egui::Label::new(strong(&shown)).truncate().sense(sense));
        label.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, name));
        if let Some(hover) = hover {
            if label.has_focus() {
                label.show_tooltip_text(hover);
            } else {
                label.on_hover_text(hover);
            }
        }
    }

    fn card(&mut self, ui: &mut Ui) {
        let model = self.model;
        let Some(card) = words::card(&model.snapshot, model.held_size, model.answering) else {
            self.waiting_row(ui);
            return;
        };
        let asking = words::stop_prompt_visible(model.prompting(), &model.snapshot);
        let country = words::name_parts(&card.name).0.to_owned();
        self.kit.card(ui, self.card_margin(), |ui| {
            ui.set_width(ui.available_width());
            self.card_row(ui, &card, &country, asking);
            if asking {
                self.rule(ui);
                self.question(ui);
            }
        });
    }

    fn card_row(&mut self, ui: &mut Ui, card: &words::Card, country: &str, asking: bool) {
        let model = self.model;
        let block = ui.id().with("card text block");
        let height: f32 = ui.ctx().data(|data| data.get_temp(block)).unwrap_or(FLAG.y);
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let flag_rect = egui::Rect::from_min_size(egui::pos2(row.left(), row.center().y - FLAG.y / 2.0), FLAG);
        let mut flag_ui = ui.new_child(egui::UiBuilder::new().max_rect(flag_rect));
        self.flag(&mut flag_ui, card.flag.as_ref(), country, FLAG);
        let mut action_ui = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)));
        let action = match card.action {
            Some(CardAction::Stop) => {
                let stop = kit::button(&mut action_ui, self.kit, if asking { Kind::Primary } else { Kind::Secondary }, "\u{25a0} Stop", true);
                stop.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, asking, "Stop"));
                self.focus(&stop, Focus::Stop);
                if stop.clicked() {
                    self.act(Act::ToggleAsk);
                }
                Some(stop.rect)
            }
            Some(CardAction::Record) => {
                let record = kit::record_button(&mut action_ui, self.kit);
                if record.clicked() {
                    self.act(Act::Record);
                }
                Some(record.rect)
            }
            Some(CardAction::Open) => {
                let open = kit::button(&mut action_ui, self.kit, Kind::Primary, "Watch", true);
                if open.clicked() {
                    self.act(Act::Open(model.snapshot.recording.clone()));
                }
                Some(open.rect)
            }
            None => None,
        };
        let right = action.map_or(row.right(), |rect| rect.left() - CARD_GAP);
        let text_rect = egui::Rect::from_min_max(egui::pos2(flag_rect.right() + CARD_GAP, row.top()), egui::pos2(right.max(flag_rect.right() + CARD_GAP), row.bottom()));
        let mut text_ui = ui.new_child(egui::UiBuilder::new().max_rect(text_rect).layout(egui::Layout::top_down(egui::Align::Min)));
        text_ui.spacing_mut().item_spacing.y = CARD_LINE_GAP;
        let room = text_rect.width();
        self.card_name(&mut text_ui, &card.name, card.temporary, room);
        let state = self.kit.strong(card.state, TypeRole::Label, ColourRole::TextPrimary);
        let beside = card.when.as_ref().map(|when| self.kit.text(format!("\u{b7} {when}"), TypeRole::Label, ColourRole::TextSecondary));
        let below = beside.as_ref().filter(|beside| {
            let gap = CARD_LINE_GAP * 2.0;
            DOT + gap + drawn_width(&text_ui, state.clone()) + gap + drawn_width(&text_ui, (*beside).clone()) > room
        });
        let below = below.and(card.when.as_ref()).map(|when| self.kit.text(when, TypeRole::Label, ColourRole::TextSecondary));
        text_ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = CARD_LINE_GAP * 2.0;
            self.dot(ui, card.dot);
            ui.label(state);
            if let Some(beside) = beside.filter(|_| below.is_none()) {
                ui.label(beside);
            }
        });
        if let Some(below) = below {
            text_ui.label(below);
        }
        if let Some(bytes) = card.size {
            text_ui.label(self.kit.text(format!("On Disk {}", words::size(bytes)), TypeRole::Label, ColourRole::TextSecondary)).on_hover_text(words::SIZE_ON_DISK);
        }
        let measured = text_ui.min_rect().height().max(FLAG.y).ceil();
        if (measured - height).abs() >= 0.5 {
            ui.ctx().data_mut(|data| data.insert_temp(block, measured));
            ui.ctx().request_repaint();
        }
    }

    fn waiting_row(&mut self, ui: &mut Ui) {
        let model = self.model;
        let snapshot = &model.snapshot;
        ui.horizontal(|ui| {
            ui.label(self.kit.strong(words::phase_name(snapshot.phase), TypeRole::Body, self.kit.c.overlay_ink));
            if snapshot.phase == Phase::NotRecording {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if kit::record_button(ui, self.kit).clicked() {
                        self.act(Act::Record);
                    }
                });
            }
        });
        if snapshot.phase == Phase::NotRecording {
            return;
        }
        match &model.settings {
            Some(view) => self.group(ui, None, |draw, ui| {
                if let Some(on) = draw.switch_row(ui, "Auto Record", Some(words::AUTO_RECORD_HINT), view.settings.record_every_campaign) {
                    draw.act(Act::Settings(SettingsPatch { record_every_campaign: Some(on), ..SettingsPatch::default() }));
                }
            }),
            None => {
                kit::chip(ui, self.kit, if snapshot.automatic { words::AUTO_RECORD_ON } else { words::AUTO_RECORD_OFF });
            }
        }
    }

    fn question(&mut self, ui: &mut Ui) {
        let model = self.model;
        let snapshot = &model.snapshot;
        let discarding = model.discarding();
        ui.horizontal(|ui| {
            ui.label(self.kit.strong(words::prompt_title(model.quitting(), discarding, snapshot.continued), TypeRole::Body, self.kit.c.overlay_ink));
            if !model.quitting() {
                ui.label(self.kit.text(words::session_length(snapshot.started_at, self.now), TypeRole::Label, ColourRole::TextSecondary));
            }
        });
        if discarding {
            kit::body(ui, self.kit, words::discard_consequence(snapshot.continued));
        }
        self.prompt_failure(ui);
        let busy = model.prompt_busy();
        ui.horizontal(|ui| {
            if discarding {
                let cancel = kit::button(ui, self.kit, Kind::Quiet, "Cancel", !busy);
                if ui.memory(|memory| memory.focused().is_none()) {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    self.act(Act::CancelDiscard);
                }
                if model.offers(&Act::Stop(true)) {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.button(ui, Kind::Danger, words::discard_label(model.answering), !busy) {
                            self.act(Act::Stop(true));
                        }
                    });
                }
                return;
            }
            if self.button(ui, Kind::Quiet, "Cancel", !busy) {
                self.act(Act::ToggleAsk);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if model.offers(&Act::Stop(false)) {
                    let save = kit::button(ui, self.kit, Kind::Primary, words::save_label(model.quitting(), model.answering), !busy);
                    if ui.memory(|memory| memory.focused().is_none()) {
                        save.request_focus();
                    }
                    if save.clicked() {
                        self.act(Act::Stop(false));
                    }
                }
                let discard = kit::button(ui, self.kit, Kind::Secondary, "Discard\u{2026}", !busy);
                self.focus(&discard, Focus::Discard);
                if discard.clicked() {
                    self.act(Act::AskDiscard);
                }
            });
        });
    }

    fn compact(&mut self, ui: &mut Ui) {
        let model = self.model;
        self.header(ui);
        self.body(ui, |draw, ui| {
            draw.failure(ui);
            if !words::stop_prompt_visible(model.prompting(), &model.snapshot) {
                draw.prompt_failure(ui);
                return;
            }
            draw.card(ui);
        });
    }

    fn campaign(&mut self, ui: &mut Ui) {
        let model = self.model;
        let snapshot = &model.snapshot;
        let (Some(campaign), Some(view)) = (&snapshot.campaign, &model.settings) else { return };
        if words::card(snapshot, None, None).is_none() || matches!(snapshot.phase, Phase::Saved | Phase::Discarded) {
            return;
        }
        self.group(ui, Some("This Campaign"), |draw, ui| {
            if let Some(record) = draw.switch_row(ui, "Auto Record", None, words::records_automatically(&view.settings, campaign)) {
                draw.act(Act::Campaign(campaign.clone(), Some(record), None));
            }
            draw.rule(ui);
            draw.row(ui, "Next Time It Loads", None, |draw, ui| {
                if let Some(next) = kit::tabs(ui, draw.kit, "Next Time It Loads", words::next_load(&view.settings, campaign), &[(NextLoad::Continue, "Continue"), (NextLoad::NewFile, "New File")], true) {
                    draw.act(Act::Campaign(campaign.clone(), None, Some(next)));
                }
            });
        });
    }

    fn waiting_group(&mut self, ui: &mut Ui) {
        let Some(recordings) = &self.model.recordings else { return };
        let waiting: Vec<&Unsaved> = recordings.unsaved.iter().filter(|row| row.status != Row::Recording).collect();
        if waiting.is_empty() {
            return;
        }
        self.group(ui, Some("Waiting To Save"), |draw, ui| {
            for (at, row) in waiting.into_iter().enumerate() {
                if at > 0 {
                    draw.rule(ui);
                }
                draw.unsaved(ui, row);
            }
        });
    }

    fn update_ask(&mut self, ui: &mut Ui) {
        let model = self.model;
        let (Some(state), Some(ask)) = (model.update.as_ref(), model.update_ask.as_ref()) else { return };
        let version = state.downloaded_version.clone().or_else(|| state.available_version.clone()).unwrap_or_default();
        self.kit.card(ui, self.card_margin(), |ui| {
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
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.button(ui, Kind::Primary, "Restart", state.install_blocked.is_none() && !model.update_pending) {
                        self.act(Act::UpdateRestart);
                    }
                });
            });
        });
    }

    fn footer(&mut self, ui: &mut Ui) {
        self.rule(ui);
        let model = self.model;
        ui.horizontal(|ui| {
            if kit::icon_label_button(ui, self.kit, Icon::Monitor, "Open BattlePlan").clicked() {
                self.act(Act::Open(None));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(pill) = words::update_pill(model.update.as_ref(), model.update_pending) {
                    let availability = chrome_controls::Availability::held_if(!pill.enabled, pill.tip.as_deref().unwrap_or(&pill.name));
                    let press = chrome_controls::icon_button(ui, &self.kit.c, &self.kit.tokens, kit::icon_size(self.kit), pill.glyph.icon(), &pill.name, availability);
                    let marks = chrome_controls::update::marks(&self.kit.c, &self.kit.frame, &self.kit.tokens, press.rect, pill.glyph, pill.failed, ui.input(|input| input.time), self.kit.reduced);
                    ui.painter().extend(marks.shapes);
                    if let Some((rect, icon, ink)) = marks.badge {
                        chrome_controls::glyph::paint(ui.painter(), rect, icon, ink);
                    }
                    if marks.turning {
                        ui.ctx().request_repaint();
                    }
                    let press = press.on_hover_text(pill.tip.as_deref().unwrap_or(&pill.name));
                    self.focus(&press, Focus::Update);
                    if press.clicked() {
                        self.act(Act::UpdatePress);
                    }
                }
                let settings = kit::icon_button(ui, self.kit, Icon::Settings, "Settings", model.settings.is_some(), None);
                self.focus(&settings, Focus::Opens(View::Settings));
                if settings.clicked() {
                    self.act(Act::View(View::Settings));
                }
                let waiting = model.recordings.as_ref().map_or(0, |recordings| words::waiting_count(&recordings.unsaved));
                let label = if waiting > 0 { format!("Recordings, {waiting} Waiting To Save") } else { "Recordings".to_owned() };
                let recordings = kit::icon_button(ui, self.kit, Icon::List, &label, true, (waiting > 0).then_some(waiting));
                self.focus(&recordings, Focus::Opens(View::Recordings));
                if recordings.clicked() {
                    self.act(Act::View(View::Recordings));
                }
            });
        });
    }

    fn main(&mut self, ui: &mut Ui) {
        let model = self.model;
        let asking = words::stop_prompt_visible(model.prompting(), &model.snapshot) || model.update_asked();
        self.header(ui);
        self.body(ui, |draw, ui| {
            draw.card(ui);
            let dim = if asking { DIMMED } else { 1.0 };
            ui.scope(|ui| {
                ui.set_opacity(dim);
                ui.add_enabled_ui(!asking, |ui| {
                    ui.spacing_mut().item_spacing.y = BODY_GAP;
                    draw.failure(ui);
                    if !asking {
                        draw.prompt_failure(ui);
                    }
                    draw.status_stack(ui);
                    draw.campaign(ui);
                    draw.waiting_group(ui);
                });
            });
            if model.update_asked() {
                draw.update_ask(ui);
            }
            ui.scope(|ui| {
                ui.set_opacity(dim);
                ui.add_enabled_ui(!asking, |ui| {
                    if let Some(line) = words::update_line(model.update.as_ref(), model.update_pending) {
                        draw.status(ui, "update line", &line, Some(Act::UpdatePress), true);
                    }
                    draw.footer(ui);
                });
            });
        });
    }

    fn top(&mut self, ui: &mut Ui, title: &str, trailing: impl FnOnce(&mut Self, &mut Ui)) {
        ui.horizontal(|ui| {
            let back = kit::icon_button(ui, self.kit, Icon::ChevronLeft, "Back", true, None);
            self.focus(&back, Focus::Opens(View::Main));
            if back.clicked() {
                self.act(Act::View(View::Main));
            }
            kit::heading(ui, self.kit, title);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| trailing(self, ui));
        });
    }

    fn recordings(&mut self, ui: &mut Ui) {
        if self.model.row_menu.is_some() && ui.input(|input| input.pointer.any_click()) {
            self.act(Act::RowMenu(None));
        }
        self.header(ui);
        self.body(ui, |draw, ui| {
            draw.top(ui, "Recordings", |draw, ui| {
                if kit::icon_button(ui, draw.kit, Icon::Folder, "Show Folder", true, None).clicked() {
                    draw.act(Act::Folder);
                }
            });
            draw.failure(ui);
            let model = draw.model;
            let Some(recordings) = &model.recordings else {
                if model.failure.is_none() {
                    draw.status(ui, "reading", &Notice::new(Tone::Busy, "Reading Recordings"), None, true);
                }
                return;
            };
            egui::ScrollArea::vertical().max_height(draw.kit.grown(LIST_HEIGHT)).min_scrolled_height(draw.kit.grown(LIST_HEIGHT)).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = BODY_GAP;
                draw.waiting_group(ui);
                if let Some(unreadable) = &recordings.unreadable {
                    draw.status(ui, "unreadable", &words::unreadable(unreadable), Some(Act::Relist), !model.relisting);
                }
                if !recordings.saved.is_empty() {
                    let paths: Vec<String> = recordings.saved.iter().map(|row| row.path.clone()).collect();
                    let folders = words::distinguishing_folders(&paths);
                    draw.group(ui, Some("Saved"), |draw, ui| {
                        for (at, (row, folder)) in recordings.saved.iter().zip(folders).enumerate() {
                            if at > 0 {
                                draw.rule(ui);
                            }
                            draw.saved(ui, row, folder.as_deref());
                        }
                    });
                }
                if recordings.saved.is_empty() && recordings.unsaved.is_empty() && recordings.unreadable.is_none() {
                    let folder = model.settings.as_ref().map(|view| view.recordings_folder.as_str());
                    ui.vertical_centered(|ui| {
                        ui.label(draw.kit.strong(words::NO_RECORDINGS_YET, TypeRole::Body, draw.kit.c.overlay_ink));
                        if let Some(folder) = folder {
                            ui.add(egui::Label::new(draw.kit.text(words::saved_in(folder), TypeRole::Label, ColourRole::TextSecondary)).wrap()).on_hover_text(folder);
                            if draw.button(ui, Kind::Secondary, Fix::ShowFolder.label(), true) {
                                draw.act(Act::Folder);
                            }
                        }
                    });
                }
            });
        });
    }

    fn recording_info(&mut self, ui: &mut Ui, rect: egui::Rect, flag: Option<&FlagImage>, name: &str, meta: String) {
        let mut line = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        line.spacing_mut().item_spacing.x = CARD_GAP;
        self.flag(&mut line, flag, words::name_parts(name).0, ROW_FLAG);
        let room = line.available_width();
        let kit = self.kit;
        let height = ui.fonts_mut(|fonts| fonts.row_height(&kit.font(TypeRole::Body)) + fonts.row_height(&kit.font(TypeRole::Label)));
        line.vertical(|ui| {
            ui.set_width(room);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(((rect.height() - height) / 2.0).max(0.0));
            let title = |text: &str| kit.text(text, TypeRole::Body, kit.c.overlay_ink);
            let shown = words::fitted_name(name, |text| drawn_width(ui, title(text)) <= room);
            let label = ui.add(egui::Label::new(title(&shown)).truncate());
            if shown != name {
                label.on_hover_text(name);
            }
            ui.add(egui::Label::new(kit.text(meta, TypeRole::Label, ColourRole::TextSecondary)).truncate());
        });
    }

    fn unsaved(&mut self, ui: &mut Ui, row: &Unsaved) {
        let key = format!("{}/{}", row.session, row.campaign);
        let ready = matches!(row.status, Row::Waiting | Row::Recovered);
        let asking = self.model.confirming_waiting.as_deref() == Some(key.as_str()) && ready;
        let name = words::recording_name(row.name.as_deref());
        ui.vertical(|ui| {
            let (mut rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), self.kit.grown(ROW_HEIGHT + 8.0)), Sense::hover());
            if ready && !asking {
                let mut actions = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
                let save = Act::Waiting { session: row.session.clone(), campaign: row.campaign.clone(), discard: false };
                let label = if row.status == Row::Recovered { "Recover" } else { "Save" };
                if self.model.offers(&save) && self.button(&mut actions, Kind::Primary, label, true) {
                    self.act(save);
                }
                let discard = kit::button(&mut actions, self.kit, Kind::Quiet, "Discard\u{2026}", true);
                self.focus(&discard, Focus::WaitingDiscard);
                if discard.clicked() {
                    self.act(Act::AskDiscardWaiting(Some(key.clone())));
                }
                rect.max.x = discard.rect.left();
            }
            self.recording_info(ui, rect, row.flag.as_ref(), &name, words::unsaved_meta(row));
            if asking {
                kit::body(ui, self.kit, words::waiting_discard_question(row.recording.is_some()));
                ui.horizontal(|ui| {
                    let cancel = kit::button(ui, self.kit, Kind::Quiet, "Cancel", true);
                    if ui.memory(|memory| memory.focused().is_none()) {
                        cancel.request_focus();
                    }
                    if cancel.clicked() {
                        self.act(Act::AskDiscardWaiting(None));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.button(ui, Kind::Danger, "Discard", true) {
                            self.act(Act::Waiting { session: row.session.clone(), campaign: row.campaign.clone(), discard: true });
                        }
                    });
                });
            }
        });
    }

    fn saved(&mut self, ui: &mut Ui, row: &Saved, folder: Option<&str>) {
        let name = words::recording_display_name(&row.path);
        let full = words::qualified_name(folder, &row.path);
        let menu_open = self.model.row_menu.as_deref() == Some(row.path.as_str());
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, self.kit.grown(ROW_HEIGHT + 8.0)), Sense::click());
        chrome_controls::access::button(&response, &full, chrome_controls::Availability::Open);
        if menu_open || response.hovered() || chrome_controls::focus::ring(&response) {
            let inset = self.kit.tokens.space.get(SpaceRole::Xs);
            let band = rect.expand2(Vec2::new(inset, -inset));
            ui.painter().rect_filled(band, self.kit.radius(self.kit.c.control_radius), self.kit.ink(self.kit.c.row_hover_band));
        }
        let meta = match folder {
            Some(folder) => format!("{folder} \u{b7} {}", words::saved_meta(row)),
            None => words::saved_meta(row),
        };
        let side = kit::icon_side(self.kit);
        let more_rect = egui::Rect::from_center_size(egui::pos2(rect.right() - side / 2.0, rect.center().y), Vec2::splat(side));
        self.recording_info(ui, rect.with_max_x(more_rect.left()), row.flag.as_ref(), &name, meta);
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let more = kit::icon_button_at(&mut inner, self.kit, more_rect, Icon::More, "More");
        if more.clicked() {
            self.act(Act::RowMenu(if menu_open { None } else { Some(row.path.clone()) }));
        } else if response.on_hover_text(format!("{full}\nOpen In BattlePlan")).clicked() {
            self.act(Act::Open(Some(row.path.clone())));
        }
        if menu_open {
            match kit::menu(ui, self.kit, egui::Id::new(("row menu", &row.path)), rect, &["Open In BattlePlan", "Show In Folder"]) {
                Some(0) => {
                    self.act(Act::RowMenu(None));
                    self.act(Act::Open(Some(row.path.clone())));
                }
                Some(_) => self.act(Act::Reveal(row.path.clone())),
                None => {}
            }
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        self.header(ui);
        self.body(ui, |draw, ui| {
            draw.top(ui, "Settings", |_, _| {});
            draw.failure(ui);
            let model = draw.model;
            let Some(view) = &model.settings else { return };
            let settings = &view.settings;
            draw.group(ui, Some("Recording"), |draw, ui| {
                if let Some(on) = draw.switch_row(ui, "Auto Record", Some(words::AUTO_RECORD_HINT), settings.record_every_campaign) {
                    draw.act(Act::Settings(SettingsPatch { record_every_campaign: Some(on), ..SettingsPatch::default() }));
                }
                draw.rule(ui);
                if let Some(on) = draw.switch_row(ui, "Auto Save", Some(words::AUTO_SAVE_HINT), settings.auto_save) {
                    draw.act(Act::Settings(SettingsPatch { auto_save: Some(on), ..SettingsPatch::default() }));
                }
                draw.rule(ui);
                if let Some(on) = draw.switch_row(ui, "Show After Save", None, settings.show_after_save) {
                    draw.act(Act::Settings(SettingsPatch { show_after_save: Some(on), ..SettingsPatch::default() }));
                }
            });
            let hover = format!("{}\n{}", view.recordings_folder, words::SHARED_WITH_BATTLEPLAN);
            draw.group(ui, Some("Folders"), |draw, ui| {
                draw.row(ui, "Recordings Folder", Some(&hover), |draw, ui| {
                    if !view.proton && draw.button(ui, Kind::Secondary, "Change\u{2026}", true) {
                        draw.act(Act::SaveFolder);
                    }
                    let name = words::folder_name(&view.recordings_folder);
                    ui.label(draw.kit.text(short(ui, draw.kit, &name, draw.kit.grown(110.0)), TypeRole::Label, ColourRole::TextSecondary)).on_hover_text(&hover);
                });
            });
            if let Some(unread) = &view.folders_unread {
                draw.status(ui, "folders", &words::folders_unreadable(unread), None, true);
            }
            if view.proton {
                return;
            }
            draw.group(ui, Some("Start Automatically"), |draw, ui| {
                if let Some(on) = draw.switch_row(ui, "With Windows", None, view.start_with_windows) {
                    draw.act(Act::Settings(SettingsPatch { start_with_windows: Some(on), ..SettingsPatch::default() }));
                }
                draw.rule(ui);
                if let Some(on) = draw.switch_row(ui, "With BattlePlan", None, settings.start_with_replay) {
                    draw.act(Act::Settings(SettingsPatch { start_with_replay: Some(on), ..SettingsPatch::default() }));
                }
            });
            draw.version(ui);
            if model.update_asked() {
                draw.update_ask(ui);
            }
        });
    }

    fn version(&mut self, ui: &mut Ui) {
        let model = self.model;
        let state = model.update.as_ref();
        let title = format!("BattlePlan Recorder {}", state.map(|state| state.current_version).unwrap_or_default()).trim_end().to_owned();
        if let Some(error) = model.update_read.as_deref().filter(|_| state.is_none()) {
            self.status(ui, "updates unavailable", &words::updates_unavailable(error), Some(Act::UpdateRetry), true);
            return;
        }
        let failure = words::update_failure(state);
        let row = words::version(state, model.update_pending);
        self.group(ui, Some("Version"), |draw, ui| draw.version_row(ui, &title, failure.is_none().then_some(&row)));
        if let Some(failure) = failure {
            self.status(ui, "update failure", &failure, Some(Act::UpdatePress), !model.update_pending);
        }
    }

    fn version_row(&mut self, ui: &mut Ui, title: &str, row: Option<&words::Version>) {
        let kit = self.kit;
        let pad = kit.tokens.space.get(SpaceRole::Sm);
        let block = ui.id().with("version text block");
        let text_height: f32 = ui.ctx().data(|data| data.get_temp(block)).unwrap_or(0.0);
        let height = (text_height.max(kit::button_height(kit)) + 2.0 * pad).max(kit.grown(ROW_HEIGHT));
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let mut right = rect.right();
        if let Some((label, enabled, restarts)) = row.and_then(|row| row.button.map(|label| (label, row.enabled, row.restarts))) {
            let mut action_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
            let kind = if restarts { Kind::Primary } else { Kind::Secondary };
            let press = kit::button(&mut action_ui, kit, kind, label, enabled);
            self.focus(&press, Focus::UpdateSettings);
            if press.clicked() {
                self.act(Act::UpdatePress);
            }
            right = press.rect.left() - CARD_GAP;
        }
        let top = rect.center().y - text_height / 2.0;
        let text_rect = egui::Rect::from_min_max(egui::pos2(rect.left(), top), egui::pos2(right.max(rect.left()), rect.bottom()));
        let mut text_ui = ui.new_child(egui::UiBuilder::new().max_rect(text_rect).layout(egui::Layout::top_down(egui::Align::Min)));
        text_ui.spacing_mut().item_spacing.y = CARD_LINE_GAP;
        text_ui.add(egui::Label::new(kit.text(title, TypeRole::Body, kit.c.overlay_ink)).wrap());
        if let Some(row) = row {
            text_ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = CARD_LINE_GAP * 2.0;
                if row.busy {
                    self.dot(ui, Dot::Spin);
                }
                let status = row.quantity.as_ref().map_or_else(|| row.status.clone(), |quantity| format!("{} \u{b7} {quantity}", row.status));
                ui.add(egui::Label::new(kit.text(status, TypeRole::Label, ColourRole::TextSecondary)).wrap());
            });
            if let Some(blocked) = &row.blocked {
                text_ui.add(egui::Label::new(kit.text(blocked, TypeRole::Label, kit.c.notice_ink)).wrap());
            }
        }
        let measured = text_ui.min_rect().height().ceil();
        if (measured - text_height).abs() >= 0.5 {
            ui.ctx().data_mut(|data| data.insert_temp(block, measured));
            ui.ctx().request_repaint();
        }
    }
}

pub fn rows(snapshot: &crate::snapshot::Snapshot) -> Vec<(&'static str, Notice, Option<Act>)> {
    let mut rows: Vec<(&'static str, Notice, Option<Act>)> = Vec::new();
    if let Some(problem) = &snapshot.problem {
        let fix = match problem.fix {
            None | Some(Fix::ShowFiles) if problem.failure() => snapshot.session.as_ref().map(|_| Fix::ShowFiles),
            other => other,
        };
        let again = problem.is(crate::fault::Problem::NotConnected).then_some(Act::Record);
        let earlier = snapshot.phase == Phase::Waiting && problem.failure() && problem.quantity.is_none();
        let quantity = if earlier { Some(words::LAST_SESSION.to_owned()) } else { problem.quantity.clone() };
        rows.push(("problem", Notice { fix, quantity, ..problem.clone() }, again));
    }
    if let Some(behind) = snapshot.behind.filter(|_| snapshot.live()) {
        rows.push(("behind", Notice::warning(words::FALLING_BEHIND).quantity(words::hours_text(behind)).reason(words::FALLING_BEHIND_REASON), None));
    }
    if let Some(build) = &snapshot.build_warning {
        rows.push(("build", Notice::warning(words::UNRECOGNISED_BUILD).details(build.as_str()).fix(Fix::CheckForUpdates), None));
    }
    if let Some(omitted) = words::omitted(snapshot.omitted.as_ref()) {
        rows.push(("omitted", omitted, None));
    }
    if let Some(unread) = &snapshot.folders_unread {
        rows.push(("folders", words::folders_unreadable(unread), None));
    }
    rows.sort_by_key(|(_, notice, _)| match notice.tone {
        Tone::Error => 0,
        Tone::Warning => 1,
        Tone::Busy => 2,
        Tone::Quiet => 3,
    });
    rows
}

fn corner(radius: f32) -> egui::CornerRadius {
    egui::CornerRadius::same(radius.round().clamp(0.0, f32::from(u8::MAX)) as u8)
}

pub fn panel(ui: &mut Ui, kit: &Kit, model: &Model, now: u64, pictures: &mut Pictures) -> (Out, f32) {
    let frame = kit.panel();
    let response = egui::CentralPanel::default().frame(frame).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let scrolled = egui::ScrollArea::vertical().auto_shrink([false, true]).scroll_source(egui::scroll_area::ScrollSource { drag: egui::scroll_area::DragScroll::Never, ..egui::scroll_area::ScrollSource::ALL }).show(ui, |ui| ui.vertical(|ui| draw(ui, kit, model, now, pictures)).inner);
        (scrolled.inner, scrolled.content_size.y)
    });
    chrome_controls::menu::highlight(&ui.ctx().layer_painter(response.response.layer_id), frame, response.response.rect, kit.ink(kit.c.overlay_highlight));
    let (out, content) = response.inner;
    (out, (content + frame.total_margin().sum().y).ceil())
}

fn draw(ui: &mut Ui, kit: &Kit, model: &Model, now: u64, pictures: &mut Pictures) -> Out {
    let mut draw = Draw { kit, model, now, pictures, out: Out::default() };
    ui.spacing_mut().item_spacing.y = 0.0;
    if model.compact {
        draw.compact(ui);
    } else {
        match model.view {
            View::Recordings => draw.recordings(ui),
            View::Settings if model.settings.is_some() => draw.settings(ui),
            _ => draw.main(ui),
        }
    }
    draw.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::Snapshot;

    #[test]
    fn falling_behind_and_an_unrecognised_build_reach_the_panels_status_rows_worst_first() {
        let snapshot = Snapshot { phase: Phase::Recording, behind: Some(14), build_warning: Some("build 1.16.4 unknown".into()), problem: Some(Notice::failed(words::HOURS_NOT_RECORDED).quantity("2 Hours")), folders_unread: Some("folders.json: expected value".into()), ..Snapshot::default() };
        let titles: Vec<String> = rows(&snapshot).into_iter().map(|(_, notice, _)| notice.title).collect();
        assert_eq!(titles, [words::HOURS_NOT_RECORDED, "Falling Behind", "Unrecognised Game Build", words::FOLDERS_UNREADABLE]);
        let quantity = rows(&snapshot).into_iter().find(|(key, ..)| *key == "behind").and_then(|(_, notice, _)| notice.quantity);
        assert_eq!(quantity.as_deref(), Some("14 Hours"));
        assert!(rows(&Snapshot { phase: Phase::Recording, ..Snapshot::default() }).is_empty(), "nothing shows for a healthy recording");
        let saving = Snapshot { phase: Phase::Saving, behind: Some(14), ..Snapshot::default() };
        assert!(rows(&saving).is_empty(), "falling behind is only while recording");
        let behind = rows(&snapshot).into_iter().find(|(key, ..)| *key == "behind").map(|(_, notice, _)| notice).expect("falling behind");
        assert_eq!(behind.reason.as_deref(), Some(words::FALLING_BEHIND_REASON), "falling behind says what it means for the recording");
        let build = rows(&snapshot).into_iter().find(|(key, ..)| *key == "build").map(|(_, notice, _)| notice).expect("the build warning");
        assert_eq!(build.fix, Some(Fix::CheckForUpdates));
        assert_eq!(build.details, snapshot.build_warning);
        let waited = Snapshot { problem: Some(words::trouble(recorder::controller::Trouble::UnknownBuild, "withheld")), ..Snapshot::default() };
        let last = rows(&waited).into_iter().next().map(|(_, notice, _)| notice).expect("the failure");
        assert_eq!(last.quantity.as_deref(), Some(words::LAST_SESSION), "while waiting, a failure belongs to the last session");
        let live = Snapshot { phase: Phase::Recording, ..waited };
        assert_eq!(rows(&live).into_iter().next().and_then(|(_, notice, _)| notice.quantity), None, "while recording it is this session's");
        let mut partial = Snapshot { problem: Some(words::trouble(recorder::controller::Trouble::Unfinished, "spool retained")), ..Snapshot::default() };
        assert_eq!(rows(&partial)[0].1.fix, None, "a timeout before attachment has no session directory to show");
        partial.session = Some("attached".into());
        assert_eq!(rows(&partial)[0].1.fix, Some(Fix::ShowFiles));
    }
}
