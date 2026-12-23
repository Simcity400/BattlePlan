
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

#[derive(Default)]
struct FastIntHasher(u64);

impl Hasher for FastIntHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517cc1b727220a95);
        }
    }
    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.0 = (self.0.rotate_left(5) ^ (i as u32 as u64)).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i)).wrapping_mul(0x517cc1b727220a95);
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastIntHasher>>;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use viewer_gpu::icon_tracks::{IconAnchor, IconFamily};
use viewer_native_gui::gui_resources::count_refused;
use viewer_native_gui::gui_resources::viewport as gui_resources_viewport;
use viewer_native_gui::icon_windows::PoolView;
use viewer_native_gui::icon_windows::Retry;
use viewer_foundation::label_reads::{label_anchors, label_name, overrides_ladder, unreadable};
use viewer_foundation::mode_visibility::{Priorities, PriorityIcon, Visibility};
use viewer_native_gui::native_resources::Context;
use viewer_gpu::province_schedule::Schedule;

use content_reader_gui::gui::native;
use content_reader_map::map::{MapData, ProvinceKind};
use content_reader_localisation::localisation::Localisation;
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;

use viewer_foundation::{allegiance::{self, Allegiance}, tables::{Available, core, rows}};
use viewer_gpu::camera::Camera;
use viewer_native_gui::{
    native_gui::{self, lifecycle::{MapIconPool, SlotId}},
    sprites::{self, Batch},
};

#[derive(Clone, Debug, PartialEq)]
pub struct LabelDefines {
    pub after: Vec<f32>,
    pub dot_cutoff: [f32; 2],
    pub text_cutoff: [f32; 2],
    pub max_points_for_percent: f32,
    pub capital_cutoff: [f32; 2],
    pub priorities: Priorities,
}

impl LabelDefines {
    pub fn load(defines: &content_reader_defines::defines::Defines) -> io::Result<Self> {
        let number = |section: &str, key: &str| -> io::Result<f32> {
            let value = defines.number(section, key)? as f32;
            if value.is_finite() {
                Ok(value)
            } else {
                Err(invalid(format!("NDefines.{section}.{key} is outside f32")))
            }
        };
        let graphics = |key: &str| number("NGraphics", key);
        let levels = graphics("VICTORY_POINT_LEVELS")?;
        let after = defines.numbers("NGraphics", "VICTORY_POINT_MAP_ICON_AFTER")?;
        if levels < 1.0 || levels.fract() != 0.0 || after.len() < levels as usize {
            return Err(invalid(
                "NDefines.NGraphics.VICTORY_POINT_MAP_ICON_AFTER has fewer entries than VICTORY_POINT_LEVELS",
            ));
        }
        Ok(Self {
            after: after[..levels as usize].iter().map(|&v| v as f32).collect(),
            dot_cutoff: [
                graphics("VICTORY_POINT_MAP_ICON_DOT_CUTOFF_MIN")?,
                graphics("VICTORY_POINT_MAP_ICON_DOT_CUTOFF_MAX")?,
            ],
            text_cutoff: [
                graphics("VICTORY_POINT_MAP_ICON_TEXT_CUTOFF_MIN")?,
                graphics("VICTORY_POINT_MAP_ICON_TEXT_CUTOFF_MAX")?,
            ],
            max_points_for_percent: graphics(
                "VICTORY_POINT_MAP_ICON_MAX_VICTORY_POINTS_FOR_PERCENT",
            )?,
            capital_cutoff: [
                graphics("CAPITAL_ICON_CUTOFF")?,
                graphics("VICTORY_POINT_MAP_ICON_CAPITAL_CUTOFF_MAX")?,
            ],
            priorities: Priorities::load(defines)?,
        })
    }
}

const FRAMES_PER_SHAPE: u32 = 5;

pub const ANCHOR_STACK: u32 = viewer_foundation::label_reads::VICTORY_POINT;

