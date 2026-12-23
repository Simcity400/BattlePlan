mod advanced;
mod board;
mod command;
mod compare;
mod designs;
mod forces;
mod knowledge;
mod parts;
mod search;
mod side;
mod support;

use app_state::app::AppEvent;
use app_state::simulator::{Content, Panel, Simulator, SimulatorEvent, Tab};
use egui::Id;
use naval_setup::catalogue::Catalogue;
use naval_setup::report::Report;
use naval_setup::setup::Setup;
use naval_setup::wording;
use scene_style::{SpaceRole, TypeRole};
use taffy::prelude::*;

use crate::chrome::{Act, Shown};
use crate::components::{self as kit_ui, Availability, Kind, Kit, Size};
use crate::icons::Icon;
use crate::menu::build::Segments;
use crate::menu::{Menu, build};

pub use board::{COMPARE_THIS, NOBODY_LOOKING, NOT_DRAWN, PLAY, SEND_PATROLS, SOME_LEFT_OUT, START_IN_BATTLE, WHOLE_ENCOUNTER};
pub use compare::ALIKE;
pub use search::{FIND, FLEETS_TO_TRY, USE_FLEET};
pub use side::{ADD_ALLY, CHANGE_FLEET, STARTING_NAVIES};

pub const UNDO: &str = "Undo";
pub(crate) const REDO: &str = "Redo";
pub(crate) const NEW_BATTLE: &str = "New Battle";
pub const SAVED: &str = "Saved Battles";
pub const SAVE: &str = "Save";
pub const SHARE: &str = "Share";
pub const COPY_BATTLE: &str = "Copy Battle Code";
pub const PASTE_CODE: &str = "Paste A Code";
pub const USE_CODE: &str = "Use Code";
pub const BATTLE_NAME: &str = "Battle Name";
pub(crate) const NONE_SAVED: &str = "Battles you save appear here.";
pub const READING: &str = "Reading the game’s ships…";
pub(crate) const READING_FIRST: &str = "The first time takes longest.";
pub const RETRY: &str = "Try Again";
pub const COULD_NOT_READ: &str = "The Game’s Ships Could Not Be Read";
pub(crate) const COULD_NOT_FIGHT: &str = "The Battles Could Not Be Fought";
pub(crate) const OPEN_SETTINGS: &str = "Open Folder Settings";
pub const LOAD: &str = "Open";
pub const DELETE: &str = "Delete";
pub const RECORDED_BATTLES: &str = "Recorded Battles";
pub(crate) const FLEET_BATTLES: &str = "Fleet Battles";
pub(crate) const ALL_BATTLES: &str = "All Battles";
pub const BACK: &str = "Back To The Battle";
pub const NO_BATTLES: &str = "This recording has no naval battles.";

pub(crate) struct Desk<'a> {
    pub sim: &'a Simulator,
    pub catalogue: &'a Catalogue,
    pub setup: &'a Setup,
    pub names: [String; 2],
    pub playhead: Option<(u64, i32)>,
    pub stage: &'a app_base::ui_types::Stage,
    pub acts: &'a mut Vec<Act>,
}

impl<'a> Desk<'a> {
    pub fn send(&mut self, event: SimulatorEvent) {
        self.acts.push(Act::app(AppEvent::Simulator(event)));
    }

    pub fn change(&mut self, step: Option<Id>, change: impl FnOnce(&mut Setup)) {
        let mut setup = self.setup.clone();
        change(&mut setup);
        if setup != *self.setup {
            self.send(SimulatorEvent::Change { setup: Box::new(setup), step: step.map(|id| format!("{id:?}")) });
        }
    }

    pub fn list(&mut self) {
        if let Some((branch, hour)) = self.playhead
            && !self.sim.listing()
            && self.sim.recorded().is_none_or(|held| (held.branch, held.hour) != (branch, hour))
        {
            self.send(SimulatorEvent::List { branch, hour });
        }
    }

