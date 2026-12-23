use super::Viewer;
use crate::document::Document;
use crate::embed::{Counters, Layer, Province, Report, Shown, plain};
use viewer_layers_political::mode_fills::ModeFills;
use viewer_layers_political::political::Political;

fn or_none<T: ToString>(at: Option<T>) -> String {
    at.map_or_else(|| "none".to_owned(), |at| at.to_string())
}

fn painted_by_mode(regions: &map_display_data::landscape::Regions, province: u32) -> String {
    let at = province as usize;
    let key = regions.country_of.get(at).copied().unwrap_or(0);
    let state = regions.state_of.get(at).copied().unwrap_or(0);
    let colour = regions.country_colors.get(&key).map_or_else(|| "no colour".to_owned(), |[red, green, blue]| format!("colour #{red:02x}{green:02x}{blue:02x}"));
    format!("country key {key}, {colour}, state {state}")
}

fn province_in(map: &viewer_playback::map_open::MapSide, id: u32, filled: bool) -> Province {
    let recorded = viewer_layer_core::layers::drawn_layer::<Political>(map, "political").and_then(|political| political.recorded(id));
    let painted = filled.then(|| match viewer_layer_core::layers::drawn_layer::<ModeFills>(map, "mode_fills") {
        None => "the mode_fills layer is not drawn".to_owned(),
        Some(fills) => match fills.product() {
            None => "the mode's fill has no product".to_owned(),
            Some(built) => match &built.product {
                Ok(fill) => painted_by_mode(&fill.regions, id),
                Err(why) => format!("the mode's fill is refused: {why}"),
            },
        },
    });
    Province { id, owner: recorded.map(|[owner, _]| owner).filter(|&owner| owner != 0), controller: recorded.map(|[_, controller]| controller).filter(|&controller| controller != 0), painted }
}

fn unit_hit(hit: &viewer_native_gui::counter_hovers::unit_hits::Hit) -> String {
    use viewer_native_gui::counter_hovers::unit_hits::Kind;
    let kind = match hit.kind {
        Kind::Division => "division",
        Kind::RailwayGun => "railway gun",
        Kind::TaskForce => "task force",
    };
    let members: Vec<String> = hit.members.iter().map(u64::to_string).collect();
    format!("{kind} {}{}", members.join(", "), if hit.ours { ", ours" } else { "" })
}

impl Viewer {
    pub(crate) fn mode_shown(&self) -> Option<String> {
        self.live_map().and_then(|side| side.mode_on_screen()).map(|shown| shown.token())
    }

    pub(crate) fn land_battles(&self) -> Option<viewer_playback::side::LandBattles> {
        self.live_map().and_then(|side| side.products().land_battles)
    }

    pub(crate) fn map_report(&self) -> Option<Report> {
        let document = self.document.as_ref()?;
        let side = self.live_map();
        let mode = self.map_mode.token();
        let mut button = super::picker::mode_button(document, &self.map_mode);
        button.hint = self.picker.hints.iter().find(|(token, _)| *token == mode).map(|(_, hint)| hint.clone());
        let filled = mode != "default";
        let width = document.map.width as f32;
        let shown = self.shown();
        let picture = shown.filter(|&(_, _, stale)| !stale);
        let under = self.camera.and_then(|camera| viewer_gpu::province_map::province_at(&document.map, camera.center[0].rem_euclid(width), camera.center[1]));
        let published = side.map(|side| {
            side.try_with_side(|map| {
                let live = picture.is_some_and(|(branch, hour, _)| {
                    map.branch() == Some(branch) && map.applied() == Some(hour) && !map.composing() && map.on_screen().and_then(|on| on.drawn) == Some(hour) && map.mode_on_screen() == Some(&self.map_mode)
                });
                live.then(|| {
                    let lines = viewer_playback::side::lines_of(map);
                    (under.map(|id| province_in(map, id, filled)), [lines.limitations, lines.political.into_iter().chain(lines.reports).collect()])
                })
            })
        });
        let (province, lines, withheld) = match published {
            None => (None, None, None),
            Some(Some(Some((province, lines)))) => (province, Some(lines), None),
            Some(Some(None)) => (None, None, Some("the layers' live branch, hour or mode is not the picture on screen, so their facts are withheld".to_owned())),
            Some(None) => (None, None, Some("the map's side holds its layers, so their facts are withheld until it is free".to_owned())),
        };
        let layers = side.map_or_else(Vec::new, |side| {
            let installed: Vec<(&str, Option<i32>)> = side.installed().map(|(name, hour, _)| (name, hour)).collect();
            let refusals: Vec<(&str, String)> = side.try_with_side(|map| map.refusals().map(|(name, why)| (name, why.to_owned())).collect()).unwrap_or_default();
            side.names()
                .iter()
                .map(|name| Layer {
                    name: (*name).to_owned(),
                    ready: side.draws(name),
                    hour: installed.iter().find(|(held, _)| held == name).and_then(|(_, hour)| *hour),
                    refused: refusals.iter().find(|(held, _)| held == name).map(|(_, why)| plain(why)),
                })
                .collect()
        });
        let report = &self.counter_report;
        let mut units: Vec<String> = Vec::new();
        for unit in report.unit_hits.iter().map(unit_hit) {
            if !units.contains(&unit) {
                units.push(unit);
            }
        }
        let mut waiting = self.waiting_on(document);
        waiting.extend(withheld.clone());
        Some(Report {
            shown: shown.map(|(branch, hour, stale)| Shown { branch, hour, stale }),
            loaded: self.report_ready() && withheld.is_none(),
            waiting,
            side: side.map_or_else(Vec::new, viewer_playback::side::SideThread::waits),
            mode_shown: self.mode_shown(),
            mode,
            mode_line: plain(&super::picker::mode_line(&button)),
            layers_hour: side.and_then(|side| side.on_screen()).and_then(|on| on.drawn),
            layers,
            orders_drawn: picture.is_some_and(|(_, hour, _)| self.layered_orders(hour).is_some_and(|orders| orders.plan.is_some())),
            province,
            counters: Counters { hour: self.overlay_hour(), land: report.land_counters, naval: report.naval_counters, land_combats: report.land_combats, naval_combats: report.naval_combats, question_marked: report.no_intel_counters, unplaced: report.unanchored, units },
            warnings: self.warnings_with(document, lines).into_iter().map(|line| plain(&line)).collect(),
        })
    }

