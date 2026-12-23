
use content_reader_gui::gui::native;
use crate::{air_grid, bases};
use std::collections::BTreeMap;
use std::sync::Arc;
use viewer_counter_kit::{AirGridHover, CounterInputs, CounterReport, Countries};
use viewer_counter_kit::shards::Shards;
use viewer_foundation::mode_visibility::PriorityIcon;
use viewer_gpu::icon_tracks::{IconAnchor, IconFamily};
use viewer_native_gui::native_windows::{
    AIR_BASE_WINDOW, FACILITY_WINDOW, GUN_EMPLACEMENT_WINDOW, NAVAL_HEADQUARTER_WINDOW,
    RADAR_WINDOW, ROCKET_SITE_WINDOW, STRATEGIC_LOCATION_WINDOW,
};
use viewer_native_gui::sprites::{Batch, layer};
use std::collections::HashMap;
use viewer_native_gui::gui_resources::hit_rectangle;
use viewer_native_gui::gui_resources::viewport as gui_resources_viewport;
use viewer_native_gui::icon_windows::{Painted, PoolView};
use viewer_native_gui::{
    icon_windows::{Owner, Plan},
    native_gui::{self, SpriteSetter, lifecycle::{Instance, MapIconPool, SlotId}},
    native_resources::Context,
};

#[derive(Clone, Default)]
pub struct PreparedBases {
    sites: [Shards<u32, Offer>; 4],
    others: Arc<Vec<Offer>>,
    placed: [Vec<Placed>; FAMILIES],
    pub air_grids: Arc<BTreeMap<(usize, u32), Result<Vec<air_grid::PreparedItem>, String>>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Family {
    AirBase,
    Headquarter,
    Facility,
    RocketSite,
    GunEmplacement,
    Radar,
    StrategicLocation,
}
impl Family {
    fn site(self) -> Option<usize> {
        match self {
            Self::AirBase => Some(0),
            Self::RocketSite => Some(1),
            Self::GunEmplacement => Some(2),
            Self::Radar => Some(3),
            _ => None,
        }
    }

    pub(crate) fn wing_grid(self) -> Option<(usize, &'static str)> {
        match self {
            Self::AirBase => Some((0, "wings_box")),
            Self::RocketSite => Some((1, "rockets_box")),
            _ => None,
        }
    }
}

pub const FAMILIES: usize = 7;

#[derive(Default, Debug)]
pub struct View {
    pools: [PoolView; FAMILIES],
    wings: [air_grid::View; 2],
    written: [HashMap<u32, Written>; FAMILIES],
    reads: Option<Reads>,
    painted: [Painted<u32, (Option<IconAnchor>, u64)>; FAMILIES],
}

#[derive(Debug)]
struct Written {
    slot: SlotId,
    state: State,
    grid: Option<Result<Vec<air_grid::PreparedItem>, String>>,
    wings_stamp: u64,
}

struct Reads {
    scale: u32,
    window_art: u64,
    selected_air: Vec<u64>,
    selected_air_bases: Vec<u64>,
}

impl Reads {
    fn of(inputs: &CounterInputs<'_>) -> Self {
        Self {
            scale: inputs.ui_scale.to_bits(),
            window_art: inputs.assets.gui.window_art_version(),
            selected_air: inputs.selected_air.to_vec(),
            selected_air_bases: inputs.selected_air_bases.to_vec(),
        }
    }

    fn same(&self, inputs: &CounterInputs<'_>) -> bool {
        self.scale == inputs.ui_scale.to_bits()
            && self.window_art == inputs.assets.gui.window_art_version()
            && self.selected_air == inputs.selected_air
            && self.selected_air_bases == inputs.selected_air_bases
    }
}

impl std::fmt::Debug for Reads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reads").field("scale", &self.scale).finish_non_exhaustive()
    }
}
impl View {
    pub fn set_quiet(&mut self, quiet: bool) {
        for pool in &mut self.pools {
            pool.set_quiet(quiet);
        }
    }

    pub fn running_visibly(&self) -> bool {
        self.wings.iter().any(air_grid::View::running) || self.pools.iter().any(PoolView::running_visibly)
    }