    pub fn report(&self) -> Option<&'a Report> {
        self.sim.run().report.as_deref()
    }

    pub fn country(&self, tag: &str) -> &'a str {
        self.catalogue.countries.iter().find(|country| country.tag == tag).map_or("", |country| country.name.as_str())
    }
}

pub(crate) fn stage() -> Id {
    Id::new("simulator battle window")
}

pub(crate) fn page(ui: &mut egui::Ui, kit: &Kit, shown: &Shown<'_>, acts: &mut Vec<Act>) {
    let area = ui.max_rect();
    if !area.is_positive() {
        return;
    }
    let sim = shown.app.simulator();
    crate::menu::host::page(ui.ctx(), kit, Id::new("simulator page"), area, |m| match sim.content() {
        Content::Unread | Content::Reading(_) => waiting(m),
        Content::Failed(why) => failed(m, why, acts),
        Content::Ready(catalogue) => {
            let names = [0, 1].map(|side: usize| wording::side_name(&sim.setup().sides[side], Some(catalogue)));
            let playhead = shown.app.sample().map(|sample| (sample.branch, sample.hour()));
            let mut desk = Desk { sim, catalogue, setup: sim.setup(), names, playhead, stage: shown.stage, acts };
            body(m, &mut desk, area.size());
        }
    });
}

fn centre(m: &mut Menu<'_>, add: impl FnOnce(&mut Menu<'_>)) {
    let gap = m.kit.space(SpaceRole::Md);
    let style = Style { align_items: AlignItems::CENTER, justify_content: JustifyContent::CENTER, ..build::grow(build::column(gap)) };
    m.boxed(style, add);
}

fn waiting(m: &mut Menu<'_>) {
    centre(m, |m| {
        parts::spinner(m);
        let ink = m.kit.c.quiet_ink;
        m.text(READING, TypeRole::Body, ink);
        parts::quiet(m, READING_FIRST);
    });
}

fn failed(m: &mut Menu<'_>, why: &str, acts: &mut Vec<Act>) {
    centre(m, |m| {
        let c = m.kit.c;
        let shown = chrome_controls::status::failure(COULD_NOT_READ, RETRY, why);
        let pressed = m.boxed(Style { max_size: taffy::Size { width: length(c.settings_path_width), height: auto() }, ..build::column(0.0) }, |m| m.status(Id::new("simulator unread"), &shown));
        if pressed == Some(kit_ui::Press::Action) {
            acts.push(Act::app(AppEvent::Simulator(SimulatorEvent::Retry)));
        }
        if m.button(Kind::Secondary, Size::Small, OPEN_SETTINGS).clicked() {
            acts.push(Act::app(AppEvent::Go(app_state::app::Location::Settings(app_state::app::Section::Folders))));
        }
    });
}

fn body(m: &mut Menu<'_>, desk: &mut Desk<'_>, size: egui::Vec2) {
    let c = m.kit.c;
    let pad = c.simulator_page_pad;
    toolbar(m, desk, size.x >= c.simulator_narrow_below);
    crate::settings_page::hairline(m, true);
    let height = (size.y - c.simulator_toolbar_height - m.kit.hairline() - pad - pad).max(0.0);
    let inner = egui::vec2((size.x - pad - pad).max(0.0), height);
    m.boxed(Style { padding: build::pad(pad, pad), size: taffy::Size { width: auto(), height: length(height + pad + pad) }, ..build::column(0.0) }, |m| match desk.sim.view().tab {
        Tab::Battle => battle(m, desk, inner),
        Tab::Search => search::tab(m, desk, inner),
        Tab::Compare => compare::tab(m, desk, inner),
        Tab::Advanced => advanced::tab(m, desk, inner),
    });
}

fn tool(m: &mut Menu<'_>, named: bool, id: Id, icon: Icon, label: &str, open: bool) -> egui::Response {
    let availability = if open { Availability::Open } else { Availability::Held("") };
    if named { m.button_held(id, Kind::Quiet, Size::Small, Some(icon), label, availability) } else { m.icon_button(id, icon, label, false, availability) }
}

