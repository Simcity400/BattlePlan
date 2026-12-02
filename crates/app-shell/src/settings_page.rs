use std::collections::BTreeMap;
use std::path::PathBuf;

use app_state::app::{App, AppEvent, Location, Section};
use app_state::document::{Save, SaveEvent};
use app_state::settings::{ChartMotion, FrameRate, Motion, Scheme, Settings};
use scene_style::TypeRole;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Severity, Size};

pub const CHOOSE: &str = "Choose…";
pub const IMPORT_THEME: &str = "Import a theme…";
pub const EXPORT_THEME: &str = "Export";
pub const STORE_IMAGE: &str = "Use an image as the backdrop…";
pub const NEW_THEME: &str = "New theme";
pub const EDIT_THEME: &str = "Edit";
pub const SAVE_THEME: &str = "Save theme";
pub const CANCEL_THEME: &str = "Cancel editing";
pub const THEME_NAME: &str = "Theme name";
pub const BUILT_IN: &str = "BattlePlan";
pub const WORKING: &str = "Working on the file…";
pub const CANCEL_FILE: &str = "Stop";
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

pub const SECTIONS: &[(Section, &str)] = &[(Section::Folders, "Folders"), (Section::Appearance, "Appearance"), (Section::Graphics, "Map"), (Section::Diagnostics, DIAGNOSTICS)];

fn section_icon(section: Section) -> crate::icons::Icon {
    use crate::icons::Icon;
    match section {
        Section::Folders => Icon::Folder,
        Section::Appearance => Icon::Palette,
        Section::Graphics => Icon::Map,
        Section::Updates => Icon::Download,
        Section::Diagnostics => Icon::Monitor,
    }
}

pub fn nav(ui: &mut egui::Ui, kit: &Kit, app: &App, acts: &mut Vec<Act>) {
    if crate::chrome::nav_row(ui, kit, crate::icons::Icon::ChevronLeft, BACK, false).clicked() {
        acts.push(Act::app(AppEvent::Go(app.back())));
    }
    ui.add_space(kit.c.sidebar_pad);
    for &(section, label) in SECTIONS {
        if crate::chrome::nav_row(ui, kit, section_icon(section), label, app.location() == Location::Settings(section)).clicked() {
            acts.push(Act::app(AppEvent::Go(Location::Settings(section))));
        }
    }
}

fn change(acts: &mut Vec<Act>, next: Settings) {
    acts.push(Act::app(AppEvent::Settings(next)));
}

pub const NOT_BUILT: &str = "This section isn’t built in the native app yet.";

#[derive(Clone, Debug, Default)]
pub struct DraftRefused {
    pub dark: Option<String>,
    pub light: Option<String>,
}

pub const COPY: &str = "Copy";
pub const HELD_AT: &str = "Held at";
pub const DRAFT_REFUSED: &str = "These colours can’t be used yet";
pub const DIAGNOSTICS: &str = "Diagnostics";