use viewer_native_gui::native_windows::CAPITAL_WINDOW;
use viewer_native_gui::native_windows::VICTORY_POINT_WINDOW;

const ICON: &str = "icon";
const LABEL_ALIGNMENT: u8 = 0x0A;
const TEXT: &str = "text";
const TEXT_PART: &str = ".text";

pub fn shape_group(capital: bool, victory_points: i32, defines: &LabelDefines) -> u32 {
    if capital {
        return 0;
    }
    let level = defines
        .after
        .iter()
        .skip(1)
        .take_while(|&&after| victory_points as f32 >= after)
        .count();
    (defines.after.len() - level) as u32
}


pub fn frame_index(shape: u32, allegiance: Allegiance) -> u32 {
    shape * FRAMES_PER_SHAPE + allegiance.index()
}

pub(crate) fn dot_cutoff(capital: bool, victory_points: i32, defines: &LabelDefines) -> f32 {
    let [low, high] = defines.dot_cutoff;
    if capital {
        defines.capital_cutoff[0]
    } else {
        let fraction = victory_points as f32 / defines.max_points_for_percent;
        (fraction * (high - low) + low).min(high)
    }
}

pub(crate) fn text_cutoff(capital: bool, victory_points: i32, defines: &LabelDefines) -> f32 {
    let [low, high] = defines.text_cutoff;
    if capital {
        defines.capital_cutoff[1]
    } else {
        let step = (1.0 / f64::from(defines.max_points_for_percent)) as f32;
        (high - low) * step * victory_points as f32 + low
    }
}

pub struct LabelContent {
    pub defines: LabelDefines,
    pub anchors: BTreeMap<u32, [f32; 3]>,
    pub centroid_fallbacks: Vec<u32>,
}

impl LabelContent {
    pub fn load(defines: &content_reader_defines::defines::Defines) -> io::Result<Self> {
        Ok(Self {
            defines: LabelDefines::load(defines)?,
            anchors: BTreeMap::new(),
            centroid_fallbacks: Vec::new(),
        })
    }

    pub fn set_anchors(
        &mut self,
        provinces: impl Iterator<Item = u32>,
        anchor: impl Fn(u32) -> Option<[f32; 3]>,
        seeded: impl Fn(u32) -> bool,
    ) {
        (self.anchors, self.centroid_fallbacks) = label_anchors(provinces, anchor, seeded);
    }
}

pub struct LabelInputs<'a> {
    pub content: &'a LabelContent,
    pub localisation: &'a Localisation,
    pub map: &'a MapData,
    pub visibility: Visibility,
}

