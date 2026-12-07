use app_state::app::{App, AppEvent, MapPage};
use app_state::map_settings::{Choice, MapChange, MapScope, Switch};
use app_state::settings::Settings;
use egui::Sense;
use scene_style::{SpaceRole, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Size};
use crate::icons::Icon;
use crate::map_gear::{self as gear, Inputs, Item, Scoped};
use crate::menu::{Kind as Mark, Look, Menu, build};
use crate::settings_page::{self as page, FPS, FRAME_LIMIT, Height, MATCH_GAME, MATCH_GAME_SCALE, MODS_FOR_ART, NO_LIMIT, confirm_from, held_tip, lined, row_label, section, settings_row, settings_row_in, trailing};

pub const DETAILS: &str = "Details";
pub const DISPLAY: &str = "Display";
pub const SCALE: &str = "Scale";
pub const QUALITY: &str = "Quality";
pub const MAP_VIEW: &str = "Map View";
pub const MUTE: &str = "Mute Map Audio";
pub const TECHNICAL_OVERLAY: &str = "Technical Overlay";
pub const VERTICAL_SYNC: &str = "Vertical Sync";
pub const INTERFACE_SCALE: &str = "Interface Scale";
pub const MAP_SCALE: &str = "Map Interface Scale";
pub const PARTS: &str = "Parts";

pub fn on_count(on: usize, all: usize) -> String {
    format!("{on} Of {all} On")
}

pub fn parts_count(on: usize, all: usize) -> String {
    format!("{on} Of {all}")
}

pub fn held_reason(item: &str) -> String {
    format!("Shows Only While {item} Is On")
}

fn global(change: MapChange) -> Act {
    Act::app(AppEvent::MapChoice(MapScope::Global, change))
}

