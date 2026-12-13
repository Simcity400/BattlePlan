use app_state::app::{App, AppEvent, Location};
use app_state::frame::{FramesEvent, Popover};
use app_state::layout::{Overriding, Placement};
use app_state::pages::PagesEvent;
use app_state::settings::Settings;
use app_state::widget_defaults::Key;
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::{self as kit_ui, AnchorRect, Availability, ConfirmChoice, Confirmation, MenuItem, PopoverAlign, PopoverConfig};
use crate::icons::Icon;
use crate::menu::build::{Height, Segments};
use crate::menu::{Look, Menu, build};
use crate::settings_page::{change, section, settings_row};

pub const SECTIONS: &[(&str, &[Key])] = &[
    ("Selected Country", &[Key::Highlight, Key::AlwaysShow]),
    ("Rankings", &[Key::Top, Key::RankChanges]),
    ("Tables", &[Key::RowHeight, Key::Bars]),
    ("Charts", &[Key::Legend, Key::EndLabels, Key::BarLabels, Key::Area, Key::Ratio, Key::TimeAxis]),
    ("Timelines And Logs", &[Key::Art, Key::Ended]),
    ("Counting", &[Key::CountFor]),
    ("Countries", &[Key::Names]),
];

pub const RESET_OVERRIDES: &str = "Reset Overrides";
pub const RESET: &str = "Reset";

pub fn search_id(key: Key) -> &'static str {
    match key {
        Key::Highlight => "widgets.highlight",
        Key::AlwaysShow => "widgets.always_show",
        Key::Top => "widgets.top",
        Key::RankChanges => "widgets.rank_changes",
        Key::RowHeight => "widgets.row_height",
        Key::Bars => "widgets.bars",
        Key::Legend => "widgets.legend",
        Key::EndLabels => "widgets.end_labels",
        Key::BarLabels => "widgets.bar_labels",
        Key::Area => "widgets.area",
        Key::Ratio => "widgets.ratio",
        Key::TimeAxis => "widgets.time_axis",
        Key::Art => "widgets.art",
        Key::Ended => "widgets.ended",
        Key::CountFor => "widgets.count_for",
        Key::Names => "widgets.country_names",
    }
}

pub fn reaches(key: Key) -> &'static str {
    match key {
        Key::Highlight | Key::AlwaysShow => "Race, Mix, Butterfly, Tables, Lines",
        Key::Top => "Race, Mix, Butterfly, Tables, Lines",
        Key::RankChanges => "Race, and Tables with Bars And Tables",
        Key::RowHeight | Key::Bars => "Tables",
        Key::Legend => "Mix, Race splits, Lines, Breakdowns",
        Key::EndLabels => "Lines",
        Key::BarLabels => "Bars, Parts, Rings",
        Key::Area => "Fuel, Command Power, Lines with area",
        Key::Ratio => "Butterfly",
        Key::TimeAxis => "Month charts",
        Key::Art => "Operations Log, Event Feeds, Idea Timeline",
        Key::Ended => "Civil Wars, Pacts, Subjects, Factions Timeline, Idea Timeline",
        Key::CountFor => "Army, Air Force, Navy",
        Key::Names => "Bars, Tables, Meters, Matrices, Timelines, Lines, Flows",
    }
}

pub fn widgets_count(count: usize) -> String {
    if count == 1 { "1 Widget".to_owned() } else { format!("{count} Widgets") }
}

pub fn overridden_head(count: usize) -> String {
    format!("Overridden In {}", widgets_count(count))
}

pub fn reset_question(count: usize) -> String {
    if count == 1 { "Reset 1 widget to the default?".to_owned() } else { format!("Reset {count} widgets to the default?") }
}

pub struct Held {
    pub at: Overriding,
    pub title: String,
    pub value: String,
    pub current: bool,
}

fn placement_of<'a>(app: &'a App, at: &Overriding) -> Option<&'a Placement> {
    let pages = app.pages();
    let page = pages.document().page(&at.page)?;
    let placements = if page.current == at.layout { pages.placements_of(&at.page)? } else { page.layouts.iter().find(|layout| layout.id == at.layout)?.placements.as_slice() };
    placements.iter().find(|placement| placement.id == at.placement)
}

fn widget_title(placement: &Placement) -> String {
    placement.title.clone().or_else(|| crate::catalogue::find(&placement.view).map(|view| view.title.to_owned())).unwrap_or_else(|| placement.view.kind.clone())
}

