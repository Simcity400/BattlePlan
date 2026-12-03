use crate::document::{Content, Document};
use eframe::{egui, egui_wgpu, wgpu};
use replay::campaign::SeekResult;
use replay_data::{BranchId, Hour, rows::TableId};
use shader_pipeline::gpu::stats::CountedPasses as _;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use viewer_combat::{Drawn, OnScreen, Prepared, Product, ReadKey, Window};
use viewer_engagements::combat_selection::Selection;
use viewer_foundation::perspective::{Choice, Country, VISION_TABLES};
use viewer_gpu::gpu_contract::OUTPUT_FORMAT;
use viewer_native_gui::native_gui::pointer;
use viewer_native_gui::sprites::{IconTextures, SpritePass};
use viewer_playback::engaged_index::{cursor::Cursor, reading::{Read, Reading}};
use viewer_playback::on_reader::Held;
use viewer_playback::reader_frames::Frames;
use viewer_runtime::reads::Reads;

const EXTENT: [f32; 2] = [1920.0, 1080.0];
const SETTLED: f32 = 10.0;
const STEPS_BEFORE_SEEK: Hour = 32;
const ANIMATION_FRAME: Duration = Duration::from_millis(50);

pub const BUSY: &str = "\u{2026}";
pub const HOUR_MISSING: &str = "Battle data missing at this hour";
pub const NOT_COVERED: &str = "The recording does not cover this hour of the battle.";
pub const AS_A_SIDE: &str = "The battle window opens as one of the battle's countries.";
pub const ART_FAILED: &str = "The battle window's art could not be prepared.";
pub const NO_FRAMES: &str = "The battle window reads this recording through its reader, and was given no handle on it.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battle {
    first: Selection,
    result: Option<(u64, Hour)>,
}

impl Battle {
    pub fn land(combat: u64) -> Self {
        Self { first: Selection::Land(combat), result: None }
    }

    pub fn naval(combat: Option<u64>, result: Option<(u64, Hour)>) -> Option<Self> {
        let first = match (combat, result) {
            (Some(combat), _) => Selection::Naval(combat),
            (None, Some((id, _))) => Selection::NavalResult(id),
            (None, None) => return None,
        };
        Some(Self { first, result })
    }

    pub fn at(self, hour: Hour) -> Selection {
        match self.result {
            Some((id, from)) if hour >= from => Selection::NavalResult(id),
            _ => self.first,
        }
    }

