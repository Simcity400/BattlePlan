use crate::gui_windows as gui_windows;
use std::collections::HashMap;

use content_reader_gui::gui::native;
use crate::combat_markers::LandMarker;
use std::collections::BTreeMap;
use super::{CounterInputs, CounterReport, Countries};
use viewer_foundation::mode_visibility::PriorityIcon;
use viewer_gpu::icon_tracks::IconAnchor;
use viewer_native_gui::native_windows::LAND_COMBAT_WINDOW;
use viewer_native_gui::sprites::{Batch, layer};
use viewer_engagements::combat_selection::Hit;
use viewer_engagements::combat_selection::Selection;
use viewer_native_gui::gui_resources::count_refused;
use viewer_native_gui::gui_resources::hit_rectangle;
use viewer_native_gui::gui_resources::viewport as gui_resources_viewport;
use viewer_native_gui::icon_windows::Retry;
use viewer_native_gui::{
    icon_windows::{Owner, Plan, PoolView},
    native_gui::{self, SpriteSetter, lifecycle::{Instance, MapIconPool, SlotId}},
    native_resources::Context,
};

#[derive(Default)]
pub struct PreparedCombats {
    pub placed: Vec<Placed>,
}

pub struct Placed {
    pub marker: LandMarker,
    pub screen: [f32; 2],
    pub depth: f32,
    pub angle: f32,
    pub terrain: Option<String>,
    pub text: String,
    pub anchor: Option<IconAnchor>,
}

#[derive(Debug, Default)]
pub struct View {
    pool: PoolView<u64>,
    terrain: BTreeMap<SlotId, Option<String>>,
    painted: viewer_native_gui::icon_windows::Painted<u64, Option<IconAnchor>>,
}

impl View {
    pub fn retry(&self) -> Option<Retry> {
        self.pool.retry()
    }

    pub fn set_quiet(&mut self, quiet: bool) {
        self.pool.set_quiet(quiet);
    }

    pub fn running_visibly(&self) -> bool {
        self.pool.running_visibly()
    }

    pub fn take_running(&mut self) -> bool {
        self.pool.take_running()
    }
}

struct Controls<'a> {
    background: &'a native::Element,
    direction: &'a native::Element,
    air: &'a native::Element,
    frame: &'a native::Element,
    bombardment: &'a native::Element,
    progress: &'a native::Element,
}

fn controls(root: &native::Element) -> Result<Controls<'_>, String> {
    let find = |kind, name: &str| {
        root.find(kind, name)
            .ok_or_else(|| format!("no control named {name}"))
    };
    Ok(Controls {
        background: find(native::Kind::Button, "bg_btn")?,
        direction: find(native::Kind::Icon, "battle_indicator_direction")?,
        air: find(native::Kind::Icon, "air_superiority_icon")?,
        frame: find(native::Kind::Icon, "mapicon_land_combat_frame")?,
        bombardment: find(native::Kind::Icon, "mapicon_land_combat_bombardment")?,
        progress: find(native::Kind::TextBox, "combat_progress")?,
    })
}

fn update(
    instance: &mut Instance,
    root: &native::Element,
    placed: &Placed,
    previous: std::collections::btree_map::Entry<'_, impl Ord, Option<String>>,
    resources: &dyn native_gui::Resources,
) -> Result<(), String> {
    let c = controls(root)?;
    let marker = &placed.marker;
    use std::collections::btree_map::Entry;
    let changed = match &previous {
        Entry::Vacant(_) => true,
        Entry::Occupied(entry) => entry.get() != &placed.terrain,
    };
    if changed {
        let native::Fields::Button(button) = &c.background.fields else {
            return Err("bg_btn is not a standard button".into());
        };
        let mut variant = button.sprite.clone();
        if let Some(terrain) = &placed.terrain {
            variant.push(b'_');
            variant.extend_from_slice(terrain.as_bytes());
        }
        let sprite = if resources.sprite(&variant).is_some() {
            &variant
        } else {
            &button.sprite
        };
        instance.set_sprite(root, c.background, sprite, SpriteSetter::ButtonStandard)?;
        previous.insert_entry(placed.terrain.clone());
    }
    instance.hide(root, c.air)?;
    instance.show(root, c.progress)?;
    instance.set_text(root, c.progress, &placed.text, resources)?;
    let frame = match marker.frame {
        Some(frame) => frame.wrapping_add(1) as i32,
        None => {
            let native::Fields::Icon(icon) = &c.frame.fields else {
                return Err("mapicon_land_combat_frame is not a standard icon".into());
            };
            icon.frame
        }
    };
    instance.show(root, c.frame)?;
    instance.set_frame(root, c.frame, frame)?;
    if let Some(tint) = marker.tint {
        instance.show(root, c.background)?;
        instance.control(root, c.background)?.color = Some(tint);
        if marker.seen {
            instance.control(root, c.background)?.enabled = Some(true);
            instance.show(root, c.direction)?;
            let direction = instance.control(root, c.direction)?;
            direction.color = Some(tint);
            direction.rotation = Some(placed.angle);
        } else {
            instance.hide(root, c.direction)?;
        }
    } else {
        instance.hide(root, c.background)?;
        instance.hide(root, c.direction)?;
    }
    if marker.bombardment {
        instance.show(root, c.bombardment)?;
    } else {
        instance.hide(root, c.bombardment)?;
    }
    Ok(())
}

