use super::{
    ComposedPlan, ComposedSubWindow, Composition, DEFAULT_VIEWPORT, GameWindowError, GameWindowRender, GameWindowTooltip, Made, Prepared, Service, Wanted,
    compose::{collect_template_assets, find_direct, hide_by_name, set_sprite_by_name, set_text_by_name},
    facts::{Art, Facts, View, Window},
    layout_window, missing_window_refusal,
};
use content_reader_gui::gui::native::{self, Element};
use content_reader_localisation::localisation::Localisation;
use std::{collections::BTreeMap, sync::atomic::AtomicBool};
use viewer_native_gui::{
    native_gui::{self, Assets, Layout, Resources, lifecycle::Instance},
    native_text,
};

pub(crate) const COUNTRY_WINDOW: &str = "EventWindow";
pub(crate) const NEWS_WINDOW: &str = "EventWindow_News";
const OPTION_TEMPLATE: &str = "event_option_entry";
const OPTION_TEXT: &str = "Name";
const NOT_CHOSEN: [f32; 4] = [1.0, 1.0, 1.0, 0.45];
const OPTIONS_GAP: i32 = 12;
const OPTION_SLOT: i32 = 47;
pub const NO_OPTIONS: &str = "No option offered or chosen is recorded for this event.";
pub const FALLBACK_OPTION: &str = "BUTTON_OK";
const NOT_OFFERED: &str = "The options offered are recorded only for the player's own event windows; this shows the option chosen.";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Shown {
    pub news: bool,
    pub offered: bool,
    pub title: Result<String, String>,
    pub description: Result<String, String>,
    pub picture: Result<String, String>,
    pub stand_in: String,
    pub options: Vec<(Result<String, String>, bool)>,
    pub options_note: Option<String>,
    pub seen: Vec<String>,
}

impl Shown {
    fn window(&self) -> &'static str {
        if self.news { NEWS_WINDOW } else { COUNTRY_WINDOW }
    }

    fn picture_path(&self) -> &'static str {
        if self.news { "top_Window/event_picture" } else { "bottom_Window/event_picture" }
    }

    fn drawn_options(&self) -> usize {
        self.options.len().max(1)
    }
}

pub struct EventWindow;

pub const EVENT: EventWindow = EventWindow;

fn printed(value: &Result<String, String>) -> String {
    value.as_ref().map_or_else(|_| super::BLANK_VALUE.to_owned(), |words| words.replace("\\n", "\n").replace('\u{2026}', "..."))
}

fn text_height(resources: &dyn Resources, element: &Element, text: &str) -> Option<i32> {
    let native::Fields::TextBox(box_) = &element.fields else { return None };
    let font = resources.font(&box_.font)?;
    let chars: Vec<char> = text.chars().collect();
    let limits = native_text::Limits {
        width: i32::try_from(box_.max_width).ok()?,
        height: i32::try_from(box_.max_height).ok()?,
        border: box_.border_size,
        newlines: true,
        preserve_indent: false,
        ellipsis: true,
        multiline: true,
        special: true,
        icons_add_height: font.facts.icons_add_height,
    };
    native_text::lay_out(font, &|_| None, &chars, limits).ok().map(|laid| laid.heights.iter().sum())
}

fn fit_to_description(root: &Element, resources: &dyn Resources, instance: &mut Instance, shown: &Shown) {
    let (Some(text), Some(middle), Some(bottom)) = (find_direct(root, "midsection/Description"), find_direct(root, "midsection"), find_direct(root, "bottom_Window")) else { return };
    let Some(height) = text_height(resources, text, &printed(&shown.description)) else { return };
    let (Some(middle_box), Some(bottom_box), Some(root_box)) = (middle.container(), bottom.container(), root.container()) else { return };
    let top = middle_box.position.y.value;
    let below = if shown.news {
        let native::Fields::TextBox(box_) = &text.fields else { return };
        top + box_.position[1] + height + OPTIONS_GAP
    } else {
        let _ = instance.set_size(root, middle, [middle_box.size.size[0].value, height], resources);
        top + height
    };
    let _ = instance.set_position(root, bottom, [bottom_box.position.x.value, below]);
    let options = i32::try_from(shown.drawn_options()).unwrap_or(i32::MAX).saturating_mul(OPTION_SLOT);
    let needed = below.saturating_add(if shown.news { options } else { bottom_box.size.size[1].value.max(options) });
    if needed > root_box.size.size[1].value {
        let _ = instance.set_size(root, root, [root_box.size.size[0].value, needed], resources);
    }
}

