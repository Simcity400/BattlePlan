use std::path::{Path, PathBuf};

use app_base::ui_types::Folder;
use app_state::app::App;
use egui::{Layout, Sense, Stroke, Ui, Vec2};
use scene_style::{SpaceRole, TypeRole};

use crate::chrome::{Act, NO_CAMPAIGN, OPEN_REPLAY};
use crate::components::{self as kit_ui, Kind, Kit, Size};
use crate::icons::{self, Icon};

pub const PITCH: &str = "Record your campaigns and replay every hour of the war.";
pub const DROP_HINT: &str = "Or drop a .battleplan file here.";
pub const FIND_GAME: &str = "Find Game…";
pub const BROWSE: &str = "Browse…";
pub const CHANGE: &str = "Change…";
pub const GET_STARTED: &str = "Get started";
const GAME_MISSING: &str = "Not found yet. The map and artwork come from it.";
const USER_MISSING: &str = "Not found yet. Mods are read from it.";
const RECORDINGS_UNREAD: &str = "Can't be read. Choose another folder.";

struct Row {
    folder: Folder,
    path: Option<PathBuf>,
    missing: &'static str,
    find: &'static str,
    failed: bool,
}

pub(crate) fn greeting(app: &App) -> bool {
    app.settings().value().review_folders && app.campaigns().shown().is_none()
}

pub(crate) fn settle(app: &App, acts: &mut Vec<Act>) {
    let settings = app.settings().value();
    if settings.review_folders && app.campaigns().shown().is_some() {
        acts.push(reviewed(app));
    }
}

fn reviewed(app: &App) -> Act {
    let mut next = app.settings().value().clone();
    next.review_folders = false;
    Act::app(app_state::app::AppEvent::Settings(next))
}

pub(crate) fn show(ui: &mut Ui, kit: &Kit, app: &App, salt: &str, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let ctx = ui.ctx().clone();
    let greeting = greeting(app);
    let id = egui::Id::new(("welcome", salt, greeting));
    let opacity = rise(&ctx, kit, id);
    let area = ui.max_rect();
    let width = (area.width() - c.page_pad_x - c.page_pad_x).min(c.settings_path_width + c.modal_pad_x + c.modal_pad_x).max(0.0);
    let height_key = id.with("height");
    let measured = ctx.data(|data| data.get_temp::<f32>(height_key));
    let top = measured.map_or(c.empty_page_pad_y, |height| f32::midpoint((area.height() - height).max(0.0), 0.0).max(c.empty_page_pad_y));
    let mut height = 0.0;
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
        ui.multiply_opacity(opacity);
        ui.add_space(top + c.empty_rise_offset * (1.0 - opacity));
        ui.horizontal_top(|ui| {
            ui.add_space(f32::midpoint((ui.available_width() - width).max(0.0), 0.0));
            let column = ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(egui::Align::Center), |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
                hero(ui, kit);
                ui.add_space(kit.space(SpaceRole::Xxl));
                if greeting {
                    checklist(ui, kit, app, id, width, acts);
                    ui.add_space(kit.space(SpaceRole::Xxl));
                    if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, GET_STARTED).clicked() {
                        acts.push(reviewed(app));
                    }
                } else {
                    actions(ui, kit, id, acts);
                }
                ui.add_space(kit.space(SpaceRole::Lg));
                ui.add(egui::Label::new(kit.text(DROP_HINT, TypeRole::Label, c.quiet_ink)).wrap());
            });
            height = column.response.rect.height();
        });
        ui.add_space(c.empty_page_pad_y);
    });
    if height > 0.0 && measured.is_none_or(|was| (was - height).abs() > 1.0) {
        ctx.data_mut(|data| data.insert_temp(height_key, height));
        ctx.request_repaint();
    }
}

fn rise(ctx: &egui::Context, kit: &Kit, id: egui::Id) -> f32 {
    let now = ctx.input(|input| input.time);
    let frame = ctx.cumulative_frame_nr();
    let key = id.with("rise");
    let started = match ctx.data(|data| data.get_temp::<(f64, u64)>(key)) {
        Some((started, last)) if last.saturating_add(1) >= frame => started,
        _ => now,
    };
    ctx.data_mut(|data| data.insert_temp(key, (started, frame)));
    let motion = scene_style::Motion { duration_ms: kit.c.empty_rise_ms, easing: kit.tokens.motion.overlay_in.easing };
    crate::menu::eased(ctx, kit, motion, started)
}

fn hero(ui: &mut Ui, kit: &Kit) {
    let c = &kit.c;
    let (tile, _) = ui.allocate_exact_size(Vec2::splat(c.empty_icon_tile_size), Sense::hover());
    if let Some(mark) = mark(ui.ctx()) {
        egui::Image::new((mark.id(), tile.size())).paint_at(ui, tile);
    }
    ui.add_space(kit.space(SpaceRole::Xl));
    ui.add(egui::Label::new(kit.text(NO_CAMPAIGN, c.empty_title_font, c.overlay_ink)).wrap());
    ui.add_space(kit.space(SpaceRole::Md));
    ui.add(egui::Label::new(kit.text(PITCH, TypeRole::Body, c.quiet_ink)).wrap());
}

fn mark(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let key = egui::Id::new("welcome brand mark");
    if let Some(held) = ctx.data(|data| data.get_temp::<Option<egui::TextureHandle>>(key)) {
        return held;
    }
    let made = app_base::brand::mark().map(|image| ctx.load_texture("battleplan mark", image, egui::TextureOptions::LINEAR));
    ctx.data_mut(|data| data.insert_temp(key, made.clone()));
    made
}

