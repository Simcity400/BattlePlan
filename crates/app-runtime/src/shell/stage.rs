use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use app_base::ui_types::{Stage, StagePlace};
use app_state::app::Location;
use app_state::simulator::{Held, Tab};
use content_reader_layers::ResolveOptions;
use content_reader_layers::content::ResolvedContent;
use dashboard_base::world::country_flags::FlagPlace;
use game_base::fixed5::{fixed5_percent, fixed5_to_string};
use naval_hovers::{Phrases, Told};
use naval_setup::SCALE;
use naval_setup::catalogue::{Catalogue, Role};
use naval_setup::report::{ClassReport, Report, SideHour, Standing, Token};
use naval_setup::setup::Setup;
use naval_setup::wording;
use viewer_window_host::naval_battle::{Admiral, Column, Figures, Flag, Picture, Planes, Ships, Shown, Side};
use viewer_window_host::{Art, Composition, Explicit, GameWindowError, HoverState, Panel, Service, Tip, TipPanel, TooltipPosition};

use super::simulator::Folders;
use crate::details::game::{self, Pass, TipPass};
use crate::headless::draw::PixelClip;

const UNNAMED: &str = "Naval Battle";
const PORTRAIT: scene_marks::ArtSize = [156, 210];
const FLAG: scene_marks::ArtSize = [41, 26];
const SMALL_FLAG: scene_marks::ArtSize = [10, 7];
const FLAG_GLOW: i8 = 26;
const UNKNOWN: &str = "Unknown Ships";
const SKY: &str = "header_container/terrain_background";
const GLOW: Duration = Duration::from_secs(1);

pub type Pictures = BTreeMap<(String, scene_marks::ArtSize, i8), Option<Picture>>;

#[derive(Clone, PartialEq)]
struct Scene {
    title: String,
    report: Held<Report>,
    hour: usize,
    art: u64,
}

struct Asked {
    scene: Scene,
    cancel: Arc<AtomicBool>,
}

pub struct Theatre {
    service: Option<Arc<Service>>,
    asked: Option<Asked>,
    shown: Option<Scene>,
    panel: Option<Panel>,
    failed: Option<String>,
    pointed: Pointed,
    pub view: Stage,
}

impl Default for Theatre {
    fn default() -> Self {
        Self { service: None, asked: None, shown: None, panel: None, failed: None, pointed: Pointed::default(), view: Stage::Setting }
    }
}

#[derive(Default)]
struct Pointed {
    hover: HoverState,
    timing: [f32; 3],
    tip: Option<(String, TooltipPosition, Result<Arc<Tip>, String>)>,
    panel: Option<TipPanel>,
    lit: Option<(String, bool, Instant)>,
}

pub type Passes<'a> = (Option<(Pass<'a>, PixelClip)>, Option<(TipPass<'a>, PixelClip)>);

pub struct Reply {
    scene: Scene,
    result: Result<Composition, GameWindowError>,
}

pub fn art(lab: &naval_lab::Lab, folders: &Folders, revision: &str) -> Art {
    let layers = lab.layers().clone();
    let decode = content_reader_settings::settings::read_keys(&folders.user).map(|keys| keys.texture_decode()).unwrap_or_default();
    Art {
        source_id: "naval simulator".into(),
        revision: revision.to_owned(),
        content: Arc::new(ResolvedContent { layers: layers.clone(), stats: Default::default(), changed: Vec::new(), notes: Vec::new() }),
        layers,
        resolve: ResolveOptions { game_dir: folders.game.clone(), user_dir: folders.user.clone(), cache_dir: folders.cache.clone() },
        visual_revision: String::new(),
        language: lab.language().to_owned(),
        decode,
        warnings: Vec::new(),
    }
}

fn fixed(value: f64) -> i64 {
    (value * SCALE as f64).round() as i64
}

fn percent(value: f64) -> i32 {
    (value * wording::PERCENT.high).round() as i32
}

fn column(role: Role, token: &Token) -> Column {
    match (token.standing, role) {
        (Standing::Sunk, _) => Column::Sunk,
        (Standing::Arriving | Standing::Escaped, _) => Column::Reserve,
        (_, Role::Screen) => Column::Screen,
        (_, Role::Capital) => Column::Battle,
        (_, Role::Carrier | Role::Support | Role::Convoy) => Column::Carrier,
        (_, Role::Submarine) if token.hidden => Column::Hidden,
        (_, Role::Submarine) => Column::Visible,
    }
}

#[derive(PartialEq)]
struct Kin<'a> {
    column: Column,
    unknown: bool,
    convoy: bool,
    rank: [i32; 2],
    sprite: &'a str,
    nation: usize,
    standing: Standing,
    damaged: bool,
}

