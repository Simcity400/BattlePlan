use crate::record::{Record, Scene};
use app_ui::components::{self as ui_kit, EmptyState, Kit};
use chrome_controls::status::{self, Face, Hooks, Layout, Status, Tone};
use chrome_controls::update::Glyph;
use chrome_controls::{Availability, Button, Density, Kind, Size, Toggle, metrics, segmented, switch};
use egui::{Event, FontDefinitions, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Ui, Vec2, pos2, vec2};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use std::path::PathBuf;

pub const SCALES: [(f32, &str); 5] = [(1.0, "1"), (1.25, "1.25"), (1.5, "1.5"), (2.0, "2"), (0.9, "0.9")];

#[derive(Clone)]
pub enum Host {
    Window { style: egui::Style, theme: egui::Theme },
    Recorder { style: egui::Style, system: egui::Theme },
    Map,
}

impl Host {
    pub fn context(&self, definitions: &FontDefinitions) -> egui::Context {
        let ctx = egui::Context::default();
        match self {
            Host::Window { style, theme } => {
                ctx.set_fonts(definitions.clone());
                for one in [egui::Theme::Dark, egui::Theme::Light] {
                    ctx.set_style_of(one, style.clone());
                }
                ctx.set_theme(*theme);
            }
            Host::Recorder { style, .. } => {
                ctx.set_fonts(definitions.clone());
                ctx.set_global_style(style.clone());
            }
            Host::Map => ctx.set_theme(egui::Theme::Dark),
        }
        ctx
    }

    pub fn input(&self, size: Vec2, time: f64, scale: f32, events: Frame) -> RawInput {
        let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(time), focused: true, events, ..Default::default() };
        match self {
            Host::Window { .. } => {}
            Host::Recorder { system, .. } => raw.system_theme = Some(*system),
            Host::Map => raw.max_texture_side = Some(16384),
        }
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
        raw
    }
}

pub fn drawn(to: &mut Record, name: &str, fonts: &str, definitions: &FontDefinitions, scale: f32, ctx: &egui::Context, shapes: Vec<egui::epaint::ClippedShape>) {
    let options = ctx.fonts(|fonts| *fonts.options());
    to.scene(&Scene { name, fonts, definitions, scale, options, selection: ctx.global_style().visuals.selection, dithering: true }, shapes);
}

pub struct Look {
    pub kit: Kit,
    pub host: Host,
    pub styles: FamilyStyles,
    pub name: &'static str,
    pub fonts: &'static str,
    pub definitions: FontDefinitions,
}

fn look(name: &'static str, theme: &Theme, factor: f32, families: Option<&scene_text::Families>, fonts: &'static str) -> Look {
    let typography = scene_style::Typography { interface: factor, display: factor, diagnostics: factor, own: families.map_or([false; 5], |f| f.clone().map(|family| family.is_some())) };
    let tokens = Tokens::resolve(theme, Scale::ONE).typed(typography);
    let styles = tokens.styles();
    let definitions = match families {
        Some(families) => app_base::style::fonts_for(families, Some(&scene_text::Catalogue::bundled_shared())),
        None => app_base::style::fonts(),
    };
    let theme = if tokens.mode == Mode::Dark { egui::Theme::Dark } else { egui::Theme::Light };
    let host = Host::Window { style: app_base::style::egui_style(&tokens, &styles, false), theme };
    Look { kit: Kit::new(&tokens, &styles, false), host, styles, name, fonts, definitions }
}

pub fn looks() -> Vec<Look> {
    let own = |name: &str| Some(name.to_owned());
    let families: scene_text::Families = [own("Space Grotesk"), own("Fraunces"), own("Source Serif 4"), own("Space Mono"), own("IBM Plex Mono")];
    vec![
        look("dark", Theme::dark(), 1.0, None, "app"),
        look("light", Theme::light(), 1.0, None, "app"),
        look("large", Theme::dark(), 1.3, None, "app"),
        look("own", Theme::light(), 1.0, Some(&families), "app|Space_Grotesk|Fraunces|Source_Serif_4|Space_Mono|IBM_Plex_Mono"),
    ]
}