    pub fn retries(&self) -> Vec<viewer_native_gui::icon_windows::Retry> {
        self.pools.iter().filter_map(PoolView::retry).collect()
    }
    pub fn take_running(&mut self) -> bool {
        let mut running = false;
        for wings in &mut self.wings {
            running |= wings.take_running();
        }
        for pool in &mut self.pools {
            running |= pool.take_running();
        }
        running
    }
}

pub(crate) const RADAR_PRIORITY: i8 = 0;

#[derive(Clone)]
struct Placed {
    id: u32,
    province: u32,
    screen: [f32; 2],
    depth: f32,
    state: Arc<State>,
    anchor: Option<IconAnchor>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub frame: i32,
    pub enabled: bool,
    pub sprite: Option<String>,
    pub air: Option<bases::AirBaseCount>,
}

#[derive(Clone, PartialEq)]
pub struct Offer {
    family: Family,
    id: u32,
    province: u32,
    world: [f32; 3],
    state: Arc<State>,
}

impl PreparedBases {
    pub fn offer(
        &mut self,
        inputs: &CounterInputs<'_>,
        family: Family,
        id: u32,
        province: u32,
        anchor: [f32; 3],
        state: State,
    ) {
        let offer = Offer {
            family,
            id,
            province,
            world: anchor,
            state: Arc::new(state),
        };
        Self::project(&mut self.placed, inputs, &offer);
        match family.site() {
            Some(at) => {
                self.sites[at].insert(id, offer);
            }
            None => Arc::make_mut(&mut self.others).push(offer),
        }
    }

    pub(crate) fn forget_placed(&mut self) {
        self.placed = Default::default();
    }


    pub(crate) fn remove_site(&mut self, family: Family, id: u32) {
        if let Some(at) = family.site() {
            self.sites[at].remove(&id);
        }
    }

    pub(crate) fn take_others(&mut self, laid: Self) {
        self.others = laid.others;
        for (placed, laid) in self.placed.iter_mut().zip(laid.placed) {
            placed.extend(laid);
        }
    }