struct Set<'a> {
    setup: &'a Setup,
    report: &'a Report,
    pictures: &'a Pictures,
    catalogue: &'a Catalogue,
    phrases: &'a Phrases,
}

impl Set<'_> {
    fn picture(&self, handle: Option<&String>, size: scene_marks::ArtSize, light: i8) -> Option<Picture> {
        handle.and_then(|handle| self.pictures.get(&(handle.clone(), size, light))?.clone())
    }

    fn flag_handle(&self, side: usize, nation: usize) -> Option<&String> {
        self.setup.sides[side].nations.get(nation).and_then(|nation| flag_of(self.catalogue, &nation.tag))
    }

    fn small_flag(&self, side: usize, nation: usize) -> Option<Picture> {
        self.picture(self.flag_handle(side, nation), SMALL_FLAG, 0)
    }

    fn flag(&self, side: usize) -> Option<Flag> {
        let lit = |light| self.picture(self.flag_handle(side, 0), FLAG, light);
        Some(Flag { plain: lit(0)?, over: lit(FLAG_GLOW)?, down: lit(-FLAG_GLOW)? })
    }

    fn ships(&self, side: usize, hour: &SideHour, told: &Told<'_>) -> Vec<Ships> {
        let held = &self.report.sides[side];
        let mut groups: Vec<(Kin<'_>, Vec<(Option<&ClassReport>, &Token)>)> = Vec::new();
        for token in &hour.tokens {
            let class = token.class.and_then(|at| held.classes.get(at));
            let role = class.map_or(Role::Convoy, |class| class.role);
            let standing = if token.standing == Standing::Waiting { Standing::Engaged } else { token.standing };
            let kin = Kin {
                column: column(role, token),
                unknown: side == 1 && class.is_some() && standing == Standing::Arriving,
                convoy: class.is_none(),
                rank: class.map_or([0; 2], |class| class.rank),
                sprite: class.map_or(held.convoy.as_str(), |class| class.sprite.as_str()),
                nation: token.ships.first().and_then(|&at| held.roll.ships.get(at)).map_or(0, |vessel| vessel.nation),
                standing,
                damaged: token.damaged,
            };
            match groups.iter_mut().find(|(held, _)| *held == kin || (kin.unknown && held.unknown)) {
                Some((_, members)) => members.push((class, token)),
                None => groups.push((kin, vec![(class, token)])),
            }
        }
        groups.sort_by_key(|(kin, members)| {
            let (count, last) = members.iter().fold((0, None), |(count, last), (_, token)| (count + token.count, last.max(token.ships.last())));
            (kin.column, Reverse(kin.convoy), Reverse(kin.rank), Reverse(count), kin.damaged, Reverse(last))
        });
        groups
            .into_iter()
            .map(|(kin, members)| {
                let count: u32 = members.iter().map(|(_, token)| token.count).sum();
                let mean = |value: fn(&Token) -> f64| members.iter().map(|(_, token)| value(token) * f64::from(token.count)).sum::<f64>() / f64::from(count.max(1));
                let (strength, organisation, escape) = (percent(mean(|token| token.strength)), percent(mean(|token| token.organisation)), percent(mean(|token| token.escape)));
                let mut ships: Vec<usize> = members.iter().flat_map(|(_, token)| &token.ships).copied().collect();
                ships.sort_unstable();
                Ships {
                    column: kin.column,
                    sprite: kin.sprite.to_owned(),
                    count,
                    strength,
                    organisation,
                    escape: (kin.standing == Standing::Escaping).then_some(escape),
                    leaving: matches!(kin.standing, Standing::Escaping | Standing::Escaped),
                    pride: members.iter().any(|(_, token)| token.pride),
                    unknown: kin.unknown,
                    flag: self.small_flag(side, kin.nation),
                    title: if kin.unknown { UNKNOWN.to_owned() } else { members.iter().map(|(class, token)| format!("{} {}", token.count, class.map_or(Role::Convoy.plural(), |class| class.name.as_str()))).collect::<Vec<_>>().join(", ") },
                    hover: if kin.unknown { self.phrases.unknown() } else { told.group(&ships) },
                }
            })
            .collect()
    }

    fn side(&self, at: usize, hour: &SideHour, told: &Told<'_>) -> Side {
        let commanders = self.setup.sides[at].commanders();
        let commander = hour.watch.commander.and_then(|held| commanders.get(held));
        let whole = |value: f64| fixed5_to_string(fixed(value), 0);
        let share = |value: f64| fixed5_percent(fixed(value), 0, true);
        Side {
            admiral: commander.map(|commander| Admiral {
                name: commander.title().unwrap_or_default().to_owned(),
                skills: hour.skills,
                traits: commander.traits.iter().filter(|held| !self.catalogue.unseen_traits.contains(*held)).map(|held| (held.clone(), told.leader_trait(held))).collect(),
                portrait: self.picture(commander.portrait.as_ref(), PORTRAIT, 0),
            }),
            flag: self.flag(at),
            figures: Figures {
                light_guns: whole(hour.firepower.light_guns),
                heavy_guns: whole(hour.firepower.heavy_guns),
                torpedoes: whole(hour.firepower.torpedoes),
                depth_charges: whole(hour.firepower.depth_charges),
                anti_air: fixed5_to_string(fixed(hour.firepower.anti_air), 1),
                positioning: share(hour.positioning),
                capital_screening: share(hour.screening),
                carrier_screening: share(hour.rear_screening),
            },
            crowded: hour.crowded,
            ships: self.ships(at, hour, told),
            planes: self.report.sides[at]
                .wings
                .iter()
                .zip(&hour.planes)
                .enumerate()
                .filter(|(_, (_, flying))| flying.full > 0)
                .map(|(line, (wing, flying))| Planes { icons: wing.icons.clone(), flying: flying.now, full: flying.full, grounded: flying.grounded, flag: self.small_flag(at, wing.nation), title: wing.name.clone(), hover: told.wings(line) })
                .collect(),
        }
    }

    fn staged(&self, title: String, hour: usize) -> Option<Shown> {
        let held = self.report.hours.get(hour)?;
        let conditions = &self.setup.conditions;
        let arctic = conditions.arctic_water.then_some("weather_arctic_water");
        let weather: Vec<String> = conditions.weather_at(held.hour).modifier().into_iter().chain(arctic).map(str::to_owned).collect();
        let told = |side| Told::new((self.phrases, self.catalogue), self.setup, self.report, hour, side);
        let told = [told(0)?, told(1)?];
        let mut hovers: Vec<_> = told.iter().flat_map(Told::header).collect();
        hovers.push((SKY.to_owned(), told[0].terrain(&weather)));
        let fleeing = !held.sides[0].tokens.iter().any(|token| matches!(token.standing, Standing::Waiting | Standing::Engaged));
        if fleeing {
            hovers.push((game::DISENGAGE.to_owned(), self.phrases.fleeing()));
        }
        let nations = self.setup.sides.iter().flat_map(|side| &side.nations);
        Some(Shown {
            title,
            terrain: conditions.terrain.clone(),
            night: held.night,
            balance: percent(held.balance),
            sides: [0, 1].map(|at: usize| self.side(at, &held.sides[at], &told[at])),
            hovers,
            weather: weather.into_iter().map(|name| (name.clone(), told[0].weather(&name))).collect(),
            pride: self.phrases.pride(),
            fleeing,
            tags: nations.filter_map(|nation| Some((nation.tag.clone(), self.picture(flag_of(self.catalogue, &nation.tag), SMALL_FLAG, 0)?))).collect(),
        })
    }
}