    fn opens(self, selection: Selection) -> Hour {
        match (selection, self.result) {
            (Selection::NavalResult(_), Some((_, from))) => from,
            _ => Hour::MIN,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub branch: BranchId,
    pub hour: Hour,
    pub jump: u64,
    pub sequence: u64,
    pub played_from: Hour,
    pub lead_slot: u32,
    pub lead_tag: String,
    pub live: Vec<[Hour; 2]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pointer {
    pub at: Option<[f32; 2]>,
    pub presses: Vec<(bool, [f32; 2])>,
    pub held: bool,
    pub wheel: f32,
    pub shift: bool,
    pub ctrl: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hover {
    pub label: Option<String>,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub presented: Option<(Hour, u64)>,
    pub note: Option<String>,
    pub notes: Vec<String>,
    pub missing: Option<String>,
    pub close: bool,
    pub failed: bool,
    pub hover: Option<Hover>,
    pub repaint: Option<Duration>,
    pub picture: Option<[f32; 4]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub targets: usize,
    pub gpu_bytes: u64,
}

pub fn picture_bytes(size: [u32; 2]) -> u64 {
    u64::from(size[0]) * u64::from(size[1]) * 4
}

#[derive(Clone, Debug, PartialEq)]
struct Key {
    generation: u64,
    epoch: u64,
    branch: BranchId,
    hour: Hour,
    through: Hour,
    landing: bool,
    read: ReadKey,
}

type Hours = Vec<(Hour, Result<Product, String>)>;

struct Picture {
    texture: wgpu::Texture,
    id: egui::TextureId,
    size: [u32; 2],
    fit: f32,
    rect: [f32; 2],
}

struct Painting {
    primitives: Vec<egui::ClippedPrimitive>,
    screen: egui_wgpu::ScreenDescriptor,
}

enum Art {
    Warming(mpsc::Receiver<Result<Arc<IconTextures>, String>>),
    Ready(Box<Reader>),
    Failed(String),
}

pub struct View {
    content: Arc<Content>,
    replay: Held,
    frames: Option<Arc<Frames>>,
    battle: Battle,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: egui_wgpu::Renderer,
    wake: Arc<dyn Fn() + Send + Sync>,
    art: Art,
    picture: Option<Picture>,
    painting: Option<Painting>,
    body: [u32; 2],
    opened: Instant,
}

struct Reader {
    document: Document,
    battle: Battle,
    selection: Selection,
    window: Window,
    pass: SpritePass,
    arena: shader_pipeline::gpu::Arena,
    icons: Arc<IconTextures>,
    reads: Reads<Key, (Hours, [f64; 2])>,
    source: Source,
    tables: Vec<TableId>,
    generation: u64,
    epoch: u64,
    start: Hour,
    next: Option<Hour>,
    asked: Option<Key>,
    family: Option<ReadKey>,
    seen: Option<(u64, BranchId, Selection)>,
    epoch_sequence: u64,
    at_sequence: u64,
    answered_sequence: u64,
    queue: VecDeque<(Hour, Option<String>)>,
    at: Option<OnScreen>,
    shown: Option<OnScreen>,
    refused: Option<(Hour, String)>,
    closed: Option<Hour>,
    drawn: Option<Drawn>,
    drew: Option<([u32; 2], u64)>,
    notes: Vec<String>,
    settling: Arc<AtomicBool>,
    hovered: Option<[f32; 2]>,
    animated: Option<Instant>,
    closes: bool,
}

#[derive(Clone)]
enum Source {
    Replay(Arc<Mutex<Cursor>>),
    Reading(Arc<Mutex<Reading>>, Arc<Frames>),
}

impl Source {
    fn first_hour(&self, replay: Option<&replay::campaign::Replay>, branch: BranchId) -> Option<Hour> {
        match self {
            Source::Replay(_) => replay?.pieces(branch).first().map(|piece| piece.first_hour),
            Source::Reading(_, frames) => frames.line(branch).ok().and_then(|line| line.stretches.first().map(|stretch| stretch.first)),
        }
    }
}

impl View {
    pub(crate) fn open(content: Arc<Content>, replay: Held, frames: Option<Frames>, battle: Battle, (device, queue): (wgpu::Device, wgpu::Queue), target_format: wgpu::TextureFormat, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let renderer = egui_wgpu::Renderer::new(&device, target_format, egui_wgpu::RendererOptions { dithering: false, ..Default::default() });
        let frames = frames.map(Arc::new);
        let art = match content.scene_textures.uploaded_icons(&device) {
            Some(icons) => Self::reader(&content, &replay, frames.as_ref(), battle, &device, &queue, icons),
            None => {
                let (sender, receiver) = mpsc::sync_channel(1);
                let (held, device, queue, wake) = (Arc::clone(&content), device.clone(), queue.clone(), Arc::clone(&wake));
                let started = std::thread::Builder::new().name("battle art".into()).spawn(move || {
                    let made = held.scene_textures.icons(&device, &queue).map_err(|error| format!("Could not upload the battle window's art: {error}"));
                    let _ = sender.send(made);
                    wake();
                });
                match started {
                    Ok(_) => Art::Warming(receiver),
                    Err(error) => Art::Failed(format!("{ART_FAILED} {error}")),
                }
            }
        };
        Self { content, replay, frames, battle, device, queue, renderer, wake, art, picture: None, painting: None, body: [0; 2], opened: Instant::now() }
    }

    fn reader(content: &Arc<Content>, replay: &Held, frames: Option<&Arc<Frames>>, battle: Battle, device: &wgpu::Device, queue: &wgpu::Queue, icons: Arc<IconTextures>) -> Art {
        match Reader::open(content, replay, frames, battle, device, queue, icons) {
            Ok(reader) => Art::Ready(Box::new(reader)),
            Err(why) => Art::Failed(why),
        }
    }

    pub fn same_content(&self, content: &Arc<Content>) -> bool {
        Arc::ptr_eq(&self.content, content)
    }

    pub fn battle(&self) -> Battle {
        self.battle
    }

    pub fn cost(&self) -> Cost {
        match &self.picture {
            Some(picture) => Cost { targets: 1, gpu_bytes: picture_bytes(picture.size) },
            None => Cost::default(),
        }
    }

    pub fn frame(&mut self, request: &Request, body: [u32; 2], scale: f32, pointer: Option<Pointer>) -> Output {
        self.body = body;
        if let Art::Warming(receiver) = &self.art {
            self.art = match receiver.try_recv() {
                Ok(Ok(icons)) => Self::reader(&self.content, &self.replay, self.frames.as_ref(), self.battle, &self.device, &self.queue, icons),
                Ok(Err(why)) => Art::Failed(why),
                Err(mpsc::TryRecvError::Empty) => return Output { note: Some(BUSY.into()), ..Output::default() },
                Err(mpsc::TryRecvError::Disconnected) => Art::Failed(ART_FAILED.into()),
            };
        }
        let reader = match &mut self.art {
            Art::Ready(reader) => reader,
            Art::Failed(why) => return Output { note: Some(why.clone()), failed: true, ..Output::default() },
            Art::Warming(_) => return Output { note: Some(BUSY.into()), ..Output::default() },
        };
        let time = SETTLED + self.opened.elapsed().as_secs_f32();
        let mut out = Output::default();
        let placed = |picture: &Picture| [(body[0] as f32 - picture.size[0] as f32) / 2.0, 0.0, picture.size[0] as f32, picture.size[1] as f32];
        let input = pointer.as_ref().and_then(|pointer| {
            let picture = self.picture.as_ref()?;
            let [x, y, ..] = placed(picture);
            Some(reader.pointer(pointer, [x, y], picture.fit * scale))
        });
        let wake = Arc::clone(&self.wake);
        let step = reader.frame(request, body, scale, time, input.flatten(), pointer.as_ref().map_or((false, false), |p| (p.shift, p.ctrl)), &wake);
        match step {
            Ok(Step { note, drawn: Some(made) }) => {
                if let Err(why) = self.present(made.size) {
                    out.note = Some(why);
                    out.failed = true;
                } else {
                    let picture = self.picture.as_mut().expect("presented above");
                    picture.fit = made.fit;
                    picture.rect = made.rect;
                    let view = picture.texture.create_view(&Default::default());
                    let reader = match &mut self.art {
                        Art::Ready(reader) => reader,
                        _ => unreachable!("drawn by a reader"),
                    };
                    let drew = reader.paint(&self.device, &self.queue, &view, made.size, made.fit * made.scale);
                    if let Err(why) = drew {
                        out.note = Some(why);
                        out.failed = true;
                    }
                }
                if out.note.is_none() {
                    out.note = note;
                }
            }
            Ok(Step { note, drawn: None }) => out.note = note,
            Err(error) => {
                out.note = Some(error);
                out.failed = true;
            }
        }
        let reader = match &mut self.art {
            Art::Ready(reader) => reader,
            _ => return out,
        };
        if out.note.is_some() && reader.picture_lost() {
            self.picture = None;
        }
        out.presented = reader.presented();
        out.missing = reader.refused.as_ref().map(|(_, why)| why.clone());
        out.notes = if out.presented.is_some() && reader.refused.is_none() { reader.notes.clone() } else { Vec::new() };
        out.close = std::mem::take(&mut reader.closes);
        if let (Some(pointer), Some(picture)) = (pointer.as_ref(), self.picture.as_ref()) {
            let [x, y, w, h] = placed(picture);
            out.picture = Some([x, y, w, h]);
            let fit = picture.fit * scale;
            if let Some(at) = pointer.at.filter(|at| at[0] >= x && at[1] >= y && at[0] < x + w && at[1] < y + h) {
                let local = [(at[0] - x) / fit, (at[1] - y) / fit];
                out.hover = reader.hover(local);
                if pointer.presses.iter().any(|(down, place)| !*down && reader.closes_at([(place[0] - x) / fit, (place[1] - y) / fit])) {
                    out.close = true;
                }
                if pointer.wheel != 0.0 {
                    reader.wheel(local, pointer.wheel);
                }
            }
        } else if let Some(picture) = self.picture.as_ref() {
            out.picture = Some(placed(picture));
        }
        out.repaint = reader.repaint();
        out
    }

    fn present(&mut self, size: [u32; 2]) -> Result<(), String> {
        if self.picture.as_ref().is_some_and(|picture| picture.size == size) {
            return Ok(());
        }
        let limit = self.device.limits().max_texture_dimension_2d;
        if size[0] == 0 || size[1] == 0 || size[0] > limit || size[1] > limit {
            return Err("The battle window has no size.".into());
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("battle window"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OUTPUT_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let id = match self.picture.take() {
            Some(old) => {
                self.renderer.update_egui_texture_from_wgpu_texture(&self.device, &view, wgpu::FilterMode::Linear, old.id);
                old.texture.destroy();
                old.id
            }
            None => self.renderer.register_native_texture(&self.device, &view, wgpu::FilterMode::Linear),
        };
        self.picture = Some(Picture { texture, id, size, fit: 1.0, rect: [0.0; 2] });
        Ok(())
    }

    pub fn prepare(&mut self, encoder: &mut wgpu::CommandEncoder, target: [u32; 2], origin: [f32; 2], scale: f32) -> Vec<wgpu::CommandBuffer> {
        self.painting = None;
        let Some(picture) = &self.picture else { return Vec::new() };
        let shown = [picture.size[0] as f32, picture.size[1] as f32];
        let left = ((self.body[0] as f32 - shown[0]) / 2.0).max(0.0);
        let min = egui::pos2((origin[0] + left) / scale, origin[1] / scale);
        let rect = egui::Rect::from_min_size(min, egui::vec2(shown[0] / scale, shown[1] / scale));
        let mut mesh = egui::Mesh::with_texture(picture.id);
        mesh.add_rect_with_uv(rect, egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        let primitives = vec![egui::ClippedPrimitive { clip_rect: rect, primitive: egui::epaint::Primitive::Mesh(mesh) }];
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: target, pixels_per_point: scale };
        let made = self.renderer.update_buffers(&self.device, &self.queue, encoder, &primitives, &screen);
        self.painting = Some(Painting { primitives, screen });
        made
    }

    pub fn render(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, clip: [u32; 4]) {
        let Some(Painting { mut primitives, screen }) = self.painting.take() else { return };
        let ppp = screen.pixels_per_point;
        let cut = egui::Rect::from_min_max(egui::pos2(clip[0] as f32 / ppp, clip[1] as f32 / ppp), egui::pos2((clip[0] + clip[2]) as f32 / ppp, (clip[1] + clip[3]) as f32 / ppp));
        for primitive in &mut primitives {
            primitive.clip_rect = primitive.clip_rect.intersect(cut);
        }
        let pass = encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("battle window"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.renderer.render(&mut pass.forget_lifetime(), &primitives, &screen);
    }
}

impl Drop for View {
    fn drop(&mut self) {
        if let Some(picture) = self.picture.take() {
            self.renderer.free_texture(&picture.id);
            picture.texture.destroy();
        }
    }
}

struct Made {
    size: [u32; 2],
    fit: f32,
    scale: f32,
    rect: [f32; 2],
}

struct Step {
    note: Option<String>,
    drawn: Option<Made>,
}

fn picture_reply<T>(refused: Option<&(Hour, String)>, answer: impl FnOnce() -> Option<T>) -> (Option<&(Hour, String)>, Option<T>) {
    (refused, if refused.is_none() { answer() } else { None })
}

fn played_from(selection: Selection, battle: Battle, played_from: Hour, hour: Hour) -> Hour {
    played_from.min(hour).max(battle.opens(selection))
}

fn uncovered(live: &[[Hour; 2]], hour: Hour) -> bool {
    !live.is_empty() && !live.iter().any(|[first, last]| (*first..=*last).contains(&hour))
}

enum HourRead {
    Frame(Box<replay_frame::frame::DecodedFrame>, Option<Arc<viewer_engagements::engagement_history::History>>),
    Gap(String),
    Failed(String),
    NotReady,
}

enum HourSource<'a> {
    Replay(MutexGuard<'a, Cursor>),
    Reading(MutexGuard<'a, Reading>),
}

impl<'a> HourSource<'a> {
    fn lock(source: &'a Source, declared: &[TableId], branch: BranchId) -> Self {
        match source {
            Source::Replay(cursor) => {
                let mut cursor = cursor.lock().unwrap_or_else(PoisonError::into_inner);
                cursor.declare(declared);
                Self::Replay(cursor)
            }
            Source::Reading(reading, _) => {
                let mut reading = reading.lock().unwrap_or_else(PoisonError::into_inner);
                reading.declare(declared);
                reading.interest(branch);
                Self::Reading(reading)
            }
        }
    }

    fn read(&mut self, branch: BranchId, hour: Hour, seek: u64, country: &Country, first: Option<Hour>) -> HourRead {
        match self {
            Self::Replay(cursor) => match cursor.read(branch, hour, seek, country, first) {
                Ok((SeekResult::Frame(frame), engaged)) => HourRead::Frame(frame, engaged),
                Ok((SeekResult::Gap { reason, .. }, _)) => HourRead::Gap(reason),
                Err(error) => HourRead::Failed(error.to_string()),
            },
            Self::Reading(reading) => match reading.read(branch, hour, country, first, None) {
                Read::Frame(frame, engaged) => HourRead::Frame(frame, engaged),
                Read::Gap(reason) => HourRead::Gap(reason),
                Read::Refused(why) => HourRead::Failed(why),
                Read::NotReady => HourRead::NotReady,
            },
        }
    }
}

impl Reader {
    fn open(content: &Arc<Content>, replay: &Held, frames: Option<&Arc<Frames>>, battle: Battle, device: &wgpu::Device, queue: &wgpu::Queue, icons: Arc<IconTextures>) -> Result<Self, String> {
        let selection = battle.first;
        let document = Document::from_content(Arc::clone(content), replay.clone()).map_err(|error| format!("The battle window could not open the recording: {error}"))?;
        let mut pass = SpritePass::new(device, queue, &icons, &content.icons.lazy, OUTPUT_FORMAT).map_err(|error| format!("Could not prepare the battle window's renderer: {error}"))?;
        pass.set_layer(true);
        let mut window = Window::default();
        window.set_battle_title_source(crate::battle_title_source(&document));
        window.set_settled(true);
        window.set_strict(true);
        let raids = Arc::clone(&content.icons.raids);
        window.set_rule_relations(Arc::new(move |frame, rule, country| viewer_unit_reads::movement_reads::rule_relation(frame, raids.movement_reads(), rule, country)));
        let navy = Arc::clone(content);
        window.set_navy_sources_of(Arc::new(move |frame, ours, region| navy.naval_dominance_sources(frame, ours, region)));
        window.open(selection);
        content.combat.window_cache.at(EXTENT.map(|side| side as u32)).map_err(|error| format!("Could not lay out the battle window: {error}"))?;
        let tables = VISION_TABLES.to_vec();
        let source = match frames {
            Some(frames) => {
                document.playback.sample_rosters_through(frames);
                Source::Reading(Arc::new(Mutex::new(Reading::new(Arc::clone(frames), &tables, replay.campaign_id().to_vec()))), Arc::clone(frames))
            }
            None => match replay.replay() {
                Some(replay) => Source::Replay(Arc::new(Mutex::new(Cursor::new(Arc::clone(replay), &tables)))),
                None => return Err(NO_FRAMES.into()),
            },
        };
        Ok(Self {
            document,
            battle,
            selection,
            window,
            pass,
            arena: shader_pipeline::gpu::Arena::new(device),
            icons,
            reads: Reads::new("battle window reads"),
            source,
            tables,
            generation: 0,
            epoch: 0,
            start: 0,
            next: None,
            asked: None,
            family: None,
            seen: None,
            epoch_sequence: 0,
            at_sequence: 0,
            answered_sequence: 0,
            queue: VecDeque::new(),
            at: None,
            shown: None,
            refused: None,
            closed: None,
            drawn: None,
            drew: None,
            notes: Vec::new(),
            settling: Arc::default(),
            hovered: None,
            animated: None,
            closes: false,
        })
    }

    #[expect(clippy::too_many_arguments, reason = "one frame of the battle: its request, size, time, input and wake")]
    fn frame(&mut self, request: &Request, body: [u32; 2], scale: f32, time: f32, input: Option<pointer::Input>, modifiers: (bool, bool), wake: &Arc<dyn Fn() + Send + Sync>) -> Result<Step, String> {
        let country = Country::Slot { slot: request.lead_slot, tag: request.lead_tag.clone() };
        if request.lead_tag.is_empty() {
            return Err(AS_A_SIDE.into());
        }
        let perspective = Choice { country, fog: true };
        self.learn();
        self.restart(request);
        self.take();
        self.ask(request, &perspective, wake);
        self.advance(request.branch);
        let prepared = self.window.shown(self.at).map_err(|error| format!("Could not read the battle at this hour: {error}"))?;
        let version = self.document.icons.lazy.version();
        let extent = body;
        let animating = self.window.gui_active();
        let since = self.animated.map(|at| at.elapsed());
        let redraw = match prepared {
            Prepared::Read(_) => true,
            Prepared::Kept => self.drew != Some((extent, version)) || input.is_some() || (animating && since.is_none_or(|since| since >= ANIMATION_FRAME)) || self.window.loading_title(),
            Prepared::Loading | Prepared::Closed => false,
        };
        let mut drawn = None;
        if redraw {
            let settling = || pointer::Input { place: self.hovered.map(pointer::Place::new), buttons: Vec::new(), held: false };
            let input = input.or_else(|| animating.then(settling));
            let (missing, clicked, made) = self.draw(prepared, body, scale, time, input, modifiers)?;
            self.drew = (!clicked).then_some((extent, version));
            self.animated = self.window.gui_active().then(Instant::now);
            if !self.window.is_open() {
                self.closed = self.at.filter(|at| at.seek == self.epoch).map(|at| at.hour);
            }
            if let Some(made) = made {
                self.shown = self.at;
                self.answered_sequence = self.at_sequence;
                self.refused = None;
                self.notes = self.window.warnings(&self.document.icons.combat.warnings);
                self.notes.extend(self.document.icons.combat.gui.window_warnings());
                self.notes.extend(self.icons.warnings().iter().cloned());
                self.notes.extend(self.pass.native_refusals.iter().map(|(reason, count)| format!("{reason} ({count} times)")));
                drawn = Some(made);
            } else if self.window.loading_art() {
                self.refused = None;
            } else if let Some(at) = self.at {
                let why = match missing {
                    Some(why) => format!("The battle window drew nothing: {why}"),
                    None => format!("No battle window at this hour: {}", self.window.not_shown().unwrap_or_else(|| "the game shows none".into())),
                };
                self.refused = Some((at.hour, why));
                self.answered_sequence = self.at_sequence;
            }
        }
        if let Some(retired) = self.window.take_retired() {
            drop(retired);
        }
        self.settle_art(wake);
        let (refused, art) = picture_reply(self.refused.as_ref(), || self.window.loading_art().then_some(()));
        let note = if art.is_some() {
            Some(BUSY.to_owned())
        } else if refused.is_some() {
            Some(HOUR_MISSING.to_owned())
        } else if self.drawn.is_none() {
            Some(BUSY.to_owned())
        } else {
            None
        };
        Ok(Step { note, drawn })
    }

    fn picture_lost(&self) -> bool {
        self.drawn.is_none()
    }

    fn presented(&self) -> Option<(Hour, u64)> {
        match picture_reply(self.refused.as_ref(), || self.shown.filter(|_| !self.window.loading_art() && !self.window.loading_title())) {
            (Some((hour, _)), _) => Some((*hour, self.answered_sequence)),
            (None, Some(shown)) => Some((shown.hour, self.answered_sequence)),
            (None, None) => None,
        }
    }

    fn repaint(&self) -> Option<Duration> {
        if !self.queue.is_empty() || self.drew.is_none() && self.drawn.is_some() {
            Some(Duration::ZERO)
        } else if self.animated.is_some() || self.window.loading_title() || self.window.loading_art() {
            Some(ANIMATION_FRAME)
        } else {
            None
        }
    }

    fn learn(&mut self) {
        let missed = self.reads.take_missed();
        if missed.is_empty() {
            return;
        }
        self.tables.extend(missed);
        self.tables.sort_unstable_by_key(|table| table.index());
        self.tables.dedup();
        self.generation += 1;
        if let Some(asked) = self.asked.take() {
            self.next = Some(asked.hour);
        }
    }

    fn restart(&mut self, request: &Request) {
        let battle = self.battle;
        let selection = battle.at(request.hour);
        let seen = (request.jump, request.branch, selection);
        if self.seen == Some(seen) {
            return;
        }
        self.seen = Some(seen);
        if selection != self.selection {
            self.selection = selection;
            self.family = None;
            self.window.open(selection);
        }
        self.epoch += 1;
        self.epoch_sequence = request.sequence;
        self.queue.clear();
        self.asked = None;
        self.refused = None;
        self.at = None;
        self.closed = None;
        self.start = played_from(selection, battle, request.played_from, request.hour);
        self.next = Some(self.start);
    }

    fn take(&mut self) {
        let generation = self.generation;
        let Some((key, taken)) = self.reads.take(|key| key.generation == generation) else { return };
        let (hours, _spent) = taken.into_inner();
        let current = key.epoch == self.epoch && self.asked.as_ref() == Some(&key);
        if current {
            self.asked = None;
        }
        if self.family.as_ref() != Some(&key.read) {
            if current {
                self.next = Some(key.hour);
            }
            return;
        }
        if current {
            let reached = hours.last().map(|(hour, _)| *hour);
            for (hour, made) in hours {
                match made {
                    Ok(product) => {
                        self.window.offer(product);
                        self.queue.push_back((hour, None));
                    }
                    Err(why) => self.queue.push_back((hour, Some(why))),
                }
            }
            self.next = Some(reached.map_or(key.hour, |hour| hour + 1));
        } else if key.landing && self.queue.is_empty() && self.shown.is_none_or(|shown| key.epoch > shown.seek) {
            let Some((hour, made)) = hours.into_iter().next() else { return };
            match made {
                Ok(product) => {
                    self.window.offer(product);
                    self.at = Some(OnScreen { branch: key.branch, hour, seek: key.epoch });
                    self.at_sequence = 0;
                }
                Err(why) => {
                    self.at = None;
                    self.refused = Some((hour, why));
                    self.answered_sequence = 0;
                }
            }
        }
    }

    fn ask(&mut self, request: &Request, perspective: &Choice, wake: &Arc<dyn Fn() + Send + Sync>) {
        if !self.window.is_open() {
            if self.closed == Some(request.hour) && self.next.is_none_or(|next| next > request.hour) {
                return;
            }
            self.window.open(self.selection);
        }
        let rosters = self.document.playback.roster_sampler();
        let nato = self.document.game_options.nato_counters;
        let Some(asking) = self.window.asking(&self.document.combat, &rosters, perspective, nato) else { return };
        let read = asking.key();
        if self.family.as_ref() != Some(&read) {
            self.family = Some(read.clone());
            self.queue.clear();
            self.asked = None;
            let resume = self.shown.filter(|shown| shown.seek == self.epoch).map_or(self.start, |shown| shown.hour + 1);
            self.next = Some(self.closed.map_or(resume, |closed| closed + 1).max(self.start));
        }
        if self.asked.is_some() {
            return;
        }
        let Some(hour) = self.next.filter(|next| *next <= request.hour) else { return };
        let through = request.hour.min(hour + STEPS_BEFORE_SEEK - 1);
        let branch = request.branch;
        let key = Key { generation: self.generation, epoch: self.epoch, branch, hour, through, landing: hour == self.start, read };
        self.next = Some(through + 1);
        self.asked = Some(key.clone());
        let source = self.source.clone();
        let declared = self.tables.clone();
        let result = matches!(self.selection, Selection::NavalResult(_));
        let live = if result { Vec::new() } else { request.live.clone() };
        let first = if result { None } else { live.iter().map(|[first, _]| *first).min().or_else(|| self.source.first_hour(self.document.playback.replay(), branch)) };
        let country = perspective.country.clone();
        let executable = self.document.content.tables;
        let seek = key.epoch;
        let wake = Arc::clone(wake);
        self.reads.ask(
            key,
            move || {
                engine_executable::executable_tables::scope(executable, || {
                    let mut stepping = Instant::now();
                    let mut hours = HourSource::lock(&source, &declared, branch);
                    let mut made = Vec::new();
                    let mut spent = [0.0; 2];
                    for hour in hour..=through {
                        if uncovered(&live, hour) {
                            made.push((hour, Err(NOT_COVERED.to_owned())));
                            continue;
                        }
                        let (frame, engaged) = match hours.read(branch, hour, seek, &country, first) {
                            HourRead::Frame(frame, engaged) => (frame, engaged),
                            HourRead::Gap(reason) => {
                                made.push((hour, Err(format!("This hour of the battle is not recorded: {reason}"))));
                                break;
                            }
                            HourRead::Failed(error) => {
                                made.push((hour, Err(format!("Could not read the battle's hour: {error}"))));
                                break;
                            }
                            HourRead::NotReady => break,
                        };
                        spent[0] = stepping.elapsed().as_secs_f64() * 1e3;
                        let reading = Instant::now();
                        let mut frame = *frame;
                        for table in TableId::ALL.into_iter().filter(|table| !declared.contains(table)) {
                            frame.tables[table.index()] = replay_frame::frame::not_declared(table);
                        }
                        made.push((hour, Ok(asking.read(branch, hour, seek, Arc::new(frame), engaged))));
                        spent[1] = reading.elapsed().as_secs_f64() * 1e3;
                        stepping = Instant::now();
                    }
                    (made, spent)
                })
            },
            move || wake(),
        );
    }

    fn advance(&mut self, branch: BranchId) {
        let answered = match self.at {
            None => true,
            Some(at) => self.shown == Some(at) || self.refused.as_ref().is_some_and(|(hour, _)| *hour == at.hour),
        };
        if !answered {
            return;
        }
        let Some((hour, refusal)) = self.queue.pop_front() else { return };
        match refusal {
            None => {
                self.at = Some(OnScreen { branch, hour, seek: self.epoch });
                self.at_sequence = self.epoch_sequence;
            }
            Some(why) => {
                self.at = None;
                self.refused = Some((hour, why));
                self.answered_sequence = self.epoch_sequence;
            }
        }
    }

    fn draw(&mut self, prepared: Prepared, body: [u32; 2], scale: f32, time: f32, input: Option<pointer::Input>, (shift, ctrl): (bool, bool)) -> Result<(Option<String>, bool, Option<Made>), String> {
        let content = Arc::clone(&self.document.combat);
        let mut drawn = self.window.draw(&content, prepared, EXTENT, true, time, true, input).map_err(|error| format!("Could not draw the battle window: {error}"))?;
        let mut clicked = false;
        if let Some(pressed) = drawn.as_ref().filter(|drawn| !drawn.clicks.is_empty()) {
            self.window.set_modifiers(shift, ctrl);
            for (path, hit, _) in pressed.clicks.iter().filter(|(_, hit, _)| ![pressed.close, pressed.dismiss].contains(&Some(*hit))) {
                self.window.click(pressed, path, *hit);
            }
            clicked = true;
        }
        let origin = drawn.as_ref().and_then(|drawn| crate::game_windows::batch_bounds(&drawn.batch)).map(|[x, y, _, _]| [x as f32, y as f32]);
        if clicked || origin.is_some_and(|origin| origin != [0.0, 0.0]) {
            if let Some(origin) = origin {
                self.window.shift([-origin[0], -origin[1]]);
            }
            drawn = self.window.draw(&content, Prepared::Kept, EXTENT, true, time, true, None).map_err(|error| format!("Could not draw the battle window: {error}"))?;
        }
        let missing = drawn.as_ref().and_then(Drawn::missing);
        let Some(drawn) = drawn.filter(|_| missing.is_none()) else {
            self.drawn = None;
            return Ok((missing, clicked, None));
        };
        let reach = crate::game_windows::batch_bounds(&drawn.batch).map(|[x, y, w, h]| [(x.max(0) + w) as f32, (y.max(0) + h) as f32]);
        let [width, height] = reach.map_or([drawn.rect[2], drawn.rect[3]], |[w, h]| [w.max(drawn.rect[0] + drawn.rect[2]), h.max(drawn.rect[1] + drawn.rect[3])]);
        if width <= 0.0 || height <= 0.0 {
            return Err("The battle window has no size.".into());
        }
        let fit = (body[0] as f32 / scale / width).min(body[1] as f32 / scale / height).min(1.0);
        let size = [width, height].map(|side| ((side * fit * scale).ceil() as u32).max(1));
        self.drawn = Some(drawn);
        Ok((None, clicked, Some(Made { size, fit, scale, rect: [width, height] })))
    }

    fn paint(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, view: &wgpu::TextureView, size: [u32; 2], ui_scale: f32) -> Result<(), String> {
        let Some(drawn) = &self.drawn else { return Ok(()) };
        self.pass.sync(device, queue);
        self.pass.upload(device, queue, &self.arena, &drawn.batch, size, ui_scale);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("battle window") });
        self.pass.draw_layer(&mut encoder, view, size).map_err(|error| format!("Could not draw the battle window: {error}"))?;
        let mut submissions = self.pass.bake_buffers();
        submissions.push(encoder.finish());
        queue.submit(submissions);
        Ok(())
    }

    fn settle_art(&self, wake: &Arc<dyn Fn() + Send + Sync>) {
        let lazy = &self.document.icons.lazy;
        if !lazy.has_pending() || self.settling.swap(true, Ordering::AcqRel) {
            return;
        }
        let (lazy, settling, wake) = (Arc::clone(lazy), Arc::clone(&self.settling), Arc::clone(wake));
        let started = std::thread::Builder::new().name("battle art settle".into()).spawn(move || {
            while lazy.settle() {}
            settling.store(false, Ordering::Release);
            wake();
        });
        if started.is_err() {
            self.settling.store(false, Ordering::Release);
        }
    }

    fn pointer(&mut self, given: &Pointer, origin: [f32; 2], fit: f32) -> Option<pointer::Input> {
        let local = |at: [f32; 2]| [(at[0] - origin[0]) / fit, (at[1] - origin[1]) / fit];
        let buttons: Vec<pointer::Button> = given.presses.iter().enumerate().map(|(order, (down, at))| pointer::Button { down: *down, place: Some(pointer::Place::new(local(*at))), order }).collect();
        let place = given.at.map(local);
        let moved = place != self.hovered;
        self.hovered = place;
        (!buttons.is_empty() || moved).then(|| pointer::Input { place: place.map(pointer::Place::new), buttons, held: given.held })
    }

    fn hover(&self, at: [f32; 2]) -> Option<Hover> {
        let drawn = self.drawn.as_ref()?;
        let inside = |hit: [f32; 4]| at[0] >= hit[0] && at[1] >= hit[1] && at[0] < hit[0] + hit[2] && at[1] < hit[1] + hit[3];
        let text = |value: Option<&str>| value.map(crate::game_windows::strip_markup).filter(|text| !text.trim().is_empty());
        drawn.hovers().filter(|(hit, _, _)| inside(*hit)).last().map(|(_, label, detail)| Hover { label: text(label), detail: text(detail) }).filter(|hover| hover.label.is_some() || hover.detail.is_some())
    }

    fn closes_at(&self, at: [f32; 2]) -> bool {
        self.drawn.as_ref().is_some_and(|drawn| drawn.closes(at))
    }

    fn wheel(&mut self, at: [f32; 2], wheel: f32) {
        let Some(list) = self.drawn.as_ref().and_then(|drawn| drawn.list_at(at)) else { return };
        self.window.scroll(list, if wheel < 0.0 { 1 } else { -1 }, true);
        self.drew = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_naval_battle_hands_its_window_to_the_result_at_the_result_hour_and_not_before() {
        let battle = Battle::naval(Some(7), Some((40, 120))).unwrap();
        assert_eq!(battle.at(119), Selection::Naval(7), "the last live hour before the result still shows the engagement");
        assert_eq!(battle.at(120), Selection::NavalResult(40));
        assert_eq!(Battle::naval(None, Some((40, 120))).unwrap().at(100), Selection::NavalResult(40));
        assert_eq!(Battle::naval(None, None), None);
        assert_eq!(Battle::land(3).at(i32::MAX), Selection::Land(3));
    }

    #[test]
    fn reading_starts_where_the_clock_played_from_and_never_before_the_result_opens() {
        let naval = Battle::naval(Some(7), Some((40, 120))).unwrap();
        assert_eq!(played_from(Selection::Naval(7), naval, 100, 110), 100);
        assert_eq!(played_from(Selection::Naval(7), naval, 115, 110), 110, "a played-from after the asked hour reads from the asked hour");
        assert_eq!(played_from(Selection::NavalResult(40), naval, 100, 130), 120);
    }

    #[test]
    fn an_hour_outside_the_battles_live_spans_is_named_and_not_read() {
        let live = [[10, 20], [30, 40]];
        assert!(!uncovered(&live, 10) && !uncovered(&live, 40));
        assert!(uncovered(&live, 25), "a gap between live spans is never read as the battle");
        assert!(!uncovered(&[], 25), "a result has no live spans and reads every hour");
    }

    #[test]
    fn a_seek_refusal_answers_while_previous_art_or_a_title_is_pending() {
        let refusal = (105, "This hour was not recorded".to_owned());
        assert_eq!(picture_reply(None, || Some(())), (None, Some(())));
        let (refused, art) = picture_reply::<()>(Some(&refusal), || panic!("a refusal never waits for art"));
        assert_eq!(refused.map(|(_, why)| why.as_str()), Some("This hour was not recorded"));
        assert!(art.is_none());
    }

    #[test]
    fn a_picture_owns_four_bytes_a_pixel() {
        assert_eq!(picture_bytes([1000, 800]), 3_200_000);
        assert_eq!(picture_bytes([0, 800]), 0);
    }
}
