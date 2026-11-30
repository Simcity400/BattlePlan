use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::PathBuf;

use app_state::app::{App, AppEvent, Location, Section};
use app_state::document::{Save, SaveEvent};
use app_state::settings::{ChartMotion, CountryColours, FrameRate, HeaderFlag, Motion, Scheme, Settings};
use egui::RichText;

use crate::chrome::Act;

pub const CONTRAST: RangeInclusive<f32> = 50.0..=100.0;
pub const GLASS: RangeInclusive<f32> = 40.0..=100.0;
pub const RADIUS: RangeInclusive<f32> = 0.0..=18.0;
pub const SCALES: RangeInclusive<u16> = 50..=300;
pub const CHOOSE: &str = "Choose…";
pub const BACK: &str = "Back to the campaign";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Folder {
    Game,
    User,
    Recordings,
}

impl Folder {
    pub const ALL: [Folder; 3] = [Folder::Game, Folder::User, Folder::Recordings];

    pub fn label(self) -> &'static str {
        match self {
            Folder::Game => "Game folder",
            Folder::User => "Paradox user folder",
            Folder::Recordings => "Recordings folder",
        }
    }

    pub fn get(self, settings: &Settings) -> Option<&PathBuf> {
        let folders = &settings.folders;
        match self {
            Folder::Game => folders.game.as_ref(),
            Folder::User => folders.user.as_ref(),
            Folder::Recordings => folders.recordings.as_ref(),
        }
    }

    pub fn with(self, settings: &Settings, path: Option<PathBuf>) -> Settings {
        let mut next = settings.clone();
        let folders = &mut next.folders;
        match self {
            Folder::Game => folders.game = path,
            Folder::User => folders.user = path,
            Folder::Recordings => folders.recordings = path,
        }
        next
    }
}

pub const SECTIONS: [(Section, &str); 3] = [(Section::Folders, "Folders"), (Section::Appearance, "Appearance"), (Section::Graphics, "Map")];

pub fn nav(ui: &mut egui::Ui, app: &App, acts: &mut Vec<Act>) {
    if ui.button(BACK).clicked() {
        acts.push(Act::App(AppEvent::Go(Location::Map)));
    }
    ui.separator();
    ui.label(RichText::new("Settings").small().weak());
    for (section, label) in SECTIONS {
        if ui.selectable_label(app.location() == Location::Settings(section), label).clicked() {
            acts.push(Act::App(AppEvent::Go(Location::Settings(section))));
        }
    }
}

fn change(acts: &mut Vec<Act>, next: Settings) {
    acts.push(Act::App(AppEvent::Settings(next)));
}

pub fn page(ui: &mut egui::Ui, app: &App, section: Section, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let settings = app.settings().value();
    egui::ScrollArea::vertical().id_salt("settings").show(ui, |ui| {
        if let Save::Failed { why, .. } = app.settings().state() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("Couldn’t save your settings: {why}")).color(ui.visuals().warn_fg_color));
                if ui.button(crate::chrome::TRY_AGAIN).clicked() {
                    acts.push(Act::App(AppEvent::SettingsWrite(SaveEvent::Retry)));
                }
            });
        }
        match section {
            Section::Folders => folders(ui, settings, drafts, acts),
            Section::Appearance => appearance(ui, settings, acts),
            Section::Graphics => map(ui, settings, acts),
            Section::Updates | Section::Diagnostics => {
                ui.label("This section isn’t built in the native app yet.");
            }
        }
    });
}

fn folders(ui: &mut egui::Ui, settings: &Settings, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    ui.heading("Folders");
    for folder in Folder::ALL {
        ui.label(folder.label());
        let saved = folder.get(settings).map(|path| path.display().to_string()).unwrap_or_default();
        let id = egui::Id::new(("folder", folder));
        let focused = ui.memory(|memory| memory.has_focus(id));
        let draft = drafts.entry(folder).or_insert_with(|| saved.clone());
        if !focused && *draft != saved {
            *draft = saved.clone();
        }
        ui.horizontal(|ui| {
            let response = ui.add(egui::TextEdit::singleline(draft).id(id).hint_text("Not chosen"));
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, folder.label()));
            let committed = response.lost_focus();
            if committed && draft.trim() != saved {
                let typed = draft.trim();
                change(acts, folder.with(settings, (!typed.is_empty()).then(|| PathBuf::from(typed))));
            }
            if ui.button(CHOOSE).on_hover_text(format!("Choose the {}", folder.label().to_lowercase())).clicked() {
                acts.push(Act::PickFolder(folder));
            }
        });
    }
}

fn choice<T: PartialEq + Copy>(ui: &mut egui::Ui, label: &str, current: T, options: &[(T, &str)], mut set: impl FnMut(T)) {
    ui.label(label);
    ui.horizontal(|ui| {
        for (value, name) in options {
            if ui.selectable_label(current == *value, *name).clicked() && current != *value {
                set(*value);
            }
        }
    });
}