fn held_value(app: &App, key: Key, at: &Overriding, placement: &Placement) -> String {
    let catalogue = app.pages().catalogue();
    if let Some(name) = &at.option {
        let option = catalogue.view(&placement.view).and_then(|entry| entry.options.iter().find(|option| option.name == *name));
        return match (option, placement.options.get(name)) {
            (Some(option), Some(value)) => crate::popovers::value_label(&placement.view, option, value),
            _ => String::new(),
        };
    }
    let table = &placement.table;
    let named = |token: &str| key.value_label(token).to_owned();
    match key {
        Key::RowHeight => table.height.map(|height| named(match height {
            app_state::table::RowHeight::Compact => "compact",
            app_state::table::RowHeight::Normal => "default",
            app_state::table::RowHeight::Comfortable => "comfortable",
        })),
        Key::Bars => table.bars.map(|bars| named(match bars {
            app_state::table::Bars::Every => "every",
            app_state::table::Bars::Sorted => "sorted",
            app_state::table::Bars::Off => "off",
        })),
        Key::RankChanges => table.rank.map(|on| crate::popovers::value_label_of_switch(on).to_owned()),
        _ => None,
    }
    .unwrap_or_default()
}

pub fn held(app: &App, key: Key) -> Vec<Held> {
    let pages = app.pages();
    let overriding = pages.overriding(key);
    let found: Vec<(Overriding, &Placement)> = overriding.into_iter().filter_map(|at| placement_of(app, &at).map(|placement| (at, placement))).collect();
    found
        .iter()
        .map(|(at, placement)| {
            let page = pages.document().page(&at.page).map_or_else(String::new, |page| page.label.clone());
            let title = widget_title(placement);
            let shared = found.iter().filter(|(other, held)| other.page == at.page && widget_title(held) == title).count() > 1;
            let title = match crate::catalogue::find(&placement.view) {
                Some(view) if shared => format!("{title} · {}", view.label),
                _ => title,
            };
            let current = pages.document().page(&at.page).is_some_and(|page| page.current == at.layout);
            Held { title: format!("{page} › {title}"), value: held_value(app, key, at, placement), current, at: at.clone() }
        })
        .collect()
}

pub fn page(m: &mut Menu<'_>, app: &App, settings: &Settings, room: f32, acts: &mut Vec<Act>) {
    let mut out = Vec::new();
    for (title, keys) in SECTIONS {
        section(m, title, None, |_| {}, |m| {
            for (at, key) in keys.iter().enumerate() {
                if let Some(token) = row(m, app, settings, *key, at == 0, room, acts) {
                    let mut next = settings.clone();
                    next.widgets = settings.widgets.with(*key, Some(token));
                    out.push(next);
                }
            }
        });
    }
    for next in out {
        change(acts, next);
    }
}

fn fits(m: &Menu<'_>, room: f32, label: &str, labels: &[&str]) -> bool {
    let c = m.kit.c;
    let count = labels.len().max(1) as f32;
    let segments: f32 = labels.iter().map(|text| m.width(text, c.tab_font) + c.tab_pad_x + c.tab_pad_x).sum::<f32>() + c.tab_gap * (count - 1.0) + c.tab_track_pad + c.tab_track_pad;
    let metrics = m.kit.row();
    m.width(label, metrics.label) + metrics.gap + segments <= room
}

