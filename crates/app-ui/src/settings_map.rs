use app_state::app::{App, AppEvent, MapPage};
use app_state::map_settings::{Choice, MapChange, Switch};
use app_state::settings::Settings;
use scene_style::{SpaceRole, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Availability, Kind, Size};
use crate::icons::Icon;
use crate::map_rows::{self as gear, Global, Inputs, Item};
use crate::menu::build::FieldExtras;
use crate::menu::{Kind as Mark, Menu, build};
use crate::settings_page::{self as page, FPS, FRAME_LIMIT, Height, MATCH_GAME, MATCH_GAME_SCALE, MODS_FOR_ART, NO_LIMIT, SettingEntry, confirm_from, lined, section, settings_row, settings_row_in};

pub const DETAILS: &str = "Details";
pub const DISPLAY: &str = "Display";
pub const SCALE: &str = "Scale";
pub(crate) const QUALITY: &str = "Quality";
pub(crate) const MAP_VIEW: &str = "Map View";
pub const MUTE: &str = "Mute Map Audio";
const VOLUME: &str = "Volume";
pub(crate) const TECHNICAL_OVERLAY: &str = "Technical Overlay";
pub(crate) const VERTICAL_SYNC: &str = "Vertical Sync";
pub const MAP_SCALE: &str = "Map Interface Scale";
pub(crate) const MAP_SCALE_FOLLOWS: &str = "Follows the game’s own interface scale. Turn off Match The Game’s Map Scale to set it here.";
pub const PARTS: &str = "Parts";

pub(crate) fn on_count(on: usize, all: usize) -> String {
    format!("{on} Of {all} On")
}

pub(crate) fn parts_count(on: usize, all: usize) -> String {
    format!("{on} Of {all}")
}

pub fn held_reason(item: &str) -> String {
    format!("Shows Only While {item} Is On")
}

fn global(change: MapChange) -> Act {
    Act::app(AppEvent::MapChoice(change))
}

pub fn page(m: &mut Menu<'_>, app: &App, settings: &Settings, inputs: &Inputs<'_>, at: MapPage, compact: bool, acts: &mut Vec<Act>) {
    let scoped = Global::of(app, inputs);
    let mut out = Vec::new();
    match at {
        MapPage::Graphics => graphics(m, settings, inputs, &scoped, &mut out, acts),
        MapPage::Layers => layers(m, settings, &scoped, compact, acts),
        MapPage::Sound => sound(m, settings, &scoped, &mut out, acts),
        MapPage::VisualMods => visual_mods(m, inputs, &scoped, acts),
    }
    for next in out {
        page::change(acts, next);
    }
}

fn edited(settings: &Settings, edit: impl FnOnce(&mut Settings)) -> Settings {
    let mut next = settings.clone();
    edit(&mut next);
    next
}