fn toolbar(m: &mut Menu<'_>, desk: &mut Desk<'_>, named: bool) {
    let c = m.kit.c;
    let gap = m.kit.space(SpaceRole::Xs);
    let style = Style { size: taffy::Size { width: auto(), height: length(c.simulator_toolbar_height) }, padding: build::pad(c.simulator_page_pad, 0.0), flex_shrink: 0.0, ..build::row(m.kit.space(SpaceRole::Lg)) };
    m.boxed(style, |m| {
        let labels = Tab::ALL.map(|(_, label)| label);
        let current = Tab::ALL.iter().position(|(tab, _)| *tab == desk.sim.view().tab);
        let chosen = parts::segments(m, Id::new("simulator tabs"), &Segments::new(crate::chrome::NAVAL_SIMULATOR, &labels, current));
        if let Some(at) = chosen {
            desk.send(SimulatorEvent::Tab(Tab::ALL[at].0));
        }
        m.filler();
        progress(m, desk);
        m.boxed(Style { flex_shrink: 0.0, ..build::row(gap) }, |m| {
            if tool(m, false, Id::new("simulator undo"), Icon::Undo, UNDO, desk.sim.can_undo()).clicked() {
                desk.send(SimulatorEvent::Undo);
            }
            if tool(m, false, Id::new("simulator redo"), Icon::Redo, REDO, desk.sim.can_redo()).clicked() {
                desk.send(SimulatorEvent::Redo);
            }
            if tool(m, named, Id::new("simulator new"), Icon::Plus, NEW_BATTLE, true).clicked() {
                desk.send(SimulatorEvent::New);
            }
            if desk.playhead.is_some() {
                battles(m, desk, named);
            }
            saved(m, desk, named);
            share(m, desk, named);
        });
    });
}

fn progress(m: &mut Menu<'_>, desk: &mut Desk<'_>) {
    let ink = m.kit.c.quiet_ink;
    let run = desk.sim.run();
    let text = if desk.sim.sailing() {
        Some("Reading a navy…".to_owned())
    } else if desk.sim.running() {
        let fought = run.report.as_ref().filter(|_| !desk.sim.stale()).map_or(0, |report| report.battles);
        Some(if fought == 0 { "Fighting…".to_owned() } else { format!("{} battles fought…", wording::count(fought)) })
    } else {
        run.report.as_ref().map(|report| wording::steadiness(report.battles, report.margin))
    };
    if let Some(text) = text {
        if desk.sim.running() || desk.sim.sailing() {
            parts::spinner(m);
        }
        m.text(&text, TypeRole::Label, ink);
    }
}