pub type Frame = Vec<Event>;

pub fn moved(to: Pos2) -> Event {
    Event::PointerMoved(to)
}

pub fn pressed(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

pub fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

pub struct Play<'a> {
    pub fonts: &'a str,
    pub definitions: &'a FontDefinitions,
    pub host: Host,
    pub size: Vec2,
    pub frames: Vec<Frame>,
}

pub fn play(to: &mut Record, name: &str, play: Play<'_>, mut draw: impl FnMut(&mut Ui)) {
    for (scale, said) in SCALES {
        let ctx = play.host.context(play.definitions);
        let mut last = Vec::new();
        for (at, events) in play.frames.iter().enumerate() {
            chrome_controls::focus::note_input(&ctx, events);
            let raw = play.host.input(play.size, 1.0 + at as f64 * 0.37, scale, events.clone());
            let mut output = ctx.run_ui(raw, |ui| draw(ui));
            output.textures_delta.clear();
            last = output.shapes;
        }
        drawn(to, &format!("{name} {said}"), play.fonts, play.definitions, scale, &ctx, last);
    }
}

impl Look {
    fn play(&self, to: &mut Record, name: &str, size: Vec2, frames: Vec<Frame>, draw: impl FnMut(&mut Ui)) {
        play(to, &format!("{} {name}", self.name), Play { fonts: self.fonts, definitions: &self.definitions, host: self.host.clone(), size, frames }, draw);
    }

    fn place_of(&self, words: &str, size: Vec2, mut draw: impl FnMut(&mut Ui)) -> Rect {
        let ctx = self.host.context(&self.definitions);
        let mut last = Vec::new();
        for at in 0..4 {
            let mut output = ctx.run_ui(self.host.input(size, 1.0 + f64::from(at), 1.0, Vec::new()), |ui| draw(ui));
            output.textures_delta.clear();
            last = output.shapes;
        }
        last.iter()
            .find_map(|one| match &one.shape {
                egui::Shape::Text(text) if text.galley.job.text.contains(words) => Some(text.galley.rect.translate(text.pos.to_vec2()).intersect(one.clip_rect)),
                _ => None,
            })
            .expect("the words are drawn")
    }
}

fn still(count: usize) -> Vec<Frame> {
    vec![Vec::new(); count]
}

const WORDS: [&str; 6] = ["Save", "Try Again", "Record Campaign", "Über alle Maßen", "Открыть папку", "→ 12,345 ♦"];

