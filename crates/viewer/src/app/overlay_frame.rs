use super::{Viewer, hover_rows};
use crate::document::Document;
use dashboard_core::protocol::CameraMode;
use eframe::egui;
use std::collections::BTreeMap;
use viewer_counter_kit::CounterReport;
use viewer_gpu::camera::Camera;
use viewer_native_gui::free_icons;

impl Viewer {
    pub(super) fn present_free_icons(&mut self, ctx: &egui::Context, document: &Document, camera: Camera, pixels: [u32; 2], ui_scale: f32, at: viewer_gpu::icon_tracks::Head) -> Option<free_icons::Looks> {
        let Some(sprites) = self.overlay.as_ref().filter(|_| camera.free().is_some()) else {
            self.free_presented = None;
            return None;
        };
        let presented = (camera, pixels, ui_scale.to_bits(), self.overlay_written, at);
        if self.free_presented == Some(presented) && self.looks.is_some() {
            viewer_runtime::redraws::note("free.placed_kept", 1);
            self.looks.take()
        } else {
            let _span = viewer_gpu::profiling::span("overlay_free_present");
            viewer_runtime::redraws::note("free.placed", 1);
            let ground = free_icons::Ground {
                field: document.assets.height_field(),
                sight: document.assets.terrain_sight(),
            };
            self.free_presented = Some(presented);
            let mut looks = free_icons::present(
                &camera,
                pixels,
                ui_scale,
                Some(&ground),
                sprites,
                at,
                &mut self.free_overlay,
            );
            if self.capture.as_ref().and_then(|capture| capture.pinned).is_none() && !self.saves_a_frame() && self.camera_mode != CameraMode::Map
                && let Some((textures, pages)) = self.scene.as_ref().and_then(|scene| {
                    scene.defer_free_sprite_art(&mut self.free_overlay, &mut looks)
                })
            {
                self.free_presented = None;
                let in_flight = self.free_icon_prefetch.as_ref().is_some_and(|done| {
                    done.try_recv() == Err(std::sync::mpsc::TryRecvError::Empty)
                });
                if !in_flight && !pages.is_empty() {
                    let (done, pending) = std::sync::mpsc::channel();
                    let wake = ctx.clone();
                    if self.worker_pool().is_ok_and(|pool| pool.try_submit(Box::new(move || {
                        if let Some(textures) = textures.upgrade() {
                            textures.warm_pages(&pages);
                        }
                        drop(done);
                        wake.request_repaint();
                    }), || {})) {
                        self.free_icon_prefetch = Some(pending);
                    }
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
            Some(looks)
        }
    }

    pub(super) fn captured_hovers(&mut self, ctx: &egui::Context, document: &Document, refused: &mut BTreeMap<String, usize>) {
        let inventory = |inputs: &hover_rows::Inputs, report: &CounterReport| {
            let key = inputs.key(hover_rows::What::Capture, [report.land_hovers.as_ptr() as usize ^ report.land_hovers.len(), report.task_force_hovers.as_ptr() as usize ^ report.task_force_port_hovers.as_ptr() as usize]);
            let task_forces: Vec<_> = report.task_force_hovers.iter().filter(|hover| hover.supported).cloned().collect();
            let ports: Vec<_> = report.task_force_port_hovers.iter().filter(|hover| hover.supported && hover.has_tooltip()).cloned().collect();
            let (inputs, land) = (inputs.clone(), report.land_hovers.clone());
            (key, move |_: &hover_rows::Caches| inputs.capture(land.clone(), task_forces.clone(), ports.clone()))
        };
        let made = match (self.rows_head(), self.shown_vision()) {
            (Some(views), Ok(vision)) => {
                let (key, job) = inventory(&self.hover_inputs(document, &vision, ctx), &self.counter_report);
                self.hover_rows.wait(hover_rows::Family::Capture, &views, key, job)
            }
            _ => None,
        };
        for (reason, &count) in made.iter().flat_map(|text| text.refused.iter()) {
            let current = refused.entry(reason.clone()).or_default();
            *current = (*current).max(count);
        }
    }

    pub(super) fn note_overlay_lookups(&mut self, tables: &crate::document::OverlayTables) {
        let (identity, (made, kept)) = (tables.identity(), tables.counters().lookups());
        let (before_made, before_kept) = match self.overlay_lookups {
            Some((held, made, kept)) if held == identity => (made, kept),
            _ => (0, 0),
        };
        viewer_runtime::redraws::note("lookups.made", made.saturating_sub(before_made));
        viewer_runtime::redraws::note("lookups.kept", kept.saturating_sub(before_kept));
        viewer_runtime::view_record::add("overlay", "lookups_made", made.saturating_sub(before_made));
        viewer_runtime::view_record::add("overlay", "lookups_kept", kept.saturating_sub(before_kept));
        self.overlay_lookups = Some((identity, made, kept));
    }
}
