use super::{MapHit, Viewer, held_clicks, raid_details};
use crate::document::Document;
use eframe::egui;
use std::sync::Arc;
use viewer_gpu::{camera::Camera, province_pick::pick};
use viewer_runtime::unit_handle::Unit;

pub(super) enum Act {
    Picker(viewer_combat::picker::Control, bool),
    Keyed(String),
    Combat(usize),
    Dismiss,
    Confirmation(viewer_combat::confirmation::Control),
    AirOrder([f32; 2], Option<super::air_orders::Under>),
    Counter(Unit),
    Map([f32; 2]),
    Box([f32; 2], [f32; 2]),
}

pub(super) struct ClickFrame<'a> {
    pub(super) ctx: &'a egui::Context,
    pub(super) ours: Option<u32>,
    pub(super) camera: &'a Camera,
    pub(super) pixels: [u32; 2],
    pub(super) ui_scale: f32,
    pub(super) window: Option<&'a viewer_combat::Drawn>,
    pub(super) modifiers: egui::Modifiers,
    pub(super) change_modifiers: &'a [egui::Modifiers],
}

impl ClickFrame<'_> {
    fn province(&self, document: &Document, point: [f32; 2]) -> Result<Option<u32>, String> {
        pick(self.camera, point.map(|value| value * self.ui_scale), self.pixels, &document.map, document.assets.heightmap_texels())
    }

    fn modifiers(&self, order: usize) -> egui::Modifiers {
        self.change_modifiers.get(order).copied().unwrap_or(self.modifiers)
    }
}

impl Viewer {
    pub(super) fn answer_clicks(&mut self, document: &Document, clicks: Vec<(usize, Act)>, at: &ClickFrame<'_>) -> Result<(), String> {
        let mut closed = false;
        for (order, click) in clicks {
            use viewer_combat::picker::Control;
            let modifiers = at.modifiers(order);
            match click {
                Act::Dismiss => {
                    if self.picker.open != viewer_combat::picker::Open::None {
                        self.picker.open = viewer_combat::picker::Open::None;
                        closed = true;
                    }
                }
                Act::Counter(unit) => {
                    let hit = self
                        .counter_report
                        .unit_hits
                        .iter()
                        .position(|hit| hit.units().next() == Some(unit));
                    if hit.is_some() {
                        let before = Arc::clone(self.unit_selection.units());
                        self.click_units(hit, modifiers.shift, at.ctx);
                        self.selection_added(document, &before, at.ours, order);
                    }
                }
                Act::Box(from, to) => self.select_box(document, from, to, at.ours, modifiers, at.ctx, order),
                Act::Map(point) => self.click_map(document, point, order, modifiers, at)?,
                Act::Picker(Control::Entry(_) | Control::SlotEntry(_) | Control::Default, _)
                    if closed => {}
                Act::Picker(control, secondary) => {
                    self.picker_click(document, &control, secondary);
                }
                Act::Keyed(key) => {
                    if let Some(window) = at.window {
                        self.combat.press(window, &key);
                    }
                }
                Act::Combat(index) => {
                    if let Some(window) = at.window {
                        let (path, rect, _) = &window.clicks[index];
                        self.combat.set_modifiers(modifiers.shift, modifiers.ctrl);
                        self.combat.click(window, path, *rect);
                    }
                }
                Act::Confirmation(control) => self.confirmation_click(control),
                Act::AirOrder(point, under) => {
                    let shift = modifiers.shift;
                    self.air_order(document, point, under, order, shift, |point| at.province(document, point).ok().flatten(), at.ctx);
                }
            }
        }
        Ok(())
    }