impl Window for EventWindow {
    fn compose(&self, service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool) -> Result<Composition, GameWindowError> {
        made(service, art, facts, view, cancel, Wanted::Panel)?.panel()
    }
}

pub fn render(service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool) -> Result<GameWindowRender, GameWindowError> {
    made(service, art, facts, view, cancel, Wanted::Bitmap)?.bitmap()
}

fn made(service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool, wanted: Wanted) -> Result<Made, GameWindowError> {
    let shown = facts.get::<Shown>()?;
    let name = shown.window();
    let overrides = BTreeMap::new();
    service.made_from_layers(
        wanted,
        art.window_key(name),
        &art.layers,
        art.params(name, facts, view, &[], &overrides),
        cancel,
        |shared| {
            let mut assets = Assets::default();
            collect_template_assets(shared.guis.as_ref(), shared.localisation.as_ref(), &[OPTION_TEMPLATE], &mut assets);
            let picture = match &shown.picture {
                Ok(sprite) if shared.registry.sprite(sprite.as_bytes()).is_some() => Ok(sprite.clone()),
                Ok(sprite) => Err(format!("The picture {sprite} is not in the installed interface or the recorded mods.")),
                Err(why) => Err(why.clone()),
            };
            let drawn = picture.clone().unwrap_or_else(|_| shown.stand_in.clone());
            assets.sprites.insert(drawn.as_bytes().to_vec());
            Ok(Prepared { assets, state: (drawn, picture.err()), fingerprint: Some(facts.fingerprint()) })
        },
        |root, _, resources, _, instance, tooltips, (drawn, missing)| {
            configure(root, instance, tooltips, shown, drawn, missing.as_deref());
            fit_to_description(root, resources, instance, shown);
        },
        |plan, layout, root, guis, resources, localisation, (_, missing)| {
            plan.title = Some(printed(&shown.title));
            plan.text("top_Window/Title", "Title", shown.title.clone());
            plan.text("midsection/Description", "Description", shown.description.as_ref().map(|_| printed(&shown.description)).map_err(Clone::clone));
            if let Some(why) = missing {
                plan.text(shown.picture_path(), "Picture", Err(why.clone()));
            }
            if shown.news {
                plan.text("seen", "Seen By", Ok(format!("{} \u{b7} {}", countries(shown.seen.len()), shown.seen.join(", "))));
            }
            options(plan, layout, root, guis, resources, localisation, shown)
        },
    )
}

fn countries(n: usize) -> String {
    if n == 1 { "Seen By 1 Country".to_owned() } else { format!("Seen By {n} Countries") }
}

fn configure(root: &Element, instance: &mut Instance, tooltips: &mut BTreeMap<String, GameWindowTooltip>, shown: &Shown, drawn: &str, missing: Option<&str>) {
    set_text_by_name(instance, root, "top_Window/Title", printed(&shown.title));
    set_text_by_name(instance, root, "midsection/Description", printed(&shown.description));
    hide_by_name(instance, root, "top_Window/btn_minimize");
    set_sprite_by_name(instance, root, shown.picture_path(), drawn);
    let picture = find_direct(root, shown.picture_path()).map(|element| element.path.clone());
    let tip = match (missing, shown.news) {
        (Some(why), _) => Some(GameWindowTooltip { title: super::BLANK_VALUE.to_owned(), body: None, detail: None, missing: vec![why.to_owned()] }),
        (None, true) => Some(GameWindowTooltip { title: countries(shown.seen.len()), body: Some(shown.seen.join(", ")), detail: None, missing: Vec::new() }),
        (None, false) => None,
    };
    if let (Some(path), Some(tip)) = (picture, tip) {
        tooltips.insert(path, tip);
    }
    for (path, value) in [("top_Window/Title", &shown.title), ("midsection/Description", &shown.description)] {
        if let (Some(tip), Some(element)) = (text_tip(value), find_direct(root, path)) {
            tooltips.insert(element.path.clone(), tip);
        }
    }
}