fn battles(m: &mut Menu<'_>, desk: &mut Desk<'_>, named: bool) {
    let id = Id::new("simulator battles");
    let trigger = tool(m, named, id.with("trigger"), Icon::History, RECORDED_BATTLES, true);
    let width = m.kit.c.simulator_battles_width;
    parts::dropped(m, id, &trigger, (RECORDED_BATTLES, width), |m| {
        desk.list();
        let Some(recorded) = desk.sim.recorded() else {
            parts::spinner(m);
            return;
        };
        if recorded.battles.is_empty() {
            m.note(NO_BATTLES);
        }
        for gap in &recorded.battle_gaps {
            m.note(gap);
        }
        let fleets: Vec<usize> = (0..recorded.battles.len()).filter(|&at| recorded.battles[at].ships.iter().all(|ships| *ships > 0)).collect();
        let (ctx, every) = (m.ctx(), id.with("every"));
        let mut all = fleets.is_empty() || ctx.data(|data| data.get_temp::<bool>(every)).unwrap_or_default();
        if !fleets.is_empty()
            && let Some(at) = parts::segments(m, id.with("kind"), &Segments::new(RECORDED_BATTLES, &[FLEET_BATTLES, ALL_BATTLES], Some(usize::from(all))))
        {
            all = at > 0;
            ctx.data_mut(|data| data.insert_temp(every, all));
        }
        let row_height = m.kit.c.simulator_row_height;
        let most = m.kit.c.picker_height;
        let count = if all { recorded.battles.len() } else { fleets.len() };
        m.list(id.with(("list", all)), count, row_height, most, |m, row| {
            let at = if all { row } else { fleets[row] };
            let held = &recorded.battles[at];
            let names = [0, 1].map(|side: usize| held.sides[side].iter().map(|tag| desk.country(tag)).collect::<Vec<_>>().join(", "));
            let style = Style { size: taffy::Size { width: auto(), height: length(row_height) }, padding: build::pad(m.kit.menu.pad_x, 0.0), ..build::row(m.kit.menu.gap) };
            let state = build::RowState::default();
            let (response, ()) = m.menu_row(id.with(("battle", at)), &state, style, |m, _| {
                m.boxed(build::grow(build::column(0.0)), |m| {
                    m.label(&format!("{} against {}", names[0], names[1]), TypeRole::Body, m.kit.c.overlay_ink, false);
                    let date = widget_core::date::format_date_time(held.start_hour);
                    parts::quiet_label(m, &format!("{} · {date}", held.region));
                });
                m.boxed(Style { align_items: AlignItems::FLEX_END, flex_shrink: 0.0, ..build::column(0.0) }, |m| {
                    m.label(&format!("{} ships", wording::count(held.ships.iter().sum())), TypeRole::Body, m.kit.c.overlay_ink, false);
                    parts::quiet_label(m, &format!("{} sunk", wording::count(held.sunk.iter().sum())));
                });
            });
            chrome_controls::access::button(&response, &format!("{} against {}, {}", names[0], names[1], held.region), Availability::Open);
            if response.clicked() {
                desk.send(SimulatorEvent::TakeBattle { battle: at, hour: held.start_hour });
                m.scope.close();
            }
        });
    });
}

fn saved(m: &mut Menu<'_>, desk: &mut Desk<'_>, named: bool) {
    let id = Id::new("simulator saved");
    let trigger = tool(m, named, id.with("trigger"), Icon::Save, SAVED, true);
    let name_id = id.with("name");
    if trigger.clicked() {
        m.ctx().data_mut(|data| data.remove::<String>(name_id));
    }
    let width = m.kit.c.simulator_side_width;
    parts::dropped(m, id, &trigger, (SAVED, width), |m| {
        let ctx = m.ctx();
        let mut name = ctx.data(|data| data.get_temp::<String>(name_id)).unwrap_or_else(|| desk.setup.name.clone());
        m.row(m.kit.c.button_gap, |m| {
            let field = m.field(name_id.with("field"), &mut name, BATTLE_NAME, BATTLE_NAME, None);
            m.scope.autofocus(&field);
            let enter = field.lost_focus() && m.ctx().input(|input| input.key_pressed(egui::Key::Enter));
            if m.button(Kind::Primary, Size::Small, SAVE).clicked() || enter {
                desk.send(SimulatorEvent::Save(name.clone()));
            }
        });
        ctx.data_mut(|data| data.insert_temp(name_id, name));
        m.separator();
        let shelf = &desk.sim.shelf().value().saved;
        if shelf.is_empty() {
            m.note(NONE_SAVED);
        }
        let most = m.kit.c.picker_height;
        let entries: Vec<String> = shelf.iter().map(|held| held.name.clone()).collect();
        m.scroll(id.with("list"), most, |m| {
            for (at, name) in entries.iter().enumerate() {
                m.row(m.kit.menu.gap, |m| {
                    m.label(name, TypeRole::Body, m.kit.c.overlay_ink, false);
                    if m.button_as(id.with(("load", at)), Kind::Quiet, Size::Small, None, LOAD, true).clicked() {
                        desk.send(SimulatorEvent::Load(at));
                        m.scope.close();
                    }
                    if m.icon_button(id.with(("delete", at)), Icon::Trash, &format!("{DELETE} {name}"), true, Availability::Open).clicked() {
                        desk.send(SimulatorEvent::Delete(at));
                    }
                });
            }
        });
    });
}