impl PreparedCombats {
    pub fn draw(
        &self,
        inputs: &CounterInputs<'_>,
        view: &mut View,
        time: f32,
        countries: Option<&Countries>,
        batch: &mut Batch,
        report: &mut CounterReport,
    ) {
        let flags = gui_windows::window_flags(inputs, countries);
        let resources = gui_windows::gui_assets(inputs, flags.as_ref());
        let context = Context {
            resources: &resources,
            windows: inputs.windows,
            viewport: gui_resources_viewport(inputs.viewport, inputs.ui_scale),
            time: Some(time),
        };
        if !view.pool.same(&context) {
            view.terrain.clear();
        }
        let schedule = inputs.schedule.lock().unwrap_or_else(|p| p.into_inner());
        let placed: HashMap<_, _> = self.placed.iter().map(|p| (p.marker.id, p)).collect();
        let owners: Vec<_> = self
            .placed
            .iter()
            .map(|p| Owner {
                id: p.marker.id,
                screen: p.screen,
                dirty: schedule.dirty(p.marker.province),
            })
            .collect();
        view.pool.set_cleaning(self.placed.iter().any(|p| schedule.cleans(p.marker.province)));
        view.pool.set_resources_stamp(Some({
            use std::hash::{Hash, Hasher};
            let mut hasher = std::hash::DefaultHasher::new();
            (
                std::ptr::from_ref(inputs.assets) as usize,
                inputs.windows.identity(),
                std::ptr::from_ref(inputs.localisation) as usize,
                countries.map(Countries::flags_fingerprint),
                inputs.viewport,
                inputs.ui_scale.to_bits(),
                inputs.assets.gui.window_art_version(),
                inputs.assets.flags.own_version(),
                inputs.assets.large_flags.own_version(),
            )
                .hash(&mut hasher);
            hasher.finish()
        }));
        view.pool.present_recorded(
            &context,
            &Plan {
                name: LAND_COMBAT_WINDOW,
                kind: MapIconPool::LandCombat,
                alignment: 0x12,
                owners: &owners,
            },
            Box::new(|_, root| controls(root).map(|_| ())),
            |owner, slot, instance, root| {
                update(
                    instance,
                    root,
                    placed[&owner],
                    view.terrain.entry(slot),
                    &resources,
                )
            },
            |owner| {
                let placed = placed[owner];
                let marker = &placed.marker;
                (
                    placed.terrain.clone(),
                    placed.text.clone(),
                    placed.angle.to_bits(),
                    marker.frame,
                    marker.tint.map(|tint| tint.map(f32::to_bits)),
                    marker.seen,
                    marker.bombardment,
                )
            },
            false,
            &mut report.icon_gui_notes,
        );
        if view.pool.quiet() {
            return;
        }
        let mut drawn: Vec<_> = view.pool.drawn_generations().collect();
        drawn.sort_by(|(a, _), (b, _)| {
            placed[&b.owner]
                .depth
                .total_cmp(&placed[&a.owner].depth)
                .then_with(|| a.owner.cmp(&b.owner))
        });
        let root = inputs.windows.gui_type(LAND_COMBAT_WINDOW.as_bytes());
        let painted = &mut view.painted;
        for (drawn, generation) in drawn {
            let marker = &placed[&drawn.owner].marker;
            let key = layer(
                inputs.priority(PriorityIcon::LandCombat),
                report.combat_ordinal(),
                0,
            );
            batch.at_layer(key);
            let anchor = placed[&drawn.owner].anchor;
            batch.at_anchor(anchor);
            let draw = |batch: &mut Batch| native_gui::draw(&drawn.layout, drawn.origin, &resources, batch);
            match painted.paint(
                viewer_native_gui::sprites::WindowKey::new(
                    viewer_native_gui::sprites::WindowPool::LandCombat,
                    0,
                    drawn.owner,
                ),
                drawn.owner, generation, drawn.origin, key, anchor, batch, draw) {
                Ok(()) => {
                    if let Some(root) = root
                        && let Some(button) = root.find(native::Kind::Button, "bg_btn")
                        && let Some(hit) = hit_rectangle(
                            button,
                            &drawn.layout,
                            drawn.origin,
                            &resources,
                            &mut report.icon_gui_notes,
                        )
                    {
                        report.combat_hits.push(Hit {
                            selection: Selection::Land(marker.id),
                            rect: hit.rect,
                            layer: key,
                            order: hit.order,
                            supported: hit.supported,
                        });
                    }
                    report.land_combats += 1;
                    report.no_intel_combats += usize::from(!marker.seen);
                }
                Err(why) => count_refused(&mut report.icon_gui_notes, LAND_COMBAT_WINDOW, &[why]),
            }
        }
        batch.at_anchor(None);
        painted.finish();
    }
}