fn row(m: &mut Menu<'_>, app: &App, settings: &Settings, key: Key, first: bool, room: f32, acts: &mut Vec<Act>) -> Option<&'static str> {
    let c = m.kit.c;
    let metrics = m.kit.row();
    let id = egui::Id::new(("settings widgets", key.id()));
    let held = held(app, key);
    let token = settings.widgets.token(key);
    let labels: Vec<&str> = key.values().iter().map(|(_, label)| *label).collect();
    let at = key.values().iter().position(|(value, _)| *value == token);
    let mut chosen = None;
    settings_row(m, search_id(key), first, Height::Row, |m| {
        m.row(metrics.gap, |m| {
            m.boxed(Style { min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::grow(build::row(c.button_gap)) }, |m| {
                let (label, ()) = m.hit(id.with("label"), Look::Bare, egui::Sense::hover(), build::row(0.0), |m, _| m.label(key.label(), metrics.label, c.overlay_ink, false));
                kit_ui::on_hover_tooltip(label, &m.kit, reaches(key), false);
                if !held.is_empty() {
                    overrides(m, key, id, &held, acts);
                }
            });
            m.boxed(Style { justify_content: JustifyContent::FLEX_END, flex_shrink: 0.0, ..build::row(c.button_gap) }, |m| {
                if key.switched() {
                    if let Some(on) = m.switch(id.with("switch"), token == "on", key.label(), Availability::Open).to {
                        chosen = Some(if on { "on" } else { "off" });
                    }
                } else if key != Key::TimeAxis && fits(m, room, key.label(), &labels) {
                    if let Some(picked) = m.segments(id.with("segments"), &Segments::new(key.label(), &labels, at))
                        && Some(picked) != at
                    {
                        chosen = key.values().get(picked).map(|(value, _)| *value);
                    }
                } else {
                    let options: Vec<(&'static str, String)> = key.values().iter().map(|(value, label)| (*value, (*label).to_owned())).collect();
                    chosen = crate::settings_page::select(m, id.with("select"), key.label(), &token, &options).filter(|picked| *picked != token);
                }
            });
        });
    });
    chosen
}

fn overrides(m: &mut Menu<'_>, key: Key, id: egui::Id, held: &[Held], acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let ctx = m.ctx();
    let count = widgets_count(held.len());
    let menu_id = id.with("overrides");
    let confirming_id = id.with("confirming");
    let open = kit_ui::popover_is_open(&ctx, menu_id);
    let pill = m.pill(id.with("pill"), &count, &count, open);
    if pill.clicked() {
        ctx.data_mut(|data| data.remove::<bool>(confirming_id));
        kit_ui::popover_toggle(&ctx, menu_id, Some(pill.id));
    }
    if !kit_ui::popover_is_open(&ctx, menu_id) {
        return;
    }
    let head = overridden_head(held.len());
    let config = PopoverConfig::new(menu_id, AnchorRect::of(pill.rect), &head).align(PopoverAlign::Start).min_width(c.widget_menu_min_width).opener(Some(pill.id));
    let mut picked = None;
    let mut reset = false;
    let out = crate::menu::popover(&ctx, &m.kit, config, |s| {
        let confirming = ctx.data(|data| data.get_temp::<bool>(confirming_id)).unwrap_or(false);
        s.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::row(0.0) }, |s| s.heading_text(&head));
        let most = c.menu_row_min_height * c.picker_shown_rows_count as f32;
        let mut rows = Vec::with_capacity(held.len() + 1);
        s.scroll(menu_id.with("list"), most, |s| {
            for (at, one) in held.iter().enumerate() {
                let response = s.item(&MenuItem::new(&one.title).hint(&one.value).reserve_icon_slot(false));
                rows.push(response.id);
                if at == 0 && s.scope.just_opened {
                    s.scope.autofocus(&response);
                }
                if response.clicked() {
                    picked = Some(at);
                }
            }
        });
        s.separator();
        if confirming {
            match s.confirm(Confirmation { title: &reset_question(held.len()), action: RESET }, false) {
                ConfirmChoice::Confirm => {
                    reset = true;
                    s.scope.close();
                }
                ConfirmChoice::Cancel => ctx.data_mut(|data| data.remove::<bool>(confirming_id)),
                ConfirmChoice::Pending => {
                    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
                        s.scope.consume_escape();
                        ctx.data_mut(|data| data.remove::<bool>(confirming_id));
                    }
                }
            }
        } else {
            let response = s.item(&MenuItem::new(RESET_OVERRIDES).icon(Icon::Undo).danger(true));
            rows.push(response.id);
            if response.clicked() {
                ctx.data_mut(|data| data.insert_temp(confirming_id, true));
            }
        }
        kit_ui::menu_keys(&s.ctx(), &rows);
    });
    if out.closed {
        ctx.data_mut(|data| data.remove::<bool>(confirming_id));
        kit_ui::popover_close(&ctx, menu_id, true);
    }
    if reset {
        acts.push(Act::app(AppEvent::Pages(PagesEvent::ResetOverrides(key))));
    }
    if let Some(one) = picked.and_then(|at| held.get(at)) {
        kit_ui::popover_close(&ctx, menu_id, false);
        crate::settings_page::closed(&ctx, &m.kit);
        acts.push(Act::app(AppEvent::Go(Location::Analytics)));
        acts.push(Act::app(AppEvent::Pages(PagesEvent::Show(one.at.page.clone()))));
        if one.current {
            crate::arrange::reveal(&ctx, one.at.placement);
            acts.push(Act::app(AppEvent::Frames(FramesEvent::Open(one.at.placement, Popover::Settings))));
        }
    }
}

