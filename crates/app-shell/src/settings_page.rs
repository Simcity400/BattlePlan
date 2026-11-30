use std::collections::BTreeMap;
use std::path::PathBuf;

use app_state::app::{App, AppEvent, Location, Section};
use app_state::document::{Save, SaveEvent};
use app_state::settings::{ChartMotion, CountryColours, FrameRate, HeaderFlag, Motion, Scheme, Settings};
use scene_style::TypeRole;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Severity, Size};

pub const CHOOSE: &str = "Choose…";
pub const BACK: &str = "Back to the campaign";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Folder {
    Game,
    User,
    Recordings,
}

impl Folder {
    pub const ALL: &[Folder] = &[Folder::Game, Folder::User, Folder::Recordings];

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

pub const SECTIONS: &[(Section, &str)] = &[(Section::Folders, "Folders"), (Section::Appearance, "Appearance"), (Section::Graphics, "Map")];

pub fn nav(ui: &mut egui::Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    ui.add_space(kit.space(scene_style::SpaceRole::Sm));
    if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, BACK).clicked() {
        acts.push(Act::App(AppEvent::Go(Location::Map)));
    }
    ui.separator();
    kit_ui::group(ui, kit, "Settings");
    for &(section, label) in SECTIONS {
        if kit_ui::row(ui, kit, app.location() == Location::Settings(section), label).clicked() {
            acts.push(Act::App(AppEvent::Go(Location::Settings(section))));
        }
    }
}

fn change(acts: &mut Vec<Act>, next: Settings) {
    acts.push(Act::App(AppEvent::Settings(next)));
}

pub const NOT_BUILT: &str = "This section isn’t built in the native app yet.";

pub fn page(ui: &mut egui::Ui, kit: &Kit, app: &App, section: Section, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let settings = app.settings().value();
    egui::ScrollArea::vertical().id_salt("settings").show(ui, |ui| {
        egui::Frame::new().inner_margin(kit.c.modal_pad_x as i8).show(ui, |ui| {
            ui.set_max_width(kit.c.page_width);
            if let Save::Failed { why, .. } = app.settings().state()
                && kit_ui::notice(ui, kit, Severity::Error, &format!("Couldn’t save your settings: {why}"), Some(crate::chrome::TRY_AGAIN))
            {
                acts.push(Act::App(AppEvent::SettingsWrite(SaveEvent::Retry)));
            }
            match section {
                Section::Folders => folders(ui, kit, settings, app.session(), drafts, acts),
                Section::Appearance => appearance(ui, kit, settings, acts),
                Section::Graphics => map(ui, kit, settings, acts),
                Section::Updates | Section::Diagnostics => {
                    ui.label(kit.text(NOT_BUILT, TypeRole::Body, kit.c.quiet_ink));
                }
            }
        });
    });
}

pub fn for_this_session(path: &std::path::Path) -> String {
    format!("This session uses “{}”, given when BattlePlan was started. The folder saved here is used the next time.", path.display())
}

fn folders(ui: &mut egui::Ui, kit: &Kit, settings: &Settings, session: &app_state::settings::Folders, drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    kit_ui::heading(ui, kit, "Folders");
    for &folder in Folder::ALL {
        kit_ui::group(ui, kit, folder.label());
        let saved = folder.get(settings).map(|path| path.display().to_string()).unwrap_or_default();
        let id = egui::Id::new(("folder", folder));
        let focused = ui.memory(|memory| memory.has_focus(id));
        let draft = drafts.entry(folder).or_insert_with(|| saved.clone());
        if !focused && *draft != saved {
            *draft = saved.clone();
        }
        let response = kit_ui::field(ui, kit, draft, folder.label(), id);
        if response.lost_focus() && draft.trim() != saved {
            let typed = draft.trim();
            change(acts, folder.with(settings, (!typed.is_empty()).then(|| PathBuf::from(typed))));
        }
        if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, CHOOSE).on_hover_text(format!("Choose the {}", folder.label().to_lowercase())).clicked() {
            acts.push(Act::PickFolder(folder));
        }
        let given = match folder {
            Folder::Game => session.game.as_ref(),
            Folder::User => session.user.as_ref(),
            Folder::Recordings => session.recordings.as_ref(),
        };
        if let Some(path) = given {
            ui.label(kit.text(&for_this_session(path), TypeRole::Body, kit.c.quiet_ink));
        }
    }
}

fn choice<T: PartialEq + Copy>(ui: &mut egui::Ui, kit: &Kit, label: &str, current: T, options: &[(T, &str)], mut set: impl FnMut(T)) {
    kit_ui::group(ui, kit, label);
    kit_ui::tabs(ui, kit, |ui| {
        for (value, name) in options {
            if kit_ui::tab(ui, kit, current == *value, name).clicked() && current != *value {
                set(*value);
            }
        }
    });
}