fn graphics(m: &mut Menu<'_>, settings: &Settings, inputs: &Inputs<'_>, scoped: &Global, out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    let map = &settings.map;
    section(m, gear::GAME_SETTINGS, None, |_| {}, |m| {
        let following = !scoped.own.overrides();
        let mut revert = false;
        lined(m, "map.game", true, Height::Row, MATCH_GAME, |m| {
            let id = egui::Id::new("settings match game");
            let flip = m.switch(id, following, MATCH_GAME, Availability::held_if(following, gear::FOLLOWING_GAME));
            let asked = flip.to == Some(true) && !following;
            revert = confirm_from(m, id.with("confirm"), &flip.response, asked, gear::REVERT_TITLE, gear::REVERT);
        });
        if revert {
            acts.push(global(MapChange::Inherit));
        }
        if gear::failure_text(&scoped.write).is_some() {
            settings_row(m, "map.game_failed", false, Height::Row, |m| gear::unsaved_line(m, &scoped.write, acts));
        }
        if let Some(why) = &inputs.game.why {
            let unset = inputs.game.read.as_ref().is_some_and(|(_, game)| game.is_none());
            unread(m, why, unset, acts);
        }
    });
    section(m, DISPLAY, None, |_| {}, |m| {
        let width = m.kit.c.settings_select_width;
        lined(m, "map.anti_aliasing", true, Height::Row, &scoped.label(gear::ANTI_ALIASING, Choice::Samples), |m| {
            let options = gear::samples_options(scoped, dashboard_core::map_settings::sample_counts().as_deref());
            if let Some(samples) = m.select_marked(egui::Id::new("settings anti-aliasing"), gear::ANTI_ALIASING, &scoped.own.samples, &options, width, &build::Marks { rules: &[0], ..Default::default() }) {
                acts.push(global(MapChange::Samples(samples)));
            }
        });
        lined(m, "map.texture", false, Height::Row, &scoped.label(gear::TEXTURE_QUALITY, Choice::Texture), |m| {
            let options = gear::texture_options(scoped);
            if let Some(texture) = m.select_marked(egui::Id::new("settings texture"), gear::TEXTURE_QUALITY, &scoped.own.texture, &options, width, &build::Marks { rules: &[0], ..Default::default() }) {
                acts.push(global(MapChange::Texture(texture)));
            }
        });
        lined(m, "map.vsync", false, Height::Row, VERTICAL_SYNC, |m| {
            if let Some(vsync) = page::switch(m, "vsync", map.vsync, VERTICAL_SYNC) {
                out.push(edited(settings, |s| s.map.vsync = vsync));
            }
        });
        frame_limit_row(m, settings, out);
        lined(m, "map.diagnostics", false, Height::Row, TECHNICAL_OVERLAY, |m| {
            if let Some(on) = page::switch(m, "map.diagnostics", map.diagnostics, TECHNICAL_OVERLAY) {
                out.push(edited(settings, |s| s.map.diagnostics = on));
            }
        });
    });
    section(m, SCALE, None, |_| {}, |m| {
        match map.map_scale {
            Some(scale) => lined(m, "map.map_scale", true, Height::Row, MAP_SCALE, |m| {
                if let Some(picked) = page::slider(m, egui::Id::new(("settings scale", "map.map_scale")), MAP_SCALE, scale, app_state::settings::MAP_SCALE) {
                    out.push(edited(settings, |s| s.map.map_scale = Some(picked)));
                }
            }),
            None => settings_row(m, "map.map_scale", true, Height::Row, |m| {
                m.labelled_noted(MAP_SCALE, MAP_SCALE_FOLLOWS, |m| {
                    let game = app_state::settings::map_percent(inputs.game.map_scale);
                    let mut shown = f64::from(game);
                    let reason = format!("{}: {}", gear::FOLLOWING_GAME, widget_core::format::percent_text(game));
                    m.range(egui::Id::new(("settings scale", "map.map_scale")), &mut shown, &page::percent_steps(&app_state::settings::MAP_SCALE), MAP_SCALE, Availability::Held(&reason));
                });
            }),
        }
        lined(m, "map.match_scale", false, Height::Row, MATCH_GAME_SCALE, |m| {
            if let Some(matched) = page::switch(m, "match map scale", map.map_scale.is_none(), MATCH_GAME_SCALE) {
                out.push(edited(settings, |s| s.map.map_scale = (!matched).then(|| app_state::settings::map_percent(inputs.game.map_scale))));
            }
        });
    });
    let (on, all) = counted(scoped, gear::QUALITY.iter().map(|(switch, _)| *switch));
    section(m, QUALITY, Some(&on_count(on, all)), |_| {}, |m| {
        let columns = (m.kit.c.settings_quality_columns_count as usize).max(1);
        for (index, pair) in gear::QUALITY.chunks(columns).enumerate() {
            if index > 0 {
                page::hairline(m, true);
            }
            m.boxed(Style { align_items: AlignItems::STRETCH, ..build::row(0.0) }, |m| {
                for (at, (switch, label)) in pair.iter().enumerate() {
                    if at > 0 {
                        page::hairline(m, false);
                    }
                    m.boxed(build::grow(build::column(0.0)), |m| {
                        settings_row(m, label, true, Height::Tight, |m| {
                            m.labelled(&scoped.label(label, Choice::Switch(*switch)), |m| {
                                gear::switch_control(m, scoped, *switch, label, None, acts);
                            });
                        });
                    });
                }
                for _ in pair.len()..columns {
                    page::hairline(m, false);
                    m.add(build::grow(Style::default()), Mark::Box);
                }
            });
        }
    });
}

fn unread(m: &mut Menu<'_>, why: &str, unset: bool, acts: &mut Vec<Act>) {
    page::hairline(m, true);
    let shown = chrome_controls::status::failure(gear::GAME_SETTINGS_UNREADABLE, "", why);
    let shown = if unset { shown.action(app_base::map::OPEN_FOLDER_SETTINGS) } else { shown };
    let press = m.status(egui::Id::new("settings game unread"), &shown);
    acts.extend(kit_ui::status_act(press, &shown, || unset.then(|| Act::app(AppEvent::Go(app_state::app::Location::Settings(app_state::app::Section::Folders))))));
}