#[derive(Clone, Copy)]
pub struct LabelProjection {
    pub camera: Camera,
    pub viewport: [u32; 2],
    pub ui_scale: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LabelReport {
    pub icons: usize,
    pub texts: usize,
    pub refused_gui: BTreeMap<String, usize>,
    pub refused_names: usize,
    pub refused_localisation: BTreeMap<String, BTreeMap<u32, usize>>,
    pub perspective: Option<String>,
}

mod projection;
pub use projection::{LabelTables, NO_VICTORY_POINTS, TIED_VICTORY_POINTS, note_withheld, note_withheld_capitals, unreadable_overrides};

impl LabelReport {
    pub fn warnings(&self) -> Vec<String> {
        let provinces = |provinces: &BTreeMap<u32, usize>| {
            provinces
                .keys()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let localisation = self.refused_localisation.iter().map(|(reason, at)| {
            format!(
                "{} victory-point names are not drawn: {reason}; provinces {}",
                at.len(),
                provinces(at)
            )
        });
        localisation
            .chain(
                self.refused_gui
                    .iter()
                    .map(|(why, count)| format!("Map labels: {count} {why}")),
            )
            .collect()
    }
}

fn mode_label(capital: bool, visibility: &Visibility) -> Option<bool> {
    (capital || visibility.province_icons).then_some(visibility.label_text)
}

pub fn prepare(
    inputs: &LabelInputs<'_>,
    tables: &map_display_data::landscape::Labels,
) -> io::Result<PreparedLabels> {
    let defines = &inputs.content.defines;
    let mut candidates = Vec::with_capacity(tables.candidates.len());
    for province in tables.candidates.iter() {
        let Some(definition) = inputs.map.definitions.get(&province.province) else {
            continue;
        };
        if matches!(definition.kind, ProvinceKind::Sea | ProvinceKind::Lake) {
            continue;
        }
        let capital = province.capital;
        let victory_points = province.victory_points;
        if victory_points <= 0 && !capital {
            continue;
        }
        let Some(named) = mode_label(capital, &inputs.visibility) else {
            continue;
        };
        let Some(anchor) = inputs.content.anchors.get(&province.province) else {
            continue;
        };
        let shape = shape_group(capital, victory_points, defines);
        let icon = if capital {
            PriorityIcon::Capital
        } else {
            PriorityIcon::VictoryPoints
        };
        candidates.push(Candidate {
            province: province.province,
            world: *anchor,
            capital,
            frame: (shape * FRAMES_PER_SHAPE
                + province
                    .controller
                    .and_then(|slot| tables.allegiances.get(&slot).copied())
                    .unwrap_or(Allegiance::Other.index())) as i32
                + 1,
            priority: defines.priorities.get(inputs.visibility.priorities, icon),
            dot: dot_cutoff(capital, victory_points, defines),
            text: text_cutoff(capital, victory_points, defines),
            name: match &province.name {
                _ if !named => Ok(None),
                map_display_data::landscape::LabelName::Value { text } => {
                    Ok(text.as_deref().map(Arc::from))
                }
                map_display_data::landscape::LabelName::Refused { reason } => Err(reason.clone()),
            },
        });
    }
    Ok(PreparedLabels {
        perspective: tables.perspective.clone(),
        candidates,
        placed: Vec::new(),
        report: LabelReport {
            perspective: tables.perspective.clone(),
            ..Default::default()
        },
    })
}

struct Candidate {
    province: u32,
    world: [f32; 3],
    capital: bool,
    frame: i32,
    priority: i8,
    dot: f32,
    text: f32,
    name: Result<Option<Arc<str>>, String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Label {
    province: u32,
    screen: [f32; 2],
    depth: f32,
    capital: bool,
    frame: i32,
    priority: i8,
    text: Option<Arc<str>>,
    anchors: [IconAnchor; 2],
}

#[derive(Default)]
pub struct PreparedLabels {
    candidates: Vec<Candidate>,
    placed: Vec<Label>,
    perspective: Option<String>,
    pub report: LabelReport,
}

impl PreparedLabels {
    pub fn project(&mut self, at: &LabelProjection) {
        let extent = gui_resources_viewport(at.viewport, at.ui_scale);
        self.report = LabelReport {
            perspective: self.perspective.clone(),
            ..Default::default()
        };
        self.placed.clear();
        self.placed.reserve(self.candidates.len());
        for candidate in &self.candidates {
            let world = candidate.world;
            let height = at.camera.icon_distance(world);
            if height >= candidate.dot {
                continue;
            }
            let Some(projection) = at.camera.project_map_icon(world, at.viewport, extent) else {
                continue;
            };
            let text = if height >= candidate.text {
                None
            } else {
                match &candidate.name {
                    Ok(name) => name.clone(),
                    Err(reason) => {
                        self.report.refused_names += 1;
                        *self
                            .report
                            .refused_localisation
                            .entry(reason.clone())
                            .or_default()
                            .entry(candidate.province)
                            .or_default() += 1;
                        None
                    }
                }
            };
            self.placed.push(Label {
                province: candidate.province,
                screen: projection.position,
                depth: projection.depth,
                capital: candidate.capital,
                frame: candidate.frame,
                priority: candidate.priority,
                text,
                anchors: [candidate.dot, candidate.text].map(|cutoff| IconAnchor {
                    world,
                    cutoff,
                    family: IconFamily::Labels,
                    moves: None,
                }),
            });
        }
    }
}

#[derive(Debug, Default)]
pub struct LabelView {
    pools: [PoolView; 2],
    shown: Vec<Label>,
    shown_dirty: Vec<bool>,
    projected: LabelReport,
    drawn: Batch,
    report: Arc<LabelReport>,
    texts: [BTreeMap<SlotId, String>; 2],
    written: [HashMap<u32, Written>; 2],
    painted: [viewer_native_gui::icon_windows::Painted<u32, [IconAnchor; 2]>; 2],
    labels: HashMap<u32, usize>,
    owners: Vec<viewer_native_gui::icon_windows::Owner>,
    pointed: Option<u32>,
    named: std::collections::HashSet<u32>,
}

#[derive(Debug)]
struct Written {
    slot: SlotId,
    frame: i32,
    text: Option<Arc<str>>,
}

impl LabelView {
    pub fn drawn(&self) -> &Batch {
        &self.drawn
    }

