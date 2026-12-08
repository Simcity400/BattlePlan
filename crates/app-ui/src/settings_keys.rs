use app_state::app::{App, AppEvent, Location, Section};
use app_state::keys::{self, Action, Bound, Chord, Keymap, Overrides, ACTIONS};
use app_state::settings::Settings;
use scene_style::{ColourRole, SpaceRole, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Availability, Kind, Size};
use crate::icons::Icon;
use crate::menu::build::{self, Height};
use crate::menu::{Kind as Mark, Menu};

pub const FIND: &str = "Find An Action Or Key";
pub const NO_MATCH: &str = "No matching actions.";
pub const RESET_ALL: &str = "Reset All";
pub const NOTHING_CHANGED: &str = "Nothing Changed";
pub const PRESS_KEYS: &str = "Press Keys";
pub const NONE: &str = "None";
pub const NOT_READ: &str = "Not Read";
pub const OR: &str = "or";
pub const CANCEL: &str = "Cancel";
pub const MOVE_KEY: &str = "Move Key";
pub const RESET_TO_DEFAULT: &str = "Reset To Default";
pub const RESET_TO_GAME_DEFAULT: &str = "Reset To Game Default";
pub const ADD_KEY: &str = "Add A Key";

pub fn count(shown: usize) -> String {
    if shown == 1 { "1 Action".to_owned() } else { format!("{shown} Actions") }
}

pub fn changed_count(count: usize) -> String {
    format!("{count} Changed")
}

pub fn reset_all_title(count: usize) -> String {
    if count == 1 { "Reset 1 changed key?".to_owned() } else { format!("Reset all {count} changed keys?") }
}

pub fn path(action: Action) -> String {
    format!("{} › {}", action.section().label(), action.label())
}

pub fn change_name(action: Action, chord: Option<Chord>) -> String {
    match chord {
        Some(chord) => format!("Change {}, {chord}", action.label()),
        None => format!("Change {}, {NONE}", action.label()),
    }
}

pub fn outside_tip(winner: Action, other: Action) -> String {
    format!("Also {}. {} Wins.", other.label(), winner.label())
}

