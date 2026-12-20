use crate::compose::{find_direct, set_text_by_name};
use crate::{ComposedPlan, ComposedSubWindow, DEFAULT_VIEWPORT, GameWindowError, container_holder, layout_window, missing_window_refusal};
use content_reader_gui::gui::native::{Element, Fields, Guis};
use content_art::equipment_icon::Icon;
use std::collections::BTreeMap;
use viewer_native_gui::native_gui::{self, Holder, Layout, Resources, lifecycle::Instance};

const NICHE: &str = "equipment_designer_niche_icon_entry";

pub(super) fn tables(base: &[replay_data::rows::TableId], scripted: bool) -> std::borrow::Cow<'_, [replay_data::rows::TableId]> {
    if !scripted {
        return std::borrow::Cow::Borrowed(base);
    }
    let mut all = base.to_vec();
    all.extend(dashboard_text::triggers::RECORDED_TABLES.iter().filter(|id| !base.contains(id)));
    std::borrow::Cow::Owned(all)
}

#[derive(Default, Hash)]
pub(super) struct Niches {
    sprite: String,
    frames: i32,
    selected: Option<i32>,
}

impl Niches {
    pub fn load(shared: &viewer_window_host::SharedInterface, window: &str, path: &str, selected: Option<i32>, assets: &mut native_gui::Assets) -> Self {
        use content_reader_gui::gui::native::sprites::SpriteKind;
        let Some(button) = shared.guis.template(window.as_bytes()).and_then(|root| find_direct(root, path)).and_then(Element::button) else { return Self::default() };
        let Some(sprite) = shared.registry.sprite(&button.sprite) else { return Self::default() };
        let SpriteKind::Plain(strip) = &sprite.kind else { return Self::default() };
        let sprite = String::from_utf8_lossy(&button.sprite).into_owned();
        let outline = format!("{sprite}_selected");
        if shared.registry.sprite(outline.as_bytes()).is_some() {
            assets.sprites.insert(outline.into_bytes());
        }
        crate::compose::collect_template_assets(&shared.guis, &shared.localisation, &[NICHE], assets);
        Self { sprite, frames: strip.frames, selected }
    }

    pub fn available(&self) -> bool {
        self.frames > 0 && self.selected.is_some()
    }

    pub fn show(&self, window: &mut Menu<'_>, choose: impl Fn(i32) -> String) -> Result<(), GameWindowError> {
        let items: Vec<_> = (1..=self.frames).map(|frame| Item {
            model: None,
            name: format!("Role icon {frame}"),
            action: Action::Choose(choose(frame)),
        }).collect();
        window.cover("niche_icon_selector");
        window.grid("niche_icon_selector/grid_container/buttons_grid", NICHE, &items, |instance, entry, i| {
            let frame = i as i32 + 1;
            for (name, sprite) in [("icon", self.sprite.clone()), ("selection", format!("{}_selected", self.sprite))] {
                if name == "selection" && self.selected != Some(frame) {
                    crate::compose::hide_by_name(instance, entry, name);
                } else if let Some(control) = find_direct(entry, name) {
                    crate::compose::set_sprite_by_name(instance, entry, name, &sprite);
                    let _ = instance.set_frame(entry, control, frame);
                }
            }
        })
    }
}

pub(super) fn add_icon(assets: &mut native_gui::Assets, icon: &Icon) {
    match icon {
        Icon::Sprite(name) => assets.sprites.insert(name.as_bytes().to_vec()),
        Icon::Path(path) => assets.textures.insert(path.as_bytes().to_vec()),
    };
}

pub(super) fn set_icon(instance: &mut Instance, root: &Element, name: &str, icon: Option<&Icon>, resources: &dyn Resources) {
    let Some(control) = find_direct(root, name) else { return };
    let Ok(bound) = instance.control(root, control) else { return };
    match icon {
        Some(Icon::Sprite(sprite)) => bound.sprite = Some(sprite.as_bytes().to_vec()),
        Some(Icon::Path(path)) if let Some(native_gui::TextureFile::Loaded(texture)) = resources.texture_file(path.as_bytes()) => bound.texture = Some(texture),
        _ => {
            let _ = instance.hide(root, control);
        }
    }
}

