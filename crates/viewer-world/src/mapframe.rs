use content_reader_mesh::mesh::MeshProducts as _;
use content_reader_layers::ResolvedLayers;
use content_reader_key_names::key_name_products::KeyNamesExt as _;
use content_reader_map::ambient;
use content_reader_image::IndexedImage;
use content_reader_image::native::Decode;
use std::io;
use viewer_models::{entity_animation, ModelField, ModelInstance, ModelLibrary, strike_effects};
use viewer_gpu::{camera::Camera, province_admission::Admission};

pub struct FrameAssets {
    pub library: ModelLibrary,
    pub field: ModelField,
    pub presentation: Presentation,
    pub strikes: strike_effects::Assets,
}

#[derive(Clone)]
struct Placement {
    kind: usize,
    slot: usize,
    instance: ModelInstance,
    bucket: Option<usize>,
    tabletop_rim: bool,
}
#[derive(Clone)]
struct Kind {
    duration: f32,
    max_visible: i32,
}
#[derive(Clone)]
struct Active {
    placement: usize,
    remaining: f32,
    epoch: u32,
    last: Option<f32>,
}

#[derive(Clone, Default)]
pub struct Presentation {
    placements: Vec<Placement>,
    bucket_placements: Vec<Vec<usize>>,
    always_placements: Vec<usize>,
    active_flags: Vec<bool>,
    kinds: Vec<Kind>,
    bounds: Vec<[[f32; 3]; 2]>,
    active: Vec<Active>,
    counters: Vec<i32>,
    last: Option<f32>,
    epoch: u32,
    revision: u64,
    last_pushed: Option<(u64, bool, bool, bool)>,
}

impl FrameAssets {
    pub fn load(
        layers: &ResolvedLayers,
        decode: Decode,
        facts: dashboard_text::triggers::ContentFacts<'_>,
        warnings: &mut Vec<String>,
    ) -> io::Result<Self> {
        let default = content_reader_map::terrain::read_default_map(layers)?;
        let heights = content_reader_map::terrain_images::read_indexed_image(
            layers,
            &format!("map/{}", default.heightmap),
        )?;
        Self::load_with_heightmap(layers, decode, facts, &heights, warnings)
    }