fn controls(to: &mut Record, look: &Look) {
    let (c, tokens) = (&look.styles.chrome, &look.kit.tokens);
    let buttons = |ui: &mut Ui| {
        for (at, kind) in [Kind::Primary, Kind::Secondary, Kind::Quiet, Kind::Danger, Kind::Link].into_iter().enumerate() {
            ui.horizontal(|ui| {
                for size in [Size::Regular, Size::Small] {
                    let label = WORDS[(at + usize::from(size == Size::Small)) % WORDS.len()];
                    chrome_controls::press(ui, c, tokens, Density::Regular, &Button::new(kind, size, label));
                    chrome_controls::press(ui, c, tokens, Density::Menu, &Button::new(kind, size, label).leading(app_ui::icons::Icon::ALL[at * 7]));
                    chrome_controls::press(ui, c, tokens, Density::Regular, &Button::new(kind, size, label).dot(scene_style::ColourRole::TextNegative).at_least(120.0));
                    chrome_controls::press(ui, c, tokens, Density::Regular, &Button::new(kind, size, label).held(Availability::Held("no")));
                }
            });
        }
    };
    let size = vec2(1100.0, 300.0);
    look.play(to, "buttons", size, still(2), buttons);
    for (name, at) in [("first", pos2(30.0, 14.0)), ("second", pos2(34.0, 50.0)), ("third", pos2(30.0, 92.0)), ("fourth", pos2(30.0, 128.0))] {
        look.play(to, &format!("buttons hovered {name}"), size, vec![vec![], vec![moved(at)], vec![moved(at)]], buttons);
        look.play(to, &format!("buttons pressed {name}"), size, vec![vec![], vec![moved(at)], vec![pressed(at, true)], vec![]], buttons);
    }
    for tabs in [1, 5, 9, 14, 20] {
        look.play(to, &format!("buttons focused {tabs}"), size, [vec![vec![]], vec![vec![key(Key::Tab, Modifiers::NONE)]; tabs], vec![vec![]]].concat(), buttons);
    }
    let icons = |ui: &mut Ui| {
        ui.horizontal_wrapped(|ui| {
            for icon in app_ui::icons::Icon::ALL {
                chrome_controls::icon_button(ui, c, tokens, metrics::icon_button(c, Density::Regular), *icon, "x", Availability::Open);
                chrome_controls::icon_button(ui, c, tokens, metrics::icon_button(c, Density::Menu), *icon, "x", Availability::Held("no"));
            }
        });
    };
    look.play(to, "icons", vec2(900.0, 900.0), still(2), icons);
    look.play(to, "icons hovered", vec2(900.0, 900.0), vec![vec![], vec![moved(pos2(20.0, 20.0))], vec![pressed(pos2(20.0, 20.0), true)], vec![]], icons);
    look.play(to, "caption", vec2(400.0, 100.0), vec![vec![], vec![moved(pos2(330.0, 10.0))], vec![]], |ui| {
        let width = metrics::caption(c).hit;
        for (at, (icon, close)) in [(app_ui::icons::Icon::Close, true), (app_ui::icons::Icon::WindowMinimise, false)].into_iter().enumerate() {
            let rect = Rect::from_min_size(pos2(300.0 - at as f32 * width, 0.0), vec2(width, 32.0));
            chrome_controls::caption(ui, c, tokens, rect, icon, "caption", close);
        }
        for (at, count) in [0, 3, 12, 99, 480].into_iter().enumerate() {
            chrome_controls::badge(ui, tokens, Rect::from_min_size(pos2(20.0 + at as f32 * 40.0, 50.0), Vec2::splat(24.0)), count);
        }
    });
    let choices = |ui: &mut Ui| {
        for (name, held) in [("open", false), ("held", true)] {
            let all = segmented::Choices { name, current: 1, options: &[(0, "Day"), (1, "Week"), (2, "Während des Krieges"), (3, "All")], availability: Availability::held_if(held, "no") };
            segmented::segmented(ui, c, tokens, Density::Regular, &all);
            segmented::segmented(ui, c, tokens, Density::Menu, &segmented::Choices { name: if held { "a" } else { "b" }, ..all });
        }
        for (at, value) in [Toggle::On, Toggle::Off, Toggle::Unknown].into_iter().enumerate() {
            switch::switch(ui, c, tokens, value, "switch", Availability::Open);
            switch::switch_row(ui, c, tokens, WORDS[at + 2], value, Availability::held_if(at == 1, "no"));
        }
        switch::switch_row(ui, c, tokens, &"Start with the game and then keep recording until the campaign ends ".repeat(4), Toggle::On, Availability::Open);
        let parts: Vec<String> = ["Ctrl", "Shift", "K", "↑", "F11"].map(str::to_owned).to_vec();
        for (at, density) in [Density::Regular, Density::Menu].into_iter().enumerate() {
            chrome_controls::keycap::paint(ui, c, tokens, density, 500.0, 300.0 + 30.0 * at as f32, &parts);
        }
    };
    look.play(to, "choices", vec2(520.0, 420.0), still(2), choices);
    for (name, at) in [("a", pos2(20.0, 20.0)), ("b", pos2(140.0, 20.0)), ("c", pos2(20.0, 160.0)), ("d", pos2(480.0, 190.0))] {
        look.play(to, &format!("choices hovered {name}"), vec2(520.0, 420.0), vec![vec![], vec![moved(at)], vec![]], choices);
    }
    for tabs in [1, 3, 9, 11, 13] {
        look.play(to, &format!("choices focused {tabs}"), vec2(520.0, 420.0), [vec![vec![]], vec![vec![key(Key::Tab, Modifiers::NONE)]; tabs], vec![vec![]]].concat(), choices);
    }
    look.play(to, "menu", vec2(400.0, 300.0), vec![vec![], vec![moved(pos2(180.0, 80.0))], vec![moved(pos2(180.0, 80.0))], vec![]], |ui| {
        let anchor = Rect::from_min_size(pos2(180.0, 30.0), vec2(30.0, 20.0));
        chrome_controls::menu::choices(ui.ctx(), c, tokens, egui::Id::new("menu"), anchor, &["Open in BattlePlan", "Show in Folder", "Discard…"]);
    });
}

