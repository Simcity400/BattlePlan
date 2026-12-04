use app_state::app::{App, AppEvent};
use app_state::map::{Camera, CameraMode, MapEvent, MapSurface, MapToggles};
use app_state::session::NoteEdit;
use egui::{Align, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};
use scene_style::SpaceRole;

use crate::chrome::Act;
use crate::components::Kit;
use crate::icons::Icon;

pub const CAMERA: &str = "Camera";
pub const CAMERA_OVERLAYS: &str = "Camera overlays";
pub const MAP: &str = "Map";
pub const FLY: &str = "Fly";
pub const WALK: &str = "Walk";
pub const OVERLAYS: &str = "Overlays";

pub const MAP_TOOLTIP: &str = "The game’s map view.";
pub const FLY_TOOLTIP: &str = "Fly over the map as a free camera, or pilot the aircraft you choose. Click the map to start; Esc gives the pointer back and shows the controls.";
pub const WALK_TOOLTIP: &str = "Walk the map as your country’s infantry, at any size. Click the map to start; Esc gives the pointer back and shows the controls.";
pub const OVERLAYS_TOOLTIP: &str = "Show the map’s counters, names, borders and plans while flying or walking.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeOption {
    pub mode: CameraMode,
    pub label: &'static str,
    pub icon: Icon,
    pub tooltip: &'static str,
}

pub const MODES: &[ModeOption] = &[
    ModeOption { mode: CameraMode::Map, label: MAP, icon: Icon::Map, tooltip: MAP_TOOLTIP },
    ModeOption { mode: CameraMode::Fly, label: FLY, icon: Icon::Plane, tooltip: FLY_TOOLTIP },
    ModeOption { mode: CameraMode::Walk, label: WALK, icon: Icon::Walk, tooltip: WALK_TOOLTIP },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Yes,
    Partial,
    No,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewerRoute {
    pub id: &'static str,
    pub name: &'static str,
    pub in_code: Reach,
    pub pointer: Reach,
    pub keyboard_or_reader: Reach,
    pub notes: &'static str,
}

pub const VIEWER_ROUTES: &[ViewerRoute] = &[
    ViewerRoute {
        id: "land-combat",
        name: "Land combat window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a land-combat bubble (MapHit::Combat -> Selection::Land); drawn as custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "naval-combat",
        name: "Naval combat window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a live naval-combat bubble (MapHit::Combat -> Selection::Naval); drawn as custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "naval-result",
        name: "Naval battle result window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a naval-result icon (MapHit::Combat -> Selection::NavalResult); drawn as custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "air-region",
        name: "Air combat region window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking an air region in Strategic Air mode or an air-mission open-region hit (Selection::AirRegion); custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "naval-region",
        name: "Naval region window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a sea zone in Strategic Navy mode (Selection::NavalRegion); custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "state-window",
        name: "State window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a land province in state-eligible map modes (Selection::State); custom sprites with no AccessKit nodes; Escape closes once open.",
    },
    ViewerRoute {
        id: "raid-targets",
        name: "Raid targets detail overlay",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::No,
        notes: "Opened by clicking a raid offer bubble (MapHit::Raid -> Click::Raid); custom sprite overlay with no AccessKit nodes.",
    },
    ViewerRoute {
        id: "find-province",
        name: "Find province window",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::Partial,
        notes: "Opened by pointer on the picker Find button or by keyboard F while map is focused and interface visible; Escape closes; custom sprite layer with no AccessKit nodes.",
    },
    ViewerRoute {
        id: "minimap",
        name: "Minimap",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::Partial,
        notes: "Toggled by pointer on the minimap handle or by the game's minimap shortcut while map is focused; custom sprite layer with no AccessKit nodes.",
    },
    ViewerRoute {
        id: "map-mode-picker",
        name: "Map mode picker",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::Partial,
        notes: "Operated by pointer on mode/toggle buttons or by the game's map-mode shortcuts while map is focused; custom sprite layer with no AccessKit nodes.",
    },
    ViewerRoute {
        id: "O19",
        name: "Strategic Navy fleet chooser",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::Partial,
        notes: "Opened by right-clicking the map in Strategic Navy mode (Shift multi-selects; shows loading/country reasons). Once open, its egui menu rows are grafted into AccessKit under the Map region, but opening the menu itself has no keyboard shortcut.",
    },
    ViewerRoute {
        id: "free-camera-hud",
        name: "Free-camera HUD and controls card",
        in_code: Reach::Yes,
        pointer: Reach::Yes,
        keyboard_or_reader: Reach::Partial,
        notes: "Shown in Fly and Walk; F12 cycles modes, Escape frees pointer and reveals controls, H toggles the card; painted directly on egui painter with no AccessKit nodes.",
    },
];

fn segmented_group(ui: &mut Ui, kit: &Kit, label: &str, add: impl FnOnce(&mut Ui)) {
    kit.track().show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = kit.c.tab_gap;
        let inner = ui.horizontal(|ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(egui::accesskit::Role::Group);
                node.set_label(label);
            });
            add(ui);
        });
        inner.response
    });
}

