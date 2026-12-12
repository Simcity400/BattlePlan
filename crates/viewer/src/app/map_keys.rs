use super::Viewer;
use crate::document::Document;
use eframe::egui;
use viewer_combat::{
    find_view::Control as FindControl,
    focus::{Act, Focus, Held, Key, Stop, Target},
    minimap::Control as MinimapControl,
    picker::{Control, Open},
    stack::Pane,
};

#[derive(Default)]
pub struct MapKeys {
    pub focus: Focus,
    pub stops: Vec<Stop>,
    pub ring: bool,
    pub queued: Vec<(Target, bool)>,
    announced: Option<String>,
    points: Option<(egui::Pos2, f32)>,
    names: Option<(usize, [u32; 2], Vec<(Control, String)>)>,
}

impl MapKeys {
    pub fn to_points(&self, rect: [f32; 4]) -> Option<egui::Rect> {
        let (origin, per) = self.points?;
        Some(egui::Rect::from_min_size(origin + egui::vec2(rect[0], rect[1]) * per, egui::vec2(rect[2], rect[3]) * per))
    }

    pub fn ring_rect(&self) -> Option<egui::Rect> {
        self.ring.then(|| self.focus.stop(&self.stops)).flatten().and_then(|stop| self.to_points(stop.rect))
    }

    pub fn holds(&self) -> bool {
        self.focus.focused().is_some()
    }
}

pub fn key_of(key: egui::Key, modifiers: egui::Modifiers) -> Option<Key> {
    if modifiers.ctrl || modifiers.alt || modifiers.mac_cmd {
        return None;
    }
    Some(match key {
        egui::Key::Tab if modifiers.shift => Key::BackTab,
        egui::Key::Tab => Key::Tab,
        egui::Key::F10 if modifiers.shift => Key::Secondary,
        _ if modifiers.shift => return None,
        egui::Key::ArrowDown | egui::Key::ArrowRight => Key::Next,
        egui::Key::ArrowUp | egui::Key::ArrowLeft => Key::Previous,
        egui::Key::Home => Key::First,
        egui::Key::End => Key::Last,
        egui::Key::Enter | egui::Key::Space => Key::Activate,
        egui::Key::Escape => Key::Escape,
        _ => return None,
    })
}

fn describe(node: &mut egui::accesskit::Node, stop: &Stop) {
    match &stop.held {
        Some(Held::Selected(selected)) => node.set_selected(*selected),
        Some(Held::Toggled(on)) => node.set_toggled(egui::accesskit::Toggled::from(*on)),
        Some(Held::Unavailable(why)) => {
            node.set_disabled();
            if !why.is_empty() {
                node.set_description(why.as_str());
            }
        }
        None => {}
    }
    if let Some(shortcut) = &stop.shortcut {
        node.set_keyboard_shortcut(shortcut.as_str());
    }
}