fn frame_limit_row(m: &mut Menu<'_>, settings: &Settings, out: &mut Vec<Settings>) {
    let saved = settings.map.frame_limit.map(|limit| limit.to_string()).unwrap_or_default();
    let id = egui::Id::new("map frame limit");
    lined(m, "map.frame_limit", false, Height::Row, FRAME_LIMIT, |m| {
        let c = m.kit.c;
        let ctx = m.ctx();
        let focused = ctx.memory(|memory| memory.has_focus(id));
        let mut draft = if focused { ctx.data(|data| data.get_temp::<String>(id)).unwrap_or_else(|| saved.clone()) } else { saved.clone() };
        let response = m.boxed(Style { size: taffy::Size { width: length(c.settings_frame_limit_width), height: auto() }, ..build::row(0.0) }, |m| m.field_with(id, &mut draft, FRAME_LIMIT, NO_LIMIT, FieldExtras { unit: Some(FPS), ..FieldExtras::default() }));
        if focused {
            ctx.data_mut(|data| data.insert_temp(id, draft.clone()));
        } else {
            ctx.data_mut(|data| data.remove::<String>(id));
        }
        if response.lost_focus()
            && let Some(limit) = page::frame_limit(&draft)
            && limit != settings.map.frame_limit
        {
            out.push(edited(settings, |s| s.map.frame_limit = limit));
        }
    });
}

fn counted(scoped: &Global, switches: impl Iterator<Item = Switch>) -> (usize, usize) {
    switches.fold((0, 0), |(on, all), switch| (on + usize::from(gear::switch_value(scoped, switch) == Some(true)), all + 1))
}

pub fn entries() -> &'static [SettingEntry] {
    static ENTRIES: std::sync::OnceLock<Vec<SettingEntry>> = std::sync::OnceLock::new();
    ENTRIES.get_or_init(|| {
        let entry = |page, title, keywords| SettingEntry { id: title, section: app_state::app::Section::Map(page), title, keywords };
        let layers = gear::GROUPS.iter().flat_map(|(group, items)| items.iter().map(|item| (item.label, *group)));
        let parts = crate::map_rows::parts().flat_map(|(layer, parts)| parts.iter().map(move |(_, label)| (*label, layer)));
        let layers = layers.chain(parts).map(|(title, keywords)| entry(MapPage::Layers, title, keywords));
        let quality = gear::QUALITY.iter().map(|(_, title)| entry(MapPage::Graphics, title, QUALITY));
        let sounds = gear::SOUNDS.iter().map(|(_, title)| entry(MapPage::Sound, title, "Sound Audio"));
        quality.chain(layers).chain(sounds).collect()
    })
}

fn open_key(key: Switch) -> egui::Id {
    egui::Id::new(("settings layer parts", key))
}

fn layers(m: &mut Menu<'_>, settings: &Settings, scoped: &Global, compact: bool, acts: &mut Vec<Act>) {
    let gap = m.kit.space(SpaceRole::Lg);
    let column = Style { min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::grow(build::column(0.0)) };
    let whole = if compact { build::column(0.0) } else { Style { align_items: AlignItems::FLEX_START, ..build::row(gap) } };
    m.boxed(whole, |m| {
        m.boxed(column.clone(), |m| {
            for (title, items) in gear::GROUPS.iter().take(1) {
                group_section(m, scoped, title, items, acts);
            }
        });
        m.boxed(column, |m| {
            for (title, items) in gear::GROUPS.iter().skip(1) {
                group_section(m, scoped, title, items, acts);
            }
            section(m, MAP_VIEW, None, |_| {}, |m| {
                lined(m, "map.fog", true, Height::Tight, gear::FOG_OF_WAR, |m| {
                    if let Some(fog) = page::switch(m, "fog", settings.map.fog, gear::FOG_OF_WAR) {
                        acts.push(global(MapChange::Fog(fog)));
                    }
                });
            });
        });
    });
}

fn group_section(m: &mut Menu<'_>, scoped: &Global, title: &str, items: &[Item], acts: &mut Vec<Act>) {
    let units = items.iter().any(|item| item.switch == Switch::Units);
    let (on, all) = counted(scoped, items.iter().map(|item| item.switch));
    section(m, title, Some(&on_count(on, all)), |_| {}, |m| {
        for (index, item) in items.iter().enumerate() {
            let value = gear::switch_value(scoped, item.switch);
            let parts: Vec<Part<'_>> = item.parts.iter().map(|(switch, label)| Part { switch: *switch, label, held: value != Some(true) }).collect();
            layer_row(m, scoped, &Layer { target: item.label, first: index == 0, key: item.switch, label: item.label, own: Some(item.switch) }, &parts, acts);
        }
        if units {
            let parts: Vec<Part<'_>> = gear::AIR_MISSIONS.iter().map(|(switch, label)| Part { switch: *switch, label, held: false }).collect();
            layer_row(m, scoped, &Layer { target: "map.air_missions", first: false, key: gear::AIR_MISSIONS[0].0, label: gear::AIR_MISSIONS_TITLE, own: None }, &parts, acts);
        }
    });
}