fn flag_of<'a>(catalogue: &'a Catalogue, tag: &str) -> Option<&'a String> {
    catalogue.countries.iter().find(|country| country.tag == tag).and_then(|country| country.flag.as_ref())
}

fn title(setup: &Setup) -> String {
    if setup.name.is_empty() { UNNAMED.to_owned() } else { setup.name.clone() }
}

fn gather(pictures: &mut Pictures, setup: &Setup, catalogue: &Catalogue, loader: Option<&dyn crate::art::Loader>, data: (&std::path::Path, u32)) {
    let flags = setup.sides.iter().flat_map(|side| &side.nations).filter_map(|nation| flag_of(catalogue, &nation.tag)).flat_map(|flag| [(flag, FLAG, 0), (flag, FLAG, FLAG_GLOW), (flag, FLAG, -FLAG_GLOW), (flag, SMALL_FLAG, 0)]);
    let portraits = setup.sides.iter().flat_map(|side| side.commanders()).filter_map(|commander| Some((commander.portrait.as_ref()?, PORTRAIT, 0)));
    for (handle, size, light) in flags.chain(portraits) {
        pictures.entry((handle.clone(), size, light)).or_insert_with(|| {
            let clothed = loader.filter(|_| size == FLAG).and_then(|loader| loader.shield(handle, FlagPlace::NavalBattle, light).ok());
            let image = clothed.or_else(|| crate::art::load(loader, data, handle, size).ok().map(|image| image.lit(light)))?;
            Some(Picture { width: image.width, height: image.height, rgba: Arc::new(image.rgba) })
        });
    }
}

