use std::io;
use std::path::Path;
use std::sync::Arc;

use dashboard_engine::{Clock, Delivery, Found, FrameStats, Page, Placement, Pool, Progress, Read, ReadMeters, Request, SourceId, Store, Work};
use dataset::{Instance, Manifest};
use scene_marks::{Patch, Rect};
use scene_render::{Layer, Placement as Slot};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use timeline::{Cache, Span};
use views::{OptionValue, View};
use widget_core::Ctx;
use widget_core::model::RowKey;

use crate::{Gpu, Look, Offscreen, Shot};

pub const SPEEDS: [f64; 7] = [1.0, 6.0, 24.0, 60.0, 240.0, 720.0, 1_440.0];

pub struct Demo {
    pub page: Page,
    pub store: Store,
    pub span: Span,
    pub tokens: Tokens,
    pub styles: FamilyStyles,
    pub revision: u64,
    pub slots: Vec<Slot>,
    pub size: (u32, u32),
    pub country: Option<String>,
}

fn view(kind: &str, name: &str) -> io::Result<&'static View> {
    catalogue::view(kind, name).ok_or_else(|| io::Error::other(format!("no view {kind}/{name} is declared")))
}

fn options(view: &'static View, given: Vec<(&str, OptionValue)>) -> io::Result<views::Options> {
    view.options(given.into_iter().map(|(k, v)| (k.to_owned(), v))).map_err(|e| io::Error::other(e.to_string()))
}

fn leader(store: &mut Store, at: i32) -> Option<String> {
    let factories = dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults());
    let request = dashboard_engine::Request { source: 0, hour: at, generation: 0, serial: 0, window: None };
    let dashboard_engine::Found::Reading { content: dashboard_engine::Content::Table(state), .. } = store.read(&factories, &request).found else { return None };
    let column = state.table.column("all.available")?;
    state.table.rows().iter().enumerate().filter_map(|(i, row)| Some((state.table.cell(i, column).value()?.measured()?, row.key.clone()))).max_by(|a, b| a.0.cmp(&b.0)).map(|(_, key): (_, RowKey)| key.as_str().to_owned())
}

impl Demo {
    pub fn open(recording: &Path, cache: &Path, size: (u32, u32), scale: f32, mode: Mode, country: Option<String>) -> io::Result<Self> {
        let identity = dataset::recording_identity(recording)?;
        let cache = Cache::new(cache, u64::MAX)?;
        let manifest: Manifest = dataset::read_manifests(&cache, &identity)?.into_iter().next().ok_or_else(|| io::Error::other("nothing is baked for this recording yet: run battleplan-bake on it"))?;
        let span = manifest.span;
        let mut store = Store::new(cache, manifest.recording, span, catalogue::dataset);
        let country = country.or_else(|| leader(&mut store, i32::try_from(i64::from(span.first()) + (dataset::hours(span) - 1) / 3).unwrap_or(span.first())));
        let tag = country.clone().map(Arc::from);
        let grid = [
            (view("army-size", "race")?, vec![]),
            (view("army-size", "mix")?, vec![]),
            (view("factories", "race")?, vec![]),
            (view("factories", "mix")?, vec![]),
            (view("factories", "race")?, vec![("split", OptionValue::Toggle(true)), ("mode", OptionValue::Choice(Arc::from("built")))]),
            (view("factories", "country")?, vec![("country", OptionValue::Country(tag))]),
        ];
        let (cols, rows) = (3usize, 2usize);
        let gap = (12.0 * scale).round();
        let (pw, ph) = (size.0 as f32, size.1 as f32);
        let cw = ((pw - gap * (cols as f32 + 1.0)) / cols as f32).floor();
        let rh = ((ph - gap * (rows as f32 + 1.0)) / rows as f32).floor();
        let mut placements = Vec::new();
        let mut slots = Vec::new();
        for (i, (view, given)) in grid.into_iter().enumerate() {
            let (c, r) = ((i % cols) as f32, (i / cols) as f32);
            let x = (gap + c * (cw + gap)).round();
            let y = (gap + r * (rh + gap)).round();
            let rect = Rect::new(x, y, x + cw, y + rh);
            placements.push(Placement { key: i as u64, view, options: options(view, given)?, rect });
            slots.push(Slot { rect, layer: Layer::Page });
        }
        let page = Page::new(placements, span).map_err(|e| io::Error::other(e.to_string()))?;
        let scale = Scale::new(scale).map_err(|_| io::Error::other("the scale must be positive"))?;
        let revision = crate::ctx_revision(mode, scale.factor());
        Ok(Self { page, store, span, tokens: Tokens::resolve(Theme::built_in(mode), scale), styles: FamilyStyles::at(scale), revision, slots, size, country })
    }