    pub fn report(&self) -> &LabelReport {
        &self.report
    }

    pub fn report_arc(&self) -> &Arc<LabelReport> {
        &self.report
    }

    pub fn set_quiet(&mut self, quiet: bool) {
        for pool in &mut self.pools {
            pool.set_quiet(quiet);
        }
    }

    pub fn set_cleaning(&mut self, cleaning: bool) {
        for pool in &mut self.pools {
            pool.set_cleaning(cleaning);
        }
    }

    pub fn running_visibly(&self) -> bool {
        self.pools.iter().any(PoolView::running_visibly)
    }

    pub fn retries(&self) -> Vec<Retry> {
        self.pools.iter().filter_map(PoolView::retry).collect()
    }

    pub fn take_running(&mut self) -> bool {
        let vp = self.pools[0].take_running();
        let capital = self.pools[1].take_running();
        vp || capital
    }
}

const CROWDING_GAP: f32 = 2.0;
const CROWDING_CELL: f32 = 128.0;

fn uncrowded(boxes: &[Option<[f32; 4]>], dots: &[Option<[f32; 4]>], order: &[usize], shown_before: &dyn Fn(usize) -> bool) -> Vec<bool> {
    type Cells = FastMap<(i32, i32), Vec<(usize, [f32; 4])>>;
    let span = |low: f32, high: f32| (low / CROWDING_CELL).floor() as i32..=(high / CROWDING_CELL).floor() as i32;
    let put = |cells: &mut Cells, at: usize, [x0, y0, x1, y1]: [f32; 4]| {
        for cx in span(x0, x1) {
            for cy in span(y0, y1) {
                cells.entry((cx, cy)).or_default().push((at, [x0, y0, x1, y1]));
            }
        }
    };
    let hits = |cells: &Cells, at: usize, grown: [f32; 4]| {
        span(grown[0], grown[2]).any(|cx| {
            span(grown[1], grown[3]).any(|cy| {
                cells.get(&(cx, cy)).is_some_and(|kept| {
                    kept.iter().any(|&(owner, other)| owner != at && grown[0] < other[2] && other[0] < grown[2] && grown[1] < other[3] && other[1] < grown[3])
                })
            })
        })
    };
    let mut taken = Cells::default();
    let mut shown = vec![true; boxes.len()];
    for &at in order {
        if let Some([x0, y0, x1, y1]) = boxes[at] {
            let gap = if shown_before(at) { -CROWDING_GAP } else { CROWDING_GAP };
            if hits(&taken, at, [x0 - gap, y0 - gap, x1 + gap, y1 + gap]) {
                shown[at] = false;
            } else {
                put(&mut taken, at, [x0, y0, x1, y1]);
            }
        }
        if let Some(dot) = dots[at] {
            put(&mut taken, at, dot);
        }
    }
    shown
}

impl PreparedLabels {
    pub fn draw(
        &self,
        context: &Context<'_, impl native_gui::Resources + native_gui::Sheets>,
        schedule: &Schedule,
        pointed: Option<u32>,
        view: &mut LabelView,
    ) {
        self.draw_scheduled(context, &self.dirty(schedule), pointed, view);
    }