const LONG: &str = "The recording “SPR 1936–1943 (Multiplayer)” can’t be opened, because the file ends in the middle of a section. Copy the details below and send them along with the file; nothing in it has been changed.";
const TRACE: &str = "error: section 0x1f at 1044380912: unexpected end\n    at recording::reader::open (C:/work/recording/src/reader.rs:211)\n\n    caused by: 失敗しました – код 0x80070026\n\tfinal line without an end";

fn boxes(to: &mut Record, look: &Look) {
    let theme = status::Theme { chrome: &look.kit.c, frame: &look.kit.frame, tokens: &look.kit.tokens };
    for (tone, name) in [(Tone::Quiet, "quiet"), (Tone::Busy, "busy"), (Tone::Warning, "warning"), (Tone::Error, "error")] {
        let all = [
            ("bare", Status::new(tone, "Opening Campaign")),
            ("full", Status::new(tone, "Map Couldn’t Open").quantity("1,204 of 5,113").action("Try Again").reason("Windows denied access.").details(TRACE)),
            ("long", Status::new(tone, LONG).reason(LONG).action("Copy")),
        ];
        for (said, status) in all {
            for (layout, form) in [(Layout::Plate, "plate"), (Layout::Inline, "inline")] {
                for size in [vec2(640.0, 480.0), vec2(280.0, 420.0)] {
                    let title = format!("status {name} {said} {form} {}", size.x);
                    look.play(to, &title, size, still(3), |ui| {
                        status::status(ui, theme, egui::Id::new("box"), &status, layout, &Hooks { face: Face::Warnings, ..Hooks::plain() });
                    });
                    look.play(to, &format!("{title} app"), size, still(3), |ui| {
                        ui_kit::status(ui, &look.kit, egui::Id::new("box"), &status, layout, said != "long");
                    });
                }
            }
        }
    }
    for layout in [Layout::Plate, Layout::Inline] {
        for wrap in [true, false] {
            let shown = Status::new(Tone::Error, "Map Couldn’t Open").reason("Not found.").details(TRACE);
            let size = vec2(560.0, 420.0);
            let opened = |ui: &mut Ui| {
                ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("box").with("status details open"), true));
                ui_kit::status(ui, &look.kit, egui::Id::new("box"), &shown, layout, wrap);
            };
            look.play(to, &format!("status open {layout:?} {wrap}"), size, still(4), opened);
            let details = look.place_of("caused by", size, opened);
            for (said, from, end) in [("some", vec2(60.0, 6.0), vec2(120.0, 40.0)), ("all", vec2(1.0, 2.0), details.size() - vec2(1.0, 2.0)), ("back", details.size() * 0.7, vec2(150.0, 10.0))] {
                let (from, end) = (details.min + from, details.min + end);
                let drag = vec![vec![moved(from)], vec![pressed(from, true)], vec![moved(from.lerp(end, 0.5))], vec![moved(end)], vec![pressed(end, false)], vec![]];
                look.play(to, &format!("status chosen {said} {layout:?} {wrap}"), size, [still(4), drag].concat(), opened);
            }
        }
    }
    let icon = app_ui::icons::Icon::ALL[3];
    for size in [vec2(900.0, 600.0), vec2(340.0, 420.0)] {
        for frames in [2, 9] {
            look.play(to, &format!("empty {} {frames}", size.x), size, still(frames), |ui| {
                ui_kit::empty_state(ui, &look.kit, egui::Id::new("empty"), EmptyState { icon, title: "No Campaign Open", action: Some((Some(icon), "Open Replay")) });
            });
            look.play(to, &format!("bare {} {frames}", size.x), size, still(frames), |ui| {
                ui_kit::bare_empty_state(ui, &look.kit, egui::Id::new("empty"), &EmptyState { icon, title: "This Page Is Empty", action: Some((None, "Add Widgets")) }, Some(LONG), Some((Some(icon), "Reset Page")));
            });
        }
    }
}