fn said(composition: &Composition) -> String {
    composition.text.iter().filter_map(|held| held.value.as_deref()).collect::<Vec<_>>().join("\n")
}

impl Theatre {
    pub fn waiting(&self) -> bool {
        self.asked.is_some()
    }

    pub fn close(&mut self) {
        if let Some(asked) = self.asked.take() {
            asked.cancel.store(true, Ordering::Relaxed);
        }
        *self = Self::default();
    }

    pub fn forget(&mut self) -> Option<Arc<Service>> {
        let service = self.service.take();
        self.close();
        service
    }

    pub fn arrived(&mut self, reply: Reply, device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> bool {
        if self.asked.as_ref().is_none_or(|asked| asked.scene != reply.scene) {
            return false;
        }
        self.asked = None;
        self.shown = Some(reply.scene);
        self.failed = None;
        let set = reply.result.and_then(|composition| {
            let view = Stage::Shown { size: composition.logical_size.map(|value| value as f32), said: said(&composition), tip: None, disengages: false };
            let composition = Arc::new(composition);
            match &mut self.panel {
                Some(panel) => panel.replace(device, queue, composition)?,
                None => self.panel = Some(Panel::new(device, queue, format, composition)?),
            }
            Ok(view)
        });
        match set {
            Ok(view) => self.view = view,
            Err(GameWindowError::Cancelled) => self.shown = None,
            Err(why) => {
                self.panel = None;
                self.view = Stage::Failed(why.to_string());
            }
        }
        true
    }

    fn framed(&self, place: &StagePlace, ppp: f32) -> Option<([i32; 2], f32)> {
        let Stage::Shown { size: [width, _], .. } = self.view else { return None };
        let scale = place.rect.width() * ppp / width.max(1.0);
        (scale > 0.0).then(|| ([place.rect.x0, place.rect.y0].map(|value| (value * ppp).round() as i32), scale))
    }

    fn point(&mut self, place: Option<&StagePlace>, ppp: f32, now: Instant) -> bool {
        let before = self.pointed.tip.as_ref().map(|(text, position, _)| (text.clone(), *position));
        let composition = self.panel.as_ref().map(|panel| Arc::clone(panel.composition()));
        let framed = place.and_then(|place| Some((self.framed(place, ppp)?, place.pointer, place.pressed)));
        let Some((composition, ((origin, scale), pointer, pressed))) = composition.zip(framed) else {
            self.pointed = Pointed::default();
            return before.is_some();
        };
        let window = [origin[0] as f32 / scale, origin[1] as f32 / scale, composition.logical_size[0] as f32, composition.logical_size[1] as f32];
        let pointer = pointer.map(|at| [at.x * ppp / scale, at.y * ppp / scale]);
        let over = pointer.and_then(|[x, y]| game::region_at(&composition.regions, [x - window[0], y - window[1]], false)).and_then(|at| composition.regions.get(at));
        let hit = over.and_then(|region| Some((region, region.tooltip.as_ref()?)));
        let Pointed { hover, timing, tip, panel, lit } = &mut self.pointed;
        let glows = over.filter(|region| !region.disabled).and_then(|region| composition.lights.iter().find(|light| region.path == light.path));
        let relit = glows.map(|light| (light.path.as_str(), pressed)) != lit.as_ref().map(|(path, pressed, _)| (path.as_str(), *pressed));
        if relit {
            *lit = glows.map(|light| (light.path.clone(), pressed, now));
        }
        let glowing = lit.as_ref().is_some_and(|(.., since)| now.duration_since(*since) < GLOW);
        *timing = composition.tooltip_defines.as_ref().map_or([0.0; 3], |defines| defines.timing);
        if let Some(((region, _), point)) = hit.zip(pointer) {
            hover.anchor = Some(TooltipPosition { point, anchor: game::beside_window(&region.path).then_some(Explicit::NavalWindow(window)) });
        }
        let anchor = hover.anchor;
        let shown = hover.shown(hit.map(|(region, tooltip)| (tooltip.title.as_str(), tooltip.body.as_deref(), None, region.rect)), pointer, now, *timing);
        *tip = shown.and_then(|(text, point)| {
            let position = anchor.unwrap_or(TooltipPosition { point, anchor: None });
            let same = tip.take().filter(|(held, ..)| held == text).map(|(.., baked)| baked);
            let kept = same.filter(|baked| baked.is_err() || panel.as_ref().is_some_and(|panel| Arc::ptr_eq(panel.composition(), &composition)));
            let baked = match kept {
                Some(baked) => baked,
                None => {
                    let baked = composition.tooltip.as_ref().map_err(Clone::clone).and_then(|art| art.bake(text)).map(Arc::new);
                    if let Err(why) = &baked {
                        crate::missing::log_changed("battle window hover", &[], std::slice::from_ref(why));
                    }
                    baked
                }
            };
            Some((text.to_owned(), position, baked))
        });
        let moved = before != tip.as_ref().map(|(text, position, _)| (text.clone(), *position));
        if let Stage::Shown { tip: spoken, disengages, .. } = &mut self.view {
            *disengages = glows.is_some_and(|light| game::disengages(&light.path));
            if moved {
                *spoken = tip.as_ref().map(|(text, ..)| game::plain_text(text));
            }
        }
        moved || relit || glowing
    }

    fn follow(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) {
        let drawn = matches!(self.pointed.tip, Some((.., Ok(_))));
        let Some(composition) = self.panel.as_ref().map(Panel::composition).filter(|_| drawn) else { return };
        let made = match self.pointed.panel.as_mut() {
            Some(panel) if Arc::ptr_eq(panel.composition(), composition) => Ok(()),
            Some(panel) => panel.replace(device, queue, Arc::clone(composition)),
            None => TipPanel::new(device, queue, format, Arc::clone(composition)).map(|panel| self.pointed.panel = Some(panel)),
        };
        if let Err(why) = made {
            self.failed = Some(why.to_string());
        }
    }

    pub fn due(&self) -> Option<Duration> {
        let now = Instant::now();
        let glowing = self.pointed.lit.as_ref().filter(|(.., since)| now.duration_since(*since) < GLOW).map(|_| Duration::ZERO);
        glowing.or_else(|| self.pointed.hover.next_change(now, self.pointed.timing))
    }

    pub fn unfinished(&self) -> impl Iterator<Item = &'static str> {
        let drawing = self.waiting().then_some("the battle window is still being drawn");
        drawing.into_iter().chain(self.pointed.hover.waits().then_some("the game’s own delay before a tooltip"))
    }