    pub fn load_with_heightmap(
        layers: &ResolvedLayers,
        decode: Decode,
        facts: dashboard_text::triggers::ContentFacts<'_>,
        heights: &IndexedImage,
        warnings: &mut Vec<String>,
    ) -> io::Result<Self> {
        let (types, refused_scripts) = ambient::read(layers, &**layers.key_names(content_reader_defines::defines::read)?)?;
        warnings.extend(refused_scripts.into_iter().map(|note| format!("Map frame ambient objects: {note}")));
        let triggers = facts.triggers.map_err(io::Error::other)?;
        let world =
            dashboard_text::triggers::World::unrecorded(facts.dlcs, triggers, facts.tag_aliases);
        let roster = layers.descriptor_roster()?;
        warnings.extend(
            roster
                .unreadable
                .iter()
                .map(|e| format!("Map frame descriptor unavailable: {e}")),
        );
        let bounds = buckets([heights.width, heights.height]);
        let mut presentation = Presentation {
            bounds,
            counters: vec![0; types.len()],
            kinds: types
                .iter()
                .map(|t| Kind {
                    duration: t.duration,
                    max_visible: t.max_visible,
                })
                .collect(),
            ..Default::default()
        };
        let mut refused = Vec::new();
        let mut candidates = Vec::new();
        let mut names = Vec::new();
        let job = roster.descriptor_job();
        let descriptors = job.view();
        let registered = |name: &str| descriptors.has_entity(name) || descriptors.meshes.contains_key(name);
        for (kind_index, kind) in types.iter().enumerate() {
            let condition = kind
                .dlc
                .as_ref()
                .map(|items| {
                    world
                        .evaluate(items, dashboard_text::triggers::Scopes::empty())
                        .decided()
                        .map_err(io::Error::other)
                })
                .transpose();
            if matches!(condition, Ok(Some(false))) {
                continue;
            }
            let condition_error = condition.err().map(|e| e.to_string());
            let reason = if let Some(error) = condition_error.as_deref() {
                Some(error)
            } else if !registered(&kind.entity) {
                Some("no entity or mesh declaration")
            } else {
                None
            };
            for object in &kind.objects {
                let bucket = (!object.always_queued)
                    .then(|| {
                        presentation
                            .bounds
                            .iter()
                            .position(|b| contains(*b, object.position))
                    })
                    .flatten();
                if let Some(reason) = reason.or((!object.always_queued && bucket.is_none())
                    .then_some("placement outside native ambient buckets"))
                {
                    refused.push(format!("{} / {} ({reason})", kind.entity, object.name));
                    continue;
                }
                let mut instance = instance(kind, object);
                if !kind.always_visible {
                    instance.position[1] += height(&heights, object.position);
                }
                instance.animation_seed =
                    u32::try_from(candidates.len()).map_err(io::Error::other)? ^ 0x414d_4249;
                candidates.push((kind_index, kind.entity.clone(), instance, bucket));
                names.push(kind.entity.clone());
            }
        }
        names.extend(
            strike_effects::Assets::names()
                .into_iter()
                .filter(|name| registered(name))
                .map(str::to_owned),
        );
        let mut model_warnings = Vec::new();
        let library = ModelLibrary::load(
            layers,
            decode,
            descriptors,
            &names,
            &mut model_warnings,
        )?;
        warnings.extend(model_warnings.into_iter().map(|(_, message)| message));
        let strikes = strike_effects::Assets::resolve(&library, warnings);
        for (kind, name, instance, bucket) in candidates {
            if let Some(slot) = library.slot(&name) {
                presentation.placements.push(Placement {
                    kind,
                    slot,
                    instance,
                    bucket,
                    tabletop_rim: is_tabletop_rim(&name),
                });
            } else {
                refused.push(format!("{name} (actor resources failed to load)"));
            }
        }
        if !refused.is_empty() {
            warnings.push(format!(
                "Map shader map frame: {} unsupported ambient placements: {}",
                refused.len(),
                refused.join(", ")
            ));
        }
        if presentation
            .placements
            .iter()
            .any(|p| p.instance.animation != entity_animation::STOPPED)
        {
            warnings.push("Ambient animation and particle clocks start at viewer observation; native historical populations, RNG and process-clock phase are not recorded.".into());
        }
        let field = ModelField::build(
            &library,
            presentation
                .placements
                .iter()
                .map(|p| (p.slot, p.instance))
                .collect(),
            256.,
        );
        Ok(Self {
            library,
            field,
            presentation,
            strikes,
        })
    }
}

fn is_tabletop_rim(entity: &str) -> bool {
    matches!(
        entity,
        "frame_border_entity" | "frame_border_bottom_entity" | "frame_border_logo_entity"
    )
}

fn instance(kind: &ambient::AmbientObjectType, object: &ambient::AmbientObject) -> ModelInstance {
    ModelInstance {
        position: object.position,
        rotation: object.rotation[1] / 360. * f32::from_bits(0x40c90fdb),
        scale: kind.scale,
        animation: if kind.use_animation {
            entity_animation::AMBIENT_IDLE
        } else {
            entity_animation::DEFAULT_STATE
        },
        ..Default::default()
    }
}

fn buckets([width, height]: [u32; 2]) -> Vec<[[f32; 3]; 2]> {
    let dx = (width / 4) as f32;
    let dz = (height / 4) as f32;
    (0..4)
        .flat_map(|z| {
            (0..4).map(move |x| {
                [
                    [
                        if x == 0 { -dx } else { x as f32 * dx },
                        -100.,
                        if z == 0 { -dz } else { z as f32 * dz },
                    ],
                    [
                        if x == 3 {
                            width as f32 + dx
                        } else {
                            (x + 1) as f32 * dx
                        },
                        1000.,
                        if z == 3 {
                            height as f32 + dz
                        } else {
                            (z + 1) as f32 * dz
                        },
                    ],
                ]
            })
        })
        .collect()
}
fn contains([low, high]: [[f32; 3]; 2], p: [f32; 3]) -> bool {
    (0..3).all(|i| low[i] <= p[i] && p[i] <= high[i])
}
fn height(image: &IndexedImage, [x, _, z]: [f32; 3]) -> f32 {
    let x = ((x + 0.5) as i32).clamp(0, image.width as i32 - 1) as usize;
    let z = ((z + 0.5) as i32).clamp(0, image.height as i32 - 1) as usize;
    (f32::from(image.indices[(image.height as usize - 1 - z) * image.width as usize + x]) * 0.1)
        .max(9.5)
}