    pub fn offers(&self) -> impl Iterator<Item = &Offer> + '_ {
        self.sites.iter().flat_map(|sites| sites.values()).chain(self.others.iter())
    }

    fn project(placed: &mut [Vec<Placed>; FAMILIES], inputs: &CounterInputs<'_>, offer: &Offer) {
        let Some(projected) = inputs.camera.project_map_icon(
            offer.world,
            inputs.viewport,
            gui_resources_viewport(inputs.viewport, inputs.ui_scale),
        ) else {
            return;
        };
        let cutoff = match offer.family {
            Family::AirBase
            | Family::RocketSite
            | Family::GunEmplacement
            | Family::StrategicLocation => inputs.content.defines.air_base_cutoff,
            Family::Radar => inputs.content.defines.radar_cutoff,
            Family::Headquarter | Family::Facility => inputs.content.defines.facility_cutoff,
        };
        placed[offer.family as usize].push(Placed {
            id: offer.id,
            province: offer.province,
            screen: projected.position,
            depth: projected.depth,
            state: Arc::clone(&offer.state),
            anchor: inputs.icon_anchor(IconFamily::Bases, offer.world, cutoff),
        });
    }

    pub fn for_camera(&self, inputs: &CounterInputs<'_>) -> Self {
        let mut result = Self {
            sites: self.sites.clone(),
            others: Arc::clone(&self.others),
            air_grids: Arc::clone(&self.air_grids),
            placed: Default::default(),
        };
        for offer in self.offers() {
            Self::project(&mut result.placed, inputs, offer);
        }
        result
    }

    pub fn draw(
        &self,
        inputs: &CounterInputs<'_>,
        views: &mut View,
        time: f32,
        held_countries: Option<&Arc<Countries>>,
        batch: &mut Batch,
        report: &mut CounterReport,
    ) {
        let View {
            pools,
            wings,
            written,
            reads,
            painted,
        } = views;
        if !reads.as_ref().is_some_and(|reads| reads.same(inputs)) {
            for written in written.iter_mut() {
                written.clear();
            }
            *reads = Some(Reads::of(inputs));
        }
        let viewport = gui_resources_viewport(inputs.viewport, inputs.ui_scale);
        let families = [
            (
                Family::AirBase,
                AIR_BASE_WINDOW,
                MapIconPool::AirBase,
                inputs.priority(PriorityIcon::AirBase),
            ),
            (
                Family::Headquarter,
                NAVAL_HEADQUARTER_WINDOW,
                MapIconPool::Headquarter,
                inputs.priority(PriorityIcon::NavalHeadquarter),
            ),
            (
                Family::Facility,
                FACILITY_WINDOW,
                MapIconPool::Facility,
                inputs.priority(PriorityIcon::Facility),
            ),
            (
                Family::RocketSite,
                ROCKET_SITE_WINDOW,
                MapIconPool::RocketSite,
                inputs.priority(PriorityIcon::RocketSite),
            ),
            (
                Family::GunEmplacement,
                GUN_EMPLACEMENT_WINDOW,
                MapIconPool::GunEmplacement,
                inputs.priority(PriorityIcon::GunEmplacement),
            ),
            (
                Family::Radar,
                RADAR_WINDOW,
                MapIconPool::Radar,
                RADAR_PRIORITY,
            ),
            (
                Family::StrategicLocation,
                STRATEGIC_LOCATION_WINDOW,
                MapIconPool::StrategicLocation,
                inputs.priority(PriorityIcon::StrategicLocation),
            ),
        ];
        if self.placed.iter().all(Vec::is_empty)
            && pools
                .iter()
                .zip(written.iter())
                .all(|(view, written)| written.is_empty() && view.stands_empty(inputs.windows, viewport))
        {
            let _ticks: [_; 2] = std::array::from_fn(|at| wings[at].tick(time));
            for (view, &(_, name, _, _)) in pools.iter_mut().zip(&families) {
                view.stand_empty(name, inputs.windows, viewport);
                viewer_counter_kit::plan_probe::record(|counts| {
                    counts.pools_presented += 1;
                    counts.pools_kept += 1;
                });
            }
            batch.at_anchor(None);
            for painted in painted {
                painted.finish();
            }
            return;
        }
        let countries = held_countries.map(|countries| &**countries);
        let ticks: [_; 2] = std::array::from_fn(|at| wings[at].tick(time));
        let flags = viewer_counter_kit::gui_windows::window_flags(inputs, countries);
        let resources = viewer_counter_kit::gui_windows::gui_assets(inputs, flags.as_ref());
        let base_stamp = crate::naval_windows::base_resources_stamp(inputs);
        let flag_stamp = crate::naval_windows::flag_resources_stamp(inputs, countries);
        let flag_art = crate::naval_windows::flag_art(inputs);
        let owner_wings_stamp = |grid: Option<&Result<Vec<air_grid::PreparedItem>, String>>| {
            let Some(Ok(items)) = grid else {
                return base_stamp;
            };
            if items.is_empty() {
                return base_stamp;
            }
            use std::hash::{Hash, Hasher};
            let mut hasher = std::hash::DefaultHasher::new();
            (base_stamp, inputs.settings.color_mode as u8, flag_art).hash(&mut hasher);
            for item in items {
                item.country.hash(&mut hasher);
                if let (Some(slot), Some(countries)) = (item.country, countries) {
                    countries.country_wing_fingerprint(slot).hash(&mut hasher);
                }
            }
            hasher.finish()
        };
        for wing in wings.iter_mut() {
            wing.set_resources_stamp(Some(base_stamp));
            wing.set_flag_stamp(Some(flag_stamp));
        }
        let context = Context {
            resources: &resources,
            windows: inputs.windows,
            viewport,
            time: Some(time),
        };
        let schedule = inputs.schedule.lock().unwrap_or_else(|p| p.into_inner());
        let quiet = pools.iter().any(PoolView::quiet);
        let mut layouts = Vec::new();
        for (index, ((view, written), &(family, name, kind, priority))) in
            pools.iter_mut().zip(written.iter_mut()).zip(&families).enumerate()
        {
            if self.placed[family as usize].is_empty()
                && written.is_empty()
                && view.stand_empty(name, inputs.windows, viewport)
            {
                viewer_counter_kit::plan_probe::record(|counts| {
                    counts.pools_presented += 1;
                    counts.pools_kept += 1;
                });
                continue;
            }
            let named = family != Family::StrategicLocation;
            for sprite in self.placed[family as usize]
                .iter()
                .filter(|_| named)
                .filter_map(|icon| icon.state.sprite.as_ref())
            {
                if native_gui::Resources::sprite(&resources, sprite.as_bytes()).is_none() {
                    *report
                        .unresolved_facility_sprites
                        .entry(sprite.clone())
                        .or_default() += 1;
                }
            }
            let placed: HashMap<_, _> = self.placed[family as usize]
                .iter()
                .map(|icon| (icon.id, icon))
                .collect();
            let owners: Vec<_> = self.placed[family as usize]
                .iter()
                .map(|icon| Owner {
                    id: icon.id,
                    screen: icon.screen,
                    dirty: schedule.dirty(icon.province),
                })
                .collect();
            view.set_cleaning(self.placed[family as usize].iter().any(|icon| schedule.cleans(icon.province)));
            view.set_resources_stamp(Some(base_stamp));
            view.set_flag_stamp(Some(flag_stamp));
            debug_assert_eq!(index, family as usize);
            if let Some((at, _)) = family.wing_grid()
                && !view.same(&context)
            {
                wings[at].clear();
                written.clear();
            }
            let grid_of = |owner: u32| {
                family
                    .wing_grid()
                    .and_then(|(at, _)| self.air_grids.get(&(at, owner)))
            };
            let held = std::cell::RefCell::new(std::mem::take(written));
            let kept = view.present_kept(
                &context,
                &Plan {
                    name,
                    kind,
                    alignment: 0x12,
                    owners: &owners,
                },
                Box::new(move |_, root| bind(root, family).map(|_| ())),
                |owner, slot, instance, root| {
                    let state = &placed[&owner].state;
                    let wrote = (|| {
                        if family != Family::StrategicLocation {
                            update(instance, root, family, state)?;
                            if family == Family::AirBase {
                                air_text(instance, root, state, &resources)?;
                            }
                            if let Some((at, grid)) = family.wing_grid() {
                                wings[at].update(
                                    owner,
                                    slot,
                                    instance,
                                    root,
                                    grid,
                                    self.air_grids.get(&(at, owner)),
                                    inputs,
                                    countries,
                                    &resources,
                                )?;
                            }
                            return Ok(());
                        }
                        let state = State {
                            air: None,
                            frame: state.frame,
                            enabled: state.enabled,
                            sprite: state.sprite.clone(),
                        };
                        update(instance, root, family, &state)
                    })();
                    let mut held = held.borrow_mut();
                    if wrote.is_ok() {
                        let grid = grid_of(owner);
                        held.insert(
                            owner,
                            Written {
                                slot,
                                state: (**state).clone(),
                                grid: grid.cloned(),
                                wings_stamp: if family.wing_grid().is_some() {
                                    owner_wings_stamp(grid)
                                } else {
                                    0
                                },
                            },
                        );
                    } else {
                        held.remove(&owner);
                    }
                    wrote
                },
                |owner, slot| {
                    held.borrow().get(owner).is_some_and(|written| {
                        let grid = grid_of(*owner);
                        written.slot == slot
                            && written.state == *placed[owner].state
                            && written.grid.as_ref() == grid
                            && (family.wing_grid().is_none()
                                || written.wings_stamp == owner_wings_stamp(grid))
                    })
                },
                &mut report.icon_gui_notes,
            );
            viewer_counter_kit::plan_probe::record(|counts| {
                counts.pools_presented += 1;
                counts.pools_kept += u64::from(kept);
            });
            *written = held.into_inner();
            let live = view.live();
            if let Some((at, _)) = family.wing_grid() {
                wings[at].retain(&live);
            }
            if written.len() > live.len() {
                let live: std::collections::HashSet<u32> =
                    live.iter().map(|(owner, _)| *owner).collect();
                written.retain(|owner, _| live.contains(owner));
            }
            let view: &PoolView = view;
            layouts.extend(view.drawn_generations().map(|(drawn, generation)| {
                (family, name, priority, placed[&drawn.owner], (drawn, generation))
            }));
        }
        if quiet {
            return;
        }
        layouts.sort_by(|a, b| {
            b.3.depth
                .total_cmp(&a.3.depth)
                .then_with(|| a.1.cmp(b.1))
                .then_with(|| a.4.0.owner.cmp(&b.4.0.owner))
        });
        for (family, name, priority, placed, (drawn, generation)) in layouts {
            let key = layer(priority, report.base_ordinal(), 0);
            batch.at_layer(key);
            batch.at_anchor(placed.anchor);
            let composed = if let Some((at, grid)) = family.wing_grid() {
                wings[at].compose(
                    placed.id, drawn, name, grid, inputs, &resources, ticks[at], key, report,
                )
            } else {
                Ok(air_grid::Composed::empty(drawn.layout.holders.len()))
            };
            let result = composed.and_then(|composed| {
                let draw = |batch: &mut Batch| {
                    native_gui::draw_composed(
                        &drawn.layout,
                        &composed.parts,
                        drawn.origin,
                        &resources,
                        batch,
                    )
                    .map_err(|why| why.to_string())
                };
                let drawn = match composed.stamp {
                    Some(composed_stamp) => painted[family as usize].paint(
                        viewer_native_gui::sprites::WindowKey::new(
                            viewer_native_gui::sprites::WindowPool::Base,
                            family as u32,
                            placed.id,
                        ),
                        placed.id,
                        generation,
                        drawn.origin,
                        key,
                        (placed.anchor, composed_stamp),
                        batch,
                        draw,
                    ),
                    None => draw(batch),
                };
                drawn.map(|()| composed)
            });
            match result {
                Ok(composed) => {
                    composed.commit(report);
                    if let Some(root) = inputs.windows.gui_type(name.as_bytes()) {
                        let first = report.base_hits.len();
                        record_hit(root, &drawn.layout, drawn.origin, &resources, key, report);
                        if family == Family::Radar {
                            for index in first..report.base_hits.len() {
                                report.radar_hits.insert(index, placed.province);
                            }
                        }
                        if family == Family::GunEmplacement {
                            let mut text = viewer_foundation::tooltip_text::Tooltip::default();
                            text.line(
                                false,
                                0,
                                "gun emplacement",
                                inputs
                                    .localisation
                                    .localise(b"GUN_EMPLACEMENT_BUILDING")
                                    .map_err(|why| why.to_string()),
                            );
                            let text = Arc::new(text);
                            for index in first..report.base_hits.len() {
                                report.air_grid_hits.insert(
                                    index,
                                    AirGridHover {
                                        members: None,
                                        text: Arc::clone(&text),
                                        family: IconFamily::Bases,
                                    },
                                );
                            }
                        }
                        if matches!(family, Family::AirBase | Family::RocketSite) {
                            for index in first..report.base_hits.len() {
                                report.air_base_hits.insert(
                                    index,
                                    (placed.province, i32::from(family == Family::RocketSite)),
                                );
                            }
                        }
                    }
                    match family {
                        Family::AirBase => report.air_bases += 1,
                        Family::Headquarter => report.naval_headquarters += 1,
                        Family::Facility => report.facilities += 1,
                        Family::RocketSite => report.rocket_sites += 1,
                        Family::GunEmplacement => report.gun_emplacements += 1,
                        Family::Radar => report.radars += 1,
                        Family::StrategicLocation => report.strategic_locations += 1,
                    }
                }
                Err(why) => {
                    *report
                        .icon_gui_notes
                        .entry(format!("{name} withheld: {why}"))
                        .or_default() += 1;
                }
            }
        }
        batch.at_anchor(None);
        for painted in painted {
            painted.finish();
        }
    }
}

