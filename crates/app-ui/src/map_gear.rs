use app_state::app::{App, AppEvent, Location, MapPage, Section};
use app_state::map_settings::{MapChange, Switch};

use crate::chrome::Act;
use crate::components::{self as kit_ui, AnchorRect, Availability, Kit, MenuItem, PopoverAlign, PopoverConfig};
use crate::map_rows::{Global, set};
use crate::menu::build::Height;

pub const MAP_SETTINGS: &str = "Map Settings";
pub const FOG_OF_WAR: &str = "Fog Of War";
pub const ALL_MAP_SETTINGS: &str = "All Map Settings…";

pub(crate) const SWITCHES: &[(Switch, &str)] = &[
    (Switch::DayNight, "Day/Night Cycle"),
    (Switch::Weather, "Weather Effects"),
    (Switch::CountryNames, "Country Names"),
    (Switch::CityNames, "City Names"),
    (Switch::BattlePlans, "Battle Plans"),
    (Switch::NatoCounters, "NATO Counters"),
];

pub use app_base::ui_types::MapGearInputs as Inputs;

pub fn popover_id() -> egui::Id {
    egui::Id::new("map settings popover")
}

fn fog_id() -> egui::Id {
    egui::Id::new("map settings fog")
}

fn scale_id() -> egui::Id {
    egui::Id::new("map settings scale")
}

fn match_scale_id() -> egui::Id {
    egui::Id::new("map settings match scale")
}

fn switch_id(switch: Switch) -> egui::Id {
    egui::Id::new(("map settings switch", switch))
}

fn all_id() -> egui::Id {
    egui::Id::new("map settings all")
}

pub fn row_ids() -> Vec<egui::Id> {
    std::iter::once(fog_id())
        .chain(SWITCHES.iter().map(|(switch, _)| switch_id(*switch)))
        .chain([scale_id(), match_scale_id(), all_id()])
        .collect()
}

pub fn popover(ctx: &egui::Context, kit: &Kit, app: &App, inputs: &Inputs<'_>, id: egui::Id, anchor: AnchorRect, align: PopoverAlign, acts: &mut Vec<Act>) {
    let kit = kit.compact();
    let c = &kit.c;
    let config = PopoverConfig::new(id, anchor, MAP_SETTINGS).align(align).min_width(c.widget_settings_width).padding(egui::Vec2::splat(c.widget_menu_pad)).opener(kit_ui::popover_opener(ctx, id));
    let global = Global::of(app, inputs);
    let mut all = false;
    let out = crate::menu::popover(ctx, &kit, config, |m| {
        m.boxed(crate::menu::build::column(0.0), |m| {
            let fog = app.settings().value().map.fog;
            let first = m.setting_row(FOG_OF_WAR, Height::Row, |m| m.switch(fog_id(), fog, FOG_OF_WAR, Availability::Open));
            m.scope.autofocus(&first.response);
            if let Some(fog) = first.to {
                acts.push(set(MapChange::Fog(fog)));
            }
            for (switch, label) in SWITCHES {
                crate::map_rows::switch_row_as(m, &global, *switch, label, switch_id(*switch), acts);
            }
            let settings = app.settings().value();
            match settings.map.map_scale {
                Some(scale) => {
                    m.setting_row(crate::settings_map::MAP_SCALE, Height::Row, |m| {
                        if let Some(picked) = crate::settings_page::slider(m, scale_id(), crate::settings_map::MAP_SCALE, scale, app_state::settings::MAP_SCALE) {
                            acts.push(crate::chrome::changed_settings(app, |s| s.map.map_scale = Some(picked)));
                        }
                    });
                }
                None => {
                    m.setting_row(crate::settings_map::MAP_SCALE, Height::Row, |m| {
                        let game = app_state::settings::map_percent(inputs.game.map_scale);
                        let mut shown = f64::from(game);
                        let reason = format!("{}: {}", crate::map_rows::FOLLOWING_GAME, widget_core::format::percent_text(game));
                        m.range(scale_id(), &mut shown, &crate::settings_page::percent_steps(&app_state::settings::MAP_SCALE), crate::settings_map::MAP_SCALE, Availability::Held(&reason));
                    });
                }
            }
            let matched = m.setting_row(crate::settings_page::MATCH_GAME_SCALE, Height::Row, |m| {
                m.switch(match_scale_id(), settings.map.map_scale.is_none(), crate::settings_page::MATCH_GAME_SCALE, Availability::Open)
            });
            if let Some(follow) = matched.to {
                let fallback = app_state::settings::map_percent(inputs.game.map_scale);
                acts.push(crate::chrome::changed_settings(app, |s| s.map.map_scale = (!follow).then_some(fallback)));
            }
        });
        m.rule();
        if m.item_as(all_id(), &MenuItem::new(ALL_MAP_SETTINGS).reserve_icon_slot(false)).clicked() {
            all = true;
            m.scope.close();
        }
        kit_ui::menu_keys(&m.ctx(), &row_ids());
    });
    if all {
        acts.push(Act::app(AppEvent::Go(Location::Settings(Section::Map(MapPage::Graphics)))));
    }
    if out.closed {
        kit_ui::popover_close(ctx, id, !all);
    }
}