    pub fn look(&self) -> Look {
        crate::family_page::look(&self.tokens)
    }

    pub fn step(&mut self, clock: &Clock, dt: f32, text: &TextSystem, out: impl FnMut(usize, Patch)) -> (usize, usize, FrameStats) {
        let (asked, delivered) = self.read(clock);
        (asked, delivered, self.update(clock, dt, text, out))
    }

    pub fn read(&mut self, clock: &Clock) -> (usize, usize) {
        self.page.read(&mut self.store, clock)
    }

    pub fn update(&mut self, clock: &Clock, dt: f32, text: &TextSystem, mut out: impl FnMut(usize, Patch)) -> FrameStats {
        let cx = Ctx::new(&self.tokens, &self.styles, text, self.revision);
        let interval = if clock.playing && clock.speed > 0.0 { (1.0 / clock.speed) as f32 } else { f32::INFINITY };
        let fades = if dt > 0.0 { crate::family_page::fades(&self.tokens, interval) } else { scene_marks::Fades::NONE };
        self.page.update(&cx, clock, dt, fades, &mut out)
    }

    pub fn timed_step(&mut self, clock: &Clock, dt: f32, text: &TextSystem, out: impl FnMut(usize, Patch)) -> (u64, usize, FrameStats) {
        let cpu = platform::meter::thread_cpu_ns();
        let (asked, _, stats) = self.step(clock, dt, text, out);
        (platform::meter::thread_cpu_ns().saturating_sub(cpu), asked, stats)
    }

    pub fn refresh_progress(&mut self) {
        self.page.progress(&mut self.store);
    }

    pub fn offscreen(&self, gpu: &Gpu, text: std::sync::Arc<TextSystem>) -> (Offscreen, Vec<scene_render::WidgetId>) {
        let mut off = Offscreen::new(gpu, self.size, scene_render::RendererOptions::default(), text);
        let look = self.look();
        off.renderer.set_backdrop(look.backdrop);
        off.renderer.set_tier(look.tier);
        off.renderer.set_text_gamma(look.text_gamma.0, look.text_gamma.1);
        for (id, ramp) in [(crate::page::SEQUENTIAL, self.tokens.ramp(scene_style::RampKind::Sequential)), (crate::page::DIVERGING, self.tokens.ramp(scene_style::RampKind::Diverging))] {
            off.renderer.set_ramp(id, ramp);
        }
        let ids = self.slots.iter().map(|slot| off.renderer.add_widget(*slot).expect("a widget handle")).collect();
        (off, ids)
    }

    pub fn shot(&mut self, off: &mut Offscreen, ids: &[scene_render::WidgetId], gpu: &Gpu, text: &TextSystem, hour: i32, generation: u64) -> Shot {
        self.refresh_progress();
        let clock = Clock { position: f64::from(hour), speed: 0.0, frame_rate: 60.0, playing: false, generation };
        let mut patches = Vec::with_capacity(ids.len());
        self.step(&clock, 0.0, text, |i, p| patches.push((i, p)));
        for (i, patch) in patches {
            off.renderer.apply(ids[i], &patch).expect("a widget patch applies");
        }
        off.shot(gpu)
    }