    pub fn pass(&mut self, place: Option<StagePlace>, ppp: f32, size: [u32; 2]) -> Passes<'_> {
        let framed = place.and_then(|place| Some((self.framed(&place, ppp)?, PixelClip::from_points(place.seen, ppp).intersect_target(size)?)));
        let Some(((origin, scale), clip)) = framed else { return (None, None) };
        let Self { panel, failed, pointed, .. } = self;
        let margins = panel.as_ref().and_then(|panel| panel.composition().tooltip_defines.as_ref().ok()).map_or([0; 4], |defines| defines.offsets);
        let baked = pointed.tip.as_ref().and_then(|(_, position, tip)| Some((position, tip.as_ref().ok()?)));
        let tip = baked.zip(pointed.panel.as_mut()).map(|((position, tip), panel)| {
            let at = tip.placed(*position, size.map(|side| side as f32 / scale), margins);
            let screen = PixelClip { x: 0, y: 0, width: size[0], height: size[1] };
            (TipPass { panel, tip: Arc::clone(tip), origin: at.map(|value| (value * scale).round() as i32), scale }, screen)
        });
        let stage = panel.as_mut().map(|panel| {
            panel.light(pointed.lit.as_ref().map(|(path, pressed, since)| (path.as_str(), *pressed, since.elapsed().as_secs_f32())));
            (Pass { panel, origin, scale, failed }, clip)
        });
        (stage, tip)
    }
}

