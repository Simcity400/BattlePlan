use super::compose::{collect_template_assets, find_direct, hide_by_name, set_frame_by_name, set_sprite_by_name, set_text_by_name};
use super::{
    ComposedPlan, ComposedSubWindow, Composition, DEFAULT_VIEWPORT, GameWindowError, Made, Prepared, Service, Wanted,
    facts::{Art, Facts, View, Window},
    layout_window, missing_window_refusal,
};
use content_reader_gui::gui::native::{self, Element};
use content_reader_image::{Rgba8Image, dds::Texture};
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use viewer_native_gui::naval_window::{self, NavalLayout};
use viewer_native_gui::native_text::Glyphs;
use viewer_native_gui::native_gui::{self, Assets, Layout, Resources, lifecycle::Instance};
use viewer_window_host::{GameWindowRegion, GameWindowTooltip, LitPicture};
use viewer_window_host::naval_battle::{Admiral, Column, DISENGAGE, Figures, Flag, Hover, Picture, Planes, Ships, Shown};

pub const WINDOW: &str = "navalcombatview";
const MODIFIER: &str = "naval_region_modifier_entry";
const TRAIT: &str = "unit_leader_trait_entry";
const UNKNOWN_TRAIT: &str = "GFX_trait_unknown";
const UNKNOWN_LEADER: &str = "GFX_leader_unknown";
const NO_LEADER: &str = "UNIT_LEADER_NO_LEADER";
const UNKNOWN_SHIP: &str = "GFX_navalcombat_ship_icon_unknown";
const SHIP_ICON: &str = "GFX_navalcombat_ship_icon_";
const TRAITS_SHOWN: i32 = 5;
const TEXT_FLAG: [i32; 2] = [10, 7];
const FLAG_ADVANCE: i32 = 12;
const FLAG_DROP: i32 = 5;
const FAINT: f32 = 0.5;

const WEATHER: &str = "weather_";
const SKIES: [(&str, &str); 4] = [("weather_rain_heavy", "storm"), ("weather_rain_light", "rain"), ("weather_blizzard", "snow_storm"), ("weather_snow", "snow")];

const UNUSED: [&str; 6] = [
    "close",
    "progress_defender",
    "leader_attacker_ships_count",
    "leader_defender_ships_count",
    "flag_attacker",
    "flag_defender",
];

const HOVERED: [&str; 7] = ["icon", "icon_hidden", "bar_str", "bar_org", "escape_progress", "escape_icon_left", "escape_icon_right"];

const PARTS: [&str; 7] = ["icon_hidden", "escape_progress", "escape_icon_left", "escape_icon_right", "pride", "bar_str", "bar_org"];

pub struct NavalBattle;

pub const NAVAL_BATTLE: NavalBattle = NavalBattle;

const SIDES: [(&str, &str); 2] = [("attacker", "left"), ("defender", "right")];

impl Window for NavalBattle {
    fn compose(&self, service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool) -> Result<Composition, GameWindowError> {
        made(service, art, facts, view, cancel)?.panel()
    }
}

fn grid(column: Column, wnd: &str) -> String {
    match column {
        Column::Screen => format!("battle_window/top_wnd/{wnd}_wnd/grid_screen"),
        Column::Battle => format!("battle_window/top_wnd/{wnd}_wnd/grid_battle"),
        Column::Carrier => format!("battle_window/top_wnd/{wnd}_wnd/grid_carrier"),
        Column::Hidden => format!("battle_window/middle_wnd/{wnd}_wnd/grid_hidden"),
        Column::Visible => format!("battle_window/middle_wnd/{wnd}_wnd/grid_visible"),
        Column::Reserve => format!("battle_window/outside_wnd/{wnd}_wnd/grid"),
        Column::Sunk => format!("bottom_wnd/{wnd}_wnd/grid"),
    }
}

fn skies(shown: &Shown) -> Vec<String> {
    let weather = SKIES.iter().find(|(name, _)| shown.weather.iter().any(|(held, _)| held == name)).map_or("", |(_, suffix)| suffix);
    [true, false].into_iter().flat_map(|fought| naval_window::picture_names(Some(&shown.terrain), shown.night, weather, fought)).collect()
}

fn texture(picture: &Picture) -> Texture {
    Texture::from_rgba8(Rgba8Image { width: picture.width, height: picture.height, pixels: picture.rgba.to_vec() })
}