    pub fn read_cost(&mut self, steps: u32) -> Vec<ReadCost> {
        let mut out = Vec::new();
        let mut seed = 0x9e37_79b9_u64;
        let mut next = move |span: i64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            i32::try_from(seed % u64::try_from(span.max(1)).unwrap_or(1)).unwrap_or(0)
        };
        let (first, last) = (self.span.first(), self.span.last());
        for descriptor in catalogue::datasets().map(dataset::Registration::descriptor) {
            let instance = descriptor.instance(descriptor.defaults());
            let timed = |store: &mut Store, hours: &[i32]| {
                let start = platform::meter::precise_thread_ns();
                let before = store.read_meters();
                let mut changed = 0u32;
                let mut held: Option<Arc<dataset::State>> = None;
                for (i, &hour) in hours.iter().enumerate() {
                    let request = dashboard_engine::Request { source: 0, hour, generation: i as u64, serial: 0, window: None };
                    if let dashboard_engine::Found::Reading { content: dashboard_engine::Content::Table(state), .. } = store.read(&instance, &request).found {
                        changed += u32::from(held.as_ref().is_none_or(|h| !Arc::ptr_eq(h, &state)));
                        held = Some(state);
                    }
                }
                let meters = store.read_meters().delta(before);
                (platform::meter::precise_thread_ns().saturating_sub(start) as f64 / 1e3 / hours.len().max(1) as f64, changed, meters)
            };
            let start = first + next((dataset::hours(self.span) - 1) / 2);
            let hourly: Vec<i32> = (0..steps as i32).map(|i| (start + i).min(last)).collect();
            let daily: Vec<i32> = (0..steps as i32).map(|i| dashboard_engine::on_grid((start + 24 * i).min(last), 24)).filter(|h| *h >= first).collect();
            let seeks: Vec<i32> = (0..steps / 4).map(|_| first + next(dataset::hours(self.span) - 1)).collect();
            let (hour_us, hour_changes, hour_meters) = timed(&mut self.store, &hourly);
            let (day_us, day_changes, day_meters) = timed(&mut self.store, &daily);
            let (seek_us, _, seek_meters) = timed(&mut self.store, &seeks);
            out.push(ReadCost {
                dataset: instance.to_string(),
                hour_us,
                hour_changes,
                hour_payload_bytes: hour_meters.payload_bytes(),
                hour_decoded: hour_meters.decoded_entries(),
                day_us,
                day_changes,
                day_payload_bytes: day_meters.payload_bytes(),
                day_decoded: day_meters.decoded_entries(),
                seek_us,
                seek_payload_bytes: seek_meters.payload_bytes(),
                seek_decoded: seek_meters.decoded_entries(),
                steps,
            });
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct ReadCost {
    pub dataset: String,
    pub hour_us: f64,
    pub hour_changes: u32,
    pub hour_payload_bytes: u64,
    pub hour_decoded: u64,
    pub day_us: f64,
    pub day_changes: u32,
    pub day_payload_bytes: u64,
    pub day_decoded: u64,
    pub seek_us: f64,
    pub seek_payload_bytes: u64,
    pub seek_decoded: u64,
    pub steps: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadEvent {
    pub source: SourceId,
    pub instance: String,
    pub serial: u64,
    pub hour: i32,
    pub found: String,
    pub meters: ReadMeters,
}

pub fn found_label(found: &Found) -> String {
    match found {
        Found::Reading { quality, .. } => format!("{quality:?}").to_lowercase(),
        Found::Nothing => "nothing".to_owned(),
        Found::Outside => "outside".to_owned(),
        Found::Gap(_) => "gap".to_owned(),
        Found::Failed(_) => "failed".to_owned(),
        Found::Damaged { .. } => "damaged".to_owned(),
    }
}

pub struct CountedStore<'a> {
    pub store: &'a mut Store,
    pub events: Vec<ReadEvent>,
}

impl<'a> CountedStore<'a> {
    pub fn new(store: &'a mut Store) -> Self {
        Self { store, events: Vec::new() }
    }
}

impl Read for CountedStore<'_> {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery {
        let before = self.store.read_meters();
        let delivery = self.store.read(instance, request);
        let meters = self.store.read_meters().delta(before);
        self.events.push(ReadEvent {
            source: request.source,
            instance: instance.to_string(),
            serial: request.serial,
            hour: request.hour,
            found: found_label(&delivery.found),
            meters,
        });
        delivery
    }

    fn progress(&mut self, instance: &Instance) -> Progress {
        self.store.progress(instance)
    }
}

#[derive(Clone, Debug)]
pub struct PlacementStep {
    pub key: u64,
    pub view: String,
    pub family: views::Family,
    pub source: SourceId,
    pub shown: i32,
    pub body: widget_core::Body,
    pub patch_bytes: usize,
    pub work: Work,
    pub read_payload_bytes: u64,
    pub read_decoded_entries: u64,
}

#[derive(Clone, Debug)]
pub struct CountedFrame {
    pub requests: usize,
    pub delivered: usize,
    pub stats: FrameStats,
    pub read_meters: ReadMeters,
    pub reads: Vec<ReadEvent>,
    pub placements: Vec<PlacementStep>,
    pub read_ns: u64,
    pub update_ns: u64,
    pub update_cpu_ns: u64,
}

pub fn step_counted(
    page: &mut Page,
    store: &mut Store,
    cx: &Ctx<'_>,
    clock: &Clock,
    dt: f32,
    fades: scene_marks::Fades,
    views: &[String],
    prev_work: &mut [Work],
) -> CountedFrame {
    step_counted_on(page, store, cx, None, clock, dt, fades, views, prev_work)
}