fn fields(to: &mut Record, look: &Look) {
    let typed = |text: &str| Event::Text(text.to_owned());
    let click = |at: Pos2| vec![vec![], vec![moved(at), pressed(at, true)], vec![pressed(at, false)]];
    let c = &look.kit.c;
    for (name, text) in [("empty", ""), ("short", "Spain 1936"), ("long", "A name that is much longer than the field it stands in, Жуков und 東京, so it scrolls along")] {
        for (action, events) in [
            ("still", vec![]),
            ("typed", vec![vec![typed("x")], vec![]]),
            ("end", vec![vec![key(Key::End, Modifiers::NONE)], vec![]]),
            ("home", vec![vec![key(Key::Home, Modifiers::NONE)], vec![]]),
        ] {
            let mut held = text.to_owned();
            look.play(to, &format!("field {name} {action}"), vec2(300.0, 60.0), [click(pos2(120.0, 20.0)), events].concat(), |ui| {
                ui_kit::field(ui, &look.kit, &mut held, "Campaign Name", egui::Id::new("field"));
            });
        }
        let mut held = text.to_owned();
        look.play(to, &format!("search {name}"), vec2(300.0, 60.0), still(2), |ui| {
            let shortcut = "Ctrl+K".parse::<app_state::keys::Chord>().ok();
            app_ui::chrome::search_field(ui, &look.kit, Rect::from_min_size(pos2(10.0, 12.0), vec2(270.0, 30.0)), &mut held, shortcut);
        });
        let mut held = text.to_owned();
        look.play(to, &format!("page name {name}"), vec2(300.0, 60.0), [click(pos2(60.0, 24.0)), vec![vec![]]].concat(), |ui| {
            let rect = Rect::from_min_size(pos2(10.0, 12.0), vec2(200.0, 28.0));
            let edit = egui::TextEdit::singleline(&mut held).id(egui::Id::new("page")).frame(egui::Frame::NONE).font(look.kit.font(c.nav_child_current_font));
            ui.put(rect, edit.text_color(look.kit.ink(c.row_ink)).margin(egui::Margin::ZERO).vertical_align(egui::Align::Center).desired_width(rect.width()));
        });
    }
    for text in ["Spain 1936", "Ä 東京 end"] {
        for (scale_text, from, to_char) in [("all", 0, text.chars().count()), ("part", 2, 5)] {
            let mut held = text.to_owned();
            let id = egui::Id::new("field");
            look.play(to, &format!("selected {scale_text} {}", text.len()), vec2(300.0, 60.0), still(4), |ui| {
                ui_kit::field(ui, &look.kit, &mut held, "Campaign Name", id).request_focus();
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(from), egui::text::CCursor::new(to_char))));
                    state.store(ui.ctx(), id);
                }
            });
        }
    }
}

fn app(greeting: bool, folders: bool) -> app_state::app::App {
    use app_state::app::{App, Start};
    use app_state::notice::Restored;
    let mut settings = app_state::settings::Settings::default();
    settings.review_folders = greeting;
    let path = |name: &str| folders.then(|| PathBuf::from(name));
    let start = Start {
        catalogue: Default::default(),
        pages: Restored::Missing,
        settings: Restored::Missing,
        session: Default::default(),
        set_aside: Default::default(),
        notes: Restored::Missing,
        updates_off: Some("test".into()),
        content_ready: true,
        launch: None,
        paths: app_state::settings::PathSyntax::Unix,
        grid: app_state::layout::GridMetrics { row: 48.0, gap: 8.0, least: 300.0 },
    };
    let _ = path("/games/steamapps/common/strategy");
    let (mut app, _) = App::new(start);
    app.step(app_state::app::AppEvent::Settings(settings));
    app
}