fn appearance(ui: &mut egui::Ui, kit: &Kit, settings: &Settings, acts: &mut Vec<Act>) {
    kit_ui::heading(ui, kit, "Appearance");
    let look = &settings.appearance;
    let with = |edit: &dyn Fn(&mut Settings)| {
        let mut next = settings.clone();
        edit(&mut next);
        next
    };
    let mut out = Vec::new();
    choice(ui, kit, "Colour scheme", look.scheme, &[(Scheme::System, "System"), (Scheme::Light, "Light"), (Scheme::Dark, "Dark")], |scheme| out.push(with(&|s| s.appearance.scheme = scheme)));
    choice(ui, kit, "Motion", look.motion, &[(Motion::System, "System"), (Motion::Full, "Full"), (Motion::Reduced, "Reduced")], |motion| out.push(with(&|s| s.appearance.motion = motion)));
    choice(ui, kit, "Chart motion", look.chart_motion, &[(ChartMotion::Snappy, "Snappy"), (ChartMotion::Smooth, "Smooth"), (ChartMotion::Cinematic, "Cinematic")], |motion| out.push(with(&|s| s.appearance.chart_motion = motion)));
    choice(ui, kit, "Playback frame rate", look.frame_rate, &[(FrameRate::Thirty, "30"), (FrameRate::Sixty, "60"), (FrameRate::HundredTwenty, "120"), (FrameRate::Uncapped, "Uncapped")], |rate| out.push(with(&|s| s.appearance.frame_rate = rate)));
    choice(ui, kit, "Header flag", look.header_flag, &[(HeaderFlag::Native, "Native"), (HeaderFlag::Large, "Large")], |flag| out.push(with(&|s| s.appearance.header_flag = flag)));
    choice(ui, kit, "Country colours", look.country_colours, &[(CountryColours::Raw, "As recorded"), (CountryColours::Fixed, "Fixed")], |colours| out.push(with(&|s| s.appearance.country_colours = colours)));
    for (label, value, range, set) in [
        ("Contrast", look.contrast, app_state::settings::CONTRAST, (|s: &mut Settings, v: f32| s.appearance.contrast = v) as fn(&mut Settings, f32)),
        ("Glass", look.glass, app_state::settings::GLASS, |s, v| s.appearance.glass = v),
        ("Chrome glass", look.chrome_glass, app_state::settings::CHROME_GLASS, |s, v| s.appearance.chrome_glass = v),
        ("Corner radius", look.radius, app_state::settings::RADIUS, |s, v| s.appearance.radius = v),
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

fn map(ui: &mut egui::Ui, kit: &Kit, settings: &Settings, acts: &mut Vec<Act>) {
    kit_ui::heading(ui, kit, "Map");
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
    for (label, value, range, set) in [
        ("Interface scale %", map.interface_scale, app_state::settings::INTERFACE_SCALE, (|s: &mut Settings, v: u16| s.map.interface_scale = v) as fn(&mut Settings, u16)),
        ("Map interface scale %", map.map_scale, app_state::settings::MAP_SCALE, |s, v| s.map.map_scale = v),
    ] {
        let mut shown = f32::from(value);
        if ui.add(egui::Slider::new(&mut shown, range).integer().text(label)).changed() && shown.round() as u16 != value {
            let mut next = settings.clone();
            set(&mut next, shown.round() as u16);
            out.push(next);
        }
    }
    for next in out {
        change(acts, next);
    }
}

pub fn prompt(ctx: &egui::Context, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    match app.leaving() {
        app_state::leaving::Leaving::Asking { .. } => {
            let Some(prompt) = app.prompt() else { return };
            kit_ui::modal(ctx, kit, "leave prompt", |ui| {
                kit_ui::heading(ui, kit, prompt.title);
                ui.label(kit.text(&prompt.detail, TypeRole::Body, kit.c.overlay_quiet_ink));
                ui.horizontal_wrapped(|ui| {
                    if prompt.save && kit_ui::button(ui, kit, Kind::Primary, Size::Regular, "Save").clicked() {
                        acts.push(Act::App(AppEvent::Leaving(app_state::leaving::LeavingEvent::Save)));
                    }
                    if kit_ui::button(ui, kit, Kind::Danger, Size::Regular, prompt.discard).clicked() {
                        acts.push(Act::App(AppEvent::Leaving(app_state::leaving::LeavingEvent::Discard)));
                    }
                    if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, prompt.keep).clicked() {
                        acts.push(Act::App(AppEvent::Leaving(app_state::leaving::LeavingEvent::Stay)));
                    }
                });
            });
        }
        app_state::leaving::Leaving::Finishing { .. } => {
            let Some(prompt) = app.prompt() else { return };
            kit_ui::modal(ctx, kit, "leave finishing", |ui| {
                kit_ui::heading(ui, kit, prompt.title);
                ui.label(kit.text(&prompt.detail, TypeRole::Body, kit.c.overlay_quiet_ink));
                if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, prompt.keep).clicked() {
                    acts.push(Act::App(AppEvent::Leaving(app_state::leaving::LeavingEvent::Stay)));
                }
            });
        }
        app_state::leaving::Leaving::Staying | app_state::leaving::Leaving::Going { .. } => {}
    }
}