pub fn page(m: &mut Menu<'_>, app: &App, settings: &Settings, inputs: &Inputs<'_>, at: MapPage, compact: bool, acts: &mut Vec<Act>) {
    let scoped = Scoped::of(app, inputs, MapScope::Global);
    let mut out = Vec::new();
    match at {
        MapPage::Graphics => graphics(m, settings, inputs, &scoped, &mut out, acts),
        MapPage::Layers => layers(m, app, settings, &scoped, compact, acts),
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

fn graphics(m: &mut Menu<'_>, settings: &Settings, inputs: &Inputs<'_>, scoped: &Scoped, out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    let map = &settings.map;
    section(m, gear::GAME_SETTINGS, None, |_| {}, |m| {
        let following = !scoped.own.overrides();
        let mut revert = false;
        lined(m, "map.game", true, Height::Row, MATCH_GAME, |m| {
            let id = egui::Id::new("settings match game");
            let mut on = following;
            let response = m.dimmed(following, |m| m.switch(id, &mut on, MATCH_GAME));
            let asked = response.changed() && on && !following;
            revert = confirm_from(m, id.with("confirm"), &response, asked, gear::REVERT_TITLE, gear::REVERT);
        });
        if revert {
            acts.push(global(MapChange::Inherit));
        }
        if let Some(text) = gear::failure_text(&scoped.write) {
            settings_row(m, "map.game_failed", false, Height::Row, |m| {
                if gear::failure(m, &text) {
                    acts.push(Act::app(gear::retry(&scoped.scope)));
                }
            });
        }
        if let Some(why) = &inputs.game.why {
            unread(m, why);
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
        lined(m, "map.interface_scale", true, Height::Row, INTERFACE_SCALE, |m| {
            if let Some(picked) = page::slider(m, egui::Id::new(("settings scale", "map.interface_scale")), INTERFACE_SCALE, map.interface_scale, app_state::settings::INTERFACE_SCALE) {
                out.push(edited(settings, |s| s.map.interface_scale = picked));
            }
        });
        lined(m, "map.map_scale", false, Height::Row, MAP_SCALE, |m| match map.map_scale {
            Some(scale) => {
                if let Some(picked) = page::slider(m, egui::Id::new(("settings scale", "map.map_scale")), MAP_SCALE, scale, app_state::settings::MAP_SCALE) {
                    out.push(edited(settings, |s| s.map.map_scale = Some(picked)));
                }
            }
            None => {
                let game = app_state::settings::map_percent(inputs.game.map_scale);
                let held = m.dimmed(true, |m| {
                    let c = m.kit.c;
                    let mut shown = f64::from(game);
                    let range = app_state::settings::MAP_SCALE;
                    let response = m.slider(egui::Id::new(("settings scale", "map.map_scale")), &mut shown, f64::from(*range.start())..=f64::from(*range.end()), 1.0, c.settings_slider_width, MAP_SCALE);
                    page::readout(m, &page::percent_readout(f64::from(game)));
                    response
                });
                held_tip(m, held, &format!("{}: {game}%", gear::FOLLOWING_GAME));
            }
        });
        lined(m, "map.map_scale", false, Height::Row, MATCH_GAME_SCALE, |m| {
            if let Some(matched) = page::switch(m, "match map scale", map.map_scale.is_none(), MATCH_GAME_SCALE) {
                out.push(edited(settings, |s| s.map.map_scale = (!matched).then(|| app_state::settings::map_percent(inputs.game.map_scale))));
            }
        });
    });
    let (on, all) = counted(scoped, gear::QUALITY.iter().map(|(switch, _)| *switch));
    section(m, QUALITY, Some(&on_count(on, all)), |_| {}, |m| {
        for (index, pair) in gear::QUALITY.chunks(2).enumerate() {
            if index > 0 {
                page::hairline(m, true);
            }
            let gap = m.kit.c.menu_row_gap;
            m.boxed(Style { align_items: AlignItems::STRETCH, ..build::row(0.0) }, |m| {
                for (at, (switch, label)) in pair.iter().enumerate() {
                    if at > 0 {
                        page::hairline(m, false);
                    }
                    m.boxed(build::grow(build::column(0.0)), |m| {
                        settings_row(m, "map.quality", true, Height::Tight, |m| {
                            m.row(gap, |m| {
                                row_label(m, &scoped.label(label, Choice::Switch(*switch)));
                                trailing(m, |m| {
                                    gear::switch_control(m, scoped, *switch, label, acts);
                                });
                            });
                        });
                    });
                }
                if pair.len() == 1 {
                    page::hairline(m, false);
                    m.add(build::grow(Style::default()), Mark::Box);
                }
            });
        }
    });
}

fn unread(m: &mut Menu<'_>, why: &str) {
    let c = m.kit.c;
    page::hairline(m, true);
    let at = m.add(Style { padding: build::pad(c.settings_row_pad_x, m.kit.space(SpaceRole::Sm)), ..build::row(c.notice_gap) }, Mark::Fill { role: c.notice_band, radius: 0.0, opacity: c.notice_opacity });
    m.inside(at, |m| {
        m.icon(Icon::Alert, c.menu_icon_size, c.warning_ink, false);
        m.boxed(Style { min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::grow(build::column(0.0)) }, |m| m.wrapped(gear::GAME_UNREAD, TypeRole::Body, c.overlay_ink));
        let id = egui::Id::new("settings game unread details");
        let details = m.button_as(id.with("open"), Kind::Quiet, Size::Small, None, DETAILS, true);
        let ctx = m.ctx();
        if details.clicked() {
            kit_ui::popover_toggle(&ctx, id, Some(details.id));
        }
        if kit_ui::popover_is_open(&ctx, id) {
            let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(details.rect), DETAILS).align(kit_ui::PopoverAlign::End).width(c.confirm_width).opener(kit_ui::popover_opener(&ctx, id));
            let out = crate::menu::popover(&ctx, &m.kit, config, |m| {
                let c = m.kit.c;
                m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::column(0.0) }, |m| m.wrapped(why, TypeRole::Body, c.overlay_ink));
            });
            if out.closed {
                kit_ui::popover_close(&ctx, id, true);
            }
        }
    });
}