struct Drawn {
    sky: Option<String>,
    icons: BTreeMap<String, String>,
    planes: BTreeMap<Vec<String>, String>,
    pride: Option<[f32; 4]>,
}

fn made(service: &Service, art: &Art, facts: &Facts, view: &View, cancel: &AtomicBool) -> Result<Made, GameWindowError> {
    let shown = facts.get::<Shown>()?;
    let overrides = BTreeMap::new();
    service.made_from_layers(
        Wanted::Panel,
        art.window_key(WINDOW),
        &art.layers,
        art.params(WINDOW, facts, view, &[], &overrides),
        cancel,
        |shared| {
            let mut assets = Assets::default();
            collect_template_assets(shared.guis.as_ref(), shared.localisation.as_ref(), &[naval_window::TEMPLATE, MODIFIER, TRAIT], &mut assets);
            let known = |name: &str| shared.registry.sprite(name.as_bytes()).is_some();
            let first = |names: &[String]| names.iter().find(|name| known(name)).cloned();
            let sky = first(&skies(shown));
            let (mut icons, mut aloft) = (BTreeMap::new(), BTreeMap::new());
            for side in &shown.sides {
                for ships in &side.ships {
                    let icon = format!("{SHIP_ICON}{}", ships.sprite);
                    icons.insert(ships.sprite.clone(), if known(&icon) { icon } else { UNKNOWN_SHIP.to_owned() });
                }
                for planes in &side.planes {
                    if let Some(icon) = first(&planes.icons) {
                        aloft.insert(planes.icons.clone(), icon);
                    }
                }
                for (name, _) in side.admiral.iter().flat_map(|admiral| &admiral.traits) {
                    let icon = format!("GFX_trait_{name}");
                    icons.insert(name.clone(), if known(&icon) { icon } else { UNKNOWN_TRAIT.to_owned() });
                }
            }
            for (name, _) in &shown.weather {
                let key = format!("{}_icon", name.trim_start_matches(WEATHER));
                if let Some(icon) = shared.localisation.get(&key).filter(|text| known(text.split(':').next().unwrap_or_default())) {
                    icons.insert(name.clone(), icon.to_owned());
                }
            }
            icons.insert(String::new(), UNKNOWN_SHIP.to_owned());
            assets.sprites.insert(UNKNOWN_LEADER.as_bytes().to_vec());
            let sprites = icons.values().chain(aloft.values()).map(|icon| icon.split(':').next().unwrap_or_default()).chain(sky.as_deref());
            assets.sprites.extend(sprites.map(|name| name.as_bytes().to_vec()));
            let pride = shown.sides.iter().flat_map(|side| &side.ships).any(|ships| ships.pride).then(|| {
                let defines = content_reader_defines::defines::for_layers(&art.layers).map_err(failed)?;
                naval_window::pride_color(&defines).map_err(failed)
            });
            Ok(Prepared { assets, state: Drawn { sky, icons, planes: aloft, pride: pride.transpose()? }, fingerprint: None })
        },
        |root, _, _, words, instance, tooltips, drawn| {
            header(root, instance, shown, drawn, words.get(NO_LEADER).unwrap_or_default());
            for (name, hover) in &shown.hovers {
                if let Some(element) = find_direct(root, name) {
                    tooltips.extend(tooltip(hover).map(|tip| (element.path.clone(), tip)));
                }
            }
        },
        |plan, layout, root, guis, resources, _, drawn| Rows { layout, root, guis, resources, drawn }.lay(plan, shown),
    )
}

fn header(root: &Element, instance: &mut Instance, shown: &Shown, drawn: &Drawn, nobody: &str) {
    for name in UNUSED {
        hide_by_name(instance, root, &format!("header_container/{name}"));
    }
    set_text_by_name(instance, root, "header_container/naval_battle_title", shown.title.clone());
    match &drawn.sky {
        Some(sky) => set_sprite_by_name(instance, root, "header_container/terrain_background", sky),
        None => hide_by_name(instance, root, "header_container/terrain_background"),
    }
    progress(instance, root, "header_container/progress_attacker", shown.balance);
    if let Some(element) = find_direct(root, DISENGAGE)
        && let Ok(bound) = instance.control(root, element)
    {
        bound.enabled = Some(!shown.fleeing);
    }
    for (side, (who, wnd)) in shown.sides.iter().zip(SIDES) {
        tint(instance, root, &format!("header_container/carrier_penalty_{who}"), [1.0, 1.0, 1.0, if side.crowded { 1.0 } else { FAINT }]);
        if side.admiral.as_ref().is_none_or(|admiral| admiral.portrait.is_none()) {
            set_sprite_by_name(instance, root, &format!("header_container/leader_{who}"), UNKNOWN_LEADER);
        }
        let Some(admiral) = &side.admiral else {
            hide_by_name(instance, root, &format!("header_container/{who}_stats"));
            set_text_by_name(instance, root, &format!("header_container/leader_{who}_name"), nobody.to_owned());
            figures(instance, root, wnd, &side.figures);
            continue;
        };
        set_text_by_name(instance, root, &format!("header_container/leader_{who}_name"), admiral.name.clone());
        for (stat, value) in ["attack", "defense", "maneuvering", "coordination"].iter().zip(admiral.skills) {
            set_text_by_name(instance, root, &format!("header_container/{who}_stats/leader_stat_{stat}_text"), value.to_string());
        }
        figures(instance, root, wnd, &side.figures);
    }
}