fn humane(path: &str) -> String {
    path.split('_')
        .filter(|word| !word.is_empty() && !matches!(*word, "button" | "toggle"))
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl Viewer {
    pub(crate) fn map_key(&mut self, key: egui::Key, modifiers: egui::Modifiers) -> bool {
        let Some(key) = key_of(key, modifiers) else {
            return false;
        };
        let field = Target::Picker(Control::Find(FindControl::Field));
        let typing = !self.picker.hidden && self.picker.find.typing();
        if typing {
            if !matches!(key, Key::Tab | Key::BackTab | Key::Escape) {
                return false;
            }
            if self.map_keys.focus.focused().is_none() {
                self.map_keys.focus.focus(Some(field.clone()));
            }
        }
        let (kept, act) = self.map_keys.focus.key(&self.map_keys.stops, key);
        self.map_keys.ring |= kept;
        if typing && self.map_keys.focus.focused() != Some(&field) {
            self.picker.find.field.focused = false;
        }
        match act {
            Some(Act::Press(target, secondary)) => self.map_keys.queued.push((target, secondary)),
            Some(Act::Close(pane)) => self.close_pane(pane),
            None => {}
        }
        kept
    }

    pub(crate) fn map_enter(&mut self, back: bool) {
        self.map_keys.focus.enter(&self.map_keys.stops, back);
        self.map_keys.ring = true;
    }

    fn close_pane(&mut self, pane: Pane) {
        match pane {
            Pane::Modes => self.picker.open = Open::None,
            Pane::Find => self.picker.find.close(),
            Pane::Window => self.combat.close(),
        }
    }

    pub(super) fn map_stops(&mut self, document: &Document, extent: [f32; 2], placed: &[viewer_combat::picker::Placed], window: &[viewer_combat::focus::WindowTarget], origin: egui::Pos2, per: f32) {
        let content = std::sync::Arc::as_ptr(&document.content) as usize;
        let size = extent.map(|value| value as u32);
        if !self.map_keys.names.as_ref().is_some_and(|(held, at, _)| *held == content && *at == size) {
            let localisation = &document.combat.localisation;
            let plain = |key: &[u8]| {
                localisation
                    .localise(key)
                    .ok()
                    .and_then(|text| content_reader_localisation::localisation::plain_text(&text).ok())
                    .map(|text| text.trim().to_owned())
                    .filter(|text| !text.is_empty())
            };
            let mut names: Vec<(Control, String)> = viewer_combat::picker::authored_names(&document.combat, extent)
                .unwrap_or_default()
                .into_iter()
                .map(|(control, key)| {
                    let name = match key {
                        Ok(key) => plain(&key).unwrap_or_else(|| String::from_utf8_lossy(&key).into_owned()),
                        Err(path) => humane(&path),
                    };
                    (control, name)
                })
                .collect();
            for (control, key) in [
                (Control::Minimap(MinimapControl::Handle), "SEND_MINIMAP_HANDLE_TITLE"),
                (Control::Minimap(MinimapControl::OffensivePing), "SEND_OFFENSIVE_PING_MINIMAP_TITLE"),
                (Control::Minimap(MinimapControl::DefensivePing), "SEND_DEFENSIVE_PING_MINIMAP_TITLE"),
            ] {
                if let Some(name) = plain(key.as_bytes()) {
                    names.retain(|(held, _)| *held != control);
                    names.push((control, name));
                }
            }
            self.map_keys.names = Some((content, size, names));
        }
        let authored = self.map_keys.names.as_ref().map(|(_, _, names)| names.as_slice()).unwrap_or_default();
        let results = self.picker.find.results();
        let (slots, modes) = self.picker.mode_names();
        let name = |control: &Control| -> String {
            match control {
                Control::Slot(slot) | Control::SlotEntry(slot) => slots.get(*slot).cloned(),
                Control::Entry(token) => modes.iter().find(|(held, _)| held == token).map(|(_, name)| name.clone()),
                Control::Find(FindControl::Result(index)) => results.get(*index).cloned(),
                Control::Find(FindControl::Field) => authored.iter().find(|(held, _)| *held == Control::FindView).map(|(_, name)| name.clone()),
                _ => authored.iter().find(|(held, _)| held == control).map(|(_, name)| name.clone()),
            }
            .unwrap_or_else(|| super::hover_report::describe(Some(control), None).unwrap_or_default())
        };
        self.map_keys.stops = viewer_combat::focus::order(placed, window, &self.picker.stack, name);
        let selected = self.map_mode.token();
        let toggles = self.picker_toggles();
        let four = self.head_rows.four_buttons(super::head_rows::head(super::live_of(&self.playhead_map)), document);
        let mut authored = viewer_combat::picker::shortcuts(&document.combat, extent, four, super::picker::DEFAULT_SLOTS.len()).unwrap_or_default();
        if let Ok(Some(text)) = viewer_combat::minimap::handle_shortcut(&document.combat, extent) {
            authored.push((Control::Minimap(MinimapControl::Handle), text));
        }
        let shortcut = |control: &Control| {
            let id = match control {
                Control::Minimap(MinimapControl::Handle) => Some(crate::keys::MINIMAP.to_owned()),
                control => super::picker::control_id(control),
            };
            match id.and_then(|id| self.keys.given(&id)) {
                Some(chords) => chords.first().map(|chord| chord.game.clone()),
                None => authored.iter().find(|(held, _)| held == control).map(|(_, text)| text.clone()),
            }
        };
        for stop in &mut self.map_keys.stops {
            if let Target::Picker(control) = &stop.target {
                stop.held = self.picker.held(control, &selected, toggles, stop.unavailable());
                stop.shortcut = shortcut(control);
            }
        }
        self.map_keys.announced = self.picker.mode_line(&selected);
        self.map_keys.points = Some((origin, per));
        self.map_keys.focus.settle(&self.map_keys.stops);
    }

    pub(super) fn map_access(&mut self, ctx: &egui::Context, canvas: egui::Id, mut child: impl FnMut(egui::Id, egui::Rect)) {
        use egui::accesskit::{Action, Role};
        let focused = self.map_keys.focus.focused().cloned();
        let mut active = None;
        let mut focus = None;
        let mut pressed = Vec::new();
        for stop in &self.map_keys.stops {
            let Some(bounds) = self.map_keys.to_points(stop.rect) else { continue };
            let id = canvas.with(("map control", format!("{:?}", stop.target)));
            child(id, bounds);
            let field = stop.target == Target::Picker(Control::Find(FindControl::Field));
            ctx.accesskit_node_builder(id, |node| {
                node.set_role(if field { Role::TextInput } else { Role::Button });
                node.set_label(stop.name.as_str());
                node.set_bounds(egui::accesskit::Rect { x0: f64::from(bounds.min.x), y0: f64::from(bounds.min.y), x1: f64::from(bounds.max.x), y1: f64::from(bounds.max.y) });
                describe(node, stop);
                node.add_action(Action::Click);
                node.add_action(Action::Focus);
                if matches!(stop.target, Target::Picker(Control::Slot(_))) {
                    node.add_action(Action::ShowContextMenu);
                }
            });
            if focused.as_ref() == Some(&stop.target) {
                active = Some(id);
            }
            let asked = |action| ctx.input(|input| input.has_accesskit_action_request(id, action));
            if stop.unavailable() {
                if asked(Action::Click) || asked(Action::Focus) {
                    focus = Some(stop.target.clone());
                }
            } else if asked(Action::Click) {
                pressed.push((stop.target.clone(), false));
            } else if asked(Action::ShowContextMenu) {
                pressed.push((stop.target.clone(), true));
            } else if asked(Action::Focus) {
                focus = Some(stop.target.clone());
            }
        }
        if let Some(active) = active {
            ctx.accesskit_node_builder(canvas, |node| node.set_active_descendant(active.accesskit_id()));
        }
        if let Some(line) = &self.map_keys.announced
            && let Some(bounds) = self.map_keys.stops.first().and_then(|stop| self.map_keys.to_points(stop.rect))
        {
            let id = canvas.with("map mode announcement");
            child(id, bounds);
            ctx.accesskit_node_builder(id, |node| {
                node.set_role(Role::Status);
                node.set_label(line.as_str());
                node.set_live(egui::accesskit::Live::Polite);
            });
        }
        if let Some(target) = focus {
            self.map_keys.focus.focus(Some(target));
            self.map_keys.ring = true;
        }
        for (target, secondary) in pressed {
            self.map_keys.focus.focus(Some(target.clone()));
            self.map_keys.queued.push((target, secondary));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_the_map_controls_answer_and_keys_they_leave_to_the_game() {
        let none = egui::Modifiers::NONE;
        assert_eq!(key_of(egui::Key::Tab, none), Some(Key::Tab));
        assert_eq!(key_of(egui::Key::Tab, egui::Modifiers::SHIFT), Some(Key::BackTab));
        assert_eq!(key_of(egui::Key::F10, egui::Modifiers::SHIFT), Some(Key::Secondary), "Shift+F10, which the context-menu key also sends, is a right click");
        assert_eq!(key_of(egui::Key::F10, none), None, "F10 stays the game's Factions shortcut");
        assert_eq!(key_of(egui::Key::F, egui::Modifiers::CTRL), None, "Ctrl+F stays the game's Find shortcut");
        assert_eq!(key_of(egui::Key::Space, none), Some(Key::Activate));
        assert_eq!(key_of(egui::Key::ArrowLeft, egui::Modifiers::SHIFT), None);
        assert_eq!(humane("button_allied_plans"), "Allied Plans");
        assert_eq!(humane("back_button"), "Back");
    }

    #[test]
    fn each_map_control_states_its_selection_toggle_or_why_it_is_unavailable_and_its_key() {
        use egui::accesskit::{Node, Role, Toggled};
        use viewer_combat::focus::{Group, Held};
        let stop = |target: Target, held: Option<Held>, shortcut: Option<&str>| Stop {
            target,
            rect: [0.0; 4],
            group: Group::Modes,
            pane: None,
            name: "Fixture".to_owned(),
            held,
            shortcut: shortcut.map(str::to_owned),
        };
        let node = |stop: &Stop| {
            let mut node = Node::new(Role::Button);
            describe(&mut node, stop);
            node
        };
        let selected = node(&stop(Target::Picker(Control::Slot(0)), Some(Held::Selected(true)), Some("F1")));
        assert_eq!(selected.is_selected(), Some(true));
        assert_eq!(selected.keyboard_shortcut(), Some("F1"));
        assert!(!selected.is_disabled());
        let other = node(&stop(Target::Picker(Control::Slot(1)), Some(Held::Selected(false)), None));
        assert_eq!(other.is_selected(), Some(false), "a mode slot not chosen says so");
        assert_eq!(other.keyboard_shortcut(), None);
        let on = node(&stop(Target::Picker(Control::Toggle("button_fog")), Some(Held::Toggled(true)), None));
        assert_eq!(on.toggled(), Some(Toggled::True));
        let off = node(&stop(Target::Picker(Control::Toggle("button_radar")), Some(Held::Toggled(false)), None));
        assert_eq!(off.toggled(), Some(Toggled::False));
        let unavailable = node(&stop(Target::Picker(Control::Slot(2)), Some(Held::Unavailable("Not in this recording".to_owned())), None));
        assert!(unavailable.is_disabled());
        assert_eq!(unavailable.description(), Some("Not in this recording"), "the picker's own reason");
        assert_eq!(unavailable.is_selected(), None);
        let close = node(&stop(Target::Window(viewer_combat::focus::CLOSE.to_owned()), None, Some("Escape")));
        assert_eq!(close.keyboard_shortcut(), Some("Escape"));
        assert_eq!((close.is_selected(), close.toggled(), close.is_disabled()), (None, None, false));
    }
}