impl Presentation {
    pub fn update(
        &mut self,
        camera: Camera,
        size: [u32; 2],
        time: f32,
    ) -> Vec<(usize, ModelInstance)> {
        let admission = Admission::new(camera, size);
        let visible: Vec<_> = self
            .bounds
            .iter()
            .map(|b| admission.admits_box(*b))
            .collect();
        self.advance(time, &visible, camera.free().is_none())
    }

    pub fn update_if_changed(
        &mut self,
        camera: Camera,
        size: [u32; 2],
        time: f32,
        map_table: bool,
        has_impacts: bool,
    ) -> Option<Vec<(usize, ModelInstance)>> {
        let admission = Admission::new(camera, size);
        let visible: Vec<_> = self
            .bounds
            .iter()
            .map(|b| admission.admits_box(*b))
            .collect();
        self.advance_state(time, &visible);
        let show_rim = camera.free().is_none();
        let state = (self.revision, map_table, has_impacts, show_rim);
        if !has_impacts && self.last_pushed == Some(state) {
            return None;
        }
        self.last_pushed = Some(state);
        Some(self.collect_active(show_rim))
    }

    fn ensure_buckets(&mut self) {
        if self.active_flags.len() == self.placements.len() && self.bucket_placements.len() == self.bounds.len() {
            return;
        }
        self.bucket_placements = vec![Vec::new(); self.bounds.len()];
        self.always_placements.clear();
        self.active_flags = vec![false; self.placements.len()];
        for (index, p) in self.placements.iter().enumerate() {
            match p.bucket {
                Some(b) if b < self.bucket_placements.len() => self.bucket_placements[b].push(index),
                _ => self.always_placements.push(index),
            }
        }
        for a in &self.active {
            if a.placement < self.active_flags.len() {
                self.active_flags[a.placement] = true;
            }
        }
    }

    fn advance(&mut self, time: f32, visible: &[bool], show_rim: bool) -> Vec<(usize, ModelInstance)> {
        self.advance_state(time, visible);
        self.collect_active(show_rim)
    }

    fn advance_state(&mut self, time: f32, visible: &[bool]) {
        self.ensure_buckets();
        let mut changed = false;
        if self.last.is_some_and(|last| time < last) {
            if !self.active.is_empty() {
                changed = true;
            }
            self.active.clear();
            self.active_flags.fill(false);
            self.counters.fill(0);
            self.epoch = 0;
            self.last = None;
        }
        self.last = Some(time);
        for bucket in 0..=self.bounds.len() {
            let indices = if bucket < self.bounds.len() {
                if !visible[bucket] {
                    continue;
                }
                &self.bucket_placements[bucket]
            } else {
                &self.always_placements
            };
            for &index in indices {
                if self.active_flags[index] {
                    continue;
                }
                let placement = &self.placements[index];
                let kind = &self.kinds[placement.kind];
                if kind.max_visible > 0 && self.counters[placement.kind] > kind.max_visible {
                    continue;
                }
                self.counters[placement.kind] = (self.counters[placement.kind] - 1).max(0);
                self.epoch = self.epoch.wrapping_add(1);
                self.active_flags[index] = true;
                self.active.push(Active {
                    placement: index,
                    remaining: kind.duration,
                    epoch: self.epoch,
                    last: None,
                });
                changed = true;
            }
        }
        let mut i = 0;
        while i < self.active.len() {
            let a = &mut self.active[i];
            if a.remaining > 0. {
                a.remaining -= time - a.last.unwrap_or(time);
            }
            a.last = Some(time);
            if self.kinds[self.placements[a.placement].kind].duration > 0. && a.remaining <= 0. {
                let removed = self.active.swap_remove(i);
                self.active_flags[removed.placement] = false;
                self.counters[self.placements[removed.placement].kind] =
                    self.counters[self.placements[removed.placement].kind].wrapping_add(1);
                changed = true;
            } else {
                i += 1;
            }
        }
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn collect_active(&self, show_rim: bool) -> Vec<(usize, ModelInstance)> {
        self.active
            .iter()
            .filter(|item| show_rim || !self.placements[item.placement].tabletop_rim)
            .map(|a| {
                let p = &self.placements[a.placement];
                let mut instance = p.instance;
                instance.animation_epoch = a.epoch;
                (p.slot, instance)
            })
            .collect()
    }
}