struct Part<'a> {
    switch: Switch,
    label: &'a str,
    held: bool,
}

struct Layer<'a> {
    target: &'a str,
    first: bool,
    key: Switch,
    label: &'a str,
    own: Option<Switch>,
}

fn layer_row(m: &mut Menu<'_>, scoped: &Global, layer: &Layer<'_>, parts: &[Part<'_>], acts: &mut Vec<Act>) {
    let Layer { target, first, key, label, own } = *layer;
    let c = m.kit.c;
    let ctx = m.ctx();
    if parts.iter().any(|part| page::sought(&ctx, part.label)) {
        ctx.data_mut(|data| data.insert_temp(open_key(key), true));
    }
    let open = !parts.is_empty() && ctx.data(|data| data.get_temp::<bool>(open_key(key))).unwrap_or(false);
    let title = own.map_or_else(|| label.to_owned(), |switch| scoped.label(label, Choice::Switch(switch)));
    let mut toggle = false;
    settings_row(m, target, first, Height::Tight, |m| {
        if parts.is_empty() {
            m.labelled(&title, |m| {
                if let Some(switch) = own {
                    gear::switch_control(m, scoped, switch, label, None, acts);
                }
            });
            return;
        }
        let (on, all) = counted(scoped, parts.iter().map(|part| part.switch));
        let count = parts_count(on, all);
        let spoken = format!("{label} · {count}");
        m.row(m.kit.menu.gap, |m| {
            let (row, ()) = m.disclosure(egui::Id::new(("settings layer row", key)), &title, open, Height::Tight, |m| m.text(&count, TypeRole::Label, c.quiet_ink));
            row.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, spoken.as_str()));
            toggle |= row.clicked();
            match own {
                Some(switch) => {
                    gear::switch_control(m, scoped, switch, label, None, acts);
                }
                None => {
                    let size = m.kit.switch();
                    m.add(build::fixed(size.width, size.height), Mark::Box);
                }
            }
        });
    });
    if toggle {
        ctx.data_mut(|data| data.insert_temp(open_key(key), !open));
    }
    let shown = m.toward(open_key(key).with("reveal"), open, m.kit.tokens.motion.control);
    if parts.is_empty() || shown <= 0.0 {
        return;
    }
    let full = (m.kit.row().tight + m.kit.hairline()) * parts.len() as f32;
    let reason = held_reason(label);
    m.scroll(open_key(key).with("clip"), full * shown, |m| {
        for part in parts {
            settings_row_in(m, part.label, false, Height::Tight, Some((c.row_hover_band, 1.0)), |m| {
                m.boxed(Style { padding: taffy::Rect { left: length(c.settings_parts_inset - m.kit.row().pad_x), right: length(0.0), top: length(0.0), bottom: length(0.0) }, ..build::column(0.0) }, |m| {
                    m.labelled_part(&scoped.label(part.label, Choice::Switch(part.switch)), |m| {
                        gear::switch_control(m, scoped, part.switch, part.label, part.held.then_some(reason.as_str()), acts);
                    });
                });
            });
        }
    });
}

fn sound(m: &mut Menu<'_>, settings: &Settings, scoped: &Global, out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    section(m, VOLUME, None, |_| {}, |m| {
        lined(m, "map.muted", true, Height::Row, MUTE, |m| {
            if let Some(on) = page::switch(m, "map.muted", settings.map.muted, MUTE) {
                out.push(edited(settings, |s| s.map.muted = on));
            }
        });
        for (sound, label) in gear::SOUNDS {
            lined(m, label, false, Height::Row, &scoped.label(label, Choice::Volume(*sound)), |m| gear::volume_control(m, scoped, *sound, label, acts));
        }
    });
}