impl super::Shell {
    pub(crate) fn stage_pass(&mut self) {
        let simulator = self.app.simulator();
        if self.app.page() != Location::Simulator {
            self.stage.close();
            return;
        }
        if let Some(why) = self.stage.failed.take() {
            self.stage.panel = None;
            self.stage.view = Stage::Failed(why);
            self.redraw = true;
        }
        let ppp = self.pixels_per_point;
        self.redraw |= self.stage.point(self.chrome.stage().as_ref(), ppp, Instant::now());
        self.stage.follow(&self.gpu.map.device, &self.gpu.map.queue, self.gpu.format);
        let (Some(report), Some(bench)) = (simulator.run().report.clone(), self.simulator.held()) else { return };
        if simulator.view().tab != Tab::Battle || report.hours.is_empty() || self.stage.waiting() {
            return;
        }
        let hour = simulator.view().hour.unwrap_or(0).min(report.hours.len() - 1);
        let scene = Scene { title: title(simulator.setup()), report, hour, art: self.art.token() };
        if self.stage.shown.as_ref() == Some(&scene) {
            return;
        }
        let Some(loader) = self.art.loader() else { return };
        let (device, queue, format) = (self.gpu.map.device.clone(), self.gpu.map.queue.clone(), self.gpu.format);
        let service = Arc::clone(self.stage.service.get_or_insert_with(|| Arc::new(Service::in_frame(device, queue, format))));
        let (cancel, setup) = (Arc::new(AtomicBool::new(false)), simulator.setup().clone());
        self.stage.asked = Some(Asked { scene: scene.clone(), cancel: Arc::clone(&cancel) });
        let (data, largest) = (self.folders.data.clone(), self.largest_image());
        let lost = scene.clone();
        self.pool.run_named(
            "drawing the battle window".into(),
            move || {
                let result = bench.lab.scoped(|| {
                    let mut pictures = bench.pictures.lock().unwrap_or_else(PoisonError::into_inner);
                    gather(&mut pictures, &setup, &bench.catalogue, Some(&*loader), (&data, largest));
                    let phrases = bench.phrases.get_or_init(|| Phrases::read(bench.lab.layers(), bench.lab.language()).map_err(|why| why.to_string()));
                    let phrases = phrases.as_ref().map_err(GameWindowError::failed)?;
                    let set = Set { setup: &setup, report: &scene.report, pictures: &pictures, catalogue: &bench.catalogue, phrases };
                    let shown = set.staged(scene.title.clone(), scene.hour).ok_or(GameWindowError::Cancelled)?;
                    drop(pictures);
                    game::naval_battle(&shown, &service, &bench.art, ppp, &cancel)
                });
                super::Done::Staged(Box::new(Reply { scene, result }))
            },
            move |why| super::Done::Staged(Box::new(Reply { scene: lost, result: Err(GameWindowError::failed(why)) })),
        );
    }
}
