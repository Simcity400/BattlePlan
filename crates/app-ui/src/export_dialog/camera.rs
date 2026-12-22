use app_state::export::{CameraMode, CameraSpec, ExportEvent, FollowTarget, Job, UnitRef};
use egui::{Id, Sense};
use scene_style::TypeRole;
use taffy::prelude::*;

use super::{Form, MISSING, chip, clock, export, group, hair, row};
use crate::chrome::Act;
use crate::components::picker::{self, PickerAction, PickerConfig, PickerEntry};
use crate::components::{self as kit_ui, Availability, Kind as ButtonKind, PopoverAlign, Size as ButtonSize};
use crate::icons::Icon;
use crate::menu::build::{self, Menu, RowState, Segments};
use crate::menu::{Kind, Look};

pub const CAMERA: &str = "Camera";
pub const FIXED: &str = "Still";
pub const SCRIPTED: &str = "Move";
pub const FOLLOW: &str = "Follow";
pub const FIXED_TIP: &str = "The camera stays where you put it: drag the map to move it, turn the wheel to zoom";
pub const SCRIPTED_TIP: &str = "Frame the map at dates you choose; the camera moves between them";
pub const FOLLOW_TIP: &str = "The camera keeps a country’s front, its territory or a unit in view";
pub const FRONT: &str = "Front";
pub const TERRITORY: &str = "Territory";
pub const UNIT: &str = "Unit";
pub const COUNTRY: &str = "Country";
pub const WHAT: &str = "Keep In View";
pub const CHOOSE_COUNTRY: &str = "Choose A Country";
pub const CHOOSE_UNIT: &str = "Choose A Unit";
pub const NO_COUNTRY_TO_FOLLOW: &str = "Choose A Country To Follow";
pub const NO_UNIT_TO_FOLLOW: &str = "Choose A Unit To Follow";
pub const FIND_COUNTRY: &str = "Find A Country";
pub const FIND_UNIT: &str = "Find A Unit";
pub const FRAME_THIS_DATE: &str = "Frame This Date";
pub const REMOVE_FRAMING: &str = "Remove This Framing";
pub const ARMIES: &str = "Armies";
pub const DIVISIONS: &str = "Divisions";

pub(super) struct Needed {
    pub title: &'static str,
    pub action: &'static str,
    chip: &'static str,
}

pub(super) fn needed(camera: &CameraSpec) -> Option<Needed> {
    camera.refusal()?;
    Some(match camera.follow {
        FollowTarget::Unit if camera.unit.is_none() => Needed { title: NO_UNIT_TO_FOLLOW, action: CHOOSE_UNIT, chip: "export unit" },
        _ => Needed { title: NO_COUNTRY_TO_FOLLOW, action: CHOOSE_COUNTRY, chip: "export country" },
    })
}

pub(super) fn open_selector(ctx: &egui::Context, needed: &Needed) {
    let id = Id::new(needed.chip);
    kit_ui::popover_open(ctx, id, Some(id.with("trigger")));
}

pub(super) fn framing_place(job: &Job) -> Option<app_state::map::Place> {
    let camera = &job.framed.camera;
    let hour = job.preview_hour();
    job.framed.pending.or_else(|| camera.framings.iter().find(|framing| framing.hour == hour).map(|framing| framing.place)).or_else(|| {
        let framings: Vec<video_export::camera::Framing> = camera.framings.iter().map(|framing| video_export::camera::Framing { hour: framing.hour, view: video_export::camera::View { x: framing.place.x, z: framing.place.z, height: framing.place.height } }).collect();
        video_export::camera::scripted(&framings, f64::from(hour)).map(|view| app_state::map::Place { x: view.x, z: view.z, height: view.height })
    }).or(job.framed.place)
}

