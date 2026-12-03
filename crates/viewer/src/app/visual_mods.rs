use job_priority::SpawnCarried as _;
use super::{HeldClock, HeldView, Viewer};
use eframe::egui;

pub(crate) struct VisualStale {
    campaign: Option<String>,
    checked: usize,
    failures: Vec<String>,
}

impl Viewer {
    pub(super) fn follow_campaign_preferences(
        &mut self,
        map: &super::playback_cost::harness_map::HarnessMap,
        ctx: &egui::Context,
    ) {
        if let Some(source) = self.source.clone() {
            let replay = source.replay();
            let preferences =
                self.follow_map_settings(&map.settings(), dashboard_core::map_settings::campaign_key(&replay));
            let selection = (
                dashboard_core::map_settings::campaign_key(&replay),
                preferences.visual_mods.clone(),
                preferences.graphics.samples,
                preferences.graphics.texture_quality,
            );
            if self.loading.is_none() && self.map_preferences_seen.as_ref() != Some(&selection) {
                self.map_preferences_seen = Some(selection);
                if self.document.as_ref().is_none_or(|document| {
                    document.visual_mods != preferences.visual_mods
                        || document.texture_quality != preferences.graphics.texture_quality
                }) || self
                    .scene
                    .as_ref()
                    .is_some_and(|scene| scene.samples() != preferences.graphics.samples)
                {
                    self.reload_campaign_map(source, ctx);
                }
            }
        }
    }

    pub(super) fn follow_visual_checks(&mut self, ctx: &egui::Context) {
        if let Some(stale) = self
            .visual_check
            .as_ref()
            .and_then(|check| check.try_recv().ok())
        {
            self.visual_check = None;
            let changed = usize::from(stale.campaign.is_some());
            let mut note = format!(
                "Visual mods checked: {changed} of {} open map(s) changed since they loaded",
                stale.checked
            );
            if stale.campaign.is_some() {
                note.push_str("; the Campaign map reloads");
            }
            self.visual_stale_campaign = stale.campaign.or(self.visual_stale_campaign.take());
            if !stale.failures.is_empty() {
                note.push_str(&format!("; not read: {}", stale.failures.join("; ")));
            }
            self.visual_check_note = Some(format!("{note}."));
        }
        if self
            .visual_check_after_load
            .due(self.loading_any_map(), self.visual_check.is_some())
        {
            self.check_visual_mods(false, ctx);
        }
        if let Some(report) = self.take_visual_report() {
            crate::visual_fallback::lock(&self.visual_fallbacks).reduce(vec![report]);
        }
        if self.loading.is_none()
            && let Some(source) = self.source.clone()
            && self
                .document
                .as_ref()
                .and_then(|document| document.content.fallback.as_ref())
                .is_some_and(|built| {
                    !crate::visual_fallback::lock(&self.visual_fallbacks).current(built)
                })
        {
            self.reload_campaign_map(source, ctx);
        }
        if self.loading.is_none()
            && let Some(revision) = self.visual_stale_campaign.take()
            && self
                .document
                .as_ref()
                .is_some_and(|document| document.visual_revision == revision)
            && let Some(source) = self.source.clone()
        {
            self.stale_visual_revision = Some(revision);
            self.reload_campaign_map(source, ctx);
        }
    }

    pub(super) fn reload_campaign_map(
        &mut self,
        source: std::sync::Arc<dashboard_base::Source>,
        ctx: &egui::Context,
    ) {
        if let Some((branch, hour)) = self.document.as_ref().map(|document| self.hour_on_screen(document)) {
            self.options.branch = Some(branch);
            self.options.hour = Some(hour);
        }
        let path = source.path().canonicalize().unwrap_or_else(|_| source.path().to_path_buf());
        let revision = source.key().revision.clone();
        if self.options.replay.as_ref() == Some(&path) && self.revision.as_ref() == Some(&revision) {
            self.held_view = Some(HeldView {
                path,
                revision: revision.clone(),
                clock: HeldClock {
                    playhead: self.playhead,
                    playing: self.playing,
                    anchor: self.clock_anchor,
                    at: self.last_step,
                },
            });
        }
        self.playing = false;
        self.open(source.path().to_path_buf(), ctx, Some(revision));
        self.source = Some(source);
    }

    pub(super) fn check_visual_mods(&mut self, reload_settings: bool, ctx: &egui::Context) {
        let Some(map) = self.harness_map() else {
            return;
        };
        let loading = self.loading_any_map();
        self.visual_check_after_load.asked(loading);
        let options = self.config.resolve_options().ok();
        let recorded_mods = |replay: &replay::campaign::Replay| {
            replay
                .identity
                .mods
                .iter()
                .map(|recorded| content_reader_layers::content::visual::RecordedMod {
                    id: recorded.id.clone(),
                    name: recorded.display_name.clone(),
                })
                .collect::<Vec<_>>()
        };
        let campaign = self.document.as_ref().and_then(|document| {
            let selected = document
                .visual_mods
                .clone()
                .filter(|mods| !mods.is_empty())?;
            Some((
                selected,
                recorded_mods(&document.playback.replay_handle()),
                document.visual_revision.clone(),
            ))
        });
        let (sender, receiver) = std::sync::mpsc::channel();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("visual mod check".into())
            .spawn_carried(move || {
                let _stage = viewer_runtime::load_record::stage("visual_check");
                if reload_settings {
                    map.settings().reload();
                }
                let cancel = std::sync::atomic::AtomicBool::new(false);
                let mut failures = Vec::new();
                let checked = usize::from(campaign.is_some());
                let campaign = campaign
                    .filter(|(selected, recorded, revision)| {
                        let Some(options) = &options else {
                            failures.push("the content folders are not set".to_owned());
                            return false;
                        };
                        let stage = viewer_runtime::load_record::stage("visual_check.revision");
                        let now = content_reader_layers::content::visual::revision(
                            options, selected, recorded, &cancel,
                        );
                        drop(stage);
                        match now {
                            Ok(now) => now != *revision,
                            Err(error) => {
                                failures.push(error.to_string());
                                false
                            }
                        }
                    })
                    .map(|(_, _, revision)| revision);
                let _ = sender.send(VisualStale { campaign, checked, failures });
                repaint.request_repaint();
            });
        match spawned {
            Ok(_) => self.visual_check = Some(receiver),
            Err(error) => self.error = Some(format!("Visual mods: {error}")),
        }
    }

    fn loading_any_map(&self) -> bool {
        self.loading.is_some() || self.building_scene()
    }
}

#[derive(Debug, Default)]
pub(crate) struct DeferredCheck(bool);

impl DeferredCheck {
    pub(crate) fn asked(&mut self, loading: bool) {
        self.0 |= loading;
    }

    pub(crate) fn due(&mut self, loading: bool, checking: bool) -> bool {
        let due = self.0 && !loading && !checking;
        if due {
            self.0 = false;
        }
        due
    }
}

#[cfg(test)]
mod deferred_check_tests {
    use super::DeferredCheck;

    #[test]
    fn a_refresh_during_a_load_checks_the_installed_map_again() {
        let mut deferred = DeferredCheck::default();
        deferred.asked(true);
        assert!(!deferred.due(true, false));
        assert!(!deferred.due(false, true));
        assert!(deferred.due(false, false));
        assert!(!deferred.due(false, false));
        deferred.asked(false);
        assert!(!deferred.due(false, false));
    }
}