pub(crate) fn record_hit(
    root: &native::Element,
    layout: &native_gui::Layout,
    origin: [i32; 2],
    resources: &dyn native_gui::Resources,
    layer: u64,
    report: &mut CounterReport,
) {
    let _observe_profile = viewer_gpu::profiling::span("dc_observe");
    for button in ["bg_btn", "bg_strat_btn"]
        .into_iter()
        .filter_map(|name| root.find(native::Kind::Button, name))
    {
        if let Some(hit) = hit_rectangle(
            button,
            layout,
            origin,
            resources,
            &mut report.icon_gui_notes,
        ) {
            report
                .base_hits
                .push(viewer_native_gui::counter_hovers::unit_hits::Blocker {
                    rect: hit.rect,
                    layer,
                });
        }
    }
}

struct Controls<'a> {
    button: &'a native::Element,
    air: Option<[&'a native::Element; 4]>,
}

fn bind(root: &native::Element, family: Family) -> Result<Controls<'_>, String> {
    if family == Family::Radar {
        let button = root
            .find(native::Kind::Icon, RADAR_WINDOW)
            .ok_or_else(|| format!("no icon named {RADAR_WINDOW}"))?;
        return Ok(Controls { button, air: None });
    }
    let button = root
        .find(native::Kind::Button, "bg_btn")
        .ok_or("no button named bg_btn")?;
    let air = if family == Family::AirBase {
        let find = |kind, name: &str| {
            root.find(kind, name)
                .ok_or_else(|| format!("no control named {name}"))
        };
        Some([
            find(native::Kind::Button, "bg_strat_btn")?,
            find(native::Kind::TextBox, "wings_count")?,
            find(native::Kind::TextBox, "permission_wings_count")?,
            find(native::Kind::Icon, "permission_wings_bg")?,
        ])
    } else {
        None
    };
    Ok(Controls { button, air })
}