fn text_tip(value: &Result<String, String>) -> Option<GameWindowTooltip> {
    match value {
        Ok(_) => None,
        Err(why) => Some(GameWindowTooltip { title: super::BLANK_VALUE.to_owned(), body: None, detail: None, missing: vec![why.clone()] }),
    }
}

fn fallback(localisation: &Localisation, shown: &Shown) -> ((Result<String, String>, bool), Result<String, String>) {
    let label = localisation.get(FALLBACK_OPTION).map_or_else(|| FALLBACK_OPTION.to_owned(), str::to_owned);
    ((Ok(label), false), shown.options_note.clone().ok_or_else(|| NO_OPTIONS.to_owned()))
}

fn options(plan: &mut ComposedPlan, layout: &Layout, root: &Element, guis: &native::Guis, resources: &dyn Resources, localisation: &Localisation, shown: &Shown) -> Result<(), GameWindowError> {
    let unrecorded = shown.options.is_empty().then(|| fallback(localisation, shown));
    if let Some((_, why)) = &unrecorded {
        plan.text("bottom_Window/options_grid", "Options", why.clone());
    }
    let drawn: Vec<(Result<String, String>, bool)> = match &unrecorded {
        Some((option, _)) => vec![option.clone()],
        None => shown.options.clone(),
    };
    let window = shown.window();
    let grid = find_direct(root, "bottom_Window/options_grid").ok_or_else(|| GameWindowError::refused(format!("Window '{window}' has no 'bottom_Window/options_grid'.")))?;
    let Some(holder) = layout.holders.iter().find(|holder| holder.path == grid.path) else {
        plan.warnings.push(format!("{}: the options are not laid out by the installed interface.", grid.path));
        return Ok(());
    };
    let entry = guis.template(OPTION_TEMPLATE.as_bytes()).ok_or_else(|| GameWindowError::refused(missing_window_refusal(OPTION_TEMPLATE)))?;
    let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
    let places = native_gui::finalize_grid(grid, holder.content, viewport, &vec![entry; drawn.len()], holder.position)
        .map(|laid| laid.places())
        .map_err(|refusal| GameWindowError::failed(refusal.to_string()))?;
    if !shown.offered && unrecorded.is_none() {
        plan.text("bottom_Window/options_grid", "Options offered", Err(NOT_OFFERED.to_owned()));
    }
    let any_chosen = drawn.iter().any(|(_, chosen)| *chosen);
    for (index, ((option, chosen), place)) in drawn.iter().zip(places).enumerate() {
        let path = format!("option:{index}");
        plan.text(&path, if *chosen { "Chosen option" } else { "Option" }, option.clone());
        let layout = layout_window(entry, resources, viewport, |instance| {
            set_text_by_name(instance, entry, OPTION_TEXT, printed(option));
            if any_chosen
                && !*chosen
                && let Some(text) = find_direct(entry, OPTION_TEXT)
                && let Ok(bound) = instance.control(entry, text)
            {
                bound.color = Some(NOT_CHOSEN);
            }
        })?;
        let mut overrides = BTreeMap::new();
        let tip = match &unrecorded {
            Some((_, Ok(note))) => Some(GameWindowTooltip { title: note.clone(), body: None, detail: None, missing: Vec::new() }),
            Some((_, missing)) => text_tip(missing),
            None => text_tip(option),
        };
        if let (Some(tip), Some(text)) = (tip, find_direct(entry, OPTION_TEXT)) {
            overrides.insert(text.path.clone(), tip);
        }
        plan.sub_windows.push(ComposedSubWindow {
            labels: Default::default(),
            views: Default::default(),
            before_part: holder.before,
            parts: holder.place(place, &layout),
            regions: holder.place_regions(place, &layout.regions),
            diagnostics: layout.diagnostics,
            root_window: OPTION_TEMPLATE.to_owned(),
            path_prefix: format!("{path}/"),
            close_paths: vec![OPTION_TEMPLATE.to_owned()],
            tooltip_overrides: overrides,
        });
    }
    Ok(())
}
