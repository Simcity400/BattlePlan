use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError};
use std::sync::atomic::{AtomicBool, Ordering};

use app_base::ui_types::Stage;
use app_state::app::Location;
use app_state::simulator::{Held, Tab};
use content_reader_layers::ResolveOptions;
use content_reader_layers::content::ResolvedContent;
use dashboard_base::world::country_flags::FlagPlace;
use game_base::fixed5::{fixed5_percent, fixed5_to_string};
use naval_setup::SCALE;
use naval_setup::catalogue::{Catalogue, Role};
use naval_setup::report::{ClassReport, Report, SideHour, SideReport, Standing, Token};
use naval_setup::setup::Setup;
use naval_setup::wording;
use viewer_window_host::naval_battle::{Admiral, Column, Figures, Picture, Planes, Ships, Shown, Side};
use viewer_window_host::{Art, Composition, GameWindowError, Panel, Service};

use super::simulator::Folders;
use crate::details::game::{self, Pass};
use crate::headless::draw::PixelClip;

const UNNAMED: &str = "Naval Battle";
const PORTRAIT: scene_marks::ArtSize = [156, 210];
const FLAG: scene_marks::ArtSize = [41, 26];
const SMALL_FLAG: scene_marks::ArtSize = [10, 7];
const UNKNOWN: &str = "Unknown Ships";

pub type Pictures = BTreeMap<(String, scene_marks::ArtSize), Option<Picture>>;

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
    pub view: Stage,
}

impl Default for Theatre {
    fn default() -> Self {
        Self { service: None, asked: None, shown: None, panel: None, failed: None, view: Stage::Setting }
    }
}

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

fn ships(held: &SideReport, hour: &SideHour, rival: bool, flags: &dyn Fn(usize) -> Option<Picture>) -> Vec<Ships> {
    let mut groups: Vec<(Kin<'_>, Vec<(Option<&ClassReport>, &Token)>)> = Vec::new();
    for token in &hour.tokens {
        let class = token.class.and_then(|at| held.classes.get(at));
        let role = class.map_or(Role::Convoy, |class| class.role);
        let standing = if token.standing == Standing::Waiting { Standing::Engaged } else { token.standing };
        let kin = Kin {
            column: column(role, token),
            unknown: rival && class.is_some() && standing == Standing::Arriving,
            convoy: class.is_none(),
            rank: class.map_or([0; 2], |class| class.rank),
            sprite: class.map_or(held.convoy.as_str(), |class| class.sprite.as_str()),
            nation: class.map_or(0, |class| class.nation),
            standing,
            damaged: token.damaged,
        };
        match groups.iter_mut().find(|(held, _)| *held == kin || (kin.unknown && held.unknown)) {
            Some((_, members)) => members.push((class, token)),
            None => groups.push((kin, vec![(class, token)])),
        }
    }
    groups.sort_by_key(|(kin, members)| {
        let (count, last) = members.iter().fold((0, 0), |(count, last), (_, token)| (count + token.count, token.last.max(last)));
        (kin.column, Reverse(kin.convoy), Reverse(kin.rank), Reverse(count), kin.damaged, Reverse(last))
    });
    groups
        .into_iter()
        .map(|(kin, members)| {
            let count: u32 = members.iter().map(|(_, token)| token.count).sum();
            let mean = |value: fn(&Token) -> f64| members.iter().map(|(_, token)| value(token) * f64::from(token.count)).sum::<f64>() / f64::from(count.max(1));
            let (strength, organisation, escape) = (percent(mean(|token| token.strength)), percent(mean(|token| token.organisation)), percent(mean(|token| token.escape)));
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
                flag: flags(kin.nation),
                title: if kin.unknown { UNKNOWN.to_owned() } else { members.iter().map(|(class, token)| format!("{} {}", token.count, class.map_or(Role::Convoy.plural(), |class| class.name.as_str()))).collect::<Vec<_>>().join(", ") },
            }
        })
        .collect()
}