fn segment(ui: &mut Ui, kit: &Kit, icon: Icon, label: &str, selected: bool, tooltip: &str) -> Response {
    let c = &kit.c;
    let ink_role = if selected { c.tab_selected_ink } else { c.tab_ink };
    let ink = kit.ink(ink_role);
    let galley = egui::WidgetText::from(kit.text(label, c.tab_font, ink_role)).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::FontSelection::Default);
    let icon_size = kit.tokens.type_scale.get(c.tab_font).size;
    let gap = kit.space(SpaceRole::Xs);
    let width = c.tab_pad_x + c.tab_pad_x + icon_size + gap + galley.size().x;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width.max(c.tab_height), c.tab_height), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, label));
    let radius = kit.radius(c.chip_radius);
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, radius, kit.ink(c.tab_selected_band));
    }
    if response.has_focus() {
        painter.rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let icon_rect = Rect::from_min_size(Pos2::new(rect.left() + c.tab_pad_x, rect.center().y - f32::midpoint(icon_size, 0.0)), Vec2::splat(icon_size));
    crate::icons::paint(painter, icon_rect, icon, ink);
    let text_pos = Pos2::new(icon_rect.right() + gap, rect.center().y - f32::midpoint(galley.size().y, 0.0));
    painter.galley(text_pos, galley, ink);
    response.on_hover_text(tooltip)
}

pub const MAP_SETTINGS: &str = "Map settings";
pub const FOG: &str = "Fog of war";
pub const FOG_HINT: &str = "For this campaign. Settings › Map sets it for every campaign.";

pub fn gear_id() -> egui::Id {
    egui::Id::new("map settings")
}

pub fn gear(ui: &mut Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    let Some((recording, _)) = app.campaigns().shown() else { return };
    let id = gear_id();
    let open = crate::components::popover_is_open(ui.ctx(), id);
    let trigger = segment(ui, kit, Icon::Settings, MAP_SETTINGS, open, MAP_SETTINGS);
    if trigger.clicked() {
        crate::components::popover_toggle(ui.ctx(), id, Some(trigger.id));
    }
    if !crate::components::popover_is_open(ui.ctx(), id) {
        return;
    }
    let held = app.notes().value().of(&recording.id).map(|notes| notes.map.clone()).unwrap_or_default();
    let mut fog = app.map_toggles(MapSurface::Page).fog;
    let config = crate::components::PopoverConfig::new(id, crate::components::AnchorRect::of(trigger.rect), MAP_SETTINGS)
        .align(crate::components::PopoverAlign::End)
        .opener(crate::components::popover_opener(ui.ctx(), id));
    crate::components::popover(ui.ctx(), kit, config, |ui, _| {
        crate::components::heading(ui, kit, MAP_SETTINGS);
        ui.horizontal(|ui| {
            ui.label(kit.text(FOG, kit.c.button_font, kit.c.overlay_ink));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if crate::components::switch(ui, kit, &mut fog, FOG).changed() {
                    acts.push(Act::app(AppEvent::Note(NoteEdit::Map(recording.id.clone(), MapToggles { fog: Some(fog), ..held }))));
                }
            });
        });
        ui.label(kit.text(FOG_HINT, scene_style::TypeRole::Label, kit.c.quiet_ink));
    });
}

