
use super::{
    Drawn, HoverText, Values, Widget,
    binding::Bindings,
    gui::{self, Group, Retained, Row},
    gui_resources,
};
use std::{collections::BTreeMap, io, sync::Arc};
use viewer_native_gui::native_gui::{self, lifecycle, pointer::Input};
use viewer_native_gui::sprites::Zoom;

pub const PICKER_WINDOW: &str = "MapmodesInterface_Ingame";
pub const ALL_MODES_WINDOW: &str = "WindowWithAllMapModes_Standalone";
pub const SLOTS_WINDOW: &str = "WindowWithMapModeSlots";
pub const ASSIGN_WINDOW: &str = "WindowWithAllMapModes";
pub const TEMPLATES: &[&[u8]] = &[
    b"MapmodesInterface_Ingame",
    b"ConfigurableMapModeSlot",
    b"ConfigurableMapMode",
    b"WindowWithMapModeSlots",
    b"WindowWithAllMapModes",
    b"WindowWithAllMapModes_Standalone",
];

#[derive(Clone, Debug, PartialEq)]
pub struct ModeButton {
    pub token: String,
    pub frame: Option<u32>,
    pub sprite_name: Option<String>,
    pub unavailable: Option<String>,
    pub name: String,
    pub tooltip: String,
    pub description: String,
    pub hint: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Toggles {
    pub day_night: Option<bool>,
    pub player_counters: Option<bool>,
    pub counter_colors: Option<bool>,
    pub allied_plans: Option<bool>,
    pub fog: Option<bool>,
    pub radar: Option<bool>,
}

pub const TOGGLES: [&str; 6] = [
    "day_night_toggle",
    "player_counters_toggle",
    "button_counters_color_mode",
    "button_allied_plans",
    "button_fog",
    "button_radar",
];

impl Toggles {
    pub fn get(&self, name: &str) -> Option<bool> {
        match name {
            "day_night_toggle" => self.day_night,
            "player_counters_toggle" => self.player_counters,
            "button_counters_color_mode" => self.counter_colors,
            "button_allied_plans" => self.allied_plans,
            "button_fog" => self.fog,
            "button_radar" => self.radar,
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Open {
    #[default]
    None,
    All,
    Assign(usize),
}

pub struct State<'a> {
    pub four_buttons: bool,
    pub slots: &'a [ModeButton],
    pub configurable_from: usize,
    pub modes: &'a [ModeButton],
    pub selected: &'a str,
    pub toggles: Toggles,
    pub open: Open,
    pub click_info: &'a str,
    pub click_info_assign: &'a str,
    pub all_tooltip: &'a str,
    pub default_tooltip: &'a str,
    pub shortcuts: &'a [(usize, Option<String>)],
    pub over_root: &'a [[f32; 4]],
    pub over_modes: &'a [[f32; 4]],
}

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Slot(usize),
    All,
    Toggle(&'static str),
    Entry(String),
    SlotEntry(usize),
    Default,
    FindView,
    Minimap(super::minimap::Control),
    Find(super::find_view::Control),
    Window,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub rect: [f32; 4],
    pub control: Control,
    alpha: Option<std::sync::Arc<(native_gui::HitGeometry, [f32; 2])>>,
    pub click: Option<(String, Vec<u8>)>,
    pub disabled: bool,
    zoom: Option<Zoom>,
}

impl Placed {
    pub(crate) fn new(rect: [f32; 4], control: Control) -> Self {
        Self {
            rect,
            control,
            alpha: None,
            click: None,
            disabled: false,
            zoom: None,
        }
    }

    pub(crate) fn zoom(&mut self, zoom: Zoom) {
        self.rect = zoom.rect(self.rect);
        self.zoom = Some(zoom);
    }

    pub(crate) fn region(
        rect: [f32; 4],
        control: Control,
        region: &native_gui::Region,
        origin: [i32; 2],
        click: Option<(String, Vec<u8>)>,
    ) -> Option<Self> {
        let form = region.hit.as_ref().map(|hit| hit.form);
        if form == Some(native_gui::Hit::Through) {
            return None;
        }
        let alpha = region
            .hit
            .as_ref()
            .filter(|hit| hit.form == native_gui::Hit::Alpha)
            .map(|hit| std::sync::Arc::new((hit.clone(), origin.map(|value| value as f32))));
        Some(Self {
            rect,
            control,
            alpha,
            click,
            disabled: region.disabled,
            zoom: None,
        })
    }

    pub fn contains(&self, at: [f32; 2]) -> bool {
        viewer_runtime::geometry::contains(self.rect, at)
            && self.alpha.as_ref().is_none_or(|alpha| {
                let (hit, origin) = alpha.as_ref();
                let at = self.zoom.map_or(at, |zoom| zoom.unpoint(at));
                hit.contains([at[0] - origin[0], at[1] - origin[1]])
            })
    }
}

#[derive(Clone, Default)]
pub struct PickerDrawn {
    pub drawn: Drawn,
    pub controls: Vec<Placed>,
    pub clicked: Vec<(Control, usize)>,
    pub beside: f32,
    popup: Popup,
    find: Popup,
    window_at: Option<usize>,
}

#[derive(Clone, Default)]
struct Popup {
    drawn: Drawn,
    controls: Vec<Placed>,
}

impl Popup {
    fn again(&self) -> Self {
        Self { drawn: self.drawn.again(), controls: self.controls.clone() }
    }
}

pub fn pane_of(control: &Control) -> Option<super::stack::Pane> {
    use super::stack::Pane;
    match control {
        Control::Entry(_) | Control::SlotEntry(_) | Control::Default | Control::Window => Some(Pane::Modes),
        Control::Find(_) => Some(Pane::Find),
        Control::Slot(_) | Control::All | Control::Toggle(_) | Control::FindView | Control::Minimap(_) => None,
    }
}

impl PickerDrawn {
    fn again(&self) -> Self {
        Self {
            drawn: self.drawn.again(),
            controls: self.controls.clone(),
            clicked: Vec::new(),
            beside: self.beside,
            popup: self.popup.again(),
            find: self.find.again(),
            window_at: self.window_at,
        }
    }

    pub fn every_control(&self) -> impl Iterator<Item = &Placed> {
        self.controls.iter().chain(&self.popup.controls).chain(&self.find.controls)
    }

    pub fn popup_rects(&self) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.popup.controls.iter().filter(|placed| placed.control == Control::Window).map(|placed| placed.rect)
    }

    pub fn set_find(&mut self, drawn: Drawn, controls: Vec<Placed>) {
        self.find = Popup { drawn, controls };
    }

    pub fn stack(&mut self, order: &[super::stack::Pane]) {
        use super::stack::Pane;
        let first = self.drawn.batch.quads.len();
        for pane in order {
            let part = match pane {
                Pane::Window => {
                    self.window_at = Some(self.drawn.batch.quads.len());
                    continue;
                }
                Pane::Modes => std::mem::take(&mut self.popup),
                Pane::Find => std::mem::take(&mut self.find),
            };
            self.drawn.batch.append(&part.drawn.batch);
            self.drawn.tooltips.extend(part.drawn.tooltips);
            self.controls.extend(part.controls);
        }
        for part in [std::mem::take(&mut self.popup), std::mem::take(&mut self.find)] {
            self.drawn.batch.append(&part.drawn.batch);
            self.drawn.tooltips.extend(part.drawn.tooltips);
            self.controls.extend(part.controls);
        }
        for (index, quad) in self.drawn.batch.quads.iter_mut().enumerate().skip(first) {
            quad.layer = super::window_layer(index);
        }
    }

    pub fn under_window(&self) -> usize {
        self.window_at.unwrap_or(self.drawn.batch.quads.len())
    }
}

pub fn stacked_quads(picker: Option<PickerDrawn>, window: Option<Drawn>) -> Vec<viewer_native_gui::sprites::Quad> {
    let window = window.map(|drawn| drawn.batch.quads).unwrap_or_default();
    let mut quads = match picker {
        Some(picker) => {
            let at = picker.under_window();
            let mut quads = picker.drawn.batch.quads;
            let above = quads.split_off(at.min(quads.len()));
            quads.extend(window);
            quads.extend(above);
            quads
        }
        None => window,
    };
    for (index, quad) in quads.iter_mut().enumerate() {
        quad.layer = super::window_layer(index);
    }
    quads
}

impl PickerDrawn {