fn pages(to: &mut Record, look: &Look) {
    for greeting in [false, true] {
        let app = app(greeting, greeting);
        for size in [vec2(1000.0, 760.0), vec2(420.0, 600.0)] {
            for frames in [2, 9] {
                look.play(to, &format!("welcome {greeting} {} {frames}", size.x), size, still(frames), |ui| {
                    app_ui::welcome::show(ui, &look.kit, &app, "reference", &mut Vec::new());
                });
            }
        }
    }
    let (c, tokens) = (&look.styles.chrome, &look.kit.tokens);
    let glyphs = [Glyph::Check, Glyph::Checking, Glyph::Available, Glyph::Downloading(0), Glyph::Downloading(37), Glyph::Downloading(100), Glyph::Ready];
    for reduced in [false, true] {
        look.play(to, &format!("update button {reduced}"), vec2(500.0, 120.0), vec![vec![], vec![moved(pos2(130.0, 20.0))], vec![]], |ui| {
            for (row, failed) in [false, true].into_iter().enumerate() {
                for (at, glyph) in glyphs.into_iter().enumerate() {
                    let rect = Rect::from_min_size(pos2(12.0 + 56.0 * at as f32, 8.0 + 50.0 * row as f32), Vec2::splat(metrics::shell_icon_button(c).hit));
                    let shown = ui.put(rect, |ui: &mut Ui| chrome_controls::update::sidebar_button(ui, c, tokens, glyph, &format!("{glyph:?} {failed}"), Availability::held_if(at == 3, "no")));
                    let marks = chrome_controls::update::marks(c, &look.kit.frame, tokens, shown.rect, glyph, failed, 1.7, reduced);
                    ui.painter().extend(marks.shapes);
                    if let Some((rect, icon, ink)) = marks.badge {
                        chrome_controls::glyph::paint(ui.painter(), rect, icon, ink);
                    }
                }
            }
        });
    }
    let note = |version: &str, highlights: Option<Vec<(&str, &str)>>| app_state::update::ReleaseNote {
        version: version.into(),
        date: Some("2026-12-20T09:11:00Z".into()),
        changes: 14,
        more: Some(3),
        highlights: highlights.map(|all| all.into_iter().map(|(label, detail)| app_state::update::ReleaseHighlight { label: label.into(), detail: detail.into() }).collect()),
        pulls: vec![(2101, "Map: rivers keep their width when the camera tilts".into()), (2102, "Recorder: a campaign’s name is asked once".into())],
    };
    let notes = [note("v0.2.1", Some(vec![("Faster seeks.", "Dragging the timeline shows the exact hour in every frame, also right after opening."), ("Smaller files", "A recording of a whole war takes a tenth less room.")])), note("0.2.0", None)];
    for link in [false, true] {
        let at = pos2(28.0, 28.0);
        let mut frames = vec![vec![], vec![moved(at)], vec![moved(at)], vec![moved(at)], vec![]];
        if link {
            frames.extend([vec![moved(pos2(120.0, 200.0))], vec![moved(pos2(130.0, 230.0))], vec![]]);
        }
        look.play(to, &format!("release notes {link}"), vec2(560.0, 420.0), frames, |ui| {
            let button = ui.put(Rect::from_min_size(pos2(12.0, 12.0), Vec2::splat(32.0)), |ui: &mut Ui| chrome_controls::update::sidebar_button(ui, c, tokens, Glyph::Available, "Download Update 0.2.1", Availability::Open));
            app_ui::update_entry::release_popover(&button, &look.kit, "Update available", &notes);
        });
    }
    look.play(to, "arranging", vec2(900.0, 600.0), still(1), |ui| {
        let kit = &look.kit;
        let radius = kit.radius(scene_style::RadiusRole::Panel);
        for (at, active) in [(vec2(20.0, 20.0), false), (vec2(330.4, 20.7), true)] {
            ui.painter().add(app_ui::arrange::corner_mark(kit, Rect::from_min_size(at.to_pos2(), vec2(280.3, 170.6)), active));
        }
        app_ui::arrange::lifted(ui.painter(), kit, Rect::from_min_size(pos2(240.5, 260.25), vec2(300.0, 180.0)), Rect::from_min_size(pos2(200.0, 230.0), vec2(320.0, 190.0)), radius);
        for row in 0..12 {
            for column in 0..20 {
                ui.painter().circle_filled(pos2(5.0 + 44.7 * column as f32, 7.0 + 48.3 * row as f32), look.kit.c.dot_size, kit.faded(look.kit.c.dot_band, look.kit.c.dot_opacity));
            }
        }
        for ring in chrome_controls::focus::ring_shapes(tokens, Rect::from_min_size(pos2(600.5, 300.5), vec2(200.0, 100.0)), radius, true) {
            ui.painter().add(ring);
        }
    });
    for (held, hovered) in [(false, false), (true, false), (false, true)] {
        look.play(to, &format!("line {held} {hovered}"), vec2(800.0, 60.0), vec![vec![], vec![moved(pos2(412.3, 30.0))], vec![]], |ui| {
            let mut timeline = app_ui::frame::Timeline { extent: app_ui::frame::line::Extent { first: 0.0, last: 5000.0 }, position: 1234.0, drawn: 1234.0, gaps: vec![], loads: vec![(400.0, "a".into()), (4100.5, "b".into())], enabled: true, playing: false, dim: 0.0, key: 0, clock: false, trim: None, bands: vec![], framings: vec![] };
            timeline.position = 1734.0;
            let line = app_ui::overlay::Scrub { rect: Rect::from_min_size(pos2(20.0, 14.0), vec2(760.0, 32.0)), extent: timeline.extent, c: &look.styles.chrome };
            line.paint(ui, &look.kit, &timeline, 1734.0, hovered, held, !held && !hovered);
        });
    }
}