pub(super) fn camera_group(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let job = f.job;
    let camera = (*job.framed.camera).clone();
    let config = job.config;
    let send = |acts: &mut Vec<Act>, next: CameraSpec| acts.push(export(ExportEvent::Camera(next)));
    group(m, Some(CAMERA), |m| {
        let modes = [CameraMode::Fixed, CameraMode::Scripted, CameraMode::Follow];
        m.boxed(Style { padding: super::adding::row_pad(m), ..build::column(0.0) }, |m| {
            if let Some(at) = m.segments(Id::new("export camera mode"), &Segments::new(CAMERA, &[FIXED, SCRIPTED, FOLLOW], modes.iter().position(|mode| *mode == camera.mode)).tips(&[FIXED_TIP, SCRIPTED_TIP, FOLLOW_TIP]).full()) {
                send(acts, CameraSpec { mode: modes[at], ..camera.clone() });
            }
        });
        match camera.mode {
            CameraMode::Fixed => {}
            CameraMode::Scripted => {
                let preview = job.preview_hour();
                for (at, framing) in camera.framings.iter().enumerate() {
                    hair(m, true);
                    let chosen = framing.hour == preview;
                    let moment = clock(f64::from(framing.hour - config.from) / config.hours_per_second.max(f64::MIN_POSITIVE));
                    let style = Style { min_size: Size { width: auto(), height: length(c.export_row_min_height) }, padding: super::adding::row_pad(m), align_items: AlignItems::CENTER, ..build::row(c.menu_row_gap) };
                    let id = Id::new(("export framing", framing.hour));
                    let (response, removed) = m.menu_row(id, &RowState { selected: chosen, ..RowState::default() }, style, |m, response| {
                        m.text(&(at + 1).to_string(), TypeRole::LabelFigure, c.overlay_quiet_ink);
                        let thumb = f.shown.thumbs.iter().find(|(held, _)| held == framing).map(|(_, texture)| *texture);
                        let (frame, ()) = m.hit(id.with("thumb"), Look::Bare, Sense::hover(), build::fixed(c.export_thumb_width, c.export_thumb_height), |m, _| {
                            if thumb.is_none() {
                                m.add(Style { flex_grow: 1.0, ..Default::default() }, Kind::Hatch { radius: 0.0 });
                            }
                        });
                        if let Some(texture) = thumb {
                            m.ui.painter().image(texture, frame.rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                        }
                        m.boxed(build::grow(build::column(0.0)), |m| {
                            m.text(&widget_core::date::format_date_time(framing.hour), TypeRole::Figure, c.overlay_ink);
                            m.text(&moment, TypeRole::Label, c.overlay_quiet_ink);
                        });
                        (response.hovered() || chosen) && m.icon_button(id.with("remove"), Icon::Close, REMOVE_FRAMING, false, Availability::Open).clicked()
                    });
                    if removed {
                        let mut next = camera.clone();
                        next.framings.retain(|held| held.hour != framing.hour);
                        send(acts, next);
                    } else if response.clicked() {
                        acts.push(export(ExportEvent::Seek(framing.hour)));
                    }
                    if chosen && response.has_focus() {
                        let (up, down, delete) = m.ctx().input(|input| (input.key_pressed(egui::Key::ArrowUp), input.key_pressed(egui::Key::ArrowDown), input.key_pressed(egui::Key::Delete)));
                        let neighbour = if up { at.checked_sub(1) } else if down { Some(at + 1) } else { None };
                        if let Some(next) = neighbour.and_then(|at| camera.framings.get(at)) {
                            acts.push(export(ExportEvent::Seek(next.hour)));
                        }
                        if delete {
                            let mut next = camera.clone();
                            next.framings.retain(|held| held.hour != framing.hour);
                            send(acts, next);
                        }
                    }
                }
                hair(m, true);
                let taken = camera.framings.iter().any(|framing| framing.hour == preview);
                let date = widget_core::date::date_parts(preview).map_or_else(|| widget_core::date::format_date_time(preview), |parts| parts.full);
                let tip = if taken { format!("{date} already has a framing") } else { format!("Adds the preview's framing at {date}") };
                m.boxed(Style { padding: super::adding::row_pad(m), ..build::row(0.0) }, |m| {
                    let response = m.button_held(Id::new("export frame this date"), ButtonKind::Quiet, ButtonSize::Small, Some(Icon::Plus), FRAME_THIS_DATE, if taken { Availability::Held(&tip) } else { Availability::Open });
                    let response = if taken { response } else { crate::components::on_hover_tooltip(response, &m.kit, &tip, false) };
                    if response.clicked() && !taken
                        && let Some(place) = framing_place(job)
                    {
                        let mut next = camera.clone();
                        next.add_framing(app_state::export::KeyFraming { hour: preview, place });
                        send(acts, next);
                    }
                });
            }
            CameraMode::Follow => {
                hair(m, true);
                let targets = [FollowTarget::Front, FollowTarget::Territory, FollowTarget::Unit];
                row(m, WHAT, |m| {
                    if let Some(at) = m.segments(Id::new("export follow target"), &Segments::new(FOLLOW, &[FRONT, TERRITORY, UNIT], targets.iter().position(|target| *target == camera.follow))) {
                        send(acts, CameraSpec { follow: targets[at], ..camera.clone() });
                    }
                });
                hair(m, true);
                let chosen = f.shown.countries.iter().find(|country| match camera.country_slot {
                    Some(slot) => country.slot == slot,
                    None => Some(&country.tag) == camera.country.as_ref(),
                });
                let text = chosen.map_or_else(|| camera.country.clone().unwrap_or_else(|| CHOOSE_COUNTRY.to_owned()), crate::header::Country::title);
                row(m, COUNTRY, |m| {
                    chip(m, Id::new("export country"), &text, COUNTRY, PopoverAlign::End, |pm, close| {
                        let entries: Vec<PickerEntry<'_>> = f.shown.countries.iter().filter_map(|country| picker::country_entry(country, chosen.is_some_and(|held| held.tag == country.tag))).collect();
                        let countries = PickerConfig { no_match: picker::NO_MATCHING_COUNTRIES, ..config_of(Id::new("export country picker"), FIND_COUNTRY, &pm.kit) };
                        let action = picker::picker(pm, countries, &entries);
                        if let Some(PickerAction::Choose(tag)) = action
                            && let Some(country) = f.shown.countries.iter().find(|country| country.tag == tag)
                        {
                            let mut next = camera.clone();
                            next.choose_country(Some(country.tag.clone()), Some(country.slot));
                            send(acts, next);
                            close();
                        }
                    });
                });
                if camera.follow == FollowTarget::Unit {
                    hair(m, true);
                    unit_row(m, f, &camera, acts);
                }
            }
        }
    });
}

fn config_of<'a>(id: Id, find: &'a str, kit: &crate::components::Kit) -> PickerConfig<'a> {
    let c = kit.c;
    PickerConfig {
        id,
        search_label: find,
        max_height: c.picker_row_height * c.picker_shown_rows_count as f32,
        multi: false,
        loading: None,
        error: None,
        empty_message: MISSING,
        no_match: picker::NO_MATCHING_CHOICES,
        gone: &[],
        autofocus_search: true,
        retry: false,
        head: None,
    }
}