    fn uncrowded_names(
        &self,
        context: &Context<'_, impl native_gui::Resources + native_gui::Sheets>,
        pointed: Option<u32>,
        view: &LabelView,
    ) -> Vec<Option<Arc<str>>> {
        let geometry = [VICTORY_POINT_WINDOW, CAPITAL_WINDOW].map(|name| {
            let root = context.windows.gui_type(name.as_bytes())?;
            let size = native_gui::container_frame(root, Some(context.viewport)).ok()?.size;
            let text = root.find(native::Kind::TextBox, TEXT.as_bytes())?.text_box()?;
            let font = context.resources.font(&text.font)?;
            let icon = root.find(native::Kind::Icon, ICON.as_bytes())?.icon()?;
            let mark = context.resources.sprite(&icon.sprite).map(|sprite| {
                let frames = sprite.frames.max(1);
                let [width, height] = if sprite.vertical { [sprite.texture[0], sprite.texture[1] / frames] } else { [sprite.texture[0] / frames, sprite.texture[1]] };
                [icon.position[0], icon.position[1], icon.position[0] + width as f32 * icon.scale, icon.position[1] + height as f32 * icon.scale]
            });
            Some((size, text, font, mark))
        });
        let placed = |label: &Label| {
            let (size, ..) = geometry[usize::from(label.capital)].as_ref()?;
            Some(viewer_native_gui::icon_windows::point(label.screen, *size, LABEL_ALIGNMENT).map(|value| value as f32))
        };
        let dots: Vec<Option<[f32; 4]>> = self
            .placed
            .iter()
            .map(|label| {
                let [x, y] = placed(label)?;
                let [x0, y0, x1, y1] = geometry[usize::from(label.capital)].as_ref()?.3?;
                Some([x + x0, y + y0, x + x1, y + y1])
            })
            .collect();
        let boxes: Vec<Option<[f32; 4]>> = self
            .placed
            .iter()
            .map(|label| {
                let name = label.text.as_deref()?;
                let (_, text, font, _) = geometry[usize::from(label.capital)].as_ref()?;
                let mut advance = 0i32;
                let mut top: Option<i32> = None;
                let mut bottom: Option<i32> = None;
                for ch in name.chars() {
                    let Some(glyph) = font.glyphs.glyphs.get(&u32::from(ch)) else {
                        continue;
                    };
                    advance += glyph.xadvance;
                    if glyph.height > 0 {
                        top = Some(top.map_or(glyph.yoffset, |best| best.min(glyph.yoffset)));
                        let low = glyph.yoffset + glyph.height;
                        bottom = Some(bottom.map_or(low, |best| best.max(low)));
                    }
                }
                let (top, bottom) = (top?, bottom?);
                let [x, y] = placed(label)?;
                let [left, down] = [x + text.position[0] as f32, y + text.position[1] as f32];
                Some([left, down + top as f32, left + (advance as f32).min(text.max_width as f32), down + bottom as f32])
            })
            .collect();
        let mut order: Vec<usize> = (0..self.placed.len()).collect();
        order.sort_by_key(|&at| {
            let label = &self.placed[at];
            (Some(label.province) != pointed, std::cmp::Reverse(label.priority), (label.frame - 1).div_euclid(FRAMES_PER_SHAPE as i32), label.province)
        });
        let shown = uncrowded(&boxes, &dots, &order, &|at| view.named.contains(&self.placed[at].province));
        self.placed.iter().zip(shown).map(|(label, shown)| label.text.clone().filter(|_| shown)).collect()
    }

    pub fn cleaning(&self, schedule: &Schedule) -> bool {
        self.placed.iter().any(|label| schedule.cleans(label.province))
    }