    pub fn put_under(&mut self, mut under: Drawn, controls: Vec<Placed>) {
        under.batch.append(&self.drawn.batch);
        self.drawn.batch = under.batch;
        for (index, quad) in self.drawn.batch.quads.iter_mut().enumerate() {
            quad.layer = super::window_layer(index);
        }
        under.tooltips.append(&mut self.drawn.tooltips);
        self.drawn.tooltips = under.tooltips;
        self.drawn.sounds.append(&mut under.sounds);
        self.drawn.refused.append(&mut under.refused);
        let above = std::mem::replace(&mut self.controls, controls);
        self.controls.extend(above);
    }

    pub fn control_at(&self, point: [f32; 2]) -> Option<&Control> {
        self.controls
            .iter()
            .rev()
            .find(|placed| placed.contains(point))
            .map(|placed| &placed.control)
    }
}

#[derive(Default)]
pub struct Picker {
    built: Option<(
        [i32; 2],
        viewer_native_gui::native_windows::NativeWindows,
    )>,
    root: Option<Retained>,
    list: Option<Retained>,
    list_root: Option<GrownList>,
    slots: Option<Retained>,
    generation: u64,
    last: Option<u64>,
    root_generation: Option<u64>,
    values: Values,
    controls: BTreeMap<String, Control>,
    above: Vec<[f32; 4]>,
    owners: Vec<(Part, Placed)>,
    held: Option<(Shown, PickerDrawn)>,
    zoom: Option<Zoom>,
}

struct GrownList {
    name: &'static str,
    rows: usize,
    root: Box<content_reader_gui::gui::native::Element>,
}

#[derive(Clone, Copy, PartialEq)]
struct Shown {
    fingerprint: u64,
    viewport: [i32; 2],
    text: super::TextScale,
    hovers: bool,
    advance: bool,
    place: Option<native_gui::pointer::Place>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Root,
    Slots,
    List,
}

fn hover(text: &str) -> Option<HoverText> {
    (!text.is_empty()).then(|| Arc::from(text))
}

fn button_name(button: usize, selected: bool) -> String {
    format!(
        "mapmode_button_{}{}",
        button + 1,
        if selected { "_s" } else { "" }
    )
}

pub fn button_of_slot(slot: usize, four_buttons: bool) -> Option<usize> {
    match slot {
        0..=2 => Some(slot),
        3 => four_buttons.then_some(3),
        _ => Some(slot),
    }
}

const BUTTONS: usize = 12;

impl Picker {
    pub fn holding(&self) -> bool {
        [&self.list, &self.slots, &self.root]
            .into_iter()
            .flatten()
            .any(Retained::holding)
    }

    pub fn highlighted(&self) -> Option<&str> {
        [&self.list, &self.slots, &self.root]
            .into_iter()
            .flatten()
            .find_map(Retained::highlighted)
    }

    pub fn pointing(&self) -> bool {
        [&self.root, &self.list, &self.slots]
            .into_iter()
            .flatten()
            .any(Retained::pointing)
    }

    pub fn animating(&self) -> bool {
        [&self.root, &self.list, &self.slots]
            .into_iter()
            .flatten()
            .any(Retained::active)
    }

    fn refresh_values(&mut self, state: &State<'_>, root: &content_reader_gui::gui::native::Element) {
        if self.root_generation == Some(self.generation) {
            return;
        }
        self.values = picker_values(state, root);
        self.controls = gui::elements(root)
            .into_iter()
            .filter_map(|(path, element)| {
                let leaf = path.rsplit('/').next().unwrap_or(&path);
                picker_control(leaf, state).map(|control| (element.path.clone(), control))
            })
            .collect();
        self.root_generation = Some(self.generation);
    }