#[expect(clippy::too_many_arguments, reason = "the counted step takes what Page::update takes, plus the counters it fills")]
pub fn step_counted_on(
    page: &mut Page,
    store: &mut Store,
    cx: &Ctx<'_>,
    pool: Option<Pool<'_>>,
    clock: &Clock,
    dt: f32,
    fades: scene_marks::Fades,
    views: &[String],
    prev_work: &mut [Work],
) -> CountedFrame {
    let meters_before = store.read_meters();
    let mut counted = CountedStore::new(store);
    let read_start = std::time::Instant::now();
    let (requests, delivered) = page.read(&mut counted, clock);
    let read_ns = elapsed_ns(read_start);
    let reads = counted.events;
    let read_meters = store.read_meters().delta(meters_before);
    let mut patch_bytes = vec![0usize; page.len()];
    let cpu_start = platform::meter::thread_cpu_ns();
    let update_start = std::time::Instant::now();
    let stats = match pool {
        Some(pool) => page.update_on(cx, pool, clock, dt, fades, |_| true, |i, patch| patch_bytes[i] += patch.bytes()),
        None => page.update(cx, clock, dt, fades, |i, patch| patch_bytes[i] += patch.bytes()),
    };
    let update_ns = elapsed_ns(update_start);
    let update_cpu_ns = platform::meter::thread_cpu_ns().saturating_sub(cpu_start);
    let mut placements = Vec::with_capacity(page.len());
    for (i, &bytes) in patch_bytes.iter().enumerate() {
        let hosted = page.hosted(i);
        let source = hosted.source();
        let decision = page.engine().decide(source, clock.playing);
        let work_now = hosted.work();
        let before = std::mem::replace(&mut prev_work[i], work_now);
        let work = work_now.delta(before);
        let (read_payload_bytes, read_decoded_entries) = reads
            .iter()
            .filter(|r| r.source == source || hosted.sides().contains(&r.source))
            .fold((0u64, 0u64), |(b, e), r| (b + r.meters.payload_bytes(), e + r.meters.decoded_entries()));
        placements.push(PlacementStep {
            key: hosted.placement().key,
            view: views[i].clone(),
            family: hosted.placement().view.family,
            source,
            shown: decision.hour,
            body: hosted.body().clone(),
            patch_bytes: bytes,
            work,
            read_payload_bytes,
            read_decoded_entries,
        });
    }
    CountedFrame { requests, delivered, stats, read_meters, reads, placements, read_ns, update_ns, update_cpu_ns }
}

fn elapsed_ns(start: std::time::Instant) -> u64 {
    u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::Demo;
    use dashboard_engine::Clock;
    use scene_style::Mode;
    use scene_text::TextSystem;

    const CALIBRATION_NS: u64 = 250_000_000;

    #[test]
    fn an_interactive_frame_never_calibrates_the_bench_clock() {
        let dir = std::env::temp_dir().join(format!("demo-frame-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let recording = dir.join("campaign.battleplan");
        let identity = replay_columnar::envelope::Identity { schema: [1; 32], campaign: b"campaign".to_vec(), content: b"content".to_vec(), capture_mode: 2 };
        let mut writer = replay_columnar::container::ContainerWriter::create(std::io::Cursor::new(Vec::new()), identity, 3, None).unwrap();
        writer.commit(None, true, |_| Ok(())).unwrap();
        std::fs::write(&recording, writer.file_mut().get_ref()).unwrap();
        let cache = timeline::Cache::new(dir.join("cache"), u64::MAX).unwrap();
        let identity = dataset::recording_identity(&recording).unwrap();
        let span = timeline::Span::new(0, 4_319).unwrap();
        dataset::write_manifest(&cache, &dataset::Manifest { recording: dataset::Recording { identity, branch: 1, segments: vec![(1, 0, 4_319)], content: None }, span }).unwrap();
        let mut demo = Demo::open(&recording, &dir.join("cache"), (800, 600), 1.0, Mode::Dark, None).unwrap();
        let text = TextSystem::new();
        let clock = Clock { position: 100.0, speed: 24.0, frame_rate: 60.0, playing: true, generation: 1 };
        let (cpu, _, _) = demo.timed_step(&clock, 1.0 / 60.0, &text, |_, _| {});
        assert!(cpu < CALIBRATION_NS, "the first window frame spent {cpu} ns, as long as the bench clock's old calibration");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