pub fn camera(ui: &mut Ui, kit: &Kit, camera: &Camera, acts: &mut Vec<Act>) {
    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = kit.c.button_gap;
        segmented_group(ui, kit, CAMERA, |ui| {
            for option in MODES {
                let selected = camera.mode == option.mode;
                if segment(ui, kit, option.icon, option.label, selected, option.tooltip).clicked() && !selected {
                    acts.push(Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_mode(option.mode)))));
                }
            }
        });
        if camera.mode != CameraMode::Map {
            segmented_group(ui, kit, CAMERA_OVERLAYS, |ui| {
                if segment(ui, kit, Icon::Eye, OVERLAYS, camera.overlays, OVERLAYS_TOOLTIP).clicked() {
                    acts.push(Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(camera.with_overlays(!camera.overlays)))));
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::{Action, ActionRequest, NodeId, Role, Toggled, TreeId, TreeUpdate};
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

    fn test_kit() -> (egui::Context, Kit) {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&tokens, &styles, false));
        ctx.enable_accesskit();
        (ctx, Kit::new(&tokens, &styles, false))
    }

    fn run(ctx: &egui::Context, kit: &Kit, state: &Camera, events: Vec<egui::Event>) -> (TreeUpdate, Vec<Act>) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 60.0))),
            events,
            ..Default::default()
        };
        let mut acts = Vec::new();
        let mut output = ctx.run_ui(raw, |ui| {
            egui::Panel::top("camera test").show(ui, |ui| camera(ui, kit, state, &mut acts));
        });
        output.textures_delta.clear();
        (output.platform_output.accesskit_update.expect("accesskit enabled"), acts)
    }

    fn find_button<'a>(update: &'a TreeUpdate, label: &str) -> Option<(NodeId, &'a egui::accesskit::Node)> {
        update.nodes.iter().find(|(_, node)| node.role() == Role::Button && node.label() == Some(label)).map(|(id, node)| (*id, node))
    }

    fn click_request(target_node: NodeId) -> egui::Event {
        egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node,
            data: None,
        })
    }

    #[test]
    fn camera_control_exposes_modes_hides_overlays_in_map_and_emits_camera_events() {
        let (ctx, kit) = test_kit();
        let initial = Camera { mode: CameraMode::Map, overlays: false, aircraft: Some("fighter".into()) };
        let (update, acts) = run(&ctx, &kit, &initial, Vec::new());
        assert!(acts.is_empty());
        assert!(update.nodes.iter().any(|(_, node)| node.role() == Role::Group && node.label() == Some(CAMERA)));
        let (map_id, map_btn) = find_button(&update, MAP).expect("Map button");
        let (fly_id, fly_btn) = find_button(&update, FLY).expect("Fly button");
        let (walk_id, walk_btn) = find_button(&update, WALK).expect("Walk button");
        assert_eq!(map_btn.toggled(), Some(Toggled::True));
        assert_eq!(fly_btn.toggled(), Some(Toggled::False));
        assert_eq!(walk_btn.toggled(), Some(Toggled::False));
        assert!(find_button(&update, OVERLAYS).is_none(), "Overlays is hidden in Map mode");

        let (_, acts) = run(&ctx, &kit, &initial, vec![click_request(map_id)]);
        assert!(acts.is_empty(), "clicking the active mode emits nothing");

        let (_, acts) = run(&ctx, &kit, &initial, vec![click_request(fly_id)]);
        assert_eq!(acts, vec![Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(Camera { mode: CameraMode::Fly, overlays: false, aircraft: Some("fighter".into()) })))]);

        let flying = Camera { mode: CameraMode::Fly, overlays: false, aircraft: Some("fighter".into()) };
        let (update, _) = run(&ctx, &kit, &flying, Vec::new());
        let (overlays_id, overlays_btn) = find_button(&update, OVERLAYS).expect("Overlays shown in Fly");
        assert_eq!(overlays_btn.toggled(), Some(Toggled::False));
        assert!(update.nodes.iter().any(|(_, node)| node.role() == Role::Group && node.label() == Some(CAMERA_OVERLAYS)));

        let (_, acts) = run(&ctx, &kit, &flying, vec![click_request(overlays_id)]);
        assert_eq!(acts, vec![Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(Camera { mode: CameraMode::Fly, overlays: true, aircraft: Some("fighter".into()) })))]);

        let (_, acts) = run(&ctx, &kit, &flying, vec![click_request(walk_id)]);
        assert_eq!(acts, vec![Act::app(AppEvent::Map(MapSurface::Page, MapEvent::Camera(Camera { mode: CameraMode::Walk, overlays: false, aircraft: Some("fighter".into()) })))]);
    }

    #[test]
    fn route_list_covers_o19_and_every_viewer_window_with_unique_ids() {
        let mut ids = std::collections::BTreeSet::new();
        for route in VIEWER_ROUTES {
            assert!(ids.insert(route.id), "duplicate route id {}", route.id);
            assert!(!route.name.is_empty() && !route.notes.is_empty());
        }
        for required in ["land-combat", "naval-combat", "naval-result", "air-region", "naval-region", "state-window", "raid-targets", "O19"] {
            assert!(ids.contains(required), "route list must cover {required}");
        }
    }
}