fn side(setup: &Setup, report: &Report, hour: &SideHour, at: usize, pictures: &Pictures, catalogue: &Catalogue) -> Side {
    let held = &setup.sides[at];
    let picture = |handle: Option<&String>, size| handle.and_then(|handle| pictures.get(&(handle.clone(), size))?.clone());
    let flag = |nation: usize, size| picture(held.nations.get(nation).and_then(|nation| flag_of(catalogue, &nation.tag)), size);
    let commander = &held.commander;
    let whole = |value: f64| fixed5_to_string(fixed(value), 0);
    let share = |value: f64| fixed5_percent(fixed(value), 0, true);
    Side {
        admiral: (!commander.name.is_empty()).then(|| Admiral {
            name: commander.name.clone(),
            skills: [commander.attack, commander.defence, commander.maneuvering, commander.coordination],
            traits: commander.traits.iter().filter(|held| !catalogue.unseen_traits.contains(*held)).cloned().collect(),
            portrait: picture(commander.portrait.as_ref(), PORTRAIT),
        }),
        flag: flag(0, FLAG),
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
        ships: ships(&report.sides[at], hour, at == 1, &|nation| flag(nation, SMALL_FLAG)),
        planes: report.sides[at]
            .wings
            .iter()
            .zip(&hour.planes)
            .filter(|(_, flying)| flying.full > 0)
            .map(|(wing, flying)| Planes { icons: wing.icons.clone(), flying: flying.now, full: flying.full, grounded: flying.grounded, flag: flag(wing.nation, SMALL_FLAG), title: wing.name.clone() })
            .collect(),
    }
}

fn flag_of<'a>(catalogue: &'a Catalogue, tag: &str) -> Option<&'a String> {
    catalogue.countries.iter().find(|country| country.tag == tag).and_then(|country| country.flag.as_ref())
}

fn title(setup: &Setup) -> String {
    if setup.name.is_empty() { UNNAMED.to_owned() } else { setup.name.clone() }
}

fn staged(title: String, setup: &Setup, report: &Report, hour: usize, pictures: &Pictures, catalogue: &Catalogue) -> Option<Shown> {
    let held = report.hours.get(hour)?;
    let conditions = &setup.conditions;
    let arctic = conditions.arctic_water.then_some("weather_arctic_water");
    Some(Shown {
        title,
        terrain: conditions.terrain.clone(),
        night: held.night,
        weather: conditions.weather_at(held.hour).modifier().into_iter().chain(arctic).map(str::to_owned).collect(),
        balance: percent(held.balance),
        sides: [0, 1].map(|at: usize| side(setup, report, &held.sides[at], at, pictures, catalogue)),
    })
}

fn gather(pictures: &mut Pictures, setup: &Setup, catalogue: &Catalogue, loader: Option<&dyn crate::art::Loader>, data: (&std::path::Path, u32)) {
    let flags = setup.sides.iter().flat_map(|side| &side.nations).filter_map(|nation| flag_of(catalogue, &nation.tag)).flat_map(|flag| [(flag, FLAG), (flag, SMALL_FLAG)]);
    let portraits = setup.sides.iter().filter_map(|side| Some((side.commander.portrait.as_ref()?, PORTRAIT)));
    for (handle, size) in flags.chain(portraits) {
        pictures.entry((handle.clone(), size)).or_insert_with(|| {
            let clothed = loader.filter(|_| size == FLAG).and_then(|loader| loader.shield(handle, FlagPlace::NavalBattle).ok());
            let image = clothed.or_else(|| crate::art::load(loader, data, handle, size).ok())?;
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
            let view = Stage::Shown { size: composition.logical_size.map(|value| value as f32), said: said(&composition) };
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

    pub fn pass(&mut self, place: Option<(scene_marks::Rect, scene_marks::Rect)>, ppp: f32, size: [u32; 2]) -> Option<(Pass<'_>, PixelClip)> {
        let Stage::Shown { size: [width, _], .. } = self.view else { return None };
        let (rect, seen) = place?;
        let clip = PixelClip::from_points(seen, ppp).intersect_target(size)?;
        let scale = rect.width() * ppp / width.max(1.0);
        let origin = [rect.x0, rect.y0].map(|value| (value * ppp).round() as i32);
        self.panel.as_mut().map(|panel| (Pass { panel, origin, scale, failed: &mut self.failed }, clip))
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
        let (data, largest, ppp) = (self.folders.data.clone(), self.largest_image(), self.pixels_per_point);
        let lost = scene.clone();
        self.pool.run_named(
            "drawing the battle window".into(),
            move || {
                let result = bench.lab.scoped(|| {
                    let mut pictures = bench.pictures.lock().unwrap_or_else(PoisonError::into_inner);
                    gather(&mut pictures, &setup, &bench.catalogue, Some(&*loader), (&data, largest));
                    let shown = staged(scene.title.clone(), &setup, &scene.report, scene.hour, &pictures, &bench.catalogue).ok_or(GameWindowError::Cancelled)?;
                    drop(pictures);
                    game::naval_battle(&shown, &service, &bench.art, ppp, &cancel)
                });
                super::Done::Staged(Box::new(Reply { scene, result }))
            },
            move |why| super::Done::Staged(Box::new(Reply { scene: lost, result: Err(GameWindowError::failed(why)) })),
        );
    }
}