fn update(
    instance: &mut Instance,
    root: &native::Element,
    family: Family,
    state: &State,
) -> Result<(), String> {
    let Controls { button, air } = bind(root, family)?;
    if matches!(family, Family::RocketSite | Family::GunEmplacement) {
        let strategic = root
            .find(native::Kind::Button, "bg_strat_btn")
            .ok_or("no button named bg_strat_btn")?;
        if state.air.is_some() {
            instance.hide(root, button)?;
            instance.show(root, strategic)?;
        } else {
            instance.show(root, button)?;
            instance.hide(root, strategic)?;
        }
        instance.set_frame(root, strategic, state.frame)?;
        instance.control(root, strategic)?.enabled = Some(state.enabled);
        if family == Family::RocketSite
            && let Some(rockets) = root.find(native::Kind::Grid, "rockets_box")
        {
            instance.hide(root, rockets)?;
        }
    }
    if let Some([strategic, wings, permission_count, permission_bg]) = air {
        if state.air.is_some() {
            instance.hide(root, button)?;
            instance.show(root, strategic)?;
        } else {
            instance.show(root, button)?;
            instance.hide(root, strategic)?;
        }
        instance.set_frame(root, strategic, state.frame)?;
        instance.control(root, strategic)?.enabled = Some(state.enabled);
        for control in [wings, permission_count, permission_bg] {
            instance.hide(root, control)?;
        }
    }
    if family == Family::Radar {
        return instance.show(root, button);
    }
    if !matches!(family, Family::Facility | Family::StrategicLocation) {
        instance.set_frame(root, button, state.frame)?;
    }
    if let Some(sprite) = &state.sprite {
        instance.set_sprite(
            root,
            button,
            sprite.as_bytes(),
            SpriteSetter::ButtonStandard,
        )?;
    }
    instance.control(root, button)?.enabled = Some(state.enabled);
    if state.air.is_some() {
        Ok(())
    } else {
        instance.show(root, button)
    }
}