fn share(m: &mut Menu<'_>, desk: &mut Desk<'_>, named: bool) {
    let id = Id::new("simulator share");
    let trigger = tool(m, named, id.with("trigger"), Icon::Upload, SHARE, true);
    let width = m.kit.c.simulator_side_width;
    parts::dropped(m, id, &trigger, (SHARE, width), |m| {
        if m.item(&kit_ui::MenuItem::new(COPY_BATTLE).icon(Icon::Copy)).clicked() {
            desk.send(SimulatorEvent::ShareBattle);
            m.scope.close();
        }
        for side in 0..2_u8 {
            let label = format!("Copy {} Fleet Code", desk.names[usize::from(side)]);
            if m.item(&kit_ui::MenuItem::new(&label).icon(Icon::Copy)).clicked() {
                desk.send(SimulatorEvent::ShareFleet(side));
                m.scope.close();
            }
        }
        m.separator();
        let code_id = id.with("code");
        let ctx = m.ctx();
        let mut code = ctx.data(|data| data.get_temp::<String>(code_id)).unwrap_or_default();
        m.row(m.kit.c.button_gap, |m| {
            m.field(code_id.with("field"), &mut code, PASTE_CODE, PASTE_CODE, None);
            if m.button_as(id.with("use"), Kind::Primary, Size::Small, None, USE_CODE, !code.trim().is_empty()).clicked() {
                desk.send(SimulatorEvent::Import(std::mem::take(&mut code)));
                m.scope.close();
            }
        });
        ctx.data_mut(|data| data.insert_temp(code_id, code));
    });
}

fn battle(m: &mut Menu<'_>, desk: &mut Desk<'_>, size: egui::Vec2) {
    let c = m.kit.c;
    let gap = c.simulator_gap;
    let panel = desk.sim.view().panel;
    let narrow = size.x < c.simulator_narrow_below;
    let side = c.simulator_side_width;
    let columns = if narrow { 1.0 } else { 1.0 + 1.0 };
    let middle = (size.x - (side + parts::between(m)) * columns - parts::rail(m)).max(0.0);
    let bar = Id::new("simulator conditions bar");
    let top = m.prev_rect(bar).map_or(0.0, |rect| rect.height()) + gap;
    let height = (size.y - top).max(0.0);
    m.keyed_box(bar, Style { flex_shrink: 0.0, ..build::column(0.0) }, |m| board::conditions(m, desk));
    m.space(gap);
    parts::columns(m, |m| {
        parts::railed_column(m, Id::new("simulator own side"), side, height, |m| {
            side::panel(m, desk, 0);
            if narrow {
                m.space(gap);
                side::panel(m, desk, 1);
            }
        });
        let shown = Id::new(("simulator middle", panel.map(|(side, panel)| (side, panel.label()))));
        parts::railed_column(m, shown, middle, height, |m| match panel {
            None => board::overview(m, desk, egui::vec2(middle, height)),
            Some((side, panel)) => editor(m, desk, usize::from(side), panel, middle),
        });
        if !narrow {
            parts::railed_column(m, Id::new("simulator enemy side"), side, height, |m| side::panel(m, desk, 1));
        }
    });
}

fn editor(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, panel: Panel, width: f32) {
    let gap = m.kit.c.simulator_gap;
    board::score(m, desk);
    m.space(gap);
    let title = format!("{} · {}", desk.names[side], panel.label());
    let mut close = false;
    parts::widget(m, side::icon(panel), &title, |m| close = m.button_as(Id::new("simulator editor close"), Kind::Secondary, Size::Small, Some(Icon::ChevronLeft), BACK, true).clicked(), |m| match panel {
        Panel::Forces => forces::edit(m, desk, side, width),
        Panel::Designs => designs::edit(m, desk, side, width),
        Panel::Research => knowledge::research(m, desk, side, width),
        Panel::Doctrine => knowledge::doctrine(m, desk, side, width),
        Panel::Spirits => knowledge::spirits(m, desk, side, width),
        Panel::Admiral => command::edit(m, desk, side, width),
        Panel::Planes => support::planes(m, desk, side),
        Panel::Situation => support::situation(m, desk, side),
    });
    if close {
        desk.send(SimulatorEvent::Panel(None));
    }
}