#[cfg(test)]
mod tests {
    use app_state::app::{App, Start};
    use app_state::layout::{Change, OptionValue, PagesDocument, Placement};
    use app_state::notice::Restored;
    use app_state::settings::Settings;
    use app_state::widget_defaults::Key;

    fn app(pages: PagesDocument, settings: Settings) -> App {
        App::new(Start {
            catalogue: crate::catalogue::build(),
            pages: Restored::Read(pages),
            settings: Restored::Read(settings),
            notes: Restored::Missing,
            updates_off: None,
            content_ready: true,
            launch: None,
            session: app_state::settings::Folders::default(),
            set_aside: app_state::settings::Folders::default(),
            paths: app_state::settings::PathSyntax::Unix,
            grid: app_state::layout::GridMetrics { row: 16.0, gap: 8.0, least: 300.0 },
        })
        .0
    }

    fn highlighted(catalogue: &app_state::layout::Catalogue, placement: &Placement) -> bool {
        catalogue.view(&placement.view).is_some_and(|entry| entry.options.iter().any(|option| option.name == views::common::HIGHLIGHT.name))
    }

    #[test]
    fn the_pill_counts_the_widgets_that_override_a_global_and_is_absent_at_zero() {
        let catalogue = crate::catalogue::build();
        let fresh = catalogue.document();
        assert!(super::held(&app(fresh.clone(), Settings::default()), Key::Highlight).is_empty(), "no widget overrides on the built-in pages, so no pill");
        let mut doc = fresh;
        let placements = &mut doc.pages[0].layouts[0].placements;
        let at = placements.iter().position(|placement| highlighted(&catalogue, placement)).expect("a built-in page shows a widget with a followed row");
        let changed = catalogue.changed(&placements[at], Change::Option(views::common::HIGHLIGHT.name.into(), OptionValue::Toggle(false))).unwrap();
        placements[at] = changed;
        let held = super::held(&app(doc, Settings::default()), Key::Highlight);
        assert_eq!(held.len(), 1);
        assert_eq!(super::widgets_count(held.len()), "1 Widget");
        assert_eq!(super::widgets_count(2), "2 Widgets");
        assert_eq!(held[0].value, "Off", "the row names the widget's own value");
        assert!(held[0].title.contains(" › "), "the row names the page and the widget: {}", held[0].title);
        assert_eq!(super::reset_question(1), "Reset 1 widget to the default?");
        assert_eq!(super::reset_question(3), "Reset 3 widgets to the default?");
    }

    #[test]
    fn the_gear_marks_only_overridden_bound_options_and_names_the_default_in_the_familys_words() {
        let mut catalogue = crate::catalogue::build();
        let air = catalogue.views.iter().find(|entry| entry.options.iter().any(|option| option.name == "ownership" && app_state::widget_defaults::bound(option).is_some())).expect("the air force views bind Count For").view.clone();
        let placement = catalogue.placement(&air, app_state::layout::PlacementId(1), None).unwrap();
        let ownership = catalogue.view(&air).unwrap().options.iter().find(|option| option.name == "ownership").unwrap().clone();
        let following = crate::popovers::inherit(&catalogue, &placement, &ownership).unwrap();
        assert!(!following.overridden && following.tip().is_none(), "a following option shows no dot and no arrow");
        assert_eq!(following.label, "Roster Owner", "the default reads in the air family's own words");
        catalogue.widgets = catalogue.widgets.with(Key::CountFor, Some("host"));
        let roster = catalogue.changed(&placement, Change::Option("ownership".into(), OptionValue::Choice("roster".into()))).unwrap();
        let held = crate::popovers::inherit(&catalogue, &roster, &ownership).unwrap();
        assert!(held.overridden);
        assert_eq!(held.tip().as_deref(), Some("Use Default (Country It Fights For)"));
        assert_eq!(held.value, OptionValue::Choice("effective".into()), "Use Default chooses the value the widget would follow");
        let measure = catalogue.view(&air).unwrap().options.iter().find(|option| option.name == "measure").unwrap();
        assert!(crate::popovers::inherit(&catalogue, &roster, measure).is_none(), "an unbound option has no default to return to");
    }
}
