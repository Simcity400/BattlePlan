use app_state::export::{Board, ExportEvent, Tile};
use app_state::layout::{PlacementId, ViewRef};
use egui::Id;
use taffy::prelude::*;

use super::{Form, export};
use crate::add_widgets::{addable, cards};
use crate::chrome::Act;
use crate::components::picker::{self, PickerAction, PickerConfig, PickerEntry};
use crate::components::{self as kit_ui, AnchorRect, Kind as ButtonKind, PopoverAlign, PopoverConfig, Size as ButtonSize};
use crate::icons::Icon;
use crate::menu::build::Menu;

pub const ADD_WIDGET: &str = "Add Widget";
pub const FIND_WIDGET: &str = "Find A Widget";
pub const NO_WIDGETS: &str = "No Widgets To Add";
pub const ON_THIS_PAGE: &str = "On This Page";

pub(super) fn id() -> Id {
    Id::new("export add widget")
}

enum Offer {
    Held(PlacementId),
    New(ViewRef),
}

struct Choice {
    key: String,
    title: String,
    note: String,
    icon: Icon,
    offer: Offer,
}

fn choices(f: &Form<'_>) -> Vec<Choice> {
    let pages = f.app.pages();
    let catalogue = pages.catalogue();
    let shown = f.job.framed.board.shown(f.job.size());
    let held = f.job.framed.board.tiles.iter().filter(|tile| !shown.contains(&tile.id())).map(|tile| Choice {
        key: format!("held {}", tile.id().0),
        title: pages.title(&tile.placement).into_owned(),
        note: ON_THIS_PAGE.to_owned(),
        icon: crate::catalogue::icon(&tile.placement.view),
        offer: Offer::Held(tile.id()),
    });
    let fresh = cards(catalogue).into_iter().filter_map(|card| {
        let view = card.first(f.unavailable);
        addable(view, f.unavailable).then(|| Choice { key: format!("view {}", card.kind), title: card.title.to_owned(), note: card.category.to_owned(), icon: card.glyph(), offer: Offer::New(view.view.clone()) })
    });
    held.chain(fresh).collect()
}

fn added(f: &Form<'_>, offer: &Offer) -> Option<(Board, PlacementId)> {
    let (held, size) = (&f.job.framed.board, f.job.size());
    match offer {
        Offer::Held(id) => Some((held.showing(size, *id), *id)),
        Offer::New(view) => {
            let mut placement = f.app.pages().catalogue().placement(view, held.fresh(), None)?;
            placement.cell = app_state::layout::first_free(&held.placements(size), placement.cell.w, placement.cell.h);
            Some(held.with(size, Tile::of(placement, None)))
        }
    }
}

pub(super) fn button(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let ctx = m.ctx();
    let trigger = m.button_as(id().with("trigger"), ButtonKind::Secondary, ButtonSize::Small, Some(Icon::Plus), ADD_WIDGET, true);
    if trigger.clicked() {
        kit_ui::popover_toggle(&ctx, id(), Some(trigger.id));
    }
    if !kit_ui::popover_is_open(&ctx, id()) {
        return;
    }
    let c = m.kit.c;
    let config = PopoverConfig::new(id(), AnchorRect::of(trigger.rect), ADD_WIDGET).align(PopoverAlign::Start).max_height(c.picker_height).width(c.country_menu_width).opener(kit_ui::popover_opener(&ctx, id()));
    let choices = choices(f);
    let out = crate::menu::popover(&ctx, &m.kit, config, |pm| {
        let entries: Vec<PickerEntry<'_>> = choices
            .iter()
            .map(|choice| PickerEntry {
                key: &choice.key,
                name: Some(&choice.title),
                name_missing: None,
                tag: None,
                accessible: std::borrow::Cow::Borrowed(&choice.title),
                search: format!("{} {}", choice.title.to_lowercase(), choice.note.to_lowercase()),
                art: None,
                swatch: None,
                leading_icon: Some(choice.icon),
                note: Some(&choice.note),
                selected: false,
                ordinal: None,
                is_unset: false,
                ruled: false,
            })
            .collect();
        let config = PickerConfig {
            id: id().with("picker"),
            search_label: FIND_WIDGET,
            max_height: c.picker_row_height * c.picker_shown_rows_count as f32,
            multi: false,
            loading: None,
            error: None,
            empty_message: NO_WIDGETS,
            no_match: picker::NO_MATCHING_CHOICES,
            gone: &[],
            autofocus_search: true,
            retry: false,
            head: None,
        };
        if let Some(PickerAction::Choose(key)) = picker::picker(pm, config, &entries)
            && let Some((next, id)) = choices.iter().find(|choice| choice.key == key).and_then(|choice| added(f, &choice.offer))
        {
            acts.push(export(ExportEvent::Board(Box::new(next))));
            acts.push(export(ExportEvent::Select(Some(id))));
            pm.scope.close();
        }
    });
    if out.closed {
        kit_ui::popover_close(&ctx, id(), true);
    }
}

pub(super) fn row_pad(m: &Menu<'_>) -> taffy::Rect<LengthPercentage> {
    crate::menu::build::pad(m.kit.row().pad_x, m.kit.menu.pad_y)
}
