
use eframe::egui;

pub(super) type Change = (egui::Pos2, Option<(egui::PointerButton, bool)>);

pub(super) fn changes(input: &egui::InputState) -> (Vec<Change>, Vec<egui::Modifiers>) {
    input
        .events
        .iter()
        .filter_map(|event| match event {
            egui::Event::PointerMoved(pos) => Some(((*pos, None), input.modifiers)),
            egui::Event::PointerButton {
                pos,
                button: button @ (egui::PointerButton::Primary | egui::PointerButton::Secondary),
                pressed,
                modifiers,
            } => Some(((*pos, Some((*button, *pressed))), *modifiers)),
            _ => None,
        })
        .unzip()
}