    #[expect(clippy::too_many_arguments, reason = "the content and state, the window's extent, and the frame's clock and input")]
    pub fn draw(
        &mut self,
        content: &super::content::Content,
        state: &State<'_>,
        fingerprint: u64,
        extent: [f32; 2],
        text: super::TextScale,
        hovers: bool,
        time: f32,
        advance: bool,
        input: Option<Input>,
    ) -> io::Result<PickerDrawn> {
        let viewport = extent.map(|value| value as i32);
        let before = self.zoom;
        let input = input.map(|input| input.unzoomed(before));
        let screen = |at: [f32; 2]| before.map_or(at, |zoom| zoom.point(at));
        let windows = content.window_cache.at(extent.map(|value| value as u32))?;
        if self
            .built
            .as_ref()
            .is_none_or(|(size, built)| *size != viewport || !built.same(&windows))
        {
            *self = Self {
                built: Some((viewport, windows.clone())),
                ..Self::default()
            };
        }
        if self.last != Some(fingerprint) {
            self.last = Some(fingerprint);
            self.generation += 1;
        }
        let shown = Shown {
            fingerprint,
            viewport,
            text,
            hovers,
            advance,
            place: input.as_ref().and_then(|input| input.place),
        };
        let still = input
            .as_ref()
            .is_none_or(|input| input.buttons.is_empty() && !input.held);
        if still
            && !self.animating()
            && let Some((held, drawn)) = &self.held
            && *held == shown
        {
            return Ok(drawn.again());
        }
        self.held = None;
        let assets = content.assets.as_ref();
        let inventory = gui_resources::GuiAssets::new(assets, &Bindings::default());
        let resources = gui_resources::GuiResources::new(
            assets,
            &windows,
            &content.localisation,
            &content.small_flags,
            &content.large_flags,
            &inventory,
        );
        let tick = lifecycle::Tick { time, dt: 0.0 };
        let mut out = PickerDrawn::default();
        let root = gui::template(&windows, PICKER_WINDOW).map_err(super::invalid)?;
        self.refresh_values(state, root);
        let holder = [
            (Part::Root, &self.root),
            (Part::Slots, &self.slots),
            (Part::List, &self.list),
        ]
        .into_iter()
        .find(|(_, window)| window.as_ref().is_some_and(Retained::holding))
        .map(|(part, _)| part);
        let owners = std::mem::take(&mut self.owners);
        let owner = |at: [f32; 2]| {
            owners
                .iter()
                .rev()
                .find(|(_, placed)| placed.contains(at))
                .map(|(part, _)| *part)
        };
        let covered = |rects: &[[f32; 4]], at: [f32; 2]| rects.iter().any(|&rect| viewer_runtime::geometry::contains(rect, at));
        let shared = |me: Part| {
            input
                .as_ref()
                .map(|input| input.shared(holder, owner, me))
                .map(|input| if me == Part::Root { input } else { input.filter(|at| !covered(state.over_modes, screen(at))) })
        };
        let above = std::mem::take(&mut self.above);
        let root_input = shared(Part::Root).map(|input| {
            input.filter(|at| !covered(&above, at) && !covered(state.over_root, screen(at)))
        });
        let values = &self.values;
        let generation = self.generation;
        let retained = gui::ensure(&mut self.root, PICKER_WINDOW, root, viewport, &resources)
            .map_err(super::invalid)?;
        let frame = native_gui::container_frame(root, Some(viewport)).map_err(super::invalid)?;
        retained
            .instance
            .set_position(root, root, frame.at)
            .map_err(super::invalid)?;
        let Some(prepared) = retained.prepare(
            root,
            values,
            Vec::new(),
            &windows,
            &resources,
            tick,
            generation,
            advance,
            hovers,
            true,
            root_input
                .as_ref()
                .map(|input| input.local(frame.at.map(|value| value as f32))),
            &mut out.drawn.refused,
        ) else {
            return Ok(out);
        };
        out.drawn.sounds.extend(prepared.sounds.iter().cloned());
        out.clicked.extend(
            prepared
                .clicks
                .iter()
                .filter(|(key, _, _)| key.is_none())
                .filter_map(|(_, path, order)| Some((self.controls.get(path)?.clone(), *order))),
        );
        let origin = frame.at;
        if !gui::draw_prepared(
            &prepared.layout,
            &prepared.items,
            origin,
            &resources,
            &mut out.drawn,
        ) {
            return Ok(out);
        }
        for region in &prepared.layout.regions {
            let Some(rect) = gui::region_rect(region, origin) else {
                continue;
            };
            if let Some(control) = self.controls.get(&region.path) {
                let click = gui::click_sound(root, &region.path, &resources);
                out.controls
                    .extend(Placed::region(rect, control.clone(), region, origin, click));
            }
        }
        if hovers {
            gui::append_hovers(&mut out.drawn.tooltips, prepared.hovers, origin);
        }
        let cluster = art(&out.drawn.batch.quads);
        let root_controls = out.controls.len();
        let mut slot_controls = root_controls;
        let mut popup = PickerDrawn::default();
        match state.open {
            Open::None => {
                self.list = None;
                self.slots = None;
            }
            Open::All => {
                self.slots = None;
                draw_list(
                    &mut self.list,
                    &mut self.list_root,
                    ALL_MODES_WINDOW,
                    state,
                    None,
                    &windows,
                    &resources,
                    viewport,
                    tick,
                    generation,
                    advance,
                    hovers,
                    shared(Part::List),
                    &mut popup,
                )?;
            }
            Open::Assign(slot) => {
                draw_slots(
                    &mut self.slots,
                    state,
                    slot,
                    &windows,
                    &resources,
                    viewport,
                    tick,
                    generation,
                    advance,
                    hovers,
                    shared(Part::Slots),
                    &mut popup,
                )?;
                slot_controls = root_controls + popup.controls.len();
                draw_list(
                    &mut self.list,
                    &mut self.list_root,
                    ASSIGN_WINDOW,
                    state,
                    Some(slot),
                    &windows,
                    &resources,
                    viewport,
                    tick,
                    generation,
                    advance,
                    hovers,
                    shared(Part::List),
                    &mut popup,
                )?;
            }
        }
        out.clicked.append(&mut popup.clicked);
        out.drawn.sounds.append(&mut popup.drawn.sounds);
        for (reason, count) in std::mem::take(&mut popup.drawn.refused) {
            *out.drawn.refused.entry(reason).or_default() += count;
        }
        out.popup = Popup {
            drawn: popup.drawn,
            controls: popup.controls,
        };
        self.owners = out
            .every_control()
            .enumerate()
            .map(|(at, placed)| {
                let part = if at < root_controls {
                    Part::Root
                } else if at < slot_controls {
                    Part::Slots
                } else {
                    Part::List
                };
                (part, placed.clone())
            })
            .collect();
        self.above = out
            .every_control()
            .filter(|placed| placed.control == Control::Window)
            .map(|placed| placed.rect)
            .collect();
        self.zoom = cluster.and_then(|cluster| corner_zoom(cluster, extent, text));
        if let (Some(zoom), Some([x0, y0, _, _])) = (self.zoom, cluster) {
            for drawn in [&mut out.drawn, &mut out.popup.drawn] {
                drawn.zoom(zoom);
            }
            for placed in out.controls.iter_mut().chain(&mut out.popup.controls) {
                placed.zoom(zoom);
            }
            out.beside = zoom.point([x0, y0])[0] - x0;
        }
        self.held = Some((shown, out.again()));
        Ok(out)
    }
}

fn art(quads: &[viewer_native_gui::sprites::Quad]) -> Option<[f32; 4]> {
    quads
        .iter()
        .filter_map(viewer_native_gui::sprites::Quad::art_bounds)
        .map(|[x, y, w, h]| [x, y, x + w, y + h])
        .reduce(|[a, b, c, d], [e, f, g, h]| [a.min(e), b.min(f), c.max(g), d.max(h)])
}

pub(crate) fn corner_zoom([x0, y0, x1, y1]: [f32; 4], view: [f32; 2], super::TextScale(want): super::TextScale) -> Option<Zoom> {
    let [low, high] = [[x0, y0], [x1, y1]];
    let pivot = [0, 1].map(|axis| if low[axis] + high[axis] > view[axis] { high[axis] } else { low[axis] });
    let fit = [0, 1]
        .map(|axis| {
            let size = high[axis] - low[axis];
            let room = if pivot[axis] == high[axis] { pivot[axis] } else { view[axis] - pivot[axis] };
            if size > 0.0 { room / size } else { f32::INFINITY }
        })
        .into_iter()
        .fold(want, f32::min);
    let scale = fit.max(want.min(1.0));
    (scale != 1.0).then_some(Zoom { pivot, scale, shift: [0.0; 2] })
}

fn picker_control(leaf: &str, state: &State<'_>) -> Option<Control> {
    if leaf == "mapmodes_all" {
        return Some(Control::All);
    }
    if leaf == "open_find_view_button" {
        return Some(Control::FindView);
    }
    if let Some(toggle) = TOGGLES.iter().find(|name| **name == leaf) {
        return Some(Control::Toggle(toggle));
    }
    let number = leaf
        .strip_prefix("mapmode_button_")?
        .trim_end_matches("_s")
        .parse::<usize>()
        .ok()?;
    let button = number.checked_sub(1)?;
    (0..state.slots.len())
        .find(|&slot| button_of_slot(slot, state.four_buttons) == Some(button))
        .map(Control::Slot)
}

fn layout_name(four_buttons: bool) -> &'static str {
    if four_buttons {
        "4_button_mapmode"
    } else {
        "3_button_mapmode"
    }
}

fn authored_shortcut(root: &content_reader_gui::gui::native::Element, path: &str) -> Option<String> {
    let shortcut = root.path_named(path)?.button()?.shortcuts.first()?;
    std::str::from_utf8(shortcut).ok().map(str::to_owned)
}

pub fn shortcuts(
    content: &super::content::Content,
    extent: [f32; 2],
    four_buttons: bool,
    slots: usize,
) -> io::Result<Vec<(Control, String)>> {
    let windows = content.window_cache.at(extent.map(|value| value as u32))?;
    let root = gui::template(&windows, PICKER_WINDOW).map_err(super::invalid)?;
    Ok(shortcuts_in(root, four_buttons, slots))
}

pub fn authored_names(content: &super::content::Content, extent: [f32; 2]) -> io::Result<Vec<(Control, Result<Vec<u8>, String>)>> {
    use super::{find_view, minimap};
    let windows = content.window_cache.at(extent.map(|value| value as u32))?;
    let named = |template: &str, path: &str| -> Result<Vec<u8>, String> {
        let element = gui::template(&windows, template).ok().and_then(|root| root.path_named(path));
        let authored = element.and_then(|element| {
            Some(element.common.tooltip_key.clone())
                .filter(|key| !key.is_empty())
                .or_else(|| element.button().map(|button| button.text.clone()).filter(|text| !text.is_empty()))
        });
        authored.ok_or_else(|| path.to_owned())
    };
    let mut out = vec![
        (Control::All, named(PICKER_WINDOW, "mapmodes_all")),
        (Control::FindView, named(PICKER_WINDOW, "open_find_view_button")),
        (Control::Default, named(SLOTS_WINDOW, "default")),
        (Control::Find(find_view::Control::Find), named(find_view::WINDOW, "find_button")),
        (Control::Find(find_view::Control::Home), named(find_view::WINDOW, "goto_home_button")),
        (Control::Find(find_view::Control::Back), named(find_view::WINDOW, "back_button")),
        (Control::Minimap(minimap::Control::Handle), named(minimap::WINDOW, "handle")),
    ];
    out.extend(TOGGLES.into_iter().map(|name| (Control::Toggle(name), named(PICKER_WINDOW, name))));
    Ok(out)
}

fn shortcuts_in(
    root: &content_reader_gui::gui::native::Element,
    four_buttons: bool,
    slots: usize,
) -> Vec<(Control, String)> {
    let layout = layout_name(four_buttons);
    let mut out = Vec::new();
    for slot in 0..slots {
        if let Some(button) = button_of_slot(slot, four_buttons)
            && let Some(shortcut) =
                authored_shortcut(root, &format!("{layout}/{}", button_name(button, false)))
        {
            out.push((Control::Slot(slot), shortcut));
        }
    }
    for name in TOGGLES {
        if let Some(shortcut) = authored_shortcut(root, name) {
            out.push((Control::Toggle(name), shortcut));
        }
    }
    if let Some(shortcut) = authored_shortcut(root, "mapmodes_all") {
        out.push((Control::All, shortcut));
    }
    if let Some(shortcut) = authored_shortcut(root, "open_find_view_button") {
        out.push((Control::FindView, shortcut));
    }
    out
}

fn picker_values(state: &State<'_>, root: &content_reader_gui::gui::native::Element) -> Values {
    let mut values = Values::new();
    let layout = layout_name(state.four_buttons);
    let other = layout_name(!state.four_buttons);
    values.insert(
        other.to_owned(),
        Widget {
            hidden: true,
            ..Default::default()
        },
    );
    for hidden in [
        "social_view_interface_window",
        "tutorial_highlight_default_mapmode",
        "logistics_tutorial_glow",
        "logistics_tutorial_glow_1",
        "logistics_tutorial_glow_2",
    ] {
        let path = if hidden.starts_with("social") {
            hidden.to_owned()
        } else {
            format!("{layout}/{hidden}")
        };
        values.insert(
            path,
            Widget {
                hidden: true,
                ..Default::default()
            },
        );
    }
    let mut used = [false; BUTTONS];
    for (slot, mode) in state.slots.iter().enumerate() {
        let Some(button) = button_of_slot(slot, state.four_buttons) else {
            continue;
        };
        if button >= BUTTONS {
            continue;
        }
        used[button] = true;
        let selected = mode.token == state.selected;
        let large = button < if state.four_buttons { 4 } else { 3 };
        let tooltip = if slot >= state.configurable_from {
            state.click_info_assign
        } else {
            state.click_info
        };
        for shown in [false, true] {
            let path = format!("{layout}/{}", button_name(button, shown));
            let shortcut = match state.shortcuts.iter().find(|(held, _)| *held == slot) {
                Some((_, given)) => given.clone(),
                None => authored_shortcut(root, &path),
            }
            .map(|shortcut| super::tooltips::shortcut_keycaps(&shortcut))
            .unwrap_or_default();
            let mut widget = Widget {
                hidden: shown != selected,
                enabled: mode.unavailable.is_some().then_some(false),
                tooltip: hover(&match (&mode.unavailable, &mode.hint) {
                    (Some(why), _) => format!("{}\n{why}", mode.tooltip),
                    (None, Some(hint)) => format!("{}\n{hint}\n{tooltip}", mode.tooltip),
                    (None, None) => format!("{}\n{tooltip}", mode.tooltip),
                }),
                tooltip_description: hover(&mode.description),
                tooltip_shortcut: hover(&shortcut),
                hover_owned: true,
                ..Default::default()
            };
            if let (true, Some(frame)) = (large, mode.frame) {
                widget.frame = Some(frame);
            } else if let Some(frame) = mode.frame {
                widget.frame = Some(frame);
                widget.sprite = Some(
                    if shown {
                        "GFX_mapmode_buttons_selected_small"
                    } else {
                        "GFX_mapmode_buttons_deselected_small"
                    }
                    .to_owned(),
                );
            } else if let Some(name) = &mode.sprite_name {
                widget.sprite = Some(format!(
                    "GFX_mapmode_buttons_{}_small_{name}",
                    if shown { "selected" } else { "deselected" }
                ));
            }
            values.insert(path, widget);
        }
    }
    for (button, used) in used.into_iter().enumerate() {
        if !used {
            for shown in [false, true] {
                values.insert(
                    format!("{layout}/{}", button_name(button, shown)),
                    Widget {
                        hidden: true,
                        ..Default::default()
                    },
                );
            }
        }
    }
    for name in TOGGLES {
        let state = state.toggles.get(name);
        values.insert(
            name.to_owned(),
            Widget {
                enabled: Some(state.is_some()),
                frame: Some(u32::from(state == Some(true))),
                ..Default::default()
            },
        );
    }
    values.insert(
        "mapmodes_all".to_owned(),
        Widget {
            tooltip: hover(state.all_tooltip),
            hover_owned: true,
            ..Default::default()
        },
    );
    values
}

fn entry_values(mode: &ModeButton, selected: bool, shortcut: Option<&str>) -> Values {
    let mut values = Values::new();
    values.insert(
        "name".to_owned(),
        Widget {
            text: Some(mode.name.clone()),
            ..Default::default()
        },
    );
    values.insert(
        "bg".to_owned(),
        Widget {
            text: Some(String::new()),
            enabled: mode.unavailable.is_some().then_some(false),
            tooltip: hover(&match (&mode.unavailable, &mode.hint) {
                (Some(why), _) | (None, Some(why)) => format!("{}\n{why}", mode.tooltip),
                (None, None) => mode.tooltip.clone(),
            }),
            tooltip_description: hover(&mode.description),
            hover_owned: true,
            ..Default::default()
        },
    );
    values.insert(
        "shortcut".to_owned(),
        Widget {
            text: Some(shortcut.unwrap_or_default().to_owned()),
            ..Default::default()
        },
    );
    for (name, shown) in [("icon_selected", true), ("icon_deselected", false)] {
        let mut widget = Widget {
            hidden: shown != selected,
            ..Default::default()
        };
        match (&mode.frame, &mode.sprite_name) {
            (Some(frame), _) => widget.frame = Some(*frame),
            (None, Some(name)) => {
                widget.sprite = Some(format!(
                    "GFX_mapmode_buttons_{}_small_{name}",
                    if shown { "selected" } else { "deselected" }
                ))
            }
            (None, None) => {}
        }
        values.insert(name.to_owned(), widget);
    }
    values
}

#[expect(clippy::too_many_arguments, reason = "the retained list, its state and assignment, the window's resources, and the frame's clock and input")]
fn draw_list(
    kept: &mut Option<Retained>,
    grown_root: &mut Option<GrownList>,
    name: &'static str,
    state: &State<'_>,
    assigning: Option<usize>,
    windows: &viewer_native_gui::native_windows::NativeWindows,
    resources: &gui_resources::GuiResources<'_>,
    viewport: [i32; 2],
    tick: lifecycle::Tick,
    generation: u64,
    advance: bool,
    hovers: bool,
    input: Option<Input>,
    out: &mut PickerDrawn,
) -> io::Result<()> {
    let scripted = state
        .modes
        .iter()
        .filter(|mode| mode.frame.is_none())
        .count();
    if grown_root
        .as_ref()
        .is_none_or(|grown| grown.name != name || grown.rows != scripted)
    {
        let root = grown(gui::template(windows, name).map_err(super::invalid)?, scripted)
            .map_err(super::invalid)?;
        *grown_root = Some(GrownList { name, rows: scripted, root: Box::new(root) });
        *kept = None;
    }
    let root: &content_reader_gui::gui::native::Element =
        &grown_root.as_ref().expect("grown above").root;
    let retained = gui::ensure(kept, name, root, viewport, resources).map_err(super::invalid)?;
    let selected = |mode: &ModeButton| match assigning {
        Some(slot) => state
            .slots
            .get(slot)
            .is_some_and(|held| held.token == mode.token),
        None => mode.token == state.selected,
    };
    let picker = gui::template(windows, PICKER_WINDOW).map_err(super::invalid)?;
    let layout = layout_name(state.four_buttons);
    let slot_shortcut = |mode: &ModeButton| {
        let slot = state
            .slots
            .iter()
            .position(|held| held.token == mode.token)?;
        let button = button_of_slot(slot, state.four_buttons)?;
        authored_shortcut(picker, &format!("{layout}/{}", button_name(button, false)))
    };
    let shortcuts: Vec<Option<String>> = state.modes.iter().map(slot_shortcut).collect();
    let values: Vec<Values> = state
        .modes
        .iter()
        .zip(&shortcuts)
        .map(|(mode, shortcut)| entry_values(mode, selected(mode), shortcut.as_deref()))
        .collect();
    let groups = vec![Group {
        path: "slots".into(),
        rows: state
            .modes
            .iter()
            .zip(&values)
            .map(|(mode, values)| Row {
                naval_layout: None,
                key: mode.token.clone(),
                template: "ConfigurableMapMode",
                values,
                explicit: None,
            })
            .collect(),
    }];
    let window_values = Values::new();
    draw_window(
        retained,
        root,
        &window_values,
        groups,
        windows,
        resources,
        viewport,
        tick,
        generation,
        advance,
        hovers,
        input,
        out,
        |key| Some(Control::Entry(key.to_owned())),
    )
}

#[expect(clippy::too_many_arguments, reason = "the retained slots, their state and assignment, the window's resources, and the frame's clock and input")]
fn draw_slots(
    kept: &mut Option<Retained>,
    state: &State<'_>,
    assigning: usize,
    windows: &viewer_native_gui::native_windows::NativeWindows,
    resources: &gui_resources::GuiResources<'_>,
    viewport: [i32; 2],
    tick: lifecycle::Tick,
    generation: u64,
    advance: bool,
    hovers: bool,
    input: Option<Input>,
    out: &mut PickerDrawn,
) -> io::Result<()> {
    let root = gui::template(windows, SLOTS_WINDOW).map_err(super::invalid)?;
    let retained =
        gui::ensure(kept, SLOTS_WINDOW, root, viewport, resources).map_err(super::invalid)?;
    let configurable: Vec<_> = state
        .slots
        .iter()
        .enumerate()
        .skip(state.configurable_from)
        .collect();
    let values: Vec<Values> = configurable
        .iter()
        .map(|(slot, mode)| slot_values(mode, *slot == assigning))
        .collect();
    let groups = vec![Group {
        path: "slots".into(),
        rows: configurable
            .iter()
            .zip(&values)
            .map(|((slot, _), values)| Row {
                naval_layout: None,
                key: slot.to_string(),
                template: "ConfigurableMapModeSlot",
                values,
                explicit: None,
            })
            .collect(),
    }];
    let label = root
        .path_named("default")
        .and_then(|element| element.button())
        .filter(|button| !button.text.is_empty())
        .map_or_else(String::new, |button| {
            native_gui::Resources::localisation(resources).localise(&button.text).unwrap_or_else(|_| String::from_utf8_lossy(&button.text).into_owned())
        });
    let window_values = slots_window_values(state.default_tooltip, &label);
    draw_window(
        retained,
        root,
        &window_values,
        groups,
        windows,
        resources,
        viewport,
        tick,
        generation,
        advance,
        hovers,
        input,
        out,
        |key| key.parse().ok().map(Control::SlotEntry),
    )
}

fn slot_values(mode: &ModeButton, assigning: bool) -> Values {
    let mut values = Values::new();
    values.insert(
        "name".to_owned(),
        Widget {
            text: Some(mode.name.clone()),
            ..Default::default()
        },
    );
    values.insert(
        "bg".to_owned(),
        Widget {
            text: Some(String::new()),
            frame: Some(u32::from(assigning)),
            ..Default::default()
        },
    );
    values
}

fn slots_window_values(tooltip: &str, label: &str) -> Values {
    let mut values = Values::new();
    values.insert(
        "default".to_owned(),
        Widget {
            text: Some(label.to_owned()),
            tooltip: hover(tooltip),
            hover_owned: true,
            ..Default::default()
        },
    );
    values
}

fn grown(
    root: &content_reader_gui::gui::native::Element,
    rows: usize,
) -> Result<content_reader_gui::gui::native::Element, String> {
    use content_reader_gui::gui::native::Fields;
    if rows == 0 {
        return Ok(root.clone());
    }
    let slot = root
        .path_named("slots")
        .and_then(|slots| slots.grid())
        .ok_or_else(|| format!("{} has no slots grid", root.path))?
        .slot_size
        .size[1];
    if slot.percent || slot.from_position || slot.auto {
        return Err(format!(
            "{}'s slot height is relative, which the list's growth does not measure",
            root.path
        ));
    }
    let extra = i32::try_from(rows)
        .ok()
        .and_then(|rows| rows.checked_mul(slot.value))
        .ok_or_else(|| format!("{} cannot grow by {rows} rows", root.path))?;
    let mut root = root.clone();
    let Fields::Container(container) = &mut root.fields else {
        return Err(format!("{} is not a containerWindowType", root.path));
    };
    container.size.size[1].value += extra;
    for position in [
        &mut container.position,
        &mut container.show_position,
        &mut container.hide_position,
    ] {
        position.y.value -= extra;
    }
    Ok(root)
}

#[expect(clippy::too_many_arguments, reason = "the retained window, its root, values and groups, its resources, and the frame's clock and input")]
fn draw_window(
    retained: &mut Retained,
    root: &content_reader_gui::gui::native::Element,
    values: &Values,
    groups: Vec<Group<'_>>,
    windows: &viewer_native_gui::native_windows::NativeWindows,
    resources: &gui_resources::GuiResources<'_>,
    viewport: [i32; 2],
    tick: lifecycle::Tick,
    generation: u64,
    advance: bool,
    hovers: bool,
    input: Option<Input>,
    out: &mut PickerDrawn,
    entry: impl Fn(&str) -> Option<Control>,
) -> io::Result<()> {
    let frame = native_gui::container_frame(root, Some(viewport)).map_err(super::invalid)?;
    retained
        .instance
        .set_position(root, root, frame.at)
        .map_err(super::invalid)?;
    let Some(prepared) = retained.prepare(
        root,
        values,
        groups,
        windows,
        resources,
        tick,
        generation,
        advance,
        hovers,
        true,
        input
            .as_ref()
            .map(|input| input.local(frame.at.map(|value| value as f32))),
        &mut out.drawn.refused,
    ) else {
        return Ok(());
    };
    out.drawn.sounds.extend(prepared.sounds.iter().cloned());
    let origin = frame.at;
    if !gui::draw_prepared(
        &prepared.layout,
        &prepared.items,
        origin,
        resources,
        &mut out.drawn,
    ) {
        return Ok(());
    }
    out.controls.push(Placed::new(
        [
            origin[0] as f32,
            origin[1] as f32,
            prepared.layout.size[0] as f32,
            prepared.layout.size[1] as f32,
        ],
        Control::Window,
    ));
    let named: BTreeMap<_, _> = gui::elements(root)
        .into_iter()
        .map(|(path, element)| (element.path.clone(), path))
        .collect();
    for region in &prepared.layout.regions {
        if named.get(&region.path).map(String::as_str) == Some("default")
            && let Some(rect) = gui::region_rect(region, origin)
        {
            let click = gui::click_sound(root, &region.path, resources);
            out.controls
                .extend(Placed::region(rect, Control::Default, region, origin, click));
        }
    }
    for (_, key, region) in &prepared.entries {
        if let Some(rect) = gui::region_rect(region, origin)
            && let Some(control) = entry(key)
        {
            out.controls
                .extend(Placed::region(rect, control, region, origin, None));
        }
    }
    out.clicked
        .extend(prepared.clicks.iter().filter_map(|(key, path, order)| {
            let control = match key {
                Some(key) => entry(key),
                None => (named.get(path).map(String::as_str) == Some("default"))
                    .then_some(Control::Default),
            };
            Some((control?, *order))
        }));
    if hovers {
        gui::append_hovers(&mut out.drawn.tooltips, prepared.hovers, origin);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_every_mode_draws_each_row_on_every_frame_it_is_open() {
        let (folder, assets, _) = crate::assets::tests::synthetic_assets("all_modes_list", "", |_| {});
        let windows = viewer_native_gui::native_windows::NativeWindows::read(
            br#"guiTypes = {
                containerWindowType = { name = unit_counter_navy }
                containerWindowType = { name = naval_combat_mapicon }
                containerWindowType = { name = MapmodesInterface_Ingame }
                containerWindowType = { name = ConfigurableMapMode size = { width = 160 height = 20 }
                    instantTextBoxType = { name = name font = "fixture_font" maxWidth = 140 maxHeight = 19 }
                    instantTextBoxType = { name = shortcut font = "fixture_font" maxWidth = 140 maxHeight = 19 } }
                containerWindowType = { name = WindowWithAllMapModes_Standalone position = { x = -255 y = -292 }
                    size = { width = 180 height = 296 } Orientation = lower_RIGHT
                    gridboxtype = { name = slots position = { x = 2 y = 5 } size = { width = 160 height = 284 }
                        slotsize = { width = 160 height = 22 } max_slots_horizontal = 1 } } }"#,
            [1920, 1080],
        )
        .unwrap();
        let inventory = gui_resources::GuiAssets::new(&assets, &Bindings::default());
        let localisation = Default::default();
        let flags = crate::assets::tests::synthetic_flags(&assets);
        let resources = gui_resources::GuiResources::new(&assets, &windows, &localisation, flags, flags, &inventory);
        let mode = |token: &str| ModeButton {
            token: token.to_owned(),
            frame: Some(0),
            sprite_name: None,
            unavailable: None,
            name: token.to_owned(),
            tooltip: String::new(),
            description: String::new(),
            hint: None,
        };
        let modes = [mode("states"), mode("diplomacy"), mode("ideology")];
        let state = State {
            four_buttons: true,
            slots: &[],
            configurable_from: 4,
            modes: &modes,
            selected: "default",
            toggles: Toggles::default(),
            open: Open::All,
            click_info: "",
            click_info_assign: "",
            all_tooltip: "",
            default_tooltip: "",
            shortcuts: &[],
            over_root: &[],
            over_modes: &[],
        };
        let (mut kept, mut grown) = (None, None);
        for frame in 0..3 {
            let mut out = PickerDrawn::default();
            draw_list(&mut kept, &mut grown, ALL_MODES_WINDOW, &state, None, &windows, &resources, [1920, 1080], lifecycle::Tick { time: frame as f32 / 60.0, dt: 1.0 / 60.0 }, 1, true, false, None, &mut out)
                .unwrap();
            let lost: Vec<_> = out.drawn.refused.keys().filter(|why| why.contains("is not an element") || why.contains("is not drawn")).collect();
            assert!(lost.is_empty(), "frame {frame}: {lost:?}");
            let rows: Vec<_> = out.controls.iter().filter_map(|placed| match &placed.control {
                Control::Entry(token) => Some(token.as_str()),
                _ => None,
            }).collect();
            assert_eq!(rows, ["states", "diplomacy", "ideology"], "frame {frame}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn every_text_a_modes_row_or_slot_shows_is_bound_so_none_falls_back_to_a_dash() {
        content_reader_script::test_game::enter();
        let windows = viewer_native_gui::native_windows::NativeWindows::read(
            br#"guiTypes = {
                containerWindowType = { name = unit_counter_navy }
                containerWindowType = { name = naval_combat_mapicon }
                containerWindowType = { name = MapmodesInterface_Ingame }
                containerWindowType = { name = ConfigurableMapMode size = { width = 160 height = 20 }
                    buttonType = { name = "bg" font = "hoi_16mbs" buttontext = "" }
                    instantTextBoxType = { name = "name" font = "hoi_18mbs" text = "" }
                    instantTextBoxType = { name = "shortcut" font = "hoi_18mbs" text = "Hi!" } }
                containerWindowType = { name = ConfigurableMapModeSlot size = { width = 160 height = 20 }
                    buttonType = { name = "bg" font = "hoi_16mbs" buttontext = "" }
                    instantTextBoxType = { name = "name" font = "hoi_18mbs" text = "" } }
                containerWindowType = { name = WindowWithMapModeSlots
                    buttonType = { name = "default" font = "hoi_16mbs" buttontext = "DEFAULT" } } }"#,
            [1920, 1080],
        )
        .unwrap();
        let mode = ModeButton { token: "states".into(), frame: Some(1), sprite_name: None, unavailable: None, name: "States".into(), tooltip: String::new(), description: String::new(), hint: None };
        let with_text = |template: &str| -> Vec<String> {
            gui::elements(gui::template(&windows, template).unwrap())
                .into_iter()
                .filter(|(_, element)| element.text_box().is_some() || element.button().is_some_and(|button| !button.font.is_empty()))
                .map(|(path, _)| path.rsplit('/').next().unwrap_or(&path).to_owned())
                .collect()
        };
        let row = entry_values(&mode, false, None);
        for name in with_text("ConfigurableMapMode") {
            assert!(row.get(&name).is_some_and(|widget| widget.text.is_some()), "the All Map Modes row leaves {name} unbound, so it reads as a dash");
        }
        assert_eq!(row["bg"].text.as_deref(), Some(""), "the row's button shows no text, as the game draws it");
        assert_eq!(row["shortcut"].text.as_deref(), Some(""), "a mode with no shortcut shows nothing in its place");
        let slot = slot_values(&mode, false);
        for name in with_text("ConfigurableMapModeSlot") {
            assert!(slot.get(&name).is_some_and(|widget| widget.text.is_some()), "the assignment's slot row leaves {name} unbound");
        }
        let window = slots_window_values("", "Default");
        assert_eq!(window["default"].text.as_deref(), Some("Default"), "Default reads the game's own word for its authored text");
    }

    #[test]
    fn the_cluster_grows_with_the_font_size_from_its_corner_and_stays_in_the_view() {
        use crate::TextScale;
        let cluster = [1845.0, 840.0, 1920.0, 1080.0];
        assert_eq!(corner_zoom(cluster, [1920.0, 1080.0], TextScale::default()), None, "at the default size the cluster is the game's");
        let zoom = corner_zoom(cluster, [1920.0, 1080.0], TextScale(1.25)).expect("it grows with the text");
        assert_eq!((zoom.pivot, zoom.scale), ([1920.0, 1080.0], 1.25), "about the corner it rests in");
        assert_eq!(zoom.point([1845.0, 840.0]), [1826.25, 780.0], "so it grows into the map, and the minimap beside it moves over by as much");
        assert_eq!(corner_zoom(cluster, [1920.0, 1080.0], TextScale(0.75)).map(|zoom| zoom.scale), Some(0.75), "and shrinks with it");
        let tile = [325.0, 10.0, 400.0, 250.0];
        let zoom = corner_zoom(tile, [400.0, 250.0], TextScale(1.25)).expect("in a small tile it grows as far as the view allows");
        assert!((zoom.scale - 250.0 / 240.0).abs() < 1e-4, "{}", zoom.scale);
        assert_eq!(corner_zoom([325.0, 0.0, 400.0, 240.0], [400.0, 200.0], TextScale(1.25)), None, "and is never drawn smaller than the game draws it to fit");
    }

    #[test]
    fn slots_take_the_large_buttons_then_the_small_ones() {
        assert_eq!(button_of_slot(0, false), Some(0));
        assert_eq!(button_of_slot(3, true), Some(3));
        assert_eq!(button_of_slot(3, false), None);
        assert_eq!(button_of_slot(4, false), Some(4));
        assert_eq!(button_of_slot(10, true), Some(10));
    }

    #[test]
    fn the_topmost_control_under_the_pointer_takes_the_click() {
        let drawn = PickerDrawn {
            controls: vec![
                Placed::new([0.0, 0.0, 100.0, 50.0], Control::Window),
                Placed::new([10.0, 10.0, 20.0, 20.0], Control::Slot(1)),
            ],
            ..PickerDrawn::default()
        };
        assert_eq!(drawn.control_at([15.0, 15.0]), Some(&Control::Slot(1)));
        assert_eq!(drawn.control_at([60.0, 15.0]), Some(&Control::Window));
        assert_eq!(drawn.control_at([30.0, 15.0]), Some(&Control::Window));
        assert_eq!(drawn.control_at([100.0, 15.0]), None);
    }

    fn part(texture: usize, rect: [f32; 4]) -> Drawn {
        let mut drawn = Drawn::default();
        drawn.batch.quads.push(viewer_native_gui::sprites::Quad {
            texture,
            rect,
            uv: [0.0; 4],
            color: [1.0; 4],
            rotation: None,
            layer: 0,
            shade: 0.0,
            exact: None,
            anchor: None,
            present: None,
            zoom: None,
        });
        drawn
    }

    #[test]
    fn the_map_windows_draw_and_take_the_pointer_in_the_order_they_were_opened_or_pressed() {
        use crate::find_view::Control as FindControl;
        use crate::stack::{Pane, Stack};
        let (cluster, list, find, window) = (1, 2, 3, 4);
        let shown = |stack: &Stack| {
            let mut drawn = PickerDrawn {
                drawn: part(cluster, [900.0, 500.0, 100.0, 100.0]),
                controls: vec![Placed::new([900.0, 500.0, 100.0, 100.0], Control::Slot(0))],
                ..PickerDrawn::default()
            };
            drawn.popup = Popup { drawn: part(list, [800.0, 300.0, 180.0, 300.0]), controls: vec![Placed::new([800.0, 300.0, 180.0, 300.0], Control::Window), Placed::new([810.0, 320.0, 160.0, 20.0], Control::Entry("states".into()))] };
            drawn.set_find(part(find, [780.0, 60.0, 260.0, 300.0]), vec![Placed::new([780.0, 60.0, 260.0, 300.0], Control::Find(FindControl::Window)), Placed::new([800.0, 320.0, 200.0, 22.0], Control::Find(FindControl::Home))]);
            drawn.stack(stack.order());
            drawn
        };
        let drawn_order = |drawn: PickerDrawn| -> Vec<usize> {
            let mut quads = stacked_quads(Some(drawn), Some(part(window, [0.0, 0.0, 400.0, 400.0])));
            quads.sort_by_key(|quad| quad.layer);
            quads.iter().map(|quad| quad.texture).collect()
        };
        let mut stack = Stack::default();
        stack.settle(|pane| pane == Pane::Modes);
        stack.settle(|pane| matches!(pane, Pane::Modes | Pane::Find));
        let drawn = shown(&stack);
        assert_eq!(drawn.control_at([820.0, 330.0]), Some(&Control::Find(FindControl::Home)), "Go Home, opened over the list, takes the press where they overlap");
        assert_eq!(drawn_order(drawn), [cluster, list, find, window], "Find draws over the list, and a window not open draws over every pane");
        stack.raise(Pane::Modes);
        let drawn = shown(&stack);
        assert_eq!(drawn.control_at([820.0, 330.0]), Some(&Control::Entry("states".into())), "pressing the list brings it back over Find");
        assert_eq!(drawn_order(drawn), [cluster, find, list, window]);
        stack.settle(|_| true);
        assert_eq!(drawn_order(shown(&stack)), [cluster, find, list, window], "a game window opened last draws over every pane");
        stack.raise(Pane::Modes);
        stack.raise(Pane::Find);
        assert_eq!(stack.order(), [Pane::Window, Pane::Modes, Pane::Find]);
        assert_eq!(drawn_order(shown(&stack)), [cluster, window, list, find], "panes pressed after the window draw over it, and the window stays over the cluster");
    }

    #[test]
    fn the_find_view_button_opens_the_find_view_by_click_and_shortcut() {
        content_reader_script::test_game::enter();
        let windows = viewer_native_gui::native_windows::NativeWindows::read(
            b"guiTypes = { containerWindowType = { name = unit_counter_navy }               containerWindowType = { name = naval_combat_mapicon }               containerWindowType = { name = MapmodesInterface_Ingame                 buttonType = { name = open_find_view_button shortcut = \"ctrl+f\" } } }",
            [1280, 720],
        )
        .unwrap();
        let root = gui::template(&windows, PICKER_WINDOW).unwrap();
        let state = State {
            four_buttons: false,
            slots: &[],
            configurable_from: 4,
            modes: &[],
            selected: "default",
            toggles: Toggles::default(),
            open: Open::None,
            click_info: "",
            click_info_assign: "",
            all_tooltip: "",
            default_tooltip: "",
            shortcuts: &[],
            over_root: &[],
            over_modes: &[],
        };
        assert!(
            picker_values(&state, root)
                .get("open_find_view_button")
                .is_none_or(|widget| widget.enabled != Some(false))
        );
        assert_eq!(
            picker_control("open_find_view_button", &state),
            Some(Control::FindView)
        );
        assert!(
            shortcuts_in(root, false, 0).contains(&(Control::FindView, "ctrl+f".to_owned()))
        );
    }

    #[test]
    fn buttons_show_their_modes_frame_whatever_the_slot() {
        content_reader_script::test_game::enter();
        let windows = viewer_native_gui::native_windows::NativeWindows::read(
            b"guiTypes = { containerWindowType = { name = unit_counter_navy } \
              containerWindowType = { name = naval_combat_mapicon } \
              containerWindowType = { name = MapmodesInterface_Ingame } }",
            [1280, 720],
        )
        .unwrap();
        let root = gui::template(&windows, PICKER_WINDOW).unwrap();
        let mode = |token: &str, frame| ModeButton {
            token: token.to_owned(),
            frame: Some(frame),
            sprite_name: None,
            unavailable: None,
            name: String::new(),
            tooltip: String::new(),
            description: String::new(),
            hint: None,
        };
        let slots = [
            mode("default", 0),
            mode("navy", 2),
            mode("air", 1),
            mode("supply", 5),
        ];
        let state = State {
            four_buttons: false,
            slots: &slots,
            configurable_from: 4,
            modes: &[],
            selected: "default",
            toggles: Toggles::default(),
            open: Open::None,
            click_info: "",
            click_info_assign: "",
            all_tooltip: "",
            default_tooltip: "",
            shortcuts: &[],
            over_root: &[],
            over_modes: &[],
        };
        let mut picker = Picker::default();
        picker.refresh_values(&state, root);
        let cached = &raw const picker.values["day_night_toggle"];
        picker.refresh_values(&state, root);
        assert_eq!(&raw const picker.values["day_night_toggle"], cached);
        let snapshot = |values: &Values| {
            values
                .iter()
                .map(|(path, widget)| {
                    (
                        path.clone(),
                        widget.frame,
                        widget.hidden,
                        widget.enabled,
                        widget.text.clone(),
                        widget.sprite.clone(),
                        widget.tooltip.clone(),
                        widget.tooltip_description.clone(),
                        widget.tooltip_shortcut.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            snapshot(&picker.values),
            snapshot(&picker_values(&state, root))
        );
        picker.generation += 1;
        let changed = State {
            toggles: Toggles {
                day_night: Some(true),
                ..Toggles::default()
            },
            ..state
        };
        picker.refresh_values(&changed, root);
        assert_eq!(
            snapshot(&picker.values),
            snapshot(&picker_values(&changed, root))
        );
        let state = changed;
        let values = picker_values(&state, root);
        let frame = |button, selected| {
            values[&format!("{}/{}", layout_name(false), button_name(button, selected))].frame
        };
        assert_eq!(frame(0, true), Some(0));
        assert_eq!(frame(1, false), Some(2));
        assert_eq!(frame(2, false), Some(1));
        assert!(values[&format!("{}/{}", layout_name(false), button_name(3, false))].hidden);
        assert_eq!(frame(0, false), Some(0));
        let mut unavailable = slots.clone();
        unavailable[1].unavailable = Some("Not available".to_owned());
        let values = picker_values(
            &State {
                slots: &unavailable,
                ..state
            },
            root,
        );
        let navy = &values[&format!("{}/{}", layout_name(false), button_name(1, false))];
        assert_eq!(navy.enabled, Some(false));
        assert!(navy.tooltip.as_deref().unwrap().ends_with(
            "
Not available"
        ));
        let entry = &entry_values(&unavailable[1], false, None)["bg"];
        assert_eq!(entry.enabled, Some(false));
        let mut zoomed_out = slots.clone();
        zoomed_out[1].hint = Some("Zoom in to see resources".to_owned());
        let values = picker_values(&State { slots: &zoomed_out, ..state }, root);
        let resources = &values[&format!("{}/{}", layout_name(false), button_name(1, false))];
        assert!(resources.tooltip.as_deref().unwrap().contains("\nZoom in to see resources\n"), "a mode that shows nothing at this zoom says why in its own tooltip, above how to click it: {:?}", resources.tooltip);
        assert_eq!(resources.enabled, None, "and stays a mode the user can choose");
        assert!(entry_values(&zoomed_out[1], false, None)["bg"].tooltip.as_deref().unwrap().ends_with("\nZoom in to see resources"), "the All Map Modes row says it too");
    }
}