    fn click_map(&mut self, document: &Document, point: [f32; 2], order: usize, modifiers: egui::Modifiers, at: &ClickFrame<'_>) -> Result<(), String> {
        self.map_click_at = Some(point);
        if self.map_hit(point).is_none() {
            match self.model_at(document, point, true) {
                Ok(Some(picked)) => {
                    self.click_model(document, picked, at.ours, modifiers.shift, at.ctx, order);
                    return Ok(());
                }
                Err(why) => {
                    self.selection_input.refuse(why);
                    return Ok(());
                }
                Ok(None) => {}
            }
        }
        if modifiers.ctrl
            && self.map_hit(point).is_none()
            && let Some(province) = at.province(document, point)?
            && self.ctrl_click(document, at.ours, province, modifiers.shift, at.ctx)
        {
            at.ctx.request_repaint();
            return Ok(());
        }
        let ground_blocked = modifiers.shift
            && !(self.unit_selection.units().is_empty() && self.fleet_selection.fleets().is_empty() && self.air_selection.wings().is_empty());
        if matches!(self.shown_mode(), viewer_map_modes::map_mode::MapMode::Stock(viewer_map_modes::map_mode::Stock::Diplomacy))
            && !ground_blocked
            && self.map_hit(point).is_none()
            && let Some(province) = at.province(document, point)?
            && let Some(country) = self.counter_report.perspective.province_controller(province)
            && self.diplomatic_selected != Some(country)
        {
            self.diplomatic_selected = Some(country);
            at.ctx.request_repaint();
        }
        match self.map_hit(point) {
            Some(MapHit::NavalMission(index))
                if self.counter_report.naval_mission_hits[index].mission != 0 =>
            {
                let Some(viewer) = self.viewing(at.ours, "the naval mission's members") else { return Ok(()) };
                let hit = &self.counter_report.naval_mission_hits[index];
                let click = held_clicks::Click::NavalMission { viewer, region: hit.region, mission: hit.mission, rect: hit.rect, layer: hit.layer, order };
                self.click(document, click, at.ctx);
            }
            Some(MapHit::Base(index))
                if self.counter_report.air_grid_hits.contains_key(&index) =>
            {
                if let Some(members) =
                    self.counter_report.air_grid_hits[&index].members.clone()
                {
                    let shift = modifiers.shift;
                    self.click(document, held_clicks::Click::AirGrid { members, shift }, at.ctx);
                }
            }
            Some(MapHit::Base(index))
                if self.counter_report.air_base_hits.contains_key(&index) =>
            {
                let (province, kind) = self.counter_report.air_base_hits[&index];
                let shift = modifiers.shift;
                let Some(viewer) = self.viewing(at.ours, "the air base's target") else { return Ok(()) };
                self.click(document, held_clicks::Click::AirBase { viewer, province, kind, shift }, at.ctx);
            }
            Some(MapHit::Base(index))
                if self.counter_report.naval_base_hits.contains_key(&index) =>
            {
                if modifiers.shift || modifiers.ctrl {
                    return Ok(());
                }
                let province = self.counter_report.naval_base_hits[&index];
                let Some(viewer) = self.viewing(at.ours, "the naval base's task forces") else { return Ok(()) };
                let base = &self.counter_report.base_hits[index];
                let click = held_clicks::Click::NavalBase { viewer, province, rect: base.rect, layer: base.layer };
                self.click(document, click, at.ctx);
            }
            Some(MapHit::AirMission(index)) => {
                use viewer_counter_kit::AirMissionClick;
                let hit = &self.counter_report.air_mission_hits[index];
                let mission = match hit.part.click() {
                    AirMissionClick::SelectMission(mission) => mission,
                    AirMissionClick::Nothing => return Ok(()),
                    AirMissionClick::OpenRegion => {
                        self.combat.open_at(viewer_engagements::combat_selection::Selection::AirRegion(hit.region), Some(point));
                        return Ok(());
                    }
                };
                let region = hit.region;
                let shift = modifiers.shift;
                let Some(viewer) = self.viewing(at.ours, "the air mission's members") else { return Ok(()) };
                self.click(document, held_clicks::Click::AirMission { viewer, region, mission, shift }, at.ctx);
            }
            Some(MapHit::Combat(index)) => self
                .combat
                .open_at(self.counter_report.combat_hits[index].selection, Some(point)),
            Some(MapHit::Raid) => {
                let Some(hit) = self.raid_hit(point).cloned() else {
                    return Ok(());
                };
                let viewer_raids::map::raids::tooltips::Key::Offer(targets) = &hit.key else {
                    return Ok(());
                };
                if !raid_details::opens(self.counter_view.raid_details.as_ref().map(|(province, _)| *province), hit.province) {
                    self.counter_view.raid_details = None;
                } else {
                    let Some(viewer) = self.viewing(at.ours, "the raid targets' details") else { return Ok(()) };
                    let click = held_clicks::Click::Raid { viewer, province: hit.province, targets: Arc::clone(targets) };
                    self.click(document, click, at.ctx);
                }
                at.ctx.request_repaint();
            }
            None if ground_blocked => {}
            None => {
                self.click_units(None, modifiers.shift, at.ctx);
                let Some(province) = at.province(document, point)?
                else {
                    return Ok(());
                };
                self.select_province(document, province, at.ctx);
            }
            _ => {}
        }
        Ok(())
    }
}