fn frame_limit_row(m: &mut Menu<'_>, settings: &Settings, out: &mut Vec<Settings>) {
    let saved = settings.map.frame_limit.map(|limit| limit.to_string()).unwrap_or_default();
    let id = egui::Id::new("map frame limit");
    lined(m, "map.frame_limit", false, Height::Row, FRAME_LIMIT, |m| {
        let c = m.kit.c;
        let ctx = m.ctx();
        let focused = ctx.memory(|memory| memory.has_focus(id));
        let mut draft = if focused { ctx.data(|data| data.get_temp::<String>(id)).unwrap_or_else(|| saved.clone()) } else { saved.clone() };
        let response = m.boxed(Style { size: taffy::Size { width: length(c.settings_frame_limit_width), height: auto() }, ..build::row(0.0) }, |m| {
            let response = m.field(id, &mut draft, FRAME_LIMIT, NO_LIMIT, None);
            let unit = m.width(FPS, TypeRole::Label);
            let left = c.settings_frame_limit_width - c.field_pad_x - unit;
            m.boxed(Style { position: Position::Absolute, inset: taffy::Rect { left: length(left), right: auto(), top: length(0.0), bottom: auto() }, size: taffy::Size { width: length(unit), height: length(c.field_height) }, ..build::row(0.0) }, |m| m.text(FPS, TypeRole::Label, c.quiet_ink));
            response
        });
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

fn counted(scoped: &Scoped, switches: impl Iterator<Item = Switch>) -> (usize, usize) {
    switches.fold((0, 0), |(on, all), switch| (on + usize::from(gear::switch_value(scoped, switch) == Some(true)), all + 1))
}

fn open_key(key: Switch) -> egui::Id {
    egui::Id::new(("settings layer parts", key))
}

fn layers(m: &mut Menu<'_>, app: &App, settings: &Settings, scoped: &Scoped, compact: bool, acts: &mut Vec<Act>) {
    let gap = m.kit.space(SpaceRole::Lg);
    let column = Style { min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::grow(build::column(0.0)) };
    let whole = if compact { build::column(0.0) } else { Style { align_items: AlignItems::FLEX_START, ..build::row(gap) } };
    m.boxed(whole, |m| {
        m.boxed(column.clone(), |m| {
            for (title, items) in gear::GROUPS.iter().take(1) {
                group_section(m, app, scoped, title, items, acts);
            }
        });
        m.boxed(column, |m| {
            for (title, items) in gear::GROUPS.iter().skip(1) {
                group_section(m, app, scoped, title, items, acts);
            }
            section(m, MAP_VIEW, None, |_| {}, |m| {
                lined(m, "map.fog", true, Height::Tight, gear::FOG_OF_WAR, |m| {
                    if let Some(fog) = page::switch(m, "fog", settings.map.fog, gear::FOG_OF_WAR) {
                        acts.push(global(MapChange::Fog(Some(fog))));
                    }
                });
            });
        });
    });
}

fn group_section(m: &mut Menu<'_>, app: &App, scoped: &Scoped, title: &str, items: &[Item], acts: &mut Vec<Act>) {
    let units = items.iter().any(|item| item.switch == Switch::Units);
    let (on, all) = counted(scoped, items.iter().map(|item| item.switch));
    let target = match title {
        "World" => "map.world",
        "Plans" => "map.plans",
        _ if units => "map.units",
        _ => "map.labels",
    };
    section(m, title, Some(&on_count(on, all)), |_| {}, |m| {
        for (index, item) in items.iter().enumerate() {
            let value = gear::switch_value(scoped, item.switch);
            let parts: Vec<Part<'_>> = item.parts.iter().map(|(switch, label)| Part { switch: *switch, label, held: value != Some(true) }).collect();
            layer_row(m, scoped, &Layer { target, first: index == 0, key: item.switch, label: item.label, own: Some(item.switch) }, &parts, acts);
        }
        if units {
            let parts: Vec<Part<'_>> = gear::AIR_MISSIONS.iter().map(|(switch, label)| Part { switch: *switch, label, held: false }).collect();
            layer_row(m, scoped, &Layer { target: "map.air_missions", first: false, key: gear::AIR_MISSIONS[0].0, label: gear::AIR_MISSIONS_TITLE, own: None }, &parts, acts);
            settings_row(m, "map.counters", false, Height::Row, |m| {
                let c = m.kit.c;
                m.column(m.kit.space(SpaceRole::Xs), |m| {
                    m.label(&scoped.label(gear::COUNTERS_SHOWN_FOR, Choice::Counters), TypeRole::BodyStrong, c.overlay_ink, false);
                    gear::counters_segments(m, app, scoped, acts);
                });
            });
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

fn layer_row(m: &mut Menu<'_>, scoped: &Scoped, layer: &Layer<'_>, parts: &[Part<'_>], acts: &mut Vec<Act>) {
    let Layer { target, first, key, label, own } = *layer;
    let c = m.kit.c;
    let ctx = m.ctx();
    let open = !parts.is_empty() && ctx.data(|data| data.get_temp::<bool>(open_key(key))).unwrap_or(false);
    let mut toggle = false;
    settings_row(m, target, first, Height::Tight, |m| {
        let gap = c.menu_row_gap;
        if parts.is_empty() {
            m.row(gap, |m| {
                row_label(m, &own.map_or_else(|| label.to_owned(), |switch| scoped.label(label, Choice::Switch(switch))));
                trailing(m, |m| {
                    if let Some(switch) = own {
                        gear::switch_control(m, scoped, switch, label, acts);
                    }
                });
            });
            return;
        }
        let (on, all) = counted(scoped, parts.iter().map(|part| part.switch));
        let (row, ()) = m.hit(egui::Id::new(("settings layer row", key)), Look::Bare, Sense::click(), build::row(gap), |m, _| {
            row_label(m, &own.map_or_else(|| label.to_owned(), |switch| scoped.label(label, Choice::Switch(switch))));
            trailing(m, |m| {
                m.text(&parts_count(on, all), TypeRole::Label, c.quiet_ink);
                let chevron = m.ghost(egui::Id::new(("settings layer chevron", key)), if open { Icon::ChevronDown } else { Icon::ChevronRight }, &format!("{label} {PARTS}"), false, c.popover_action_size, c.popover_small_icon_size);
                toggle |= chevron.clicked();
                match own {
                    Some(switch) => {
                        gear::switch_control(m, scoped, switch, label, acts);
                    }
                    None => {
                        m.add(build::fixed(c.switch_width, c.switch_height), Mark::Box);
                    }
                }
            });
        });
        row.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{label} · {}", parts_count(on, all)));
            info.selected = Some(open);
            info
        });
        toggle |= row.clicked();
    });
    if toggle {
        ctx.data_mut(|data| data.insert_temp(open_key(key), !open));
    }
    let (changed, before) = page::since(&ctx, open_key(key).with("since"), &open);
    let progress = if before.is_some() { page::eased(&ctx, &m.kit, m.kit.tokens.motion.settle, changed) } else { 1.0 };
    let shown = if open { progress } else { 1.0 - progress };
    if parts.is_empty() || shown <= 0.0 {
        return;
    }
    let full = (c.settings_row_tight_height + m.kit.hairline()) * parts.len() as f32;
    m.scroll(open_key(key).with("clip"), full * shown, |m| {
        for part in parts {
            settings_row_in(m, target, false, Height::Tight, Some(c.row_hover_band), |m| {
                m.boxed(Style { padding: taffy::Rect { left: length(c.settings_parts_inset - c.settings_row_pad_x), right: length(0.0), top: length(0.0), bottom: length(0.0) }, ..build::row(c.menu_row_gap) }, |m| {
                    m.boxed(Style { min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::grow(build::row(0.0)) }, |m| m.label(&scoped.label(part.label, Choice::Switch(part.switch)), TypeRole::Body, c.quiet_ink, false));
                    trailing(m, |m| {
                        if part.held {
                            let held = m.switch_held(egui::Id::new(("map switch held", part.switch)), part.label);
                            held_tip(m, held, &held_reason(label));
                        } else {
                            gear::switch_control(m, scoped, part.switch, part.label, acts);
                        }
                    });
                });
            });
        }
    });
}

fn sound(m: &mut Menu<'_>, settings: &Settings, scoped: &Scoped, out: &mut Vec<Settings>, acts: &mut Vec<Act>) {
    section(m, gear::SOUND, None, |_| {}, |m| {
        lined(m, "map.muted", true, Height::Row, MUTE, |m| {
            if let Some(on) = page::switch(m, "map.muted", settings.map.muted, MUTE) {
                out.push(edited(settings, |s| s.map.muted = on));
            }
        });
        for (sound, label) in gear::SOUNDS {
            lined(m, "map.sound", false, Height::Row, &scoped.label(label, Choice::Volume(*sound)), |m| gear::volume_control(m, scoped, *sound, label, acts));
        }
    });
}

fn visual_mods(m: &mut Menu<'_>, inputs: &Inputs<'_>, scoped: &Scoped, acts: &mut Vec<Act>) {
    use crate::map_mods::{self as mods, Mods};
    let chosen = mods::chosen(scoped);
    let names: Vec<String> = chosen.iter().map(|held| held.name.clone()).collect();
    let mut cleared = false;
    let count = mods::count(chosen.len());
    section(
        m,
        MODS_FOR_ART,
        Some(&count),
        |m| {
            m.filler();
            let id = egui::Id::new("settings visual mods none");
            let enabled = scoped.own.visual_mods.is_some() && !names.is_empty();
            let ask = m.button_as(id.with("open"), Kind::Quiet, Size::Small, None, mods::SHOW_NONE, enabled);
            cleared = confirm_from(m, id.with("confirm"), &ask, ask.clicked(), mods::SHOW_NONE_TITLE, mods::SHOW_NONE_ACTION);
        },
        |m| {
            let c = m.kit.c;
            let installed = match inputs.mods {
                Mods::Unread => return lined(m, "map.visual_mods", true, Height::Row, mods::NO_FOLDERS, |_| {}),
                Mods::Reading { .. } => return lined(m, "map.visual_mods", true, Height::Row, mods::READING, |_| {}),
                Mods::Failed { why, .. } => {
                    return settings_row(m, "map.visual_mods", true, Height::Row, |m| {
                        if gear::failure(m, &format!("{} {why}", mods::UNREAD)) {
                            acts.push(Act::RefreshVisualMods);
                        }
                    });
                }
                Mods::Read { mods, .. } => mods,
            };
            let query_id = egui::Id::new("settings visual mod find");
            let ctx = m.ctx();
            let mut query = ctx.data(|data| data.get_temp::<String>(query_id)).unwrap_or_default();
            settings_row(m, "map.visual_mods", true, Height::Row, |m| {
                m.row(c.button_gap, |m| {
                    if m.field(query_id.with("field"), &mut query, mods::SEARCH, mods::SEARCH, Some(Icon::Search)).changed() {
                        ctx.data_mut(|data| data.insert_temp(query_id, query.clone()));
                    }
                    if m.button_as(query_id.with("refresh"), Kind::Quiet, Size::Small, Some(Icon::Refresh), mods::REFRESH, true).clicked() {
                        acts.push(Act::RefreshVisualMods);
                    }
                });
            });
            let shown = mods::rows(installed, &chosen, &query);
            if shown.is_empty() {
                lined(m, "map.visual_mods", false, Height::Tight, if query.trim().is_empty() { mods::NONE_FOUND } else { mods::NONE_MATCH }, |_| {});
            }
            for row in &shown {
                lined(m, "map.visual_mods", false, Height::Tight, &row.name, |m| {
                    if let Some(problem) = &row.problem {
                        let (note, ()) = m.hit(egui::Id::new(("visual mod problem", row.id.as_str())), Look::Bare, Sense::hover(), build::row(0.0), |m, _| m.text(problem, TypeRole::Label, c.warning_ink));
                        held_tip(m, note, problem);
                    }
                    let id = egui::Id::new(("visual mod", "Global", row.id.as_str()));
                    if row.problem.is_some() && !row.chosen {
                        let held = m.switch_held(id, &row.name);
                        if let Some(problem) = &row.problem {
                            held_tip(m, held, problem);
                        }
                        return;
                    }
                    let mut on = row.chosen;
                    if m.switch(id, &mut on, &row.name).changed() {
                        acts.push(global(MapChange::VisualMods(Some(mods::toggled(&chosen, row)))));
                    }
                });
            }
        },
    );
    if cleared {
        acts.push(global(MapChange::VisualMods(None)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_counts_and_held_parts_read_in_title_case() {
        assert_eq!(on_count(13, 13), "13 Of 13 On");
        assert_eq!(parts_count(4, 4), "4 Of 4");
        assert_eq!(held_reason("Borders"), "Shows Only While Borders Is On");
    }
}