pub fn page(ui: &mut egui::Ui, kit: &Kit, app: &App, section: Section, (diagnostics, draft_refused): (Option<&str>, &DraftRefused), drafts: &mut BTreeMap<Folder, String>, acts: &mut Vec<Act>) {
    let settings = app.settings().value();
    egui::ScrollArea::vertical().id_salt("settings").show(ui, |ui| {
        let pad = kit.c.page_pad_x.round().clamp(0.0, f32::from(i8::MAX)) as i8;
        egui::Frame::new().inner_margin(pad).show(ui, |ui| {
            ui.set_max_width(kit.c.page_width);
            if let Save::Failed { why, .. } = app.settings().state()
                && kit_ui::notice(ui, kit, Severity::Error, &format!("Couldn’t save your settings: {why}"), Some(crate::chrome::TRY_AGAIN))
            {
                acts.push(Act::app(AppEvent::SettingsWrite(SaveEvent::Retry)));
            }
            match section {
                Section::Folders => folders(ui, kit, settings, app.session(), drafts, acts),
                Section::Appearance => appearance(ui, kit, app, settings, draft_refused, acts),
                Section::Graphics => map(ui, kit, settings, acts),
                Section::Diagnostics => {
                    ui.horizontal(|ui| {
                        kit_ui::heading(ui, kit, DIAGNOSTICS);
                        if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, COPY).clicked() {
                            acts.push(Act::CopyDiagnostics);
                        }
                    });
                    let mut text = diagnostics.unwrap_or_default();
                    ui.add(egui::TextEdit::multiline(&mut text).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
                }
                Section::Updates => {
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

fn themes(ui: &mut egui::Ui, kit: &Kit, app: &App, settings: &Settings, draft_refused: &DraftRefused, acts: &mut Vec<Act>) {
    use app_state::files::Files;
    use app_state::settings::{ThemeEditor, ThemeEvent};
    kit_ui::heading(ui, kit, "Themes");
    let mut listed = vec![(app_state::settings::DEFAULT_THEME.to_owned(), BUILT_IN.to_owned())];
    listed.extend(settings.themes.iter().map(|theme| (theme.id.clone(), theme.name.clone())));
    let mut out = Vec::new();
    for (label, current, dark) in [("Dark scheme theme", &settings.appearance.dark_theme, true), ("Light scheme theme", &settings.appearance.light_theme, false)] {
        kit_ui::group(ui, kit, label);
        kit_ui::tabs(ui, kit, |ui| {
            for (id, name) in &listed {
                let tab = kit_ui::tab(ui, kit, current == id, name);
                tab.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, current == id, format!("{label}: {name}")));
                if tab.clicked() && current != id {
                    let mut next = settings.clone();
                    if dark {
                        next.appearance.dark_theme = id.clone();
                    } else {
                        next.appearance.light_theme = id.clone();
                    }
                    out.push(next);
                }
            }
        });
    }
    for next in out {
        change(acts, next);
    }
    for theme in &settings.themes {
        ui.horizontal(|ui| {
            ui.label(kit.text(&theme.name, TypeRole::Body, kit.c.quiet_ink));
            let edit = kit_ui::button(ui, kit, Kind::Quiet, Size::Small, EDIT_THEME);
            edit.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{EDIT_THEME} “{}”", theme.name)));
            if edit.clicked() {
                acts.push(Act::app(AppEvent::Theme(ThemeEvent::Begin { base: Some(theme.clone()), draft: theme.clone() })));
            }
            let export = kit_ui::button(ui, kit, Kind::Quiet, Size::Small, EXPORT_THEME);
            export.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{EXPORT_THEME} “{}”", theme.name)));
            if export.clicked() {
                acts.push(Act::PickExport(theme.clone()));
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, NEW_THEME).clicked() {
            let taken = |id: &str| settings.themes.iter().any(|theme| theme.id == id);
            let id = (1..).map(|at: u32| format!("theme-{at}")).find(|id| !taken(id)).unwrap_or_default();
            let draft = app_state::settings::Theme { id, name: NEW_THEME.into(), dark: crate::theme_file::starting(scene_style::Mode::Dark), light: crate::theme_file::starting(scene_style::Mode::Light) };
            acts.push(Act::app(AppEvent::Theme(ThemeEvent::Begin { base: None, draft })));
        }
        if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, IMPORT_THEME).clicked() {
            acts.push(Act::PickTheme);
        }
        if kit_ui::button(ui, kit, Kind::Secondary, Size::Small, STORE_IMAGE).clicked() {
            acts.push(Act::PickImage);
        }
    });
    match app.files().state() {
        Files::Idle => {}
        Files::Busy { .. } => {
            ui.horizontal(|ui| {
                ui.label(kit.text(WORKING, TypeRole::Body, kit.c.quiet_ink));
                if kit_ui::button(ui, kit, Kind::Quiet, Size::Small, CANCEL_FILE).clicked() {
                    acts.push(Act::app(AppEvent::Files(app_state::files::FilesEvent::Cancel)));
                }
            });
        }
        Files::Failed { why, .. } => {
            if kit_ui::notice(ui, kit, Severity::Error, why, Some(crate::chrome::DISMISS)) {
                acts.push(Act::app(AppEvent::Files(app_state::files::FilesEvent::Dismiss)));
            }
        }
    }
    if let ThemeEditor::Editing { draft, .. } = app.theme() {
        theme_editor(ui, kit, draft, draft_refused, acts);
    }
}

fn theme_editor(ui: &mut egui::Ui, kit: &Kit, draft: &app_state::settings::Theme, draft_refused: &DraftRefused, acts: &mut Vec<Act>) {
    use app_state::settings::ThemeEvent;
    kit.overlay().show(ui, |ui| {
        kit_ui::heading(ui, kit, &draft.name);
        let field = |ui: &mut egui::Ui, key: &str, label: &str, value: &str| -> Option<String> {
            let id = egui::Id::new(("theme", key));
            let mut text = crate::arrange::drafted(ui, id, value.to_owned());
            let response = kit_ui::field(ui, kit, &mut text, label, id);
            crate::arrange::keep(ui, id, &text);
            (response.lost_focus() && text != value).then_some(text)
        };
        kit_ui::group(ui, kit, THEME_NAME);
        if let Some(name) = field(ui, "name", THEME_NAME, &draft.name) {
            acts.push(Act::app(AppEvent::Theme(ThemeEvent::Edit(app_state::settings::Theme { name, ..draft.clone() }))));
        }
        for (mode, values, refused) in [("dark", &draft.dark, &draft_refused.dark), ("light", &draft.light, &draft_refused.light)] {
            if let Some(why) = refused {
                ui.label(kit.text(&format!("{DRAFT_REFUSED} ({mode}): {why}"), TypeRole::Body, kit.c.error_ink));
            }
            for key in crate::theme_file::KEYS {
                let label = format!("{key} ({mode})");
                kit_ui::group(ui, kit, &label);
                let value = values.get(key).cloned().unwrap_or_default();
                if let Some(text) = field(ui, &format!("{mode}.{key}"), &label, &value) {
                    let mut next = draft.clone();
                    let map = if mode == "dark" { &mut next.dark } else { &mut next.light };
                    map.insert(key.to_owned(), text);
                    acts.push(Act::app(AppEvent::Theme(ThemeEvent::Edit(next))));
                }
            }
        }
        ui.horizontal(|ui| {
            if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, SAVE_THEME).clicked() {
                acts.push(Act::app(AppEvent::Theme(ThemeEvent::Save)));
            }
            if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, CANCEL_THEME).clicked() {
                acts.push(Act::app(AppEvent::Theme(ThemeEvent::Cancel)));
            }
        });
    });
}

fn appearance(ui: &mut egui::Ui, kit: &Kit, app: &App, settings: &Settings, draft_refused: &DraftRefused, acts: &mut Vec<Act>) {
    themes(ui, kit, app, settings, draft_refused, acts);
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
    let rate_shown = if look.frame_rate == FrameRate::Uncapped { FrameRate::Sixty } else { look.frame_rate };
    choice(ui, kit, "Playback frame rate", rate_shown, &[(FrameRate::Thirty, "30"), (FrameRate::Sixty, "60"), (FrameRate::HundredTwenty, "120")], |rate| out.push(with(&|s| s.appearance.frame_rate = rate)));
    let used = &kit.tokens.appearance;
    for (label, value, range, set, held) in [
        ("Contrast", look.contrast, app_state::settings::CONTRAST, (|s: &mut Settings, v: f32| s.appearance.contrast = v) as fn(&mut Settings, f32), None),
        ("Glass", look.glass, app_state::settings::GLASS, |s, v| s.appearance.glass = v, Some(used.glass)),
        ("Chrome glass", look.chrome_glass, app_state::settings::CHROME_GLASS, |s, v| s.appearance.chrome_glass = v, Some(used.chrome_glass)),
        ("Corner radius", look.radius, app_state::settings::RADIUS, |s, v| s.appearance.radius = v, None),
    ] {
        let mut shown = value;
        if ui.add(egui::Slider::new(&mut shown, range).text(kit.text(label, TypeRole::Body, kit.c.button_ink))).changed() && shown != value {
            out.push(with(&|s| set(s, shown)));
        }
        if let Some(used) = held.filter(|used| format!("{used:.0}") != format!("{value:.0}")) {
            ui.label(kit.text(&format!("{HELD_AT} {used:.0} so text stays readable on this theme (set to {value:.0})"), TypeRole::Body, kit.c.quiet_ink));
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
        if ui.checkbox(&mut on, kit.text(label, TypeRole::Body, kit.c.button_ink)).changed() {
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
        if ui.add(egui::Slider::new(&mut shown, range).integer().text(kit.text(label, TypeRole::Body, kit.c.button_ink))).changed() && shown.round() as u16 != value {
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
                        acts.push(Act::app(AppEvent::Leaving(app_state::leaving::LeavingEvent::Save)));
                    }
                    if kit_ui::button(ui, kit, Kind::Danger, Size::Regular, prompt.discard).clicked() {
                        acts.push(Act::app(AppEvent::Leaving(app_state::leaving::LeavingEvent::Discard)));
                    }
                    if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, prompt.keep).clicked() {
                        acts.push(Act::app(AppEvent::Leaving(app_state::leaving::LeavingEvent::Stay)));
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
                    acts.push(Act::app(AppEvent::Leaving(app_state::leaving::LeavingEvent::Stay)));
                }
            });
        }
        app_state::leaving::Leaving::Staying | app_state::leaving::Leaving::Going { .. } => {}
    }
}