fn figures(instance: &mut Instance, root: &Element, wnd: &str, held: &Figures) {
    for (name, value) in [
        ("stat_light_gun", &held.light_guns),
        ("stat_heavy_gun", &held.heavy_guns),
        ("stat_torpedo", &held.torpedoes),
        ("stat_depth_charges", &held.depth_charges),
        ("stat_anti_air", &held.anti_air),
        ("stat_positioning", &held.positioning),
    ] {
        set_text_by_name(instance, root, &format!("header_container/{wnd}_wnd/{name}"), value.clone());
    }
    set_text_by_name(instance, root, &format!("{wnd}_wnd_capital_screening_efficiency"), held.capital_screening.clone());
    set_text_by_name(instance, root, &format!("{wnd}_wnd_carrier_screening_efficiency"), held.carrier_screening.clone());
}

fn tooltip(hover: &Hover) -> Option<GameWindowTooltip> {
    let said = |text: &String| !text.is_empty();
    (said(&hover.text) || said(&hover.delayed)).then(|| GameWindowTooltip { title: hover.text.clone(), body: said(&hover.delayed).then(|| hover.delayed.clone()), detail: None, missing: Vec::new() })
}

fn hovers<'h>(template: &Element, parts: impl IntoIterator<Item = (&'static str, &'h Hover)>) -> BTreeMap<String, GameWindowTooltip> {
    parts.into_iter().filter_map(|(name, hover)| Some((template.path_named(name)?.path.clone(), tooltip(hover)?))).collect()
}

fn progress(instance: &mut Instance, root: &Element, name: &str, percent: i32) {
    if let Some(element) = find_direct(root, name)
        && let Ok(bound) = instance.control(root, element)
    {
        bound.progress = Some(percent);
    }
}

fn tint(instance: &mut Instance, root: &Element, name: &str, color: [f32; 4]) {
    if let Some(element) = find_direct(root, name)
        && let Ok(bound) = instance.control(root, element)
    {
        bound.color = Some(color);
    }
}

fn icon_size(resources: &dyn Resources, name: &str) -> Option<[i32; 2]> {
    resources.sprite_info(name.as_bytes()).map(|info| info.extent())
}

fn failed(refusal: impl std::fmt::Display) -> GameWindowError {
    GameWindowError::failed(refusal.to_string())
}

struct Entry<'a> {
    kind: NavalLayout,
    icon: Option<&'a String>,
    frame: i32,
    labels: [String; 2],
    ships: Option<&'a Ships>,
    flag: Option<&'a Picture>,
    title: &'a str,
    hover: &'a Hover,
}

struct Rows<'a> {
    layout: &'a Layout,
    root: &'a Element,
    guis: &'a native::Guis,
    resources: &'a dyn Resources,
    drawn: &'a Drawn,
}

