use app_state::app::{AppEvent, PresetEvent};
use egui::Id;
use taffy::prelude::*;

use super::{Form, chip};
use crate::chrome::Act;
use crate::components::{Availability, Kind as ButtonKind, MenuItem, PopoverAlign, Size as ButtonSize};
use crate::icons::Icon;
use crate::menu::build::{self, Menu};

pub const PRESETS: &str = "Presets";
pub const PRESET_NAME: &str = "Preset Name";
pub const SAVE_PRESET: &str = "Save";
pub const DELETE_PRESET: &str = "Delete Preset";
pub const KEEPS: &str = "Keeps the size, quality, widgets and layout, not the dates.";

pub(super) fn button(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let id = Id::new("export presets");
    let presets = &f.app.settings().value().exports.presets;
    let send = |event: PresetEvent| Act::app(AppEvent::ExportPreset(event));
    chip(m, id, PRESETS, PRESETS, PopoverAlign::Start, |pm, close| {
        let c = pm.kit.c;
        for preset in presets {
            pm.boxed(Style { align_items: AlignItems::CENTER, ..build::row(c.menu_item_gap) }, |pm| {
                let chosen = pm.boxed(build::grow(build::column(0.0)), |pm| pm.item_as(id.with(("use", &preset.name)), &MenuItem::new(&preset.name).reserve_icon_slot(false)).clicked());
                if chosen {
                    acts.push(send(PresetEvent::Use(preset.name.clone())));
                    close();
                }
                if pm.icon_button(id.with(("delete", &preset.name)), Icon::Trash, &format!("{DELETE_PRESET} {}", preset.name), true, Availability::Open).clicked() {
                    acts.push(send(PresetEvent::Delete(preset.name.clone())));
                }
            });
        }
        if !presets.is_empty() {
            pm.separator();
        }
        let key = id.with("name");
        let ctx = pm.ctx();
        let held = key.with("text");
        let mut name = ctx.data(|data| data.get_temp::<String>(held)).unwrap_or_default();
        let entered = pm.boxed(Style { align_items: AlignItems::CENTER, padding: build::pad(0.0, pm.kit.menu.pad_y), ..build::row(c.button_gap) }, |pm| {
            let field = pm.field(key, &mut name, PRESET_NAME, PRESET_NAME, None);
            pm.scope.autofocus(&field);
            let enter = field.lost_focus() && ctx.input(|input| input.key_pressed(egui::Key::Enter));
            pm.button_as(id.with("save"), ButtonKind::Primary, ButtonSize::Small, None, SAVE_PRESET, !name.trim().is_empty()).clicked() || enter
        });
        ctx.data_mut(|data| data.insert_temp(held, name.clone()));
        pm.note(KEEPS);
        if entered && !name.trim().is_empty() {
            acts.push(send(PresetEvent::Save(name.trim().to_owned())));
            ctx.data_mut(|data| data.remove::<String>(held));
            close();
        }
    });
}