struct Shown {
    make: Box<dyn Fn() -> viewer_frame::map_frame::Frame>,
    failed: Option<(scene_style::Tokens, FamilyStyles)>,
}

impl viewer_frame::map_frame::Surface for Shown {
    fn turn(&mut self, _: &egui::Context, _: Rect, _: &mut dyn viewer_frame::map_frame::Lay) -> viewer_frame::map_frame::Shown<'_> {
        match &self.failed {
            Some(look) => viewer_frame::map_frame::Shown::Failed { title: "Map Couldn’t Open", error: LONG.to_owned(), look, reduced: false },
            None => viewer_frame::map_frame::Shown::Map(Box::new((self.make)())),
        }
    }
    fn finish(&mut self, _: &egui::Context, _: viewer_frame::map_frame::Ended) {}
}

fn map(to: &mut Record, look: &Look) {
    use viewer_frame::map_frame::{Card, Cover, Diagnostics, Frame, Hud, Key, Notices, Over, Picture, Pill, Row};
    let style = chrome_controls::style::Overlay::from_theme(&look.kit.tokens, &look.styles, false);
    let rows = |count: usize| (0..count).map(|at| Row { keys: vec![Key::Cap(["W", "Shift", "Mouse Wheel"][at % 3].into()), Key::Note("or".into()), Key::Cap("↑".into())], label: WORDS[at % WORDS.len()].into() }).collect::<Vec<_>>();
    let definitions = FontDefinitions::default();
    for (size, points) in [(vec2(1200.0, 700.0), 1.0), (vec2(420.0, 500.0), 1.0), (vec2(1200.0, 700.0), 1.3)] {
        for (name, hud) in [
            ("pill", Hud { marker: Some(pos2(200.4, 150.0)), pill: Some(Pill { text: "Click to land the camera".into(), warning: true, alpha: 0.6 }), card: None }),
            ("card", Hud { marker: None, pill: Some(Pill { text: LONG.into(), warning: false, alpha: 1.0 }), card: Some(Card { title: "Fly".into(), subtitle: "Messerschmitt Bf 109 with a name that is far too long for one line of this card".into(), metric: Some("412 km/h".into()), warn: true, rows: rows(7) }) }),
        ] {
            for (scale, said) in SCALES {
                let ctx = Host::Map.context(&definitions);
                let rect = Rect::from_min_size(Pos2::ZERO, size);
                let (style, hud) = (style, hud.clone());
                let mut surface = Shown {
                    failed: None,
                    make: Box::new(move || {
                        let mut frame = Frame::empty(rect, style);
                        frame.picture = Some(if points > 1.0 { Picture::Held(egui::TextureId::User(7)) } else { Picture::Map(egui::TextureId::User(7)) });
                        frame.corner = if size.x < 500.0 { 0.0 } else { 14.0 };
                        frame.drag_box = Some((Rect::from_min_size(pos2(40.2, 60.7), vec2(210.0, 95.5)), egui::Stroke::new(2.0 / scale, egui::Color32::WHITE)));
                        let diagnostics = Diagnostics { warned: vec![("Ships:".into(), "models of 3 classes are missing, others stand in for them".into())], software: Some("Drawn by the processor"), lines: vec!["Vulkan · NVIDIA".into()], warnings: vec!["No rivers".into(), LONG.into()], open: true };
                        frame.over = Some(Over { apart: None, points, notices: (points == 1.0).then_some(Notices { loading: false, diagnostics: Some(diagnostics) }), hud: Some(hud.clone()) });
                        frame.cover = (points > 1.0).then_some(Cover::Revealing { canvas: None, left: 0.35 });
                        frame
                    }),
                };
                let mut last = Vec::new();
                for at in 0..3 {
                    let mut output = viewer_frame::map_frame::run(&ctx, Host::Map.input(size, 1.0 + f64::from(at), scale, Vec::new()), &mut surface);
                    output.textures_delta.clear();
                    last = output.shapes;
                }
                drawn(to, &format!("{} map {name} {} {points} {said}", look.name, size.x), "map", &definitions, scale, &ctx, last);
            }
        }
    }
}

