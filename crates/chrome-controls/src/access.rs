use egui::accesskit::{Action, Node, Role, Toggled};
use egui::{Id, Response, WidgetInfo, WidgetType};

use crate::state::{Availability, Toggle};

pub const DEGREES: f64 = 360.0;
pub const PERCENT: f64 = 100.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub value: f64,
    pub low: f64,
    pub high: f64,
    pub step: f64,
}

fn held(node: &mut Node, availability: Availability<'_>) {
    if let Some(reason) = availability.reason() {
        node.set_disabled();
        node.remove_action(Action::Click);
        node.remove_action(Action::Focus);
        node.remove_action(Action::Increment);
        node.remove_action(Action::Decrement);
        if !reason.is_empty() {
            node.set_description(reason);
        }
    }
}

pub fn toggle(response: &Response, label: &str, value: Toggle, availability: Availability<'_>) {
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, availability.open(), value == Toggle::On, label));
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Switch);
        node.set_toggled(match value {
            Toggle::On => Toggled::True,
            Toggle::Off => Toggled::False,
            Toggle::Unknown => Toggled::Mixed,
        });
        held(node, availability);
    });
}

pub fn adjustable(response: &Response, label: &str, range: Range, text: &str, availability: Availability<'_>) {
    response.widget_info(|| WidgetInfo::slider(availability.open(), range.value, label));
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_min_numeric_value(range.low);
        node.set_max_numeric_value(range.high);
        node.set_numeric_value_step(range.step);
        if !text.is_empty() {
            node.set_value(text);
        }
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
        held(node, availability);
    });
}

pub fn choice(response: &Response, label: &str, selected: bool, availability: Availability<'_>) {
    response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, availability.open(), selected, label));
    response.ctx.accesskit_node_builder(response.id, |node| held(node, availability));
}

pub fn tab(response: &Response, label: &str, selected: bool) {
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_role(Role::Tab);
        node.set_selected(selected);
    });
}

pub fn combo(response: &Response, label: &str, value: &str, expanded: bool, availability: Availability<'_>) {
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::ComboBox, availability.open(), label);
        info.current_text_value = Some(value.to_owned());
        info
    });
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_expanded(expanded);
        held(node, availability);
    });
}

pub fn disclosure(response: &Response, label: &str, expanded: bool) {
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    response.ctx.accesskit_node_builder(response.id, |node| node.set_expanded(expanded));
}

pub fn option(response: &Response, label: &str, chosen: bool, availability: Availability<'_>) {
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, availability.open(), label);
        info.selected = chosen.then_some(true);
        info
    });
    response.ctx.accesskit_node_builder(response.id, |node| held(node, availability));
}

pub fn button(response: &Response, label: &str, availability: Availability<'_>) {
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, availability.open(), label));
    response.ctx.accesskit_node_builder(response.id, |node| held(node, availability));
}

pub fn pressed(response: &Response, label: &str, pressed: bool, availability: Availability<'_>) {
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, availability.open(), label));
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_toggled(if pressed { Toggled::True } else { Toggled::False });
        held(node, availability);
    });
}

pub fn link(response: &Response, label: &str) {
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, label));
}

pub fn group(ctx: &egui::Context, id: Id, role: Role, label: &str) {
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(role);
        node.set_label(label);
    });
}

pub fn stepped(ctx: &egui::Context, id: Id) -> Option<i32> {
    let requested = |action| ctx.input(|input| input.has_accesskit_action_request(id, action));
    if requested(Action::Increment) {
        Some(1)
    } else if requested(Action::Decrement) {
        Some(-1)
    } else {
        None
    }
}