pub(super) struct Menu<'a> {
    pub layers: &'a content_reader_layers::ResolvedLayers,
    pub decode: content_reader_image::native::Decode,
    pub plan: &'a mut ComposedPlan,
    pub layout: &'a Layout,
    pub root: &'a Element,
    pub guis: &'a Guis,
    pub resources: &'a dyn Resources,
}

pub(super) struct Item {
    pub name: String,
    pub action: Action,
    pub model: Option<String>,
}

pub(super) enum Action {
    Choose(String),
    Inspect(Vec<String>),
}

impl Menu<'_> {
    pub fn link(&mut self, path: &str, view: String) {
        if let Some(button) = find_direct(self.root, path) {
            self.plan.view_links.insert(button.path.clone(), view);
        }
    }

    pub fn cover(&mut self, path: &str) {
        if let Some(panel) = find_direct(self.root, path) {
            self.plan.cover(self.layout, &panel.path);
        }
    }

    pub fn rect(&self, path: &str) -> Option<[f32; 4]> {
        let panel = find_direct(self.root, path)?;
        self.layout.regions.iter().find(|r| r.path == panel.path).map(|r| r.rect)
    }

    pub fn grid(&mut self, path: &str, template: &str, items: &[Item], paint: impl Fn(&mut Instance, &Element, usize)) -> Result<(), GameWindowError> {
        let Some(grid) = find_direct(self.root, path) else { return Ok(()) };
        let Some(holder) = self.layout.holders.iter().find(|h| h.path == grid.path) else { return Ok(()) };
        self.rows(grid, holder, template, items, paint)
    }

    pub fn dropdown(&mut self, path: &str, list: &str, template: &str, items: &[Item], paint: impl Fn(&mut Instance, &Element, usize)) -> Result<(), GameWindowError> {
        let Some(dropdown) = find_direct(self.root, path) else { return Ok(()) };
        let Fields::DropDown(drop) = &dropdown.fields else { return Ok(()) };
        let Some(expanded) = drop.expanded_window.as_deref() else { return Ok(()) };
        let Some(head) = container_holder(self.layout, &dropdown.path).or_else(|| container_holder(self.layout, &drop.inner.path)) else { return Ok(()) };
        let Some(container) = expanded.container() else { return Ok(()) };
        let window = layout_window(expanded, self.resources, DEFAULT_VIEWPORT.map(|v| v as i32), |instance| {
            let _ = instance.set_position(expanded, expanded, [0, 0]);
        })?;
        let mut panel = shifted(&head, [container.show_position.x.value, container.show_position.y.value]);
        panel.before = self.layout.parts.len();
        self.plan.covers.push((panel.before, [panel.origin[0], panel.origin[1], window.size[0] as f32 * panel.scale, window.size[1] as f32 * panel.scale]));
        self.plan.sub_windows.push(ComposedSubWindow {
            labels: BTreeMap::new(),
            views: BTreeMap::new(),
            before_part: panel.before,
            parts: panel.place([0, 0], &window),
            regions: Vec::new(),
            diagnostics: window.diagnostics,
            root_window: expanded.name().into_owned(),
            path_prefix: format!("{path}/"),
            close_paths: Vec::new(),
            tooltip_overrides: BTreeMap::new(),
        });
        let Some(grid) = find_direct(expanded, list) else { return Ok(()) };
        let Some(inside) = window.holders.iter().find(|h| h.path == grid.path) else { return Ok(()) };
        let mut holder = shifted(&panel, inside.logical);
        holder.content = inside.content;
        holder.position = inside.position;
        self.rows(grid, &holder, template, items, paint)
    }

    fn rows(&mut self, grid: &Element, holder: &Holder, template: &str, items: &[Item], paint: impl Fn(&mut Instance, &Element, usize)) -> Result<(), GameWindowError> {
        let Some(fields) = grid.grid() else { return Ok(()) };
        let entry = self.guis.template(template.as_bytes()).ok_or_else(|| GameWindowError::refused(missing_window_refusal(template)))?;
        let (origin, extent, cell) = native_gui::grid_geometry(grid, fields, holder.content).map_err(GameWindowError::failed)?;
        let columns = if fields.max_slots[1] == 1 { (extent[0] / cell[0].max(1)).max(1) } else { fields.max_slots[0].max(1) } as usize;
        let page = (extent[1] / cell[1].max(1)).max(1) as usize;
        let area = [holder.origin[0] + origin[0] as f32 * holder.scale, holder.origin[1] + origin[1] as f32 * holder.scale,
            extent[0] as f32 * holder.scale, extent[1] as f32 * holder.scale];
        let start = self.plan.scroll_steps(&grid.path, area, items.len().div_ceil(columns).saturating_sub(page), page) * columns;
        let viewport = DEFAULT_VIEWPORT.map(|value| value as i32);
        let shown = items.iter().enumerate().skip(start).take(page * columns);
        let slots = shown.clone().map(|(i, _)| (entry, [(i % columns) as i32, ((i - start) / columns) as i32]));
        let places = native_gui::finalize_grid_positions(grid, holder.content, viewport, slots, holder.position)
            .map_err(|why| GameWindowError::failed(why.to_string()))?.places();
        let shadow = find_direct(entry, "icon_slot_shadow").and_then(Element::icon);
        let model_width = shadow.and_then(|icon| self.resources.sprite(&icon.sprite)).map_or(cell[1], |sprite| sprite.extent()[0]);
        let inset = shadow.map_or(0, |sprite| sprite.position[0] as i32);
        for ((index, item), place) in shown.zip(places) {
            let row = layout_window(entry, self.resources, viewport, |instance| {
                set_text_by_name(instance, entry, "name", item.name.clone());
                if item.model.is_some() {
                    crate::compose::hide_by_name(instance, entry, "sprite");
                    crate::compose::hide_by_name(instance, entry, "icon_slot_shadow");
                    crate::compose::hide_by_name(instance, entry, "priority");
                    if let Some(text) = find_direct(entry, "name")
                        && let Some(field) = text.text_box()
                        && let Ok(bound) = instance.control(entry, text) {
                        bound.offset = Some([inset + model_width + 4 - field.position[0], 5 - field.position[1]]);
                    }
                }
                paint(instance, entry, index);
            })?;
            if let Some(name) = &item.model {
                match crate::designer_preview::thumbnail(self.layers, self.decode, name) {
                    Ok(texture) => {
                        let x = holder.origin[0] + (place[0] + inset + (model_width - cell[1]) / 2) as f32 * holder.scale;
                        let y = holder.origin[1] + place[1] as f32 * holder.scale;
                        let side = cell[1] as f32 * holder.scale;
                        self.plan.illustrations.push(([x, y, side, side], texture));
                    }
                    Err(why) => self.plan.warnings.push(format!("Model {name}: {why}")),
                }
            }
            let mut regions = holder.place_regions(place, &row.regions);
            if regions.is_empty() {
                regions.push(native_gui::Region {
                    path: entry.path.clone(), owner: None, background_index: None, scroll: None, slide: None,
                    rect: [holder.origin[0] + place[0] as f32 * holder.scale, holder.origin[1] + place[1] as f32 * holder.scale,
                        row.size[0] as f32 * holder.scale, row.size[1] as f32 * holder.scale],
                    clip: None, hit: None, disabled: false,
                });
            }
            let mut views = BTreeMap::new();
            let mut labels = BTreeMap::new();
            let mut tooltip_overrides = BTreeMap::new();
            for region in &regions {
                match &item.action {
                    Action::Choose(view) => {
                        views.insert(region.path.clone(), view.clone());
                    }
                    Action::Inspect(lines) => {
                        tooltip_overrides.insert(region.path.clone(), viewer_window_host::GameWindowTooltip {
                            title: item.name.clone(), body: (!lines.is_empty()).then(|| lines.join("\n")),
                            detail: None, missing: Vec::new(),
                        });
                    }
                }
                labels.insert(region.path.clone(), item.name.clone());
            }
            self.plan.sub_windows.push(ComposedSubWindow {
                labels, views, before_part: holder.before, parts: holder.place(place, &row), regions,
                diagnostics: row.diagnostics, root_window: template.to_owned(), path_prefix: format!("{}:{index}/", grid.path),
                close_paths: Vec::new(), tooltip_overrides,
            });
        }
        Ok(())
    }
}

fn shifted(holder: &Holder, by: [i32; 2]) -> Holder {
    let mut moved = holder.clone();
    moved.origin = [holder.origin[0] + by[0] as f32 * holder.scale, holder.origin[1] + by[1] as f32 * holder.scale];
    moved.logical = [holder.logical[0] + by[0], holder.logical[1] + by[1]];
    moved.clip = None;
    moved
}