impl<'a> Rows<'a> {
    fn lay(&self, plan: &mut ComposedPlan, shown: &'a Shown) -> Result<(), GameWindowError> {
        plan.title = Some(shown.title.clone());
        plan.tooltip_flags = shown.tags.iter().map(|(tag, picture)| (tag.clone(), texture(picture))).collect();
        for (at, side) in shown.sides.iter().enumerate() {
            let (who, wnd) = SIDES[at];
            let portrait = side.admiral.as_ref().and_then(|admiral| admiral.portrait.as_ref());
            self.picture(plan, &format!("header_container/leader_{who}"), portrait);
            self.flag_button(plan, &format!("header_container/flag_{who}"), side.flag.as_ref(), shown);
            self.traits(plan, &format!("header_container/traits_grid_{who}"), side.admiral.as_ref())?;
            let mut groups: BTreeMap<Column, Vec<Entry<'_>>> = BTreeMap::new();
            for planes in &side.planes {
                groups.entry(Column::Carrier).or_default().push(self.planes(at, planes));
            }
            for ships in &side.ships {
                groups.entry(ships.column).or_default().push(self.ships(at, ships));
            }
            for (column, entries) in groups {
                self.grid(plan, &grid(column, wnd), column, &entries, &shown.pride)?;
            }
        }
        plan.lit_buttons.extend(find_direct(self.root, DISENGAGE).map(|button| button.path.clone()));
        self.weather(plan, &shown.weather)
    }

    fn flag_button(&self, plan: &mut ComposedPlan, name: &str, flag: Option<&Flag>, shown: &Shown) {
        let Some((flag, rect)) = flag.zip(self.place(name)) else { return };
        plan.lit_pictures.push(LitPicture { path: name.to_owned(), illustration: plan.illustrations.len(), over: texture(&flag.over), down: texture(&flag.down) });
        plan.illustrations.push((rect, texture(&flag.plain)));
        plan.extra_regions.push(GameWindowRegion {
            label: None,
            path: name.to_owned(),
            rect,
            clip: None,
            disabled: false,
            close: false,
            passthrough: false,
            view: None,
            preview: None,
            modified_views: Vec::new(),
            tooltip: shown.hovers.iter().find(|(held, _)| held == name).and_then(|(_, hover)| tooltip(hover)),
            alpha_mask: None,
            scroll: None,
        });
    }

    fn picture(&self, plan: &mut ComposedPlan, name: &str, picture: Option<&Picture>) {
        if let Some((picture, rect)) = picture.zip(self.place(name)) {
            plan.illustrations.push((rect, texture(picture)));
        }
    }

    fn place(&self, name: &str) -> Option<[f32; 4]> {
        let element = find_direct(self.root, name)?;
        if let Some(region) = self.layout.regions.iter().find(|region| region.path == element.path) {
            return Some(region.rect);
        }
        let (parent, _) = name.rsplit_once('/')?;
        let parent = find_direct(self.root, parent)?;
        let holder = self.layout.regions.iter().find(|region| region.path == parent.path)?.rect;
        let button = element.button()?;
        let [width, height] = icon_size(self.resources, std::str::from_utf8(&button.sprite).ok()?)?;
        let from = native_gui::control_anchor(button.orientation.unwrap_or_default(), [holder[2] as i32, holder[3] as i32]);
        Some([holder[0] + (from[0] + button.position[0]) as f32, holder[1] + (from[1] + button.position[1]) as f32, width as f32, height as f32])
    }