fn visual_mods(m: &mut Menu<'_>, inputs: &Inputs<'_>, scoped: &Global, acts: &mut Vec<Act>) {
    use crate::map_mods::{self as mods, Mods};
    let chosen = mods::chosen(scoped);
    let names: Vec<String> = chosen.iter().map(|held| held.name.clone()).collect();
    let mut cleared = false;
    let count = mods::count(chosen.len());
    let query_id = egui::Id::new("settings visual mod find");
    let ctx = m.ctx();
    let mut query = ctx.data(|data| data.get_temp::<String>(query_id)).unwrap_or_default();
    if matches!(inputs.mods, Mods::Read { .. }) {
        let c = m.kit.c;
        let toolbar = Style { size: taffy::Size { width: auto(), height: length(c.settings_section_head_height) }, align_items: AlignItems::CENTER, ..build::row(c.button_gap) };
        m.boxed(toolbar, |m| {
            m.boxed(build::grow(build::row(0.0)), |m| {
                let extras = FieldExtras { icon: Some(Icon::Search), ..FieldExtras::default() };
                let field = m.field_with(query_id.with("field"), &mut query, mods::SEARCH, mods::SEARCH, extras);
                if (field.has_focus() || field.lost_focus()) && ctx.input(|input| input.key_pressed(egui::Key::Escape)) && !query.is_empty() {
                    query.clear();
                    m.scope.consume_escape();
                }
            });
            if m.button_as(query_id.with("refresh"), Kind::Quiet, Size::Small, Some(Icon::Refresh), mods::REFRESH, true).clicked() {
                acts.push(Act::RefreshVisualMods);
            }
        });
        ctx.data_mut(|data| data.insert_temp(query_id, query.clone()));
        m.space(m.kit.space(SpaceRole::Md));
    }
    section(
        m,
        MODS_FOR_ART,
        Some(&count),
        |m| {
            if scoped.own.visual_mods.is_none() || names.is_empty() {
                return;
            }
            let id = egui::Id::new("settings visual mods none");
            let ask = m.button_as(id.with("open"), Kind::Quiet, Size::Small, None, mods::SHOW_NONE, true);
            cleared = confirm_from(m, id.with("confirm"), &ask, ask.clicked(), mods::SHOW_NONE_TITLE, mods::SHOW_NONE_ACTION);
        },
        |m| {
            let installed = match inputs.mods {
                Mods::Unread => return settings_row(m, "map.visual_mods", true, Height::Row, |m| gear::folders_unset(m, acts)),
                Mods::Reading { .. } => return lined(m, "map.visual_mods", true, Height::Row, mods::READING, |_| {}),
                Mods::Failed { why, .. } => return settings_row(m, "map.visual_mods", true, Height::Row, |m| gear::mods_failed(m, why, acts)),
                Mods::Read { mods, .. } => mods,
            };
            let mut first = true;
            let mut first = || std::mem::replace(&mut first, false);
            for (index, note) in mods::unattached_notes(&inputs.visual_notes, &chosen).into_iter().enumerate() {
                lined(m, "map.visual_mods", first(), Height::Tight, mods::SOME_ART_NOT_SHOWN, |m| {
                    let shown = mods::unattached_status(note);
                    let press = m.status(egui::Id::new(("visual mods not shown", index)), &shown);
                    acts.extend(kit_ui::status_act(press, &shown, || None));
                });
            }
            let shown = mods::rows(installed, &chosen, &query, &inputs.visual_notes);
            if shown.is_empty() {
                lined(m, "map.visual_mods", first(), Height::Tight, if query.trim().is_empty() { mods::NONE_FOUND } else { mods::NONE_MATCH }, |_| {});
            }
            for row in &shown {
                settings_row(m, "map.visual_mods", first(), Height::Tight, |m| m.labelled_lines(&row.name, row.twin.as_deref(), |m| {
                    if let Some(problem) = &row.problem {
                        let shown = mods::problem_status(problem);
                        let press = m.status(egui::Id::new(("visual mod problem", row.id.as_str())), &shown);
                        acts.extend(kit_ui::status_act(press, &shown, || None));
                    }
                    if let Some(reason) = &row.not_shown {
                        let shown = mods::not_shown_status(reason);
                        let press = m.status(egui::Id::new(("visual mod not shown", row.id.as_str())), &shown);
                        acts.extend(kit_ui::status_act(press, &shown, || None));
                    }
                    let id = egui::Id::new(("visual mod", "Global", row.id.as_str()));
                    let availability = match &row.problem {
                        Some(problem) if !row.chosen => Availability::Held(problem.text()),
                        _ => Availability::Open,
                    };
                    if m.switch(id, row.chosen, &row.name, availability).to.is_some() {
                        acts.push(global(MapChange::VisualMods(Some(mods::toggled(&chosen, row)))));
                    }
                }));
            }
        },
    );
    if cleared {
        acts.push(global(MapChange::VisualMods(None)));
    }
}