pub fn reset_tip(action: Action, default: &Bound) -> String {
    let lead = if action.from_game() { RESET_TO_GAME_DEFAULT } else { RESET_TO_DEFAULT };
    match default.chords() {
        [] => lead.to_owned(),
        chords => format!("{lead} {}", keys::chord_text(chords)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recording {
    pub action: Action,
    pub slot: usize,
    pub refused: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    pub action: Action,
    pub chords: Vec<Chord>,
    pub from: Action,
    pub chord: Chord,
}

fn recording_key() -> egui::Id {
    egui::Id::new("key bindings recording")
}

fn asking_key() -> egui::Id {
    egui::Id::new("key bindings asking")
}

fn query_key() -> egui::Id {
    egui::Id::new("key bindings query")
}

fn ask_id() -> egui::Id {
    egui::Id::new("key bindings move key")
}

fn reset_all_id() -> egui::Id {
    egui::Id::new("key bindings reset all")
}

fn field_id(action: Action) -> egui::Id {
    egui::Id::new(("key bindings field", action.id()))
}

fn row_id(action: Action) -> egui::Id {
    egui::Id::new(("key bindings row", action.id()))
}

pub fn recording(ctx: &egui::Context) -> Option<Recording> {
    ctx.data(|data| data.get_temp::<Recording>(recording_key()))
}

pub fn sync(ctx: &egui::Context, app: &App, acts: &mut Vec<Act>) {
    let on_page = app.location() == Location::Settings(Section::KeyBindings);
    if !on_page {
        ctx.data_mut(|data| data.remove::<Recording>(recording_key()));
    }
    let now = on_page && recording(ctx).is_some();
    if now != app.input().recording() {
        acts.push(Act::app(AppEvent::RecordingKey(now)));
    }
}

fn change(acts: &mut Vec<Act>, settings: &Settings, overrides: Overrides) {
    if overrides != settings.keys {
        let mut next = settings.clone();
        next.keys = overrides;
        acts.push(Act::app(AppEvent::Settings(next)));
    }
}

pub fn entries() -> &'static [crate::settings_page::SettingEntry] {
    static ENTRIES: std::sync::OnceLock<Vec<crate::settings_page::SettingEntry>> = std::sync::OnceLock::new();
    ENTRIES.get_or_init(|| ACTIONS.into_iter().map(|action| crate::settings_page::SettingEntry { id: action.id(), section: Section::KeyBindings, title: action.label(), keywords: action.section().label() }).collect())
}

pub enum Pressed {
    Chord(Chord),
    Refused(&'static str),
    Cancel,
    Tab,
}

pub fn pressed(events: &[egui::Event]) -> Option<Pressed> {
    events.iter().find_map(|event| {
        let egui::Event::Key { key, physical_key, pressed: true, repeat: false, modifiers } = event else { return None };
        let key = app_base::input::key_of(*key, *physical_key);
        let mods = app_base::input::mods(*modifiers);
        let plain = !mods.ctrl && !mods.alt && !mods.logo && !mods.shift;
        Some(match key {
            keys::Key::Escape if plain => Pressed::Cancel,
            keys::Key::Tab if plain => Pressed::Tab,
            _ => match keys::refused(key, mods) {
                Some(why) => Pressed::Refused(why),
                None => Pressed::Chord(Chord::of(key, mods)?),
            },
        })
    })
}

pub fn recorded(keymap: &Keymap, recording: Recording, chord: Chord) -> (Vec<Chord>, Option<Action>) {
    let mut chords = keymap.chords(recording.action).to_vec();
    if recording.slot < chords.len() {
        chords[recording.slot] = chord;
    } else {
        chords.push(chord);
    }
    let mut kept: Vec<Chord> = Vec::new();
    for held in chords {
        if !kept.contains(&held) {
            kept.push(held);
        }
    }
    kept.truncate(keys::MOST_CHORDS);
    (kept, keymap.holder(recording.action, chord))
}

pub fn page(m: &mut Menu<'_>, app: &App, settings: &Settings, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let ctx = m.ctx();
    let keymap = app.keymap();
    let game = app.game_keys();
    let mut query = ctx.data(|data| data.get_temp::<String>(query_key())).unwrap_or_default();
    let mut recording = recording(&ctx);
    let mut asking = ctx.data(|data| data.get_temp::<Asking>(asking_key()));
    if let Some(held) = recording {
        let events = ctx.input(|input| input.events.clone());
        match pressed(&events) {
            Some(Pressed::Cancel) => {
                m.scope.consume_escape();
                recording = None;
            }
            Some(Pressed::Tab) => recording = None,
            Some(Pressed::Refused(why)) => recording = Some(Recording { refused: Some(why), ..held }),
            Some(Pressed::Chord(chord)) => {
                let (chords, holder) = recorded(keymap, held, chord);
                match holder {
                    Some(from) => {
                        asking = Some(Asking { action: held.action, chords, from, chord });
                        kit_ui::popover_toggle(&ctx, ask_id(), Some(field_id(held.action)));
                    }
                    None => change(acts, settings, keys::set(&settings.keys, game, held.action, chords)),
                }
                recording = None;
            }
            None => {}
        }
    }
    let shown: Vec<Action> = ACTIONS.into_iter().filter(|action| keys::matches(*action, &query, keymap)).collect();
    let changed = keymap.changed_count();
    let toolbar = Style { size: taffy::Size { width: auto(), height: length(c.settings_section_head_height) }, align_items: AlignItems::CENTER, ..build::row(c.button_gap) };
    let mut reset_all = None;
    m.boxed(toolbar, |m| {
        m.boxed(build::grow(build::row(0.0)), |m| {
            let extras = crate::menu::controls::FieldExtras { icon: Some(Icon::Search), ..Default::default() };
            let field = m.field_with(egui::Id::new("key bindings find"), &mut query, FIND, FIND, extras);
            if (field.has_focus() || field.lost_focus()) && ctx.input(|input| input.key_pressed(egui::Key::Escape)) && !query.is_empty() {
                query.clear();
                m.scope.consume_escape();
            }
        });
        m.text(&count(shown.len()), TypeRole::Label, c.quiet_ink);
        let availability = if changed == 0 { Availability::Held(NOTHING_CHANGED) } else { Availability::Open };
        let button = m.button_held(reset_all_id().with("button"), Kind::Quiet, Size::Small, Some(Icon::Refresh), RESET_ALL, availability);
        reset_all = Some((button.clicked(), button));
    });
    if let Some((open, button)) = reset_all
        && crate::settings_page::confirm_from(m, reset_all_id(), &button, open && changed > 0, &reset_all_title(changed), RESET_ALL)
    {
        change(acts, settings, Overrides::new());
    }
    m.space(m.kit.space(SpaceRole::Md));
    if shown.is_empty() {
        m.boxed(Style { padding: build::pad(m.kit.space(SpaceRole::Xs), m.kit.space(SpaceRole::Sm)), ..build::column(0.0) }, |m| m.wrapped(NO_MATCH, TypeRole::Body, c.quiet_ink));
    }
    let mut start: Option<Recording> = None;
    let mut cleared: Option<(Action, usize)> = None;
    let mut reset: Option<Action> = None;
    for section in keys::Section::ALL {
        let rows: Vec<Action> = shown.iter().copied().filter(|action| action.section() == section).collect();
        if rows.is_empty() {
            continue;
        }
        let section_changed = ACTIONS.into_iter().filter(|action| action.section() == section && keymap.changed(*action)).count();
        let count = (section_changed > 0).then(|| changed_count(section_changed));
        crate::settings_page::section(m, section.label(), count.as_deref(), |_| {}, |m| {
            for (at, action) in rows.iter().enumerate() {
                let mode = match action { Action::Slot(slot) => app.slot_mode(*slot), _ => None };
                let out = row(m, keymap, *action, at == 0, (&query, mode), recording);
                start = start.or(out.start);
                cleared = cleared.or(out.cleared);
                reset = reset.or(out.reset.then_some(*action));
            }
        });
    }
    if let Some(started) = start {
        recording = Some(started);
        asking = None;
    }
    if let Some((action, slot)) = cleared {
        let mut chords = keymap.chords(action).to_vec();
        if slot < chords.len() {
            chords.remove(slot);
            change(acts, settings, keys::set(&settings.keys, game, action, chords));
        }
        recording = None;
    }
    if let Some(action) = reset {
        let default = keymap.defaulted(action).chords().to_vec();
        match default.iter().find_map(|chord| keymap.holder(action, *chord).map(|from| (from, *chord))) {
            Some((from, chord)) => {
                asking = Some(Asking { action, chords: default, from, chord });
                kit_ui::popover_toggle(&ctx, ask_id(), Some(row_id(action).with("reset")));
            }
            None => change(acts, settings, keys::reset(&settings.keys, action)),
        }
    }
    if let Some(question) = asking.clone() {
        match ask(m, &question) {
            Some(true) => {
                change(acts, settings, keys::moved(&settings.keys, game, keymap, question.action, question.chords.clone(), question.from, question.chord));
                asking = None;
            }
            Some(false) => asking = None,
            None => {}
        }
    }
    ctx.data_mut(|data| {
        match recording {
            Some(held) => drop(data.insert_temp(recording_key(), held)),
            None => data.remove::<Recording>(recording_key()),
        }
        match asking {
            Some(question) => drop(data.insert_temp(asking_key(), question)),
            None => data.remove::<Asking>(asking_key()),
        }
        if query.is_empty() {
            data.remove::<String>(query_key());
        } else {
            data.insert_temp(query_key(), query);
        }
    });
    if recording.is_some() {
        ctx.request_repaint();
    }
}

#[derive(Default)]
struct RowOut {
    start: Option<Recording>,
    cleared: Option<(Action, usize)>,
    reset: bool,
}

pub fn toward(m: &Menu<'_>, key: egui::Id, on: bool, motion: scene_style::Motion) -> f32 {
    let ctx = m.ctx();
    let (changed, before) = crate::menu::since(&ctx, key, &on);
    let progress = if before.is_some() { crate::menu::eased(&ctx, &m.kit, motion, changed) } else { 1.0 };
    if on { progress } else { 1.0 - progress }
}

pub fn settling<T: Clone + PartialEq + Send + Sync + 'static>(m: &Menu<'_>, key: egui::Id, value: &T, motion: scene_style::Motion) -> f32 {
    let ctx = m.ctx();
    let (changed, before) = crate::menu::since(&ctx, key, value);
    if before.is_some() { crate::menu::eased(&ctx, &m.kit, motion, changed) } else { 1.0 }
}

fn row(m: &mut Menu<'_>, keymap: &Keymap, action: Action, first: bool, (query, mode): (&str, Option<&str>), recording: Option<Recording>) -> RowOut {
    let c = m.kit.c;
    let mut out = RowOut::default();
    let hovered = m.prev_rect(row_id(action)).is_some_and(|rect| m.ctx().pointer_hover_pos().is_some_and(|at| rect.contains(at)));
    let shade = toward(m, row_id(action).with("hover"), hovered && recording.is_none(), m.kit.tokens.motion.hover);
    let ground = (shade > 0.0).then_some((c.row_hover_band, shade));
    crate::settings_page::settings_row_in(m, action.id(), first, Height::Tight, ground, |m| {
        let gap = m.kit.space(SpaceRole::Xs);
        let line = m.keyed(row_id(action), Style { align_items: AlignItems::CENTER, ..build::grow(build::row(gap)) }, Mark::Box);
        m.inside(line, |m| row_line(m, keymap, action, (query, mode), recording, hovered, &mut out));
    });
    out
}

fn row_line(m: &mut Menu<'_>, keymap: &Keymap, action: Action, (query, mode): (&str, Option<&str>), recording: Option<Recording>, hovered: bool, out: &mut RowOut) {
    let c = m.kit.c;
    let changed = keymap.changed(action);
    let marked = toward(m, row_id(action).with("changed"), changed, m.kit.tokens.motion.settle);
    let gap = m.kit.space(SpaceRole::Xs);
    m.boxed(Style { align_items: AlignItems::CENTER, ..build::grow(build::row(gap)) }, |m| {
        if changed || marked > 0.0 {
            let dot = c.campaign_dot_size;
            m.add(Style { size: taffy::Size { width: length(dot), height: length(dot) }, flex_shrink: 0.0, ..Default::default() }, Mark::Fill { role: ColourRole::Accent, radius: f32::midpoint(dot, 0.0), opacity: marked });
        }
        let named = row_id(action).with("label");
        let at = m.keyed(named, build::row(0.0), Mark::Box);
        m.inside(at, |m| label(m, action.label(), query));
        if let Some(mode) = mode {
            let response = m.interact(named, egui::Sense::hover());
            kit_ui::on_hover_tooltip(response, &m.kit, mode, false);
        }
        if changed {
            let tip = reset_tip(action, keymap.defaulted(action));
            out.reset = m.icon_button(row_id(action).with("reset"), Icon::Undo, &tip, false, Availability::Open).clicked();
        }
        m.filler();
    });
    if let Some((other, _)) = keymap.outside(action) {
        let winner = Keymap::winner(action, other);
        let tip = outside_tip(winner, if winner == action { other } else { action });
        let id = row_id(action).with("outside");
        let at = m.keyed(id, build::centred(build::fixed(c.catalogue_clear_size, c.catalogue_clear_size)), Mark::Box);
        m.inside(at, |m| m.icon(Icon::Alert, c.catalogue_clear_glyph_size, c.warning_ink, false));
        let response = m.interact(id, egui::Sense::hover());
        kit_ui::on_hover_tooltip(response, &m.kit, &tip, false);
    }
    keys_slot(m, keymap, action, query, recording, hovered, out);
}

fn label(m: &mut Menu<'_>, title: &str, query: &str) {
    let c = m.kit.c;
    let role = m.kit.row().label;
    match crate::settings_page::marked(title, query.trim()) {
        Some((from, to)) => {
            if from > 0 {
                m.text(&title[..from], role, c.overlay_ink);
            }
            m.text(&title[from..to], role, ColourRole::AccentInk);
            m.text(&title[to..], role, c.overlay_ink);
        }
        None => m.text(title, role, c.overlay_ink),
    }
}

fn keys_slot(m: &mut Menu<'_>, keymap: &Keymap, action: Action, query: &str, recording: Option<Recording>, hovered: bool, out: &mut RowOut) {
    let c = m.kit.c;
    let caps = chrome_controls::metrics::keycap(&c, chrome_controls::Density::Regular);
    let gap = caps.alternative_gap;
    let here = recording.is_some_and(|held| held.action == action);
    let field_in = toward(m, field_id(action).with("on"), here, m.kit.tokens.motion.hover);
    m.boxed(Style { flex_shrink: 0.0, align_items: AlignItems::CENTER, ..build::row(gap) }, |m| {
        if let Some(held) = recording.filter(|held| held.action == action) {
            let mods = app_base::input::mods(m.ctx().input(|input| input.modifiers));
            let parts: Vec<String> = [(mods.ctrl, "Ctrl"), (mods.shift, "Shift"), (mods.alt, "Alt")].into_iter().filter(|(on, _)| *on).map(|(_, name)| name.to_owned()).collect();
            let (field, clear) = m.key_field(field_id(action), &parts, PRESS_KEYS, held.refused, field_in);
            if !field.has_focus() {
                field.request_focus();
            }
            m.ctx().memory_mut(|memory| memory.set_focus_lock_filter(field.id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
            if clear {
                out.cleared = Some((action, held.slot));
            }
            return;
        }
        let bound = keymap.bound(action);
        let shown = settling(m, row_id(action).with("keys"), bound, m.kit.tokens.motion.settle).min(1.0 - field_in);
        match bound {
            Bound::NotRead(why) => {
                let id = row_id(action).with("not read");
                let at = m.keyed(id, build::row(0.0), Mark::Box);
                m.inside(at, |m| m.text(NOT_READ, TypeRole::Body, c.warning_ink));
                let response = m.interact(id, egui::Sense::hover());
                kit_ui::on_hover_tooltip(response, &m.kit, why, false);
            }
            Bound::Keys(chords) if chords.is_empty() => {
                let (response, ()) = m.hit(row_id(action).with("none"), crate::menu::Look::KeyGroup, egui::Sense::click(), build::row(0.0), |m, _| m.fading(NONE, TypeRole::Body, c.quiet_ink, shown));
                chrome_controls::access::button(&response, &change_name(action, None), Availability::Open);
                if response.clicked() {
                    out.start = Some(Recording { action, slot: 0, refused: None });
                }
            }
            Bound::Keys(chords) => {
                for (slot, chord) in chords.iter().enumerate() {
                    if slot > 0 {
                        m.text(OR, TypeRole::Label, c.quiet_ink);
                    }
                    let matched = if query.trim().is_empty() { Vec::new() } else { keys::matched_part(*chord, query.trim()) };
                    let response = m.key_group(row_id(action).with(("key", slot)), *chord, &change_name(action, Some(*chord)), &matched, shown);
                    if response.clicked() {
                        out.start = Some(Recording { action, slot, refused: None });
                    }
                }
                if chords.len() < keys::MOST_CHORDS && hovered {
                    let response = m.icon_button(row_id(action).with("add"), Icon::Plus, ADD_KEY, false, Availability::Open);
                    if response.clicked() {
                        out.start = Some(Recording { action, slot: chords.len(), refused: None });
                    }
                }
            }
        }
    });
}

fn ask(m: &mut Menu<'_>, question: &Asking) -> Option<bool> {
    let ctx = m.ctx();
    let id = ask_id();
    if !kit_ui::popover_is_open(&ctx, id) {
        return Some(false);
    }
    let anchor = m.prev_rect(field_id(question.action)).or_else(|| m.prev_rect(row_id(question.action))).unwrap_or(egui::Rect::NOTHING);
    let title = format!("Move {} here from {}?", question.chord, path(question.from));
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(anchor), &title).align(kit_ui::PopoverAlign::End).opener(kit_ui::popover_opener(&ctx, id));
    let mut answer = None;
    let out = crate::menu::popover(&ctx, &m.kit, config, |m| {
        let c = m.kit.c;
        let gap = m.kit.space(SpaceRole::Xs);
        m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), align_items: AlignItems::CENTER, ..build::row(gap) }, |m| {
            m.text("Move", TypeRole::Body, c.overlay_ink);
            m.keycaps(question.chord, chrome_controls::Density::Menu, &[]);
            m.text(&format!("here from {}?", path(question.from)), TypeRole::Body, c.overlay_ink);
        });
        m.buttons(|m| {
            m.filler();
            if m.button_as(id.with("cancel"), Kind::Secondary, Size::Small, None, CANCEL, true).clicked() {
                answer = Some(false);
                m.scope.close();
            }
            if m.button_as(id.with("move"), Kind::Primary, Size::Small, None, MOVE_KEY, true).clicked() {
                answer = Some(true);
                m.scope.close();
            }
        });
    });
    if out.closed {
        kit_ui::popover_close(&ctx, id, true);
        return Some(answer.unwrap_or(false));
    }
    answer
}