    fn ships(&self, side: usize, ships: &'a Ships) -> Entry<'a> {
        let mut labels = [String::new(), ships.count.to_string()];
        if side == 1 {
            labels.reverse();
        }
        if ships.unknown {
            labels = Default::default();
        }
        Entry {
            kind: if ships.column == Column::Sunk { NavalLayout::Sunk } else { NavalLayout::Ship },
            icon: self.drawn.icons.get(if ships.unknown { "" } else { &ships.sprite }),
            frame: 1 + i32::from((side == 0) != ships.leaving),
            labels,
            ships: Some(ships),
            flag: ships.flag.as_ref().filter(|_| !ships.unknown),
            title: &ships.title,
            hover: &ships.hover,
        }
    }

    fn planes(&self, side: usize, planes: &'a Planes) -> Entry<'a> {
        let color = if planes.grounded { 'R' } else { 'W' };
        let mut labels = [format!("\u{11}{color}{}/{}\u{11}!", planes.flying, planes.full), String::new()];
        if side == 1 {
            labels.reverse();
        }
        Entry {
            kind: if side == 0 { NavalLayout::AirLeft } else { NavalLayout::AirRight },
            icon: self.drawn.planes.get(&planes.icons),
            frame: 1 + i32::from(side == 0),
            labels,
            ships: None,
            flag: planes.flag.as_ref(),
            title: &planes.title,
            hover: &planes.hover,
        }
    }

    fn entry(&self, template: &Element, side: usize, held: &Entry<'_>) -> Result<(Layout, [i32; 2], Option<[i32; 2]>), GameWindowError> {
        let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
        let drawn = held.icon.and_then(|icon| icon_size(self.resources, icon));
        let mut size = match drawn {
            Some(size) => size,
            None => native_gui::container_frame(template, Some(viewport)).map_err(failed)?.size,
        };
        let escape = held.ships.and_then(|ships| ships.escape);
        let arrow = if side == 0 { "escape_icon_left" } else { "escape_icon_right" };
        let shows = |part: &str| {
            held.ships.is_some_and(|ships| match part {
                "icon_hidden" => ships.column == Column::Hidden,
                "escape_progress" => escape.is_some(),
                "pride" => ships.pride && !ships.unknown,
                "bar_str" | "bar_org" => ships.column != Column::Sunk && !ships.unknown,
                part => escape.is_some() && part == arrow,
            })
        };
        let mut flag = None;
        let layout = layout_window(template, self.resources, viewport, |instance| {
            match held.icon {
                Some(icon) => {
                    set_sprite_by_name(instance, template, "icon", icon);
                    set_frame_by_name(instance, template, "icon", held.frame);
                    if let Some(pride) = self.drawn.pride.filter(|_| shows("pride")) {
                        tint(instance, template, "icon", pride);
                    }
                }
                None => hide_by_name(instance, template, "icon"),
            }
            for part in PARTS.into_iter().filter(|part| !shows(part)) {
                hide_by_name(instance, template, part);
            }
            if let Some(ships) = held.ships {
                progress(instance, template, "bar_str", ships.strength);
                progress(instance, template, "bar_org", ships.organisation);
            }
            if let Some(escape) = escape {
                progress(instance, template, "escape_progress", escape);
            }
            for (name, text) in ["desc_left", "desc_right"].into_iter().zip(&held.labels) {
                set_text_by_name(instance, template, name, text.clone());
            }
            let hidden = |part: &str| !shows(part);
            size = naval_window::fit(instance, template, held.kind, size, escape.is_some(), &hidden, self.resources, &mut |_, _| {});
            flag = self.flag(instance, template, side, held.kind, size[0]);
        })?;
        Ok((layout, size, flag))
    }

    fn flag(&self, instance: &mut Instance, template: &Element, side: usize, kind: NavalLayout, width: i32) -> Option<[i32; 2]> {
        let [left, right] = ["desc_left", "desc_right"].map(|name| template.path_named(name));
        let (left, right) = (left?, right?);
        let held = if side == 0 { left } else { right };
        let (text, [from, to]) = (held.text_box()?, [left.text_box()?, right.text_box()?].map(|text| text.position[0]));
        let font = self.resources.font(&text.font)?;
        let space = font.glyph(' ').map_or(0, |glyph| glyph.advance);
        let (x, moved) = match kind {
            NavalLayout::Ship | NavalLayout::Sunk if side == 0 => (from, 0),
            NavalLayout::Ship | NavalLayout::Sunk => (width + to - FLAG_ADVANCE, 0),
            NavalLayout::AirLeft => (width - to + space, FLAG_ADVANCE + space * 2),
            NavalLayout::AirRight => (from - FLAG_ADVANCE, -FLAG_ADVANCE - space),
        };
        if let Ok(bound) = instance.control(template, held) {
            let [across, down] = bound.offset.unwrap_or_default();
            bound.offset = Some([across + moved, down]);
        }
        Some([x, text.position[1] + FLAG_DROP])
    }

    fn grid(&self, plan: &mut ComposedPlan, name: &str, column: Column, entries: &[Entry<'_>], pride: &Hover) -> Result<(), GameWindowError> {
        let Some(grid) = find_direct(self.root, name) else { return Ok(()) };
        let Some(holder) = self.layout.holders.iter().find(|holder| holder.path == grid.path) else { return Ok(()) };
        let template = self.template(naval_window::TEMPLATE)?;
        let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
        let side = usize::from(name.contains("right_wnd"));
        let laid = entries.iter().map(|entry| self.entry(template, side, entry)).collect::<Result<Vec<_>, _>>()?;
        let sized: Vec<(&Element, [i32; 2])> = laid.iter().map(|(_, size, _)| (template, *size)).collect();
        let rects = if column == Column::Sunk {
            let slots = native_gui::finalize_grid(grid, holder.content, viewport, &vec![template; laid.len()], holder.position).map_err(failed)?;
            slots.items.into_iter().zip(&sized).map(|(at, (_, size))| (at, *size)).collect()
        } else {
            naval_window::rectangles(grid, holder.content, viewport, &sized).map_err(failed)?
        };
        let places = native_gui::finalize_grid_resolved(grid, holder.content, &rects, holder.position).map_err(failed)?.places();
        for (at, (((layout, _, flag), entry), place)) in laid.into_iter().zip(entries).zip(places).enumerate() {
            if let Some((picture, at)) = entry.flag.zip(flag) {
                let [x, y] = [0, 1].map(|axis: usize| holder.logical[axis] + place[axis] + at[axis]);
                plan.illustrations.push(([x, y, TEXT_FLAG[0], TEXT_FLAG[1]].map(|value| value as f32), texture(picture)));
            }
            plan.text(&format!("{name}:{at}"), name, Ok(entry.title.to_owned()));
            plan.sub_windows.push(ComposedSubWindow {
                labels: BTreeMap::new(),
                views: BTreeMap::new(),
                before_part: holder.before,
                parts: holder.place(place, &layout),
                regions: holder.place_regions(place, &layout.regions),
                diagnostics: layout.diagnostics,
                root_window: naval_window::TEMPLATE.to_owned(),
                path_prefix: format!("{name}:{at}/"),
                close_paths: Vec::new(),
                tooltip_overrides: hovers(template, HOVERED.map(|part| (part, entry.hover)).into_iter().chain([("pride", pride)])),
            });
        }
        Ok(())
    }

    fn template(&self, name: &str) -> Result<&'a Element, GameWindowError> {
        self.guis.template(name.as_bytes()).ok_or_else(|| GameWindowError::refused(missing_window_refusal(name)))
    }

    fn icons(&self, plan: &mut ComposedPlan, name: &str, template: &str, sprite: &'static str, icons: &[(&str, i32, &Hover)], shown: Option<i32>) -> Result<(), GameWindowError> {
        let Some(grid) = find_direct(self.root, name) else { return Ok(()) };
        let Some(holder) = self.layout.holders.iter().find(|holder| holder.path == grid.path) else { return Ok(()) };
        let Some(entry) = self.guis.template(template.as_bytes()) else { return Ok(()) };
        let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
        let mut placed = native_gui::finalize_grid(grid, holder.content, viewport, &vec![entry; icons.len()], holder.position).map_err(failed)?;
        if let Some(shown) = shown {
            native_gui::overlap_trait_row(grid, holder.content, &mut placed, shown).map_err(failed)?;
        }
        for (at, ((icon, frame, hover), place)) in icons.iter().zip(placed.places()).enumerate() {
            let layout = layout_window(entry, self.resources, viewport, |instance| {
                if let Some(element) = entry.path_named(sprite)
                    && let Ok(bound) = instance.control(entry, element)
                {
                    bound.sprite = Some(icon.as_bytes().to_vec());
                    let _ = instance.set_frame(entry, element, *frame);
                }
            })?;
            plan.sub_windows.push(ComposedSubWindow {
                labels: BTreeMap::new(),
                views: BTreeMap::new(),
                before_part: holder.before,
                parts: holder.place(place, &layout),
                regions: holder.place_regions(place, &layout.regions),
                diagnostics: layout.diagnostics,
                root_window: template.to_owned(),
                path_prefix: format!("{name}:{at}/"),
                close_paths: Vec::new(),
                tooltip_overrides: hovers(entry, [(sprite, *hover)]),
            });
        }
        Ok(())
    }

    fn traits(&self, plan: &mut ComposedPlan, name: &str, admiral: Option<&Admiral>) -> Result<(), GameWindowError> {
        let icons: Vec<(&str, i32, &Hover)> = admiral.into_iter().flat_map(|held| &held.traits).filter_map(|(held, hover)| Some((self.drawn.icons.get(held)?.as_str(), 1, hover))).collect();
        self.icons(plan, name, TRAIT, "Background", &icons, Some(TRAITS_SHOWN))
    }

    fn weather(&self, plan: &mut ComposedPlan, weather: &[(String, Hover)]) -> Result<(), GameWindowError> {
        let icons = weather.iter().filter_map(|(key, hover)| Some((self.drawn.icons.get(key)?, hover)));
        let icons: Vec<(&str, i32, &Hover)> = icons.filter_map(|(text, hover)| text.split_once(':').map_or(Some((text.as_str(), 1, hover)), |(name, frame)| Some((name, frame.trim().parse().ok()?, hover)))).collect();
        self.icons(plan, "header_container/modifier_grid", MODIFIER, "icon", &icons, None)
    }
}
