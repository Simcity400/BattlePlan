use app_state::app::AppEvent;
use app_state::export::{ExportEvent, Tile};
use app_state::layout::{Change, PlacementId};
use egui::Id;
use scene_style::TypeRole;
use taffy::prelude::*;

use super::{Form, export, group};
use crate::arrange::CountryChooser;
use crate::chrome::Act;
use crate::components::{Availability, Kind as ButtonKind, Size as ButtonSize};
use crate::icons::Icon;
use crate::menu::build::{self, Menu};

pub const ALL_SETTINGS: &str = "Back To Export Settings";
pub const THIS_EXPORT: &str = "Changes Here Stay In This Export";
pub const SAVE_TO_PAGE: &str = "Save To Page";
pub const RESET_TILE: &str = "Undo Changes";
pub const TITLE: &str = "Title";
pub const REMOVE_TILE: &str = "Remove From Export";

fn head(m: &mut Menu<'_>, acts: &mut Vec<Act>, title: impl FnOnce(&mut Menu<'_>, &mut Vec<Act>)) {
    let c = m.kit.c;
    m.boxed(Style { align_items: AlignItems::CENTER, ..build::row(c.menu_item_gap) }, |m| {
        if m.icon_button(Id::new("export tile back"), Icon::ChevronLeft, ALL_SETTINGS, false, Availability::Open).clicked() {
            acts.push(export(ExportEvent::Select(None)));
        }
        title(m, acts);
    });
}

pub(super) fn panel(m: &mut Menu<'_>, f: &Form<'_>, tile: &Tile, acts: &mut Vec<Act>) {
    let id = tile.id();
    let placement = &tile.placement;
    let set = |change: Change| Act::app(AppEvent::ExportWidget(id, change));
    head(m, acts, |m, acts| {
        name(m, f, tile, acts, &set);
        if m.icon_button(Id::new("export remove tile"), Icon::Trash, REMOVE_TILE, true, Availability::Open).clicked() {
            acts.push(export(ExportEvent::Board(Box::new(f.job.framed.board.without(f.job.size(), id)))));
        }
    });
    let list = f.shown.choices.and_then(|choices| choices.countries.as_ref()).map_or(f.shown.countries, |held| &held.list[..]);
    if let Some(held) = f.shown.choices.and_then(|choices| choices.countries.as_ref()) {
        crate::components::picker::store_countries_status(&m.ctx(), held.pending, held.error.clone());
    }
    let named = |_: &app_state::layout::Placement, tag: &str| list.iter().find(|country| country.tag == tag).map(crate::header::Country::title);
    let chooser = CountryChooser { list, rows: f.shown.choices, shown: f.shown.choices.and_then(|choices| choices.countries.as_ref()).and_then(|held| held.shown.as_deref()), name: &named };
    let facts = f.shown.facts.iter().copied().find(|facts| facts.placement == id);
    group(m, None, |m| {
        let pad = m.kit.menu.pad_y;
        m.boxed(Style { padding: build::pad(0.0, pad), ..build::column(0.0) }, |m| crate::popovers::tile_settings(m, f.app, placement, f.job.preview_hour(), &chooser, facts, acts, &set));
    });
    foot(m, f, tile, acts);
}

pub(super) fn back(m: &mut Menu<'_>, title: &str, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    head(m, acts, |m, _| m.text(title, c.heading_font, c.overlay_ink));
}

fn name(m: &mut Menu<'_>, f: &Form<'_>, tile: &Tile, acts: &mut Vec<Act>, set: &dyn Fn(Change) -> Act) {
    let ctx = m.ctx();
    let id = Id::new(("export tile title", tile.id().0));
    let saved = tile.placement.title.clone().unwrap_or_default();
    let mut text = crate::popovers::drafted(&ctx, id, saved);
    let built_in = f.app.pages().catalogue().built_in_title(&tile.placement).into_owned();
    let field = m.title_field(id, &mut text, TITLE, &built_in);
    crate::popovers::keep(&ctx, id, &text);
    let given = (!text.trim().is_empty()).then(|| text.trim().to_owned());
    if field.lost_focus() && given != tile.placement.title {
        acts.push(set(Change::Title(given)));
    }
}

fn foot(m: &mut Menu<'_>, f: &Form<'_>, tile: &Tile, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let id: PlacementId = tile.id();
    m.boxed(Style { padding: super::adding::row_pad(m), ..build::column(c.popover_gap) }, |m| {
        m.wrapped(THIS_EXPORT, TypeRole::Label, c.overlay_quiet_ink);
        if !tile.edited() {
            return;
        }
        m.boxed(build::row(c.button_gap), |m| {
            if m.button_as(Id::new("export tile reset"), ButtonKind::Secondary, ButtonSize::Small, Some(Icon::Undo), RESET_TILE, true).clicked() {
                let next = f.job.framed.board.changed(id, tile.opened.clone());
                acts.push(export(ExportEvent::Board(Box::new(next))));
            }
            let own = tile.from.as_ref().is_some_and(|(page, _)| page == f.app.pages().shown());
            if own && m.button_as(Id::new("export tile save"), ButtonKind::Secondary, ButtonSize::Small, None, SAVE_TO_PAGE, true).clicked() {
                acts.push(Act::app(AppEvent::ExportToPage(id)));
            }
        });
    });
}