fn failed_map(to: &mut Record, look: &Look) {
    let definitions = FontDefinitions::default();
    let mut failed = Shown { failed: Some((look.kit.tokens.clone(), look.styles)), make: Box::new(|| unreachable!()) };
    for (scale, said) in SCALES {
        let ctx = Host::Map.context(&definitions);
        let mut last = Vec::new();
        for at in 0..3 {
            let mut output = viewer_frame::map_frame::run(&ctx, Host::Map.input(vec2(700.0, 400.0), 1.0 + f64::from(at), scale, Vec::new()), &mut failed);
            output.textures_delta.clear();
            last = output.shapes;
        }
        drawn(to, &format!("{} map failed {said}", look.name), "map", &definitions, scale, &ctx, last);
    }
}

fn banners(to: &mut Record) {
    let look = chrome_controls::style::ExportBanner::default();
    for (width, height) in [(640.0, 360.0), (1280.0, 720.0), (300.0, 900.0)] {
        for (said, text) in [("short", "No rivers."), ("long", LONG), ("several", "Models of 3 classes are missing.\nNo rivers.")] {
            let ctx = egui::Context::default();
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))), ..Default::default() };
            let mut output = viewer_frame::export_marks::paint(&ctx, raw, &viewer_frame::export_marks::Banner { look: &look, width, text });
            output.textures_delta.clear();
            let options = ctx.fonts(|fonts| *fonts.options());
            let scene = Scene { name: &format!("banner {said} {width}"), fonts: "map", definitions: &FontDefinitions::default(), scale: output.pixels_per_point, options, selection: ctx.global_style().visuals.selection, dithering: false };
            to.scene(&scene, output.shapes);
        }
    }
}

pub fn all(to: &mut Record, part: &str) {
    viewer_chrome::install();
    for look in &looks() {
        match part {
            "controls" => controls(to, look),
            "boxes" => boxes(to, look),
            "fields" => fields(to, look),
            "pages" => pages(to, look),
            "map" => {
                map(to, look);
                failed_map(to, look);
            }
            _ => panic!("no such part"),
        }
    }
    if part == "map" {
        banners(to);
    }
}