fn appearance(ui: &mut egui::Ui, settings: &Settings, acts: &mut Vec<Act>) {
    ui.heading("Appearance");
    let look = &settings.appearance;
    let with = |edit: &dyn Fn(&mut Settings)| {
        let mut next = settings.clone();
        edit(&mut next);
        next
    };
    let mut out = Vec::new();
    choice(ui, "Colour scheme", look.scheme, &[(Scheme::System, "System"), (Scheme::Light, "Light"), (Scheme::Dark, "Dark")], |scheme| out.push(with(&|s| s.appearance.scheme = scheme)));
    choice(ui, "Motion", look.motion, &[(Motion::System, "System"), (Motion::Full, "Full"), (Motion::Reduced, "Reduced")], |motion| out.push(with(&|s| s.appearance.motion = motion)));
    choice(ui, "Chart motion", look.chart_motion, &[(ChartMotion::Snappy, "Snappy"), (ChartMotion::Smooth, "Smooth"), (ChartMotion::Cinematic, "Cinematic")], |motion| out.push(with(&|s| s.appearance.chart_motion = motion)));
    choice(ui, "Playback frame rate", look.frame_rate, &[(FrameRate::Thirty, "30"), (FrameRate::Sixty, "60"), (FrameRate::HundredTwenty, "120"), (FrameRate::Uncapped, "Uncapped")], |rate| out.push(with(&|s| s.appearance.frame_rate = rate)));
    choice(ui, "Header flag", look.header_flag, &[(HeaderFlag::Native, "Native"), (HeaderFlag::Large, "Large")], |flag| out.push(with(&|s| s.appearance.header_flag = flag)));
    choice(ui, "Country colours", look.country_colours, &[(CountryColours::Raw, "As recorded"), (CountryColours::Fixed, "Fixed")], |colours| out.push(with(&|s| s.appearance.country_colours = colours)));
    for (label, value, range, set) in [
        ("Contrast", look.contrast, CONTRAST, (|s: &mut Settings, v: f32| s.appearance.contrast = v) as fn(&mut Settings, f32)),
        ("Glass", look.glass, GLASS, |s, v| s.appearance.glass = v),
        ("Chrome glass", look.chrome_glass, GLASS, |s, v| s.appearance.chrome_glass = v),
        ("Corner radius", look.radius, RADIUS, |s, v| s.appearance.radius = v),
    ] {
        let mut shown = value;
        if ui.add(egui::Slider::new(&mut shown, range).text(label)).changed() && shown != value {
            out.push(with(&|s| set(s, shown)));
        }
    }
    for next in out {
        change(acts, next);
    }
}

fn map(ui: &mut egui::Ui, settings: &Settings, acts: &mut Vec<Act>) {
    ui.heading("Map");
    let map = &settings.map;
    let mut out = Vec::new();
    for (label, value, set) in [
        ("Vertical sync", map.vsync, (|s: &mut Settings, v: bool| s.map.vsync = v) as fn(&mut Settings, bool)),
        ("Fog of war", map.fog, |s, v| s.map.fog = v),
        ("Day and night", map.day_night, |s, v| s.map.day_night = v),
        ("Allied plans", map.allied_plans, |s, v| s.map.allied_plans = v),
        ("Diagnostics overlay", map.diagnostics, |s, v| s.map.diagnostics = v),
        ("Mute map audio", map.muted, |s, v| s.map.muted = v),
    ] {
        let mut on = value;
        if ui.checkbox(&mut on, label).changed() {
            let mut next = settings.clone();
            set(&mut next, on);
            out.push(next);
        }
    }
    for (label, value, set) in [
        ("Interface scale %", map.interface_scale, (|s: &mut Settings, v: u16| s.map.interface_scale = v) as fn(&mut Settings, u16)),
        ("Map interface scale %", map.map_scale, |s, v| s.map.map_scale = v),
    ] {
        let mut shown = value;
        if ui.add(egui::Slider::new(&mut shown, SCALES).text(label)).changed() && shown != value {
            let mut next = settings.clone();
            set(&mut next, shown);
            out.push(next);
        }
    }
    for next in out {
        change(acts, next);
    }
}

pub fn prompt(ctx: &egui::Context, app: &App, acts: &mut Vec<Act>) {
    match app.leaving() {
        app_state::leaving::Leaving::Asking { .. } => {
            let Some(prompt) = app.prompt() else { return };
            egui::Modal::new(egui::Id::new("leave prompt")).show(ctx, |ui| {
                ui.heading(prompt.title);
                ui.label(&prompt.detail);
                ui.horizontal(|ui| {
                    if prompt.save && ui.button("Save").clicked() {
                        acts.push(Act::App(AppEvent::Leaving(app_state::leaving::LeavingEvent::Save)));
                    }
                    if ui.button(prompt.discard).clicked() {
                        acts.push(Act::App(AppEvent::Leaving(app_state::leaving::LeavingEvent::Discard)));
                    }
                    if ui.button(prompt.keep).clicked() {
                        acts.push(Act::App(AppEvent::Leaving(app_state::leaving::LeavingEvent::Stay)));
                    }
                });
            });
        }
        app_state::leaving::Leaving::Finishing { .. } => {
            let Some(prompt) = app.prompt() else { return };
            egui::Modal::new(egui::Id::new("leave finishing")).show(ctx, |ui| {
                ui.heading(prompt.title);
                ui.label(&prompt.detail);
                if ui.button(prompt.keep).clicked() {
                    acts.push(Act::App(AppEvent::Leaving(app_state::leaving::LeavingEvent::Stay)));
                }
            });
        }
        app_state::leaving::Leaving::Staying | app_state::leaving::Leaving::Going { .. } => {}
    }
}