fn rows(app: &App) -> [Row; 3] {
    let folders = app.folders();
    let failed = matches!(app.library().state(), app_state::library::Listing::Failed { .. });
    [
        Row { folder: Folder::Game, path: folders.game, missing: GAME_MISSING, find: FIND_GAME, failed: false },
        Row { folder: Folder::User, path: folders.user, missing: USER_MISSING, find: BROWSE, failed: false },
        Row { folder: Folder::Recordings, path: folders.recordings, missing: RECORDINGS_UNREAD, find: CHANGE, failed },
    ]
}

fn named(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

fn checklist(ui: &mut Ui, kit: &Kit, app: &App, id: egui::Id, width: f32, acts: &mut Vec<Act>) {
    let c = &kit.c;
    let ctx = ui.ctx().clone();
    let checking = app.folders_asked().is_some();
    let edge = Stroke::new(c.control_stroke, kit.ink(c.divider_line));
    let pad = kit.space(SpaceRole::Lg);
    let gap = kit.space(SpaceRole::Md);
    let glyph = c.empty_icon_size * 0.5;
    let card = egui::Frame::new().stroke(edge).corner_radius(kit.radius(c.overlay_radius));
    card.show(ui, |ui| {
        let inner = width - c.control_stroke - c.control_stroke;
        ui.set_width(inner);
        ui.spacing_mut().item_spacing.y = 0.0;
        for (at, row) in rows(app).into_iter().enumerate() {
            if at > 0 {
                ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), edge);
            }
            let found = row.path.is_some() && !row.failed;
            let key = id.with(("row height", at));
            let tall = ctx.data(|data| data.get_temp::<f32>(key)).unwrap_or(0.0);
            let mut measured = 0.0_f32;
            ui.add_space(pad);
            ui.allocate_ui_with_layout(Vec2::new(inner, tall), Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_width(inner);
                ui.set_min_height(tall);
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_space(pad - gap);
                let (mark, _) = ui.allocate_exact_size(Vec2::splat(glyph), Sense::hover());
                let (icon, ink) = if found { (Icon::Check, c.positive_ink) } else { (Icon::Alert, c.warning_ink) };
                icons::paint(ui.painter(), mark, icon, kit.ink(ink));
                let action = if found { CHANGE } else { row.find };
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(pad - gap);
                    let button = kit_ui::button(ui, kit, Kind::Secondary, Size::Small, action);
                    if button.clicked() && !checking {
                        acts.push(Act::PickFolder(row.folder));
                    }
                    let words = ui.with_layout(Layout::top_down(egui::Align::Min), |ui| {
                        ui.add(egui::Label::new(kit.text(row.folder.label(), TypeRole::BodyStrong, c.overlay_ink)).truncate());
                        ui.add_space(kit.space(SpaceRole::Hair));
                        match row.path.as_deref().filter(|_| found) {
                            Some(path) => {
                                let name = named(path);
                                ui.add(egui::Label::new(kit.text(name.as_str(), TypeRole::Label, c.quiet_ink)).truncate()).on_hover_text(path.display().to_string());
                            }
                            None => {
                                ui.add(egui::Label::new(kit.text(row.missing, TypeRole::Label, c.quiet_ink)).wrap());
                            }
                        }
                    });
                    measured = words.response.rect.height().max(button.rect.height()).max(glyph);
                });
            });
            ui.add_space(pad);
            if measured > 0.0 && (measured - tall).abs() > 0.5 {
                ctx.data_mut(|data| data.insert_temp(key, measured));
                ctx.request_repaint();
            }
        }
    });
    if let Some(notice) = app.notices().about(&app_state::notice::About::Fact(app_state::app::FOLDER_REFUSED.into())) {
        ui.add_space(gap);
        ui.add(egui::Label::new(kit.text(notice.text.as_str(), TypeRole::Label, c.error_ink)).wrap());
    }
}

fn actions(ui: &mut Ui, kit: &Kit, id: egui::Id, acts: &mut Vec<Act>) {
    let ctx = ui.ctx().clone();
    let key = id.with("actions width");
    let row = ctx.data(|data| data.get_temp::<f32>(key)).unwrap_or(0.0);
    let gap = kit.space(SpaceRole::Lg);
    let shown = ui.horizontal(|ui| {
        ui.add_space(f32::midpoint((ui.available_width() - row).max(0.0), 0.0));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            #[cfg(windows)]
            {
                if kit_ui::button_with_icon(ui, kit, Kind::Primary, Size::Regular, Icon::Recorder, crate::chrome::RECORD_CAMPAIGN).clicked() {
                    acts.push(Act::OpenRecorder);
                }
                if kit_ui::button_with_icon(ui, kit, Kind::Secondary, Size::Regular, Icon::FolderOpen, OPEN_REPLAY).clicked() {
                    acts.push(Act::PickRecording { replace_failed: None });
                }
            }
            #[cfg(not(windows))]
            {
                if kit_ui::button_with_icon(ui, kit, Kind::Primary, Size::Regular, Icon::FolderOpen, OPEN_REPLAY).clicked() {
                    acts.push(Act::PickRecording { replace_failed: None });
                }
            }
        })
        .response
        .rect
        .width()
    });
    if (shown.inner - row).abs() > 0.5 {
        ctx.data_mut(|data| data.insert_temp(key, shown.inner));
        ctx.request_repaint();
    }
}