fn air_text(
    instance: &mut Instance,
    root: &native::Element,
    state: &State,
    resources: &dyn native_gui::Resources,
) -> Result<(), String> {
    let Some(count) = state.air.filter(|count| count.shown) else {
        return Ok(());
    };
    let wings = root
        .find(native::Kind::TextBox, "wings_count")
        .ok_or("no control named wings_count")?;
    let color = if count.planes > i64::from(count.capacity) {
        'R'
    } else {
        'W'
    };
    let control = viewer_native_gui::native_text::COLOR;
    instance.set_text(
        root,
        wings,
        &format!(
            "{control}{color}{}/{}{control}!",
            count.planes, count.capacity
        ),
        resources,
    )?;
    instance.show(root, wings)?;
    if let Some((used, allowed)) = count.volunteers {
        let permission = root
            .find(native::Kind::TextBox, "permission_wings_count")
            .ok_or("no control named permission_wings_count")?;
        let background = root
            .find(native::Kind::Icon, "permission_wings_bg")
            .ok_or("no control named permission_wings_bg")?;
        let color = if used > allowed { 'R' } else { 'W' };
        instance.set_text(
            root,
            permission,
            &format!("{control}{color}{used}/{allowed}{control}!"),
            resources,
        )?;
        instance.show(root, permission)?;
        instance.show(root, background)?;
    }
    Ok(())
}