fn unit_key(unit: UnitRef) -> String {
    match unit {
        UnitRef::Army(id) => format!("army:{id}"),
        UnitRef::Division(id) => format!("division:{id}"),
    }
}

fn unit_row(m: &mut Menu<'_>, f: &Form<'_>, camera: &CameraSpec, acts: &mut Vec<Act>) {
    let units = f.shown.units;
    let chosen = camera.unit.and_then(|unit| units.and_then(|units| units.iter().find(|choice| choice.unit == unit)));
    let text = match (camera.unit, chosen) {
        (None, _) => CHOOSE_UNIT.to_owned(),
        (Some(_), Some(choice)) => choice.name.clone(),
        (Some(unit), None) => unit_key(unit),
    };
    let warn = chosen.and_then(|choice| choice.ended.as_deref());
    row(m, UNIT, |m| {
        super::chip_warned(m, Id::new("export unit"), &text, UNIT, (PopoverAlign::End, warn), |pm, close| {
            let all = units.unwrap_or_default();
            let keys: Vec<String> = all.iter().map(|choice| unit_key(choice.unit)).collect();
            let notes: Vec<Option<String>> = all.iter().map(|choice| choice.ended.clone().or_else(|| choice.commander.clone())).collect();
            let order: Vec<usize> = (0..all.len()).filter(|&at| Some(all[at].unit) == camera.unit).chain((0..all.len()).filter(|&at| Some(all[at].unit) != camera.unit && matches!(all[at].unit, UnitRef::Army(_)))).chain((0..all.len()).filter(|&at| Some(all[at].unit) != camera.unit && matches!(all[at].unit, UnitRef::Division(_)))).collect();
            let entries: Vec<PickerEntry<'_>> = order
                .iter()
                .map(|&at| PickerEntry {
                    key: &keys[at],
                    name: Some(&all[at].name),
                    name_missing: None,
                    tag: None,
                    accessible: std::borrow::Cow::Borrowed(&all[at].name),
                    search: format!("{} {}", all[at].name.to_lowercase(), all[at].commander.as_deref().unwrap_or_default().to_lowercase()),
                    art: None,
                    swatch: None,
                    leading_icon: Some(if matches!(all[at].unit, UnitRef::Army(_)) { Icon::Grid } else { Icon::Flag }),
                    note: notes[at].as_deref(),
                    selected: Some(all[at].unit) == camera.unit,
                    ordinal: None,
                    is_unset: false,
                    ruled: false,
                })
                .collect();
            let armies = all.iter().filter(|choice| matches!(choice.unit, UnitRef::Army(_))).count();
            let head = format!("{ARMIES} {armies} · {DIVISIONS} {}", all.len() - armies);
            let mut config = config_of(Id::new("export unit picker"), FIND_UNIT, &pm.kit);
            config.loading = units.is_none().then_some("Loading Units");
            config.head = Some((&head, &[]));
            if let Some(PickerAction::Choose(key)) = picker::picker(pm, config, &entries)
                && let Some(choice) = all.iter().find(|choice| unit_key(choice.unit) == key)
            {
                acts.push(export(ExportEvent::Camera(CameraSpec { unit: Some(choice.unit), ..camera.clone() })));
                close();
            }
        });
    });
}