    pub fn dirty(&self, schedule: &Schedule) -> Vec<bool> {
        if schedule.all_dirty() {
            return vec![true; self.placed.len()];
        }
        self.placed
            .iter()
            .map(|label| schedule.dirty(label.province))
            .collect()
    }

    pub fn draw_scheduled(
        &self,
        context: &Context<'_, impl native_gui::Resources + native_gui::Sheets>,
        dirty: &[bool],
        pointed: Option<u32>,
        view: &mut LabelView,
    ) {
        assert_eq!(dirty.len(), self.placed.len());
        use viewer_native_gui::icon_windows::{Owner, Plan};
        if view.pointed == pointed && self.nothing_due(context, dirty, view) {
            viewer_runtime::redraws::note("labels.nothing_due", 1);
            for (pool, name) in view.pools.iter_mut().zip([VICTORY_POINT_WINDOW, CAPITAL_WINDOW]) {
                pool.stood_still(name);
            }
            return;
        }
        let names = self.uncrowded_names(context, pointed, view);
        view.pointed = pointed;
        view.named.clear();
        view.named.extend(
            self.placed
                .iter()
                .zip(&names)
                .filter(|(_, name)| name.is_some())
                .map(|(label, _)| label.province),
        );
        view.drawn.clear();
        let mut report = self.report.clone();
        view.labels.clear();
        for (index, name) in [VICTORY_POINT_WINDOW, CAPITAL_WINDOW]
            .into_iter()
            .enumerate()
        {
            if !view.pools[index].same(context) {
                view.texts[index].clear();
                view.written[index].clear();
            }
            let labels = &mut view.labels;
            view.owners.clear();
            for (at, label) in self
                .placed
                .iter()
                .enumerate()
                .filter(|(_, label)| usize::from(label.capital) == index)
            {
                labels.insert(label.province, at);
                view.owners.push(Owner {
                    id: label.province,
                    screen: label.screen,
                    dirty: dirty[at],
                });
            }
            let controls = context.windows.gui_type(name.as_bytes()).map(|root| {
                let icon = root
                    .find(native::Kind::Icon, ICON.as_bytes())
                    .ok_or_else(|| format!("no icon named {ICON}"))?;
                let text = root
                    .find(native::Kind::TextBox, TEXT.as_bytes())
                    .ok_or_else(|| format!("no text box named {TEXT}"))?;
                Ok::<_, String>((icon, text))
            });
            let held = std::cell::RefCell::new(std::mem::take(&mut view.written[index]));
            view.pools[index].present_kept(
                context,
                &Plan {
                    name,
                    kind: if index == 0 {
                        MapIconPool::Label
                    } else {
                        MapIconPool::Capital
                    },
                    alignment: LABEL_ALIGNMENT,
                    owners: &view.owners,
                },
                Box::new(|instance, root| {
                    let text = root
                        .find(native::Kind::TextBox, TEXT.as_bytes())
                        .ok_or_else(|| format!("no text box named {TEXT}"))?;
                    instance.hide(root, text)?;
                    instance.set_hide_flag(root, text, true)
                }),
                |owner, slot, instance, root| {
                    let (icon, control) = controls
                        .as_ref()
                        .expect("the helper found the template")
                        .as_ref()
                        .map_err(Clone::clone)?;
                    let label = &self.placed[labels[&owner]];
                    let name = &names[labels[&owner]];
                    held.borrow_mut().remove(&owner);
                    instance.set_frame(root, icon, label.frame)?;
                    let text = name.as_deref().unwrap_or_default();
                    if view.texts[index].get(&slot).map_or("", String::as_str) != text {
                        if text.is_empty() {
                            instance.hide(root, control)?;
                            instance.set_hide_flag(root, control, true)?;
                        } else {
                            instance.set_text(root, control, text, context.resources)?;
                            instance.set_hide_flag(root, control, false)?;
                            instance.show(root, control)?;
                        }
                        view.texts[index].insert(slot, text.to_owned());
                    }
                    held.borrow_mut().insert(
                        owner,
                        Written {
                            slot,
                            frame: label.frame,
                            text: name.clone(),
                        },
                    );
                    Ok(())
                },
                |owner, slot| {
                    let label = &self.placed[labels[owner]];
                    held.borrow().get(owner).is_some_and(|written| {
                        written.slot == slot
                            && written.frame == label.frame
                            && written.text == names[labels[owner]]
                    })
                },
                &mut report.refused_gui,
            );
            let written = &mut view.written[index];
            *written = held.into_inner();
            if written.len() > view.owners.len() {
                let live: std::collections::HashSet<u32> =
                    view.pools[index].live().into_iter().map(|(owner, _)| owner).collect();
                written.retain(|owner, _| live.contains(owner));
            }
        }
        if view.pools[0].quiet() {
            view.report = Arc::new(report);
            return;
        }
        let labels = &view.labels;
        let batch = &mut view.drawn;
        let mut drawn: Vec<_> = view
            .pools
            .iter()
            .enumerate()
            .flat_map(|(pool, view)| view.drawn_generations().map(move |drawn| (pool, drawn)))
            .map(|(pool, (drawn, generation))| (&self.placed[labels[&drawn.owner]], drawn, pool, generation))
            .collect();
        drawn.sort_by(|a, b| {
            b.0.depth
                .total_cmp(&a.0.depth)
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| a.1.owner.cmp(&b.1.owner))
        });
        let painted = &mut view.painted;
        for (ordinal, (label, drawn, pool, generation)) in drawn.into_iter().enumerate() {
            let layer = sprites::layer(label.priority, ordinal as u32, 0);
            batch.at_layer(layer);
            batch.at_anchor(Some(label.anchors[0]));
            batch.at_part_anchor(TEXT_PART, label.anchors[1]);
            let draw = |batch: &mut Batch| native_gui::draw(&drawn.layout, drawn.origin, context.resources, batch);
            match painted[pool]
                .paint(
                    sprites::WindowKey::new(sprites::WindowPool::Label, pool as u32, drawn.owner),
                    drawn.owner, generation, drawn.origin, layer, label.anchors, batch, draw)
            {
                Ok(()) => {
                    report.icons += 1;
                    report.texts +=
                        usize::from(!label.text.as_deref().unwrap_or_default().is_empty());
                }
                Err(why) => count_refused(
                    &mut report.refused_gui,
                    if label.capital {
                        CAPITAL_WINDOW
                    } else {
                        VICTORY_POINT_WINDOW
                    },
                    &[why],
                ),
            }
        }
        batch.at_anchor(None);
        for painted in painted {
            painted.finish();
        }
        view.shown.clone_from(&self.placed);
        view.shown_dirty.clear();
        view.shown_dirty.extend_from_slice(dirty);
        view.projected.clone_from(&self.report);
        view.report = Arc::new(report);
    }

    fn nothing_due(
        &self,
        context: &Context<'_, impl native_gui::Resources + native_gui::Sheets>,
        dirty: &[bool],
        view: &LabelView,
    ) -> bool {
        if view.shown_dirty != dirty {
            viewer_runtime::redraws::note("labels.due.dirty", 1);
            return false;
        }
        if view.shown != self.placed {
            viewer_runtime::redraws::note("labels.due.placed", 1);
            return false;
        }
        if view.projected != self.report {
            viewer_runtime::redraws::note("labels.due.projection", 1);
            return false;
        }
        view.pools.iter().enumerate().all(|(index, pool)| {
            pool.stands_still(context)
                && pool.kept_windows().all(|(owner, slot)| {
                    view.written[index].get(&owner).is_some_and(|written| {
                        written.slot == slot
                            && view.labels.get(&owner).is_some_and(|&at| {
                                written.frame == self.placed[at].frame
                                    && written.text == self.placed[at].text
                            })
                    })
                })
        })
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