    pub(crate) fn report_ready(&self) -> bool {
        !self.map_loading() && self.playhead.is_some_and(|head| self.picture_whole(head, self.playing)) && self.shown().is_some_and(|(_, _, stale)| !stale)
    }

    fn waiting_on(&self, document: &Document) -> Vec<String> {
        if self.report_ready() {
            return Vec::new();
        }
        let mut waiting = Vec::new();
        if document.icons.lazy.busy() {
            waiting.push("the map's art is still decoding".to_owned());
        }
        waiting.extend(self.scene.iter().flat_map(|scene| scene.pending_parts()).map(|part| format!("the scene part {} is still building", part.name())));
        let Some(head) = self.playhead else {
            waiting.push("the playhead has no hour yet".to_owned());
            return waiting;
        };
        let Some(side) = self.live_map() else {
            waiting.push(self.playhead_refused.as_ref().map_or_else(|| "the layers are not open yet".to_owned(), |why| format!("the layers are refused: {why}")));
            return waiting;
        };
        let at = head.hour;
        if !(self.dashboard_map || self.tile_map || !self.playing || side.answers_picture()) {
            waiting.push("the layers do not yet answer the picture asked of them".to_owned());
        }
        if side.mode_on_screen() != Some(&self.map_mode) {
            waiting.push(format!("the layers show the mode {}, not {}", side.mode_on_screen().map_or_else(|| "none".to_owned(), |shown| shown.token()), self.map_mode.token()));
        }
        if self.buildings_coming(side) {
            waiting.push("the models of the buildings are still being read".to_owned());
        }
        if side.has_lagging_buildings() && !side.buildings_view_matches(&self.layer_view()) {
            waiting.push("the buildings layer was made for another view".to_owned());
        }
        if !self.playing && !self.scripts_picture_matches(side, at) {
            let mut why = Vec::new();
            if side.scripts_refused() {
                why.push("it is refused".to_owned());
            }
            if !side.scripts_view_matches(&self.layer_view()) {
                why.push("its picture is of another view or seek".to_owned());
            }
            if !side.scripts_exact_at(at) {
                why.push("its products are not made at the hour".to_owned());
            }
            if !side.on_screen().is_some_and(|on| !on.composing && on.drawn == Some(at)) {
                why.push("the layers are not drawn at the hour".to_owned());
            }
            if !side.scripts_overlay_matches(self.overlay_tables.as_deref()) {
                why.push("its raids are not those of the counter overlay laid".to_owned());
            }
            waiting.push(format!("the scripts layer is not at hour {at}: {}", why.join("; ")));
        }
        match side.on_screen() {
            None => waiting.push("the layers have shown no hour yet".to_owned()),
            Some(on) => {
                if on.loading() {
                    waiting.push(format!("the layers are late{}", on.furthest.map(|part| format!(" on {part}")).unwrap_or_default()));
                }
                if on.composing {
                    waiting.push("the layers are still composing".to_owned());
                }
                if on.drawn != Some(at) {
                    waiting.push(format!("the layers show hour {}, not {at}", or_none(on.drawn)));
                }
            }
        }
        if side.products().overlay_coming() {
            if self.prepared_overlay.is_none() {
                let products = side.products();
                let mut why = vec![format!("the side's overlay stands at hour {}", or_none(products.overlay_hour))];
                if !products.overlay_missed.is_empty() {
                    why.push(format!("it misses the tables {}", products.overlay_missed.iter().map(|table| format!("{table:?}")).collect::<Vec<_>>().join(", ")));
                }
                if let Err(vision) = &products.vision.0 {
                    why.push(format!("its vision: {vision}"));
                }
                why.extend(products.overlay_loading.iter().cloned());
                waiting.push(format!("no counter overlay has been laid: {}", why.join("; ")));
            }
            if !self.overlay_view.as_ref().is_some_and(|view| view.matches_mode(&self.map_mode)) {
                waiting.push("the counter overlay was laid for another mode".to_owned());
            }
            if !(self.dashboard_map || self.tile_map || self.playing) && self.overlay_generation != side.products().overlay_generation {
                waiting.push(format!("the counter overlay is generation {}, the layers' newest is {}", or_none(self.overlay_generation), or_none(side.products().overlay_generation)));
            }
            if self.overlay_hour() != Some(at) {
                waiting.push(format!("the counter overlay holds hour {}, not {at}", or_none(self.overlay_hour())));
            }
        }
        if let Some((_, hour, true)) = self.shown() {
            waiting.push(format!("the picture on screen is of hour {hour}, not the playhead's"));
        }
        if waiting.is_empty() {
            waiting.push(if self.shown_whole { "the layers are late".to_owned() } else { "the first whole picture has not been taken".to_owned() });
        }
        waiting
    }
}
